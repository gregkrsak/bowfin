//! Color-free static operation facts for the closed N1 construction attempt.
//! This table is neither a plan nor an occurrence, slot, or replay authority.

use super::super::{CheckedExecutable, ExecutionError};
use super::admit::AdmittedAttempt;
use super::fixture::{Attempt, CleanupScope};
use super::plan::{PlanFunction, PlanOperation, PlanRole, Responsibility};
use crate::ast::BinaryOp;
use crate::hir::{
    ExprKind, ExprType, FieldId, FunctionId, LocalId, ParameterId, Place, RecordId, TypedExpr,
};
use crate::lexer::Span;
use crate::mir::{BasicBlockId, OriginKind, Statement, Terminator};

const MAX_OPERATIONS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DepthGate {
    None,
    Call,
    Expression,
}

/// Static task-origin rule, not the actual origin of any dynamic occurrence.
/// In particular a callee Entry inherits its actual caller's task context.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TaskOriginRule {
    RootBoundary,
    InheritCaller,
    Statement,
    Block,
}

/// Only the operations admitted by the frozen fixture. Each variant carries
/// the identity-bearing immediate source fields, without a physical slot,
/// generation, dynamic selected edge, or observed value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FactKind {
    Entry {
        entry: BasicBlockId,
        parameters: u8,
        parameter: Option<ParameterId>,
    },
    Let {
        local: LocalId,
        initializer_type: ExprType,
    },
    CopyFieldAssign {
        owner: LocalId,
        record: RecordId,
        field: FieldId,
    },
    Goto {
        target: BasicBlockId,
    },
    Branch {
        then_target: BasicBlockId,
        else_target: BasicBlockId,
    },
    Return,
    BoolLiteral(bool),
    IntegerLiteral(i64),
    FormedRangeLiteral(i64),
    Parameter(ParameterId),
    Local(LocalId),
    CopyFieldRead {
        owner: Place,
        record: RecordId,
        field: FieldId,
    },
    RecordConstruct {
        record: RecordId,
        fields: [FieldId; 2],
    },
    Call {
        callee: FunctionId,
        arguments: u8,
    },
    Binary {
        op: BinaryOp,
    },
}

/// Every row is bound to the same retained approval and attempt as its owner.
/// The operation index is explicitly paired with its complete original-MIR
/// key; a positionally correct but redirected row cannot pass validation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ColorFreeFact {
    pub(super) request_id: u64,
    pub(super) attempt_id: u64,
    pub(super) root: FunctionId,
    pub(super) executable: *const CheckedExecutable,
    pub(super) operation: u32,
    pub(super) function: FunctionId,
    pub(super) block: BasicBlockId,
    pub(super) statement: usize,
    pub(super) role: PlanRole,
    pub(super) contract_site: Option<usize>,
    pub(super) origin: Span,
    pub(super) origin_kind: OriginKind,
    /// This is the static containing parent, not an actual dynamic caller.
    /// Callee Entry may have several call sites and therefore has no single
    /// parent here; the checked FA3 rows retain all call edges separately.
    pub(super) parent_operation: Option<u32>,
    pub(super) operand_ordinal: Option<u8>,
    pub(super) operand_arity: u8,
    pub(super) structural_depth: u8,
    pub(super) depth_gate: DepthGate,
    pub(super) task_origin: TaskOriginRule,
    pub(super) fuel_charge: u8,
    pub(super) responsibility: Responsibility,
    pub(super) ty: Option<ExprType>,
    pub(super) kind: FactKind,
    /// Static MIR Return closes this function's CFG path. It does not assert
    /// a dynamic terminal OP_COMPLETE, trap, configured stop, or replay event.
    pub(super) returns_from_function: bool,
}

fn mismatch(attempt: &Attempt<'_>) -> ExecutionError {
    attempt.fail(ExecutionError::integrity(
        "N1 color-free fact correspondence",
    ))
}

