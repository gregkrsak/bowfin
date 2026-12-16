//! Accounted FA3 reach relationships for the closed structural attempt.
//! Neither the proposed table nor its independent check establishes dynamic work.

use super::super::ExecutionError;
use super::admit::AdmittedAttempt;
use super::fixture::{Attempt, CleanupScope};
use super::plan::{PlanFunction, PlanOperation, PlanRole, ReachRelationship};
use crate::hir::{ExprKind, FunctionId, TypedExpr};
use crate::mir::{BasicBlockId, Statement, Terminator};

const MAX_OPERATIONS: usize = 64;
const MAX_RELATIONSHIPS: usize = 128;
const NO_OPERATION: u32 = u32::MAX;
const NO_OPERAND: u16 = u16::MAX;

fn correspondence() -> ExecutionError {
    ExecutionError::integrity("N1 accounted reach correspondence")
}

pub(super) fn build(
    admitted: &AdmittedAttempt<'_, '_>,
    functions: &[PlanFunction],
    operations: &[PlanOperation],
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<Vec<ReachRelationship>, ExecutionError> {
    let attempt = admitted.attempt();
    // A component failure is terminal even if a future private caller
    // invokes this helper outside the enclosing disposal scope.
    build_inner(admitted, functions, operations, cleanup).map_err(|error| attempt.fail(error))
}

fn build_inner(
    admitted: &AdmittedAttempt<'_, '_>,
    functions: &[PlanFunction],
    operations: &[PlanOperation],
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<Vec<ReachRelationship>, ExecutionError> {
    let attempt = admitted.attempt();
    cleanup.require_attempt(attempt)?;

    let mut count = 0;
    visit_candidate(admitted, functions, operations, |_| {
        attempt.work(1)?;
        if count == MAX_RELATIONSHIPS {
            return Err(correspondence());
        }
        count += 1;
        Ok(())
    })?;

    let mut proposed = Vec::new();
    // The rows are Copy. One cleanup unit covers the exact buffer.
    cleanup.reserve_allocation(1)?;
    attempt.reserve_vec(&mut proposed, count, cleanup)?;
    visit_candidate(admitted, functions, operations, |row| {
        attempt.work(1)?;
        if proposed.len() >= count {
            return Err(correspondence());
        }
        proposed.push(row);
        Ok(())
    })?;
    attempt.work(1)?;
    if proposed.len() != count {
        return Err(correspondence());
    }
    Ok(proposed)
}

fn candidate_operation(
    attempt: &Attempt<'_>,
    operations: &[PlanOperation],
    mut matches: impl FnMut(&PlanOperation) -> bool,
) -> Result<u32, ExecutionError> {
    let mut found = None;
    for (index, operation) in operations.iter().enumerate() {
        attempt.work(1)?;
        if matches(operation) && found.replace(index as u32).is_some() {
            return Err(correspondence());
        }
    }
    found.ok_or_else(correspondence)
}

fn visit_candidate(
    admitted: &AdmittedAttempt<'_, '_>,
    functions: &[PlanFunction],
    operations: &[PlanOperation],
    mut emit: impl FnMut(ReachRelationship) -> Result<(), ExecutionError>,
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    attempt.work(1)?;
    if operations.len() > MAX_OPERATIONS {
        return Err(correspondence());
    }
    let entry = |function| {
        candidate_operation(attempt, operations, |op| {
            op.function == function && op.role == PlanRole::Entry
        })
    };
    let root = entry(admitted.contract().entry())?;
    emit(ReachRelationship {
        operation: root,
        parent_operation: NO_OPERATION,
        operand_ordinal: NO_OPERAND,
        parent_operand_arity: 0,
        continuation_operation: NO_OPERATION,
        producer_operation: NO_OPERATION,
        selected_target: None,
    })?;

    for (index, op) in operations.iter().enumerate() {
        attempt.work(1)?;
        let producer = index as u32;
        let arity = op.children.len();
        if arity > 2 {
            return Err(correspondence());
        }
        for (ordinal, &child) in op.children.iter().enumerate() {
            attempt.work(1)?;
            if child >= operations.len() {
                return Err(correspondence());
            }
            emit(ReachRelationship {
                operation: child as u32,
                parent_operation: producer,
                operand_ordinal: ordinal as u16,
                parent_operand_arity: arity as u16,
                continuation_operation: producer,
                producer_operation: producer,
                selected_target: None,
            })?;
        }

        let mut contained = |parent, child, selected_target| {
            emit(ReachRelationship {
                operation: child,
                parent_operation: parent,
                operand_ordinal: NO_OPERAND,
                parent_operand_arity: 0,
                continuation_operation: parent,
                producer_operation: producer,
                selected_target,
            })
        };
        if op.role == PlanRole::Expression {
            if let ExprKind::Call { function, .. } =
                &op.expression.as_ref().ok_or_else(correspondence)?.kind
            {
                contained(producer, entry(*function)?, None)?;
            }
            continue;
        }

        let mut function = None;
        for item in functions {
            attempt.work(1)?;
            if item.id == op.function {
                function = Some(item);
                break;
            }
        }
        let function = function.ok_or_else(correspondence)?;
        let block_at = |id| {
            for block in &function.blocks {
                attempt.work(1)?;
                if block.id == id {
                    return Ok(block);
                }
            }
            Err(correspondence())
        };
        let block_first = |id| {
            let block = block_at(id)?;
            let role = if block.statements.is_empty() {
                PlanRole::Terminator
            } else {
                PlanRole::Statement
            };
            candidate_operation(attempt, operations, |item| {
                item.function == op.function
                    && item.block == id
                    && item.statement == 0
                    && item.role == role
            })
        };
        match op.role {
            PlanRole::Entry => contained(producer, block_first(function.entry)?, None)?,
            PlanRole::Statement => {
                let block = block_at(op.block)?;
                if op.statement >= block.statements.len() {
                    return Err(correspondence());
                }
                let next = op.statement.checked_add(1).ok_or_else(correspondence)?;
                let role = if next == block.statements.len() {
                    PlanRole::Terminator
                } else {
                    PlanRole::Statement
                };
                let child = candidate_operation(attempt, operations, |item| {
                    item.function == op.function
                        && item.block == op.block
                        && item.statement == next
                        && item.role == role
                })?;
                contained(entry(op.function)?, child, None)?;
            }
            PlanRole::Terminator => match &block_at(op.block)?.terminator {
                Terminator::Goto { target } => {
                    contained(entry(op.function)?, block_first(*target)?, Some(*target))?;
                }
                Terminator::Branch {
                    then_target,
                    else_target,
                    ..
                } => {
                    if then_target == else_target {
                        return Err(correspondence());
                    }
                    let parent = entry(op.function)?;
                    for &target in [then_target, else_target] {
                        contained(parent, block_first(target)?, Some(target))?;
                    }
                }
                Terminator::Return { .. } => (),
                _ => return Err(correspondence()),
            },
            PlanRole::Expression => return Err(correspondence()),
        }
    }
    Ok(())
}

// Checker-only scratch index. Its exact Vec allocation is accounted as
// temporary storage and destroyed before the enclosing scope releases it.
// It never reads the proposed operation contents.
#[derive(Clone, Copy)]
enum OriginalKind {
    Entry(BasicBlockId),
    Statement(u32),
    Goto(BasicBlockId),
    Branch(BasicBlockId, BasicBlockId),
    Return,
    Expression(Option<FunctionId>),
}

#[derive(Clone, Copy)]
struct OriginalOperation {
    function: FunctionId,
    block: BasicBlockId,
    first_in_block: bool,
    kind: OriginalKind,
    operands: [Option<u32>; 2],
}

struct OriginalIndex {
    operations: Vec<Option<OriginalOperation>>,
    len: usize,
}

impl OriginalIndex {
    fn push(
        &mut self,
        attempt: &Attempt<'_>,
        function: FunctionId,
        block: BasicBlockId,
        first_in_block: bool,
        kind: OriginalKind,
    ) -> Result<u32, ExecutionError> {
        attempt.work(1)?;
        let slot = self
            .operations
            .get_mut(self.len)
            .ok_or_else(correspondence)?;
        *slot = Some(OriginalOperation {
            function,
            block,
            first_in_block,
            kind,
            operands: [None; 2],
        });
        let index = self.len as u32;
        self.len += 1;
        Ok(index)
    }

    fn expression(
        &mut self,
        attempt: &Attempt<'_>,
        function: FunctionId,
        block: BasicBlockId,
        expression: &TypedExpr,
        depth: usize,
    ) -> Result<u32, ExecutionError> {
        attempt.work(1)?;
        if depth > 4 {
            return Err(correspondence());
        }
        let (callee, children) = match &expression.kind {
            ExprKind::Call {
                function,
                arguments,
            } => {
                if arguments.len() > 1 {
                    return Err(correspondence());
                }
                (Some(*function), [arguments.first(), None])
            }
            ExprKind::RecordConstruct { fields, .. } => {
                if fields.len() != 2 {
                    return Err(correspondence());
                }
                attempt.work(1)?;
                let first = &fields[0].value;
                attempt.work(1)?;
                let second = &fields[1].value;
                (None, [Some(first), Some(second)])
            }
            ExprKind::Binary { left, right, .. } => {
                (None, [Some(left.as_ref()), Some(right.as_ref())])
            }
            ExprKind::BoolLiteral(_)
            | ExprKind::IntegerLiteral(_)
            | ExprKind::FormedRangeLiteral(_)
            | ExprKind::Parameter(_)
            | ExprKind::Local(_)
            | ExprKind::CopyFieldRead { .. } => (None, [None; 2]),
            _ => return Err(correspondence()),
        };
        let operation = self.push(
            attempt,
            function,
            block,
            false,
            OriginalKind::Expression(callee),
        )?;
        let mut operands = [None; 2];
        for (slot, child) in operands.iter_mut().zip(children) {
            if let Some(child) = child {
                *slot = Some(self.expression(attempt, function, block, child, depth + 1)?);
            }
        }
        attempt.work(1)?;
        self.operations[operation as usize]
            .as_mut()
            .ok_or_else(correspondence)?
            .operands = operands;
        Ok(operation)
    }

    fn from_original(
        admitted: &AdmittedAttempt<'_, '_>,
        cleanup: &mut CleanupScope<'_, '_>,
    ) -> Result<Self, ExecutionError> {
        let contract = admitted.contract();
        let attempt = admitted.attempt();
        cleanup.require_attempt(attempt)?;
        attempt.work(1)?;
        let capacity = contract
            .functions()
            .len()
            .checked_add(contract.sites().len())
            .filter(|&count| count <= MAX_OPERATIONS)
            .ok_or_else(correspondence)?;
        let mut operations = Vec::new();
        cleanup.reserve_allocation(1)?;
        attempt.reserve_vec(&mut operations, capacity, cleanup)?;
        for _ in 0..capacity {
            attempt.work(1)?;
            operations.push(None);
        }
        let mut index = Self { operations, len: 0 };
        for &function in contract.functions() {
            attempt.work(1)?;
            let original = contract
                .executable
                .function_with_work(function, || attempt.work(1))?;
            index.push(
                attempt,
                function,
                original.entry(),
                false,
                OriginalKind::Entry(original.entry()),
            )?;
            for (block, body) in original.blocks() {
                attempt.work(1)?;
                for (ordinal, statement) in body.statements().iter().enumerate() {
                    attempt.work(1)?;
                    let expression = match statement {
                        Statement::Let { initializer, .. } => initializer,
                        Statement::CopyFieldAssign { value, .. } => value,
                        _ => return Err(correspondence()),
                    };
                    // Install the statement before traversing its operand.
                    // The source cursor after that subtree is its successor.
                    let operation = index.push(
                        attempt,
                        function,
                        block,
                        ordinal == 0,
                        OriginalKind::Statement(NO_OPERATION),
                    )?;
                    let operand = index.expression(attempt, function, block, expression, 1)?;
                    attempt.work(1)?;
                    let next = index.len as u32;
                    let row = index.operations[operation as usize]
                        .as_mut()
                        .ok_or_else(correspondence)?;
                    row.operands[0] = Some(operand);
                    row.kind = OriginalKind::Statement(next);
                }

                attempt.work(1)?;
                let (kind, expression) = match body.terminator() {
                    Terminator::Goto { target } => (OriginalKind::Goto(*target), None),
                    Terminator::Branch {
                        condition,
                        then_target,
                        else_target,
                    } => {
                        if then_target == else_target {
                            return Err(correspondence());
                        }
                        (
                            OriginalKind::Branch(*then_target, *else_target),
                            Some(condition),
                        )
                    }
                    Terminator::Return { value } => (OriginalKind::Return, Some(value)),
                    _ => return Err(correspondence()),
                };
                let operation =
                    index.push(attempt, function, block, body.statements().is_empty(), kind)?;
                if let Some(expression) = expression {
                    let operand = index.expression(attempt, function, block, expression, 1)?;
                    attempt.work(1)?;
                    index.operations[operation as usize]
                        .as_mut()
                        .ok_or_else(correspondence)?
                        .operands[0] = Some(operand);
                }
            }
        }
        Ok(index)
    }

    fn position(
        &self,
        attempt: &Attempt<'_>,
        function: FunctionId,
        block: Option<BasicBlockId>,
    ) -> Result<u32, ExecutionError> {
        let mut found = None;
        for (index, operation) in self.operations[..self.len].iter().enumerate() {
            attempt.work(1)?;
            let operation = operation.as_ref().ok_or_else(correspondence)?;
            let matches = operation.function == function
                && match block {
                    Some(block) => operation.block == block && operation.first_in_block,
                    None => matches!(operation.kind, OriginalKind::Entry(_)),
                };
            if matches && found.replace(index as u32).is_some() {
                return Err(correspondence());
            }
        }
        found.ok_or_else(correspondence)
    }
}

/// Compare every FA3 row in original MIR order while the same attempt owns the
/// candidate. The core checker separately establishes operation correspondence.
pub(super) fn validate(
    admitted: &AdmittedAttempt<'_, '_>,
    proposed: &[ReachRelationship],
    operations: &[PlanOperation],
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    validate_inner(admitted, proposed, operations, cleanup).map_err(|error| attempt.fail(error))
}

fn validate_inner(
    admitted: &AdmittedAttempt<'_, '_>,
    proposed: &[ReachRelationship],
    operations: &[PlanOperation],
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    let original = OriginalIndex::from_original(admitted, cleanup)?;
    attempt.work(1)?;
    if original.len != operations.len() || proposed.len() > MAX_RELATIONSHIPS {
        return Err(correspondence());
    }

    let mut cursor = 0;
    let mut compare = |row| {
        attempt.work(1)?;
        if proposed.get(cursor) != Some(&row) {
            return Err(correspondence());
        }
        cursor += 1;
        Ok(())
    };
    let root = original.position(attempt, admitted.contract().entry(), None)?;
    compare(ReachRelationship {
        operation: root,
        parent_operation: NO_OPERATION,
        operand_ordinal: NO_OPERAND,
        parent_operand_arity: 0,
        continuation_operation: NO_OPERATION,
        producer_operation: NO_OPERATION,
        selected_target: None,
    })?;

    for (index, item) in original.operations[..original.len].iter().enumerate() {
        attempt.work(1)?;
        let item = item.as_ref().ok_or_else(correspondence)?;
        let producer = index as u32;
        let arity = match item.operands {
            [None, None] => 0,
            [Some(_), None] => 1,
            [Some(_), Some(_)] => 2,
            [None, Some(_)] => return Err(correspondence()),
        };
        for (ordinal, operand) in item.operands.into_iter().take(arity).enumerate() {
            attempt.work(1)?;
            compare(ReachRelationship {
                operation: operand.ok_or_else(correspondence)?,
                parent_operation: producer,
                operand_ordinal: ordinal as u16,
                parent_operand_arity: arity as u16,
                continuation_operation: producer,
                producer_operation: producer,
                selected_target: None,
            })?;
        }

        let mut next = |child, parent, selected_target| {
            compare(ReachRelationship {
                operation: child,
                parent_operation: parent,
                operand_ordinal: NO_OPERAND,
                parent_operand_arity: 0,
                continuation_operation: parent,
                producer_operation: producer,
                selected_target,
            })
        };
        match item.kind {
            OriginalKind::Entry(block) => {
                next(
                    original.position(attempt, item.function, Some(block))?,
                    producer,
                    None,
                )?;
            }
            OriginalKind::Statement(child) => {
                next(
                    child,
                    original.position(attempt, item.function, None)?,
                    None,
                )?;
            }
            OriginalKind::Goto(target) => {
                let parent = original.position(attempt, item.function, None)?;
                next(
                    original.position(attempt, item.function, Some(target))?,
                    parent,
                    Some(target),
                )?;
            }
            OriginalKind::Branch(yes, no) => {
                let parent = original.position(attempt, item.function, None)?;
                for target in [yes, no] {
                    next(
                        original.position(attempt, item.function, Some(target))?,
                        parent,
                        Some(target),
                    )?;
                }
            }
            OriginalKind::Expression(Some(callee)) => {
                next(original.position(attempt, callee, None)?, producer, None)?;
            }
            OriginalKind::Return | OriginalKind::Expression(None) => (),
        }
    }
    attempt.work(1)?;
    if cursor != proposed.len() {
        return Err(correspondence());
    }
    Ok(())
}
