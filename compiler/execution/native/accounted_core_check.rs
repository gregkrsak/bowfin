//! Independent, metered correspondence of a private construction core to the
//! original retained MIR. Passing this check does not mint plan authority.
use super::super::*;
use super::plan::{PlanBlock, PlanFunction, PlanOperation, PlanRole};
use crate::{
    hir::{ExprKind, TypedExpr},
    mir::{BasicBlockId, OriginKind, Statement, Terminator},
};

fn mismatch(attempt: &super::fixture::Attempt<'_>) -> ExecutionError {
    attempt.fail(ExecutionError::integrity(
        "N1 accounted core correspondence",
    ))
}

// This comparison deliberately does not use the producer's expression walker
// or derived PartialEq: the latter would visit nested source without a debit.
fn expression_equal(
    attempt: &super::fixture::Attempt<'_>,
    source: &TypedExpr,
    candidate: &TypedExpr,
    depth: usize,
) -> Result<bool, ExecutionError> {
    attempt.work(1)?;
    if depth >= 64 {
        return Err(mismatch(attempt));
    }
    if source.ty != candidate.ty || source.span != candidate.span {
        return Ok(false);
    }
    let same = match (&source.kind, &candidate.kind) {
        (ExprKind::BoolLiteral(a), ExprKind::BoolLiteral(b)) => a == b,
        (ExprKind::IntegerLiteral(a), ExprKind::IntegerLiteral(b)) => a == b,
        (ExprKind::FormedRangeLiteral(a), ExprKind::FormedRangeLiteral(b)) => a == b,
        (ExprKind::Parameter(a), ExprKind::Parameter(b)) => a == b,
        (ExprKind::Local(a), ExprKind::Local(b)) => a == b,
        (
            ExprKind::CopyFieldRead {
                owner: ao,
                record: ar,
                field: af,
            },
            ExprKind::CopyFieldRead {
                owner: bo,
                record: br,
                field: bf,
            },
        ) => ao == bo && ar == br && af == bf,
        (
            ExprKind::RecordConstruct {
                record: ar,
                fields: a,
            },
            ExprKind::RecordConstruct {
                record: br,
                fields: b,
            },
        ) => {
            if ar != br || a.len() != b.len() || a.len() > 2 {
                return Ok(false);
            }
            for (source_field, candidate_field) in a.iter().zip(b) {
                attempt.work(1)?;
                if source_field.field != candidate_field.field
                    || source_field.span != candidate_field.span
                    || !expression_equal(
                        attempt,
                        &source_field.value,
                        &candidate_field.value,
                        depth + 1,
                    )?
                {
                    return Ok(false);
                }
            }
            true
        }
        (
            ExprKind::Call {
                function: af,
                arguments: a,
            },
            ExprKind::Call {
                function: bf,
                arguments: b,
            },
        ) => {
            if af != bf || a.len() != b.len() || a.len() > 1 {
                return Ok(false);
            }
            for (source_argument, candidate_argument) in a.iter().zip(b) {
                attempt.work(1)?;
                if !expression_equal(attempt, source_argument, candidate_argument, depth + 1)? {
                    return Ok(false);
                }
            }
            true
        }
        (
            ExprKind::Binary {
                op: ao,
                left: al,
                right: ar,
            },
            ExprKind::Binary {
                op: bo,
                left: bl,
                right: br,
            },
        ) => {
            ao == bo
                && expression_equal(attempt, al, bl, depth + 1)?
                && expression_equal(attempt, ar, br, depth + 1)?
        }
        _ => false,
    };
    Ok(same)
}