fn fixture_bound(admitted: &AdmittedAttempt<'_, '_>) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    attempt.require_executable(admitted.contract().executable)?;
    if attempt.root() != admitted.contract().entry() {
        return Err(ExecutionError::integrity("N1 foreign fact root"));
    }
    Ok(())
}

/// Producer uses only the independently checked constructed core. Its
/// classification and parent discovery do not call the checker source walk.
pub(super) fn build(
    admitted: &AdmittedAttempt<'_, '_>,
    functions: &[PlanFunction],
    operations: &[PlanOperation],
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<Vec<ColorFreeFact>, ExecutionError> {
    let attempt = admitted.attempt();
    cleanup.require_attempt(attempt)?;
    fixture_bound(admitted)?;
    build_inner(admitted, functions, operations, cleanup).map_err(|error| attempt.fail(error))
}

fn build_inner(
    admitted: &AdmittedAttempt<'_, '_>,
    functions: &[PlanFunction],
    operations: &[PlanOperation],
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<Vec<ColorFreeFact>, ExecutionError> {
    let attempt = admitted.attempt();
    let contract = admitted.contract();
    attempt.work(1)?;
    let count = contract
        .functions()
        .len()
        .checked_add(contract.sites().len())
        .ok_or_else(|| mismatch(attempt))?;
    attempt.work(1)?;
    if count > MAX_OPERATIONS {
        return Err(mismatch(attempt));
    }
    attempt.work(1)?;
    if count != operations.len() {
        return Err(mismatch(attempt));
    }
    let fuel_charge = u8::try_from(contract.schema().fuel_unit())
        .ok()
        .filter(|&fuel| fuel == 1)
        .ok_or_else(|| mismatch(attempt))?;
    let mut facts = Vec::new();
    cleanup.reserve_allocation(1)?;
    attempt.reserve_vec(&mut facts, count, cleanup)?;
    for (index, operation) in operations.iter().enumerate() {
        attempt.work(1)?;
        // A duplicate source key or contract-site ordinal cannot be disguised
        // by giving the second row a different table position.
        for preceding in &facts {
            attempt.work(1)?;
            let preceding: &ColorFreeFact = preceding;
            if preceding.function != operation.function {
                continue;
            }
            attempt.work(1)?;
            if preceding.block != operation.block {
                continue;
            }
            attempt.work(1)?;
            if preceding.statement != operation.statement {
                continue;
            }
            attempt.work(1)?;
            if preceding.role != operation.role {
                continue;
            }
            attempt.work(1)?;
            if preceding.contract_site == operation.contract_site {
                return Err(mismatch(attempt));
            }
        }
        let mut matching_function = None;
        for function in functions {
            attempt.work(1)?;
            if function.id == operation.function && matching_function.replace(function).is_some() {
                return Err(mismatch(attempt));
            }
        }
        let function = matching_function.ok_or_else(|| mismatch(attempt))?;
        let (kind, task_origin) = if operation.role == PlanRole::Entry {
            attempt.work(1)?;
            if operation.statement != usize::MAX {
                return Err(mismatch(attempt));
            }
            attempt.work(1)?;
            if operation.contract_site.is_some() {
                return Err(mismatch(attempt));
            }
            attempt.work(1)?;
            if operation.block != function.entry {
                return Err(mismatch(attempt));
            }
            attempt.work(1)?;
            if operation.expression.is_some() {
                return Err(mismatch(attempt));
            }
            attempt.work(1)?;
            let source_function = contract
                .executable
                .program
                .functions()
                .get(operation.function.0)
                .ok_or_else(|| mismatch(attempt))?;
            attempt.work(1)?;
            if source_function.id() != operation.function {
                return Err(mismatch(attempt));
            }
            attempt.work(1)?;
            let source_function = source_function
                .as_ordinary()
                .ok_or_else(|| mismatch(attempt))?;
            attempt.work(1)?;
            let parameters = u8::try_from(source_function.parameters.len())
                .ok()
                .filter(|&count| count <= 1)
                .ok_or_else(|| mismatch(attempt))?;
            attempt.work(1)?;
            let parameter = source_function.parameters.first().copied();
            attempt.work(1)?;
            (
                FactKind::Entry {
                    entry: function.entry,
                    parameters,
                    parameter,
                },
                if operation.function == attempt.root() {
                    TaskOriginRule::RootBoundary
                } else {
                    TaskOriginRule::InheritCaller
                },
            )
        } else {
            let mut matching_block = None;
            for block in &function.blocks {
                attempt.work(1)?;
                if block.id == operation.block && matching_block.replace(block).is_some() {
                    return Err(mismatch(attempt));
                }
            }
            let block = matching_block.ok_or_else(|| mismatch(attempt))?;
            attempt.work(1)?;
            let source_context = match operation.statement.cmp(&block.statements.len()) {
                std::cmp::Ordering::Less => TaskOriginRule::Statement,
                std::cmp::Ordering::Equal => TaskOriginRule::Block,
                std::cmp::Ordering::Greater => return Err(mismatch(attempt)),
            };
            let kind = match operation.role {
                PlanRole::Statement => {
                    attempt.work(1)?;
                    match block
                        .statements
                        .get(operation.statement)
                        .ok_or_else(|| mismatch(attempt))?
                    {
                        Statement::Let {
                            local, initializer, ..
                        } => {
                            attempt.work(1)?;
                            FactKind::Let {
                                local: *local,
                                initializer_type: initializer.ty,
                            }
                        }
                        Statement::CopyFieldAssign {
                            owner,
                            record,
                            field,
                            ..
                        } => FactKind::CopyFieldAssign {
                            owner: *owner,
                            record: *record,
                            field: *field,
                        },
                        _ => return Err(mismatch(attempt)),
                    }
                }
                PlanRole::Terminator if operation.statement == block.statements.len() => {
                    attempt.work(1)?;
                    match &block.terminator {
                        Terminator::Goto { target } => FactKind::Goto { target: *target },
                        Terminator::Branch {
                            then_target,
                            else_target,
                            ..
                        } => FactKind::Branch {
                            then_target: *then_target,
                            else_target: *else_target,
                        },
                        Terminator::Return { .. } => FactKind::Return,
                        _ => return Err(mismatch(attempt)),
                    }
                }
                PlanRole::Expression => {
                    let expression = operation
                        .expression
                        .as_ref()
                        .ok_or_else(|| mismatch(attempt))?;
                    candidate_expression_kind(attempt, expression)?
                }
                _ => return Err(mismatch(attempt)),
            };
            (kind, source_context)
        };
        let (parent_operation, operand_ordinal, operand_arity) =
            if operation.role == PlanRole::Entry {
                (None, None, 0)
            } else if operation.role == PlanRole::Expression {
                let mut parent = None;
                for (parent_index, candidate) in operations.iter().enumerate() {
                    attempt.work(1)?;
                    for (ordinal, &child) in candidate.children.iter().enumerate() {
                        attempt.work(1)?;
                        if child == index {
                            let ordinal = u8::try_from(ordinal).map_err(|_| mismatch(attempt))?;
                            let arity = u8::try_from(candidate.children.len())
                                .map_err(|_| mismatch(attempt))?;
                            if parent.replace((parent_index, ordinal, arity)).is_some() {
                                return Err(mismatch(attempt));
                            }
                        }
                    }
                }
                let (parent, ordinal, arity) = parent.ok_or_else(|| mismatch(attempt))?;
                attempt.work(1)?;
                if parent >= index {
                    return Err(mismatch(attempt));
                }
                attempt.work(1)?;
                if arity == 0 {
                    return Err(mismatch(attempt));
                }
                attempt.work(1)?;
                if arity > 2 {
                    return Err(mismatch(attempt));
                }
                (
                    Some(u32::try_from(parent).map_err(|_| mismatch(attempt))?),
                    Some(ordinal),
                    arity,
                )
            } else {
                let mut entry = None;
                for (entry_index, candidate) in operations.iter().enumerate() {
                    attempt.work(1)?;
                    if candidate.role == PlanRole::Entry {
                        attempt.work(1)?;
                        if candidate.function != operation.function {
                            continue;
                        }
                        if entry.replace(entry_index).is_some() {
                            return Err(mismatch(attempt));
                        }
                    }
                }
                let entry = entry.ok_or_else(|| mismatch(attempt))?;
                if entry >= index {
                    return Err(mismatch(attempt));
                }
                (
                    Some(u32::try_from(entry).map_err(|_| mismatch(attempt))?),
                    None,
                    0,
                )
            };
        let structural_depth = if operation.role == PlanRole::Expression {
            let parent = usize::try_from(parent_operation.ok_or_else(|| mismatch(attempt))?)
                .map_err(|_| mismatch(attempt))?;
            attempt.work(1)?;
            facts
                .get(parent)
                .ok_or_else(|| mismatch(attempt))?
                .structural_depth
                .checked_add(1)
                .filter(|&depth| depth <= 64)
                .ok_or_else(|| mismatch(attempt))?
        } else {
            0
        };
        let depth_gate = match operation.role {
            PlanRole::Entry => DepthGate::Call,
            PlanRole::Expression => DepthGate::Expression,
            PlanRole::Statement | PlanRole::Terminator => DepthGate::None,
        };
        attempt.work(1)?;
        if matches!(operation.role, PlanRole::Expression) != operation.expression.is_some() {
            return Err(mismatch(attempt));
        }
        attempt.work(1)?;
        facts.push(ColorFreeFact {
            request_id: attempt.request_identity(),
            attempt_id: attempt.identity(),
            root: attempt.root(),
            executable: contract.executable as *const CheckedExecutable,
            operation: u32::try_from(index).map_err(|_| mismatch(attempt))?,
            function: operation.function,
            block: operation.block,
            statement: operation.statement,
            role: operation.role,
            contract_site: operation.contract_site,
            origin: operation.origin,
            origin_kind: operation.origin_kind,
            parent_operation,
            operand_ordinal,
            operand_arity,
            structural_depth,
            depth_gate,
            task_origin,
            fuel_charge,
            responsibility: Responsibility::Generated,
            ty: operation
                .expression
                .as_ref()
                .map(|expression| expression.ty),
            kind,
            returns_from_function: matches!(kind, FactKind::Return),
        });
    }
    attempt.work(1)?;
    if facts.len() != count {
        return Err(mismatch(attempt));
    }
    Ok(facts)
}

fn candidate_expression_kind(
    attempt: &Attempt<'_>,
    expression: &TypedExpr,
) -> Result<FactKind, ExecutionError> {
    attempt.work(1)?;
    Ok(match &expression.kind {
        ExprKind::BoolLiteral(value) => FactKind::BoolLiteral(*value),
        ExprKind::IntegerLiteral(value) => FactKind::IntegerLiteral(*value),
        ExprKind::FormedRangeLiteral(value) => FactKind::FormedRangeLiteral(*value),
        ExprKind::Parameter(id) => FactKind::Parameter(*id),
        ExprKind::Local(id) => FactKind::Local(*id),
        ExprKind::CopyFieldRead {
            owner,
            record,
            field,
        } => FactKind::CopyFieldRead {
            owner: *owner,
            record: *record,
            field: *field,
        },
        ExprKind::RecordConstruct { record, fields } => {
            let [first, second] = fields.as_slice() else {
                return Err(mismatch(attempt));
            };
            attempt.work(1)?;
            attempt.work(1)?;
            FactKind::RecordConstruct {
                record: *record,
                fields: [first.field, second.field],
            }
        }
        ExprKind::Call {
            function,
            arguments,
        } if arguments.len() <= 1 => FactKind::Call {
            callee: *function,
            arguments: u8::try_from(arguments.len()).map_err(|_| mismatch(attempt))?,
        },
        ExprKind::Binary { op, .. } => FactKind::Binary { op: *op },
        _ => return Err(mismatch(attempt)),
    })
}

/// Checker reads only retained original MIR and Contract sites. No operation
/// slice, proposed CFG table, producer classification, or expected fact table
/// enters its derivation; a single cursor compares each exact row in order.
pub(super) fn validate(
    admitted: &AdmittedAttempt<'_, '_>,
    facts: &[ColorFreeFact],
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    cleanup.require_attempt(attempt)?;
    fixture_bound(admitted)?;
    // Source and row/key visits are charged at their reached site. A crossed
    // fact fails in this attempt's checker; this code has no handle capable
    // of debiting or poisoning the foreign request or attempt.
    validate_inner(admitted, facts).map_err(|error| attempt.fail(error))
}

struct OriginalCursor<'a, 's, 'c> {
    admitted: &'c AdmittedAttempt<'a, 's>,
    facts: &'c [ColorFreeFact],
    row: usize,
    site: usize,
}
#[derive(Clone, Copy)]
struct SourceContext {
    function: FunctionId,
    block: BasicBlockId,
    statement: usize,
    origin_kind: OriginKind,
    task_origin: TaskOriginRule,
}
struct SourceRow {
    context: SourceContext,
    role: PlanRole,
    origin: Span,
    kind: FactKind,
    ty: Option<ExprType>,
    parent_operation: Option<u32>,
    operand_ordinal: Option<u8>,
    operand_arity: u8,
    structural_depth: u8,
}
impl OriginalCursor<'_, '_, '_> {
    fn attempt(&self) -> &Attempt<'_> {
        self.admitted.attempt()
    }

    fn emit(&mut self, row: SourceRow) -> Result<u32, ExecutionError> {
        let attempt = self.admitted.attempt();
        let SourceRow {
            context,
            role,
            origin,
            kind,
            ty,
            parent_operation,
            operand_ordinal,
            operand_arity,
            structural_depth,
        } = row;
        let SourceContext {
            function,
            block,
            statement,
            origin_kind,
            task_origin,
        } = context;
        attempt.work(1)?;
        let index = self.row;
        let actual = self.facts.get(index).ok_or_else(|| mismatch(attempt))?;
        let contract_site = if role == PlanRole::Entry {
            None
        } else {
            attempt.work(1)?;
            let site = self
                .admitted
                .contract()
                .sites()
                .get(self.site)
                .ok_or_else(|| mismatch(attempt))?;
            let expected_role = match role {
                PlanRole::Statement => super::super::contract::Role::Statement,
                PlanRole::Terminator => super::super::contract::Role::Terminator,
                PlanRole::Expression => super::super::contract::Role::Expression,
                PlanRole::Entry => unreachable!(),
            };
            attempt.work(1)?;
            if site.function != function {
                return Err(mismatch(attempt));
            }
            attempt.work(1)?;
            if site.block != block {
                return Err(mismatch(attempt));
            }
            attempt.work(1)?;
            if site.statement != statement {
                return Err(mismatch(attempt));
            }
            attempt.work(1)?;
            if site.role != expected_role {
                return Err(mismatch(attempt));
            }
            attempt.work(1)?;
            if site.origin != origin {
                return Err(mismatch(attempt));
            }
            attempt.work(1)?;
            if site.ordinal != self.site {
                return Err(mismatch(attempt));
            }
            self.site = self.site.checked_add(1).ok_or_else(|| mismatch(attempt))?;
            Some(site.ordinal)
        };
        let expected = ColorFreeFact {
            request_id: attempt.request_identity(),
            attempt_id: attempt.identity(),
            root: attempt.root(),
            executable: self.admitted.contract().executable as *const CheckedExecutable,
            operation: u32::try_from(index).map_err(|_| mismatch(attempt))?,
            function,
            block,
            statement,
            role,
            contract_site,
            origin,
            origin_kind,
            parent_operation,
            operand_ordinal,
            operand_arity,
            structural_depth,
            depth_gate: match role {
                PlanRole::Entry => DepthGate::Call,
                PlanRole::Expression => DepthGate::Expression,
                PlanRole::Statement | PlanRole::Terminator => DepthGate::None,
            },
            task_origin,
            fuel_charge: u8::try_from(self.admitted.contract().schema().fuel_unit())
                .ok()
                .filter(|&fuel| fuel == 1)
                .ok_or_else(|| mismatch(attempt))?,
            responsibility: Responsibility::Generated,
            ty,
            kind,
            returns_from_function: matches!(kind, FactKind::Return),
        };
        compare_fact(attempt, actual, &expected)?;
        self.row = self.row.checked_add(1).ok_or_else(|| mismatch(attempt))?;
        Ok(expected.operation)
    }

    fn expression(
        &mut self,
        context: SourceContext,
        source: &TypedExpr,
        parent: u32,
        ordinal: u8,
        arity: u8,
        depth: u8,
    ) -> Result<(), ExecutionError> {
        let attempt = self.admitted.attempt();
        attempt.work(1)?;
        if depth == 0 {
            return Err(mismatch(attempt));
        }
        attempt.work(1)?;
        if depth > 64 {
            return Err(mismatch(attempt));
        }
        let kind = original_expression_kind(attempt, source)?;
        let row = self.emit(SourceRow {
            context,
            role: PlanRole::Expression,
            origin: source.span,
            kind,
            ty: Some(source.ty),
            parent_operation: Some(parent),
            operand_ordinal: Some(ordinal),
            operand_arity: arity,
            structural_depth: depth,
        })?;
        let next = depth
            .checked_add(1)
            .ok_or_else(|| mismatch(self.attempt()))?;
        match &source.kind {
            ExprKind::RecordConstruct { fields, .. } => {
                if fields.len() != 2 {
                    return Err(mismatch(self.attempt()));
                }
                for (index, field) in fields.iter().enumerate() {
                    self.attempt().work(1)?;
                    self.expression(
                        context,
                        &field.value,
                        row,
                        u8::try_from(index).map_err(|_| mismatch(self.attempt()))?,
                        2,
                        next,
                    )?;
                }
            }
            ExprKind::Call { arguments, .. } => {
                if arguments.len() > 1 {
                    return Err(mismatch(self.attempt()));
                }
                for (index, argument) in arguments.iter().enumerate() {
                    self.attempt().work(1)?;
                    self.expression(
                        context,
                        argument,
                        row,
                        u8::try_from(index).map_err(|_| mismatch(self.attempt()))?,
                        u8::try_from(arguments.len()).map_err(|_| mismatch(self.attempt()))?,
                        next,
                    )?;
                }
            }
            ExprKind::Binary { left, right, .. } => {
                self.expression(context, left, row, 0, 2, next)?;
                self.expression(context, right, row, 1, 2, next)?;
            }
            ExprKind::BoolLiteral(_)
            | ExprKind::IntegerLiteral(_)
            | ExprKind::FormedRangeLiteral(_)
            | ExprKind::Parameter(_)
            | ExprKind::Local(_)
            | ExprKind::CopyFieldRead { .. } => (),
            _ => return Err(mismatch(self.attempt())),
        }
        Ok(())
    }
}