fn statement_equal(
    attempt: &super::fixture::Attempt<'_>,
    source: &Statement,
    candidate: &Statement,
) -> Result<bool, ExecutionError> {
    attempt.work(1)?;
    match (source, candidate) {
        (
            Statement::Let {
                local: al,
                initializer: av,
                span: aspan,
            },
            Statement::Let {
                local: bl,
                initializer: bv,
                span: bspan,
            },
        ) => Ok(al == bl && aspan == bspan && expression_equal(attempt, av, bv, 0)?),
        (
            Statement::CopyFieldAssign {
                owner: ao,
                record: ar,
                field: af,
                owner_span: aos,
                field_span: afs,
                value: av,
                span: aspan,
            },
            Statement::CopyFieldAssign {
                owner: bo,
                record: br,
                field: bf,
                owner_span: bos,
                field_span: bfs,
                value: bv,
                span: bspan,
            },
        ) => Ok(ao == bo
            && ar == br
            && af == bf
            && aos == bos
            && afs == bfs
            && aspan == bspan
            && expression_equal(attempt, av, bv, 0)?),
        _ => Ok(false),
    }
}

fn terminator_equal(
    attempt: &super::fixture::Attempt<'_>,
    source: &Terminator,
    candidate: &Terminator,
) -> Result<bool, ExecutionError> {
    attempt.work(1)?;
    match (source, candidate) {
        (Terminator::Goto { target: a }, Terminator::Goto { target: b }) => Ok(a == b),
        (
            Terminator::Branch {
                condition: av,
                then_target: at,
                else_target: ae,
            },
            Terminator::Branch {
                condition: bv,
                then_target: bt,
                else_target: be,
            },
        ) => Ok(at == bt && ae == be && expression_equal(attempt, av, bv, 0)?),
        (Terminator::Return { value: a }, Terminator::Return { value: b }) => {
            expression_equal(attempt, a, b, 0)
        }
        _ => Ok(false),
    }
}