fn original_expression_kind(
    attempt: &Attempt<'_>,
    source: &TypedExpr,
) -> Result<FactKind, ExecutionError> {
    attempt.work(1)?;
    Ok(match &source.kind {
        ExprKind::BoolLiteral(value) => FactKind::BoolLiteral(*value),
        ExprKind::IntegerLiteral(value) => FactKind::IntegerLiteral(*value),
        ExprKind::FormedRangeLiteral(value) => FactKind::FormedRangeLiteral(*value),
        ExprKind::Parameter(id) => FactKind::Parameter(*id),
        ExprKind::Local(id) => FactKind::Local(*id),
        ExprKind::CopyFieldRead {
            owner,
            record,
            field,
        } => FactKind::CopyFieldRead {
            owner: *owner,
            record: *record,
            field: *field,
        },
        ExprKind::RecordConstruct { record, fields } => {
            if fields.len() != 2 {
                return Err(mismatch(attempt));
            }
            attempt.work(1)?;
            let left = fields[0].field;
            attempt.work(1)?;
            let right = fields[1].field;
            FactKind::RecordConstruct {
                record: *record,
                fields: [left, right],
            }
        }
        ExprKind::Call {
            function,
            arguments,
        } if arguments.len() <= 1 => FactKind::Call {
            callee: *function,
            arguments: u8::try_from(arguments.len()).map_err(|_| mismatch(attempt))?,
        },
        ExprKind::Binary { op, .. } => FactKind::Binary { op: *op },
        _ => return Err(mismatch(attempt)),
    })
}