struct Cursor<'a, 's, 'c> {
    admitted: &'c super::admit::AdmittedAttempt<'a, 's>,
    operations: &'c [PlanOperation],
    row: usize,
    site: usize,
}
impl Cursor<'_, '_, '_> {
    fn attempt(&self) -> &super::fixture::Attempt<'_> {
        self.admitted.attempt()
    }

    fn row(
        &mut self,
        function: FunctionId,
        block: BasicBlockId,
        statement: usize,
        role: PlanRole,
        span: crate::lexer::Span,
        origin_kind: OriginKind,
        expression: Option<&TypedExpr>,
    ) -> Result<usize, ExecutionError> {
        let attempt = self.admitted.attempt();
        attempt.work(1)?;
        let index = self.row;
        let candidate = self
            .operations
            .get(index)
            .ok_or_else(|| mismatch(attempt))?;
        if candidate.function != function
            || candidate.block != block
            || candidate.statement != statement
            || candidate.role != role
            || candidate.origin != span
            || candidate.origin_kind != origin_kind
        {
            return Err(mismatch(attempt));
        }
        match (expression, candidate.expression.as_ref()) {
            (Some(source), Some(actual)) if expression_equal(attempt, source, actual, 0)? => (),
            (None, None) => (),
            _ => return Err(mismatch(attempt)),
        }
        if role == PlanRole::Entry {
            if candidate.contract_site.is_some() {
                return Err(mismatch(attempt));
            }
        } else {
            attempt.work(1)?;
            let source_site = self
                .admitted
                .contract()
                .sites()
                .get(self.site)
                .ok_or_else(|| mismatch(attempt))?;
            let source_role = match role {
                PlanRole::Statement => super::super::contract::Role::Statement,
                PlanRole::Terminator => super::super::contract::Role::Terminator,
                PlanRole::Expression => super::super::contract::Role::Expression,
                PlanRole::Entry => unreachable!(),
            };
            if source_site.function != function
                || source_site.block != block
                || source_site.statement != statement
                || source_site.role != source_role
                || source_site.origin != span
                || source_site.ordinal != self.site
                || candidate.contract_site != Some(self.site)
            {
                return Err(mismatch(attempt));
            }
            self.site = self.site.checked_add(1).ok_or_else(|| mismatch(attempt))?;
        }
        self.row = self.row.checked_add(1).ok_or_else(|| mismatch(attempt))?;
        Ok(index)
    }

    fn expression(
        &mut self,
        function: FunctionId,
        block: BasicBlockId,
        statement: usize,
        origin_kind: OriginKind,
        source: &TypedExpr,
        depth: usize,
    ) -> Result<(), ExecutionError> {
        self.attempt().work(1)?;
        if depth >= 64 {
            return Err(mismatch(self.attempt()));
        }
        let parent = self.row(
            function,
            block,
            statement,
            PlanRole::Expression,
            source.span,
            origin_kind,
            Some(source),
        )?;
        let mut children = [0usize; 2];
        let mut count = 0usize;
        match &source.kind {
            ExprKind::RecordConstruct { fields, .. } if fields.len() == 2 => {
                for field in fields {
                    self.attempt().work(1)?;
                    children[count] = self.row;
                    count += 1;
                    self.expression(
                        function,
                        block,
                        statement,
                        origin_kind,
                        &field.value,
                        depth + 1,
                    )?;
                }
            }
            ExprKind::Call { arguments, .. } if arguments.len() <= 1 => {
                for argument in arguments {
                    self.attempt().work(1)?;
                    children[count] = self.row;
                    count += 1;
                    self.expression(function, block, statement, origin_kind, argument, depth + 1)?;
                }
            }
            ExprKind::Binary { left, right, .. } => {
                children[0] = self.row;
                self.expression(function, block, statement, origin_kind, left, depth + 1)?;
                children[1] = self.row;
                self.expression(function, block, statement, origin_kind, right, depth + 1)?;
                count = 2;
            }
            ExprKind::BoolLiteral(_)
            | ExprKind::IntegerLiteral(_)
            | ExprKind::FormedRangeLiteral(_)
            | ExprKind::Parameter(_)
            | ExprKind::Local(_)
            | ExprKind::CopyFieldRead { .. } => (),
            _ => return Err(mismatch(self.attempt())),
        }
        self.attempt().work(1)?;
        if self.operations[parent].children.as_slice() != &children[..count] {
            return Err(mismatch(self.attempt()));
        }
        Ok(())
    }

    fn unary_child(
        &mut self,
        parent: usize,
        function: FunctionId,
        block: BasicBlockId,
        statement: usize,
        origin_kind: OriginKind,
        source: &TypedExpr,
    ) -> Result<(), ExecutionError> {
        let child = self.row;
        self.attempt().work(1)?;
        if self.operations[parent].children.as_slice() != [child] {
            return Err(mismatch(self.attempt()));
        }
        self.expression(function, block, statement, origin_kind, source, 0)
    }
}