// Every fixed row field comparison is paid at its reached site. FactKind is a
// bounded, nonallocating enum; source-field visits are paid in the independent
// classifier before that immediate-payload comparison.
fn compare_fact(
    attempt: &Attempt<'_>,
    actual: &ColorFreeFact,
    expected: &ColorFreeFact,
) -> Result<(), ExecutionError> {
    macro_rules! check {
        ($field:ident) => {
            attempt.work(1)?;
            if actual.$field != expected.$field {
                return Err(mismatch(attempt));
            }
        };
    }
    check!(request_id);
    check!(attempt_id);
    check!(root);
    check!(executable);
    check!(operation);
    check!(function);
    check!(block);
    check!(statement);
    check!(role);
    check!(contract_site);
    check!(origin);
    check!(origin_kind);
    check!(parent_operation);
    check!(operand_ordinal);
    check!(operand_arity);
    check!(structural_depth);
    check!(depth_gate);
    check!(task_origin);
    check!(fuel_charge);
    check!(responsibility);
    check!(ty);
    check!(kind);
    check!(returns_from_function);
    Ok(())
}

fn validate_inner(
    admitted: &AdmittedAttempt<'_, '_>,
    facts: &[ColorFreeFact],
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    let contract = admitted.contract();
    attempt.work(1)?;
    let count = contract
        .functions()
        .len()
        .checked_add(contract.sites().len())
        .ok_or_else(|| mismatch(attempt))?;
    attempt.work(1)?;
    if count > MAX_OPERATIONS {
        return Err(mismatch(attempt));
    }
    attempt.work(1)?;
    if facts.len() != count {
        return Err(mismatch(attempt));
    }
    let mut cursor = OriginalCursor {
        admitted,
        facts,
        row: 0,
        site: 0,
    };
    for &function in contract.functions() {
        attempt.work(1)?;
        let original = contract
            .executable
            .function_with_work(function, || attempt.work(1))?;
        attempt.work(1)?;
        let source_function = contract
            .executable
            .program
            .functions()
            .get(function.0)
            .ok_or_else(|| mismatch(attempt))?;
        attempt.work(1)?;
        if source_function.id() != function {
            return Err(mismatch(attempt));
        }
        attempt.work(1)?;
        if source_function.as_ordinary().is_none() {
            return Err(mismatch(attempt));
        }
        attempt.work(1)?;
        let source_parameters = source_function
            .as_ordinary()
            .ok_or_else(|| mismatch(attempt))?;
        attempt.work(1)?;
        let parameters = u8::try_from(source_parameters.parameters.len())
            .ok()
            .filter(|&count| count <= 1)
            .ok_or_else(|| mismatch(attempt))?;
        attempt.work(1)?;
        let parameter = source_parameters.parameters.first().copied();
        attempt.work(1)?;
        let entry = cursor.emit(SourceRow {
            context: SourceContext {
                function,
                block: original.entry(),
                statement: usize::MAX,
                origin_kind: OriginKind::FunctionBoundary,
                task_origin: if function == attempt.root() {
                    TaskOriginRule::RootBoundary
                } else {
                    TaskOriginRule::InheritCaller
                },
            },
            role: PlanRole::Entry,
            origin: source_function.span(),
            kind: FactKind::Entry {
                entry: original.entry(),
                parameters,
                parameter,
            },
            ty: None,
            parent_operation: None,
            operand_ordinal: None,
            operand_arity: 0,
            structural_depth: 0,
        })?;
        for (block, body) in original.blocks() {
            attempt.work(1)?;
            let source_origin = contract
                .executable
                .origin_with_work(function, block, || attempt.work(1))?;
            for (statement, row) in body.statements().iter().enumerate() {
                attempt.work(1)?;
                let (span, kind, value) = match row {
                    Statement::Let {
                        local,
                        initializer,
                        span,
                    } => {
                        attempt.work(1)?;
                        (
                            *span,
                            FactKind::Let {
                                local: *local,
                                initializer_type: initializer.ty,
                            },
                            initializer,
                        )
                    }
                    Statement::CopyFieldAssign {
                        owner,
                        record,
                        field,
                        value,
                        span,
                        ..
                    } => (
                        *span,
                        FactKind::CopyFieldAssign {
                            owner: *owner,
                            record: *record,
                            field: *field,
                        },
                        value,
                    ),
                    _ => return Err(mismatch(attempt)),
                };
                let context = SourceContext {
                    function,
                    block,
                    statement,
                    origin_kind: source_origin.kind,
                    task_origin: TaskOriginRule::Statement,
                };
                let parent = cursor.emit(SourceRow {
                    context,
                    role: PlanRole::Statement,
                    origin: span,
                    kind,
                    ty: None,
                    parent_operation: Some(entry),
                    operand_ordinal: None,
                    operand_arity: 0,
                    structural_depth: 0,
                })?;
                cursor.expression(context, value, parent, 0, 1, 1)?;
            }
            let statement = body.statements().len();
            attempt.work(1)?;
            let (kind, value) = match body.terminator() {
                Terminator::Goto { target } => (FactKind::Goto { target: *target }, None),
                Terminator::Branch {
                    condition,
                    then_target,
                    else_target,
                } => (
                    FactKind::Branch {
                        then_target: *then_target,
                        else_target: *else_target,
                    },
                    Some(condition),
                ),
                Terminator::Return { value } => (FactKind::Return, Some(value)),
                _ => return Err(mismatch(attempt)),
            };
            let context = SourceContext {
                function,
                block,
                statement,
                origin_kind: source_origin.kind,
                task_origin: TaskOriginRule::Block,
            };
            let parent = cursor.emit(SourceRow {
                context,
                role: PlanRole::Terminator,
                origin: source_origin.span,
                kind,
                ty: None,
                parent_operation: Some(entry),
                operand_ordinal: None,
                operand_arity: 0,
                structural_depth: 0,
            })?;
            if let Some(value) = value {
                cursor.expression(context, value, parent, 0, 1, 1)?;
            }
        }
    }
    attempt.work(1)?;
    if cursor.row != count {
        return Err(mismatch(attempt));
    }
    attempt.work(1)?;
    if cursor.site != contract.sites().len() {
        return Err(mismatch(attempt));
    }
    // The one-unit-short control reaches this final successful exhaustion
    // debit only after both original-MIR and Contract cursors are reconciled.
    attempt.work(1)?;
    Ok(())
}