/// Structural proof only. The caller must separately bind the candidate's
/// owner identity; slices with matching contents cannot prove provenance.
pub(super) fn validate(
    admitted: &super::admit::AdmittedAttempt<'_, '_>,
    functions: &[PlanFunction],
    operations: &[PlanOperation],
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    let contract = admitted.contract();
    attempt.require_executable(contract.executable)?;
    if contract.entry() != attempt.root() {
        return Err(ExecutionError::integrity("N1 foreign core root"));
    }
    attempt.work(1)?;
    let expected_rows = contract
        .functions()
        .len()
        .checked_add(contract.sites().len())
        .filter(|&count| count <= 64)
        .ok_or_else(|| mismatch(attempt))?;
    if functions.len() != contract.functions().len() || operations.len() != expected_rows {
        return Err(mismatch(attempt));
    }
    let mut cursor = Cursor {
        admitted,
        operations,
        row: 0,
        site: 0,
    };
    for (planned, &id) in functions.iter().zip(contract.functions()) {
        attempt.work(1)?;
        let mut match_index = None;
        for (index, original) in contract.executable.mir.functions().iter().enumerate() {
            attempt.work(1)?;
            if original.function() == id {
                if match_index.is_some() {
                    return Err(mismatch(attempt));
                }
                match_index = Some(index);
            }
        }
        let index = match_index.ok_or_else(|| mismatch(attempt))?;
        let original = &contract.executable.mir.functions()[index];
        let blocks = original.blocks();
        if planned.id != id
            || planned.entry != original.entry()
            || planned.blocks.len() != blocks.len()
        {
            return Err(mismatch(attempt));
        }
        attempt.work(1)?;
        let source_function = contract
            .executable
            .program
            .functions()
            .get(id.0)
            .ok_or_else(|| mismatch(attempt))?;
        if source_function.id() != id || source_function.as_ordinary().is_none() {
            return Err(mismatch(attempt));
        }
        let entry_span = source_function.span();
        let entry = cursor.row(
            id,
            original.entry(),
            usize::MAX,
            PlanRole::Entry,
            entry_span,
            OriginKind::FunctionBoundary,
            None,
        )?;
        attempt.work(1)?;
        if !operations[entry].children.is_empty() {
            return Err(mismatch(attempt));
        }
        for (block_index, (block_id, source_block)) in blocks.enumerate() {
            attempt.work(1)?;
            let candidate_block: &PlanBlock = planned
                .blocks
                .get(block_index)
                .ok_or_else(|| mismatch(attempt))?;
            attempt.work(1)?;
            let source_origin = contract
                .executable
                .origins
                .get(index)
                .and_then(|rows| rows.get(block_index))
                .copied()
                .ok_or_else(|| mismatch(attempt))?;
            if candidate_block.id != block_id
                || candidate_block.origin != source_origin
                || candidate_block.statements.len() != source_block.statements().len()
            {
                return Err(mismatch(attempt));
            }
            for (statement_index, source_statement) in source_block.statements().iter().enumerate()
            {
                attempt.work(1)?;
                let candidate_statement = candidate_block
                    .statements
                    .get(statement_index)
                    .ok_or_else(|| mismatch(attempt))?;
                if !statement_equal(attempt, source_statement, candidate_statement)? {
                    return Err(mismatch(attempt));
                }
                let (span, value) = match source_statement {
                    Statement::Let {
                        span, initializer, ..
                    } => (*span, initializer),
                    Statement::CopyFieldAssign { span, value, .. } => (*span, value),
                    _ => return Err(mismatch(attempt)),
                };
                let parent = cursor.row(
                    id,
                    block_id,
                    statement_index,
                    PlanRole::Statement,
                    span,
                    source_origin.kind,
                    None,
                )?;
                cursor.unary_child(
                    parent,
                    id,
                    block_id,
                    statement_index,
                    source_origin.kind,
                    value,
                )?;
            }
            if !terminator_equal(
                attempt,
                source_block.terminator(),
                &candidate_block.terminator,
            )? {
                return Err(mismatch(attempt));
            }
            let terminator_index = source_block.statements().len();
            let parent = cursor.row(
                id,
                block_id,
                terminator_index,
                PlanRole::Terminator,
                source_origin.span,
                source_origin.kind,
                None,
            )?;
            match source_block.terminator() {
                Terminator::Branch { condition, .. } => cursor.unary_child(
                    parent,
                    id,
                    block_id,
                    terminator_index,
                    source_origin.kind,
                    condition,
                )?,
                Terminator::Return { value } => cursor.unary_child(
                    parent,
                    id,
                    block_id,
                    terminator_index,
                    source_origin.kind,
                    value,
                )?,
                Terminator::Goto { .. } => {
                    attempt.work(1)?;
                    if !operations[parent].children.is_empty() {
                        return Err(mismatch(attempt));
                    }
                }
                _ => return Err(mismatch(attempt)),
            }
        }
    }
    // The final accounted cut observes both exhausted streams. A matching
    // prefix cannot hide an extra row or an omitted contract site.
    attempt.work(1)?;
    if cursor.row != operations.len() || cursor.site != contract.sites().len() {
        return Err(mismatch(attempt));
    }
    Ok(())
}
