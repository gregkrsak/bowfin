//! Structural correspondence to retained approved MIR, walked independently.
//! This check is not the complete NativePlanV1/event/geometry validation and
//! must never alone confer permission to emit or execute native code.
use super::super::*;
use super::plan::{NativePlanV1, PlanOperation, PlanRole};
use crate::{
    hir::{ExprKind, TypedExpr},
    mir::{BasicBlockId, Statement, Terminator},
};

fn mismatch() -> ExecutionError {
    ExecutionError::integrity("N1 plan correspondence")
}

pub(super) type SourceWork<'a> = &'a dyn Fn(usize) -> Result<(), ExecutionError>;

fn no_work(_: usize) -> Result<(), ExecutionError> {
    Ok(())
}

pub(super) fn source_function<'a>(
    plan: &NativePlanV1<'a>,
    id: FunctionId,
    work: SourceWork<'_>,
) -> Result<&'a crate::mir::MirFunction, ExecutionError> {
    plan.executable.function_with_work(id, || work(1))
}

pub(super) fn expression_matches(
    candidate: &TypedExpr,
    original: &TypedExpr,
    work: SourceWork<'_>,
) -> Result<bool, ExecutionError> {
    work(1)?;
    if candidate.ty != original.ty || candidate.span != original.span {
        return Ok(false);
    }
    Ok(match (&candidate.kind, &original.kind) {
        (
            ExprKind::RecordConstruct {
                record: a,
                fields: af,
            },
            ExprKind::RecordConstruct {
                record: b,
                fields: bf,
            },
        ) => {
            if a != b || af.len() != bf.len() || bf.len() != 2 {
                return Ok(false);
            }
            for (a, b) in af.iter().zip(bf) {
                work(1)?;
                if a.field != b.field
                    || a.span != b.span
                    || !expression_matches(&a.value, &b.value, work)?
                {
                    return Ok(false);
                }
            }
            true
        }
        (
            ExprKind::Call {
                function: a,
                arguments: aa,
            },
            ExprKind::Call {
                function: b,
                arguments: ba,
            },
        ) => {
            if a != b || aa.len() != ba.len() || ba.len() > 1 {
                return Ok(false);
            }
            for (a, b) in aa.iter().zip(ba) {
                if !expression_matches(a, b, work)? {
                    return Ok(false);
                }
            }
            true
        }
        (
            ExprKind::Binary {
                op: a,
                left: al,
                right: ar,
            },
            ExprKind::Binary {
                op: b,
                left: bl,
                right: br,
            },
        ) => a == b && expression_matches(al, bl, work)? && expression_matches(ar, br, work)?,
        (ExprKind::BoolLiteral(a), ExprKind::BoolLiteral(b)) => a == b,
        (ExprKind::IntegerLiteral(a), ExprKind::IntegerLiteral(b))
        | (ExprKind::FormedRangeLiteral(a), ExprKind::FormedRangeLiteral(b)) => a == b,
        (ExprKind::Parameter(a), ExprKind::Parameter(b)) => a == b,
        (ExprKind::Local(a), ExprKind::Local(b)) => a == b,
        (
            ExprKind::CopyFieldRead {
                owner: a,
                record: ar,
                field: af,
            },
            ExprKind::CopyFieldRead {
                owner: b,
                record: br,
                field: bf,
            },
        ) => a == b && ar == br && af == bf,
        _ => false,
    })
}

fn statement_matches(
    candidate: &Statement,
    original: &Statement,
    work: SourceWork<'_>,
) -> Result<bool, ExecutionError> {
    work(1)?;
    Ok(match (candidate, original) {
        (
            Statement::Let {
                local: a,
                span: asp,
                initializer: av,
            },
            Statement::Let {
                local: b,
                span: bsp,
                initializer: bv,
            },
        ) => a == b && asp == bsp && expression_matches(av, bv, work)?,
        (
            Statement::CopyFieldAssign {
                owner: a,
                record: ar,
                field: af,
                owner_span: aos,
                field_span: afs,
                span: asp,
                value: av,
            },
            Statement::CopyFieldAssign {
                owner: b,
                record: br,
                field: bf,
                owner_span: bos,
                field_span: bfs,
                span: bsp,
                value: bv,
            },
        ) => {
            a == b
                && ar == br
                && af == bf
                && aos == bos
                && afs == bfs
                && asp == bsp
                && expression_matches(av, bv, work)?
        }
        _ => false,
    })
}

fn terminator_matches(
    candidate: &Terminator,
    original: &Terminator,
    work: SourceWork<'_>,
) -> Result<bool, ExecutionError> {
    work(1)?;
    Ok(match (candidate, original) {
        (Terminator::Goto { target: a }, Terminator::Goto { target: b }) => a == b,
        (
            Terminator::Branch {
                condition: a,
                then_target: at,
                else_target: ae,
            },
            Terminator::Branch {
                condition: b,
                then_target: bt,
                else_target: be,
            },
        ) => at == bt && ae == be && expression_matches(a, b, work)?,
        (Terminator::Return { value: a }, Terminator::Return { value: b }) => {
            expression_matches(a, b, work)?
        }
        _ => false,
    })
}
fn compare(
    ops: &[PlanOperation],
    cursor: &mut usize,
    f: FunctionId,
    b: BasicBlockId,
    statement: usize,
    role: PlanRole,
    origin: crate::lexer::Span,
    expression: Option<&TypedExpr>,
    work: SourceWork<'_>,
) -> Result<(), ExecutionError> {
    work(1)?;
    let op = ops.get(*cursor).ok_or_else(mismatch)?;
    if op.function != f
        || op.block != b
        || op.statement != statement
        || op.role != role
        || op.origin != origin
    {
        return Err(mismatch());
    }
    match (op.expression.as_ref(), expression) {
        (Some(candidate), Some(original)) if expression_matches(candidate, original, work)? => (),
        (None, None) => (),
        _ => return Err(mismatch()),
    }
    *cursor += 1;
    Ok(())
}
fn expression(
    ops: &[PlanOperation],
    cursor: &mut usize,
    f: FunctionId,
    b: BasicBlockId,
    statement: usize,
    expr: &TypedExpr,
    work: SourceWork<'_>,
) -> Result<(), ExecutionError> {
    let parent = *cursor;
    compare(
        ops,
        cursor,
        f,
        b,
        statement,
        PlanRole::Expression,
        expr.span,
        Some(expr),
        work,
    )?;
    // FA3 fixes at most two direct semantic operands for every admitted N1
    // expression. Keep this independent walk on the stack; an uncharged Vec
    // allocation here would be outside the future shared validation budget.
    let mut children = [0usize; 2];
    let mut count = 0usize;
    match &expr.kind {
        ExprKind::RecordConstruct { fields, .. } => {
            if fields.len() != 2 {
                return Err(mismatch());
            }
            for field in fields {
                children[count] = *cursor;
                count += 1;
                expression(ops, cursor, f, b, statement, &field.value, work)?;
            }
        }
        ExprKind::Call { arguments, .. } => {
            if arguments.len() > 1 {
                return Err(mismatch());
            }
            for arg in arguments {
                children[count] = *cursor;
                count += 1;
                expression(ops, cursor, f, b, statement, arg, work)?;
            }
        }
        ExprKind::Binary { left, right, .. } => {
            children[count] = *cursor;
            count += 1;
            expression(ops, cursor, f, b, statement, left, work)?;
            children[count] = *cursor;
            count += 1;
            expression(ops, cursor, f, b, statement, right, work)?;
        }
        ExprKind::BoolLiteral(_)
        | ExprKind::IntegerLiteral(_)
        | ExprKind::FormedRangeLiteral(_)
        | ExprKind::Parameter(_)
        | ExprKind::Local(_)
        | ExprKind::CopyFieldRead { .. } => (),
        _ => return Err(mismatch()),
    }
    work(count)?;
    if ops[parent].children.as_slice() != &children[..count] {
        return Err(mismatch());
    }
    Ok(())
}
pub(super) fn structural(plan: &NativePlanV1<'_>) -> Result<(), ExecutionError> {
    // Re-admit the original retained executable, not another emitted plan.
    if !std::ptr::eq(plan.fixture.executable(), plan.executable) {
        return Err(mismatch());
    }
    let contract = super::admit::admit(plan.fixture, plan.root)?;
    structural_from_approval(plan, &contract, &no_work)
}

/// The retained contract was independently admitted and owns its source
/// identity. Rewalk every proposed coordinate and source value without doing
/// another detached Contract extraction.
pub(super) fn structural_approval_accounted(
    plan: &NativePlanV1<'_>,
    retained: &super::super::contract::Contract<'_>,
    budget: &super::compute_join_budget::Budget<'_, '_, '_>,
) -> Result<(), ExecutionError> {
    structural_from_approval(plan, retained, &|units| budget.work(units))
}

fn structural_from_approval(
    plan: &NativePlanV1<'_>,
    contract: &super::super::contract::Contract<'_>,
    work: SourceWork<'_>,
) -> Result<(), ExecutionError> {
    work(1)?;
    if contract.entry() != plan.root
        || !std::ptr::eq(contract.executable, plan.executable)
        || !std::ptr::eq(plan.fixture.executable(), plan.executable)
    {
        return Err(mismatch());
    }
    if plan.functions.len() != contract.functions().len() {
        return Err(mismatch());
    }
    let mut cursor = 0;
    for (planned, &f) in plan.functions.iter().zip(contract.functions()) {
        work(1)?;
        let original = source_function(plan, f, work)?;
        if planned.id != f
            || planned.entry != original.entry()
            || planned.blocks.len() != original.blocks().len()
        {
            return Err(mismatch());
        }
        compare(
            &plan.operations,
            &mut cursor,
            f,
            original.entry(),
            usize::MAX,
            PlanRole::Entry,
            plan.executable.program.function(f).span(),
            None,
            work,
        )?;
        if !plan.operations[cursor - 1].children.is_empty() {
            return Err(mismatch());
        }
        for (pblock, (bid, block)) in planned.blocks.iter().zip(original.blocks()) {
            work(1)?;
            let origin = plan.executable.origin_with_work(f, bid, || work(1))?;
            if pblock.id != bid
                || pblock.origin != origin
                || pblock.statements.len() != block.statements().len()
                || !terminator_matches(&pblock.terminator, block.terminator(), work)?
            {
                return Err(mismatch());
            }
            for (index, (candidate, stmt)) in
                pblock.statements.iter().zip(block.statements()).enumerate()
            {
                if !statement_matches(candidate, stmt, work)? {
                    return Err(mismatch());
                }
                let (span, value) = match stmt {
                    Statement::Let {
                        span, initializer, ..
                    } => (*span, initializer),
                    Statement::CopyFieldAssign { span, value, .. } => (*span, value),
                    _ => return Err(mismatch()),
                };
                compare(
                    &plan.operations,
                    &mut cursor,
                    f,
                    bid,
                    index,
                    PlanRole::Statement,
                    span,
                    None,
                    work,
                )?;
                if plan.operations[cursor - 1].children.as_slice() != [cursor] {
                    return Err(mismatch());
                }
                expression(&plan.operations, &mut cursor, f, bid, index, value, work)?;
            }
            let index = block.statements().len();
            compare(
                &plan.operations,
                &mut cursor,
                f,
                bid,
                index,
                PlanRole::Terminator,
                origin.span,
                None,
                work,
            )?;
            match block.terminator() {
                Terminator::Branch { condition, .. } => {
                    if plan.operations[cursor - 1].children.as_slice() != [cursor] {
                        return Err(mismatch());
                    }
                    expression(
                        &plan.operations,
                        &mut cursor,
                        f,
                        bid,
                        index,
                        condition,
                        work,
                    )?;
                }
                Terminator::Return { value } => {
                    if plan.operations[cursor - 1].children.as_slice() != [cursor] {
                        return Err(mismatch());
                    }
                    expression(&plan.operations, &mut cursor, f, bid, index, value, work)?;
                }
                Terminator::Goto { .. } => {
                    if !plan.operations[cursor - 1].children.is_empty() {
                        return Err(mismatch());
                    }
                }
                _ => return Err(mismatch()),
            }
        }
    }
    if cursor != plan.operations.len() {
        return Err(mismatch());
    }
    let mut site_cursor = 0;
    for op in &plan.operations {
        work(1)?;
        if op.role == PlanRole::Entry {
            if op.contract_site.is_some() {
                return Err(mismatch());
            }
        } else {
            let site = contract.sites().get(site_cursor).ok_or_else(mismatch)?;
            if op.contract_site != Some(site.ordinal)
                || site.ordinal != site_cursor
                || op.function != site.function
                || op.block != site.block
                || op.statement != site.statement
                || op.origin != site.origin
            {
                return Err(mismatch());
            }
            site_cursor += 1;
        }
        let expected = if op.role == PlanRole::Entry {
            crate::mir::OriginKind::FunctionBoundary
        } else {
            plan.executable
                .origin_with_work(op.function, op.block, || work(1))?
                .kind
        };
        if op.origin_kind != expected {
            return Err(mismatch());
        }
    }
    if site_cursor != contract.sites().len() {
        return Err(mismatch());
    }
    Ok(())
}

/// Check the candidate's original-MIR structure against an independently
/// retained opaque approval and independently selected root. This is a
/// necessary plan-validation component, not a plan seal: it does not prove
/// event templates, liveness, geometry, limits, or validation-budget fit.
pub(super) fn structural_approval(
    plan: &NativePlanV1<'_>,
    retained: &super::super::contract::Contract<'_>,
    expected_root: FunctionId,
) -> Result<(), ExecutionError> {
    retained.validate()?;
    if retained.entry() != expected_root || plan.root != expected_root {
        return Err(mismatch());
    }
    let original = super::admit::admit(plan.fixture, expected_root)?;
    original.validate()?;
    if !retained.same_approval(&original)
        || !std::ptr::eq(retained.executable, plan.executable)
        || !std::ptr::eq(plan.fixture.executable(), plan.executable)
        || retained.entry() != original.entry()
        || retained.schema() != original.schema()
        || retained.schedule() != original.schedule()
        || retained.functions() != original.functions()
        || retained.sites() != original.sites()
    {
        return Err(mismatch());
    }
    structural(plan)
}

/// Independently inspect the symbolic FA8 prefix against the caller-retained
/// approval and original compute MIR. The caller-supplied case is only the
/// requested static variant: actual first/reuse status, exact predecessor
/// generation and row, successful lookup, and terminal state require local
/// replay. No suffix ordering, event emission, color or plan seal is implied.
/// The repeated source walks and any allocations are not yet charged to a
/// complete shared validation budget.
pub(super) fn fa8_let_prefix(
    plan: &NativePlanV1<'_>,
    retained: &super::super::contract::Contract<'_>,
    expected_root: FunctionId,
    case: super::plan::Fa8OccurrenceCase,
    proposed: &super::plan::Fa8LetPrefixProposal,
) -> Result<(), ExecutionError> {
    use super::plan::{Fa8OccurrenceCase as C, Fa8PrefixStep as S, Fa8PriorGeneration as P};
    use crate::hir::{FieldId, LocalId, Place, RecordId};
    if expected_root != FunctionId(2) {
        return Err(mismatch());
    }
    structural_approval(plan, retained, expected_root)?;
    relationships(plan)?;
    edges(plan)?;
    let function = retained.executable.function(expected_root)?;
    let mut source = None;
    for (block_id, block) in function.blocks() {
        for (statement_index, statement) in block.statements().iter().enumerate() {
            let Statement::Let {
                local: LocalId(1),
                initializer,
                ..
            } = statement
            else {
                continue;
            };
            if !matches!(&initializer.kind, ExprKind::Call { function, arguments }
                if *function == FunctionId(1) && arguments.len() == 1
                && matches!(&arguments[0].kind, ExprKind::CopyFieldRead {
                    owner: Place::Local(LocalId(0)), record: RecordId(0), field: FieldId(0) }))
                || source
                    .replace((block_id, statement_index, initializer))
                    .is_some()
            {
                return Err(mismatch());
            }
        }
    }
    let (block, statement, initializer) = source.ok_or_else(mismatch)?;
    let mut operations = plan.operations.iter().enumerate().filter(|(_, operation)| {
        operation.function == expected_root
            && operation.block == block
            && operation.statement == statement
            && operation.role == PlanRole::Statement
    });
    let (index, operation) = operations.next().ok_or_else(mismatch)?;
    if operations.next().is_some() {
        return Err(mismatch());
    }
    let [child] = operation.children.as_slice() else {
        return Err(mismatch());
    };
    if plan
        .operations
        .get(*child)
        .and_then(|op| op.expression.as_ref())
        != Some(initializer)
    {
        return Err(mismatch());
    }
    let (prior, last) = match case {
        C::First => (P::Absent, None),
        C::Reused => (
            P::ImmediatelyPreviousAvailable,
            Some(S::PriorNextVacancyAfterSuccessfulLookup),
        ),
    };
    if proposed.root != expected_root
        || proposed.operation != index
        || proposed.initializer != *child
        || proposed.local != LocalId(1)
        || proposed.case != case
        || proposed.prior != prior
        || proposed.steps
            != [
                Some(S::FuelCut),
                Some(S::Reached),
                Some(S::OptionalContinuingDriveGrowth),
                Some(S::LocalLookupCut),
                last,
            ]
    {
        return Err(mismatch());
    }
    Ok(())
}

// These checks are source facts, not a grant of plan or product authority.
fn distinct_compute_blocks(blocks: [BasicBlockId; 7]) -> bool {
    !blocks
        .iter()
        .enumerate()
        .any(|(index, id)| blocks[..index].contains(id))
}

fn fixed_compute_constants(constants: [i64; 7]) -> bool {
    constants == [1, 16, 1, 1, 64, 10, -3]
}

/// Independently check the proposed nominal compute recurrence against the
/// retained original MIR and CFG, without using the proposal's structure or
/// recurrence builders. This is not an interpreter observation, a dynamic
/// generation or vacancy proof, a configured-stop proof, or a plan seal.
/// The source walks and allocations below remain outside a complete shared
/// validation budget.
pub(super) fn compute_nominal_recurrence_from_original(
    plan: &NativePlanV1<'_>,
    retained: &super::super::contract::Contract<'_>,
    expected_root: FunctionId,
    rows: &[super::compute_plan::ComputeIteration],
) -> Result<(), ExecutionError> {
    if expected_root != FunctionId(2) || rows.len() != 64 {
        return Err(mismatch());
    }
    structural_approval(plan, retained, expected_root)?;
    relationships(plan)?;
    edges(plan)?;
    validate_compute_recurrence_from_source(retained, rows, &no_work)
}

pub(super) fn validate_compute_recurrence_from_source(
    retained: &super::super::contract::Contract<'_>,
    rows: &[super::compute_plan::ComputeIteration],
    work: SourceWork<'_>,
) -> Result<(), ExecutionError> {
    use crate::{
        ast::BinaryOp,
        hir::{ExprType, FieldId, LocalId, Place, RangeTypeId, RecordId},
    };
    work(1)?;
    if retained.entry() != FunctionId(2) || rows.len() != 64 {
        return Err(mismatch());
    }
    let executable = retained.executable;
    let root = executable.function_with_work(retained.entry(), || work(1))?;
    let seed = executable.function_with_work(FunctionId(0), || work(1))?;
    let step = executable.function_with_work(FunctionId(1), || work(1))?;
    if root.blocks().len() != 7 || seed.blocks().len() != 1 || step.blocks().len() != 1 {
        return Err(mismatch());
    }
    let entry = source_block(root, root.entry(), work)?;
    if !matches!(entry.statements(), [Statement::Let { local: LocalId(0), initializer, .. }]
        if matches!(&initializer.kind, ExprKind::Call { function, arguments }
            if *function == FunctionId(0) && arguments.is_empty()))
    {
        return Err(mismatch());
    }
    let Terminator::Goto { target: header_id } = entry.terminator() else {
        return Err(mismatch());
    };
    let header = source_block(root, *header_id, work)?;
    if !header.statements().is_empty() {
        return Err(mismatch());
    }
    let Terminator::Branch {
        condition,
        then_target: body_id,
        else_target: return_id,
    } = header.terminator()
    else {
        return Err(mismatch());
    };
    let ExprKind::Binary {
        op: BinaryOp::LessEqual,
        left: low,
        right: remaining,
    } = &condition.kind
    else {
        return Err(mismatch());
    };
    let ExprKind::IntegerLiteral(minimum) = &low.kind else {
        return Err(mismatch());
    };
    if !matches!(
        &remaining.kind,
        ExprKind::CopyFieldRead {
            owner: Place::Local(LocalId(0)),
            record: RecordId(0),
            field: FieldId(1)
        }
    ) {
        return Err(mismatch());
    }
    let returning = source_block(root, *return_id, work)?;
    if !returning.statements().is_empty()
        || !matches!(returning.terminator(), Terminator::Return { value }
        if matches!(&value.kind, ExprKind::Local(LocalId(0))))
    {
        return Err(mismatch());
    }
    let body = source_block(root, *body_id, work)?;
    if !matches!(body.statements(), [Statement::Let { local: LocalId(1), initializer, .. }]
        if matches!(&initializer.kind, ExprKind::Call { function, arguments }
            if *function == FunctionId(1) && arguments.len() == 1 && matches!(&arguments[0].kind,
                ExprKind::CopyFieldRead { owner: Place::Local(LocalId(0)), record: RecordId(0), field: FieldId(0) })))
    {
        return Err(mismatch());
    }
    let Terminator::Branch {
        condition: inner,
        then_target,
        else_target,
    } = body.terminator()
    else {
        return Err(mismatch());
    };
    let ExprKind::Binary {
        op: BinaryOp::LessEqual,
        left: next,
        right: threshold,
    } = &inner.kind
    else {
        return Err(mismatch());
    };
    if !matches!(&next.kind, ExprKind::Local(LocalId(1))) {
        return Err(mismatch());
    }
    let ExprKind::IntegerLiteral(threshold) = &threshold.kind else {
        return Err(mismatch());
    };
    let then_block = source_block(root, *then_target, work)?;
    let else_block = source_block(root, *else_target, work)?;
    let [Statement::CopyFieldAssign {
        owner: LocalId(0),
        record: RecordId(0),
        field: FieldId(0),
        value: then_value,
        ..
    }] = then_block.statements()
    else {
        return Err(mismatch());
    };
    if !matches!(&then_value.kind, ExprKind::Local(LocalId(1))) {
        return Err(mismatch());
    }
    let [Statement::CopyFieldAssign {
        owner: LocalId(0),
        record: RecordId(0),
        field: FieldId(0),
        value: else_value,
        ..
    }] = else_block.statements()
    else {
        return Err(mismatch());
    };
    let ExprKind::Binary {
        op: BinaryOp::Subtract,
        left: else_left,
        right: else_right,
    } = &else_value.kind
    else {
        return Err(mismatch());
    };
    if !matches!(&else_left.kind, ExprKind::Local(LocalId(1))) {
        return Err(mismatch());
    }
    let ExprKind::IntegerLiteral(else_delta) = &else_right.kind else {
        return Err(mismatch());
    };
    let (Terminator::Goto { target: join_id }, Terminator::Goto { target: other_join }) =
        (then_block.terminator(), else_block.terminator())
    else {
        return Err(mismatch());
    };
    if join_id != other_join {
        return Err(mismatch());
    }
    let join = source_block(root, *join_id, work)?;
    let [Statement::CopyFieldAssign {
        owner: LocalId(0),
        record: RecordId(0),
        field: FieldId(1),
        value: decrement,
        ..
    }] = join.statements()
    else {
        return Err(mismatch());
    };
    let ExprKind::Binary {
        op: BinaryOp::Subtract,
        left: dec_left,
        right: dec_right,
    } = &decrement.kind
    else {
        return Err(mismatch());
    };
    if !matches!(
        &dec_left.kind,
        ExprKind::CopyFieldRead {
            owner: Place::Local(LocalId(0)),
            record: RecordId(0),
            field: FieldId(1)
        }
    ) || !matches!(join.terminator(), Terminator::Goto { target } if target == header_id)
    {
        return Err(mismatch());
    }
    let ExprKind::IntegerLiteral(left_delta) = &dec_right.kind else {
        return Err(mismatch());
    };
    // Seven distinct original blocks must account for the whole root closure;
    // otherwise aliases or an unreachable block could evade this source walk.
    let blocks = [
        root.entry(),
        *header_id,
        *body_id,
        *return_id,
        *then_target,
        *else_target,
        *join_id,
    ];
    work(blocks.len())?;
    if !distinct_compute_blocks(blocks) {
        return Err(mismatch());
    }
    let seed_block = source_block(seed, seed.entry(), work)?;
    if !seed_block.statements().is_empty() {
        return Err(mismatch());
    }
    let Terminator::Return { value: record } = seed_block.terminator() else {
        return Err(mismatch());
    };
    let ExprKind::RecordConstruct {
        record: RecordId(0),
        fields,
    } = &record.kind
    else {
        return Err(mismatch());
    };
    let [left_field, x_field] = fields.as_slice() else {
        return Err(mismatch());
    };
    if left_field.field != FieldId(1)
        || x_field.field != FieldId(0)
        || left_field.value.ty != ExprType::Range(RangeTypeId(1))
        || x_field.value.ty != ExprType::Range(RangeTypeId(0))
    {
        return Err(mismatch());
    }
    let (ExprKind::FormedRangeLiteral(initial_left), ExprKind::FormedRangeLiteral(initial_x)) =
        (&left_field.value.kind, &x_field.value.kind)
    else {
        return Err(mismatch());
    };
    let step_block = source_block(step, step.entry(), work)?;
    if !step_block.statements().is_empty() {
        return Err(mismatch());
    }
    let Terminator::Return { value: subtraction } = step_block.terminator() else {
        return Err(mismatch());
    };
    let ExprKind::Binary {
        op: BinaryOp::Subtract,
        left: parameter,
        right: subtrahend,
    } = &subtraction.kind
    else {
        return Err(mismatch());
    };
    if !matches!(&parameter.kind, ExprKind::Parameter(id) if id.0 == 0)
        || subtraction.ty != ExprType::Range(RangeTypeId(0))
        || else_value.ty != ExprType::Range(RangeTypeId(0))
        || decrement.ty != ExprType::Range(RangeTypeId(1))
    {
        return Err(mismatch());
    }
    let ExprKind::IntegerLiteral(step_delta) = &subtrahend.kind else {
        return Err(mismatch());
    };
    // These are the fixed source facts already required by the candidate's
    // structural prerequisite. Recheck them here from the retained MIR so a
    // producer-selected structure cannot certify the nominal recurrence.
    if !fixed_compute_constants([
        *minimum,
        *threshold,
        *else_delta,
        *left_delta,
        *initial_left,
        *initial_x,
        *step_delta,
    ]) {
        return Err(mismatch());
    }
    work(2)?;
    let ranges = executable.program.ranges();
    let word = ranges
        .get(0)
        .filter(|range| range.id == RangeTypeId(0))
        .ok_or_else(mismatch)?;
    let steps = ranges
        .get(1)
        .filter(|range| range.id == RangeTypeId(1))
        .ok_or_else(mismatch)?;
    let bounded = |value: i128, min: i64, max: i64| -> Result<i64, ExecutionError> {
        if value < i128::from(min) || value > i128::from(max) {
            return Err(mismatch());
        }
        i64::try_from(value).map_err(|_| mismatch())
    };
    let mut x = bounded(i128::from(*initial_x), word.min, word.max)?;
    let mut left = bounded(i128::from(*initial_left), steps.min, steps.max)?;
    for (index, row) in rows.iter().enumerate() {
        work(1)?;
        if i128::from(left) < i128::from(*minimum) {
            return Err(mismatch());
        }
        let value = bounded(
            i128::from(x)
                .checked_sub(i128::from(*step_delta))
                .ok_or_else(mismatch)?,
            word.min,
            word.max,
        )?;
        let condition = i128::from(value) <= i128::from(*threshold);
        let next_x = if condition {
            value
        } else {
            bounded(
                i128::from(value)
                    .checked_sub(i128::from(*else_delta))
                    .ok_or_else(mismatch)?,
                word.min,
                word.max,
            )?
        };
        let next_left = bounded(
            i128::from(left)
                .checked_sub(i128::from(*left_delta))
                .ok_or_else(mismatch)?,
            steps.min,
            steps.max,
        )?;
        let generation = u32::try_from(index)
            .map_err(|_| mismatch())?
            .checked_add(1)
            .ok_or_else(mismatch)?;
        if (
            row.before_x,
            row.before_left,
            row.next,
            row.inner_true,
            row.after_x,
            row.after_left,
            row.prior_next_generation,
            row.proposed_next_generation,
        ) != (
            x,
            left,
            value,
            condition,
            next_x,
            next_left,
            generation.checked_sub(1).filter(|value| *value != 0),
            generation,
        ) {
            return Err(mismatch());
        }
        x = next_x;
        left = next_left;
    }
    if i128::from(*minimum) <= i128::from(left) {
        return Err(mismatch());
    }
    Ok(())
}

/// Independently bind the two proposed compute Branch records to the
/// caller-retained original MIR, including the condition operand, canonical
/// true/false CFG edges, and both contained-work successors. This checks only
/// static source structure; the actual Bool, selected edge, slot, dynamic
/// work and event order remain separate. Repeated source walks and allocations
/// are not yet charged to a complete validation budget and do not seal a plan.
pub(super) fn compute_branch_proposals_from_original(
    plan: &NativePlanV1<'_>,
    retained: &super::super::contract::Contract<'_>,
    expected_root: FunctionId,
    proposed: &[super::compute_plan::ComputeBranchProposal],
) -> Result<(), ExecutionError> {
    if expected_root != FunctionId(2) || proposed.len() != 2 {
        return Err(mismatch());
    }
    structural_approval(plan, retained, expected_root)?;
    relationships(plan)?;
    edges(plan)?;
    compute_branches_from_source(plan, retained, &no_work, |index, branch| {
        if proposed.get(index) != Some(&branch) {
            return Err(mismatch());
        }
        Ok(())
    })
}

/// Re-derive Branch owners and ordered successors from the caller's
/// structurally checked original Contract. No repeated admission is needed.
pub(super) fn compute_branches_from_source(
    plan: &NativePlanV1<'_>,
    retained: &super::super::contract::Contract<'_>,
    work: SourceWork<'_>,
    mut emit: impl FnMut(
        usize,
        super::compute_plan::ComputeBranchProposal,
    ) -> Result<(), ExecutionError>,
) -> Result<(), ExecutionError> {
    use super::plan::{EdgeKind, PlanEdge, ReachRelationship};
    use crate::hir::ExprType;
    work(1)?;
    let expected_root = retained.entry();
    if expected_root != FunctionId(2)
        || plan.root != expected_root
        || !std::ptr::eq(retained.executable, plan.executable)
    {
        return Err(mismatch());
    }
    let root = source_function(plan, expected_root, work)?;
    let id = |index: usize| -> Result<u32, ExecutionError> {
        u32::try_from(index).map_err(|_| mismatch())
    };
    let locate = |function: FunctionId,
                  block: BasicBlockId,
                  statement: usize,
                  role: PlanRole|
     -> Result<usize, ExecutionError> {
        unique_source_operation(plan, work, |op| {
            Ok(op.function == function
                && op.block == block
                && op.statement == statement
                && op.role == role)
        })
    };
    let root_entry = id(locate(
        expected_root,
        root.entry(),
        usize::MAX,
        PlanRole::Entry,
    )?)?;
    let mut edge_id = 0_u32;
    let mut branch_index = 0_usize;
    for &function in retained.functions() {
        let source = source_function(plan, function, work)?;
        for (block_id, block) in source.blocks() {
            work(1)?;
            match block.terminator() {
                Terminator::Goto { .. } => edge_id = edge_id.checked_add(1).ok_or_else(mismatch)?,
                Terminator::Branch {
                    condition,
                    then_target,
                    else_target,
                } => {
                    let true_id = edge_id;
                    let false_id = edge_id.checked_add(1).ok_or_else(mismatch)?;
                    edge_id = edge_id.checked_add(2).ok_or_else(mismatch)?;
                    if function != expected_root {
                        continue;
                    }
                    let operation = locate(
                        function,
                        block_id,
                        block.statements().len(),
                        PlanRole::Terminator,
                    )?;
                    let branch = plan.operations.get(operation).ok_or_else(mismatch)?;
                    let [child] = branch.children.as_slice() else {
                        return Err(mismatch());
                    };
                    let proposed_condition = plan
                        .operations
                        .get(*child)
                        .and_then(|op| op.expression.as_ref())
                        .ok_or_else(mismatch)?;
                    if condition.ty != ExprType::Bool
                        || !expression_matches(proposed_condition, condition, work)?
                    {
                        return Err(mismatch());
                    }
                    let branch_id = id(operation)?;
                    let operand = ReachRelationship {
                        operation: id(*child)?,
                        parent_operation: branch_id,
                        operand_ordinal: 0,
                        parent_operand_arity: 1,
                        continuation_operation: branch_id,
                        producer_operation: branch_id,
                        selected_target: None,
                    };
                    let successor =
                        |target: BasicBlockId| -> Result<ReachRelationship, ExecutionError> {
                            let target_block = source_block(root, target, work)?;
                            let role = if target_block.statements().is_empty() {
                                PlanRole::Terminator
                            } else {
                                PlanRole::Statement
                            };
                            Ok(ReachRelationship {
                                operation: id(locate(expected_root, target, 0, role)?)?,
                                parent_operation: root_entry,
                                operand_ordinal: u16::MAX,
                                parent_operand_arity: 0,
                                continuation_operation: root_entry,
                                producer_operation: branch_id,
                                selected_target: Some(target),
                            })
                        };
                    let expected = super::compute_plan::ComputeBranchProposal {
                        operation,
                        condition: *child,
                        operand,
                        if_true: PlanEdge {
                            id: true_id,
                            function,
                            source: block_id,
                            target: *then_target,
                            kind: EdgeKind::BranchTrue,
                        },
                        if_false: PlanEdge {
                            id: false_id,
                            function,
                            source: block_id,
                            target: *else_target,
                            kind: EdgeKind::BranchFalse,
                        },
                        true_successor: successor(*then_target)?,
                        false_successor: successor(*else_target)?,
                    };
                    work(1)?;
                    emit(branch_index, expected)?;
                    branch_index = branch_index.checked_add(1).ok_or_else(mismatch)?;
                }
                Terminator::Return { .. } => (),
                _ => return Err(mismatch()),
            }
        }
    }
    if branch_index != 2 || edge_id as usize != plan.edges.len() {
        return Err(mismatch());
    }
    Ok(())
}

/// Validate the fixed unit fuel charge and its unique leading cut for every
/// operation in the retained original-MIR closure. This checks only static
/// charge/template bindings; it does not prove dynamic fuel, accounting,
/// terminal replay or a plan seal. The scan itself is allocation-free and
/// bounded by 64 operations and the existing per-template event capacity.
/// The structural admission it calls still requires the future shared
/// validation resource account before the overall plan can be sealed.
pub(super) fn fuel_charge_bindings(plan: &NativePlanV1<'_>) -> Result<(), ExecutionError> {
    use super::plan::{
        CutKind, EventCondition, EventKind, EventOperand, ExitTarget, Responsibility,
    };
    structural(plan)?;
    if plan.operations.len() > 64 {
        return Err(mismatch());
    }
    for operation in &plan.operations {
        let facts = operation.facts.as_ref().ok_or_else(mismatch)?;
        if facts.fuel_charge != 1
            || facts.responsibility != Responsibility::Generated
            || facts.template.len() > super::carrier::EVENT_CAPACITY
        {
            return Err(mismatch());
        }
        let fuel = facts.template.first().ok_or_else(mismatch)?;
        let reached = facts.template.get(1).ok_or_else(mismatch)?;
        if fuel.kind != EventKind::Cut
            || fuel.cut != Some(CutKind::Fuel)
            || fuel.condition != EventCondition::Always
            || fuel.subject != EventOperand::Constant(1)
            || fuel.payload0 != EventOperand::CurrentFuel
            || fuel.payload1 != EventOperand::AttemptedFuel
            || fuel.success_target != ExitTarget::Continue(1)
            || fuel.failure_target != ExitTarget::Continue(1)
            || fuel.child.is_some()
            || fuel.suspension_reason.is_some()
            || fuel.completion.is_some()
            || fuel.source_slot.is_some()
            || fuel.destination_slot.is_some()
            || fuel.transfer.is_some()
            || fuel.slot_action.is_some()
            || fuel.growth_component.is_some()
            || fuel.mask_before != 0
            || fuel.mask_after != 0
            || fuel.detail != 0
            || reached.kind != EventKind::OpReached
            || reached.condition != EventCondition::Always
            || reached.failure_target != ExitTarget::LimitUnwind
            || facts
                .template
                .iter()
                .skip(1)
                .any(|step| step.cut == Some(CutKind::Fuel))
        {
            return Err(mismatch());
        }
    }
    Ok(())
}

/// Independently rederive FA4's static depth-gate associations from the
/// original approved MIR and compare every proposed template. This checks the
/// position and kind of the gate only: the invoking replay must still prove
/// actual occurrence, successful-cut maxima, and all later boundaries.
/// The source slice is limited to 64 operations and each proposed template is
/// independently limited to the existing 16,384-event carrier bound.
pub(super) fn depth_update_sites(
    plan: &NativePlanV1<'_>,
) -> Result<Vec<super::plan::DepthUpdateSite>, ExecutionError> {
    use super::plan::{
        CutKind, DepthUpdateSite, EventCondition, EventKind, EventOperand, ExitTarget,
    };
    structural(plan)?;
    if plan.operations.len() > 64 {
        return Err(mismatch());
    }
    let mut sites = Vec::new();
    sites
        .try_reserve_exact(plan.operations.len())
        .map_err(|_| mismatch())?;
    for (operation, op) in plan.operations.iter().enumerate() {
        let facts = op.facts.as_ref().ok_or_else(mismatch)?;
        if facts.template.len() > super::carrier::EVENT_CAPACITY {
            return Err(mismatch());
        }
        let required = match op.role {
            PlanRole::Entry => Some((
                CutKind::CallDepth,
                84,
                2,
                EventOperand::PriorCallDepth,
                EventOperand::CallDepth,
            )),
            PlanRole::Expression if op.expression.is_some() => Some((
                CutKind::ExpressionDepth,
                92,
                3,
                EventOperand::PriorExpressionDepth,
                EventOperand::ExpressionDepth,
            )),
            PlanRole::Statement | PlanRole::Terminator if op.expression.is_none() => None,
            _ => return Err(mismatch()),
        };
        let mut found = None;
        for (index, step) in facts.template.iter().enumerate() {
            if !matches!(
                step.cut,
                Some(CutKind::CallDepth | CutKind::ExpressionDepth)
            ) {
                continue;
            }
            let Some((kind, header_offset, subject, ref prior, ref prospective)) = required else {
                return Err(mismatch());
            };
            let first = facts.template.first().ok_or_else(mismatch)?;
            let reached = facts.template.get(1).ok_or_else(mismatch)?;
            if found.is_some()
                || index != 2
                || step.kind != EventKind::Cut
                || step.cut != Some(kind)
                || step.condition != EventCondition::Always
                || step.subject != EventOperand::Constant(subject)
                || &step.payload0 != prior
                || &step.payload1 != prospective
                || step.child.is_some()
                || step.suspension_reason.is_some()
                || step.completion.is_some()
                || step.source_slot.is_some()
                || step.destination_slot.is_some()
                || step.transfer.is_some()
                || step.slot_action.is_some()
                || step.growth_component.is_some()
                || step.mask_before != 0
                || step.mask_after != 0
                || step.detail != 0
                || step.failure_target != ExitTarget::LimitUnwind
                || step.success_target != ExitTarget::Continue(index + 1)
                || index + 1 >= facts.template.len()
                || first.kind != EventKind::Cut
                || first.cut != Some(CutKind::Fuel)
                || first.condition != EventCondition::Always
                || first.subject != EventOperand::Constant(1)
                || first.payload0 != EventOperand::CurrentFuel
                || first.payload1 != EventOperand::AttemptedFuel
                || first.success_target != ExitTarget::Continue(1)
                || first.failure_target != ExitTarget::Continue(1)
                || reached.kind != EventKind::OpReached
                || reached.condition != EventCondition::Always
                || reached.success_target != ExitTarget::Continue(2)
                || reached.failure_target != ExitTarget::LimitUnwind
            {
                return Err(mismatch());
            }
            found = Some(DepthUpdateSite {
                operation,
                template_index: index,
                kind,
                header_offset,
            });
        }
        match (required, found) {
            (None, None) => (),
            (Some(_), Some(site)) => sites.push(site),
            _ => return Err(mismatch()),
        }
    }
    Ok(sites)
}

/// Independent, necessary-only check of compute's proposed root-entry
/// template. It neither verifies its logical-capacity trace nor permits
/// emission; every other operation and dynamic path still needs validation.
pub(super) fn compute_root_entry_shape(plan: &NativePlanV1<'_>) -> Result<(), ExecutionError> {
    root_entry_shape(plan, 2)
}

pub(super) fn wide_root_entry_shape(plan: &NativePlanV1<'_>) -> Result<(), ExecutionError> {
    root_entry_shape(plan, 6)
}

/// Necessary-only root-entry guard for the three-function trap closure.
/// A checked root template does not prove any later event or plan seal.
pub(super) fn trap_root_entry_shape(plan: &NativePlanV1<'_>) -> Result<(), ExecutionError> {
    root_entry_shape(plan, 3)
}

fn root_entry_shape(plan: &NativePlanV1<'_>, expected_root: usize) -> Result<(), ExecutionError> {
    structural(plan)?;
    relationships(plan)?;
    edges(plan)?;
    if plan.root.0 != expected_root {
        return Err(mismatch());
    }
    let mut entries = plan
        .operations
        .iter()
        .enumerate()
        .filter(|(_, op)| op.role == PlanRole::Entry && op.function == plan.root);
    let (index, op) = entries.next().ok_or_else(mismatch)?;
    if entries.next().is_some() || index != 0 {
        return Err(mismatch());
    }
    root_entry_facts(plan.root, op.facts.as_ref().ok_or_else(mismatch)?, |_| {
        Ok(())
    })
}

pub(super) fn root_entry_facts(
    root: FunctionId,
    facts: &super::plan::OperationFacts,
    mut work: impl FnMut(usize) -> Result<(), ExecutionError>,
) -> Result<(), ExecutionError> {
    use super::plan::{
        Completion, CompletionDisposition, CompletionTarget, CutKind as K, EventCondition as C,
        EventKind as E, EventOperand as O, ExitTarget, Responsibility,
    };
    work(1)?;
    if facts.fuel_charge != 1
        || facts.structural_depth != 0
        || facts.continuation.is_some()
        || !facts.slots.is_empty()
        || facts.responsibility != Responsibility::Generated
        || facts.template.len() != 7
    {
        return Err(mismatch());
    }
    let signature = [
        (E::Cut, C::Always, Some(K::Fuel)),
        (E::OpReached, C::Always, None),
        (E::Cut, C::Always, Some(K::CallDepth)),
        (E::Cut, C::Always, Some(K::LogicalStorage)),
        (E::ActivationEnter, C::OnSuccess, None),
        (E::Cut, C::OnGrowth, Some(K::LogicalStorage)),
        (E::OpComplete, C::OnSuccess, None),
    ];
    for (i, step) in facts.template.iter().enumerate() {
        work(1)?;
        if (step.kind, step.condition, step.cut) != signature[i]
            || step.child.is_some()
            || step.suspension_reason.is_some()
            || step.source_slot.is_some()
            || step.destination_slot.is_some()
            || step.transfer.is_some()
            || step.slot_action.is_some()
            || step.mask_before != 0
            || step.mask_after != 0
            || step.detail != 0
            || step.growth_component != if i == 5 { Some(0) } else { None }
            || step.success_target
                != if i == 6 {
                    ExitTarget::Return
                } else {
                    ExitTarget::Continue(i + 1)
                }
            || step.failure_target
                != match i {
                    0 => ExitTarget::Continue(1),
                    1..=3 | 5 => ExitTarget::LimitUnwind,
                    4 => ExitTarget::Continue(5),
                    6 => ExitTarget::Return,
                    _ => return Err(mismatch()),
                }
            || step.activation
                != if i < 5 {
                    O::Constant(0)
                } else {
                    O::ActivationId
                }
        {
            return Err(mismatch());
        }
    }
    let pair =
        |actual: &O, a: O, b: O| matches!(actual, O::Pack32(a0, b0) if **a0 == a && **b0 == b);
    let triple = |actual: &O, a: O, b: O, c: O| matches!(actual, O::Pack32_16_16(a0, b0, c0) if **a0 == a && **b0 == b && **c0 == c);
    let none = u64::from(u32::MAX);
    let no_operand = u64::from(u16::MAX);
    for (i, step) in facts.template.iter().enumerate() {
        work(1)?;
        let (subject, a, b) = (&step.subject, &step.payload0, &step.payload1);
        let exact = match i {
            0 => matches!(
                (subject, a, b),
                (O::Constant(1), O::CurrentFuel, O::AttemptedFuel)
            ),
            1 => {
                *subject == O::WorkId
                    && triple(a, O::ParentWorkId, O::Constant(no_operand), O::Constant(0))
                    && pair(b, O::ContinuationOperation, O::ProducerOperation)
            }
            2 => matches!(
                (subject, a, b),
                (O::Constant(2), O::PriorCallDepth, O::CallDepth)
            ),
            3 | 5 => matches!(
                (subject, a, b),
                (O::Constant(4), O::CurrentStorage, O::AttemptedStorage)
            ),
            4 => {
                *subject == O::ActivationId
                    && pair(a, O::Constant(root.0 as u64), O::Constant(none))
                    && triple(
                        b,
                        O::Constant(none),
                        O::Constant(0),
                        O::Constant(no_operand),
                    )
            }
            6 => {
                *subject == O::WorkId
                    && pair(a, O::Constant(4), O::Constant(none))
                    && pair(b, O::Constant(0), O::Constant(none))
            }
            _ => false,
        };
        if !exact
            || step.completion
                != if i == 6 {
                    Some(Completion {
                        disposition: CompletionDisposition::Terminal,
                        result_slot: None,
                        target: CompletionTarget::NoSuccessor,
                    })
                } else {
                    None
                }
        {
            return Err(mismatch());
        }
    }
    Ok(())
}

/// Independently derive FA3's complete static relation table from the
/// approved executable and the already checked source correspondence. This
/// does not prove dynamic work IDs, actual selected edges, queue custody,
/// suspension ordering, or terminal replay; it cannot seal a native plan.
pub(super) fn relationships(plan: &NativePlanV1<'_>) -> Result<(), ExecutionError> {
    structural(plan)?;
    relationships_from_source(plan, &no_work)
}

pub(super) fn relationships_accounted(
    plan: &NativePlanV1<'_>,
    budget: &super::compute_join_budget::Budget<'_, '_, '_>,
) -> Result<(), ExecutionError> {
    relationships_from_source(plan, &|units| budget.work(units))
}

pub(super) fn unique_source_operation(
    plan: &NativePlanV1<'_>,
    work: SourceWork<'_>,
    matches: impl Fn(&PlanOperation) -> Result<bool, ExecutionError>,
) -> Result<usize, ExecutionError> {
    let mut found = None;
    for (index, op) in plan.operations.iter().enumerate() {
        work(1)?;
        if matches(op)? && found.replace(index).is_some() {
            return Err(mismatch());
        }
    }
    found.ok_or_else(mismatch)
}

pub(super) fn source_block<'a>(
    function: &'a crate::mir::MirFunction,
    block: BasicBlockId,
    work: SourceWork<'_>,
) -> Result<&'a crate::mir::BasicBlock, ExecutionError> {
    for (id, node) in function.blocks() {
        work(1)?;
        if id == block {
            return Ok(node);
        }
    }
    Err(mismatch())
}

fn relationships_from_source(
    plan: &NativePlanV1<'_>,
    work: SourceWork<'_>,
) -> Result<(), ExecutionError> {
    use super::plan::ReachRelationship;
    work(1)?;
    if plan.operations.len() > 64 || plan.relationships.len() > 128 {
        return Err(mismatch());
    }
    // Earlier comparisons established that the candidate prefix equals the
    // expected source prefix. Use that prefix for the uniqueness check
    // instead of retaining a second relationship table.
    let mut expected_len = 0usize;
    let add = |len: &mut usize, row: ReachRelationship| -> Result<(), ExecutionError> {
        work(1)?;
        if plan.relationships.get(*len) != Some(&row) {
            return Err(mismatch());
        }
        for expected in &plan.relationships[..*len] {
            work(1)?;
            if *expected == row {
                return Err(mismatch());
            }
        }
        *len += 1;
        Ok(())
    };
    let id = |index: usize| -> Result<u32, ExecutionError> {
        if index >= plan.operations.len() {
            return Err(mismatch());
        }
        u32::try_from(index).map_err(|_| mismatch())
    };
    let entry = |function: FunctionId| {
        unique_source_operation(plan, work, |op| {
            Ok(op.function == function && op.role == PlanRole::Entry)
        })
    };
    let block_first =
        |function: FunctionId, block_id: BasicBlockId| -> Result<usize, ExecutionError> {
            let original = source_function(plan, function, work)?;
            let block = source_block(original, block_id, work)?;
            let role = if block.statements().is_empty() {
                PlanRole::Terminator
            } else {
                PlanRole::Statement
            };
            unique_source_operation(plan, work, |op| {
                Ok(op.function == function
                    && op.block == block_id
                    && op.statement == 0
                    && op.role == role)
            })
        };
    let root = id(entry(plan.root)?)?;
    add(
        &mut expected_len,
        ReachRelationship {
            operation: root,
            parent_operation: u32::MAX,
            operand_ordinal: u16::MAX,
            parent_operand_arity: 0,
            continuation_operation: u32::MAX,
            producer_operation: u32::MAX,
            selected_target: None,
        },
    )?;
    for (index, op) in plan.operations.iter().enumerate() {
        work(1)?;
        let parent_id = id(index)?;
        let original = source_function(plan, op.function, work)?;
        let block = source_block(original, op.block, work)?;
        let arity = match op.role {
            PlanRole::Entry => 0,
            PlanRole::Statement => match block.statements().get(op.statement) {
                Some(Statement::Let { .. } | Statement::CopyFieldAssign { .. }) => 1,
                _ => return Err(mismatch()),
            },
            PlanRole::Terminator => match block.terminator() {
                Terminator::Goto { .. } => 0,
                Terminator::Branch { .. } | Terminator::Return { .. } => 1,
                _ => return Err(mismatch()),
            },
            PlanRole::Expression => match &op.expression.as_ref().ok_or_else(mismatch)?.kind {
                ExprKind::RecordConstruct { fields, .. } => fields.len(),
                ExprKind::Call { arguments, .. } => arguments.len(),
                ExprKind::Binary { .. } => 2,
                ExprKind::BoolLiteral(_)
                | ExprKind::IntegerLiteral(_)
                | ExprKind::FormedRangeLiteral(_)
                | ExprKind::Parameter(_)
                | ExprKind::Local(_)
                | ExprKind::CopyFieldRead { .. } => 0,
                _ => return Err(mismatch()),
            },
        };
        if arity > 2 || op.children.len() != arity {
            return Err(mismatch());
        }
        for (ordinal, child) in op.children.iter().enumerate() {
            add(
                &mut expected_len,
                ReachRelationship {
                    operation: id(*child)?,
                    parent_operation: parent_id,
                    operand_ordinal: u16::try_from(ordinal).map_err(|_| mismatch())?,
                    parent_operand_arity: u16::try_from(arity).map_err(|_| mismatch())?,
                    continuation_operation: parent_id,
                    producer_operation: parent_id,
                    selected_target: None,
                },
            )?;
        }
        let mut contained = |parent: usize,
                             child: usize,
                             selected_target: Option<BasicBlockId>|
         -> Result<(), ExecutionError> {
            let parent_id = id(parent)?;
            add(
                &mut expected_len,
                ReachRelationship {
                    operation: id(child)?,
                    parent_operation: parent_id,
                    operand_ordinal: u16::MAX,
                    parent_operand_arity: 0,
                    continuation_operation: parent_id,
                    producer_operation: id(index)?,
                    selected_target,
                },
            )
        };
        match op.role {
            PlanRole::Entry => contained(index, block_first(op.function, original.entry())?, None)?,
            PlanRole::Statement => {
                let next = op.statement.checked_add(1).ok_or_else(mismatch)?;
                let role = if next < block.statements().len() {
                    PlanRole::Statement
                } else {
                    PlanRole::Terminator
                };
                let child = unique_source_operation(plan, work, |candidate| {
                    Ok(candidate.function == op.function
                        && candidate.block == op.block
                        && candidate.statement == next
                        && candidate.role == role)
                })?;
                contained(entry(op.function)?, child, None)?;
            }
            PlanRole::Terminator => match block.terminator() {
                Terminator::Goto { target } => contained(
                    entry(op.function)?,
                    block_first(op.function, *target)?,
                    Some(*target),
                )?,
                Terminator::Branch {
                    then_target,
                    else_target,
                    ..
                } => {
                    for target in [*then_target, *else_target] {
                        contained(
                            entry(op.function)?,
                            block_first(op.function, target)?,
                            Some(target),
                        )?;
                    }
                }
                Terminator::Return { .. } => (),
                _ => return Err(mismatch()),
            },
            PlanRole::Expression => {
                if let ExprKind::Call { function, .. } =
                    &op.expression.as_ref().ok_or_else(mismatch)?.kind
                {
                    contained(index, entry(*function)?, None)?;
                }
            }
        }
    }
    if expected_len != plan.relationships.len() {
        return Err(mismatch());
    }
    Ok(())
}

/// Original-MIR call/entry/Return association for a prospective nonroot
/// call-result hold. This is a necessary static component only: it does not
/// select a carrier row, prove the liveness graph, authenticate a work or
/// activation occurrence, or authorize a plan or view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct HoldStaticAssociation {
    pub(super) caller: FunctionId,
    pub(super) callee: FunctionId,
    pub(super) call: u32,
    pub(super) entry: u32,
    pub(super) return_operation: u32,
    pub(super) continuation: u32,
    pub(super) arguments: u16,
}

/// Derive the exact bounded Stage N1 association from the retained approved
/// executable. The complete relationship table is independently reconstructed
/// before consulting its rows; no supplied hold annotation, event payload,
/// candidate coloring, or peer execution supplies these static identities.
/// The admitted leaf callees have a single statement-free Return block. Actual
/// suspension, entry cuts, work IDs and return/terminal ancestry must still be
/// authenticated in ordered replay, with all work charged to its shared budget.
pub(super) fn derive_hold_static_association(
    plan: &NativePlanV1<'_>,
    call: usize,
) -> Result<HoldStaticAssociation, ExecutionError> {
    relationships(plan)?;
    hold_static_association_from_source(plan, call, &no_work)
}

pub(super) fn hold_static_association_from_source(
    plan: &NativePlanV1<'_>,
    call: usize,
    work: SourceWork<'_>,
) -> Result<HoldStaticAssociation, ExecutionError> {
    use super::plan::ReachRelationship;
    work(1)?;
    let call_op = plan.operations.get(call).ok_or_else(mismatch)?;
    if call_op.role != PlanRole::Expression || call_op.function != plan.root {
        return Err(mismatch());
    }
    let call_expr = call_op.expression.as_ref().ok_or_else(mismatch)?;
    let ExprKind::Call {
        function: callee,
        arguments,
    } = &call_expr.kind
    else {
        return Err(mismatch());
    };
    if *callee == plan.root || arguments.len() > 1 {
        return Err(mismatch());
    }
    let callee_mir = source_function(plan, *callee, work)?;
    work(1)?;
    let mut blocks = callee_mir.blocks();
    let (block_id, block) = blocks.next().ok_or_else(mismatch)?;
    if blocks.next().is_some() || block_id != callee_mir.entry() || !block.statements().is_empty() {
        return Err(mismatch());
    }
    let Terminator::Return { value } = block.terminator() else {
        return Err(mismatch());
    };
    if value.ty != call_expr.ty {
        return Err(mismatch());
    }
    let unique = |role: PlanRole| {
        unique_source_operation(plan, work, |op| {
            Ok(op.function == *callee && op.block == block_id && op.role == role)
        })
    };
    let entry = unique(PlanRole::Entry)?;
    let ret = unique(PlanRole::Terminator)?;
    let ret_op = plan.operations.get(ret).ok_or_else(mismatch)?;
    let [operand] = ret_op.children.as_slice() else {
        return Err(mismatch());
    };
    let proposal = plan
        .operations
        .get(*operand)
        .and_then(|op| op.expression.as_ref())
        .ok_or_else(mismatch)?;
    if !expression_matches(proposal, value, work)? {
        return Err(mismatch());
    }
    let id = |index: usize| u32::try_from(index).map_err(|_| mismatch());
    let (call, entry, ret) = (id(call)?, id(entry)?, id(ret)?);
    let entry_row = ReachRelationship {
        operation: entry,
        parent_operation: call,
        operand_ordinal: u16::MAX,
        parent_operand_arity: 0,
        continuation_operation: call,
        producer_operation: call,
        selected_target: None,
    };
    let return_row = ReachRelationship {
        operation: ret,
        parent_operation: entry,
        operand_ordinal: u16::MAX,
        parent_operand_arity: 0,
        continuation_operation: entry,
        producer_operation: entry,
        selected_target: None,
    };
    let mut associations = [0usize; 2];
    for row in &plan.relationships {
        work(1)?;
        associations[0] += usize::from(*row == entry_row);
        associations[1] += usize::from(*row == return_row);
    }
    if associations != [1, 1] {
        return Err(mismatch());
    }
    Ok(HoldStaticAssociation {
        caller: call_op.function,
        callee: *callee,
        call,
        entry,
        return_operation: ret,
        continuation: call,
        arguments: u16::try_from(arguments.len()).map_err(|_| mismatch())?,
    })
}

/// Compare a proposed binding with the independently derived static facts.
/// This intentionally does not accept a color or any dynamic identity.
pub(super) fn validate_hold_static_association(
    plan: &NativePlanV1<'_>,
    proposed: HoldStaticAssociation,
) -> Result<(), ExecutionError> {
    let call = usize::try_from(proposed.call).map_err(|_| mismatch())?;
    if derive_hold_static_association(plan, call)? != proposed {
        return Err(mismatch());
    }
    Ok(())
}

/// Re-extract every edge from the original approved closure in structural
/// function/block order, including both Branch alternatives in written order.
/// A dynamically selected edge still needs its same-invocation Bool proof.
pub(super) fn edges(plan: &NativePlanV1<'_>) -> Result<(), ExecutionError> {
    structural(plan)?;
    let contract = super::admit::admit(plan.fixture, plan.root)?;
    edges_from_source(plan, &contract, &no_work)
}

pub(super) fn edges_accounted(
    plan: &NativePlanV1<'_>,
    retained: &super::super::contract::Contract<'_>,
    budget: &super::compute_join_budget::Budget<'_, '_, '_>,
) -> Result<(), ExecutionError> {
    edges_from_source(plan, retained, &|units| budget.work(units))
}

fn edges_from_source(
    plan: &NativePlanV1<'_>,
    retained: &super::super::contract::Contract<'_>,
    work: SourceWork<'_>,
) -> Result<(), ExecutionError> {
    use super::plan::{EdgeKind, PlanEdge};
    let mut cursor = 0;
    for &function in retained.functions() {
        let original = source_function(plan, function, work)?;
        for (source, block) in original.blocks() {
            work(1)?;
            let mut add = |target: BasicBlockId, kind: EdgeKind| -> Result<(), ExecutionError> {
                work(1)?;
                if cursor >= 18 {
                    return Err(mismatch());
                }
                source_block(original, target, work)?;
                let expected = PlanEdge {
                    id: u32::try_from(cursor).map_err(|_| mismatch())?,
                    function,
                    source,
                    target,
                    kind,
                };
                if plan.edges.get(cursor) != Some(&expected) {
                    return Err(mismatch());
                }
                cursor += 1;
                Ok(())
            };
            match block.terminator() {
                Terminator::Goto { target } => add(*target, EdgeKind::Goto)?,
                Terminator::Branch {
                    then_target,
                    else_target,
                    ..
                } => {
                    add(*then_target, EdgeKind::BranchTrue)?;
                    add(*else_target, EdgeKind::BranchFalse)?;
                }
                Terminator::Return { .. } => (),
                _ => return Err(mismatch()),
            }
        }
    }
    if cursor != plan.edges.len() {
        return Err(mismatch());
    }
    Ok(())
}

/// Check the FA3 linkage portion of every proposed operation template. This
/// guard is necessary but not a plan seal: exact cut, condition, slot,
/// liveness, occurrence and responsibility derivations are still required.
pub(super) fn template_linkage(plan: &NativePlanV1<'_>) -> Result<(), ExecutionError> {
    relationships(plan)?;
    edges(plan)?;
    for index in 0..plan.operations.len() {
        template_linkage_one(plan, index)?;
    }
    Ok(())
}

/// Check exactly four normal-path short templates. This is only partial source
/// validation: every closure operation and every control still needs a complete
/// independent plan proof before a `ValidatedPlan` may be constructed.
pub(super) fn short_template_linkage(plan: &NativePlanV1<'_>) -> Result<(), ExecutionError> {
    use crate::hir::BinaryOp;
    relationships(plan)?;
    edges(plan)?;
    if plan.root.0 != 4 {
        return Err(mismatch());
    }
    let mut entries = plan
        .operations
        .iter()
        .enumerate()
        .filter(|(_, op)| op.function == plan.root && op.role == PlanRole::Entry);
    let entry = entries
        .next()
        .map(|(index, _)| index)
        .ok_or_else(mismatch)?;
    if entries.next().is_some() {
        return Err(mismatch());
    }
    let original = plan.executable.function(plan.root)?;
    let mut returns = plan.operations.iter().enumerate().filter(|(_, op)| {
        op.function == plan.root && op.block == original.entry() && op.role == PlanRole::Terminator
    });
    let ret = returns
        .next()
        .map(|(index, _)| index)
        .ok_or_else(mismatch)?;
    if returns.next().is_some() {
        return Err(mismatch());
    }
    let mut ands = plan.operations.iter().enumerate().filter(|(_, op)| {
        op.function == plan.root
            && matches!(
                op.expression.as_ref().map(|e| &e.kind),
                Some(ExprKind::Binary {
                    op: BinaryOp::And,
                    ..
                })
            )
    });
    let and = ands.next().map(|(index, _)| index).ok_or_else(mismatch)?;
    if ands.next().is_some() || plan.operations[ret].children.as_slice() != [and] {
        return Err(mismatch());
    }
    let lhs = *plan.operations[and].children.first().ok_or_else(mismatch)?;
    if !matches!(
        plan.operations
            .get(lhs)
            .and_then(|op| op.expression.as_ref())
            .map(|e| &e.kind),
        Some(ExprKind::BoolLiteral(false))
    ) {
        return Err(mismatch());
    }
    for index in [entry, ret, and, lhs] {
        template_linkage_one(plan, index)?;
    }
    Ok(())
}

fn template_linkage_one(plan: &NativePlanV1<'_>, index: usize) -> Result<(), ExecutionError> {
    use super::plan::{
        CompletionDisposition, CompletionTarget, CutKind, EventCondition, EventKind,
        EventOperand as O, ExitTarget, SuspensionReason,
    };
    let pack_is = |operand: &O, low: &O, high: &O| match operand {
        O::Pack32(a, b) => a.as_ref() == low && b.as_ref() == high,
        _ => false,
    };
    let op = plan.operations.get(index).ok_or_else(mismatch)?;
    let facts = op.facts.as_ref().ok_or_else(mismatch)?;
    if facts.template.len() > 16_384 {
        return Err(mismatch());
    }
    let operation = u32::try_from(index).map_err(|_| mismatch())?;
    let first = plan
        .relationships
        .iter()
        .find(|row| row.operation == operation)
        .ok_or_else(mismatch)?;
    let mut reached = None;
    let mut fuel_cut = None;
    for (step_index, step) in facts.template.iter().enumerate() {
        if event_operand_bound(&step.activation, 0)? > u64::from(u32::MAX) {
            return Err(mismatch());
        }
        if step.kind != EventKind::OpSuspend && step.suspension_reason.is_some() {
            return Err(mismatch());
        }
        if step.kind != EventKind::OpComplete && step.completion.is_some() {
            return Err(mismatch());
        }
        if step.kind == EventKind::Cut && step.cut == Some(CutKind::Fuel) {
            if fuel_cut.replace(step_index).is_some() || step.condition != EventCondition::Always {
                return Err(mismatch());
            }
        }
        match step.kind {
            EventKind::OpReached => {
                if reached.replace(step_index).is_some() || step.condition != EventCondition::Always
                {
                    return Err(mismatch());
                }
                if plan
                    .relationships
                    .iter()
                    .filter(|row| row.operation == operation)
                    .any(|row| {
                        row.operand_ordinal != first.operand_ordinal
                            || row.parent_operand_arity != first.parent_operand_arity
                    })
                    || step.subject != O::WorkId
                    || !matches!(&step.payload0, O::Pack32_16_16(a, b, c)
                        if a.as_ref() == &O::ParentWorkId && b.as_ref() == &O::Constant(u64::from(first.operand_ordinal))
                            && c.as_ref() == &O::Constant(u64::from(first.parent_operand_arity)))
                    || !pack_is(
                        &step.payload1,
                        &O::ContinuationOperation,
                        &O::ProducerOperation,
                    )
                {
                    return Err(mismatch());
                }
            }
            EventKind::OpSuspend => {
                let child = step.child.ok_or_else(mismatch)?;
                let reason = step.suspension_reason.ok_or_else(mismatch)?;
                let reason_id = match reason {
                    SuspensionReason::Child => 1,
                    SuspensionReason::Call => 2,
                    SuspensionReason::Control => 3,
                };
                let mut rows = plan.relationships.iter().filter(|row| {
                    row.operation as usize == child
                        && row.parent_operation == operation
                        && row.continuation_operation == operation
                        && row.producer_operation == operation
                        && row.selected_target.is_none()
                        && if reason == SuspensionReason::Call {
                            row.operand_ordinal == u16::MAX && row.parent_operand_arity == 0
                        } else {
                            row.operand_ordinal != u16::MAX && row.parent_operand_arity > 0
                        }
                });
                if rows.next().is_none()
                    || rows.next().is_some()
                    || step.subject != O::WorkId
                    || !pack_is(
                        &step.payload0,
                        &O::ChildWorkId,
                        &O::Constant(u64::try_from(child).map_err(|_| mismatch())?),
                    )
                    || !pack_is(
                        &step.payload1,
                        &O::Constant(u64::from(operation)),
                        &O::Constant(reason_id),
                    )
                {
                    return Err(mismatch());
                }
            }
            EventKind::OpComplete => {
                let completion = step.completion.ok_or_else(mismatch)?;
                if step.child.is_some() {
                    return Err(mismatch());
                }
                let disposition = match completion.disposition {
                    CompletionDisposition::Value => 1,
                    CompletionDisposition::Control => 2,
                    CompletionDisposition::NoValue => 3,
                    CompletionDisposition::Terminal => 4,
                };
                let slot = match completion.result_slot {
                    Some(slot) if slot < 16 => u64::from(slot),
                    Some(_) => return Err(mismatch()),
                    None => u64::from(u32::MAX),
                };
                if step.subject != O::WorkId
                    || !pack_is(
                        &step.payload0,
                        &O::Constant(disposition),
                        &O::Constant(slot),
                    )
                {
                    return Err(mismatch());
                }
                let matches_target = match completion.target {
                    CompletionTarget::ResumeParent { parent_operation } => {
                        if !plan.relationships.iter().any(|row| {
                            row.operation == operation && row.parent_operation == parent_operation
                        }) || parent_operation == u32::MAX
                        {
                            return Err(mismatch());
                        }
                        pack_is(
                            &step.payload1,
                            &O::ParentWorkId,
                            &O::Constant(u64::from(parent_operation)),
                        )
                    }
                    CompletionTarget::Fresh { relationship } => {
                        if !plan.relationships.contains(&relationship)
                            || relationship.producer_operation != operation
                            || relationship.parent_operation == u32::MAX
                            || relationship.operand_ordinal != u16::MAX
                            || relationship.parent_operand_arity != 0
                        {
                            return Err(mismatch());
                        }
                        pack_is(
                            &step.payload1,
                            &O::NextWorkId,
                            &O::Constant(u64::from(relationship.operation)),
                        )
                    }
                    CompletionTarget::NoSuccessor => {
                        if operation != super::plan::root_relationship(plan)?.operation {
                            return Err(mismatch());
                        }
                        pack_is(
                            &step.payload1,
                            &O::Constant(0),
                            &O::Constant(u64::from(u32::MAX)),
                        )
                    }
                };
                if !matches_target {
                    return Err(mismatch());
                }
            }
            _ => (),
        }
    }
    let reached = reached.ok_or_else(mismatch)?;
    let fuel_cut = fuel_cut.ok_or_else(mismatch)?;
    if fuel_cut < reached
        && (facts.template[fuel_cut].failure_target != ExitTarget::Continue(reached)
            || facts.template[reached].failure_target != ExitTarget::LimitUnwind)
    {
        return Err(mismatch());
    }
    Ok(())
}

/// Necessary bounded arithmetic checks only. This cannot establish that a
/// reserve belongs to a real reached occurrence or validate its ordering; a
/// separate original-MIR expansion and exact ledger comparison are mandatory.
pub(super) fn geometry_arithmetic(plan: &NativePlanV1<'_>) -> Result<(), ExecutionError> {
    use super::plan::GeometryVector;
    if plan.geometry.len() > 16_384 {
        return Err(mismatch());
    }
    for cut in &plan.geometry {
        if cut.operation >= plan.operations.len() || cut.occurrence == 0 || cut.components.len() > 2
        {
            return Err(mismatch());
        }
        let mut prospective = cut.current_bytes;
        for (i, part) in cut.components.iter().enumerate() {
            let unit = match part.vector {
                GeometryVector::Frames => 88,
                GeometryVector::Tasks => 136,
                GeometryVector::Values => 48,
                GeometryVector::FrameSlots => 64,
                GeometryVector::RecordFields => 56,
                GeometryVector::PublicFields => 24,
            };
            if part.unit_bytes != unit
                || part.before.length > part.before.capacity
                || part.after.length > part.after.capacity
                || part.after.capacity < part.before.capacity
                || part.grows != (part.after.capacity > part.before.capacity)
                || cut.components[..i]
                    .iter()
                    .any(|other| other.vector == part.vector && other.instance == part.instance)
            {
                return Err(mismatch());
            }
            let growth = u64::from(part.after.capacity - part.before.capacity);
            prospective = prospective
                .checked_add(growth.checked_mul(unit).ok_or_else(mismatch)?)
                .ok_or_else(mismatch)?;
        }
        if prospective != cut.prospective_bytes
            || cut.succeeded != (prospective <= cut.limit)
            || (cut.retained && !cut.succeeded)
        {
            return Err(mismatch());
        }
    }
    Ok(())
}

/// Independently check the five proposed short-root logical-storage prefixes.
/// This uses the original MIR, the sealed predecessor units, and a separate
/// fixed scalar capacity model; it never calls GeometryBook or short_trace.
/// Event order, actual allocator behavior, other roots and the complete plan
/// proof remain separate and this function cannot authorize emission.
pub(super) fn short_scenarios(
    plan: &NativePlanV1<'_>,
    scenarios: &[super::geometry::ShortScenario],
) -> Result<(), ExecutionError> {
    use super::geometry::{ShortCase, ShortLimits, ShortOutcome};
    use super::plan::{GeometryVector as V, Publication as P};
    use crate::hir::BinaryOp;
    structural(plan)?;
    let contract = super::admit::admit(plan.fixture, plan.root)?;
    let schedule = contract.schedule();
    if plan.root.0 != 4 || schedule.machine[..3] != [88, 136, 48] || scenarios.len() != 5 {
        return Err(mismatch());
    }
    let original = plan.executable.function(plan.root)?;
    let (_, block) = original
        .blocks()
        .find(|(id, _)| *id == original.entry())
        .ok_or_else(mismatch)?;
    if !block.statements().is_empty() {
        return Err(mismatch());
    }
    let Terminator::Return { value } = block.terminator() else {
        return Err(mismatch());
    };
    let ExprKind::Binary {
        op: BinaryOp::And,
        left,
        ..
    } = &value.kind
    else {
        return Err(mismatch());
    };
    if !matches!(&left.kind, ExprKind::BoolLiteral(false)) {
        return Err(mismatch());
    }
    let find = |role: PlanRole, span: crate::lexer::Span| -> Result<usize, ExecutionError> {
        let mut rows = plan
            .operations
            .iter()
            .enumerate()
            .filter(|(_, op)| op.function == plan.root && op.role == role && op.origin == span);
        let first = rows.next().map(|(index, _)| index).ok_or_else(mismatch)?;
        if rows.next().is_some() {
            return Err(mismatch());
        }
        Ok(first)
    };
    let entry = find(
        PlanRole::Entry,
        plan.executable.program.function(plan.root).span(),
    )?;
    let ret = find(
        PlanRole::Terminator,
        plan.executable.origin(plan.root, original.entry())?.span,
    )?;
    let and = find(PlanRole::Expression, value.span)?;
    let lhs = find(PlanRole::Expression, left.span)?;
    // Each independent row is (owner, ordinal, vector, publication, current,
    // prospective, vector length/capacity before, capacity after, live F/T/V).
    let rows = [
        (entry, 0, V::Frames, P::Frame, 0, 88, 0, 0, 1, 0, 0, 0),
        (entry, 1, V::Tasks, P::Task, 88, 224, 0, 0, 1, 1, 0, 0),
        (ret, 0, V::Tasks, P::Task, 224, 360, 1, 1, 2, 1, 1, 0),
        (and, 0, V::Tasks, P::Task, 360, 496, 2, 2, 3, 1, 2, 0),
        (lhs, 0, V::Values, P::Value, 496, 544, 0, 0, 1, 1, 2, 0),
        (and, 1, V::Values, P::Value, 544, 544, 0, 1, 1, 1, 1, 0),
        (ret, 1, V::Values, P::Value, 544, 544, 0, 1, 1, 1, 0, 0),
    ];
    let nominal = ShortLimits {
        fuel: 4,
        call_depth: 2,
        expression_depth: 2,
        storage: 544,
    };
    let expected = [
        (
            ShortCase::Nominal,
            nominal,
            ShortOutcome::ReturnedFalse,
            4,
            544,
            544,
            7,
        ),
        (
            ShortCase::Fuel3,
            ShortLimits { fuel: 3, ..nominal },
            ShortOutcome::FuelLimit { operation: lhs },
            3,
            496,
            496,
            4,
        ),
        (
            ShortCase::ExpressionDepth1,
            ShortLimits {
                expression_depth: 1,
                ..nominal
            },
            ShortOutcome::ExpressionDepthLimit { operation: lhs },
            4,
            496,
            496,
            4,
        ),
        (
            ShortCase::Storage543,
            ShortLimits {
                storage: 543,
                ..nominal
            },
            ShortOutcome::StorageLimit { operation: lhs },
            4,
            496,
            544,
            5,
        ),
        (
            ShortCase::CallDepth1,
            ShortLimits {
                call_depth: 1,
                ..nominal
            },
            ShortOutcome::ReturnedFalse,
            4,
            544,
            544,
            7,
        ),
    ];
    for (scenario, (case, limits, outcome, fuel, retained, maximum, count)) in
        scenarios.iter().zip(expected)
    {
        if scenario.case != case
            || scenario.limits != limits
            || scenario.outcome != outcome
            || scenario.fuel_used != fuel
            || scenario.retained_storage != retained
            || scenario.attempted_high_water != maximum
            || scenario.cuts.len() != count
        {
            return Err(mismatch());
        }
        for (
            cut,
            (
                operation,
                ordinal,
                vector,
                publication,
                current,
                prospective,
                length,
                before,
                after,
                frames,
                tasks,
                values,
            ),
        ) in scenario.cuts.iter().zip(rows)
        {
            let passed = prospective <= limits.storage;
            let unit = match vector {
                V::Frames => 88,
                V::Tasks => 136,
                V::Values => 48,
                _ => return Err(mismatch()),
            };
            if cut.operation != operation
                || cut.occurrence != 1
                || cut.cut_ordinal != ordinal
                || cut.publication != publication
                || cut.current_bytes != current
                || cut.prospective_bytes != prospective
                || cut.live_frames_before != frames
                || cut.live_tasks_before != tasks
                || cut.live_values_before != values
                || cut.limit != limits.storage
                || cut.succeeded != passed
                || cut.retained != passed
                || cut.components.len() != 1
            {
                return Err(mismatch());
            }
            let component = &cut.components[0];
            if component.vector != vector
                || component.instance != 0
                || component.unit_bytes != unit
                || component.before.length != length
                || component.before.capacity != before
                || component.after.length != length
                || component.after.capacity != after
                || component.grows != (after > before)
            {
                return Err(mismatch());
            }
        }
    }
    Ok(())
}

/// Independently validate the two wide-trap storage-neighbor predictions.
/// The fixed sequence below is derived from the retained original MIR and
/// Machine's queue order, not from GeometryBook or from a peer invocation.
/// It establishes neither runtime allocator behavior nor an event/plan seal.
pub(super) fn wide_neighbors(
    plan: &NativePlanV1<'_>,
    limit: u64,
    book: &super::geometry::GeometryBook,
    published: bool,
) -> Result<(), ExecutionError> {
    use super::plan::{GeometryVector as V, Publication as P};
    use crate::hir::BinaryOp;
    structural(plan)?;
    let contract = super::admit::admit(plan.fixture, plan.root)?;
    if plan.root.0 != 6
        || !matches!(limit, 951 | 952)
        || contract.schedule().machine[..3] != [88, 136, 48]
    {
        return Err(mismatch());
    }
    let root = plan.executable.function(plan.root)?;
    let seed_id = FunctionId(5);
    let seed = plan.executable.function(seed_id)?;
    let (_, root_block) = root
        .blocks()
        .find(|(id, _)| *id == root.entry())
        .ok_or_else(mismatch)?;
    let (_, seed_block) = seed
        .blocks()
        .find(|(id, _)| *id == seed.entry())
        .ok_or_else(mismatch)?;
    if !root_block.statements().is_empty() || !seed_block.statements().is_empty() {
        return Err(mismatch());
    }
    let Terminator::Return { value: binary } = root_block.terminator() else {
        return Err(mismatch());
    };
    let ExprKind::Binary {
        op: BinaryOp::Subtract,
        left,
        right,
    } = &binary.kind
    else {
        return Err(mismatch());
    };
    if !matches!(&left.kind, ExprKind::Call { function, arguments } if *function == seed_id && arguments.is_empty())
        || !matches!(&right.kind, ExprKind::IntegerLiteral(1))
    {
        return Err(mismatch());
    }
    let Terminator::Return { value: seed_value } = seed_block.terminator() else {
        return Err(mismatch());
    };
    if !matches!(&seed_value.kind, ExprKind::FormedRangeLiteral(v) if *v == i64::MIN) {
        return Err(mismatch());
    }
    let find = |function: FunctionId,
                role: PlanRole,
                span: crate::lexer::Span|
     -> Result<usize, ExecutionError> {
        let mut found = plan
            .operations
            .iter()
            .enumerate()
            .filter(|(_, op)| op.function == function && op.role == role && op.origin == span);
        let index = found.next().map(|(index, _)| index).ok_or_else(mismatch)?;
        if found.next().is_some() {
            return Err(mismatch());
        }
        Ok(index)
    };
    let root_entry = find(
        plan.root,
        PlanRole::Entry,
        plan.executable.program.function(plan.root).span(),
    )?;
    let seed_entry = find(
        seed_id,
        PlanRole::Entry,
        plan.executable.program.function(seed_id).span(),
    )?;
    let root_return = find(
        plan.root,
        PlanRole::Terminator,
        plan.executable.origin(plan.root, root.entry())?.span,
    )?;
    let seed_return = find(
        seed_id,
        PlanRole::Terminator,
        plan.executable.origin(seed_id, seed.entry())?.span,
    )?;
    let binary_op = find(plan.root, PlanRole::Expression, binary.span)?;
    let seed_expr = find(seed_id, PlanRole::Expression, seed_value.span)?;
    let rhs = find(plan.root, PlanRole::Expression, right.span)?;
    // (owner, ordinal, vector, publication, current, attempted, length,
    // before capacity, after capacity, live frame/task/value counts).
    let expected = [
        (root_entry, 0, V::Frames, P::Frame, 0, 88, 0, 0, 1, 0, 0, 0),
        (root_entry, 1, V::Tasks, P::Task, 88, 224, 0, 0, 1, 1, 0, 0),
        (
            root_return,
            0,
            V::Tasks,
            P::Task,
            224,
            360,
            1,
            1,
            2,
            1,
            1,
            0,
        ),
        (binary_op, 0, V::Tasks, P::Task, 360, 496, 2, 2, 3, 1, 2, 0),
        (binary_op, 1, V::Tasks, P::Task, 496, 632, 3, 3, 4, 1, 3, 0),
        (
            seed_entry,
            0,
            V::Frames,
            P::Frame,
            632,
            720,
            1,
            1,
            2,
            1,
            3,
            0,
        ),
        (
            seed_return,
            0,
            V::Tasks,
            P::Task,
            720,
            856,
            4,
            4,
            5,
            2,
            4,
            0,
        ),
        (
            seed_expr,
            0,
            V::Values,
            P::Value,
            856,
            904,
            0,
            0,
            1,
            2,
            4,
            0,
        ),
        (
            seed_return,
            1,
            V::Values,
            P::Value,
            904,
            904,
            0,
            1,
            1,
            2,
            3,
            0,
        ),
        (rhs, 0, V::Values, P::Value, 904, 952, 1, 1, 2, 1, 2, 1),
    ];
    if book.rows().len() != expected.len()
        || published != (limit == 952)
        || book.current() != (if published { 952 } else { 904 })
        || book.maximum_attempted() != 952
    {
        return Err(mismatch());
    }
    for (
        cut,
        (
            owner,
            ordinal,
            vector,
            publication,
            current,
            attempted,
            length,
            before,
            after,
            frames,
            tasks,
            values,
        ),
    ) in book.rows().iter().zip(expected)
    {
        let passed = attempted <= limit;
        let unit = match vector {
            V::Frames => 88,
            V::Tasks => 136,
            V::Values => 48,
            _ => return Err(mismatch()),
        };
        if cut.operation != owner
            || cut.occurrence != 1
            || cut.cut_ordinal != ordinal
            || cut.publication != publication
            || cut.current_bytes != current
            || cut.prospective_bytes != attempted
            || cut.live_frames_before != frames
            || cut.live_tasks_before != tasks
            || cut.live_values_before != values
            || cut.limit != limit
            || cut.succeeded != passed
            || cut.retained != passed
            || cut.components.len() != 1
        {
            return Err(mismatch());
        }
        let part = &cut.components[0];
        if part.vector != vector
            || part.instance != 0
            || part.unit_bytes != unit
            || part.before.length != length
            || part.before.capacity != before
            || part.after.length != length
            || part.after.capacity != after
            || part.grows != (after > before)
        {
            return Err(mismatch());
        }
    }
    Ok(())
}

/// Independently bind each wide neighbor's ten storage cuts to its original
/// operation-local template position. This is a necessary static guard only;
/// it does not replay any actual carrier or authorize a validated plan.
pub(super) fn wide_bindings(
    plan: &NativePlanV1<'_>,
    limit: u64,
    book: &super::geometry::GeometryBook,
    published: bool,
    bindings: &[super::geometry::ShortCutBinding],
) -> Result<(), ExecutionError> {
    use super::plan::{
        CutKind, EventCondition as C, EventKind as E, EventOperand as O, Publication as P,
    };
    wide_neighbors(plan, limit, book, published)?;
    let unique = |function: usize, role: PlanRole| -> Result<usize, ExecutionError> {
        let mut found = plan
            .operations
            .iter()
            .enumerate()
            .filter(|(_, op)| op.function.0 == function && op.role == role);
        let index = found.next().map(|(i, _)| i).ok_or_else(mismatch)?;
        if found.next().is_some() {
            return Err(mismatch());
        }
        Ok(index)
    };
    let root_entry = unique(6, PlanRole::Entry)?;
    let seed_entry = unique(5, PlanRole::Entry)?;
    let root_return = unique(6, PlanRole::Terminator)?;
    let seed_return = unique(5, PlanRole::Terminator)?;
    let binary = *plan.operations[root_return]
        .children
        .first()
        .ok_or_else(mismatch)?;
    let rhs = *plan
        .operations
        .get(binary)
        .and_then(|op| op.children.get(1))
        .ok_or_else(mismatch)?;
    let seed_value = *plan.operations[seed_return]
        .children
        .first()
        .ok_or_else(mismatch)?;
    let expected = [
        (root_entry, 0, P::Frame, 3, C::Always, None),
        (root_entry, 1, P::Task, 5, C::OnGrowth, Some(0)),
        (root_return, 0, P::Task, 2, C::OnGrowth, Some(0)),
        (binary, 0, P::Task, 3, C::OnGrowth, Some(0)),
        (binary, 1, P::Task, 4, C::OnGrowth, Some(0)),
        (seed_entry, 0, P::Frame, 3, C::Always, None),
        (seed_return, 0, P::Task, 2, C::OnGrowth, Some(0)),
        (seed_value, 0, P::Value, 3, C::Always, None),
        (seed_return, 1, P::Value, 4, C::OnSuccess, None),
        (rhs, 0, P::Value, 3, C::Always, None),
    ];
    if bindings.len() != expected.len() {
        return Err(mismatch());
    }
    for ((cut, binding), (operation, ordinal, publication, index, condition, growth)) in
        book.rows().iter().zip(bindings).zip(expected)
    {
        let step = plan
            .operations
            .get(operation)
            .and_then(|op| op.facts.as_ref())
            .and_then(|facts| facts.template.get(index))
            .ok_or_else(mismatch)?;
        if cut.operation != operation
            || cut.cut_ordinal != ordinal
            || cut.publication != publication
            || binding.operation != operation
            || binding.occurrence != 1
            || binding.cut_ordinal != ordinal
            || binding.template_index != index
            || step.kind != E::Cut
            || step.cut != Some(CutKind::LogicalStorage)
            || step.condition != condition
            || step.growth_component != growth
            || step.subject != O::Constant(4)
            || step.payload0 != O::CurrentStorage
            || step.payload1 != O::AttemptedStorage
        {
            return Err(mismatch());
        }
    }
    Ok(())
}

/// Independent EV2 shape guard for wide's suspended 951 Binary and its
/// 952 one-live-activation trap continuation. Exact local slot, activation,
/// queue and terminal evidence still requires ordered carrier replay.
pub(super) fn wide_binary_shape(plan: &NativePlanV1<'_>) -> Result<(), ExecutionError> {
    use super::plan::{
        CutKind, EventCondition as C, EventKind as E, EventOperand as O, ExitTarget,
        SlotAction as A,
    };
    structural(plan)?;
    relationships(plan)?;
    if plan.root.0 != 6 {
        return Err(mismatch());
    }
    let mut returns = plan
        .operations
        .iter()
        .filter(|op| op.function == plan.root && op.role == PlanRole::Terminator);
    let ret = returns.next().ok_or_else(mismatch)?;
    if returns.next().is_some() || ret.children.len() != 1 {
        return Err(mismatch());
    }
    let binary = ret.children[0];
    let op = plan.operations.get(binary).ok_or_else(mismatch)?;
    if op.children.len() != 2
        || !matches!(
            op.expression.as_ref().map(|e| &e.kind),
            Some(ExprKind::Binary {
                op: crate::hir::BinaryOp::Subtract,
                ..
            })
        )
    {
        return Err(mismatch());
    }
    let steps = &op.facts.as_ref().ok_or_else(mismatch)?.template;
    if steps.len() != 20 {
        return Err(mismatch());
    }
    let expected = [
        (E::Cut, C::Always, Some(CutKind::Fuel), None),
        (E::OpReached, C::Always, None, None),
        (E::Cut, C::Always, Some(CutKind::ExpressionDepth), None),
        (E::Cut, C::OnGrowth, Some(CutKind::LogicalStorage), None),
        (E::Cut, C::OnGrowth, Some(CutKind::LogicalStorage), None),
        (E::OpSuspend, C::OnSuccess, None, None),
        (E::OpSuspend, C::OnSuccess, None, None),
        (E::SlotWrite, C::OnTrap, None, Some(A::Reserve)),
        (E::SlotWrite, C::OnTrap, None, Some(A::Available)),
        (E::SlotWrite, C::OnTrap, None, Some(A::Vacate)),
        (E::SlotWrite, C::OnTrap, None, Some(A::Vacate)),
        (E::RangeTrap, C::OnTrap, None, None),
        (E::ActivationLeave, C::OnTrap, None, None),
        (E::Terminal, C::OnTrap, None, None),
        (E::SlotWrite, C::OnSuccess, None, Some(A::Vacate)),
        (E::SlotWrite, C::OnSuccess, None, Some(A::Vacate)),
        (E::Cut, C::OnSuccess, Some(CutKind::LogicalStorage), None),
        (E::SlotWrite, C::OnSuccess, None, Some(A::Reserve)),
        (E::SlotWrite, C::OnSuccess, None, Some(A::Available)),
        (E::OpComplete, C::OnSuccess, None, None),
    ];
    for (step, (kind, condition, cut, action)) in steps.iter().zip(expected) {
        if step.kind != kind
            || step.condition != condition
            || step.cut != cut
            || step.slot_action != action
        {
            return Err(mismatch());
        }
    }
    if steps[3].growth_component != Some(0)
        || steps[4].growth_component != Some(0)
        || steps[5].child != Some(op.children[0])
        || steps[6].child != Some(op.children[1])
        || steps[12].activation != O::Constant(0)
        || steps[12].subject != O::ActivationId
        || steps[13].success_target != ExitTarget::TrapUnwind
        || steps[13].failure_target != ExitTarget::TrapUnwind
        || steps[8].payload0 != O::TrapLow
        || steps[8].payload1 != O::TrapHigh
        || steps[11].payload0 != O::TrapLow
        || steps[11].payload1 != O::TrapHigh
    {
        return Err(mismatch());
    }
    // A stopped right child leaves exactly the seven above-parent records;
    // the trap continuation adds seven records and never completes Binary.
    let (lower, published_lower) =
        super::geometry::wide_neighbors(plan, 951).map_err(|_| mismatch())?;
    let (upper, published_upper) =
        super::geometry::wide_neighbors(plan, 952).map_err(|_| mismatch())?;
    wide_neighbors(plan, 951, &lower, published_lower)?;
    wide_neighbors(plan, 952, &upper, published_upper)?;
    if published_lower
        || !published_upper
        || lower.rows().last().ok_or_else(mismatch)?.operation != op.children[1]
        || upper.rows().last().ok_or_else(mismatch)?.operation != op.children[1]
        || i128::from(i64::MIN) - i128::from(1_i64) != -9_223_372_036_854_775_809_i128
    {
        return Err(mismatch());
    }
    Ok(())
}

/// Independent fixed-schedule check of the trap-root 1263/1264 storage
/// neighbors. The row list is derived from the admitted MIR and predecessor
/// queue/storage ownership, not GeometryBook or an interpreter observation.
/// It does not establish native event ordering or runtime allocator behavior.
/// Necessary-only FA6 check for the nominal `trap` seed constructor proposal.
/// This rederives identities and colors from the retained original MIR and
/// nominal liveness, not from the proposed event payloads. It does not prove
/// all-path coloring, dynamic generation custody, replay, or a plan seal.
/// Necessary-only guard for the nominal trap field assignment and RHS.
pub(super) fn trap_assignment(plan: &NativePlanV1<'_>) -> Result<(), ExecutionError> {
    use super::plan::{
        ActivationSource, Completion, CompletionDisposition, CompletionTarget, CutKind as K,
        EventCondition as C, EventKind as E, EventOperand as O, ExitTarget, GenerationRule,
        LifetimeExit, LifetimeExitKind, LifetimePath, Publication as P, Responsibility,
        SlotAction as A, SlotRole, SlotValueKind, SuspensionReason,
    };
    use crate::{
        hir::{ExprKind, ExprType, RangeTypeId, ValueType},
        mir::Statement,
    };
    structural(plan)?;
    relationships(plan)?;
    edges(plan)?;
    let shape = super::plan::trap_structure(plan)?;
    let op = plan.operations.get(shape.assignment).ok_or_else(mismatch)?;
    let rhs = plan
        .operations
        .get(shape.assigned_value)
        .ok_or_else(mismatch)?;
    let block = plan.executable.function(op.function)?.block(op.block);
    let Statement::CopyFieldAssign {
        owner,
        record,
        field,
        value,
        ..
    } = block.statements().get(op.statement).ok_or_else(mismatch)?
    else {
        return Err(mismatch());
    };
    let Statement::Let { local, .. } = block.statements().first().ok_or_else(mismatch)? else {
        return Err(mismatch());
    };
    if owner != local
        || record.0 != 0
        || field.0 != 0
        || rhs.expression.as_ref() != Some(value)
        || !rhs.children.is_empty()
        || !matches!(rhs.expression.as_ref(),Some(expr) if expr.ty==ExprType::Range(RangeTypeId(0))
            && matches!(&expr.kind,ExprKind::FormedRangeLiteral(11)))
    {
        return Err(mismatch());
    }
    // Derive the selected mutable local and field from the retained original
    // program. A color or value of the right shape alone cannot identify the
    // owner, record, or field that the MIR actually assigns.
    let program = &plan.executable.program;
    let owner_decl = program.locals().get(owner.0).ok_or_else(mismatch)?;
    let record_decl = program.records().get(record.0).ok_or_else(mismatch)?;
    let field_decl = program.fields().get(field.0).ok_or_else(mismatch)?;
    if owner_decl.id != *owner
        || owner_decl.function != op.function
        || !owner_decl.mutable
        || owner_decl.ty != ValueType::Record(*record)
        || record_decl.id != *record
        || record_decl.fields.first() != Some(field)
        || field_decl.id != *field
        || field_decl.record != *record
        || field_decl.ty != ValueType::Range(RangeTypeId(0))
        || ExprType::from(field_decl.ty) != value.ty
    {
        return Err(mismatch());
    }
    let incoming = super::plan::contained_relationship(
        plan,
        shape.root_entry,
        shape.initial_let,
        shape.assignment,
        None,
    )?;
    let next = super::plan::contained_relationship(
        plan,
        shape.root_entry,
        shape.assignment,
        shape.root_return,
        None,
    )?;
    let child = super::plan::operand_relationship(plan, shape.assignment, 0)?;
    if child.operation as usize != shape.assigned_value
        || [incoming, next, child]
            .iter()
            .any(|row| !super::plan::relationship_matches(plan, *row))
    {
        return Err(mismatch());
    }
    let (book, terminal) = super::geometry::trap_neighbors(plan, 1264).map_err(|_| mismatch())?;
    trap_neighbors(plan, 1264, &book, terminal)?;
    if !terminal
        || book
            .rows()
            .iter()
            .any(|cut| cut.operation == shape.assignment && cut.publication == P::Task)
        || book
            .rows()
            .iter()
            .filter(|cut| cut.operation == shape.assignment && cut.publication == P::LookupOnly)
            .count()
            != 1
        || book
            .rows()
            .iter()
            .filter(|cut| cut.operation == shape.assigned_value && cut.publication == P::Value)
            .count()
            != 1
    {
        return Err(mismatch());
    }
    let (sites, graph) =
        super::liveness::trap_structural_success_interference(plan).map_err(|_| mismatch())?;
    let mut keys = Vec::new();
    keys.try_reserve_exact(sites.len())
        .map_err(|_| mismatch())?;
    keys.extend(sites.iter().map(|s| s.key));
    let colors = super::liveness::color(&keys, &graph).map_err(|_| mismatch())?;
    super::liveness::validate_trap_structural_colors(plan, &sites, &graph, &colors)
        .map_err(|_| mismatch())?;
    let color = |operation, role| -> Result<u16, ExecutionError> {
        let mut rows = sites.iter().zip(&colors).filter(|(site, _)| {
            site.key.operation as usize == operation
                && site.key.within_operation == 0
                && site.role == role
        });
        let color = *rows.next().map(|(_, value)| value).ok_or_else(mismatch)?;
        if rows.next().is_some() {
            return Err(mismatch());
        }
        Ok(color)
    };
    let owner_color = color(shape.initial_let, super::liveness::SiteRole::Local)?;
    let rhs_color = color(shape.assigned_value, super::liveness::SiteRole::Expression)?;
    if owner_color == rhs_color {
        return Err(mismatch());
    }
    let id = u32::try_from(shape.assignment).map_err(|_| mismatch())?;
    let rhs_id = u32::try_from(shape.assigned_value).map_err(|_| mismatch())?;
    let facts = op.facts.as_ref().ok_or_else(mismatch)?;
    let leaf = rhs.facts.as_ref().ok_or_else(mismatch)?;
    if facts.fuel_charge != 1
        || facts.structural_depth != 0
        || facts.continuation != Some(shape.root_entry)
        || facts.responsibility != Responsibility::Generated
        || !facts.slots.is_empty()
        || facts.template.len() != 7
        || leaf.fuel_charge != 1
        || leaf.structural_depth != 1
        || leaf.continuation != Some(shape.assignment)
        || leaf.responsibility != Responsibility::Generated
        || leaf.slots.len() != 1
        || leaf.template.len() != 7
    {
        return Err(mismatch());
    }
    let site = &leaf.slots[0];
    if site.operation != shape.assigned_value
        || site.role != SlotRole::Expression
        || site.subject != rhs_id
        || site.owner_function != rhs.function
        || site.value_kind != SlotValueKind::Range
        || site.nominal_type != 0
        || site.activation != ActivationSource::Current
        || site.generation != GenerationRule::FirstForSemanticIdentity
        || site.color != rhs_color
        || site.exits.as_slice()
            != [LifetimeExit {
                path: LifetimePath::RangeTrap,
                operation: shape.assignment,
                kind: LifetimeExitKind::Vacant,
            }]
    {
        return Err(mismatch());
    }
    let pack = |a, b| O::Pack32(Box::new(a), Box::new(b));
    let reached = |ordinal, arity| {
        O::Pack32_16_16(
            Box::new(O::ParentWorkId),
            Box::new(O::Constant(ordinal)),
            Box::new(O::Constant(arity)),
        )
    };
    let signature = [
        (E::Cut, C::Always, Some(K::Fuel)),
        (E::OpReached, C::Always, None),
        (E::OpSuspend, C::OnSuccess, None),
        (E::Cut, C::OnSuccess, Some(K::LogicalStorage)),
        (E::SlotWrite, C::OnSuccess, None),
        (E::SlotWrite, C::OnSuccess, None),
        (E::OpComplete, C::OnSuccess, None),
    ];
    let values = [
        (O::Constant(1), O::CurrentFuel, O::AttemptedFuel),
        (
            O::WorkId,
            reached(u64::from(u16::MAX), 0),
            pack(O::ContinuationOperation, O::ProducerOperation),
        ),
        (
            O::WorkId,
            pack(O::ChildWorkId, O::Constant(u64::from(rhs_id))),
            pack(O::Constant(u64::from(id)), O::Constant(1)),
        ),
        (O::Constant(4), O::CurrentStorage, O::AttemptedStorage),
        (
            O::Constant(u64::from(owner_color) | (3u64 << 16)),
            O::ValueBits {
                slot: rhs_color,
                half: 0,
            },
            O::ValueBits {
                slot: owner_color,
                half: 1,
            },
        ),
        (
            O::Constant(u64::from(rhs_color) | (4u64 << 16)),
            O::Constant(0),
            O::Constant(0),
        ),
        (
            O::WorkId,
            pack(O::Constant(3), O::Constant(u64::from(u32::MAX))),
            pack(O::NextWorkId, O::Constant(u64::from(next.operation))),
        ),
    ];
    let leaf_signature = [
        (E::Cut, C::Always, Some(K::Fuel)),
        (E::OpReached, C::Always, None),
        (E::Cut, C::Always, Some(K::ExpressionDepth)),
        (E::Cut, C::Always, Some(K::LogicalStorage)),
        (E::SlotWrite, C::OnSuccess, None),
        (E::SlotWrite, C::OnSuccess, None),
        (E::OpComplete, C::OnSuccess, None),
    ];
    let leaf_values = [
        (O::Constant(1), O::CurrentFuel, O::AttemptedFuel),
        (
            O::WorkId,
            reached(0, 1),
            pack(O::ContinuationOperation, O::ProducerOperation),
        ),
        (O::Constant(3), O::PriorExpressionDepth, O::ExpressionDepth),
        (O::Constant(4), O::CurrentStorage, O::AttemptedStorage),
        (
            O::Constant(u64::from(rhs_color) | (1u64 << 16)),
            O::Pack32_16_16(
                Box::new(O::NextSlotGeneration(rhs_color)),
                Box::new(O::Constant(3)),
                Box::new(O::Constant(1)),
            ),
            pack(O::Constant(u64::from(rhs_id)), O::Constant(0)),
        ),
        (
            O::Constant(u64::from(rhs_color) | (3u64 << 16)),
            O::Constant(11),
            O::Constant(0),
        ),
        (
            O::WorkId,
            pack(O::Constant(1), O::Constant(u64::from(rhs_color))),
            pack(O::ParentWorkId, O::Constant(u64::from(id))),
        ),
    ];
    for (is_leaf, steps, kinds, expected) in [
        (
            false,
            &facts.template,
            signature.as_slice(),
            values.as_slice(),
        ),
        (
            true,
            &leaf.template,
            leaf_signature.as_slice(),
            leaf_values.as_slice(),
        ),
    ] {
        for (i, step) in steps.iter().enumerate() {
            let completion = if i != 6 {
                None
            } else if is_leaf {
                Some(Completion {
                    disposition: CompletionDisposition::Value,
                    result_slot: Some(rhs_color),
                    target: CompletionTarget::ResumeParent {
                        parent_operation: id,
                    },
                })
            } else {
                Some(Completion {
                    disposition: CompletionDisposition::NoValue,
                    result_slot: None,
                    target: CompletionTarget::Fresh { relationship: next },
                })
            };
            if (step.kind, step.condition, step.cut) != kinds[i]
                || (
                    step.subject.clone(),
                    step.payload0.clone(),
                    step.payload1.clone(),
                ) != expected[i]
                || step.activation != O::ActivationId
                || step.child
                    != if !is_leaf && i == 2 {
                        Some(shape.assigned_value)
                    } else {
                        None
                    }
                || step.suspension_reason
                    != if !is_leaf && i == 2 {
                        Some(SuspensionReason::Child)
                    } else {
                        None
                    }
                || step.completion != completion
                || step.growth_component.is_some()
                || step.transfer.is_some()
                || step.source_slot
                    != if !is_leaf && (i == 4 || i == 5) {
                        Some(rhs_color)
                    } else {
                        None
                    }
                || step.destination_slot
                    != if is_leaf && (i == 4 || i == 5) {
                        Some(rhs_color)
                    } else if !is_leaf && i == 4 {
                        Some(owner_color)
                    } else {
                        None
                    }
                || step.slot_action
                    != if is_leaf && i == 4 {
                        Some(A::Reserve)
                    } else if is_leaf && i == 5 {
                        Some(A::Available)
                    } else if !is_leaf && i == 4 {
                        Some(A::InPlaceMutation)
                    } else if !is_leaf && i == 5 {
                        Some(A::Vacate)
                    } else {
                        None
                    }
                || (step.mask_before, step.mask_after, step.detail)
                    != if !is_leaf && i == 4 {
                        (3, 3, 0)
                    } else {
                        (0, 0, 0)
                    }
                || step.success_target
                    != if i == 6 {
                        ExitTarget::Return
                    } else {
                        ExitTarget::Continue(i + 1)
                    }
                || step.failure_target
                    != if i == 0 {
                        ExitTarget::Continue(1)
                    } else if i == 1 || step.kind == E::Cut {
                        ExitTarget::LimitUnwind
                    } else if i == 6 {
                        ExitTarget::Return
                    } else {
                        ExitTarget::Continue(i + 1)
                    }
            {
                return Err(mismatch());
            }
        }
    }
    Ok(())
}

/// Necessary-only binding of the assignment pair to the independently
/// checked owner declaration/reservation and RHS producer. This does not
/// establish dynamic slot availability, generations, event replay, or a plan
/// seal; callers must prove those separately before authorizing execution.
pub(super) fn trap_assignment_pair_bindings(plan: &NativePlanV1<'_>) -> Result<(), ExecutionError> {
    use super::plan::{SlotAction, SlotRole, SlotValueKind};
    trap_assignment(plan)?;
    trap_seed_call_and_let(plan)?;
    let shape = super::plan::trap_structure(plan)?;
    let owner_op = plan
        .operations
        .get(shape.initial_let)
        .ok_or_else(mismatch)?;
    let rhs_op = plan
        .operations
        .get(shape.assigned_value)
        .ok_or_else(mismatch)?;
    let assign_op = plan.operations.get(shape.assignment).ok_or_else(mismatch)?;
    let owner = owner_op
        .facts
        .as_ref()
        .and_then(|facts| facts.slots.first())
        .ok_or_else(mismatch)?;
    let rhs = rhs_op
        .facts
        .as_ref()
        .and_then(|facts| facts.slots.first())
        .ok_or_else(mismatch)?;
    let assignment = assign_op.facts.as_ref().ok_or_else(mismatch)?;
    let write = assignment.template.get(4).ok_or_else(mismatch)?;
    let vacancy = assignment.template.get(5).ok_or_else(mismatch)?;
    if owner.operation != shape.initial_let
        || owner.owner_function != assign_op.function
        || owner.role != SlotRole::Local
        || owner.value_kind != SlotValueKind::State
        || owner.nominal_type != 0x8000_0000
        || rhs.operation != shape.assigned_value
        || rhs.owner_function != assign_op.function
        || rhs.role != SlotRole::Expression
        || rhs.value_kind != SlotValueKind::Range
        || rhs.nominal_type != 0
        || owner.color == rhs.color
        || write.slot_action != Some(SlotAction::InPlaceMutation)
        || write.source_slot != Some(rhs.color)
        || write.destination_slot != Some(owner.color)
        || vacancy.slot_action != Some(SlotAction::Vacate)
        || vacancy.source_slot != Some(rhs.color)
        || vacancy.destination_slot.is_some()
    {
        return Err(mismatch());
    }
    Ok(())
}

fn trap_return_prefix_error() -> ExecutionError {
    ExecutionError::integrity("N1 trap root Return prefix")
}

/// Check the detached Return prefix, including the open suspension exit.
/// Storage and completion facts here apply to the nominal trap path.
pub(super) fn trap_root_return_prefix(
    plan: &NativePlanV1<'_>,
    original: &super::super::contract::Contract<'_>,
    operation: usize,
    prefix: &[super::plan::TemplateStep],
) -> Result<(), ExecutionError> {
    use super::plan::{Publication, ReachRelationship};
    use crate::hir::ExprType;

    let root = FunctionId(3);
    structural_approval(plan, original, root)?;
    let function = original.executable.function(root)?;
    let block_id = function.entry();
    let block = function.block(block_id);
    let [Statement::Let { .. }, Statement::CopyFieldAssign { .. }] = block.statements() else {
        return Err(trap_return_prefix_error());
    };
    let Terminator::Return { value } = block.terminator() else {
        return Err(trap_return_prefix_error());
    };
    let ExprKind::Call {
        function,
        arguments,
    } = &value.kind
    else {
        return Err(trap_return_prefix_error());
    };
    if *function != FunctionId(1)
        || arguments.len() != 1
        || value.ty != ExprType::Range(crate::hir::RangeTypeId(0))
    {
        return Err(trap_return_prefix_error());
    }
    let find = |role, statement| {
        // structural_approval binds each of these positions to original MIR,
        // including the Contract site, ordered operand and exact source span.
        let mut matches = plan.operations.iter().enumerate().filter(|(_, op)| {
            (op.function, op.block, op.statement, op.role) == (root, block_id, statement, role)
        });
        let (id, _) = matches.next().ok_or_else(trap_return_prefix_error)?;
        if matches.next().is_some() {
            return Err(trap_return_prefix_error());
        }
        u32::try_from(id).map_err(|_| trap_return_prefix_error())
    };
    let entry = find(PlanRole::Entry, usize::MAX)?;
    let assignment = find(PlanRole::Statement, 1)?;
    let returned = find(PlanRole::Terminator, block.statements().len())?;
    // The Call is the outer operand, with its own argument subtree.
    let [child] = plan.operations[returned as usize].children.as_slice() else {
        return Err(trap_return_prefix_error());
    };
    let child = u32::try_from(*child).map_err(|_| trap_return_prefix_error())?;
    if operation != returned as usize {
        return Err(trap_return_prefix_error());
    }

    // Derive both relationships locally. The completed assignment schedules
    // Return, but the still-open root Entry owns its continuation.
    for expected in [
        ReachRelationship {
            operation: returned,
            parent_operation: entry,
            operand_ordinal: u16::MAX,
            parent_operand_arity: 0,
            continuation_operation: entry,
            producer_operation: assignment,
            selected_target: None,
        },
        ReachRelationship {
            operation: child,
            parent_operation: returned,
            operand_ordinal: 0,
            parent_operand_arity: 1,
            continuation_operation: returned,
            producer_operation: returned,
            selected_target: None,
        },
    ] {
        let mut actual = plan
            .relationships
            .iter()
            .filter(|row| row.operation == expected.operation);
        if actual.next() != Some(&expected) || actual.next().is_some() {
            return Err(trap_return_prefix_error());
        }
    }

    return_suspension_prefix_rows(returned, child, prefix, trap_return_prefix_error)?;

    // The independent ledger has no storage cut owned by this Return.
    // The nominal projection skips OnGrowth and stops at suspension. FA5
    // abandons this work on the descendant trap, so it has no completion.
    let (book, terminal) =
        super::geometry::trap_neighbors(plan, 1264).map_err(|_| trap_return_prefix_error())?;
    trap_neighbors(plan, 1264, &book, terminal)?;
    if !terminal
        || book.rows().iter().any(|cut| cut.operation == operation)
        || book
            .rows()
            .iter()
            .filter(|cut| cut.publication == Publication::Task)
            .count()
            != 6
    {
        return Err(trap_return_prefix_error());
    }
    Ok(())
}

/// Bind the selected loop exit and the sole Return operand to the original
/// compute MIR and retained Contract before checking the template payloads.
pub(super) fn compute_root_return_prefix(
    plan: &NativePlanV1<'_>,
    retained: &super::super::contract::Contract<'_>,
    operation: usize,
    operand: usize,
    producer: usize,
    prefix: &[super::plan::TemplateStep],
) -> Result<(), ExecutionError> {
    use crate::{
        hir::{ExprType, LocalId, RecordId},
        mir::OriginKind,
    };

    let error = || ExecutionError::integrity("N1 compute root Return suspension prefix");
    let root = FunctionId(2);
    structural_approval(plan, retained, root)?;
    relationships(plan)?;
    edges(plan)?;
    let function = retained.executable.function(root)?;
    let mut returns = function
        .blocks()
        .filter(|(_, block)| matches!(block.terminator(), Terminator::Return { .. }));
    let (exit, exit_block) = returns.next().ok_or_else(error)?;
    let Terminator::Return { value } = exit_block.terminator() else {
        return Err(error());
    };
    if returns.next().is_some()
        || !exit_block.statements().is_empty()
        || value.kind != ExprKind::Local(LocalId(0))
        || value.ty != ExprType::Record(RecordId(0))
    {
        return Err(error());
    }

    let mut producers = function.blocks().filter(|(_, block)| {
        matches!(block.terminator(), Terminator::Branch { else_target, .. } if *else_target == exit)
    });
    let (header, header_block) = producers.next().ok_or_else(error)?;
    if producers.next().is_some()
        || retained.executable.origin(root, header)?.kind != OriginKind::While
    {
        return Err(error());
    }

    let is_site = |index, block, statement, role| {
        plan.operations
            .get(index)
            .is_some_and(|op: &PlanOperation| {
                (op.function, op.block, op.statement, op.role) == (root, block, statement, role)
            })
    };
    if !is_site(operation, exit, 0, PlanRole::Terminator)
        || !is_site(operand, exit, 0, PlanRole::Expression)
        || !is_site(
            producer,
            header,
            header_block.statements().len(),
            PlanRole::Terminator,
        )
    {
        return Err(error());
    }
    let returned = u32::try_from(operation).map_err(|_| error())?;
    let child = u32::try_from(operand).map_err(|_| error())?;
    return_suspension_prefix_rows(returned, child, prefix, error)
}

fn return_suspension_prefix_rows(
    returned: u32,
    child: u32,
    prefix: &[super::plan::TemplateStep],
    error: fn() -> ExecutionError,
) -> Result<(), ExecutionError> {
    use super::plan::{
        CutKind as K, EventCondition as C, EventKind as E, EventOperand as O, ExitTarget as X,
        SuspensionReason,
    };
    let [fuel, reached, growth, suspend] = prefix else {
        return Err(error());
    };
    let expected = [
        (E::Cut, C::Always, Some(K::Fuel), None, X::Continue(1)),
        (E::OpReached, C::Always, None, None, X::LimitUnwind),
        (
            E::Cut,
            C::OnGrowth,
            Some(K::LogicalStorage),
            Some(0),
            X::LimitUnwind,
        ),
        (E::OpSuspend, C::OnSuccess, None, None, X::Continue(4)),
    ];
    for (index, (step, shape)) in prefix.iter().zip(expected).enumerate() {
        if (
            step.kind,
            step.condition,
            step.cut,
            step.growth_component,
            step.failure_target,
        ) != shape
            || step.success_target != X::Continue(index + 1)
            || step.activation != O::ActivationId
            || step.completion.is_some()
            || step.source_slot.is_some()
            || step.destination_slot.is_some()
            || step.slot_action.is_some()
            || step.transfer.is_some()
            || (step.mask_before, step.mask_after, step.detail) != (0, 0, 0)
            || step.child != (index == 3).then_some(child as usize)
            || step.suspension_reason != (index == 3).then_some(SuspensionReason::Child)
        {
            return Err(error());
        }
    }

    let pack = |actual: &O, low: O, high: O| matches!(actual, O::Pack32(a, b) if **a == low && **b == high);
    let nonoperand = matches!(&reached.payload0, O::Pack32_16_16(a, b, c)
        if **a == O::ParentWorkId && **b == O::Constant(u64::from(u16::MAX))
            && **c == O::Constant(0));
    if (&fuel.subject, &fuel.payload0, &fuel.payload1)
        != (&O::Constant(1), &O::CurrentFuel, &O::AttemptedFuel)
        || (&growth.subject, &growth.payload0, &growth.payload1)
            != (&O::Constant(4), &O::CurrentStorage, &O::AttemptedStorage)
        || reached.subject != O::WorkId
        || !nonoperand
        || !pack(
            &reached.payload1,
            O::ContinuationOperation,
            O::ProducerOperation,
        )
        || suspend.subject != O::WorkId
        || !pack(
            &suspend.payload0,
            O::ChildWorkId,
            O::Constant(u64::from(child)),
        )
        || !pack(
            &suspend.payload1,
            O::Constant(u64::from(returned)),
            O::Constant(1),
        )
    {
        return Err(error());
    }
    Ok(())
}

/// Check the callee's Return through scheduling its sole operand. The
/// accounted Machine checker supplies attempt-bound task and frame custody.
/// The open suspension does not establish child evaluation or Return delivery.
pub(super) fn trap_step_return_prefix(
    plan: &NativePlanV1<'_>,
    original: &super::super::contract::Contract<'_>,
    operation: usize,
    prefix: &[super::plan::TemplateStep],
) -> Result<(), ExecutionError> {
    use super::geometry::VectorKey;
    use super::plan::{
        CutKind as K, EventCondition as C, EventKind as E, EventOperand as O, ExitTarget as X,
        GeometryVector, Publication, ReachRelationship, SuspensionReason,
    };
    use crate::hir::{BinaryOp, ExprType, ParameterType, ValueType};

    let rejected = || ExecutionError::integrity("N1 trap step Return prefix");
    let root = FunctionId(3);
    structural_approval(plan, original, root)?;
    let root_mir = original.executable.function(root)?;
    let root_block = root_mir.block(root_mir.entry());
    let Terminator::Return { value: call } = root_block.terminator() else {
        return Err(rejected());
    };
    let ExprKind::Call {
        function,
        arguments,
    } = &call.kind
    else {
        return Err(rejected());
    };
    let [argument] = arguments.as_slice() else {
        return Err(rejected());
    };
    let ExprType::Range(range) = call.ty else {
        return Err(rejected());
    };
    if *function != FunctionId(1)
        || argument.ty != call.ty
        || !matches!(argument.kind, ExprKind::FormedRangeLiteral(999))
        || original.schema().fuel_unit() != 1
    {
        return Err(rejected());
    }

    let program = &original.executable.program;
    let callee = program
        .function(*function)
        .as_ordinary()
        .ok_or_else(rejected)?;
    let [parameter] = callee.parameters.as_slice() else {
        return Err(rejected());
    };
    let parameter_def = program.parameters().get(parameter.0).ok_or_else(rejected)?;
    let step_mir = original.executable.function(*function)?;
    let step_block = step_mir.block(step_mir.entry());
    let Terminator::Return { value: operand } = step_block.terminator() else {
        return Err(rejected());
    };
    if step_mir.blocks().len() != 1
        || !step_block.statements().is_empty()
        || callee.id != *function
        || callee.return_type != Some(ValueType::Range(range))
        || parameter_def.id != *parameter
        || parameter_def.function != *function
        || parameter_def.ty != ParameterType::Value(ValueType::Range(range))
        || operand.ty != call.ty
        || !matches!(&operand.kind, ExprKind::Binary { op: BinaryOp::Subtract, left, .. }
            if left.ty == call.ty && matches!(&left.kind, ExprKind::Parameter(id) if id == parameter))
    {
        return Err(rejected());
    }

    let find = |function, block, role, statement| {
        let mut matches = plan.operations.iter().enumerate().filter(|(_, op)| {
            (op.function, op.block, op.role, op.statement) == (function, block, role, statement)
        });
        let (id, _) = matches.next().ok_or_else(rejected)?;
        if matches.next().is_some() {
            return Err(rejected());
        }
        u32::try_from(id).map_err(|_| rejected())
    };
    let only_operand = |parent: u32| {
        // The independent structural walk binds this edge to the exact
        // original expression, Contract site, order, and origin.
        let [child] = plan.operations[parent as usize].children.as_slice() else {
            return Err(rejected());
        };
        u32::try_from(*child).map_err(|_| rejected())
    };
    let root_return = find(
        root,
        root_mir.entry(),
        PlanRole::Terminator,
        root_block.statements().len(),
    )?;
    let call = only_operand(root_return)?;
    let argument = only_operand(call)?;
    let entry = find(*function, step_mir.entry(), PlanRole::Entry, usize::MAX)?;
    let returned = find(*function, step_mir.entry(), PlanRole::Terminator, 0)?;
    let child = only_operand(returned)?;
    if operation != returned as usize {
        return Err(rejected());
    }

    // The Call owns non-operand callee entry. With no preceding statement,
    // the callee entry itself owns and schedules the first Drive's Return.
    for (operation, parent_operation, operand) in [
        (call, root_return, true),
        (argument, call, true),
        (entry, call, false),
        (returned, entry, false),
        (child, returned, true),
    ] {
        let (operand_ordinal, parent_operand_arity) = if operand { (0, 1) } else { (u16::MAX, 0) };
        let expected = ReachRelationship {
            operation,
            parent_operation,
            operand_ordinal,
            parent_operand_arity,
            continuation_operation: parent_operation,
            producer_operation: parent_operation,
            selected_target: None,
        };
        let mut actual = plan
            .relationships
            .iter()
            .filter(|row| row.operation == operation);
        if actual.next() != Some(&expected) || actual.next().is_some() {
            return Err(rejected());
        }
    }

    let [fuel, reached, growth, suspend] = prefix else {
        return Err(rejected());
    };
    let shape = [
        (E::Cut, C::Always, Some(K::Fuel), None, X::Continue(1)),
        (E::OpReached, C::Always, None, None, X::LimitUnwind),
        (
            E::Cut,
            C::OnGrowth,
            Some(K::LogicalStorage),
            Some(0),
            X::LimitUnwind,
        ),
        (E::OpSuspend, C::OnSuccess, None, None, X::Continue(4)),
    ];
    for (index, (row, expected)) in prefix.iter().zip(shape).enumerate() {
        let suspension = index == 3;
        if (
            row.kind,
            row.condition,
            row.cut,
            row.growth_component,
            row.failure_target,
        ) != expected
            || row.success_target != X::Continue(index + 1)
            || row.activation != O::ActivationId
            || row.child != suspension.then_some(child as usize)
            || row.suspension_reason != suspension.then_some(SuspensionReason::Child)
            || row.completion.is_some()
            || row.source_slot.is_some()
            || row.destination_slot.is_some()
            || row.slot_action.is_some()
            || row.transfer.is_some()
            || (row.mask_before, row.mask_after, row.detail) != (0, 0, 0)
        {
            return Err(rejected());
        }
    }
    let pack = |actual: &O, low: O, high: O| matches!(actual, O::Pack32(a, b) if **a == low && **b == high);
    if (&fuel.subject, &fuel.payload0, &fuel.payload1)
        != (&O::Constant(1), &O::CurrentFuel, &O::AttemptedFuel)
        || (&growth.subject, &growth.payload0, &growth.payload1)
            != (&O::Constant(4), &O::CurrentStorage, &O::AttemptedStorage)
        || reached.subject != O::WorkId
        || !matches!(&reached.payload0, O::Pack32_16_16(a, b, c)
            if **a == O::ParentWorkId && **b == O::Constant(u64::from(u16::MAX))
                && **c == O::Constant(0))
        || !pack(
            &reached.payload1,
            O::ContinuationOperation,
            O::ProducerOperation,
        )
        || suspend.subject != O::WorkId
        || !pack(
            &suspend.payload0,
            O::ChildWorkId,
            O::Constant(u64::from(child)),
        )
        || !pack(
            &suspend.payload1,
            O::Constant(u64::from(returned)),
            O::Constant(1),
        )
    {
        return Err(rejected());
    }

    // Use the already scoped lower storage neighbor: its last cut attempts
    // the callee frame, before any callee body work. Passing that reserve on
    // the nominal path affects no Task capacity. The Entry's Drive push and
    // pop leave the same length, then Return pushes its continuation and Eval.
    // No growth row is emitted here and no operand value is available yet.
    let (book, completed) = super::geometry::trap_neighbors(plan, 1_263).map_err(|_| rejected())?;
    trap_neighbors(plan, 1_263, &book, completed)?;
    let reserve = book.rows().last().ok_or_else(rejected)?;
    let tasks = book.state(VectorKey {
        vector: GeometryVector::Tasks,
        instance: 0,
    });
    if reserve.operation != entry as usize
        || reserve.publication != Publication::Frame
        || reserve.succeeded
        || reserve.live_tasks_before != tasks.length
        || reserve.live_values_before != 1
        || tasks.length.checked_add(2).ok_or_else(rejected)? > tasks.capacity
    {
        return Err(rejected());
    }
    // Fuel denial still has OP_REACHED, then unwinds. A denied conditional
    // growth also unwinds before suspension. On the nominal path three rows
    // are selected; FA5 gives this abandoned Return no completion.
    Ok(())
}

/// Independently check the selected nominal trap Binary and its terminal
/// suffix against the original approved MIR. The rows are detached: this
/// check does not install facts or establish actual carrier events.
pub(super) fn trap_step_binary_terminal(
    plan: &NativePlanV1<'_>,
    original: &super::super::contract::Contract<'_>,
    proposal: &super::plan::TrapBinaryTerminal,
    sites: &[super::liveness::Site],
    edges: &[(u16, u16)],
    colors: &[u16],
) -> Result<(), ExecutionError> {
    use super::liveness::SiteRole;
    use super::plan::{
        ActivationSource, GenerationRule, LifetimeExit, LifetimeExitKind, LifetimePath,
        Publication, SlotRole, SlotValueKind,
    };
    use crate::hir::{BinaryOp, ExprType, ParameterType, ValueType};

    let rejected = || ExecutionError::integrity("N1 trap step Binary terminal");
    let root = FunctionId(3);
    structural_approval(plan, original, root)?;
    let executable = original.executable;
    let root_mir = executable.function(root)?;
    let root_block = root_mir.block(root_mir.entry());
    let [Statement::Let { local, .. }, Statement::CopyFieldAssign { .. }] = root_block.statements()
    else {
        return Err(rejected());
    };
    let Terminator::Return { value: invocation } = root_block.terminator() else {
        return Err(rejected());
    };
    let ExprKind::Call {
        function,
        arguments,
    } = &invocation.kind
    else {
        return Err(rejected());
    };
    let [argument] = arguments.as_slice() else {
        return Err(rejected());
    };
    let (ExprKind::FormedRangeLiteral(input), ExprType::Range(range)) =
        (&argument.kind, argument.ty)
    else {
        return Err(rejected());
    };
    if *function != FunctionId(1)
        || invocation.ty != argument.ty
        || original.schema().fuel_unit() != 1
    {
        return Err(rejected());
    }

    let step_mir = executable.function(*function)?;
    let step_block = step_mir.block(step_mir.entry());
    let Terminator::Return { value: subtraction } = step_block.terminator() else {
        return Err(rejected());
    };
    let ExprKind::Binary {
        op: BinaryOp::Subtract,
        left,
        right,
    } = &subtraction.kind
    else {
        return Err(rejected());
    };
    let (ExprKind::Parameter(parameter), ExprKind::IntegerLiteral(delta)) =
        (&left.kind, &right.kind)
    else {
        return Err(rejected());
    };
    let callee = executable
        .program
        .function(*function)
        .as_ordinary()
        .ok_or_else(rejected)?;
    let param = executable
        .program
        .parameters()
        .get(parameter.0)
        .ok_or_else(rejected)?;
    let bounds = executable
        .program
        .ranges()
        .get(range.0)
        .ok_or_else(rejected)?;
    if callee.parameters.as_slice() != [*parameter]
        || callee.id != *function
        || callee.return_type != Some(ValueType::Range(range))
        || param.id != *parameter
        || param.function != *function
        || param.ty != ParameterType::Value(ValueType::Range(range))
        || subtraction.ty != argument.ty
        || left.ty != argument.ty
        || right.ty != ExprType::IntegerLiteral
        || bounds.id != range
        || !(bounds.min..=bounds.max).contains(input)
    {
        return Err(rejected());
    }
    let mathematical = i128::from(*input) - i128::from(*delta);
    if (i128::from(bounds.min)..=i128::from(bounds.max)).contains(&mathematical)
        || proposal.range != range
        || proposal.mathematical != mathematical
    {
        return Err(rejected());
    }

    let find_root = |role, statement| {
        let mut matches = plan.operations.iter().enumerate().filter(|(_, op)| {
            (op.function, op.block, op.role, op.statement)
                == (root, root_mir.entry(), role, statement)
        });
        let (operation, _) = matches.next().ok_or_else(rejected)?;
        if matches.next().is_some() {
            return Err(rejected());
        }
        u32::try_from(operation).map_err(|_| rejected())
    };
    let root_entry = find_root(PlanRole::Entry, usize::MAX)?;
    let root_return = find_root(PlanRole::Terminator, root_block.statements().len())?;
    let local_operation = find_root(PlanRole::Statement, 0)?;
    let [call] = plan.operations[root_return as usize].children.as_slice() else {
        return Err(rejected());
    };
    // This rederives the complete FA3 relationship table before identifying
    // the Call, Entry and Return that own the exclusive future-result hold.
    let hold = derive_hold_static_association(plan, *call)?;
    let [operation] = plan.operations[hold.return_operation as usize]
        .children
        .as_slice()
    else {
        return Err(rejected());
    };
    let [lhs, rhs] = plan.operations[*operation].children.as_slice() else {
        return Err(rejected());
    };
    let id = |operation| u32::try_from(operation).map_err(|_| rejected());
    let (binary, lhs, rhs) = (id(*operation)?, id(*lhs)?, id(*rhs)?);
    if proposal.operation != *operation || hold.callee != *function || hold.arguments != 1 {
        return Err(rejected());
    }

    let chain = [
        binary,
        hold.return_operation,
        hold.entry,
        hold.call,
        root_return,
        root_entry,
    ];
    for (child, parent) in chain
        .into_iter()
        .zip(chain.into_iter().skip(1).chain([u32::MAX]))
    {
        if !plan
            .relationships
            .iter()
            .any(|row| row.operation == child && row.parent_operation == parent)
        {
            return Err(rejected());
        }
    }

    // The predecessor geometry fixes the stopped extent: both children
    // publish, their cut order is left then right, and this Binary never owns
    // a nominal Task-grow or successful-result publication cut. The trap
    // suffix consumes the two values without manufacturing another cut.
    let (book, complete) = super::geometry::trap_neighbors(plan, 1_264).map_err(|_| rejected())?;
    trap_neighbors(plan, 1_264, &book, complete)?;
    let [.., left_cut, right_cut] = book.rows() else {
        return Err(rejected());
    };
    if !complete
        || (left_cut.operation, left_cut.publication) != (lhs as usize, Publication::Value)
        || (right_cut.operation, right_cut.publication) != (rhs as usize, Publication::Value)
        || book.rows().iter().any(|cut| cut.operation == *operation)
    {
        return Err(rejected());
    }

    // Reconcile the proposed colors with the independently checked graph
    // and the exact six coexisting sites at trap reserve. The hold overlaps
    // the trap operand but has no materialized generation. No full-plan
    // interference or physical carrier fit follows from these pairs.
    super::liveness::validate_trap_structural_colors(plan, sites, edges, colors)
        .map_err(|_| rejected())?;
    let color = |operation, within_operation, role, subject| {
        let mut matches = sites.iter().zip(colors).filter(|(site, _)| {
            (
                site.key.operation,
                site.key.within_operation,
                site.role,
                site.subject,
            ) == (operation, within_operation, role, subject)
        });
        let (_, &selected) = matches.next().ok_or_else(rejected)?;
        if matches.next().is_some() {
            return Err(rejected());
        }
        Ok(selected)
    };
    let (left_color, right_color, trap_color) = (
        color(lhs, 0, SiteRole::Expression, lhs)?,
        color(rhs, 0, SiteRole::Expression, rhs)?,
        color(binary, 1, SiteRole::TrapOperand, binary)?,
    );
    let mut live_colors = [
        color(local_operation, 0, SiteRole::Local, id(local.0)?)?,
        color(hold.entry, 0, SiteRole::Parameter, id(parameter.0)?)?,
        color(hold.call, 0, SiteRole::CallResult, hold.call)?,
        left_color,
        right_color,
        trap_color,
    ];
    live_colors.sort_unstable();
    let nominal = id(range.0)?;
    let site = &proposal.slot;
    if live_colors.windows(2).any(|pair| pair[0] == pair[1])
        || site.operation != *operation
        || site.role != SlotRole::TrapOperand
        || site.subject != binary
        || site.owner_function != *function
        || site.value_kind != SlotValueKind::WideSigned
        || site.nominal_type != nominal
        || site.activation != ActivationSource::Current
        || site.generation != GenerationRule::FirstForSemanticIdentity
        || site.color != trap_color
        || site.exits.as_slice()
            != [LifetimeExit {
                path: LifetimePath::RangeTrap,
                operation: *operation,
                kind: LifetimeExitKind::RetainedAtTerminal,
            }]
        || !trap_step_binary_rows(
            &proposal.rows,
            binary,
            hold.return_operation,
            hold.call,
            [lhs, rhs],
            [left_color, right_color, trap_color],
            nominal,
        )
    {
        return Err(rejected());
    }
    Ok(())
}

fn trap_step_binary_rows(
    rows: &[super::plan::TemplateStep; 15],
    binary: u32,
    step_return: u32,
    call: u32,
    children: [u32; 2],
    [left, right, trap]: [u16; 3],
    nominal: u32,
) -> bool {
    use super::plan::{
        CutKind as K, EventCondition as C, EventKind as E, EventOperand as O, ExitTarget as X,
        SlotAction as A, SuspensionReason,
    };

    let shape = [
        (E::Cut, C::Always, Some(K::Fuel)),
        (E::OpReached, C::Always, None),
        (E::Cut, C::Always, Some(K::ExpressionDepth)),
        (E::Cut, C::OnGrowth, Some(K::LogicalStorage)),
        (E::Cut, C::OnGrowth, Some(K::LogicalStorage)),
        (E::OpSuspend, C::OnSuccess, None),
        (E::OpSuspend, C::OnSuccess, None),
        (E::SlotWrite, C::OnTrap, None),
        (E::SlotWrite, C::OnTrap, None),
        (E::SlotWrite, C::OnTrap, None),
        (E::SlotWrite, C::OnTrap, None),
        (E::RangeTrap, C::OnTrap, None),
        (E::ActivationLeave, C::OnTrap, None),
        (E::ActivationLeave, C::OnTrap, None),
        (E::Terminal, C::OnTrap, None),
    ];
    let constant = |n: u32| O::Constant(u64::from(n));
    let slot_write = |slot: u16, action: u16| constant(u32::from(slot) | (u32::from(action) << 16));
    let pack = |actual: &O, low: O, high: O| matches!(actual, O::Pack32(a, b) if **a == low && **b == high);
    let triple = |actual: &O, low: O, middle: O, high: O| matches!(actual, O::Pack32_16_16(a, b, c) if **a == low && **b == middle && **c == high);
    for (index, (row, expected)) in rows.iter().zip(shape).enumerate() {
        let child = match index {
            5 => Some(children[0]),
            6 => Some(children[1]),
            _ => None,
        };
        let (action, source, destination) = match index {
            7 => (Some(A::Reserve), None, Some(trap)),
            8 => (Some(A::Available), None, Some(trap)),
            9 => (Some(A::Vacate), Some(right), None),
            10 => (Some(A::Vacate), Some(left), None),
            11 => (None, Some(trap), None),
            _ => (None, None, None),
        };
        let next = if index == 14 {
            X::TrapUnwind
        } else {
            X::Continue(index + 1)
        };
        let denied = match index {
            0 => X::Continue(1),
            1..=4 => X::LimitUnwind,
            _ => next,
        };
        let activation = match index {
            12 => O::ParentActivationId,
            13 => constant(0),
            _ => O::ActivationId,
        };
        if (row.kind, row.condition, row.cut) != expected
            || (row.success_target, row.failure_target) != (next, denied)
            || row.activation != activation
            || row.child != child.map(|operation| operation as usize)
            || row.suspension_reason != child.map(|_| SuspensionReason::Child)
            || row.growth_component != matches!(index, 3 | 4).then_some(0)
            || (row.slot_action, row.source_slot, row.destination_slot)
                != (action, source, destination)
            || row.completion.is_some()
            || row.transfer.is_some()
            || (row.mask_before, row.mask_after, row.detail) != (0, 0, 0)
        {
            return false;
        }

        let (subject, low, high) = (&row.subject, &row.payload0, &row.payload1);
        let matches = match index {
            0 => (subject, low, high) == (&constant(1), &O::CurrentFuel, &O::AttemptedFuel),
            1 => {
                *subject == O::WorkId
                    && triple(low, O::ParentWorkId, constant(0), constant(1))
                    && pack(high, O::ContinuationOperation, O::ProducerOperation)
            }
            2 => {
                (subject, low, high)
                    == (&constant(3), &O::PriorExpressionDepth, &O::ExpressionDepth)
            }
            3 | 4 => {
                (subject, low, high) == (&constant(4), &O::CurrentStorage, &O::AttemptedStorage)
            }
            5 | 6 => {
                *subject == O::WorkId
                    && pack(low, O::ChildWorkId, constant(children[index - 5]))
                    && pack(high, constant(binary), constant(1))
            }
            7 => {
                *subject == slot_write(trap, 1)
                    && triple(low, O::NextSlotGeneration(trap), constant(8), constant(1))
                    && pack(high, constant(binary), constant(nominal))
            }
            8 => (subject, low, high) == (&slot_write(trap, 3), &O::TrapLow, &O::TrapHigh),
            9 | 10 => {
                (subject, low, high)
                    == (
                        &slot_write([right, left][index - 9], 4),
                        &constant(0),
                        &constant(0),
                    )
            }
            11 => (subject, low, high) == (&constant(u32::from(trap)), &O::TrapLow, &O::TrapHigh),
            12 | 13 => {
                *subject == [O::ActivationId, O::ParentActivationId][index - 12]
                    && pack(
                        low,
                        constant(binary),
                        constant([step_return, call][index - 12]),
                    )
                    && pack(high, constant(u32::MAX), constant(2))
            }
            14 => (subject, low, high) == (&constant(3), &O::CurrentFuel, &O::StorageHighWater),
            _ => false,
        };
        if !matches {
            return false;
        }
    }
    true
}

/// Necessary-only nominal trap seed call and initial Let guard. Other paths,
/// event replay and the all-path liveness proof remain separate obligations.
pub(super) fn trap_seed_call_and_let(plan: &NativePlanV1<'_>) -> Result<(), ExecutionError> {
    use super::plan::{
        ActivationSource, Completion, CompletionDisposition, CompletionTarget, CutKind as K,
        EventCondition as C, EventKind as E, EventOperand as O, ExitTarget, GenerationRule,
        LifetimeExit, LifetimeExitKind, LifetimePath, Publication as P, Responsibility,
        SlotAction as A, SlotRole, SlotValueKind, SuspensionReason, Transfer,
    };
    use crate::{
        hir::{ExprKind, ExprType, RecordId},
        mir::Statement,
    };
    structural(plan)?;
    relationships(plan)?;
    edges(plan)?;
    let shape = super::plan::trap_structure(plan)?;
    let call_op = plan.operations.get(shape.seed_call).ok_or_else(mismatch)?;
    let let_op = plan
        .operations
        .get(shape.initial_let)
        .ok_or_else(mismatch)?;
    let block = plan
        .executable
        .function(let_op.function)?
        .block(let_op.block);
    let Statement::Let {
        local, initializer, ..
    } = block
        .statements()
        .get(let_op.statement)
        .ok_or_else(mismatch)?
    else {
        return Err(mismatch());
    };
    if !call_op.children.is_empty()
        || call_op.expression.as_ref() != Some(initializer)
        || initializer.ty != ExprType::Record(RecordId(0))
        || !matches!(&initializer.kind, ExprKind::Call { function, arguments }
            if function.0 == 0 && arguments.is_empty())
    {
        return Err(mismatch());
    }
    let local_id = u32::try_from(local.0).map_err(|_| mismatch())?;
    let let_id = u32::try_from(shape.initial_let).map_err(|_| mismatch())?;
    let call_id = u32::try_from(shape.seed_call).map_err(|_| mismatch())?;
    let incoming = super::plan::operand_relationship(plan, shape.initial_let, 0)?;
    let callee = super::plan::contained_relationship(
        plan,
        shape.seed_call,
        shape.seed_call,
        shape.seed_entry,
        None,
    )?;
    let body = super::plan::contained_relationship(
        plan,
        shape.root_entry,
        shape.root_entry,
        shape.initial_let,
        None,
    )?;
    let next = super::plan::contained_relationship(
        plan,
        shape.root_entry,
        shape.initial_let,
        shape.assignment,
        None,
    )?;
    if incoming.operation != call_id
        || [incoming, callee, body, next]
            .iter()
            .any(|row| !super::plan::relationship_matches(plan, *row))
    {
        return Err(mismatch());
    }
    let (book, terminal) = super::geometry::trap_neighbors(plan, 1264).map_err(|_| mismatch())?;
    trap_neighbors(plan, 1264, &book, terminal)?;
    if !terminal
        || book
            .rows()
            .iter()
            .any(|cut| cut.operation == shape.seed_call && cut.publication == P::Task)
        || book
            .rows()
            .iter()
            .filter(|cut| cut.operation == shape.initial_let && cut.publication == P::Task)
            .count()
            != 2
        || book
            .rows()
            .iter()
            .filter(|cut| cut.operation == shape.initial_let && cut.publication == P::FrameSlot)
            .count()
            != 2
    {
        return Err(mismatch());
    }
    let call = call_op.facts.as_ref().ok_or_else(mismatch)?;
    let let_facts = let_op.facts.as_ref().ok_or_else(mismatch)?;
    if call.slots.first().map(|slot| slot.operation) != Some(shape.seed_call)
        || call.structural_depth != 1
        || call.continuation != Some(shape.initial_let)
        || let_facts.slots.first().map(|slot| slot.operation) != Some(shape.initial_let)
        || let_facts.structural_depth != 0
        || let_facts.continuation != Some(shape.root_entry)
    {
        return Err(mismatch());
    }
    let call_signature = [
        (E::Cut, C::Always, Some(K::Fuel)),
        (E::OpReached, C::Always, None),
        (E::Cut, C::Always, Some(K::ExpressionDepth)),
        (E::OpSuspend, C::OnSuccess, None),
        (E::OpComplete, C::OnSuccess, None),
    ];
    let let_signature = [
        (E::Cut, C::Always, Some(K::Fuel)),
        (E::OpReached, C::Always, None),
        (E::Cut, C::Always, Some(K::LogicalStorage)),
        (E::Cut, C::OnGrowth, Some(K::LogicalStorage)),
        (E::Cut, C::OnGrowth, Some(K::LogicalStorage)),
        (E::OpSuspend, C::OnSuccess, None),
        (E::Cut, C::OnSuccess, Some(K::LogicalStorage)),
        (E::SlotWrite, C::OnSuccess, None),
        (E::SlotTransfer, C::OnMove, None),
        (E::OpComplete, C::OnSuccess, None),
    ];

    // Check the source-owned operation order and both exits before deriving
    // colors. Only the publication cut's success may reach LOCAL reserve.
    for (facts, signature) in [
        (call, call_signature.as_slice()),
        (let_facts, let_signature.as_slice()),
    ] {
        if facts.template.len() != signature.len() {
            return Err(mismatch());
        }
        for (i, (step, expected)) in facts.template.iter().zip(signature).enumerate() {
            let next = if i + 1 == signature.len() {
                ExitTarget::Return
            } else {
                ExitTarget::Continue(i + 1)
            };
            let denied = if i == 0 {
                ExitTarget::Continue(1)
            } else if i == 1 || expected.0 == E::Cut {
                ExitTarget::LimitUnwind
            } else {
                next
            };
            if (step.kind, step.condition, step.cut) != *expected
                || step.success_target != next
                || step.failure_target != denied
            {
                return Err(mismatch());
            }
        }
    }
    let (sites, graph) =
        super::liveness::trap_structural_success_interference(plan).map_err(|_| mismatch())?;
    let mut keys = Vec::new();
    keys.try_reserve_exact(sites.len())
        .map_err(|_| mismatch())?;
    keys.extend(sites.iter().map(|site| site.key));
    let colors = super::liveness::color(&keys, &graph).map_err(|_| mismatch())?;
    super::liveness::validate_trap_structural_colors(plan, &sites, &graph, &colors)
        .map_err(|_| mismatch())?;
    let color = |operation, role| -> Result<u16, ExecutionError> {
        let mut rows = sites.iter().zip(&colors).filter(|(site, _)| {
            site.key.operation as usize == operation
                && site.key.within_operation == 0
                && site.role == role
        });
        let value = *rows.next().map(|(_, value)| value).ok_or_else(mismatch)?;
        if rows.next().is_some() {
            return Err(mismatch());
        }
        Ok(value)
    };
    let source = color(shape.seed_call, super::liveness::SiteRole::CallResult)?;
    let destination = color(shape.initial_let, super::liveness::SiteRole::Local)?;
    if source == destination {
        return Err(mismatch());
    }
    for (op, role, subject, slot_color, exit) in [
        (
            call_op,
            SlotRole::CallResult,
            call_id,
            source,
            LifetimeExit {
                path: LifetimePath::RangeTrap,
                operation: shape.initial_let,
                kind: LifetimeExitKind::Transferred,
            },
        ),
        (
            let_op,
            SlotRole::Local,
            local_id,
            destination,
            LifetimeExit {
                path: LifetimePath::RangeTrap,
                operation: shape.step_binary,
                kind: LifetimeExitKind::RetainedAtTerminal,
            },
        ),
    ] {
        let facts = op.facts.as_ref().ok_or_else(mismatch)?;
        if facts.slots.len() != 1
            || facts.responsibility != Responsibility::Generated
            || facts.fuel_charge != 1
        {
            return Err(mismatch());
        }
        let site = &facts.slots[0];
        if site.role != role
            || site.subject != subject
            || site.owner_function != op.function
            || site.color != slot_color
            || site.value_kind != SlotValueKind::State
            || site.nominal_type != 0x8000_0000
            || site.activation != ActivationSource::Current
            || site.generation != GenerationRule::FirstForSemanticIdentity
            || site.exits.as_slice() != [exit]
        {
            return Err(mismatch());
        }
    }
    let pack = |a, b| O::Pack32(Box::new(a), Box::new(b));
    let reached = |ordinal, arity| {
        O::Pack32_16_16(
            Box::new(O::ParentWorkId),
            Box::new(O::Constant(ordinal)),
            Box::new(O::Constant(arity)),
        )
    };
    let call_values = [
        (O::Constant(1), O::CurrentFuel, O::AttemptedFuel),
        (
            O::WorkId,
            reached(0, 1),
            pack(O::ContinuationOperation, O::ProducerOperation),
        ),
        (O::Constant(3), O::PriorExpressionDepth, O::ExpressionDepth),
        (
            O::WorkId,
            pack(O::ChildWorkId, O::Constant(u64::from(callee.operation))),
            pack(O::Constant(u64::from(call_id)), O::Constant(2)),
        ),
        (
            O::WorkId,
            pack(O::Constant(1), O::Constant(u64::from(source))),
            pack(O::ParentWorkId, O::Constant(u64::from(let_id))),
        ),
    ];
    let let_values = [
        (O::Constant(1), O::CurrentFuel, O::AttemptedFuel),
        (
            O::WorkId,
            reached(u64::from(u16::MAX), 0),
            pack(O::ContinuationOperation, O::ProducerOperation),
        ),
        (O::Constant(4), O::CurrentStorage, O::AttemptedStorage),
        (O::Constant(4), O::CurrentStorage, O::AttemptedStorage),
        (O::Constant(4), O::CurrentStorage, O::AttemptedStorage),
        (
            O::WorkId,
            pack(O::ChildWorkId, O::Constant(u64::from(call_id))),
            pack(O::Constant(u64::from(let_id)), O::Constant(1)),
        ),
        (O::Constant(4), O::CurrentStorage, O::AttemptedStorage),
        (
            O::Constant(u64::from(destination) | (1u64 << 16)),
            O::Pack32_16_16(
                Box::new(O::NextSlotGeneration(destination)),
                Box::new(O::Constant(2)),
                Box::new(O::Constant(1)),
            ),
            pack(O::Constant(u64::from(local_id)), O::Constant(0x8000_0000)),
        ),
        (
            O::Constant(u64::from(source) | (u64::from(destination) << 16)),
            pack(O::SlotGeneration(source), O::SlotGeneration(destination)),
            pack(O::ActivationId, O::Constant(2)),
        ),
        (
            O::WorkId,
            pack(O::Constant(3), O::Constant(u64::from(u32::MAX))),
            pack(O::NextWorkId, O::Constant(u64::from(next.operation))),
        ),
    ];
    for (is_call, facts, values) in [
        (true, call, call_values.as_slice()),
        (false, let_facts, let_values.as_slice()),
    ] {
        for (i, step) in facts.template.iter().enumerate() {
            let suspension = if is_call && i == 3 {
                Some((shape.seed_entry, SuspensionReason::Call))
            } else if !is_call && i == 5 {
                Some((shape.seed_call, SuspensionReason::Child))
            } else {
                None
            };
            let completion = if is_call && i == 4 {
                Some(Completion {
                    disposition: CompletionDisposition::Value,
                    result_slot: Some(source),
                    target: CompletionTarget::ResumeParent {
                        parent_operation: let_id,
                    },
                })
            } else if !is_call && i == 9 {
                Some(Completion {
                    disposition: CompletionDisposition::NoValue,
                    result_slot: None,
                    target: CompletionTarget::Fresh { relationship: next },
                })
            } else {
                None
            };
            if (
                step.subject.clone(),
                step.payload0.clone(),
                step.payload1.clone(),
            ) != values[i]
                || step.activation != O::ActivationId
                || step.child != suspension.map(|v| v.0)
                || step.suspension_reason != suspension.map(|v| v.1)
                || step.completion != completion
                || step.growth_component
                    != if !is_call && (i == 3 || i == 4) {
                        Some(0)
                    } else {
                        None
                    }
                || step.source_slot
                    != if !is_call && i == 8 {
                        Some(source)
                    } else {
                        None
                    }
                || step.destination_slot
                    != if !is_call && (i == 7 || i == 8) {
                        Some(destination)
                    } else {
                        None
                    }
                || step.slot_action
                    != if !is_call && i == 7 {
                        Some(A::Reserve)
                    } else {
                        None
                    }
                || step.transfer
                    != if !is_call && i == 8 {
                        Some(Transfer::Move)
                    } else {
                        None
                    }
                || (step.mask_before, step.mask_after, step.detail) != (0, 0, 0)
            {
                return Err(mismatch());
            }
        }
    }
    Ok(())
}

/// Check the nominal trap's step Call and callee Entry proposals against
/// original MIR, relationships, colors and exact operation-local templates.
/// Their success completions are conditional and are not evidence that the
/// nominal trapping invocation completes them; FA5 replay must prove that.
pub(super) fn trap_step_call_and_entry(plan: &NativePlanV1<'_>) -> Result<(), ExecutionError> {
    use super::plan::{
        ActivationSource, Completion, CompletionDisposition, CompletionTarget, CutKind as K,
        EventCondition as C, EventKind as E, EventOperand as O, ExitTarget, GenerationRule,
        LifetimeExit, LifetimeExitKind, LifetimePath, Publication as P, Responsibility,
        SlotAction as A, SlotRole, SlotValueKind, SuspensionReason, Transfer,
    };
    use crate::hir::{ExprKind, ExprType, ParameterType, RangeTypeId, ValueType};
    structural(plan)?;
    relationships(plan)?;
    edges(plan)?;
    let shape = super::plan::trap_structure(plan)?;
    trap_nominal_leaves(plan)?;
    let call_op = plan.operations.get(shape.step_call).ok_or_else(mismatch)?;
    let entry_op = plan.operations.get(shape.step_entry).ok_or_else(mismatch)?;
    let call_expr = call_op.expression.as_ref().ok_or_else(mismatch)?;
    let ExprKind::Call {
        function,
        arguments,
    } = &call_expr.kind
    else {
        return Err(mismatch());
    };
    if function.0 != 1
        || call_expr.ty != ExprType::Range(RangeTypeId(0))
        || arguments.len() != 1
        || call_op.children.as_slice() != [shape.call_argument]
        || plan
            .operations
            .get(shape.call_argument)
            .and_then(|op| op.expression.as_ref())
            != arguments.first()
        || entry_op.function != *function
        || entry_op.role != PlanRole::Entry
    {
        return Err(mismatch());
    }
    let parameter = plan
        .executable
        .program
        .parameters()
        .first()
        .ok_or_else(mismatch)?;
    if parameter.id.0 != 0
        || parameter.function != *function
        || parameter.ty != ParameterType::Value(ValueType::Range(RangeTypeId(0)))
    {
        return Err(mismatch());
    }
    let incoming = super::plan::operand_relationship(plan, shape.root_return, 0)?;
    let argument = super::plan::operand_relationship(plan, shape.step_call, 0)?;
    let callee = super::plan::contained_relationship(
        plan,
        shape.step_call,
        shape.step_call,
        shape.step_entry,
        None,
    )?;
    if incoming.operation as usize != shape.step_call
        || argument.operation as usize != shape.call_argument
        || callee.operation as usize != shape.step_entry
        || [incoming, argument, callee]
            .iter()
            .any(|row| !super::plan::relationship_matches(plan, *row))
    {
        return Err(mismatch());
    }
    let (book, terminal) = super::geometry::trap_neighbors(plan, 1264).map_err(|_| mismatch())?;
    trap_neighbors(plan, 1264, &book, terminal)?;
    if !terminal
        || book.rows().iter().any(|cut| {
            (cut.operation == shape.step_call || cut.operation == shape.step_entry)
                && cut.publication == P::Task
        })
        || book
            .rows()
            .iter()
            .filter(|cut| cut.operation == shape.step_entry && cut.publication == P::Frame)
            .count()
            != 1
    {
        return Err(mismatch());
    }
    let (sites, graph) =
        super::liveness::trap_structural_success_interference(plan).map_err(|_| mismatch())?;
    let mut keys = Vec::new();
    keys.try_reserve_exact(sites.len())
        .map_err(|_| mismatch())?;
    keys.extend(sites.iter().map(|site| site.key));
    let colors = super::liveness::color(&keys, &graph).map_err(|_| mismatch())?;
    super::liveness::validate_trap_structural_colors(plan, &sites, &graph, &colors)
        .map_err(|_| mismatch())?;
    let color = |operation, role| -> Result<u16, ExecutionError> {
        let mut rows = sites.iter().zip(&colors).filter(|(site, _)| {
            site.key.operation as usize == operation
                && site.key.within_operation == 0
                && site.role == role
        });
        let color = *rows.next().map(|(_, color)| color).ok_or_else(mismatch)?;
        if rows.next().is_some() {
            return Err(mismatch());
        }
        Ok(color)
    };
    let result = color(shape.step_call, super::liveness::SiteRole::CallResult)?;
    let arg = color(shape.call_argument, super::liveness::SiteRole::CallArgument)?;
    let param = color(shape.step_entry, super::liveness::SiteRole::Parameter)?;
    if result == arg || result == param || arg == param {
        return Err(mismatch());
    }
    let call_id = u32::try_from(shape.step_call).map_err(|_| mismatch())?;
    let parent_id = u32::try_from(shape.root_return).map_err(|_| mismatch())?;
    let call = call_op.facts.as_ref().ok_or_else(mismatch)?;
    let entry = entry_op.facts.as_ref().ok_or_else(mismatch)?;
    if call.fuel_charge != 1
        || call.structural_depth != 1
        || call.continuation != Some(shape.root_return)
        || call.responsibility != Responsibility::Generated
        || call.slots.len() != 1
        || call.template.len() != 6
        || entry.fuel_charge != 1
        || entry.structural_depth != 0
        || entry.continuation != Some(shape.step_call)
        || entry.responsibility != Responsibility::Generated
        || entry.slots.len() != 1
        || entry.template.len() != 9
    {
        return Err(mismatch());
    }
    let result_site = &call.slots[0];
    let parameter_site = &entry.slots[0];
    if result_site.operation != shape.step_call
        || result_site.role != SlotRole::CallResult
        || result_site.subject != call_id
        || result_site.owner_function != call_op.function
        || result_site.value_kind != SlotValueKind::Range
        || result_site.nominal_type != 0
        || result_site.activation != ActivationSource::Current
        || result_site.generation != GenerationRule::FirstForSemanticIdentity
        || result_site.color != result
        || !result_site.exits.is_empty()
        || parameter_site.operation != shape.step_entry
        || parameter_site.role != SlotRole::Parameter
        || parameter_site.subject != 0
        || parameter_site.owner_function != entry_op.function
        || parameter_site.value_kind != SlotValueKind::Range
        || parameter_site.nominal_type != 0
        || parameter_site.activation != ActivationSource::Current
        || parameter_site.generation != GenerationRule::FirstForSemanticIdentity
        || parameter_site.color != param
        || parameter_site.exits.as_slice()
            != [LifetimeExit {
                path: LifetimePath::RangeTrap,
                operation: shape.step_binary,
                kind: LifetimeExitKind::RetainedAtTerminal,
            }]
    {
        return Err(mismatch());
    }
    let pack = |a, b| O::Pack32(Box::new(a), Box::new(b));
    let triple = |a, b, c| O::Pack32_16_16(Box::new(a), Box::new(b), Box::new(c));
    let call_signature = [
        (E::Cut, C::Always, Some(K::Fuel)),
        (E::OpReached, C::Always, None),
        (E::Cut, C::Always, Some(K::ExpressionDepth)),
        (E::OpSuspend, C::OnSuccess, None),
        (E::OpSuspend, C::OnSuccess, None),
        (E::OpComplete, C::OnSuccess, None),
    ];
    let call_values = [
        (O::Constant(1), O::CurrentFuel, O::AttemptedFuel),
        (
            O::WorkId,
            triple(
                O::ParentWorkId,
                O::Constant(u64::from(incoming.operand_ordinal)),
                O::Constant(u64::from(incoming.parent_operand_arity)),
            ),
            pack(O::ContinuationOperation, O::ProducerOperation),
        ),
        (O::Constant(3), O::PriorExpressionDepth, O::ExpressionDepth),
        (
            O::WorkId,
            pack(O::ChildWorkId, O::Constant(u64::from(argument.operation))),
            pack(O::Constant(u64::from(call_id)), O::Constant(1)),
        ),
        (
            O::WorkId,
            pack(O::ChildWorkId, O::Constant(u64::from(callee.operation))),
            pack(O::Constant(u64::from(call_id)), O::Constant(2)),
        ),
        (
            O::WorkId,
            pack(O::Constant(1), O::Constant(u64::from(result))),
            pack(O::ParentWorkId, O::Constant(u64::from(parent_id))),
        ),
    ];
    let entry_signature = [
        (E::Cut, C::Always, Some(K::Fuel)),
        (E::OpReached, C::Always, None),
        (E::Cut, C::Always, Some(K::CallDepth)),
        (E::Cut, C::Always, Some(K::LogicalStorage)),
        (E::ActivationEnter, C::OnSuccess, None),
        (E::SlotWrite, C::OnSuccess, None),
        (E::SlotTransfer, C::OnCopy, None),
        (E::SlotWrite, C::OnCopy, None),
        (E::OpComplete, C::OnSuccess, None),
    ];
    let entry_values = [
        (O::Constant(1), O::CurrentFuel, O::AttemptedFuel),
        (
            O::WorkId,
            triple(
                O::ParentWorkId,
                O::Constant(u64::from(u16::MAX)),
                O::Constant(0),
            ),
            pack(O::ContinuationOperation, O::ProducerOperation),
        ),
        (O::Constant(2), O::PriorCallDepth, O::CallDepth),
        (O::Constant(4), O::CurrentStorage, O::AttemptedStorage),
        (
            O::ActivationId,
            pack(O::Constant(1), O::Constant(u64::from(call_id))),
            triple(
                O::Constant(u64::from(call_id)),
                O::Constant(1),
                O::Constant(u64::from(result)),
            ),
        ),
        (
            O::Constant(u64::from(param) | (1u64 << 16)),
            triple(O::NextSlotGeneration(param), O::Constant(1), O::Constant(1)),
            pack(O::Constant(0), O::Constant(0)),
        ),
        (
            O::Constant(u64::from(arg) | (u64::from(param) << 16)),
            pack(O::SlotGeneration(arg), O::SlotGeneration(param)),
            pack(O::ActivationId, O::Constant(1)),
        ),
        (
            O::Constant(u64::from(arg) | (4u64 << 16)),
            O::Constant(0),
            O::Constant(0),
        ),
        (
            O::WorkId,
            pack(O::Constant(1), O::Constant(u64::from(result))),
            pack(O::ParentWorkId, O::Constant(u64::from(call_id))),
        ),
    ];
    for (is_call, facts, signature, values) in [
        (
            true,
            call,
            call_signature.as_slice(),
            call_values.as_slice(),
        ),
        (
            false,
            entry,
            entry_signature.as_slice(),
            entry_values.as_slice(),
        ),
    ] {
        for (i, step) in facts.template.iter().enumerate() {
            let length = signature.len();
            let suspension = if is_call && i == 3 {
                Some((shape.call_argument, SuspensionReason::Child))
            } else if is_call && i == 4 {
                Some((shape.step_entry, SuspensionReason::Call))
            } else {
                None
            };
            let completion = if i + 1 == length {
                Some(Completion {
                    disposition: CompletionDisposition::Value,
                    result_slot: Some(result),
                    target: CompletionTarget::ResumeParent {
                        parent_operation: if is_call { parent_id } else { call_id },
                    },
                })
            } else {
                None
            };
            if (step.kind, step.condition, step.cut) != signature[i]
                || (
                    step.subject.clone(),
                    step.payload0.clone(),
                    step.payload1.clone(),
                ) != values[i]
                || step.activation
                    != if !is_call && (i < 5 || i == 7) {
                        O::ParentActivationId
                    } else {
                        O::ActivationId
                    }
                || step.child != suspension.map(|v| v.0)
                || step.suspension_reason != suspension.map(|v| v.1)
                || step.completion != completion
                || step.growth_component.is_some()
                || step.source_slot
                    != if !is_call && (i == 6 || i == 7) {
                        Some(arg)
                    } else {
                        None
                    }
                || step.destination_slot
                    != if !is_call && (i == 5 || i == 6) {
                        Some(param)
                    } else {
                        None
                    }
                || step.slot_action
                    != if !is_call && i == 5 {
                        Some(A::Reserve)
                    } else if !is_call && i == 7 {
                        Some(A::Vacate)
                    } else {
                        None
                    }
                || step.transfer
                    != if !is_call && i == 6 {
                        Some(Transfer::Copy)
                    } else {
                        None
                    }
                || (step.mask_before, step.mask_after, step.detail) != (0, 0, 0)
                || step.success_target
                    != if i + 1 == length {
                        ExitTarget::Return
                    } else {
                        ExitTarget::Continue(i + 1)
                    }
                || step.failure_target
                    != if i == 0 {
                        ExitTarget::Continue(1)
                    } else if i == 1 || step.kind == E::Cut {
                        ExitTarget::LimitUnwind
                    } else if i + 1 == length {
                        ExitTarget::Return
                    } else {
                        ExitTarget::Continue(i + 1)
                    }
            {
                return Err(mismatch());
            }
        }
    }
    Ok(())
}

/// Check the nominal seed Entry and Return against the retained MIR, their
/// caller and constructor reservations, and the exact event templates.
/// Dynamic generation custody, configured-stop suffixes, complete replay and
/// the all-path proof remain separate obligations; this grants no plan seal.
pub(super) fn trap_seed_entry_and_return(plan: &NativePlanV1<'_>) -> Result<(), ExecutionError> {
    use super::plan::{
        Completion, CompletionDisposition, CompletionTarget, CutKind as K, EventCondition as C,
        EventKind as E, EventOperand as O, ExitTarget, Publication as P, Responsibility,
        SlotAction as A, SuspensionReason, Transfer,
    };
    structural(plan)?;
    relationships(plan)?;
    edges(plan)?;
    let shape = super::plan::trap_structure(plan)?;
    // The destination is the caller's actual result site and the source is
    // the constructor's actual builder, rather than matching colors alone.
    trap_seed_call_and_let(plan)?;
    trap_seed_record_fa6(plan)?;
    let incoming = super::plan::contained_relationship(
        plan,
        shape.seed_call,
        shape.seed_call,
        shape.seed_entry,
        None,
    )?;
    let return_incoming = super::plan::contained_relationship(
        plan,
        shape.seed_entry,
        shape.seed_entry,
        shape.seed_return,
        None,
    )?;
    let child = super::plan::operand_relationship(plan, shape.seed_return, 0)?;
    if incoming.operation as usize != shape.seed_entry
        || return_incoming.operation as usize != shape.seed_return
        || child.operation as usize != shape.seed_record
        || [incoming, return_incoming, child]
            .iter()
            .any(|row| !super::plan::relationship_matches(plan, *row))
    {
        return Err(mismatch());
    }
    let (book, terminal) = super::geometry::trap_neighbors(plan, 1264).map_err(|_| mismatch())?;
    trap_neighbors(plan, 1264, &book, terminal)?;
    if !terminal
        || book
            .rows()
            .iter()
            .filter(|cut| cut.operation == shape.seed_entry && cut.publication == P::Frame)
            .count()
            != 1
        || book
            .rows()
            .iter()
            .any(|cut| cut.operation == shape.seed_entry && cut.publication == P::Task)
        || book
            .rows()
            .iter()
            .filter(|cut| cut.operation == shape.seed_return && cut.publication == P::Task)
            .count()
            != 1
        || book
            .rows()
            .iter()
            .filter(|cut| cut.operation == shape.seed_return && cut.publication == P::Value)
            .count()
            != 1
    {
        return Err(mismatch());
    }
    let (sites, graph) =
        super::liveness::trap_structural_success_interference(plan).map_err(|_| mismatch())?;
    let mut keys = Vec::new();
    keys.try_reserve_exact(sites.len())
        .map_err(|_| mismatch())?;
    keys.extend(sites.iter().map(|site| site.key));
    let colors = super::liveness::color(&keys, &graph).map_err(|_| mismatch())?;
    super::liveness::validate_trap_structural_colors(plan, &sites, &graph, &colors)
        .map_err(|_| mismatch())?;
    let color = |operation, role| -> Result<u16, ExecutionError> {
        let mut rows = sites.iter().zip(&colors).filter(|(site, _)| {
            site.key.operation as usize == operation
                && site.key.within_operation == 0
                && site.role == role
        });
        let color = *rows.next().map(|(_, color)| color).ok_or_else(mismatch)?;
        if rows.next().is_some() {
            return Err(mismatch());
        }
        Ok(color)
    };
    let source = color(shape.seed_record, super::liveness::SiteRole::RecordBuild)?;
    let result = color(shape.seed_call, super::liveness::SiteRole::CallResult)?;
    if source == result {
        return Err(mismatch());
    }
    let entry = plan
        .operations
        .get(shape.seed_entry)
        .and_then(|op| op.facts.as_ref())
        .ok_or_else(mismatch)?;
    let ret = plan
        .operations
        .get(shape.seed_return)
        .and_then(|op| op.facts.as_ref())
        .ok_or_else(mismatch)?;
    for (facts, parent, length) in [
        (entry, shape.seed_call, 6usize),
        (ret, shape.seed_entry, 9usize),
    ] {
        if facts.fuel_charge != 1
            || facts.structural_depth != 0
            || facts.continuation != Some(parent)
            || !facts.slots.is_empty()
            || facts.responsibility != Responsibility::Generated
            || facts.template.len() != length
        {
            return Err(mismatch());
        }
    }
    let call_id = u32::try_from(shape.seed_call).map_err(|_| mismatch())?;
    let return_id = u32::try_from(shape.seed_return).map_err(|_| mismatch())?;
    let entry_id = u32::try_from(shape.seed_entry).map_err(|_| mismatch())?;
    let pack = |a, b| O::Pack32(Box::new(a), Box::new(b));
    let triple = |a, b, c| O::Pack32_16_16(Box::new(a), Box::new(b), Box::new(c));
    let reached = || {
        (
            O::WorkId,
            triple(
                O::ParentWorkId,
                O::Constant(u64::from(u16::MAX)),
                O::Constant(0),
            ),
            pack(O::ContinuationOperation, O::ProducerOperation),
        )
    };
    let entry_signature = [
        (E::Cut, C::Always, Some(K::Fuel)),
        (E::OpReached, C::Always, None),
        (E::Cut, C::Always, Some(K::CallDepth)),
        (E::Cut, C::Always, Some(K::LogicalStorage)),
        (E::ActivationEnter, C::OnSuccess, None),
        (E::OpComplete, C::OnSuccess, None),
    ];
    let entry_values = [
        (O::Constant(1), O::CurrentFuel, O::AttemptedFuel),
        reached(),
        (O::Constant(2), O::PriorCallDepth, O::CallDepth),
        (O::Constant(4), O::CurrentStorage, O::AttemptedStorage),
        (
            O::ActivationId,
            pack(O::Constant(0), O::Constant(u64::from(call_id))),
            triple(
                O::Constant(u64::from(call_id)),
                O::Constant(0),
                O::Constant(u64::from(result)),
            ),
        ),
        (
            O::WorkId,
            pack(O::Constant(1), O::Constant(u64::from(result))),
            pack(O::ParentWorkId, O::Constant(u64::from(call_id))),
        ),
    ];
    let return_signature = [
        (E::Cut, C::Always, Some(K::Fuel)),
        (E::OpReached, C::Always, None),
        (E::Cut, C::OnGrowth, Some(K::LogicalStorage)),
        (E::OpSuspend, C::OnSuccess, None),
        (E::Cut, C::OnSuccess, Some(K::LogicalStorage)),
        (E::SlotWrite, C::OnSuccess, None),
        (E::SlotTransfer, C::OnMove, None),
        (E::ActivationLeave, C::OnSuccess, None),
        (E::OpComplete, C::OnSuccess, None),
    ];
    let return_values = [
        (O::Constant(1), O::CurrentFuel, O::AttemptedFuel),
        reached(),
        (O::Constant(4), O::CurrentStorage, O::AttemptedStorage),
        (
            O::WorkId,
            pack(O::ChildWorkId, O::Constant(u64::from(child.operation))),
            pack(O::Constant(u64::from(return_id)), O::Constant(1)),
        ),
        (O::Constant(4), O::CurrentStorage, O::AttemptedStorage),
        (
            O::Constant(u64::from(result) | (1u64 << 16)),
            triple(
                O::NextSlotGeneration(result),
                O::Constant(6),
                O::Constant(1),
            ),
            pack(O::Constant(u64::from(call_id)), O::Constant(0x8000_0000)),
        ),
        (
            O::Constant(u64::from(source) | (u64::from(result) << 16)),
            pack(O::SlotGeneration(source), O::SlotGeneration(result)),
            pack(O::ParentActivationId, O::Constant(2)),
        ),
        (
            O::ActivationId,
            pack(
                O::Constant(u64::from(return_id)),
                O::Constant(u64::from(call_id)),
            ),
            pack(O::Constant(u64::from(result)), O::Constant(1)),
        ),
        (
            O::WorkId,
            pack(O::Constant(1), O::Constant(u64::from(result))),
            pack(O::ParentWorkId, O::Constant(u64::from(entry_id))),
        ),
    ];
    for (is_entry, facts, signature, values) in [
        (
            true,
            entry,
            entry_signature.as_slice(),
            entry_values.as_slice(),
        ),
        (
            false,
            ret,
            return_signature.as_slice(),
            return_values.as_slice(),
        ),
    ] {
        for (i, step) in facts.template.iter().enumerate() {
            let length = signature.len();
            let expected_completion = if i + 1 == length {
                Some(Completion {
                    disposition: CompletionDisposition::Value,
                    result_slot: Some(result),
                    target: CompletionTarget::ResumeParent {
                        parent_operation: if is_entry { call_id } else { entry_id },
                    },
                })
            } else {
                None
            };
            if (step.kind, step.condition, step.cut) != signature[i]
                || (
                    step.subject.clone(),
                    step.payload0.clone(),
                    step.payload1.clone(),
                ) != values[i]
                || step.activation
                    != if (is_entry && i < 5) || (!is_entry && (i == 5 || i == 7)) {
                        O::ParentActivationId
                    } else {
                        O::ActivationId
                    }
                || step.child
                    != if !is_entry && i == 3 {
                        Some(shape.seed_record)
                    } else {
                        None
                    }
                || step.suspension_reason
                    != if !is_entry && i == 3 {
                        Some(SuspensionReason::Child)
                    } else {
                        None
                    }
                || step.completion != expected_completion
                || step.growth_component != if !is_entry && i == 2 { Some(0) } else { None }
                || step.source_slot
                    != if !is_entry && i == 6 {
                        Some(source)
                    } else {
                        None
                    }
                || step.destination_slot
                    != if !is_entry && (i == 5 || i == 6) {
                        Some(result)
                    } else {
                        None
                    }
                || step.slot_action
                    != if !is_entry && i == 5 {
                        Some(A::Reserve)
                    } else {
                        None
                    }
                || step.transfer
                    != if !is_entry && i == 6 {
                        Some(Transfer::Move)
                    } else {
                        None
                    }
                || (step.mask_before, step.mask_after, step.detail) != (0, 0, 0)
                || step.success_target
                    != if i + 1 == length {
                        ExitTarget::Return
                    } else {
                        ExitTarget::Continue(i + 1)
                    }
                || step.failure_target
                    != if i == 0 {
                        ExitTarget::Continue(1)
                    } else if i == 1 || step.kind == E::Cut {
                        ExitTarget::LimitUnwind
                    } else if i + 1 == length {
                        ExitTarget::Return
                    } else {
                        ExitTarget::Continue(i + 1)
                    }
            {
                return Err(mismatch());
            }
        }
    }
    Ok(())
}

/// Independently check the three nominal trap scalar leaves. This is a
/// necessary template check, not an all-path proof or a plan seal.
pub(super) fn trap_nominal_leaves(plan: &NativePlanV1<'_>) -> Result<(), ExecutionError> {
    use super::plan::{
        ActivationSource, Completion, CompletionDisposition, CompletionTarget, CutKind as K,
        EventCondition as C, EventKind as E, EventOperand as O, ExitTarget, GenerationRule,
        LifetimeExit, LifetimeExitKind, LifetimePath, Publication as P, Responsibility,
        SlotAction as A, SlotRole, SlotValueKind, Transfer,
    };
    use crate::{
        ast::BinaryOp,
        hir::{ExprKind, ExprType, ParameterType, RangeTypeId, ValueType},
    };
    structural(plan)?;
    relationships(plan)?;
    edges(plan)?;
    let shape = super::plan::trap_structure(plan)?;
    let call = plan.operations.get(shape.step_call).ok_or_else(mismatch)?;
    let binary = plan
        .operations
        .get(shape.step_binary)
        .ok_or_else(mismatch)?;
    let [left, right] = binary.children.as_slice() else {
        return Err(mismatch());
    };
    let ExprKind::Call {
        function,
        arguments,
    } = &call.expression.as_ref().ok_or_else(mismatch)?.kind
    else {
        return Err(mismatch());
    };
    let ExprKind::Binary {
        op: BinaryOp::Subtract,
        left: left_expr,
        right: right_expr,
    } = &binary.expression.as_ref().ok_or_else(mismatch)?.kind
    else {
        return Err(mismatch());
    };
    if function.0 != 1
        || arguments.len() != 1
        || call.children.as_slice() != [shape.call_argument]
        || plan
            .operations
            .get(shape.call_argument)
            .and_then(|op| op.expression.as_ref())
            != arguments.first()
        || plan
            .operations
            .get(*left)
            .and_then(|op| op.expression.as_ref())
            != Some(left_expr.as_ref())
        || plan
            .operations
            .get(*right)
            .and_then(|op| op.expression.as_ref())
            != Some(right_expr.as_ref())
        || !matches!(&arguments[0].kind, ExprKind::FormedRangeLiteral(999))
        || arguments[0].ty != ExprType::Range(RangeTypeId(0))
        || !matches!(&left_expr.kind, ExprKind::Parameter(id) if id.0 == 0)
        || left_expr.ty != ExprType::Range(RangeTypeId(0))
        || !matches!(&right_expr.kind, ExprKind::IntegerLiteral(-3))
        || right_expr.ty != ExprType::IntegerLiteral
    {
        return Err(mismatch());
    }
    let parameter = plan
        .executable
        .program
        .parameters()
        .first()
        .ok_or_else(mismatch)?;
    if parameter.id.0 != 0
        || parameter.function != *function
        || parameter.ty != ParameterType::Value(ValueType::Range(RangeTypeId(0)))
    {
        return Err(mismatch());
    }
    let (book, terminal) = super::geometry::trap_neighbors(plan, 1264).map_err(|_| mismatch())?;
    trap_neighbors(plan, 1264, &book, terminal)?;
    if !terminal {
        return Err(mismatch());
    }
    let (sites, graph) =
        super::liveness::trap_structural_success_interference(plan).map_err(|_| mismatch())?;
    let mut keys = Vec::new();
    keys.try_reserve_exact(sites.len())
        .map_err(|_| mismatch())?;
    keys.extend(sites.iter().map(|site| site.key));
    let colors = super::liveness::color(&keys, &graph).map_err(|_| mismatch())?;
    super::liveness::validate_trap_structural_colors(plan, &sites, &graph, &colors)
        .map_err(|_| mismatch())?;
    let color = |operation, role| -> Result<u16, ExecutionError> {
        let mut rows = sites.iter().zip(&colors).filter(|(site, _)| {
            site.key.operation as usize == operation
                && site.key.within_operation == 0
                && site.role == role
        });
        let selected = *rows.next().map(|(_, color)| color).ok_or_else(mismatch)?;
        if rows.next().is_some() {
            return Err(mismatch());
        }
        Ok(selected)
    };
    let parameter_color = color(shape.step_entry, super::liveness::SiteRole::Parameter)?;
    let pack = |a, b| O::Pack32(Box::new(a), Box::new(b));
    for (index, parent, ordinal, arity, role, nominal, literal, source, exit) in [
        (
            shape.call_argument,
            shape.step_call,
            0u16,
            1u16,
            SlotRole::CallArgument,
            0u32,
            Some(999i64),
            None,
            shape.step_entry,
        ),
        (
            *left,
            shape.step_binary,
            0,
            2,
            SlotRole::Expression,
            0,
            None,
            Some(parameter_color),
            shape.step_binary,
        ),
        (
            *right,
            shape.step_binary,
            1,
            2,
            SlotRole::Expression,
            0xffff_fffd,
            Some(-3),
            None,
            shape.step_binary,
        ),
    ] {
        let op = plan.operations.get(index).ok_or_else(mismatch)?;
        if !op.children.is_empty()
            || book
                .rows()
                .iter()
                .filter(|cut| cut.operation == index && cut.publication == P::Value)
                .count()
                != 1
        {
            return Err(mismatch());
        }
        let relation = super::plan::operand_relationship(plan, parent, usize::from(ordinal))?;
        if relation.operation as usize != index
            || relation.parent_operand_arity != arity
            || !super::plan::relationship_matches(plan, relation)
        {
            return Err(mismatch());
        }
        let site_role = if role == SlotRole::CallArgument {
            super::liveness::SiteRole::CallArgument
        } else {
            super::liveness::SiteRole::Expression
        };
        let selected = color(index, site_role)?;
        if source == Some(selected) {
            return Err(mismatch());
        }
        let number = u32::try_from(index).map_err(|_| mismatch())?;
        let parent_id = u32::try_from(parent).map_err(|_| mismatch())?;
        let role_tag = if role == SlotRole::CallArgument {
            5u64
        } else {
            3u64
        };
        let facts = op.facts.as_ref().ok_or_else(mismatch)?;
        if facts.fuel_charge != 1
            || facts.structural_depth != 2
            || facts.continuation != Some(parent)
            || facts.responsibility != Responsibility::Generated
            || facts.slots.len() != 1
            || facts.template.len() != 7
        {
            return Err(mismatch());
        }
        let site = &facts.slots[0];
        if site.operation != index
            || site.role != role
            || site.subject != number
            || site.owner_function != op.function
            || site.value_kind != SlotValueKind::Range
            || site.nominal_type != nominal
            || site.activation != ActivationSource::Current
            || site.generation != GenerationRule::FirstForSemanticIdentity
            || site.color != selected
            || site.exits.as_slice()
                != [LifetimeExit {
                    path: LifetimePath::RangeTrap,
                    operation: exit,
                    kind: LifetimeExitKind::Vacant,
                }]
        {
            return Err(mismatch());
        }
        let signature = [
            (E::Cut, C::Always, Some(K::Fuel)),
            (E::OpReached, C::Always, None),
            (E::Cut, C::Always, Some(K::ExpressionDepth)),
            (E::Cut, C::Always, Some(K::LogicalStorage)),
            (E::SlotWrite, C::OnSuccess, None),
            if source.is_some() {
                (E::SlotTransfer, C::OnCopy, None)
            } else {
                (E::SlotWrite, C::OnSuccess, None)
            },
            (E::OpComplete, C::OnSuccess, None),
        ];
        let output = if let Some(source) = source {
            (
                O::Constant(u64::from(source) | (u64::from(selected) << 16)),
                pack(O::SlotGeneration(source), O::SlotGeneration(selected)),
                pack(O::ActivationId, O::Constant(1)),
            )
        } else {
            (
                O::Constant(u64::from(selected) | (3u64 << 16)),
                O::Constant(literal.ok_or_else(mismatch)? as u64),
                O::Constant(0),
            )
        };
        let values = [
            (O::Constant(1), O::CurrentFuel, O::AttemptedFuel),
            (
                O::WorkId,
                O::Pack32_16_16(
                    Box::new(O::ParentWorkId),
                    Box::new(O::Constant(u64::from(ordinal))),
                    Box::new(O::Constant(u64::from(arity))),
                ),
                pack(O::ContinuationOperation, O::ProducerOperation),
            ),
            (O::Constant(3), O::PriorExpressionDepth, O::ExpressionDepth),
            (O::Constant(4), O::CurrentStorage, O::AttemptedStorage),
            (
                O::Constant(u64::from(selected) | (1u64 << 16)),
                O::Pack32_16_16(
                    Box::new(O::NextSlotGeneration(selected)),
                    Box::new(O::Constant(role_tag)),
                    Box::new(O::Constant(1)),
                ),
                pack(
                    O::Constant(u64::from(number)),
                    O::Constant(u64::from(nominal)),
                ),
            ),
            output,
            (
                O::WorkId,
                pack(O::Constant(1), O::Constant(u64::from(selected))),
                pack(O::ParentWorkId, O::Constant(u64::from(parent_id))),
            ),
        ];
        for (i, step) in facts.template.iter().enumerate() {
            if (step.kind, step.condition, step.cut) != signature[i]
                || (
                    step.subject.clone(),
                    step.payload0.clone(),
                    step.payload1.clone(),
                ) != values[i]
                || step.activation != O::ActivationId
                || step.child.is_some()
                || step.suspension_reason.is_some()
                || step.growth_component.is_some()
                || step.source_slot != if i == 5 { source } else { None }
                || step.transfer
                    != if i == 5 && source.is_some() {
                        Some(Transfer::Copy)
                    } else {
                        None
                    }
                || step.destination_slot
                    != if i == 4 || i == 5 {
                        Some(selected)
                    } else {
                        None
                    }
                || step.slot_action
                    != if i == 4 {
                        Some(A::Reserve)
                    } else if i == 5 && source.is_none() {
                        Some(A::Available)
                    } else {
                        None
                    }
                || (step.mask_before, step.mask_after, step.detail) != (0, 0, 0)
                || step.completion
                    != if i == 6 {
                        Some(Completion {
                            disposition: CompletionDisposition::Value,
                            result_slot: Some(selected),
                            target: CompletionTarget::ResumeParent {
                                parent_operation: parent_id,
                            },
                        })
                    } else {
                        None
                    }
                || step.success_target
                    != if i == 6 {
                        ExitTarget::Return
                    } else {
                        ExitTarget::Continue(i + 1)
                    }
                || step.failure_target
                    != if i == 0 {
                        ExitTarget::Continue(1)
                    } else if i == 1 || step.kind == E::Cut {
                        ExitTarget::LimitUnwind
                    } else if i == 6 {
                        ExitTarget::Return
                    } else {
                        ExitTarget::Continue(i + 1)
                    }
            {
                return Err(mismatch());
            }
        }
    }
    Ok(())
}

/// Independently check the two nominal literal proposals. This guard does not
/// authorize a complete plan, and it does not validate the native product.
pub(super) fn trap_seed_literals_fa6(plan: &NativePlanV1<'_>) -> Result<(), ExecutionError> {
    use super::plan::{
        ActivationSource, Completion, CompletionDisposition, CompletionTarget, CutKind as K,
        EventCondition as C, EventKind as E, EventOperand as O, ExitTarget, GenerationRule,
        LifetimeExit, LifetimeExitKind, LifetimePath, Publication as P, Responsibility,
        SlotAction as A, SlotRole, SlotValueKind,
    };
    use crate::hir::{ExprKind, ExprType, RangeTypeId};
    structural(plan)?;
    relationships(plan)?;
    edges(plan)?;
    let shape = super::plan::trap_structure(plan)?;
    let record = plan
        .operations
        .get(shape.seed_record)
        .ok_or_else(mismatch)?;
    let [left, right] = record.children.as_slice() else {
        return Err(mismatch());
    };
    let ExprKind::RecordConstruct { fields, .. } =
        &record.expression.as_ref().ok_or_else(mismatch)?.kind
    else {
        return Err(mismatch());
    };
    if fields.len() != 2 || fields[0].field.0 != 1 || fields[1].field.0 != 0 {
        return Err(mismatch());
    }
    let (book, terminal) = super::geometry::trap_neighbors(plan, 1264).map_err(|_| mismatch())?;
    trap_neighbors(plan, 1264, &book, terminal)?;
    if !terminal {
        return Err(mismatch());
    }
    let (sites, graph) =
        super::liveness::trap_structural_success_interference(plan).map_err(|_| mismatch())?;
    let mut keys = Vec::new();
    keys.try_reserve_exact(sites.len())
        .map_err(|_| mismatch())?;
    keys.extend(sites.iter().map(|site| site.key));
    let colors = super::liveness::color(&keys, &graph).map_err(|_| mismatch())?;
    super::liveness::validate_trap_structural_colors(plan, &sites, &graph, &colors)
        .map_err(|_| mismatch())?;
    let pack = |a, b| O::Pack32(Box::new(a), Box::new(b));
    for (ordinal, (index, nominal, literal)) in [(*left, 1u32, 64i64), (*right, 0, 10)]
        .into_iter()
        .enumerate()
    {
        let op = plan.operations.get(index).ok_or_else(mismatch)?;
        let range_id = usize::try_from(nominal).map_err(|_| mismatch())?;
        if !op.children.is_empty()
            || op.expression.as_ref() != Some(&fields[ordinal].value)
            || !matches!(op.expression.as_ref(), Some(expr) if expr.ty == ExprType::Range(RangeTypeId(range_id))
                && matches!(&expr.kind, ExprKind::FormedRangeLiteral(value) if *value == literal))
            || book
                .rows()
                .iter()
                .filter(|cut| cut.operation == index && cut.publication == P::Value)
                .count()
                != 1
        {
            return Err(mismatch());
        }
        let relation = super::plan::operand_relationship(plan, shape.seed_record, ordinal)?;
        if relation.operation as usize != index
            || !super::plan::relationship_matches(plan, relation)
        {
            return Err(mismatch());
        }
        let mut rows = sites.iter().zip(&colors).filter(|(site, _)| {
            site.key.operation as usize == index
                && site.key.within_operation == 0
                && site.role == super::liveness::SiteRole::Expression
        });
        let color = *rows.next().map(|(_, color)| color).ok_or_else(mismatch)?;
        if rows.next().is_some() {
            return Err(mismatch());
        }
        let number = u32::try_from(index).map_err(|_| mismatch())?;
        let parent = u32::try_from(shape.seed_record).map_err(|_| mismatch())?;
        let facts = op.facts.as_ref().ok_or_else(mismatch)?;
        if facts.fuel_charge != 1
            || facts.structural_depth != 2
            || facts.continuation != Some(shape.seed_record)
            || facts.responsibility != Responsibility::Generated
            || facts.slots.len() != 1
            || facts.template.len() != 7
        {
            return Err(mismatch());
        }
        let site = &facts.slots[0];
        if site.operation != index
            || site.role != SlotRole::Expression
            || site.subject != number
            || site.owner_function != op.function
            || site.value_kind != SlotValueKind::Range
            || site.nominal_type != nominal
            || site.activation != ActivationSource::Current
            || site.generation != GenerationRule::FirstForSemanticIdentity
            || site.color != color
            || site.exits.as_slice()
                != [LifetimeExit {
                    path: LifetimePath::RangeTrap,
                    operation: shape.seed_record,
                    kind: LifetimeExitKind::Vacant,
                }]
        {
            return Err(mismatch());
        }
        let signature = [
            (E::Cut, C::Always, Some(K::Fuel)),
            (E::OpReached, C::Always, None),
            (E::Cut, C::Always, Some(K::ExpressionDepth)),
            (E::Cut, C::Always, Some(K::LogicalStorage)),
            (E::SlotWrite, C::OnSuccess, None),
            (E::SlotWrite, C::OnSuccess, None),
            (E::OpComplete, C::OnSuccess, None),
        ];
        let expected = [
            (O::Constant(1), O::CurrentFuel, O::AttemptedFuel),
            (
                O::WorkId,
                O::Pack32_16_16(
                    Box::new(O::ParentWorkId),
                    Box::new(O::Constant(ordinal as u64)),
                    Box::new(O::Constant(2)),
                ),
                pack(O::ContinuationOperation, O::ProducerOperation),
            ),
            (O::Constant(3), O::PriorExpressionDepth, O::ExpressionDepth),
            (O::Constant(4), O::CurrentStorage, O::AttemptedStorage),
            (
                O::Constant(u64::from(color) | (1u64 << 16)),
                O::Pack32_16_16(
                    Box::new(O::NextSlotGeneration(color)),
                    Box::new(O::Constant(3)),
                    Box::new(O::Constant(1)),
                ),
                pack(
                    O::Constant(u64::from(number)),
                    O::Constant(u64::from(nominal)),
                ),
            ),
            (
                O::Constant(u64::from(color) | (3u64 << 16)),
                O::Constant(literal as u64),
                O::Constant(0),
            ),
            (
                O::WorkId,
                pack(O::Constant(1), O::Constant(u64::from(color))),
                pack(O::ParentWorkId, O::Constant(u64::from(parent))),
            ),
        ];
        for (i, step) in facts.template.iter().enumerate() {
            if (step.kind, step.condition, step.cut) != signature[i]
                || (
                    step.subject.clone(),
                    step.payload0.clone(),
                    step.payload1.clone(),
                ) != expected[i]
                || step.activation != O::ActivationId
                || step.child.is_some()
                || step.suspension_reason.is_some()
                || step.growth_component.is_some()
                || step.source_slot.is_some()
                || step.transfer.is_some()
                || step.destination_slot != if i == 4 || i == 5 { Some(color) } else { None }
                || step.slot_action
                    != match i {
                        4 => Some(A::Reserve),
                        5 => Some(A::Available),
                        _ => None,
                    }
                || (step.mask_before, step.mask_after, step.detail) != (0, 0, 0)
                || step.completion
                    != if i == 6 {
                        Some(Completion {
                            disposition: CompletionDisposition::Value,
                            result_slot: Some(color),
                            target: CompletionTarget::ResumeParent {
                                parent_operation: parent,
                            },
                        })
                    } else {
                        None
                    }
                || step.success_target
                    != if i == 6 {
                        ExitTarget::Return
                    } else {
                        ExitTarget::Continue(i + 1)
                    }
                || step.failure_target
                    != if i == 0 {
                        ExitTarget::Continue(1)
                    } else if i == 1 || step.kind == E::Cut {
                        ExitTarget::LimitUnwind
                    } else if i == 6 {
                        ExitTarget::Return
                    } else {
                        ExitTarget::Continue(i + 1)
                    }
            {
                return Err(mismatch());
            }
        }
    }
    Ok(())
}

pub(super) fn trap_seed_record_fa6(plan: &NativePlanV1<'_>) -> Result<(), ExecutionError> {
    use super::plan::{
        ActivationSource, Completion, CompletionDisposition, CompletionTarget, CutKind as K,
        EventCondition as C, EventKind as E, EventOperand as O, ExitTarget, GenerationRule,
        LifetimeExit, LifetimeExitKind, LifetimePath, Publication as P, Responsibility,
        SlotAction as A, SlotRole, SlotValueKind, SuspensionReason,
    };
    use crate::hir::{ExprKind, ExprType, RangeTypeId};
    structural(plan)?;
    relationships(plan)?;
    edges(plan)?;
    let shape = super::plan::trap_structure(plan)?;
    let op = plan
        .operations
        .get(shape.seed_record)
        .ok_or_else(mismatch)?;
    let expr = op.expression.as_ref().ok_or_else(mismatch)?;
    let ExprKind::RecordConstruct { record, fields } = &expr.kind else {
        return Err(mismatch());
    };
    let [left, right] = op.children.as_slice() else {
        return Err(mismatch());
    };
    if record.0 != 0
        || fields.len() != 2
        || fields[0].field.0 != 1
        || fields[1].field.0 != 0
        || fields[0].value.ty != ExprType::Range(RangeTypeId(1))
        || fields[1].value.ty != ExprType::Range(RangeTypeId(0))
        || plan
            .operations
            .get(*left)
            .and_then(|o| o.expression.as_ref())
            != Some(&fields[0].value)
        || plan
            .operations
            .get(*right)
            .and_then(|o| o.expression.as_ref())
            != Some(&fields[1].value)
    {
        return Err(mismatch());
    }
    let (book, terminal) = super::geometry::trap_neighbors(plan, 1264).map_err(|_| mismatch())?;
    trap_neighbors(plan, 1264, &book, terminal)?;
    if !terminal
        || book
            .rows()
            .iter()
            .filter(|c| c.operation == shape.seed_record && c.publication == P::Task)
            .count()
            != 2
        || book
            .rows()
            .iter()
            .filter(|c| c.operation == shape.seed_record && c.publication == P::PublicField)
            .count()
            != 1
        || book
            .rows()
            .iter()
            .filter(|c| c.operation == shape.seed_record && c.publication == P::Value)
            .count()
            != 1
    {
        return Err(mismatch());
    }
    let (sites, graph) =
        super::liveness::trap_structural_success_interference(plan).map_err(|_| mismatch())?;
    let mut keys = Vec::new();
    keys.try_reserve_exact(sites.len())
        .map_err(|_| mismatch())?;
    keys.extend(sites.iter().map(|site| site.key));
    let colors = super::liveness::color(&keys, &graph).map_err(|_| mismatch())?;
    super::liveness::validate_trap_structural_colors(plan, &sites, &graph, &colors)
        .map_err(|_| mismatch())?;
    let color = |index, role| -> Result<u16, ExecutionError> {
        let mut rows = sites
            .iter()
            .zip(&colors)
            .filter(|(site, _)| site.key.operation as usize == index && site.role == role);
        let value = *rows.next().map(|(_, value)| value).ok_or_else(mismatch)?;
        if rows.next().is_some() {
            return Err(mismatch());
        }
        Ok(value)
    };
    let build = color(shape.seed_record, super::liveness::SiteRole::RecordBuild)?;
    let left_color = color(*left, super::liveness::SiteRole::Expression)?;
    let right_color = color(*right, super::liveness::SiteRole::Expression)?;
    if build == left_color || build == right_color || left_color == right_color {
        return Err(mismatch());
    }
    let number = u32::try_from(shape.seed_record).map_err(|_| mismatch())?;
    let parent = u32::try_from(shape.seed_return).map_err(|_| mismatch())?;
    let incoming = super::plan::operand_relationship(plan, shape.seed_return, 0)?;
    let lhs = super::plan::operand_relationship(plan, shape.seed_record, 0)?;
    let rhs = super::plan::operand_relationship(plan, shape.seed_record, 1)?;
    if incoming.operation != number
        || lhs.operation as usize != *left
        || rhs.operation as usize != *right
        || !super::plan::relationship_matches(plan, incoming)
        || !super::plan::relationship_matches(plan, lhs)
        || !super::plan::relationship_matches(plan, rhs)
    {
        return Err(mismatch());
    }
    let facts = op.facts.as_ref().ok_or_else(mismatch)?;
    if facts.fuel_charge != 1
        || facts.structural_depth != 1
        || facts.continuation != Some(shape.seed_return)
        || facts.responsibility != Responsibility::Generated
        || facts.slots.len() != 1
        || facts.template.len() != 16
    {
        return Err(mismatch());
    }
    let site = &facts.slots[0];
    if site.operation != shape.seed_record
        || site.role != SlotRole::RecordBuild
        || site.subject != number
        || site.owner_function != op.function
        || site.value_kind != SlotValueKind::State
        || site.nominal_type != 0x8000_0000
        || site.activation != ActivationSource::Current
        || site.generation != GenerationRule::FirstForSemanticIdentity
        || site.color != build
        || site.exits.as_slice()
            != [LifetimeExit {
                path: LifetimePath::RangeTrap,
                operation: shape.seed_return,
                kind: LifetimeExitKind::Transferred,
            }]
    {
        return Err(mismatch());
    }
    let signature = [
        (E::Cut, C::Always, Some(K::Fuel)),
        (E::OpReached, C::Always, None),
        (E::Cut, C::Always, Some(K::ExpressionDepth)),
        (E::Cut, C::OnGrowth, Some(K::LogicalStorage)),
        (E::Cut, C::OnGrowth, Some(K::LogicalStorage)),
        (E::OpSuspend, C::OnSuccess, None),
        (E::OpSuspend, C::OnSuccess, None),
        (E::Cut, C::OnSuccess, Some(K::LogicalStorage)),
        (E::SlotWrite, C::OnSuccess, None),
        (E::SlotWrite, C::OnSuccess, None),
        (E::SlotWrite, C::OnSuccess, None),
        (E::SlotWrite, C::OnSuccess, None),
        (E::SlotWrite, C::OnSuccess, None),
        (E::Cut, C::OnSuccess, Some(K::LogicalStorage)),
        (E::SlotWrite, C::OnSuccess, None),
        (E::OpComplete, C::OnSuccess, None),
    ];
    let pack = |a, b| O::Pack32(Box::new(a), Box::new(b));
    let reached = O::Pack32_16_16(
        Box::new(O::ParentWorkId),
        Box::new(O::Constant(0)),
        Box::new(O::Constant(1)),
    );
    let mut expected = Vec::new();
    expected.try_reserve_exact(16).map_err(|_| mismatch())?;
    expected.extend([
        (O::Constant(1), O::CurrentFuel, O::AttemptedFuel),
        (
            O::WorkId,
            reached,
            pack(O::ContinuationOperation, O::ProducerOperation),
        ),
        (O::Constant(3), O::PriorExpressionDepth, O::ExpressionDepth),
        (O::Constant(4), O::CurrentStorage, O::AttemptedStorage),
        (O::Constant(4), O::CurrentStorage, O::AttemptedStorage),
        (
            O::WorkId,
            pack(O::ChildWorkId, O::Constant(u64::from(lhs.operation))),
            pack(O::Constant(u64::from(number)), O::Constant(1)),
        ),
        (
            O::WorkId,
            pack(O::ChildWorkId, O::Constant(u64::from(rhs.operation))),
            pack(O::Constant(u64::from(number)), O::Constant(1)),
        ),
        (O::Constant(4), O::CurrentStorage, O::AttemptedStorage),
        (
            O::Constant(u64::from(build) | (1u64 << 16)),
            O::Pack32_16_16(
                Box::new(O::NextSlotGeneration(build)),
                Box::new(O::Constant(4)),
                Box::new(O::Constant(1)),
            ),
            pack(O::Constant(u64::from(number)), O::Constant(0x8000_0000)),
        ),
        (
            O::Constant(u64::from(build) | (2u64 << 16)),
            O::Constant(0),
            O::ValueBits {
                slot: left_color,
                half: 0,
            },
        ),
        (
            O::Constant(u64::from(left_color) | (4u64 << 16)),
            O::Constant(0),
            O::Constant(0),
        ),
        (
            O::Constant(u64::from(build) | (2u64 << 16)),
            O::ValueBits {
                slot: right_color,
                half: 0,
            },
            O::ValueBits {
                slot: build,
                half: 1,
            },
        ),
        (
            O::Constant(u64::from(right_color) | (4u64 << 16)),
            O::Constant(0),
            O::Constant(0),
        ),
        (O::Constant(4), O::CurrentStorage, O::AttemptedStorage),
        (
            O::Constant(u64::from(build) | (3u64 << 16)),
            O::ValueBits {
                slot: build,
                half: 0,
            },
            O::ValueBits {
                slot: build,
                half: 1,
            },
        ),
        (
            O::WorkId,
            pack(O::Constant(1), O::Constant(u64::from(build))),
            pack(O::ParentWorkId, O::Constant(u64::from(parent))),
        ),
    ]);
    for (i, step) in facts.template.iter().enumerate() {
        if (step.kind, step.condition, step.cut) != signature[i]
            || (
                step.subject.clone(),
                step.payload0.clone(),
                step.payload1.clone(),
            ) != expected[i]
            || step.activation != O::ActivationId
            || step.transfer.is_some()
            || step.child
                != match i {
                    5 => Some(*left),
                    6 => Some(*right),
                    _ => None,
                }
            || step.suspension_reason
                != if i == 5 || i == 6 {
                    Some(SuspensionReason::Child)
                } else {
                    None
                }
            || step.growth_component != if i == 3 || i == 4 { Some(0) } else { None }
            || step.source_slot
                != match i {
                    9 | 10 => Some(left_color),
                    11 | 12 => Some(right_color),
                    _ => None,
                }
            || step.destination_slot
                != match i {
                    8 | 9 | 11 | 14 => Some(build),
                    _ => None,
                }
            || step.slot_action
                != match i {
                    8 => Some(A::Reserve),
                    9 | 11 => Some(A::Partial),
                    10 | 12 => Some(A::Vacate),
                    14 => Some(A::Available),
                    _ => None,
                }
            || (step.mask_before, step.mask_after, step.detail)
                != match i {
                    9 => (0, 2, 1),
                    11 => (2, 3, 0),
                    14 => (3, 3, 0),
                    _ => (0, 0, 0),
                }
            || step.completion
                != if i == 15 {
                    Some(Completion {
                        disposition: CompletionDisposition::Value,
                        result_slot: Some(build),
                        target: CompletionTarget::ResumeParent {
                            parent_operation: parent,
                        },
                    })
                } else {
                    None
                }
            || step.success_target
                != if i == 15 {
                    ExitTarget::Return
                } else {
                    ExitTarget::Continue(i + 1)
                }
            || step.failure_target
                != if i == 0 {
                    ExitTarget::Continue(1)
                } else if i == 1 || step.kind == E::Cut {
                    ExitTarget::LimitUnwind
                } else if i == 15 {
                    ExitTarget::Return
                } else {
                    ExitTarget::Continue(i + 1)
                }
        {
            return Err(mismatch());
        }
    }
    Ok(())
}

pub(super) fn trap_neighbors(
    plan: &NativePlanV1<'_>,
    limit: u64,
    book: &super::geometry::GeometryBook,
    completed: bool,
) -> Result<(), ExecutionError> {
    use super::plan::{GeometryVector as V, Publication as P};
    structural(plan)?;
    let contract = super::admit::admit(plan.fixture, plan.root)?;
    if plan.root.0 != 3
        || !matches!(limit, 1263 | 1264)
        || contract.schedule().machine[..6] != [88, 136, 48, 64, 56, 24]
    {
        return Err(mismatch());
    }
    let root = plan.executable.function(plan.root)?;
    let seed = plan.executable.function(FunctionId(0))?;
    let step = plan.executable.function(FunctionId(1))?;
    let (_, block) = root
        .blocks()
        .find(|(id, _)| *id == root.entry())
        .ok_or_else(mismatch)?;
    let [Statement::Let { initializer, .. }, Statement::CopyFieldAssign { value, .. }] =
        block.statements()
    else {
        return Err(mismatch());
    };
    if !matches!(&initializer.kind, ExprKind::Call { function, arguments } if function.0 == 0 && arguments.is_empty())
        || !matches!(&value.kind, ExprKind::FormedRangeLiteral(11))
    {
        return Err(mismatch());
    }
    let Terminator::Return { value: root_value } = block.terminator() else {
        return Err(mismatch());
    };
    if !matches!(&root_value.kind, ExprKind::Call { function, arguments } if function.0 == 1 && arguments.len() == 1 &&
        matches!(&arguments[0].kind, ExprKind::FormedRangeLiteral(999)))
    {
        return Err(mismatch());
    }
    let (_, seed_block) = seed
        .blocks()
        .find(|(id, _)| *id == seed.entry())
        .ok_or_else(mismatch)?;
    let Terminator::Return { value: record } = seed_block.terminator() else {
        return Err(mismatch());
    };
    if !matches!(&record.kind, ExprKind::RecordConstruct { fields, .. } if fields.len() == 2 &&
        matches!(&fields[0].value.kind, ExprKind::FormedRangeLiteral(64)) &&
        matches!(&fields[1].value.kind, ExprKind::FormedRangeLiteral(10)))
    {
        return Err(mismatch());
    }
    let (_, step_block) = step
        .blocks()
        .find(|(id, _)| *id == step.entry())
        .ok_or_else(mismatch)?;
    let Terminator::Return { value: binary_expr } = step_block.terminator() else {
        return Err(mismatch());
    };
    if !matches!(&binary_expr.kind, ExprKind::Binary { op: crate::hir::BinaryOp::Subtract, left, right }
        if matches!(&left.kind, ExprKind::Parameter(id) if id.0 == 0) &&
           matches!(&right.kind, ExprKind::IntegerLiteral(-3)))
    {
        return Err(mismatch());
    }
    let unique =
        |function: usize, role: PlanRole, statement: usize| -> Result<usize, ExecutionError> {
            let mut found = plan.operations.iter().enumerate().filter(|(_, op)| {
                op.function.0 == function && op.role == role && op.statement == statement
            });
            let index = found.next().map(|(i, _)| i).ok_or_else(mismatch)?;
            if found.next().is_some() {
                return Err(mismatch());
            }
            Ok(index)
        };
    let root_entry = unique(3, PlanRole::Entry, usize::MAX)?;
    let seed_entry = unique(0, PlanRole::Entry, usize::MAX)?;
    let step_entry = unique(1, PlanRole::Entry, usize::MAX)?;
    let initial = unique(3, PlanRole::Statement, 0)?;
    let assignment = unique(3, PlanRole::Statement, 1)?;
    let root_return = unique(3, PlanRole::Terminator, 2)?;
    let seed_return = unique(0, PlanRole::Terminator, 0)?;
    let step_return = unique(1, PlanRole::Terminator, 0)?;
    let record_op = *plan.operations[seed_return]
        .children
        .first()
        .ok_or_else(mismatch)?;
    let fields = plan
        .operations
        .get(record_op)
        .ok_or_else(mismatch)?
        .children
        .as_slice();
    let [field1, field2] = fields else {
        return Err(mismatch());
    };
    let assigned = *plan.operations[assignment]
        .children
        .first()
        .ok_or_else(mismatch)?;
    let call = *plan.operations[root_return]
        .children
        .first()
        .ok_or_else(mismatch)?;
    let argument = *plan
        .operations
        .get(call)
        .and_then(|op| op.children.first())
        .ok_or_else(mismatch)?;
    let binary = *plan.operations[step_return]
        .children
        .first()
        .ok_or_else(mismatch)?;
    let operands = plan
        .operations
        .get(binary)
        .ok_or_else(mismatch)?
        .children
        .as_slice();
    let [left, right] = operands else {
        return Err(mismatch());
    };
    // Component = vector, instance, prior length, prior capacity, new capacity.
    type Component = (V, u32, u32, u32, u32);
    type Row<'a> = (
        usize,
        u16,
        P,
        u64,
        u64,
        u32,
        u32,
        u32,
        bool,
        &'a [Component],
    );
    let rows: [Row<'_>; 21] = [
        (
            root_entry,
            0,
            P::Frame,
            0,
            88,
            0,
            0,
            0,
            true,
            &[(V::Frames, 0, 0, 0, 1)],
        ),
        (
            root_entry,
            1,
            P::Task,
            88,
            224,
            1,
            0,
            0,
            true,
            &[(V::Tasks, 0, 0, 0, 1)],
        ),
        (
            initial,
            0,
            P::FrameSlot,
            224,
            288,
            1,
            1,
            0,
            true,
            &[(V::FrameSlots, 1, 0, 0, 1)],
        ),
        (
            initial,
            1,
            P::Task,
            288,
            424,
            1,
            1,
            0,
            true,
            &[(V::Tasks, 0, 1, 1, 2)],
        ),
        (
            initial,
            2,
            P::Task,
            424,
            560,
            1,
            2,
            0,
            true,
            &[(V::Tasks, 0, 2, 2, 3)],
        ),
        (
            seed_entry,
            0,
            P::Frame,
            560,
            648,
            1,
            2,
            0,
            true,
            &[(V::Frames, 0, 1, 1, 2)],
        ),
        (
            seed_return,
            0,
            P::Task,
            648,
            784,
            2,
            3,
            0,
            true,
            &[(V::Tasks, 0, 3, 3, 4)],
        ),
        (
            record_op,
            0,
            P::Task,
            784,
            920,
            2,
            4,
            0,
            true,
            &[(V::Tasks, 0, 4, 4, 5)],
        ),
        (
            record_op,
            1,
            P::Task,
            920,
            1056,
            2,
            5,
            0,
            true,
            &[(V::Tasks, 0, 5, 5, 6)],
        ),
        (
            *field1,
            0,
            P::Value,
            1056,
            1104,
            2,
            5,
            0,
            true,
            &[(V::Values, 0, 0, 0, 1)],
        ),
        (
            *field2,
            0,
            P::Value,
            1104,
            1152,
            2,
            4,
            1,
            true,
            &[(V::Values, 0, 1, 1, 2)],
        ),
        (
            record_op,
            2,
            P::PublicField,
            1152,
            1200,
            2,
            3,
            2,
            false,
            &[(V::PublicFields, 1, 0, 0, 2)],
        ),
        (
            record_op,
            3,
            P::Value,
            1152,
            1200,
            2,
            3,
            0,
            true,
            &[(V::PublicFields, 1, 0, 0, 2), (V::Values, 0, 0, 2, 2)],
        ),
        (
            seed_return,
            1,
            P::Value,
            1152,
            1200,
            2,
            2,
            0,
            true,
            &[(V::PublicFields, 1, 0, 0, 2), (V::Values, 0, 0, 2, 2)],
        ),
        (
            initial,
            3,
            P::FrameSlot,
            1152,
            1200,
            1,
            1,
            0,
            true,
            &[(V::PublicFields, 1, 0, 0, 2)],
        ),
        (
            assigned,
            0,
            P::Value,
            1200,
            1200,
            1,
            2,
            0,
            true,
            &[(V::Values, 0, 0, 2, 2)],
        ),
        (assignment, 0, P::LookupOnly, 1200, 1200, 1, 1, 0, true, &[]),
        (
            argument,
            0,
            P::Value,
            1200,
            1200,
            1,
            2,
            0,
            true,
            &[(V::Values, 0, 0, 2, 2)],
        ),
        (
            step_entry,
            0,
            P::Frame,
            1200,
            1264,
            1,
            1,
            1,
            true,
            &[(V::Frames, 0, 1, 2, 2), (V::FrameSlots, 3, 0, 0, 1)],
        ),
        (
            *left,
            0,
            P::Value,
            1264,
            1264,
            2,
            4,
            0,
            true,
            &[(V::Values, 0, 0, 2, 2)],
        ),
        (
            *right,
            0,
            P::Value,
            1264,
            1264,
            2,
            3,
            1,
            true,
            &[(V::Values, 0, 1, 2, 2)],
        ),
    ];
    let count = if limit == 1263 { 19 } else { 21 };
    if book.rows().len() != count
        || completed != (limit == 1264)
        || book.current() != (if completed { 1264 } else { 1200 })
        || book.maximum_attempted() != 1264
    {
        return Err(mismatch());
    }
    for (
        cut,
        &(
            operation,
            ordinal,
            publication,
            current,
            attempted,
            frames,
            tasks,
            values,
            retains,
            parts,
        ),
    ) in book.rows().iter().zip(&rows[..count])
    {
        let passed = attempted <= limit;
        if cut.operation != operation
            || cut.occurrence != 1
            || cut.cut_ordinal != ordinal
            || cut.publication != publication
            || cut.current_bytes != current
            || cut.prospective_bytes != attempted
            || cut.live_frames_before != frames
            || cut.live_tasks_before != tasks
            || cut.live_values_before != values
            || cut.limit != limit
            || cut.succeeded != passed
            || cut.retained != (passed && retains)
            || cut.components.len() != parts.len()
        {
            return Err(mismatch());
        }
        for (actual, &(vector, instance, length, before, after)) in cut.components.iter().zip(parts)
        {
            let unit = match vector {
                V::Frames => 88,
                V::Tasks => 136,
                V::Values => 48,
                V::FrameSlots => 64,
                V::RecordFields => 56,
                V::PublicFields => 24,
            };
            if actual.vector != vector
                || actual.instance != instance
                || actual.unit_bytes != unit
                || actual.before.length != length
                || actual.before.capacity != before
                || actual.after.length != length
                || actual.after.capacity != after
                || actual.grows != (after > before)
            {
                return Err(mismatch());
            }
        }
    }
    Ok(())
}

/// Check the proposed short cut-to-template links using the independently
/// validated MIR, fixed queue/capacity sequence and FA3 template positions.
/// This covers only the five specified `short` prefixes, not a plan seal.
pub(super) fn short_bindings(
    plan: &NativePlanV1<'_>,
    scenarios: &[super::geometry::ShortScenario],
    bindings: &[Vec<super::geometry::ShortCutBinding>],
) -> Result<(), ExecutionError> {
    use super::plan::{CutKind, EventCondition, EventKind, EventOperand, Publication};
    short_template_linkage(plan)?;
    short_scenarios(plan, scenarios)?;
    if bindings.len() != scenarios.len() {
        return Err(mismatch());
    }
    let work = super::events::short_work_relationships(plan).ok_or_else(mismatch)?;
    let [entry, ret, and, lhs] = work.map(|item| item.operation);
    let index_by_site = [
        (
            entry,
            0u16,
            Publication::Frame,
            3usize,
            EventCondition::Always,
            None,
        ),
        (
            entry,
            1,
            Publication::Task,
            5,
            EventCondition::OnGrowth,
            Some(0),
        ),
        (
            ret,
            0,
            Publication::Task,
            2,
            EventCondition::OnGrowth,
            Some(0),
        ),
        (
            and,
            0,
            Publication::Task,
            3,
            EventCondition::OnGrowth,
            Some(0),
        ),
        (lhs, 0, Publication::Value, 3, EventCondition::Always, None),
        (
            and,
            1,
            Publication::Value,
            7,
            EventCondition::OnBranchFalse,
            None,
        ),
        (ret, 1, Publication::Value, 4, EventCondition::Always, None),
    ];
    for (scenario, proposed) in scenarios.iter().zip(bindings) {
        if proposed.len() != scenario.cuts.len() || proposed.len() > index_by_site.len() {
            return Err(mismatch());
        }
        for (
            (cut, binding),
            &(operation, ordinal, publication, template_index, condition, growth),
        ) in scenario.cuts.iter().zip(proposed).zip(index_by_site.iter())
        {
            let step = plan
                .operations
                .get(operation)
                .and_then(|op| op.facts.as_ref())
                .and_then(|facts| facts.template.get(template_index))
                .ok_or_else(mismatch)?;
            if cut.operation != operation
                || cut.cut_ordinal != ordinal
                || cut.publication != publication
                || binding.operation != operation
                || binding.occurrence != cut.occurrence
                || binding.cut_ordinal != ordinal
                || binding.template_index != template_index
                || step.kind != EventKind::Cut
                || step.cut != Some(CutKind::LogicalStorage)
                || step.condition != condition
                || step.growth_component != growth
                || step.subject != EventOperand::Constant(4)
                || step.payload0 != EventOperand::CurrentStorage
                || step.payload1 != EventOperand::AttemptedStorage
            {
                return Err(mismatch());
            }
        }
    }
    Ok(())
}

/// Independently validate the three specified short lhs LIMIT suffixes. The
/// suffix describes only a first-failure path; replay must still bind the
/// actual failed cut, reached work, ancestor stack and retained carrier.
pub(super) fn short_limit_suffixes(plan: &NativePlanV1<'_>) -> Result<(), ExecutionError> {
    use super::plan::{CutKind, EventCondition, EventKind, EventOperand as O, ExitTarget};
    short_template_linkage(plan)?;
    let scenarios = super::geometry::short_scenarios(plan).map_err(|_| mismatch())?;
    short_scenarios(plan, &scenarios)?;
    let work = super::events::short_work_relationships(plan).ok_or_else(mismatch)?;
    let and = u32::try_from(work[2].operation).map_err(|_| mismatch())?;
    let lhs = u32::try_from(work[3].operation).map_err(|_| mismatch())?;
    let expected = [
        (CutKind::Fuel, None, 4u32, 1u64, 0usize),
        (CutKind::ExpressionDepth, None, 6, 3, 2),
        (CutKind::LogicalStorage, Some(0u16), 7, 4, 3),
    ];
    if plan.limit_suffixes.len() != expected.len() {
        return Err(mismatch());
    }
    let pack_is = |operand: &O, low: &O, high: &O| match operand {
        O::Pack32(a, b) => a.as_ref() == low && b.as_ref() == high,
        _ => false,
    };
    for (suffix, (cut, ordinal, primary, tag, template_index)) in
        plan.limit_suffixes.iter().zip(expected)
    {
        if suffix.operation != lhs as usize
            || suffix.cut != cut
            || suffix.storage_ordinal != ordinal
            || suffix.cut_template_index != template_index
            || suffix.primary != primary
            || suffix.steps.len() != 3
        {
            return Err(mismatch());
        }
        let selected = plan
            .operations
            .get(lhs as usize)
            .and_then(|op| op.facts.as_ref())
            .and_then(|facts| facts.template.get(template_index))
            .ok_or_else(mismatch)?;
        if selected.kind != EventKind::Cut || selected.cut != Some(cut) {
            return Err(mismatch());
        }
        let [stop, leave, terminal] = suffix.steps.as_slice() else {
            return Err(mismatch());
        };
        let (before, after) = match cut {
            CutKind::Fuel => (O::CurrentFuel, O::AttemptedFuel),
            CutKind::ExpressionDepth => (O::PriorExpressionDepth, O::ExpressionDepth),
            CutKind::LogicalStorage => (O::CurrentStorage, O::AttemptedStorage),
            _ => return Err(mismatch()),
        };
        if stop.kind != EventKind::LimitStop
            || stop.cut != Some(cut)
            || stop.subject != O::Constant(tag)
            || stop.payload0 != before
            || stop.payload1 != after
            || leave.kind != EventKind::ActivationLeave
            || leave.subject != O::ActivationId
            || !pack_is(
                &leave.payload0,
                &O::Constant(u64::from(lhs)),
                &O::Constant(u64::from(and)),
            )
            || !pack_is(
                &leave.payload1,
                &O::Constant(u64::from(u32::MAX)),
                &O::Constant(3),
            )
            || terminal.kind != EventKind::Terminal
            || terminal.subject != O::Constant(u64::from(primary))
            || terminal.payload0 != O::CurrentFuel
            || terminal.payload1 != O::StorageHighWater
        {
            return Err(mismatch());
        }
        for (index, step) in suffix.steps.iter().enumerate() {
            let success = match index {
                0 => ExitTarget::Continue(1),
                1 => ExitTarget::Continue(2),
                _ => ExitTarget::LimitUnwind,
            };
            if step.condition != EventCondition::OnFailure
                || step.success_target != success
                || step.failure_target != ExitTarget::LimitUnwind
                || step.child.is_some()
                || step.suspension_reason.is_some()
                || step.completion.is_some()
                || step.source_slot.is_some()
                || step.destination_slot.is_some()
                || step.transfer.is_some()
                || step.slot_action.is_some()
                || step.mask_before != 0
                || step.mask_after != 0
                || step.growth_component.is_some()
                || step.detail != 0
                || (index != 0 && step.cut.is_some())
            {
                return Err(mismatch());
            }
        }
    }
    Ok(())
}

/// Independently check ordered EV2 operation-local templates for the complete
/// `short` closure, including the unreachable equality/callee and the
/// hypothetical success arm of its trapping Binary. This is not a plan seal:
/// local values, liveness, geometry, all cut suffixes and actual replay remain
/// independently required.
pub(super) fn short_template_shapes(plan: &NativePlanV1<'_>) -> Result<(), ExecutionError> {
    use super::plan::{
        CutKind as K, EventCondition as C, EventKind as E, ExitTarget, SlotAction as A, Transfer,
    };
    use crate::hir::{BinaryOp, ExprKind};
    template_linkage(plan)?;
    if plan.root.0 != 4 || plan.operations.len() != 13 {
        return Err(mismatch());
    }
    let work = super::events::short_work_relationships(plan).ok_or_else(mismatch)?;
    let [entry, ret, and, lhs] = work.map(|item| item.operation);
    let equality = *plan
        .operations
        .get(and)
        .and_then(|op| op.children.get(1))
        .ok_or_else(mismatch)?;
    let eq = plan.operations.get(equality).ok_or_else(mismatch)?;
    if !matches!(
        eq.expression.as_ref().map(|e| &e.kind),
        Some(ExprKind::Binary {
            op: BinaryOp::Equal,
            ..
        })
    ) || eq.children.len() != 2
    {
        return Err(mismatch());
    }
    let call = eq.children[0];
    let zero = eq.children[1];
    let call_op = plan.operations.get(call).ok_or_else(mismatch)?;
    let Some(ExprKind::Call {
        function,
        arguments,
    }) = call_op.expression.as_ref().map(|e| &e.kind)
    else {
        return Err(mismatch());
    };
    if function.0 != 1 || arguments.len() != 1 || call_op.children.len() != 1 {
        return Err(mismatch());
    }
    let argument = call_op.children[0];
    let mut entries = plan
        .operations
        .iter()
        .enumerate()
        .filter(|(_, op)| op.function == *function && op.role == PlanRole::Entry);
    let step_entry = entries.next().map(|(i, _)| i).ok_or_else(mismatch)?;
    if entries.next().is_some() {
        return Err(mismatch());
    }
    let mut returns = plan
        .operations
        .iter()
        .enumerate()
        .filter(|(_, op)| op.function == *function && op.role == PlanRole::Terminator);
    let step_ret = returns.next().map(|(i, _)| i).ok_or_else(mismatch)?;
    if returns.next().is_some() {
        return Err(mismatch());
    }
    let binary = *plan.operations[step_ret]
        .children
        .first()
        .ok_or_else(mismatch)?;
    let binary_op = plan.operations.get(binary).ok_or_else(mismatch)?;
    if binary_op.children.len() != 2
        || !matches!(
            binary_op.expression.as_ref().map(|e| &e.kind),
            Some(ExprKind::Binary {
                op: BinaryOp::Subtract,
                ..
            })
        )
    {
        return Err(mismatch());
    }
    let parameter = binary_op.children[0];
    let raw = binary_op.children[1];
    type Sig = (E, C, Option<K>, Option<A>);
    fn check(
        plan: &NativePlanV1<'_>,
        operation: usize,
        expected: &[Sig],
    ) -> Result<(), ExecutionError> {
        let template = &plan
            .operations
            .get(operation)
            .and_then(|op| op.facts.as_ref())
            .ok_or_else(mismatch)?
            .template;
        if template.len() != expected.len() {
            return Err(mismatch());
        }
        for (step, &(kind, condition, cut, action)) in template.iter().zip(expected) {
            if (step.kind, step.condition, step.cut, step.slot_action)
                != (kind, condition, cut, action)
                || (kind == E::SlotTransfer && step.transfer != Some(Transfer::Copy))
            {
                return Err(mismatch());
            }
        }
        Ok(())
    }
    let fuel = (E::Cut, C::Always, Some(K::Fuel), None);
    let reached = (E::OpReached, C::Always, None, None);
    let expr = (E::Cut, C::Always, Some(K::ExpressionDepth), None);
    let depth = (E::Cut, C::Always, Some(K::CallDepth), None);
    let storage = (E::Cut, C::Always, Some(K::LogicalStorage), None);
    let growth = (E::Cut, C::OnGrowth, Some(K::LogicalStorage), None);
    let suspend = (E::OpSuspend, C::OnSuccess, None, None);
    let reserve = (E::SlotWrite, C::OnSuccess, None, Some(A::Reserve));
    let available = (E::SlotWrite, C::OnSuccess, None, Some(A::Available));
    let transfer = (E::SlotTransfer, C::OnCopy, None, None);
    let complete = (E::OpComplete, C::OnSuccess, None, None);
    let vacate = (E::SlotWrite, C::OnSuccess, None, Some(A::Vacate));
    check(
        plan,
        entry,
        &[
            fuel,
            reached,
            depth,
            storage,
            (E::ActivationEnter, C::OnSuccess, None, None),
            growth,
            complete,
        ],
    )?;
    check(
        plan,
        ret,
        &[
            fuel,
            reached,
            growth,
            suspend,
            storage,
            reserve,
            transfer,
            (E::SlotWrite, C::OnCopy, None, Some(A::Vacate)),
            (E::ActivationLeave, C::OnSuccess, None, None),
            (E::ReturnDeliver, C::OnSuccess, None, None),
            complete,
            (E::Terminal, C::OnSuccess, None, None),
        ],
    )?;
    check(
        plan,
        and,
        &[
            fuel,
            reached,
            expr,
            growth,
            suspend,
            (E::SlotWrite, C::OnBranchFalse, None, Some(A::Vacate)),
            (E::ShortCircuit, C::OnBranchFalse, None, None),
            (E::Cut, C::OnBranchFalse, Some(K::LogicalStorage), None),
            reserve,
            available,
            complete,
        ],
    )?;
    for literal in [lhs, argument, zero, raw] {
        check(
            plan,
            literal,
            &[fuel, reached, expr, storage, reserve, available, complete],
        )?;
    }
    for (operation, expected) in [
        (lhs, 0u64),
        (argument, 999),
        (zero, 0),
        (raw, (-3i64) as u64),
    ] {
        let facts = plan.operations[operation]
            .facts
            .as_ref()
            .ok_or_else(mismatch)?;
        if facts.template[5].payload0 != super::plan::EventOperand::Constant(expected)
            || facts.template[5].payload1 != super::plan::EventOperand::Constant(0)
        {
            return Err(mismatch());
        }
    }
    check(
        plan,
        parameter,
        &[fuel, reached, expr, storage, reserve, transfer, complete],
    )?;
    check(
        plan,
        call,
        &[fuel, reached, expr, growth, suspend, suspend, complete],
    )?;
    check(
        plan,
        equality,
        &[
            fuel,
            reached,
            expr,
            growth,
            growth,
            suspend,
            suspend,
            vacate,
            vacate,
            (E::Cut, C::OnSuccess, Some(K::LogicalStorage), None),
            reserve,
            available,
            complete,
        ],
    )?;
    check(
        plan,
        step_entry,
        &[
            fuel,
            reached,
            depth,
            storage,
            (E::ActivationEnter, C::OnSuccess, None, None),
            reserve,
            transfer,
            (E::SlotWrite, C::OnCopy, None, Some(A::Vacate)),
            complete,
        ],
    )?;
    check(
        plan,
        step_ret,
        &[
            fuel,
            reached,
            growth,
            suspend,
            (E::Cut, C::OnSuccess, Some(K::LogicalStorage), None),
            reserve,
            transfer,
            vacate,
            vacate,
            (E::ActivationLeave, C::OnSuccess, None, None),
            complete,
        ],
    )?;
    check(
        plan,
        binary,
        &[
            fuel,
            reached,
            expr,
            growth,
            growth,
            suspend,
            suspend,
            (E::SlotWrite, C::OnTrap, None, Some(A::Reserve)),
            (E::SlotWrite, C::OnTrap, None, Some(A::Available)),
            (E::SlotWrite, C::OnTrap, None, Some(A::Vacate)),
            (E::SlotWrite, C::OnTrap, None, Some(A::Vacate)),
            (E::RangeTrap, C::OnTrap, None, None),
            (E::ActivationLeave, C::OnTrap, None, None),
            (E::ActivationLeave, C::OnTrap, None, None),
            (E::Terminal, C::OnTrap, None, None),
            vacate,
            vacate,
            (E::Cut, C::OnSuccess, Some(K::LogicalStorage), None),
            reserve,
            available,
            complete,
        ],
    )?;
    let terminal = &plan.operations[binary]
        .facts
        .as_ref()
        .ok_or_else(mismatch)?
        .template[14];
    if terminal.success_target != ExitTarget::TrapUnwind {
        return Err(mismatch());
    }
    // For forced-999 both Task growth cuts occur; count only the prefix and
    // trap-conditioned suffix, never the mutually exclusive success arm.
    let binary_template = &plan.operations[binary]
        .facts
        .as_ref()
        .ok_or_else(mismatch)?
        .template;
    let forced_count = binary_template[..7]
        .len()
        .checked_add(
            binary_template[7..]
                .iter()
                .filter(|step| step.condition == C::OnTrap)
                .count(),
        )
        .ok_or_else(mismatch)?;
    if forced_count != 15 {
        return Err(mismatch());
    }
    Ok(())
}

/// Check the remaining wide EV2 operation shapes and cross-frame activation
/// operands independently of the emitter. No dynamic custody is inferred.
pub(super) fn wide_template_shapes(plan: &NativePlanV1<'_>) -> Result<(), ExecutionError> {
    use super::plan::{
        CutKind as K, EventCondition as C, EventKind as E, EventOperand as O, SlotAction as A,
        Transfer,
    };
    wide_binary_shape(plan)?;
    let unique = |function: usize, role: PlanRole| -> Result<usize, ExecutionError> {
        let mut rows = plan
            .operations
            .iter()
            .enumerate()
            .filter(|(_, op)| op.function.0 == function && op.role == role);
        let index = rows.next().map(|(i, _)| i).ok_or_else(mismatch)?;
        if rows.next().is_some() {
            return Err(mismatch());
        }
        Ok(index)
    };
    let root_entry = unique(6, PlanRole::Entry)?;
    let root_return = unique(6, PlanRole::Terminator)?;
    let seed_entry = unique(5, PlanRole::Entry)?;
    let seed_return = unique(5, PlanRole::Terminator)?;
    let binary = *plan.operations[root_return]
        .children
        .first()
        .ok_or_else(mismatch)?;
    let call = *plan
        .operations
        .get(binary)
        .and_then(|op| op.children.first())
        .ok_or_else(mismatch)?;
    let rhs = *plan
        .operations
        .get(binary)
        .and_then(|op| op.children.get(1))
        .ok_or_else(mismatch)?;
    let seed_value = *plan.operations[seed_return]
        .children
        .first()
        .ok_or_else(mismatch)?;
    type Sig = (E, C, Option<K>, Option<A>);
    fn check(
        plan: &NativePlanV1<'_>,
        operation: usize,
        expected: &[Sig],
    ) -> Result<(), ExecutionError> {
        let steps = &plan
            .operations
            .get(operation)
            .and_then(|op| op.facts.as_ref())
            .ok_or_else(mismatch)?
            .template;
        if steps.len() != expected.len() {
            return Err(mismatch());
        }
        for (step, &(kind, condition, cut, action)) in steps.iter().zip(expected) {
            if (step.kind, step.condition, step.cut, step.slot_action)
                != (kind, condition, cut, action)
                || (kind == E::SlotTransfer && step.transfer != Some(Transfer::Copy))
            {
                return Err(mismatch());
            }
        }
        Ok(())
    }
    let fuel = (E::Cut, C::Always, Some(K::Fuel), None);
    let reached = (E::OpReached, C::Always, None, None);
    let expr = (E::Cut, C::Always, Some(K::ExpressionDepth), None);
    let depth = (E::Cut, C::Always, Some(K::CallDepth), None);
    let storage = (E::Cut, C::Always, Some(K::LogicalStorage), None);
    let growth = (E::Cut, C::OnGrowth, Some(K::LogicalStorage), None);
    let enter = (E::ActivationEnter, C::OnSuccess, None, None);
    let suspend = (E::OpSuspend, C::OnSuccess, None, None);
    let reserve = (E::SlotWrite, C::OnSuccess, None, Some(A::Reserve));
    let available = (E::SlotWrite, C::OnSuccess, None, Some(A::Available));
    let transfer = (E::SlotTransfer, C::OnCopy, None, None);
    let vacate_copy = (E::SlotWrite, C::OnCopy, None, Some(A::Vacate));
    let leave = (E::ActivationLeave, C::OnSuccess, None, None);
    let complete = (E::OpComplete, C::OnSuccess, None, None);
    check(
        plan,
        root_entry,
        &[fuel, reached, depth, storage, enter, growth, complete],
    )?;
    check(
        plan,
        root_return,
        &[
            fuel,
            reached,
            growth,
            suspend,
            (E::Cut, C::OnSuccess, Some(K::LogicalStorage), None),
            reserve,
            transfer,
            vacate_copy,
            leave,
            (E::ReturnDeliver, C::OnSuccess, None, None),
            complete,
            (E::Terminal, C::OnSuccess, None, None),
        ],
    )?;
    check(plan, call, &[fuel, reached, expr, suspend, complete])?;
    check(
        plan,
        seed_entry,
        &[fuel, reached, depth, storage, enter, complete],
    )?;
    check(
        plan,
        seed_return,
        &[
            fuel,
            reached,
            growth,
            suspend,
            (E::Cut, C::OnSuccess, Some(K::LogicalStorage), None),
            reserve,
            transfer,
            vacate_copy,
            leave,
            complete,
        ],
    )?;
    for (operation, value) in [(seed_value, i64::MIN as u64), (rhs, 1u64)] {
        check(
            plan,
            operation,
            &[fuel, reached, expr, storage, reserve, available, complete],
        )?;
        let steps = &plan.operations[operation]
            .facts
            .as_ref()
            .ok_or_else(mismatch)?
            .template;
        if steps[5].payload0 != O::Constant(value) || steps[5].payload1 != O::Constant(0) {
            return Err(mismatch());
        }
    }
    for (operation, parent) in [
        (root_entry, O::Constant(0)),
        (seed_entry, O::ParentActivationId),
    ] {
        let steps = &plan.operations[operation]
            .facts
            .as_ref()
            .ok_or_else(mismatch)?
            .template;
        if steps[..5].iter().any(|step| step.activation != parent) {
            return Err(mismatch());
        }
    }
    let root_steps = &plan.operations[root_return]
        .facts
        .as_ref()
        .ok_or_else(mismatch)?
        .template;
    let seed_steps = &plan.operations[seed_return]
        .facts
        .as_ref()
        .ok_or_else(mismatch)?
        .template;
    if root_steps[8].activation != O::Constant(0)
        || seed_steps[5].activation != O::ParentActivationId
        || seed_steps[8].activation != O::ParentActivationId
    {
        return Err(mismatch());
    }
    // Check every operation-local event, including unreachable success arms;
    // entry uses its enclosing frame until ENTER, while caller-result
    // reservation names the actual caller. The leave record names its parent.
    for (operation, op) in plan.operations.iter().enumerate() {
        let facts = op.facts.as_ref().ok_or_else(mismatch)?;
        let enter_index = if op.role == PlanRole::Entry {
            let mut positions = facts
                .template
                .iter()
                .enumerate()
                .filter(|(_, step)| step.kind == E::ActivationEnter);
            let first = positions.next().map(|(i, _)| i).ok_or_else(mismatch)?;
            if positions.next().is_some() {
                return Err(mismatch());
            }
            Some(first)
        } else {
            None
        };
        for (index, step) in facts.template.iter().enumerate() {
            let expected = if enter_index.is_some_and(|enter| index <= enter) {
                if op.function == plan.root {
                    O::Constant(0)
                } else {
                    O::ParentActivationId
                }
            } else if step.kind == E::ActivationLeave {
                if op.function == plan.root {
                    O::Constant(0)
                } else {
                    O::ParentActivationId
                }
            } else if operation == seed_return && index == 5 {
                O::ParentActivationId
            } else {
                O::ActivationId
            };
            if step.activation != expected {
                return Err(mismatch());
            }
        }
    }
    Ok(())
}

/// Further necessary checks over every proposed wide operation. These check
/// generic field hygiene and cut/exit encodings; they are deliberately not a
/// complete semantic proof of all non-cut operands, slot sites or geometry.
pub(super) fn wide_template_encoding(plan: &NativePlanV1<'_>) -> Result<(), ExecutionError> {
    use super::plan::{
        CutKind as K, EventCondition as C, EventKind as E, EventOperand as O, ExitTarget,
        SlotAction,
    };
    wide_template_shapes(plan)?;
    wide_root_entry_shape(plan)?;
    for op in &plan.operations {
        let facts = op.facts.as_ref().ok_or_else(mismatch)?;
        for (index, step) in facts.template.iter().enumerate() {
            if step.detail != 0
                || step.mask_before != 0
                || step.mask_after != 0
                || (step.kind != E::OpSuspend
                    && (step.child.is_some() || step.suspension_reason.is_some()))
                || (step.kind != E::OpComplete && step.completion.is_some())
                || (step.kind != E::SlotTransfer && step.transfer.is_some())
                || (step.kind != E::SlotWrite && step.slot_action.is_some())
                || (step.kind != E::Cut && step.cut.is_some())
                || step.growth_component
                    != if step.kind == E::Cut && step.condition == C::OnGrowth {
                        Some(0)
                    } else {
                        None
                    }
            {
                return Err(mismatch());
            }
            let next = if index + 1 == facts.template.len() {
                ExitTarget::Return
            } else {
                ExitTarget::Continue(index + 1)
            };
            let trap_terminal = step.kind == E::Terminal && step.condition == C::OnTrap;
            let expected_success = if trap_terminal {
                ExitTarget::TrapUnwind
            } else {
                next
            };
            let expected_failure = if trap_terminal {
                ExitTarget::TrapUnwind
            } else if index == 0 && step.cut == Some(K::Fuel) {
                ExitTarget::Continue(1)
            } else if index == 1 && step.kind == E::OpReached {
                ExitTarget::LimitUnwind
            } else if step.kind == E::Cut {
                ExitTarget::LimitUnwind
            } else {
                next
            };
            if step.success_target != expected_success || step.failure_target != expected_failure {
                return Err(mismatch());
            }
            if step.kind == E::Cut {
                let (subject, before, after) = match step.cut.ok_or_else(mismatch)? {
                    K::Fuel => (1, O::CurrentFuel, O::AttemptedFuel),
                    K::CallDepth => (2, O::PriorCallDepth, O::CallDepth),
                    K::ExpressionDepth => (3, O::PriorExpressionDepth, O::ExpressionDepth),
                    K::LogicalStorage => (4, O::CurrentStorage, O::AttemptedStorage),
                };
                if step.subject != O::Constant(subject)
                    || step.payload0 != before
                    || step.payload1 != after
                {
                    return Err(mismatch());
                }
            }
            match step.kind {
                E::SlotWrite => match step.slot_action.ok_or_else(mismatch)? {
                    SlotAction::Reserve | SlotAction::Available => {
                        let slot = step.destination_slot.ok_or_else(mismatch)?;
                        let action = if step.slot_action == Some(SlotAction::Reserve) {
                            1
                        } else {
                            3
                        };
                        if step.source_slot.is_some()
                            || slot >= 16
                            || step.subject != O::Constant(u64::from(slot) | (action << 16))
                        {
                            return Err(mismatch());
                        }
                    }
                    SlotAction::Vacate => {
                        let slot = step.source_slot.ok_or_else(mismatch)?;
                        if step.destination_slot.is_some()
                            || slot >= 16
                            || step.subject != O::Constant(u64::from(slot) | (4 << 16))
                            || step.payload0 != O::Constant(0)
                            || step.payload1 != O::Constant(0)
                        {
                            return Err(mismatch());
                        }
                    }
                    _ => return Err(mismatch()),
                },
                E::SlotTransfer => {
                    let (source, destination) = (
                        step.source_slot.ok_or_else(mismatch)?,
                        step.destination_slot.ok_or_else(mismatch)?,
                    );
                    if source >= 16
                        || destination >= 16
                        || source == destination
                        || step.subject
                            != O::Constant(u64::from(source) | (u64::from(destination) << 16))
                        || step.payload0
                            != O::Pack32(
                                Box::new(O::SlotGeneration(source)),
                                Box::new(O::SlotGeneration(destination)),
                            )
                    {
                        return Err(mismatch());
                    }
                }
                E::RangeTrap => {
                    let slot = step.source_slot.ok_or_else(mismatch)?;
                    if slot >= 16
                        || step.destination_slot.is_some()
                        || step.subject != O::Constant(u64::from(slot))
                        || step.payload0 != O::TrapLow
                        || step.payload1 != O::TrapHigh
                    {
                        return Err(mismatch());
                    }
                }
                E::Terminal => {
                    let primary = if step.condition == C::OnTrap { 3 } else { 2 };
                    if step.source_slot.is_some()
                        || step.destination_slot.is_some()
                        || step.subject != O::Constant(primary)
                        || step.payload0 != O::CurrentFuel
                        || step.payload1 != O::StorageHighWater
                    {
                        return Err(mismatch());
                    }
                }
                _ if step.source_slot.is_some() || step.destination_slot.is_some() => {
                    return Err(mismatch())
                }
                _ => (),
            }
        }
    }
    Ok(())
}

/// Reconcile wide's six named semantic site records with their independently
/// checked interference colors. This is still not a complete lifetime/limit
/// replay or a plan seal.
pub(super) fn wide_slot_site_records(plan: &NativePlanV1<'_>) -> Result<(), ExecutionError> {
    use super::liveness::SiteRole;
    use super::plan::{
        ActivationSource, GenerationRule, LifetimeExit, LifetimeExitKind as K, LifetimePath as P,
        SlotRole as R, SlotValueKind as V,
    };
    wide_template_shapes(plan)?;
    let proof = super::liveness::validate_wide_liveness(plan).map_err(|_| mismatch())?;
    let unique = |function: usize, role: PlanRole| -> Result<usize, ExecutionError> {
        let mut rows = plan
            .operations
            .iter()
            .enumerate()
            .filter(|(_, op)| op.function.0 == function && op.role == role);
        let index = rows.next().map(|(i, _)| i).ok_or_else(mismatch)?;
        if rows.next().is_some() {
            return Err(mismatch());
        }
        Ok(index)
    };
    let root_ret = unique(6, PlanRole::Terminator)?;
    let binary = *plan.operations[root_ret]
        .children
        .first()
        .ok_or_else(mismatch)?;
    let binary_op = plan.operations.get(binary).ok_or_else(mismatch)?;
    if binary_op.children.len() != 2 {
        return Err(mismatch());
    }
    let call = binary_op.children[0];
    let right = binary_op.children[1];
    let seed_ret = unique(5, PlanRole::Terminator)?;
    let formed = *plan.operations[seed_ret]
        .children
        .first()
        .ok_or_else(mismatch)?;
    let expected = [
        (
            root_ret,
            0,
            SiteRole::ReturnDelivery,
            R::ReturnDelivery,
            V::Range,
            2,
            P::Normal,
            root_ret,
            K::RetainedAtTerminal,
        ),
        (
            binary,
            0,
            SiteRole::Expression,
            R::Expression,
            V::Range,
            2,
            P::Normal,
            root_ret,
            K::Vacant,
        ),
        (
            binary,
            1,
            SiteRole::TrapOperand,
            R::TrapOperand,
            V::WideSigned,
            2,
            P::RangeTrap,
            binary,
            K::RetainedAtTerminal,
        ),
        (
            call,
            0,
            SiteRole::CallResult,
            R::CallResult,
            V::Range,
            2,
            P::RangeTrap,
            binary,
            K::Vacant,
        ),
        (
            right,
            0,
            SiteRole::Expression,
            R::Expression,
            V::Range,
            0xffff_fffd,
            P::RangeTrap,
            binary,
            K::Vacant,
        ),
        (
            formed,
            0,
            SiteRole::Expression,
            R::Expression,
            V::Range,
            2,
            P::RangeTrap,
            seed_ret,
            K::Vacant,
        ),
    ];
    let mut checked = 0usize;
    for (operation, within, live_role, role, value_kind, nominal, path, exit, exit_kind) in expected
    {
        let op = plan.operations.get(operation).ok_or_else(mismatch)?;
        let mut matches = proof
            .sites()
            .iter()
            .zip(proof.colors())
            .filter(|(site, _)| {
                site.key.operation as usize == operation
                    && site.key.within_operation == within
                    && site.role == live_role
                    && site.subject as usize == operation
            });
        let color = *matches
            .next()
            .map(|(_, color)| color)
            .ok_or_else(mismatch)?;
        if matches.next().is_some() {
            return Err(mismatch());
        }
        let facts = op.facts.as_ref().ok_or_else(mismatch)?;
        let mut rows = facts.slots.iter().filter(|site| site.role == role);
        let site = rows.next().ok_or_else(mismatch)?;
        if rows.next().is_some()
            || site.operation != operation
            || site.subject as usize != operation
            || site.owner_function != op.function
            || site.value_kind != value_kind
            || site.nominal_type != nominal
            || site.activation != ActivationSource::Current
            || site.generation != GenerationRule::FirstForSemanticIdentity
            || site.color != color
            || site.exits.as_slice()
                != [LifetimeExit {
                    path,
                    operation: exit,
                    kind: exit_kind,
                }]
        {
            return Err(mismatch());
        }
        checked += 1;
    }
    let count = plan
        .operations
        .iter()
        .try_fold(0usize, |n, op| {
            n.checked_add(op.facts.as_ref().map_or(0, |facts| facts.slots.len()))
        })
        .ok_or_else(mismatch)?;
    if checked != 6 || count != checked {
        return Err(mismatch());
    }
    Ok(())
}

/// Bind wide's concrete source/destination operands and scalar payloads to
/// the separately checked semantic sites. Dynamic generations, transitions,
/// cuts, terminal ancestry and retained state still require local replay.
pub(super) fn wide_slot_template_bindings(plan: &NativePlanV1<'_>) -> Result<(), ExecutionError> {
    use super::plan::{
        EventKind as E, EventOperand as O, SlotAction as A, SlotRole as R, Transfer,
    };
    wide_template_encoding(plan)?;
    wide_slot_site_records(plan)?;
    let unique = |function: usize, role: PlanRole| -> Result<usize, ExecutionError> {
        let mut rows = plan
            .operations
            .iter()
            .enumerate()
            .filter(|(_, op)| op.function.0 == function && op.role == role);
        let index = rows.next().map(|(i, _)| i).ok_or_else(mismatch)?;
        if rows.next().is_some() {
            return Err(mismatch());
        }
        Ok(index)
    };
    let ret = unique(6, PlanRole::Terminator)?;
    let binary = *plan.operations[ret].children.first().ok_or_else(mismatch)?;
    let operands = &plan.operations[binary].children;
    if operands.len() != 2 {
        return Err(mismatch());
    }
    let call = operands[0];
    let right = operands[1];
    let seed_ret = unique(5, PlanRole::Terminator)?;
    let formed = *plan.operations[seed_ret]
        .children
        .first()
        .ok_or_else(mismatch)?;
    let color = |operation: usize, role: R| -> Result<u16, ExecutionError> {
        let facts = plan
            .operations
            .get(operation)
            .and_then(|op| op.facts.as_ref())
            .ok_or_else(mismatch)?;
        let mut sites = facts.slots.iter().filter(|site| site.role == role);
        let color = sites.next().map(|site| site.color).ok_or_else(mismatch)?;
        if sites.next().is_some() {
            return Err(mismatch());
        }
        Ok(color)
    };
    let delivery = color(ret, R::ReturnDelivery)?;
    let result = color(binary, R::Expression)?;
    let trap = color(binary, R::TrapOperand)?;
    let left = color(call, R::CallResult)?;
    let right_color = color(right, R::Expression)?;
    let formed_color = color(formed, R::Expression)?;
    let step =
        |operation: usize, index: usize| -> Result<&super::plan::TemplateStep, ExecutionError> {
            plan.operations
                .get(operation)
                .and_then(|op| op.facts.as_ref())
                .and_then(|facts| facts.template.get(index))
                .ok_or_else(mismatch)
        };
    let pair = |a, b| O::Pack32(Box::new(a), Box::new(b));
    let check_reserve = |operation,
                         index,
                         slot,
                         role: u64,
                         subject: usize,
                         nominal: u64|
     -> Result<(), ExecutionError> {
        let value = step(operation, index)?;
        if value.kind != E::SlotWrite
            || value.slot_action != Some(A::Reserve)
            || value.destination_slot != Some(slot)
            || value.payload0
                != O::Pack32_16_16(
                    Box::new(O::NextSlotGeneration(slot)),
                    Box::new(O::Constant(role)),
                    Box::new(O::Constant(1)),
                )
            || value.payload1
                != pair(
                    O::Constant(u64::try_from(subject).map_err(|_| mismatch())?),
                    O::Constant(nominal),
                )
        {
            return Err(mismatch());
        }
        Ok(())
    };
    let check_write = |operation, index, slot, low: O, high: O| -> Result<(), ExecutionError> {
        let value = step(operation, index)?;
        if value.kind != E::SlotWrite
            || value.slot_action != Some(A::Available)
            || value.destination_slot != Some(slot)
            || value.payload0 != low
            || value.payload1 != high
        {
            return Err(mismatch());
        }
        Ok(())
    };
    let check_transfer =
        |operation, index, source, destination, target: O| -> Result<(), ExecutionError> {
            let value = step(operation, index)?;
            if value.kind != E::SlotTransfer
                || value.source_slot != Some(source)
                || value.destination_slot != Some(destination)
                || value.transfer != Some(Transfer::Copy)
                || value.payload1 != pair(target, O::Constant(1))
            {
                return Err(mismatch());
            }
            Ok(())
        };
    let check_vacate = |operation, index, source| -> Result<(), ExecutionError> {
        let value = step(operation, index)?;
        if value.slot_action != Some(A::Vacate) || value.source_slot != Some(source) {
            return Err(mismatch());
        }
        Ok(())
    };
    check_reserve(ret, 5, delivery, 7, ret, 2)?;
    check_transfer(ret, 6, result, delivery, O::ActivationId)?;
    check_vacate(ret, 7, result)?;
    let delivered = step(ret, 9)?;
    if delivered.kind != E::ReturnDeliver
        || delivered.subject != O::Constant(u64::from(delivery))
        || delivered.payload0
            != (O::ValueBits {
                slot: delivery,
                half: 0,
            })
        || delivered.payload1 != O::Constant(0)
    {
        return Err(mismatch());
    }
    check_reserve(seed_ret, 5, left, 6, call, 2)?;
    check_transfer(seed_ret, 6, formed_color, left, O::ParentActivationId)?;
    check_vacate(seed_ret, 7, formed_color)?;
    check_reserve(right, 4, right_color, 3, right, 0xffff_fffd)?;
    check_write(right, 5, right_color, O::Constant(1), O::Constant(0))?;
    check_reserve(formed, 4, formed_color, 3, formed, 2)?;
    check_write(
        formed,
        5,
        formed_color,
        O::Constant(i64::MIN as u64),
        O::Constant(0),
    )?;
    check_reserve(binary, 7, trap, 8, binary, 2)?;
    check_write(binary, 8, trap, O::TrapLow, O::TrapHigh)?;
    check_vacate(binary, 9, right_color)?;
    check_vacate(binary, 10, left)?;
    if step(binary, 11)?.source_slot != Some(trap) {
        return Err(mismatch());
    }
    check_vacate(binary, 14, right_color)?;
    check_vacate(binary, 15, left)?;
    check_reserve(binary, 17, result, 3, binary, 2)?;
    check_write(binary, 18, result, O::ComputedLow, O::Constant(0))?;
    Ok(())
}

/// Bind the eight wide operation facts and successful completion identities
/// to the source-derived parent/child relationships and checked slot sites.
/// Dynamic occurrence selection and all limit paths are still independent
/// replay obligations; this is not a seal.
pub(super) fn wide_operation_fact_bindings(plan: &NativePlanV1<'_>) -> Result<(), ExecutionError> {
    use super::plan::{
        Completion, CompletionDisposition as D, CompletionTarget as T, EventKind as E,
        EventOperand as O, Responsibility, SlotRole as R,
    };
    wide_slot_template_bindings(plan)?;
    let unique = |function: usize, role: PlanRole| -> Result<usize, ExecutionError> {
        let mut rows = plan
            .operations
            .iter()
            .enumerate()
            .filter(|(_, op)| op.function.0 == function && op.role == role);
        let index = rows.next().map(|(i, _)| i).ok_or_else(mismatch)?;
        if rows.next().is_some() {
            return Err(mismatch());
        }
        Ok(index)
    };
    let entry = unique(6, PlanRole::Entry)?;
    let ret = unique(6, PlanRole::Terminator)?;
    let seed_entry = unique(5, PlanRole::Entry)?;
    let seed_ret = unique(5, PlanRole::Terminator)?;
    let binary = *plan.operations[ret].children.first().ok_or_else(mismatch)?;
    let operands = &plan.operations[binary].children;
    if operands.len() != 2 {
        return Err(mismatch());
    }
    let call = operands[0];
    let right = operands[1];
    let formed = *plan.operations[seed_ret]
        .children
        .first()
        .ok_or_else(mismatch)?;
    let color = |operation: usize, role: R| -> Result<u16, ExecutionError> {
        let mut sites = plan
            .operations
            .get(operation)
            .and_then(|op| op.facts.as_ref())
            .ok_or_else(mismatch)?
            .slots
            .iter()
            .filter(|site| site.role == role);
        let color = sites.next().map(|site| site.color).ok_or_else(mismatch)?;
        if sites.next().is_some() {
            return Err(mismatch());
        }
        Ok(color)
    };
    let delivery = color(ret, R::ReturnDelivery)?;
    let result = color(binary, R::Expression)?;
    let left = color(call, R::CallResult)?;
    let right_color = color(right, R::Expression)?;
    let formed_color = color(formed, R::Expression)?;
    let resume = |parent: usize| -> Result<T, ExecutionError> {
        Ok(T::ResumeParent {
            parent_operation: u32::try_from(parent).map_err(|_| mismatch())?,
        })
    };
    let expected = [
        (
            entry,
            0,
            None,
            Completion {
                disposition: D::Terminal,
                result_slot: None,
                target: T::NoSuccessor,
            },
        ),
        (
            ret,
            0,
            Some(entry),
            Completion {
                disposition: D::Value,
                result_slot: Some(delivery),
                target: resume(entry)?,
            },
        ),
        (
            binary,
            1,
            Some(ret),
            Completion {
                disposition: D::Value,
                result_slot: Some(result),
                target: resume(ret)?,
            },
        ),
        (
            call,
            2,
            Some(binary),
            Completion {
                disposition: D::Value,
                result_slot: Some(left),
                target: resume(binary)?,
            },
        ),
        (
            right,
            2,
            Some(binary),
            Completion {
                disposition: D::Value,
                result_slot: Some(right_color),
                target: resume(binary)?,
            },
        ),
        (
            seed_entry,
            0,
            Some(call),
            Completion {
                disposition: D::Value,
                result_slot: Some(left),
                target: resume(call)?,
            },
        ),
        (
            seed_ret,
            0,
            Some(seed_entry),
            Completion {
                disposition: D::Value,
                result_slot: Some(left),
                target: resume(seed_entry)?,
            },
        ),
        (
            formed,
            1,
            Some(seed_ret),
            Completion {
                disposition: D::Value,
                result_slot: Some(formed_color),
                target: resume(seed_ret)?,
            },
        ),
    ];
    if plan.operations.len() != expected.len() {
        return Err(mismatch());
    }
    for (operation, depth, continuation, completion) in expected {
        let facts = plan
            .operations
            .get(operation)
            .and_then(|op| op.facts.as_ref())
            .ok_or_else(mismatch)?;
        if facts.fuel_charge != 1
            || facts.structural_depth != depth
            || facts.continuation != continuation
            || facts.responsibility != Responsibility::Generated
        {
            return Err(mismatch());
        }
        let mut completions = facts
            .template
            .iter()
            .filter(|step| step.kind == E::OpComplete);
        let found = completions.next().ok_or_else(mismatch)?;
        if completions.next().is_some() || found.completion != Some(completion) {
            return Err(mismatch());
        }
    }
    let pair = |a, b| O::Pack32(Box::new(a), Box::new(b));
    let step =
        |operation: usize, index: usize| -> Result<&super::plan::TemplateStep, ExecutionError> {
            plan.operations
                .get(operation)
                .and_then(|op| op.facts.as_ref())
                .and_then(|facts| facts.template.get(index))
                .ok_or_else(mismatch)
        };
    let entered = step(seed_entry, 4)?;
    if entered.kind != E::ActivationEnter
        || entered.subject != O::ActivationId
        || entered.payload0 != pair(O::Constant(5), O::Constant(call as u64))
        || entered.payload1
            != O::Pack32_16_16(
                Box::new(O::Constant(call as u64)),
                Box::new(O::Constant(0)),
                Box::new(O::Constant(u64::from(left))),
            )
    {
        return Err(mismatch());
    }
    for (operation, index, continuation, slot, disposition) in [
        (ret, 8, u32::MAX, delivery, 1u64),
        (
            seed_ret,
            8,
            u32::try_from(call).map_err(|_| mismatch())?,
            left,
            1u64,
        ),
        (
            binary,
            12,
            u32::try_from(ret).map_err(|_| mismatch())?,
            u16::MAX,
            2u64,
        ),
    ] {
        let leave = step(operation, index)?;
        let destination = if slot == u16::MAX {
            u64::from(u32::MAX)
        } else {
            u64::from(slot)
        };
        if leave.kind != E::ActivationLeave
            || leave.subject != O::ActivationId
            || leave.payload0
                != pair(
                    O::Constant(operation as u64),
                    O::Constant(u64::from(continuation)),
                )
            || leave.payload1 != pair(O::Constant(destination), O::Constant(disposition))
        {
            return Err(mismatch());
        }
    }
    Ok(())
}

/// Validate every wide-root failure suffix against the original eight-work
/// parent structure, including pre-entry stops and exact live-frame leaves.
pub(super) fn wide_all_limit_suffixes(plan: &NativePlanV1<'_>) -> Result<(), ExecutionError> {
    wide_template_shapes(plan)?;
    let unique = |function: usize, role: PlanRole| -> Result<usize, ExecutionError> {
        let mut rows = plan
            .operations
            .iter()
            .enumerate()
            .filter(|(_, op)| op.function.0 == function && op.role == role);
        let index = rows.next().map(|(i, _)| i).ok_or_else(mismatch)?;
        if rows.next().is_some() {
            return Err(mismatch());
        }
        Ok(index)
    };
    let entry = unique(6, PlanRole::Entry)?;
    let ret = unique(6, PlanRole::Terminator)?;
    let seed_entry = unique(5, PlanRole::Entry)?;
    let seed_ret = unique(5, PlanRole::Terminator)?;
    let binary = *plan.operations[ret].children.first().ok_or_else(mismatch)?;
    let call = *plan
        .operations
        .get(binary)
        .and_then(|op| op.children.first())
        .ok_or_else(mismatch)?;
    let rhs = *plan
        .operations
        .get(binary)
        .and_then(|op| op.children.get(1))
        .ok_or_else(mismatch)?;
    let seed_value = *plan.operations[seed_ret]
        .children
        .first()
        .ok_or_else(mismatch)?;
    if !matches!(plan.operations.get(call).and_then(|op| op.expression.as_ref()).map(|e| &e.kind),
        Some(ExprKind::Call { function, arguments }) if function.0 == 5 && arguments.is_empty())
    {
        return Err(mismatch());
    }
    let mut parents = [None; 64];
    let mut used = [false; 64];
    *used.get_mut(entry).ok_or_else(mismatch)? = true;
    for (child, parent) in [
        (ret, entry),
        (binary, ret),
        (call, binary),
        (rhs, binary),
        (seed_entry, call),
        (seed_ret, seed_entry),
        (seed_value, seed_ret),
    ] {
        let mark = used.get_mut(child).ok_or_else(mismatch)?;
        if *mark || parent >= plan.operations.len() {
            return Err(mismatch());
        }
        *mark = true;
        parents[child] = Some(parent);
    }
    if used.iter().filter(|used| **used).count() != plan.operations.len() {
        return Err(mismatch());
    }
    check_two_frame_suffixes(plan, entry, seed_entry, FunctionId(5), &parents)
}

/// Independently check short's failure suffix table against original MIR.
/// Actual first failure, live activation custody and carrier require replay.
pub(super) fn short_all_limit_suffixes(plan: &NativePlanV1<'_>) -> Result<(), ExecutionError> {
    use crate::hir::ExprKind;
    short_template_shapes(plan)?;
    let work = super::events::short_work_relationships(plan).ok_or_else(mismatch)?;
    let [entry, ret, and, lhs] = work.map(|item| item.operation);
    let equality = *plan.operations[and].children.get(1).ok_or_else(mismatch)?;
    let call = *plan.operations[equality]
        .children
        .first()
        .ok_or_else(mismatch)?;
    let zero = *plan.operations[equality]
        .children
        .get(1)
        .ok_or_else(mismatch)?;
    let arg = *plan.operations[call]
        .children
        .first()
        .ok_or_else(mismatch)?;
    let Some(ExprKind::Call { function, .. }) =
        plan.operations[call].expression.as_ref().map(|e| &e.kind)
    else {
        return Err(mismatch());
    };
    let mut entries = plan
        .operations
        .iter()
        .enumerate()
        .filter(|(_, op)| op.function == *function && op.role == PlanRole::Entry);
    let step_entry = entries.next().map(|(i, _)| i).ok_or_else(mismatch)?;
    if entries.next().is_some() {
        return Err(mismatch());
    }
    let mut returns = plan
        .operations
        .iter()
        .enumerate()
        .filter(|(_, op)| op.function == *function && op.role == PlanRole::Terminator);
    let step_ret = returns.next().map(|(i, _)| i).ok_or_else(mismatch)?;
    if returns.next().is_some() {
        return Err(mismatch());
    }
    let binary = *plan.operations[step_ret]
        .children
        .first()
        .ok_or_else(mismatch)?;
    let parameter = *plan.operations[binary]
        .children
        .first()
        .ok_or_else(mismatch)?;
    let raw = *plan.operations[binary]
        .children
        .get(1)
        .ok_or_else(mismatch)?;
    let links = [
        (ret, entry),
        (and, ret),
        (lhs, and),
        (equality, and),
        (call, equality),
        (zero, equality),
        (arg, call),
        (step_entry, call),
        (step_ret, step_entry),
        (binary, step_ret),
        (parameter, binary),
        (raw, binary),
    ];
    let mut parents = [None; 64];
    let mut used = [false; 64];
    *used.get_mut(entry).ok_or_else(mismatch)? = true;
    for (child, parent) in links {
        let mark = used.get_mut(child).ok_or_else(mismatch)?;
        if *mark || parent >= plan.operations.len() {
            return Err(mismatch());
        }
        *mark = true;
        parents[child] = Some(parent);
    }
    if used.iter().filter(|used| **used).count() != plan.operations.len() {
        return Err(mismatch());
    }
    check_two_frame_suffixes(plan, entry, step_entry, *function, &parents)
}

/// Check a two-frame suffix table against an independently derived parent map.
/// This is static proposal validation, not proof that a frame was actually live.
fn check_two_frame_suffixes(
    plan: &NativePlanV1<'_>,
    entry: usize,
    step_entry: usize,
    function: FunctionId,
    parents: &[Option<usize>; 64],
) -> Result<(), ExecutionError> {
    use super::plan::{
        CutKind as K, EventCondition as C, EventKind as E, EventOperand as O, ExitTarget,
    };
    let mut suffixes = plan.limit_suffixes.iter();
    let pack_is = |operand: &O, low: &O, high: &O| match operand {
        O::Pack32(a, b) => a.as_ref() == low && b.as_ref() == high,
        _ => false,
    };
    for (operation, op) in plan.operations.iter().enumerate() {
        let facts = op.facts.as_ref().ok_or_else(mismatch)?;
        let enter = if op.role == PlanRole::Entry {
            let mut positions = facts
                .template
                .iter()
                .enumerate()
                .filter(|(_, step)| step.kind == E::ActivationEnter);
            let first = positions.next().map(|(i, _)| i).ok_or_else(mismatch)?;
            if positions.next().is_some() {
                return Err(mismatch());
            }
            Some(first)
        } else {
            None
        };
        for (site, cut_step) in facts
            .template
            .iter()
            .enumerate()
            .filter(|(_, step)| step.kind == E::Cut)
        {
            let suffix = suffixes.next().ok_or_else(mismatch)?;
            let cut = cut_step.cut.ok_or_else(mismatch)?;
            let (tag, primary, before, after) = match cut {
                K::Fuel => (1u64, 4u32, O::CurrentFuel, O::AttemptedFuel),
                K::CallDepth => (2, 5, O::PriorCallDepth, O::CallDepth),
                K::ExpressionDepth => (3, 6, O::PriorExpressionDepth, O::ExpressionDepth),
                K::LogicalStorage => (4, 7, O::CurrentStorage, O::AttemptedStorage),
            };
            let mut preceding = 0usize;
            let mut optional = false;
            for prior in &facts.template[..site] {
                if prior.kind == E::Cut && prior.cut == Some(K::LogicalStorage) {
                    preceding = preceding.checked_add(1).ok_or_else(mismatch)?;
                    optional |= prior.condition == C::OnGrowth;
                }
            }
            let ordinal = if cut == K::LogicalStorage && !optional {
                Some(u16::try_from(preceding).map_err(|_| mismatch())?)
            } else {
                None
            };
            if suffix.operation != operation
                || suffix.cut != cut
                || suffix.cut_template_index != site
                || suffix.storage_ordinal != ordinal
                || suffix.primary != primary
            {
                return Err(mismatch());
            }
            let before_enter = enter.is_some_and(|position| site < position);
            let in_root = op.function == plan.root;
            let in_step = op.function == function;
            if !in_root && !in_step {
                return Err(mismatch());
            }
            let root_live = !(operation == entry && before_enter);
            let step_live = in_step && !(operation == step_entry && before_enter);
            let expected_len =
                2 + (if root_live { 1 } else { 0 }) + (if step_live { 1 } else { 0 });
            if suffix.steps.len() != expected_len {
                return Err(mismatch());
            }
            let stop = &suffix.steps[0];
            let stopped_activation = if operation == entry && before_enter {
                O::Constant(0)
            } else if operation == step_entry && before_enter {
                O::ParentActivationId
            } else {
                O::ActivationId
            };
            if stop.kind != E::LimitStop
                || stop.cut != Some(cut)
                || stop.subject != O::Constant(tag)
                || stop.activation != stopped_activation
                || stop.payload0 != before
                || stop.payload1 != after
            {
                return Err(mismatch());
            }
            let ancestor = |owner: FunctionId| -> Result<u32, ExecutionError> {
                let mut cursor = parents[operation];
                for _ in 0..plan.operations.len() {
                    let Some(index) = cursor else {
                        return Ok(u32::MAX);
                    };
                    if plan.operations[index].function == owner {
                        return u32::try_from(index).map_err(|_| mismatch());
                    }
                    cursor = parents[index];
                }
                Err(mismatch())
            };
            let mut next = 1usize;
            if step_live {
                let leave = &suffix.steps[next];
                next += 1;
                if leave.kind != E::ActivationLeave
                    || leave.subject != O::ActivationId
                    || leave.activation != O::ParentActivationId
                    || !pack_is(
                        &leave.payload0,
                        &O::Constant(operation as u64),
                        &O::Constant(u64::from(ancestor(function)?)),
                    )
                    || !pack_is(
                        &leave.payload1,
                        &O::Constant(u64::from(u32::MAX)),
                        &O::Constant(3),
                    )
                {
                    return Err(mismatch());
                }
            }
            if root_live {
                let leave = &suffix.steps[next];
                next += 1;
                let activation = if in_step {
                    O::ParentActivationId
                } else {
                    O::ActivationId
                };
                if leave.kind != E::ActivationLeave
                    || leave.subject != activation
                    || leave.activation != O::Constant(0)
                    || !pack_is(
                        &leave.payload0,
                        &O::Constant(operation as u64),
                        &O::Constant(u64::from(ancestor(plan.root)?)),
                    )
                    || !pack_is(
                        &leave.payload1,
                        &O::Constant(u64::from(u32::MAX)),
                        &O::Constant(3),
                    )
                {
                    return Err(mismatch());
                }
            }
            let terminal = &suffix.steps[next];
            if terminal.kind != E::Terminal
                || terminal.subject != O::Constant(u64::from(primary))
                || terminal.activation != stopped_activation
                || terminal.payload0 != O::CurrentFuel
                || terminal.payload1 != O::StorageHighWater
            {
                return Err(mismatch());
            }
            for (index, step) in suffix.steps.iter().enumerate() {
                let success = if index + 1 < suffix.steps.len() {
                    ExitTarget::Continue(index + 1)
                } else {
                    ExitTarget::LimitUnwind
                };
                if step.condition != C::OnFailure
                    || step.success_target != success
                    || step.failure_target != ExitTarget::LimitUnwind
                    || step.child.is_some()
                    || step.suspension_reason.is_some()
                    || step.completion.is_some()
                    || step.source_slot.is_some()
                    || step.destination_slot.is_some()
                    || step.transfer.is_some()
                    || step.slot_action.is_some()
                    || step.mask_before != 0
                    || step.mask_after != 0
                    || step.growth_component.is_some()
                    || step.detail != 0
                    || (index != 0 && step.cut.is_some())
                {
                    return Err(mismatch());
                }
            }
        }
    }
    if suffixes.next().is_some() {
        return Err(mismatch());
    }
    Ok(())
}

/// Independently check the proposed *invalid* short-RHS control's geometry.
/// Reaching this RHS must still be rejected by the short-circuit guard. These
/// derived control inputs are not nominal language behavior or an authority
/// to execute a product, and no interpreter trace is used as expectation.
pub(super) fn short_forced_rhs_geometry(
    plan: &NativePlanV1<'_>,
    book: &super::geometry::GeometryBook,
) -> Result<(), ExecutionError> {
    use super::plan::{GeometryVector as V, Publication as P};
    use crate::hir::BinaryOp;
    structural(plan)?;
    let contract = super::admit::admit(plan.fixture, plan.root)?;
    if plan.root.0 != 4
        || contract.schedule().machine[..6] != [88, 136, 48, 64, 56, 24]
        || book.current() != 1288
        || book.maximum_attempted() != 1288
        || book.rows().len() != 13
    {
        return Err(mismatch());
    }
    let entry = plan
        .operations
        .iter()
        .position(|op| op.function == plan.root && op.role == PlanRole::Entry)
        .ok_or_else(mismatch)?;
    let function = plan.executable.function(plan.root)?;
    let (_, root_block) = function
        .blocks()
        .find(|(id, _)| *id == function.entry())
        .ok_or_else(mismatch)?;
    let Terminator::Return { value } = root_block.terminator() else {
        return Err(mismatch());
    };
    let ExprKind::Binary {
        op: BinaryOp::And,
        left,
        right,
    } = &value.kind
    else {
        return Err(mismatch());
    };
    if !matches!(&left.kind, ExprKind::BoolLiteral(false)) {
        return Err(mismatch());
    }
    let ExprKind::Binary {
        op: BinaryOp::Equal,
        left: call_expr,
        ..
    } = &right.kind
    else {
        return Err(mismatch());
    };
    let ExprKind::Call {
        function: callee,
        arguments,
    } = &call_expr.kind
    else {
        return Err(mismatch());
    };
    if callee.0 != 1
        || arguments.len() != 1
        || !matches!(&arguments[0].kind, ExprKind::FormedRangeLiteral(999))
    {
        return Err(mismatch());
    }
    let find = |function: FunctionId,
                role: PlanRole,
                span: crate::lexer::Span|
     -> Result<usize, ExecutionError> {
        let mut matches = plan
            .operations
            .iter()
            .enumerate()
            .filter(|(_, op)| op.function == function && op.role == role && op.origin == span);
        let first = matches
            .next()
            .map(|(index, _)| index)
            .ok_or_else(mismatch)?;
        if matches.next().is_some() {
            return Err(mismatch());
        }
        Ok(first)
    };
    let ret = find(
        plan.root,
        PlanRole::Terminator,
        plan.executable.origin(plan.root, function.entry())?.span,
    )?;
    let and = find(plan.root, PlanRole::Expression, value.span)?;
    let lhs = find(plan.root, PlanRole::Expression, left.span)?;
    let equality = find(plan.root, PlanRole::Expression, right.span)?;
    let call = find(plan.root, PlanRole::Expression, call_expr.span)?;
    let arg = find(plan.root, PlanRole::Expression, arguments[0].span)?;
    let callee_fn = plan.executable.function(*callee)?;
    let step_entry = find(
        *callee,
        PlanRole::Entry,
        plan.executable.program.function(*callee).span(),
    )?;
    let (_, step_block) = callee_fn
        .blocks()
        .find(|(id, _)| *id == callee_fn.entry())
        .ok_or_else(mismatch)?;
    let Terminator::Return { value: step_value } = step_block.terminator() else {
        return Err(mismatch());
    };
    let ExprKind::Binary {
        op: BinaryOp::Subtract,
        left: parameter,
        right: raw,
    } = &step_value.kind
    else {
        return Err(mismatch());
    };
    let mathematical = i128::from(999_i64) - i128::from(-3_i64);
    let range = plan.executable.program.ranges.get(0).ok_or_else(mismatch)?;
    if !matches!(&parameter.kind, ExprKind::Parameter(id) if id.0 == 0)
        || !matches!(&raw.kind, ExprKind::IntegerLiteral(-3))
        || mathematical != 1002
        || (mathematical >= i128::from(range.min) && mathematical <= i128::from(range.max))
    {
        return Err(mismatch());
    }
    let binary = find(*callee, PlanRole::Expression, step_value.span)?;
    let parameter = find(*callee, PlanRole::Expression, parameter.span)?;
    let raw = find(*callee, PlanRole::Expression, raw.span)?;
    // Independent scalar capacity model: (owner, ordinal, publication, before
    // storage, prospective, live frames/tasks/values, component vectors).
    let expected = [
        (
            entry,
            0,
            P::Frame,
            0,
            88,
            0,
            0,
            0,
            V::Frames,
            0,
            0,
            0,
            1,
            None,
        ),
        (
            entry,
            1,
            P::Task,
            88,
            224,
            1,
            0,
            0,
            V::Tasks,
            0,
            0,
            0,
            1,
            None,
        ),
        (
            ret,
            0,
            P::Task,
            224,
            360,
            1,
            1,
            0,
            V::Tasks,
            0,
            1,
            1,
            2,
            None,
        ),
        (
            and,
            0,
            P::Task,
            360,
            496,
            1,
            2,
            0,
            V::Tasks,
            0,
            2,
            2,
            3,
            None,
        ),
        (
            lhs,
            0,
            P::Value,
            496,
            544,
            1,
            2,
            0,
            V::Values,
            0,
            0,
            0,
            1,
            None,
        ),
        (
            equality,
            0,
            P::Task,
            544,
            680,
            1,
            3,
            0,
            V::Tasks,
            0,
            3,
            3,
            4,
            None,
        ),
        (
            call,
            0,
            P::Task,
            680,
            816,
            1,
            4,
            0,
            V::Tasks,
            0,
            4,
            4,
            5,
            None,
        ),
        (
            arg,
            0,
            P::Value,
            816,
            816,
            1,
            4,
            0,
            V::Values,
            0,
            0,
            1,
            1,
            None,
        ),
        (
            step_entry,
            0,
            P::Frame,
            816,
            968,
            1,
            3,
            1,
            V::Frames,
            0,
            1,
            1,
            2,
            Some((V::FrameSlots, 2, 0, 0, 1)),
        ),
        (
            binary,
            0,
            P::Task,
            968,
            1104,
            2,
            5,
            0,
            V::Tasks,
            0,
            5,
            5,
            6,
            None,
        ),
        (
            binary,
            1,
            P::Task,
            1104,
            1240,
            2,
            6,
            0,
            V::Tasks,
            0,
            6,
            6,
            7,
            None,
        ),
        (
            parameter,
            0,
            P::Value,
            1240,
            1240,
            2,
            6,
            0,
            V::Values,
            0,
            0,
            1,
            1,
            None,
        ),
        (
            raw,
            0,
            P::Value,
            1240,
            1288,
            2,
            5,
            1,
            V::Values,
            0,
            1,
            1,
            2,
            None,
        ),
    ];
    for (
        cut,
        &(
            operation,
            ordinal,
            publication,
            current,
            prospective,
            frames,
            tasks,
            values,
            vector,
            instance,
            length,
            before,
            after,
            extra,
        ),
    ) in book.rows().iter().zip(expected.iter())
    {
        if cut.operation != operation
            || cut.occurrence != 1
            || cut.cut_ordinal != ordinal
            || cut.publication != publication
            || cut.current_bytes != current
            || cut.prospective_bytes != prospective
            || cut.live_frames_before != frames
            || cut.live_tasks_before != tasks
            || cut.live_values_before != values
            || cut.limit != 1288
            || !cut.succeeded
            || !cut.retained
            || cut.components.len() != (if extra.is_some() { 2 } else { 1 })
        {
            return Err(mismatch());
        }
        let check = |component: &super::plan::ReserveComponent,
                     vector: V,
                     instance: u32,
                     length: u32,
                     before: u32,
                     after: u32|
         -> bool {
            let unit = match vector {
                V::Frames => 88,
                V::Tasks => 136,
                V::Values => 48,
                V::FrameSlots => 64,
                _ => 0,
            };
            component.vector == vector
                && component.instance == instance
                && component.unit_bytes == unit
                && component.before.length == length
                && component.before.capacity == before
                && component.after.length == length
                && component.after.capacity == after
                && component.grows == (after > before)
        };
        if !check(&cut.components[0], vector, instance, length, before, after) {
            return Err(mismatch());
        }
        if let Some((vector, instance, length, before, after)) = extra {
            if !check(&cut.components[1], vector, instance, length, before, after) {
                return Err(mismatch());
            }
        }
    }
    Ok(())
}

/// Necessary FA2-R1 slot-pairing check against this plan's own approved MIR.
/// It is deliberately not a plan seal: exact occurrence, liveness, event,
/// association and geometry checks must independently succeed as well.
pub(super) fn scalar_pairings(plan: &NativePlanV1<'_>) -> Result<(), ExecutionError> {
    use super::plan::{SlotRole, SlotValueKind};
    use crate::{ast::BinaryOp, hir::ExprType};

    if plan.operations.len() > 64 {
        return Err(mismatch());
    }
    for operation in &plan.operations {
        let facts = operation.facts.as_ref().ok_or_else(mismatch)?;
        for slot in &facts.slots {
            let producer = plan.operations.get(slot.operation).ok_or_else(mismatch)?;
            if slot.color >= 16 {
                return Err(mismatch());
            }
            match slot.value_kind {
                SlotValueKind::Bool if slot.nominal_type == 0xffff_fffe => (),
                SlotValueKind::Range
                    if slot.nominal_type <= 2 || slot.nominal_type == 0xffff_fffd =>
                {
                    ()
                }
                SlotValueKind::State if slot.nominal_type == 0x8000_0000 => (),
                SlotValueKind::WideSigned if slot.nominal_type <= 2 => (),
                _ => return Err(mismatch()),
            }
            if matches!(
                slot.role,
                SlotRole::Expression
                    | SlotRole::ControlValue
                    | SlotRole::CallArgument
                    | SlotRole::CallResult
            ) {
                let expression = producer.expression.as_ref().ok_or_else(mismatch)?;
                let pairing = match expression.ty {
                    ExprType::Bool => (SlotValueKind::Bool, 0xffff_fffe),
                    ExprType::IntegerLiteral
                        if slot.role == SlotRole::Expression
                            && matches!(&expression.kind, ExprKind::IntegerLiteral(_)) =>
                    {
                        (SlotValueKind::Range, 0xffff_fffd)
                    }
                    ExprType::Range(range) if range.0 < 3 => (
                        SlotValueKind::Range,
                        u32::try_from(range.0).map_err(|_| mismatch())?,
                    ),
                    ExprType::Record(record) if record.0 == 0 => {
                        (SlotValueKind::State, 0x8000_0000)
                    }
                    _ => return Err(mismatch()),
                };
                if (slot.value_kind, slot.nominal_type) != pairing
                    || slot.owner_function != producer.function
                    || usize::try_from(slot.subject).ok() != Some(slot.operation)
                    || (slot.role == SlotRole::ControlValue && expression.ty != ExprType::Bool)
                    || (slot.role == SlotRole::CallResult
                        && !matches!(&expression.kind, ExprKind::Call { .. }))
                {
                    return Err(mismatch());
                }
            }
            if slot.nominal_type == 0xffff_fffd {
                let expression = producer.expression.as_ref().ok_or_else(mismatch)?;
                if slot.value_kind != SlotValueKind::Range
                    || slot.role != SlotRole::Expression
                    || slot.owner_function != producer.function
                    || usize::try_from(slot.subject).ok() != Some(slot.operation)
                    || expression.ty != ExprType::IntegerLiteral
                    || !matches!(&expression.kind, ExprKind::IntegerLiteral(_))
                {
                    return Err(mismatch());
                }
            }
            if slot.value_kind == SlotValueKind::WideSigned || slot.role == SlotRole::TrapOperand {
                let expression = producer.expression.as_ref().ok_or_else(mismatch)?;
                let ExprType::Range(range) = expression.ty else {
                    return Err(mismatch());
                };
                if slot.value_kind != SlotValueKind::WideSigned
                    || slot.role != SlotRole::TrapOperand
                    || slot.owner_function != producer.function
                    || usize::try_from(slot.subject).ok() != Some(slot.operation)
                    || u32::try_from(range.0).ok() != Some(slot.nominal_type)
                    || !matches!(
                        &expression.kind,
                        ExprKind::Binary {
                            op: BinaryOp::Subtract,
                            ..
                        }
                    )
                {
                    return Err(mismatch());
                }
            }
        }
    }
    Ok(())
}

/// Independently bind every proposed transient slot site to the original-MIR
/// operation that owns its facts. This closes this one static correspondence
/// boundary only; canonical coloring, complete slot inventory and lifecycle,
/// runtime evidence, and a shared validation account remain separate.
pub(super) fn transient_slot_owner_bindings(plan: &NativePlanV1<'_>) -> Result<(), ExecutionError> {
    use super::plan::SlotRole;
    use crate::{ast::BinaryOp, hir::ExprKind};
    structural(plan)?;
    if plan.operations.len() > 64 {
        return Err(mismatch());
    }
    for (index, operation) in plan.operations.iter().enumerate() {
        let facts = operation.facts.as_ref().ok_or_else(mismatch)?;
        if facts.slots.len() > super::carrier::EVENT_CAPACITY {
            return Err(mismatch());
        }
        for slot in &facts.slots {
            if slot.operation != index || slot.owner_function != operation.function {
                return Err(mismatch());
            }
            if matches!(slot.role, SlotRole::Parameter | SlotRole::Local) {
                continue;
            }
            if usize::try_from(slot.subject).ok() != Some(index) {
                return Err(mismatch());
            }
            let expression = operation.expression.as_ref();
            match slot.role {
                SlotRole::Expression | SlotRole::ControlValue | SlotRole::CallArgument => {
                    if operation.role != PlanRole::Expression || expression.is_none() {
                        return Err(mismatch());
                    }
                }
                SlotRole::CallResult => {
                    if operation.role != PlanRole::Expression
                        || !matches!(expression.map(|e| &e.kind), Some(ExprKind::Call { .. }))
                    {
                        return Err(mismatch());
                    }
                }
                SlotRole::RecordBuild => {
                    if operation.role != PlanRole::Expression
                        || !matches!(
                            expression.map(|e| &e.kind),
                            Some(ExprKind::RecordConstruct { .. })
                        )
                    {
                        return Err(mismatch());
                    }
                }
                SlotRole::TrapOperand => {
                    if operation.role != PlanRole::Expression
                        || !matches!(
                            expression.map(|e| &e.kind),
                            Some(ExprKind::Binary {
                                op: BinaryOp::Subtract,
                                ..
                            })
                        )
                    {
                        return Err(mismatch());
                    }
                }
                SlotRole::ReturnDelivery => {
                    if operation.role != PlanRole::Terminator || operation.function != plan.root {
                        return Err(mismatch());
                    }
                    let function = plan.executable.function(operation.function)?;
                    let (_, block) = function
                        .blocks()
                        .find(|(id, _)| *id == operation.block)
                        .ok_or_else(mismatch)?;
                    if !matches!(block.terminator(), Terminator::Return { .. }) {
                        return Err(mismatch());
                    }
                }
                SlotRole::Parameter | SlotRole::Local => return Err(mismatch()),
            }
        }
    }
    Ok(())
}

/// Bounds packed event operands before emission. This is only a necessary
/// structural condition: it does not prove that an operand or event belongs to
/// the approved original-MIR occurrence or has the correct runtime value.
pub(super) fn event_operand_bound(
    value: &super::plan::EventOperand,
    depth: usize,
) -> Result<u64, ExecutionError> {
    use super::plan::EventOperand::*;
    if depth > 4 {
        return Err(mismatch());
    }
    match value {
        Constant(value) => Ok(*value),
        WorkId
        | ChildWorkId
        | ParentWorkId
        | NextWorkId
        | ContinuationOperation
        | ProducerOperation
        | NextOperation
        | ActivationId
        | ParentActivationId
        | SelectedEdge
        | SelectedBlock => Ok(u64::from(u32::MAX)),
        SlotGeneration(slot) | NextSlotGeneration(slot) if *slot < 16 => Ok(u64::from(u32::MAX)),
        SlotGeneration(_) | NextSlotGeneration(_) => Err(mismatch()),
        ExpressionDepth | CallDepth | PriorExpressionDepth | PriorCallDepth | LoopIteration => {
            Ok(u64::from(u16::MAX))
        }
        CurrentFuel | AttemptedFuel | CurrentStorage | AttemptedStorage | StorageHighWater
        | ComputedLow | TrapLow | TrapHigh => Ok(u64::MAX),
        ValueBits { slot, half } if *slot < 16 && *half < 2 => Ok(u64::MAX),
        ValueBits { .. } => Err(mismatch()),
        Pack16(low, high) => {
            if event_operand_bound(low, depth + 1)? > u64::from(u16::MAX)
                || event_operand_bound(high, depth + 1)? > u64::from(u16::MAX)
            {
                return Err(mismatch());
            }
            Ok(u64::from(u32::MAX))
        }
        Pack32(low, high) => {
            if event_operand_bound(low, depth + 1)? > u64::from(u32::MAX)
                || event_operand_bound(high, depth + 1)? > u64::from(u32::MAX)
            {
                return Err(mismatch());
            }
            Ok(u64::MAX)
        }
        Pack32_16_16(low, middle, high) => {
            if event_operand_bound(low, depth + 1)? > u64::from(u32::MAX)
                || event_operand_bound(middle, depth + 1)? > u64::from(u16::MAX)
                || event_operand_bound(high, depth + 1)? > u64::from(u16::MAX)
            {
                return Err(mismatch());
            }
            Ok(u64::MAX)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{admit, fixture::Fixture, plan};
    use super::*;

    #[test]
    fn original_compute_branches_reject_redirected_operand_edges_and_successors() {
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("compute").unwrap();
        let retained = admit::admit(&fixture, root).unwrap();
        let candidate = plan::lower(&fixture, &retained).unwrap();
        let branches = super::super::compute_plan::branch_operation_proposals(&candidate).unwrap();
        assert!(structural_approval(&candidate, &retained, root).is_ok());
        assert!(relationships(&candidate).is_ok());
        assert!(edges(&candidate).is_ok());
        assert!(
            compute_branch_proposals_from_original(&candidate, &retained, root, &branches).is_ok()
        );
        for field in 0..9 {
            let mut changed = branches;
            match field {
                0 => changed[0].operation = branches[0].condition,
                1 => changed[0].condition = branches[0].operation,
                2 => changed[0].operand.operand_ordinal = 1,
                3 => changed[0].if_true.id ^= 1,
                4 => changed[0].if_false.id ^= 1,
                5 => changed[0].if_true.kind = plan::EdgeKind::BranchFalse,
                6 => changed[0].true_successor.producer_operation ^= 1,
                7 => changed[0].false_successor.selected_target = None,
                _ => changed[0].false_successor.parent_operation ^= 1,
            }
            assert!(
                compute_branch_proposals_from_original(&candidate, &retained, root, &changed)
                    .is_err()
            );
            assert!(
                compute_branch_proposals_from_original(&candidate, &retained, root, &branches)
                    .is_ok()
            );
        }
        let mut swapped = branches;
        swapped.swap(0, 1);
        assert!(
            compute_branch_proposals_from_original(&candidate, &retained, root, &swapped).is_err()
        );
        let duplicate = [branches[0], branches[0]];
        assert!(
            compute_branch_proposals_from_original(&candidate, &retained, root, &duplicate)
                .is_err()
        );
        assert!(compute_branch_proposals_from_original(
            &candidate,
            &retained,
            root,
            &branches[..1]
        )
        .is_err());
        // Independently exercise the second Branch rather than relying on the
        // first Branch or the table length to detect every mutation.
        assert_ne!(branches[1].if_true.target, branches[1].if_false.target);
        for field in 0..4 {
            let mut changed = branches;
            match field {
                0 => changed[1].if_true.target = branches[1].if_false.target,
                1 => changed[1].operand.operand_ordinal = 1,
                2 => changed[1].false_successor.producer_operation ^= 1,
                _ => {
                    // Keep edges and contained successors mutually aligned
                    // while reversing which source branch selects each target.
                    changed[1].if_true.target = branches[1].if_false.target;
                    changed[1].if_false.target = branches[1].if_true.target;
                    changed[1].true_successor = branches[1].false_successor;
                    changed[1].false_successor = branches[1].true_successor;
                }
            }
            assert!(
                compute_branch_proposals_from_original(&candidate, &retained, root, &changed)
                    .is_err()
            );
            assert!(
                compute_branch_proposals_from_original(&candidate, &retained, root, &branches)
                    .is_ok()
            );
        }
        let other_fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let other_approval = admit::admit(&other_fixture, root).unwrap();
        assert!(compute_branch_proposals_from_original(
            &candidate,
            &other_approval,
            root,
            &branches
        )
        .is_err());
    }

    #[test]
    fn original_compute_source_facts_reject_each_alias_and_constant_mutation() {
        let blocks = [
            BasicBlockId(0),
            BasicBlockId(1),
            BasicBlockId(2),
            BasicBlockId(3),
            BasicBlockId(4),
            BasicBlockId(5),
            BasicBlockId(6),
        ];
        assert!(distinct_compute_blocks(blocks));
        for later in 1..blocks.len() {
            for earlier in 0..later {
                let mut changed = blocks;
                changed[later] = changed[earlier];
                assert!(!distinct_compute_blocks(changed));
            }
        }
        let constants = [1, 16, 1, 1, 64, 10, -3];
        assert!(fixed_compute_constants(constants));
        for index in 0..constants.len() {
            let mut changed = constants;
            changed[index] += 1;
            assert!(!fixed_compute_constants(changed));
        }
    }

    #[test]
    fn original_compute_recurrence_rejects_mutated_rows_and_crossed_approval() {
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("compute").unwrap();
        let retained = admit::admit(&fixture, root).unwrap();
        let candidate = plan::lower(&fixture, &retained).unwrap();
        let rows = super::super::compute_plan::nominal_control_path(&candidate).unwrap();
        assert_eq!(rows.len(), 64);
        let anchors = |rows: &[super::super::compute_plan::ComputeIteration]| {
            let first = rows[0];
            let second = rows[1];
            let last = rows[63];
            assert_eq!(
                (
                    first.before_x,
                    first.before_left,
                    first.next,
                    first.inner_true,
                    first.after_x,
                    first.after_left,
                    first.prior_next_generation,
                    first.proposed_next_generation
                ),
                (10, 64, 13, true, 13, 63, None, 1)
            );
            assert_eq!(
                (
                    second.before_x,
                    second.before_left,
                    second.next,
                    second.inner_true,
                    second.after_x,
                    second.after_left,
                    second.prior_next_generation,
                    second.proposed_next_generation
                ),
                (13, 63, 16, true, 16, 62, Some(1), 2)
            );
            assert_eq!(
                (
                    last.before_x,
                    last.before_left,
                    last.next,
                    last.inner_true,
                    last.after_x,
                    last.after_left,
                    last.prior_next_generation,
                    last.proposed_next_generation
                ),
                (138, 1, 141, false, 140, 0, Some(63), 64)
            );
            assert_eq!(rows.iter().filter(|row| row.inner_true).count(), 2);
            assert_eq!(rows.iter().filter(|row| !row.inner_true).count(), 62);
        };
        anchors(&rows);
        assert!(
            compute_nominal_recurrence_from_original(&candidate, &retained, root, &rows).is_ok()
        );
        for field in 0..8 {
            let mut changed = rows.clone();
            let row = &mut changed[1];
            match field {
                0 => row.before_x += 1,
                1 => row.before_left += 1,
                2 => row.next += 1,
                3 => row.inner_true = !row.inner_true,
                4 => row.after_x += 1,
                5 => row.after_left += 1,
                6 => row.prior_next_generation = None,
                _ => row.proposed_next_generation += 1,
            }
            assert!(structural_approval(&candidate, &retained, root).is_ok());
            assert!(compute_nominal_recurrence_from_original(
                &candidate, &retained, root, &changed
            )
            .is_err());
            assert!(
                compute_nominal_recurrence_from_original(&candidate, &retained, root, &rows)
                    .is_ok()
            );
        }
        let mut reordered = rows.clone();
        reordered.swap(1, 2);
        assert!(
            compute_nominal_recurrence_from_original(&candidate, &retained, root, &reordered)
                .is_err()
        );
        let mut duplicate = rows.clone();
        let first = duplicate[0];
        duplicate[1] = first;
        assert!(
            compute_nominal_recurrence_from_original(&candidate, &retained, root, &duplicate)
                .is_err()
        );
        assert!(
            compute_nominal_recurrence_from_original(&candidate, &retained, root, &rows[..63])
                .is_err()
        );
        let other_fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let other_approval = admit::admit(&other_fixture, root).unwrap();
        assert!(
            compute_nominal_recurrence_from_original(&candidate, &other_approval, root, &rows)
                .is_err()
        );
        let wrong_root = fixture.executable().entry("trap").unwrap();
        assert!(
            compute_nominal_recurrence_from_original(&candidate, &retained, wrong_root, &rows)
                .is_err()
        );
        anchors(&rows);
        assert!(
            compute_nominal_recurrence_from_original(&candidate, &retained, root, &rows).is_ok()
        );
    }

    #[test]
    fn original_mir_gate_requires_retained_approval_and_independent_root() {
        // The fixture bytes are identical, while each prepared executable has
        // its own independently minted opaque approval.
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let other_fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("wide_trap").unwrap();
        let retained = admit::admit(&fixture, root).unwrap();
        let other_root = other_fixture.executable().entry("wide_trap").unwrap();
        let other_approval = admit::admit(&other_fixture, other_root).unwrap();
        let short_root = fixture.executable().entry("short").unwrap();
        let wrong_root_approval = admit::admit(&fixture, short_root).unwrap();
        let mut candidate = plan::lower(&fixture, &retained).unwrap();

        assert!(structural_approval(&candidate, &retained, root).is_ok());
        assert!(!retained.same_approval(&other_approval));
        assert!(structural_approval(&candidate, &other_approval, root).is_err());
        assert!(retained.same_approval(&wrong_root_approval));
        assert!(structural_approval(&candidate, &wrong_root_approval, root).is_err());
        assert!(structural_approval(&candidate, &retained, short_root).is_err());
        candidate.root = short_root;
        assert!(structural_approval(&candidate, &retained, root).is_err());
        candidate.root = root;
        assert!(structural_approval(&candidate, &retained, root).is_ok());
        candidate.operations[0].origin.start += 1;
        assert!(structural_approval(&candidate, &retained, root).is_err());
        candidate.operations[0].origin.start -= 1;
        assert!(structural_approval(&candidate, &retained, root).is_ok());
    }

    #[test]
    fn held_call_static_association_rejects_redirected_or_swapped_facts() {
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        // Each candidate comes from the admitted original closure, including
        // the normally skipped RHS call in `short`; no new call graph is made.
        for name in ["compute", "trap", "short", "wide_trap"] {
            let root = fixture.executable().entry(name).unwrap();
            let contract = admit::admit(&fixture, root).unwrap();
            let mut candidate = plan::lower(&fixture, &contract).unwrap();
            let calls: Vec<_> = candidate
                .operations
                .iter()
                .enumerate()
                .filter_map(|(index, op)| {
                    matches!(
                        op.expression.as_ref().map(|expr| &expr.kind),
                        Some(ExprKind::Call { .. })
                    )
                    .then_some(index)
                })
                .collect();
            assert_eq!(
                calls.len(),
                if name == "compute" || name == "trap" {
                    2
                } else {
                    1
                }
            );
            let bindings: Vec<_> = calls
                .iter()
                .map(|&call| derive_hold_static_association(&candidate, call).unwrap())
                .collect();
            for binding in &bindings {
                assert!(validate_hold_static_association(&candidate, *binding).is_ok());
                let mut bad = *binding;
                bad.entry = bad.return_operation;
                assert!(validate_hold_static_association(&candidate, bad).is_err());
                let mut bad = *binding;
                bad.return_operation = bad.entry;
                assert!(validate_hold_static_association(&candidate, bad).is_err());
                let mut bad = *binding;
                bad.continuation = u32::MAX;
                assert!(validate_hold_static_association(&candidate, bad).is_err());
                let mut bad = *binding;
                bad.caller = bad.callee;
                assert!(validate_hold_static_association(&candidate, bad).is_err());
                let mut bad = *binding;
                bad.arguments ^= 1;
                assert!(validate_hold_static_association(&candidate, bad).is_err());
            }
            if bindings.len() == 2 {
                let mut crossed = bindings[0];
                crossed.entry = bindings[1].entry;
                crossed.return_operation = bindings[1].return_operation;
                crossed.callee = bindings[1].callee;
                assert!(validate_hold_static_association(&candidate, crossed).is_err());
            }
            let first = bindings[0];
            let rel = candidate
                .relationships
                .iter()
                .position(|row| row.operation == first.entry && row.parent_operation == first.call)
                .unwrap();
            let original = candidate.relationships[rel];
            candidate.relationships[rel].producer_operation = first.return_operation;
            assert!(derive_hold_static_association(&candidate, calls[0]).is_err());
            candidate.relationships[rel] = original;
            assert!(validate_hold_static_association(&candidate, first).is_ok());
        }
    }

    #[test]
    fn trap_root_entry_rejects_crossed_activation_and_completion() {
        use super::super::plan::EventOperand;
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("trap").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let mut candidate = plan::lower(&fixture, &contract).unwrap();
        plan::populate_trap_root_entry(&mut candidate).unwrap();
        assert!(trap_root_entry_shape(&candidate).is_ok());
        let original = candidate.operations[0].facts.clone().unwrap();
        candidate.operations[0].facts.as_mut().unwrap().template[4].activation =
            EventOperand::ActivationId;
        assert!(trap_root_entry_shape(&candidate).is_err());
        candidate.operations[0].facts = Some(original.clone());
        candidate.operations[0].facts.as_mut().unwrap().template[6].completion = None;
        assert!(trap_root_entry_shape(&candidate).is_err());
        candidate.operations[0].facts = Some(original);
        assert!(trap_root_entry_shape(&candidate).is_ok());
    }

    #[test]
    fn nominal_trap_seed_entry_and_return_reject_crossed_result_and_move() {
        use super::super::plan::{EventKind, EventOperand, Transfer};
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("trap").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let mut candidate = plan::lower(&fixture, &contract).unwrap();
        plan::populate_trap_seed_call(&mut candidate).unwrap();
        plan::populate_trap_initial_let(&mut candidate).unwrap();
        plan::populate_trap_seed_record(&mut candidate).unwrap();
        plan::populate_trap_seed_entry(&mut candidate).unwrap();
        plan::populate_trap_seed_return(&mut candidate).unwrap();
        let shape = plan::trap_structure(&candidate).unwrap();
        assert!(trap_seed_entry_and_return(&candidate).is_ok());
        let entry = candidate.operations[shape.seed_entry]
            .facts
            .clone()
            .unwrap();
        let ret = candidate.operations[shape.seed_return]
            .facts
            .clone()
            .unwrap();

        candidate.operations[shape.seed_entry]
            .facts
            .as_mut()
            .unwrap()
            .template[4]
            .activation = EventOperand::ActivationId;
        assert!(trap_seed_entry_and_return(&candidate).is_err());
        candidate.operations[shape.seed_entry].facts = Some(entry.clone());
        candidate.operations[shape.seed_entry]
            .facts
            .as_mut()
            .unwrap()
            .template[4]
            .payload1 = EventOperand::Constant(0);
        assert!(trap_seed_entry_and_return(&candidate).is_err());
        candidate.operations[shape.seed_entry].facts = Some(entry);

        candidate.operations[shape.seed_return]
            .facts
            .as_mut()
            .unwrap()
            .template[6]
            .transfer = Some(Transfer::Copy);
        assert!(trap_seed_entry_and_return(&candidate).is_err());
        candidate.operations[shape.seed_return].facts = Some(ret.clone());
        candidate.operations[shape.seed_return]
            .facts
            .as_mut()
            .unwrap()
            .template[6]
            .destination_slot = ret.template[6].source_slot;
        assert!(trap_seed_entry_and_return(&candidate).is_err());
        candidate.operations[shape.seed_return].facts = Some(ret.clone());
        candidate.operations[shape.seed_return]
            .facts
            .as_mut()
            .unwrap()
            .template[7]
            .kind = EventKind::SlotWrite;
        assert!(trap_seed_entry_and_return(&candidate).is_err());
        candidate.operations[shape.seed_return].facts = Some(ret.clone());
        candidate.operations[shape.seed_return]
            .facts
            .as_mut()
            .unwrap()
            .template[8]
            .completion = None;
        assert!(trap_seed_entry_and_return(&candidate).is_err());
        candidate.operations[shape.seed_return].facts = Some(ret);
        assert!(trap_seed_entry_and_return(&candidate).is_ok());
    }

    #[test]
    fn nominal_trap_step_call_and_entry_reject_redirected_argument_or_parameter() {
        use super::super::plan::{EventOperand, SlotRole, SuspensionReason, Transfer};
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("trap").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let mut candidate = plan::lower(&fixture, &contract).unwrap();
        plan::populate_trap_nominal_leaves(&mut candidate).unwrap();
        plan::populate_trap_step_call_and_entry(&mut candidate).unwrap();
        let shape = plan::trap_structure(&candidate).unwrap();
        assert!(trap_step_call_and_entry(&candidate).is_ok());
        let call = candidate.operations[shape.step_call].facts.clone().unwrap();
        let entry = candidate.operations[shape.step_entry]
            .facts
            .clone()
            .unwrap();

        candidate.operations[shape.step_call]
            .facts
            .as_mut()
            .unwrap()
            .template[3]
            .child = Some(shape.step_entry);
        assert!(trap_step_call_and_entry(&candidate).is_err());
        candidate.operations[shape.step_call].facts = Some(call.clone());
        candidate.operations[shape.step_call]
            .facts
            .as_mut()
            .unwrap()
            .template[4]
            .suspension_reason = Some(SuspensionReason::Child);
        assert!(trap_step_call_and_entry(&candidate).is_err());
        candidate.operations[shape.step_call].facts = Some(call.clone());
        candidate.operations[shape.step_call]
            .facts
            .as_mut()
            .unwrap()
            .template[5]
            .completion = None;
        assert!(trap_step_call_and_entry(&candidate).is_err());
        candidate.operations[shape.step_call].facts = Some(call);

        candidate.operations[shape.step_entry]
            .facts
            .as_mut()
            .unwrap()
            .slots[0]
            .role = SlotRole::Expression;
        assert!(trap_step_call_and_entry(&candidate).is_err());
        candidate.operations[shape.step_entry].facts = Some(entry.clone());
        candidate.operations[shape.step_entry]
            .facts
            .as_mut()
            .unwrap()
            .template[6]
            .transfer = Some(Transfer::Move);
        assert!(trap_step_call_and_entry(&candidate).is_err());
        candidate.operations[shape.step_entry].facts = Some(entry.clone());
        candidate.operations[shape.step_entry]
            .facts
            .as_mut()
            .unwrap()
            .template[7]
            .source_slot = entry.template[6].destination_slot;
        assert!(trap_step_call_and_entry(&candidate).is_err());
        candidate.operations[shape.step_entry].facts = Some(entry.clone());
        candidate.operations[shape.step_entry]
            .facts
            .as_mut()
            .unwrap()
            .template[7]
            .activation = EventOperand::ActivationId;
        assert!(trap_step_call_and_entry(&candidate).is_err());
        candidate.operations[shape.step_entry].facts = Some(entry);
        assert!(trap_step_call_and_entry(&candidate).is_ok());
    }

    #[test]
    fn nominal_trap_assignment_rejects_wrong_custody_and_successor() {
        use super::super::plan::{EventOperand, SlotAction};
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("trap").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let mut candidate = plan::lower(&fixture, &contract).unwrap();
        plan::populate_trap_assignment(&mut candidate).unwrap();
        assert!(trap_assignment(&candidate).is_ok());
        let shape = plan::trap_structure(&candidate).unwrap();
        let original = candidate.operations[shape.assignment]
            .facts
            .clone()
            .unwrap();
        candidate.operations[shape.assignment]
            .facts
            .as_mut()
            .unwrap()
            .template[4]
            .payload0 = EventOperand::Constant(11);
        assert!(trap_assignment(&candidate).is_err());
        candidate.operations[shape.assignment].facts = Some(original.clone());
        candidate.operations[shape.assignment]
            .facts
            .as_mut()
            .unwrap()
            .template[4]
            .detail = 1;
        assert!(trap_assignment(&candidate).is_err());
        candidate.operations[shape.assignment].facts = Some(original.clone());
        candidate.operations[shape.assignment]
            .facts
            .as_mut()
            .unwrap()
            .template[5]
            .slot_action = Some(SlotAction::Available);
        assert!(trap_assignment(&candidate).is_err());
        candidate.operations[shape.assignment].facts = Some(original.clone());
        candidate.operations[shape.assignment]
            .facts
            .as_mut()
            .unwrap()
            .template[6]
            .payload1 = EventOperand::Constant(0);
        assert!(trap_assignment(&candidate).is_err());
        candidate.operations[shape.assignment].facts = Some(original);
        let original_rhs = candidate.operations[shape.assigned_value]
            .facts
            .clone()
            .unwrap();
        candidate.operations[shape.assigned_value]
            .facts
            .as_mut()
            .unwrap()
            .template[5]
            .payload0 = EventOperand::Constant(10);
        assert!(trap_assignment(&candidate).is_err());
        candidate.operations[shape.assigned_value].facts = Some(original_rhs);
        assert!(trap_assignment(&candidate).is_ok());
    }

    #[test]
    fn nominal_trap_leaves_reject_mutated_templates_and_producer_links() {
        use super::super::plan::{EventOperand, GenerationRule, SlotRole, Transfer};
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("trap").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let mut candidate = plan::lower(&fixture, &contract).unwrap();
        plan::populate_trap_nominal_leaves(&mut candidate).unwrap();
        let shape = plan::trap_structure(&candidate).unwrap();
        let children = candidate.operations[shape.step_binary].children.clone();
        let [left, right] = children.as_slice() else {
            panic!("wrong binary arity");
        };
        assert!(trap_nominal_leaves(&candidate).is_ok());
        let arg_facts = candidate.operations[shape.call_argument]
            .facts
            .clone()
            .unwrap();
        let left_facts = candidate.operations[*left].facts.clone().unwrap();
        let right_facts = candidate.operations[*right].facts.clone().unwrap();

        candidate.operations[shape.call_argument]
            .facts
            .as_mut()
            .unwrap()
            .template[5]
            .payload0 = EventOperand::Constant(998);
        assert!(trap_nominal_leaves(&candidate).is_err());
        candidate.operations[shape.call_argument].facts = Some(arg_facts.clone());
        candidate.operations[shape.call_argument]
            .facts
            .as_mut()
            .unwrap()
            .slots[0]
            .role = SlotRole::Expression;
        assert!(trap_nominal_leaves(&candidate).is_err());
        candidate.operations[shape.call_argument].facts = Some(arg_facts);
        candidate.operations[*left].facts.as_mut().unwrap().template[5].source_slot = None;
        assert!(trap_nominal_leaves(&candidate).is_err());
        candidate.operations[*left].facts = Some(left_facts.clone());
        candidate.operations[*left].facts.as_mut().unwrap().template[5].transfer =
            Some(Transfer::Move);
        assert!(trap_nominal_leaves(&candidate).is_err());
        candidate.operations[*left].facts = Some(left_facts.clone());
        candidate.operations[*left].facts.as_mut().unwrap().slots[0].generation =
            GenerationRule::NextForSemanticIdentity;
        assert!(trap_nominal_leaves(&candidate).is_err());
        candidate.operations[*left].facts = Some(left_facts);
        candidate.operations[*right]
            .facts
            .as_mut()
            .unwrap()
            .template[5]
            .payload0 = EventOperand::Constant(3);
        assert!(trap_nominal_leaves(&candidate).is_err());
        candidate.operations[*right].facts = Some(right_facts.clone());
        candidate.operations[*right]
            .facts
            .as_mut()
            .unwrap()
            .structural_depth = 1;
        assert!(trap_nominal_leaves(&candidate).is_err());
        candidate.operations[*right].facts = Some(right_facts);
        assert!(trap_nominal_leaves(&candidate).is_ok());
    }

    #[test]
    fn nominal_assignment_pair_rejects_redirected_and_broken_static_bindings() {
        use super::super::plan::{EventKind, EventOperand, GenerationRule, SlotRole, Transfer};
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("trap").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let mut candidate = plan::lower(&fixture, &contract).unwrap();
        plan::populate_trap_seed_call(&mut candidate).unwrap();
        plan::populate_trap_initial_let(&mut candidate).unwrap();
        plan::populate_trap_assignment(&mut candidate).unwrap();
        let shape = plan::trap_structure(&candidate).unwrap();
        assert!(trap_assignment_pair_bindings(&candidate).is_ok());
        let assignment = candidate.operations[shape.assignment]
            .facts
            .clone()
            .unwrap();
        let owner = candidate.operations[shape.initial_let]
            .facts
            .clone()
            .unwrap();
        let rhs = candidate.operations[shape.assigned_value]
            .facts
            .clone()
            .unwrap();
        let source = assignment.template[4].source_slot.unwrap();
        let destination = assignment.template[4].destination_slot.unwrap();
        assert_ne!(source, destination);

        // An owner row cannot masquerade as the RHS or receive a redirected write.
        candidate.operations[shape.assignment]
            .facts
            .as_mut()
            .unwrap()
            .template[4]
            .source_slot = Some(destination);
        assert!(trap_assignment_pair_bindings(&candidate).is_err());
        candidate.operations[shape.assignment].facts = Some(assignment.clone());
        candidate.operations[shape.assignment]
            .facts
            .as_mut()
            .unwrap()
            .template[4]
            .destination_slot = Some(source);
        assert!(trap_assignment_pair_bindings(&candidate).is_err());
        candidate.operations[shape.assignment].facts = Some(assignment.clone());
        candidate.operations[shape.assignment]
            .facts
            .as_mut()
            .unwrap()
            .template[4]
            .source_slot = None;
        assert!(trap_assignment_pair_bindings(&candidate).is_err());
        candidate.operations[shape.assignment].facts = Some(assignment.clone());
        candidate.operations[shape.assignment]
            .facts
            .as_mut()
            .unwrap()
            .template[4]
            .payload0 = EventOperand::ValueBits {
            slot: destination,
            half: 0,
        };
        assert!(trap_assignment_pair_bindings(&candidate).is_err());
        candidate.operations[shape.assignment].facts = Some(assignment.clone());

        // The one assignment-owned vacancy must immediately consume the RHS;
        // neither a different slot, transfer, nor early completion is lawful.
        candidate.operations[shape.assignment]
            .facts
            .as_mut()
            .unwrap()
            .template[5]
            .source_slot = Some(destination);
        assert!(trap_assignment_pair_bindings(&candidate).is_err());
        candidate.operations[shape.assignment].facts = Some(assignment.clone());
        candidate.operations[shape.assignment]
            .facts
            .as_mut()
            .unwrap()
            .template[5]
            .kind = EventKind::SlotTransfer;
        candidate.operations[shape.assignment]
            .facts
            .as_mut()
            .unwrap()
            .template[5]
            .transfer = Some(Transfer::Copy);
        assert!(trap_assignment_pair_bindings(&candidate).is_err());
        candidate.operations[shape.assignment].facts = Some(assignment.clone());
        candidate.operations[shape.assignment]
            .facts
            .as_mut()
            .unwrap()
            .template
            .swap(5, 6);
        assert!(trap_assignment_pair_bindings(&candidate).is_err());
        candidate.operations[shape.assignment].facts = Some(assignment);

        // The source and destination derive from their own independently
        // checked declaration and producer sites, not just matching colors.
        candidate.operations[shape.initial_let]
            .facts
            .as_mut()
            .unwrap()
            .slots[0]
            .role = SlotRole::Expression;
        assert!(trap_assignment_pair_bindings(&candidate).is_err());
        candidate.operations[shape.initial_let].facts = Some(owner.clone());
        candidate.operations[shape.initial_let]
            .facts
            .as_mut()
            .unwrap()
            .slots[0]
            .subject += 1;
        assert!(trap_assignment_pair_bindings(&candidate).is_err());
        candidate.operations[shape.initial_let].facts = Some(owner);
        candidate.operations[shape.assigned_value]
            .facts
            .as_mut()
            .unwrap()
            .slots[0]
            .generation = GenerationRule::NextForSemanticIdentity;
        assert!(trap_assignment_pair_bindings(&candidate).is_err());
        candidate.operations[shape.assigned_value].facts = Some(rhs);
        assert!(trap_assignment_pair_bindings(&candidate).is_ok());
    }

    #[test]
    fn trap_seed_let_publication_paths_follow_fa10() {
        use plan::{CutKind, EventKind, ExitTarget, Publication, SlotAction, Transfer};

        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("trap").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let mut candidate = plan::lower(&fixture, &contract).unwrap();
        plan::populate_trap_seed_call(&mut candidate).unwrap();
        plan::populate_trap_initial_let(&mut candidate).unwrap();
        trap_seed_call_and_let(&candidate).unwrap();

        let shape = plan::trap_structure(&candidate).unwrap();
        let call = candidate.operations[shape.seed_call]
            .facts
            .as_ref()
            .unwrap();
        let binding = candidate.operations[shape.initial_let]
            .facts
            .as_ref()
            .unwrap();
        let source = call.slots[0].color;
        let destination = binding.slots[0].color;
        let steps = &binding.template;
        assert_eq!(steps.len(), 10);
        assert_eq!(steps[5].success_target, ExitTarget::Continue(6));
        let publication = &steps[6];
        assert_eq!(publication.cut, Some(CutKind::LogicalStorage));

        let (ledger, complete) = super::super::geometry::trap_neighbors(&candidate, 1264).unwrap();
        trap_neighbors(&candidate, 1264, &ledger, complete).unwrap();
        let return_publication = ledger
            .rows()
            .iter()
            .position(|cut| {
                cut.operation == shape.seed_return && cut.publication == Publication::Value
            })
            .unwrap();
        let binding_publication = &ledger.rows()[return_publication + 1];
        assert_eq!(binding_publication.operation, shape.initial_let);
        assert_eq!(binding_publication.cut_ordinal, 3);
        assert_eq!(binding_publication.publication, Publication::FrameSlot);
        assert_eq!(
            binding_publication.prospective_bytes,
            ledger.rows()[return_publication].prospective_bytes
        );

        // Conditional denial of this detached template. The actual fixed-limit
        // path cannot deny here after the preceding Return publication succeeds.
        // The prefix never touches either binding slot, and the denied edge
        // cannot reach a later binding step. The exact initializer stays live.
        assert_eq!(
            call.template
                .last()
                .unwrap()
                .completion
                .unwrap()
                .result_slot,
            Some(source)
        );
        for step in &steps[..=6] {
            assert_eq!(step.source_slot, None);
            assert_eq!(step.destination_slot, None);
            assert_eq!(step.slot_action, None);
            assert_eq!(step.transfer, None);
        }
        assert_eq!(publication.failure_target, ExitTarget::LimitUnwind);

        let ExitTarget::Continue(reserve_index) = publication.success_target else {
            panic!("binding-publication success must reach LOCAL reserve");
        };
        assert_eq!(reserve_index, 7);
        let reserve = &steps[reserve_index];
        assert_eq!(reserve.slot_action, Some(SlotAction::Reserve));
        assert_eq!(reserve.destination_slot, Some(destination));
        let ExitTarget::Continue(move_index) = reserve.success_target else {
            panic!("LOCAL reserve must reach the binding Move");
        };
        assert_eq!(move_index, 8);
        let transfer = &steps[move_index];
        assert_eq!(transfer.kind, EventKind::SlotTransfer);
        assert_eq!(transfer.transfer, Some(Transfer::Move));
        assert_eq!(transfer.source_slot, Some(source));
        assert_eq!(transfer.destination_slot, Some(destination));
        assert_eq!(transfer.success_target, ExitTarget::Continue(9));
        assert_eq!(steps[9].kind, EventKind::OpComplete);
        assert_eq!(steps[9].success_target, ExitTarget::Return);
    }

    #[test]
    fn nominal_trap_seed_call_and_let_reject_local_mutations() {
        use plan::{
            CutKind, EventCondition, EventKind, EventOperand, ExitTarget, SlotAction, TemplateStep,
            Transfer,
        };
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("trap").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let mut candidate = plan::lower(&fixture, &contract).unwrap();
        plan::populate_trap_seed_call(&mut candidate).unwrap();
        plan::populate_trap_initial_let(&mut candidate).unwrap();
        assert!(trap_seed_call_and_let(&candidate).is_ok());
        let shape = plan::trap_structure(&candidate).unwrap();
        let original = candidate.operations[shape.initial_let]
            .facts
            .clone()
            .unwrap();
        type Edit = fn(&mut Vec<TemplateStep>);
        let edits: &[(&str, Edit)] = &[
            (
                "legacy reserve before cut with valid successor links",
                |steps| {
                    steps.swap(6, 7);
                    steps[6].success_target = ExitTarget::Continue(7);
                    steps[6].failure_target = ExitTarget::Continue(7);
                    steps[7].success_target = ExitTarget::Continue(8);
                    steps[7].failure_target = ExitTarget::LimitUnwind;
                },
            ),
            ("denied cut reaches reserve", |steps| {
                steps[6].failure_target = ExitTarget::Continue(7);
            }),
            ("initializer completion bypasses cut", |steps| {
                steps[5].success_target = ExitTarget::Continue(7);
            }),
            ("reserve reachable on failure", |steps| {
                steps[7].condition = EventCondition::OnFailure;
            }),
            ("wrong publication kind", |steps| {
                steps[6].cut = Some(CutKind::ExpressionDepth);
            }),
            ("reserve before resumption", |steps| {
                steps[4].slot_action = Some(SlotAction::Reserve);
            }),
            ("Move before reserve", |steps| {
                steps.swap(7, 8);
                steps[7].success_target = ExitTarget::Continue(8);
                steps[7].failure_target = ExitTarget::Continue(8);
                steps[8].success_target = ExitTarget::Continue(9);
                steps[8].failure_target = ExitTarget::Continue(9);
            }),
            ("missing reserve", |steps| {
                steps.remove(7);
            }),
            ("duplicate reserve", |steps| {
                steps.insert(8, steps[7].clone());
            }),
            ("wrong LOCAL identity", |steps| {
                steps[7].payload1 = EventOperand::Pack32(
                    Box::new(EventOperand::Constant(u64::from(u32::MAX))),
                    Box::new(EventOperand::Constant(0x8000_0000)),
                );
            }),
            ("wrong source", |steps| {
                steps[8].source_slot = steps[8].destination_slot;
            }),
            ("wrong activation", |steps| {
                steps[7].activation = EventOperand::ParentActivationId;
            }),
            ("wrong generation", |steps| {
                let destination = steps[7].destination_slot.unwrap();
                steps[7].payload0 = EventOperand::Pack32_16_16(
                    Box::new(EventOperand::SlotGeneration(destination)),
                    Box::new(EventOperand::Constant(2)),
                    Box::new(EventOperand::Constant(1)),
                );
            }),
            ("event between cut and reserve", |steps| {
                steps.insert(7, steps[9].clone());
            }),
            ("event between reserve and Move", |steps| {
                steps.insert(8, steps[9].clone());
            }),
            ("cut merged with reserve", |steps| {
                steps[6].destination_slot = steps[7].destination_slot;
                steps[6].slot_action = Some(SlotAction::Reserve);
            }),
            ("reserve merged with Move", |steps| {
                steps[8].slot_action = Some(SlotAction::Reserve);
            }),
            ("cut merged with Move", |steps| {
                steps[6].transfer = Some(Transfer::Move);
            }),
            ("Copy instead of Move", |steps| {
                steps[8].transfer = Some(Transfer::Copy);
            }),
            ("post-Move source vacancy", |steps| {
                steps[9].slot_action = Some(SlotAction::Vacate);
                steps[9].source_slot = steps[8].source_slot;
            }),
            ("extra destination publication", |steps| {
                steps[9].kind = EventKind::SlotWrite;
                steps[9].destination_slot = steps[8].destination_slot;
                steps[9].slot_action = Some(SlotAction::Available);
            }),
            ("denied cut terminates source", |steps| {
                steps[6].source_slot = steps[8].source_slot;
                steps[6].slot_action = Some(SlotAction::Vacate);
            }),
            ("wrong completion", |steps| {
                steps[9].payload1 = EventOperand::Constant(0);
            }),
        ];
        for (label, edit) in edits {
            let mut changed = original.clone();
            edit(&mut changed.template);
            candidate.operations[shape.initial_let].facts = Some(changed);
            assert_eq!(
                trap_seed_call_and_let(&candidate),
                Err(mismatch()),
                "{label}"
            );
        }
        candidate.operations[shape.initial_let].facts = Some(original);
        let original_call = candidate.operations[shape.seed_call].facts.clone().unwrap();
        candidate.operations[shape.seed_call]
            .facts
            .as_mut()
            .unwrap()
            .template[3]
            .child = Some(shape.step_entry);
        assert!(trap_seed_call_and_let(&candidate).is_err());
        candidate.operations[shape.seed_call].facts = Some(original_call.clone());
        candidate.operations[shape.seed_call]
            .facts
            .as_mut()
            .unwrap()
            .slots[0]
            .subject = u32::MAX;
        assert!(trap_seed_call_and_let(&candidate).is_err());
        candidate.operations[shape.seed_call].facts = Some(original_call);
        assert!(trap_seed_call_and_let(&candidate).is_ok());
    }

    #[test]
    fn fa6_nominal_seed_literals_reject_identity_and_template_mutations() {
        use super::super::plan::{EventOperand, GenerationRule};
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("trap").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let mut candidate = plan::lower(&fixture, &contract).unwrap();
        plan::populate_trap_seed_literals_fa6(&mut candidate).unwrap();
        assert!(trap_seed_literals_fa6(&candidate).is_ok());
        let record = plan::trap_structure(&candidate).unwrap().seed_record;
        let child = candidate.operations[record].children[0];
        let original = candidate.operations[child].facts.clone().unwrap();
        candidate.operations[child].facts.as_mut().unwrap().slots[0].nominal_type = 0;
        assert!(trap_seed_literals_fa6(&candidate).is_err());
        candidate.operations[child].facts = Some(original.clone());
        candidate.operations[child].facts.as_mut().unwrap().slots[0].generation =
            GenerationRule::NextForSemanticIdentity;
        assert!(trap_seed_literals_fa6(&candidate).is_err());
        candidate.operations[child].facts = Some(original.clone());
        candidate.operations[child].facts.as_mut().unwrap().template[5].payload0 =
            EventOperand::Constant(10);
        assert!(trap_seed_literals_fa6(&candidate).is_err());
        candidate.operations[child].facts = Some(original.clone());
        candidate.operations[child]
            .facts
            .as_mut()
            .unwrap()
            .template
            .swap(4, 5);
        assert!(trap_seed_literals_fa6(&candidate).is_err());
        candidate.operations[child].facts = Some(original.clone());
        candidate.operations[child].facts.as_mut().unwrap().template[6].payload1 =
            EventOperand::Constant(0);
        assert!(trap_seed_literals_fa6(&candidate).is_err());
        candidate.operations[child].facts = Some(original);
        assert!(trap_seed_literals_fa6(&candidate).is_ok());
    }

    #[test]
    fn fa6_nominal_constructor_proposal_rejects_local_template_mutations() {
        use super::super::plan::{EventOperand, SlotAction};
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("trap").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let mut candidate = plan::lower(&fixture, &contract).unwrap();
        plan::populate_trap_seed_record(&mut candidate).unwrap();
        assert!(trap_seed_record_fa6(&candidate).is_ok());
        let operation = plan::trap_structure(&candidate).unwrap().seed_record;
        let original = candidate.operations[operation]
            .facts
            .as_ref()
            .unwrap()
            .template
            .clone();
        for (a, b) in [(9, 10), (11, 12)] {
            candidate.operations[operation]
                .facts
                .as_mut()
                .unwrap()
                .template
                .swap(a, b);
            assert!(trap_seed_record_fa6(&candidate).is_err());
            candidate.operations[operation]
                .facts
                .as_mut()
                .unwrap()
                .template = original.clone();
        }
        candidate.operations[operation]
            .facts
            .as_mut()
            .unwrap()
            .template[9]
            .source_slot = original[11].source_slot;
        assert!(trap_seed_record_fa6(&candidate).is_err());
        candidate.operations[operation]
            .facts
            .as_mut()
            .unwrap()
            .template = original.clone();
        candidate.operations[operation]
            .facts
            .as_mut()
            .unwrap()
            .template[9]
            .payload1 = EventOperand::Constant(64);
        assert!(trap_seed_record_fa6(&candidate).is_err());
        candidate.operations[operation]
            .facts
            .as_mut()
            .unwrap()
            .template = original.clone();
        candidate.operations[operation]
            .facts
            .as_mut()
            .unwrap()
            .template[11]
            .mask_before = 0;
        assert!(trap_seed_record_fa6(&candidate).is_err());
        candidate.operations[operation]
            .facts
            .as_mut()
            .unwrap()
            .template = original.clone();
        candidate.operations[operation]
            .facts
            .as_mut()
            .unwrap()
            .template[10]
            .slot_action = Some(SlotAction::Available);
        assert!(trap_seed_record_fa6(&candidate).is_err());
        candidate.operations[operation]
            .facts
            .as_mut()
            .unwrap()
            .template = original.clone();
        candidate.operations[operation]
            .facts
            .as_mut()
            .unwrap()
            .template[12]
            .source_slot = original[10].source_slot;
        assert!(trap_seed_record_fa6(&candidate).is_err());
        candidate.operations[operation]
            .facts
            .as_mut()
            .unwrap()
            .template = original.clone();
        candidate.operations[operation]
            .facts
            .as_mut()
            .unwrap()
            .template[14]
            .mask_before = 2;
        assert!(trap_seed_record_fa6(&candidate).is_err());
        candidate.operations[operation]
            .facts
            .as_mut()
            .unwrap()
            .template = original;
        assert!(trap_seed_record_fa6(&candidate).is_ok());
    }

    #[test]
    fn original_mir_structure_rejects_reordered_operations_and_child_edges() {
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("compute").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let mut candidate = plan::lower(&fixture, &contract).unwrap();
        structural(&candidate).unwrap();
        candidate.operations.swap(0, 1);
        assert!(structural(&candidate).is_err());
        let mut candidate = plan::lower(&fixture, &contract).unwrap();
        let parent = candidate
            .operations
            .iter()
            .position(|op| op.children.len() >= 2)
            .unwrap();
        candidate.operations[parent].children.swap(0, 1);
        assert!(structural(&candidate).is_err());
        let mut candidate = plan::lower(&fixture, &contract).unwrap();
        let control = candidate
            .operations
            .iter()
            .position(|op| op.expression.is_none() && !op.children.is_empty())
            .unwrap();
        candidate.operations[control].children.clear();
        assert!(structural(&candidate).is_err());
    }

    #[test]
    fn expression_walk_preserves_order_and_rejects_extra_operands() {
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        for name in ["compute", "trap", "short", "wide_trap"] {
            let root = fixture.executable().entry(name).unwrap();
            let contract = admit::admit(&fixture, root).unwrap();
            let mut candidate = plan::lower(&fixture, &contract).unwrap();
            assert!(structural(&candidate).is_ok());
            let leaf = candidate
                .operations
                .iter()
                .position(|op| op.role == PlanRole::Expression && op.children.is_empty())
                .unwrap();
            candidate.operations[leaf].children.push(leaf);
            assert!(structural(&candidate).is_err());
        }

        // Exercise the independent expression walker directly with a
        // three-field proposed expression. Ordinary admission rejects this
        // input; the walker must also reject before descending or allocating.
        let root = fixture.executable().entry("compute").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let mut candidate = plan::lower(&fixture, &contract).unwrap();
        let parent = candidate
            .operations
            .iter()
            .position(|op| {
                matches!(
                    op.expression.as_ref().map(|e| &e.kind),
                    Some(ExprKind::RecordConstruct { .. })
                )
            })
            .unwrap();
        let op = &mut candidate.operations[parent];
        if let ExprKind::RecordConstruct { fields, .. } = &mut op.expression.as_mut().unwrap().kind
        {
            assert_eq!(fields.len(), 2);
            fields.push(fields[0].clone());
        } else {
            panic!("record expression");
        }
        let op = &candidate.operations[parent];
        let mut cursor = parent;
        assert!(expression(
            &candidate.operations,
            &mut cursor,
            op.function,
            op.block,
            op.statement,
            op.expression.as_ref().unwrap(),
            &no_work
        )
        .is_err());

        let mut candidate = plan::lower(&fixture, &contract).unwrap();
        let parent = candidate
            .operations
            .iter()
            .position(|op| {
                matches!(
            op.expression.as_ref().map(|e| &e.kind),
            Some(ExprKind::Call { arguments, .. }) if !arguments.is_empty())
            })
            .unwrap();
        let op = &mut candidate.operations[parent];
        if let ExprKind::Call { arguments, .. } = &mut op.expression.as_mut().unwrap().kind {
            let argument = arguments[0].clone();
            arguments.push(argument);
        } else {
            panic!("call expression");
        }
        let op = &candidate.operations[parent];
        let mut cursor = parent;
        assert!(expression(
            &candidate.operations,
            &mut cursor,
            op.function,
            op.block,
            op.statement,
            op.expression.as_ref().unwrap(),
            &no_work
        )
        .is_err());
    }

    #[test]
    fn original_mir_structure_rejects_changed_origin_and_extra_operation() {
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("compute").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let mut candidate = plan::lower(&fixture, &contract).unwrap();
        candidate.operations[0].origin.start += 1;
        assert!(structural(&candidate).is_err());
        let mut candidate = plan::lower(&fixture, &contract).unwrap();
        candidate.operations.push(candidate.operations[0].clone());
        assert!(structural(&candidate).is_err());
    }

    #[test]
    fn distinct_approval_instances_never_authorize_the_same_plan() {
        let first = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let second = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = first.executable().entry("compute").unwrap();
        let contract = admit::admit(&first, root).unwrap();
        assert!(plan::lower(&second, &contract).is_err());
    }

    #[test]
    fn fa3_original_mir_relationships_and_edges_reject_independent_mutations() {
        use crate::hir::BinaryOp;
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        for name in ["compute", "trap", "short", "wide_trap"] {
            let root = fixture.executable().entry(name).unwrap();
            let contract = admit::admit(&fixture, root).unwrap();
            let candidate = plan::lower(&fixture, &contract).unwrap();
            assert!(relationships(&candidate).is_ok());
            assert!(edges(&candidate).is_ok());
        }
        let root = fixture.executable().entry("short").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let mut candidate = plan::lower(&fixture, &contract).unwrap();
        let parent = candidate
            .operations
            .iter()
            .position(|op| {
                matches!(
                    op.expression.as_ref().map(|e| &e.kind),
                    Some(ExprKind::Binary {
                        op: BinaryOp::And,
                        ..
                    })
                )
            })
            .unwrap();
        let lhs = candidate.operations[parent].children[0];
        let rhs = candidate.operations[parent].children[1];
        let relation = candidate
            .relationships
            .iter()
            .position(|row| {
                row.parent_operation as usize == parent && row.operation as usize == lhs
            })
            .unwrap();
        assert_eq!(
            (
                candidate.relationships[relation].operand_ordinal,
                candidate.relationships[relation].parent_operand_arity
            ),
            (0, 2)
        );
        let original = candidate.relationships[relation];
        candidate.relationships[relation].parent_operand_arity = 0;
        assert!(relationships(&candidate).is_err());
        candidate.relationships[relation] = original;
        candidate.relationships[relation].operand_ordinal = 1;
        assert!(relationships(&candidate).is_err());
        candidate.relationships[relation] = original;
        candidate.relationships[relation].continuation_operation = u32::MAX;
        assert!(relationships(&candidate).is_err());
        candidate.relationships[relation] = original;
        candidate.relationships[relation].producer_operation = u32::MAX;
        assert!(relationships(&candidate).is_err());
        candidate.relationships[relation] = original;
        candidate.relationships[relation].operation = u32::try_from(rhs).unwrap();
        assert!(relationships(&candidate).is_err());
        let mut candidate = plan::lower(&fixture, &contract).unwrap();
        candidate.relationships[0].operand_ordinal = 0;
        assert!(relationships(&candidate).is_err());
        let mut candidate = plan::lower(&fixture, &contract).unwrap();
        let duplicate = candidate.relationships[0];
        candidate.relationships.push(duplicate);
        assert!(relationships(&candidate).is_err());
        let mut candidate = plan::lower(&fixture, &contract).unwrap();
        candidate.relationships.remove(0);
        assert!(relationships(&candidate).is_err());
        let mut candidate = plan::lower(&fixture, &contract).unwrap();
        candidate.relationships.swap(0, 1);
        assert!(relationships(&candidate).is_err());
        let compute = fixture.executable().entry("compute").unwrap();
        let contract = admit::admit(&fixture, compute).unwrap();
        let mut candidate = plan::lower(&fixture, &contract).unwrap();
        assert!(!candidate.edges.is_empty());
        candidate.edges[0].id = u32::MAX;
        assert!(edges(&candidate).is_err());
    }

    #[test]
    fn independent_short_geometry_rejects_growth_publication_and_prefix_mutations() {
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("short").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let candidate = plan::lower(&fixture, &contract).unwrap();
        let mut rows = super::super::geometry::short_scenarios(&candidate).unwrap();
        assert!(short_scenarios(&candidate, &rows).is_ok());
        rows[0].cuts[3].components[0].grows = false;
        assert!(short_scenarios(&candidate, &rows).is_err());
        let mut rows = super::super::geometry::short_scenarios(&candidate).unwrap();
        rows[3].cuts[4].succeeded = true;
        assert!(short_scenarios(&candidate, &rows).is_err());
        let mut rows = super::super::geometry::short_scenarios(&candidate).unwrap();
        rows[1].cuts.pop();
        assert!(short_scenarios(&candidate, &rows).is_err());
        let mut rows = super::super::geometry::short_scenarios(&candidate).unwrap();
        rows[0].cuts.swap(2, 3);
        assert!(short_scenarios(&candidate, &rows).is_err());
        let forced = super::super::geometry::short_forced_rhs(&candidate).unwrap();
        assert!(short_forced_rhs_geometry(&candidate, &forced).is_ok());
    }

    #[test]
    fn wide_neighbor_independent_guard_rejects_crossed_limit_or_publication() {
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("wide_trap").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let candidate = plan::lower(&fixture, &contract).unwrap();
        let (lower, lower_published) =
            super::super::geometry::wide_neighbors(&candidate, 951).unwrap();
        let (upper, upper_published) =
            super::super::geometry::wide_neighbors(&candidate, 952).unwrap();
        assert!(wide_neighbors(&candidate, 951, &lower, lower_published).is_ok());
        assert!(wide_neighbors(&candidate, 952, &upper, upper_published).is_ok());
        assert!(wide_neighbors(&candidate, 951, &upper, upper_published).is_err());
        assert!(wide_neighbors(&candidate, 952, &lower, true).is_err());
        assert!(wide_neighbors(&candidate, 951, &lower, true).is_err());
    }

    #[test]
    fn trap_neighbor_geometry_rejects_crossed_limit_and_completion() {
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("trap").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let candidate = plan::lower(&fixture, &contract).unwrap();
        let (lower, lower_completed) =
            super::super::geometry::trap_neighbors(&candidate, 1263).unwrap();
        let (upper, upper_completed) =
            super::super::geometry::trap_neighbors(&candidate, 1264).unwrap();
        assert!(trap_neighbors(&candidate, 1263, &lower, lower_completed).is_ok());
        assert!(trap_neighbors(&candidate, 1264, &upper, upper_completed).is_ok());
        assert!(trap_neighbors(&candidate, 1263, &upper, upper_completed).is_err());
        assert!(trap_neighbors(&candidate, 1264, &lower, true).is_err());
        assert!(trap_neighbors(&candidate, 1263, &lower, true).is_err());
    }

    #[test]
    fn compute_root_template_rejects_wrong_cut_activation_and_completion() {
        use super::super::plan::{CutKind, EventOperand};
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("compute").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let mut candidate = plan::lower(&fixture, &contract).unwrap();
        plan::populate_compute_root_entry(&mut candidate).unwrap();
        assert!(compute_root_entry_shape(&candidate).is_ok());
        let steps = &mut candidate.operations[0].facts.as_mut().unwrap().template;
        steps[2].cut = Some(CutKind::ExpressionDepth);
        assert!(compute_root_entry_shape(&candidate).is_err());
        candidate.operations[0].facts.as_mut().unwrap().template[2].cut = Some(CutKind::CallDepth);
        candidate.operations[0].facts.as_mut().unwrap().template[4].activation =
            EventOperand::ActivationId;
        assert!(compute_root_entry_shape(&candidate).is_err());
        candidate.operations[0].facts.as_mut().unwrap().template[4].activation =
            EventOperand::Constant(0);
        candidate.operations[0].facts.as_mut().unwrap().template[6].completion = None;
        assert!(compute_root_entry_shape(&candidate).is_err());
    }

    #[test]
    fn wide_root_template_rejects_unrelated_and_operand_fields() {
        use super::super::plan::EventOperand;
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("wide_trap").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let mut candidate = plan::lower(&fixture, &contract).unwrap();
        plan::populate_wide_root_entry(&mut candidate).unwrap();
        assert!(wide_root_entry_shape(&candidate).is_ok());
        candidate.operations[0].facts.as_mut().unwrap().template[2].payload1 =
            EventOperand::Constant(7);
        assert!(wide_root_entry_shape(&candidate).is_err());
        candidate.operations[0].facts.as_mut().unwrap().template[2].payload1 =
            EventOperand::CallDepth;
        candidate.operations[0].facts.as_mut().unwrap().template[5].detail = 1;
        assert!(wide_root_entry_shape(&candidate).is_err());
    }

    #[test]
    fn source_origin_rejects_entry_and_block_origin_substitution() {
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        for name in ["compute", "trap", "short", "wide_trap"] {
            let root = fixture.executable().entry(name).unwrap();
            let contract = admit::admit(&fixture, root).unwrap();
            let mut candidate = plan::lower(&fixture, &contract).unwrap();
            assert!(structural(&candidate).is_ok());
            let entry = candidate
                .operations
                .iter()
                .position(|op| op.role == PlanRole::Entry && op.function != root)
                .unwrap();
            let origin = candidate.operations[entry].origin_kind;
            candidate.operations[entry].origin_kind = crate::mir::OriginKind::Statement;
            assert!(structural(&candidate).is_err());
            candidate.operations[entry].origin_kind = origin;
            let statement = candidate
                .operations
                .iter()
                .position(|op| op.role == PlanRole::Statement);
            if let Some(index) = statement {
                let origin = candidate.operations[index].origin_kind;
                candidate.operations[index].origin_kind = crate::mir::OriginKind::FunctionBoundary;
                assert!(structural(&candidate).is_err());
                candidate.operations[index].origin_kind = origin;
            }
            assert!(structural(&candidate).is_ok());
        }
    }

    #[test]
    fn fa4_depth_sites_are_independently_derived_and_structurally_checked() {
        use super::super::plan::{CutKind, EventKind, EventOperand, ExitTarget};
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("wide_trap").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let mut candidate = plan::lower(&fixture, &contract).unwrap();
        plan::populate_wide_proposal(&mut candidate).unwrap();
        let original = depth_update_sites(&candidate).unwrap();
        assert!(!original.is_empty());
        assert_eq!(
            original,
            plan::proposed_depth_update_sites(&candidate).unwrap()
        );
        let expr = original
            .iter()
            .find(|site| site.kind == CutKind::ExpressionDepth)
            .unwrap();
        let op = expr.operation;
        let at = expr.template_index;
        let saved = candidate.operations[op].facts.as_ref().unwrap().template[at].clone();
        candidate.operations[op].facts.as_mut().unwrap().template[at].cut =
            Some(CutKind::CallDepth);
        assert!(depth_update_sites(&candidate).is_err());
        candidate.operations[op].facts.as_mut().unwrap().template[at] = saved.clone();
        candidate.operations[op].facts.as_mut().unwrap().template[at].payload1 =
            EventOperand::Constant(2);
        assert!(depth_update_sites(&candidate).is_err());
        candidate.operations[op].facts.as_mut().unwrap().template[at] = saved.clone();
        candidate.operations[op].facts.as_mut().unwrap().template[at].failure_target =
            ExitTarget::Continue(at + 1);
        assert!(depth_update_sites(&candidate).is_err());
        candidate.operations[op].facts.as_mut().unwrap().template[at] = saved.clone();
        candidate.operations[op].facts.as_mut().unwrap().template[at].kind = EventKind::OpReached;
        assert!(depth_update_sites(&candidate).is_err());
        candidate.operations[op].facts.as_mut().unwrap().template[at] = saved.clone();
        candidate.operations[op].facts.as_mut().unwrap().template[at].mask_before = 1;
        assert!(depth_update_sites(&candidate).is_err());
        assert!(plan::proposed_depth_update_sites(&candidate).is_err());
        candidate.operations[op].facts.as_mut().unwrap().template[at] = saved.clone();
        candidate.operations[op].facts.as_mut().unwrap().template[at].mask_after = 1;
        assert!(depth_update_sites(&candidate).is_err());
        assert!(plan::proposed_depth_update_sites(&candidate).is_err());
        candidate.operations[op].facts.as_mut().unwrap().template[at] = saved.clone();
        candidate.operations[op].facts.as_mut().unwrap().template[at].detail = 1;
        assert!(depth_update_sites(&candidate).is_err());
        assert!(plan::proposed_depth_update_sites(&candidate).is_err());
        candidate.operations[op].facts.as_mut().unwrap().template[at] = saved;
        assert_eq!(depth_update_sites(&candidate).unwrap(), original);
    }

    #[test]
    fn wide_shapes_and_limit_suffixes_reject_missing_events_and_activation_changes() {
        use super::super::plan::{EventKind, EventOperand};
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("wide_trap").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let mut candidate = plan::lower(&fixture, &contract).unwrap();
        plan::populate_wide_proposal(&mut candidate).unwrap();
        assert!(wide_template_shapes(&candidate).is_ok());
        assert!(wide_template_encoding(&candidate).is_ok());
        assert!(wide_slot_site_records(&candidate).is_ok());
        assert!(wide_slot_template_bindings(&candidate).is_ok());
        assert!(wide_operation_fact_bindings(&candidate).is_ok());
        assert!(wide_all_limit_suffixes(&candidate).is_ok());
        let binary = candidate
            .operations
            .iter()
            .position(|op| {
                op.function == root
                    && matches!(
                        op.expression.as_ref().map(|expr| &expr.kind),
                        Some(ExprKind::Binary { .. })
                    )
            })
            .unwrap();
        let template = &mut candidate.operations[binary]
            .facts
            .as_mut()
            .unwrap()
            .template;
        assert_eq!(template[6].kind, EventKind::OpSuspend);
        template[6].child = None;
        assert!(wide_binary_shape(&candidate).is_err());
        let right = candidate.operations[binary].children.get(1).copied();
        candidate.operations[binary]
            .facts
            .as_mut()
            .unwrap()
            .template[6]
            .child = right;
        candidate.operations[binary]
            .facts
            .as_mut()
            .unwrap()
            .template[1]
            .activation = EventOperand::Constant(0);
        assert!(wide_template_shapes(&candidate).is_err());
        candidate.operations[binary]
            .facts
            .as_mut()
            .unwrap()
            .template[1]
            .activation = EventOperand::ActivationId;
        candidate.operations[binary]
            .facts
            .as_mut()
            .unwrap()
            .template[2]
            .payload1 = EventOperand::Constant(99);
        assert!(wide_template_encoding(&candidate).is_err());
        candidate.operations[binary]
            .facts
            .as_mut()
            .unwrap()
            .template[2]
            .payload1 = EventOperand::ExpressionDepth;
        candidate.operations[binary]
            .facts
            .as_mut()
            .unwrap()
            .template[7]
            .detail = 1;
        assert!(wide_template_encoding(&candidate).is_err());
        candidate.operations[binary]
            .facts
            .as_mut()
            .unwrap()
            .template[7]
            .detail = 0;
        assert!(wide_template_encoding(&candidate).is_ok());
        candidate.operations[binary].facts.as_mut().unwrap().slots[0].subject = u32::MAX;
        assert!(wide_slot_site_records(&candidate).is_err());
        candidate.operations[binary].facts.as_mut().unwrap().slots[0].subject = binary as u32;
        candidate.operations[binary].facts.as_mut().unwrap().slots[1].generation =
            super::super::plan::GenerationRule::NextForSemanticIdentity;
        assert!(wide_slot_site_records(&candidate).is_err());
        candidate.operations[binary].facts.as_mut().unwrap().slots[1].generation =
            super::super::plan::GenerationRule::FirstForSemanticIdentity;
        assert!(wide_slot_site_records(&candidate).is_ok());
        candidate.operations[binary]
            .facts
            .as_mut()
            .unwrap()
            .template[8]
            .payload1 = EventOperand::Constant(0);
        assert!(wide_slot_template_bindings(&candidate).is_err());
        candidate.operations[binary]
            .facts
            .as_mut()
            .unwrap()
            .template[8]
            .payload1 = EventOperand::TrapHigh;
        assert!(wide_slot_template_bindings(&candidate).is_ok());
        candidate.operations[binary]
            .facts
            .as_mut()
            .unwrap()
            .continuation = None;
        assert!(wide_operation_fact_bindings(&candidate).is_err());
        let root_ret = candidate
            .operations
            .iter()
            .position(|op| op.function == root && op.role == PlanRole::Terminator)
            .unwrap();
        candidate.operations[binary]
            .facts
            .as_mut()
            .unwrap()
            .continuation = Some(root_ret);
        assert!(wide_operation_fact_bindings(&candidate).is_ok());
        let seed_entry = candidate
            .operations
            .iter()
            .position(|op| op.function.0 == 5 && op.role == PlanRole::Entry)
            .unwrap();
        let saved = candidate.operations[seed_entry]
            .facts
            .as_ref()
            .unwrap()
            .template[4]
            .payload0
            .clone();
        candidate.operations[seed_entry]
            .facts
            .as_mut()
            .unwrap()
            .template[4]
            .payload0 = EventOperand::Constant(5);
        assert!(wide_operation_fact_bindings(&candidate).is_err());
        candidate.operations[seed_entry]
            .facts
            .as_mut()
            .unwrap()
            .template[4]
            .payload0 = saved;
        let saved = candidate.operations[binary]
            .facts
            .as_ref()
            .unwrap()
            .template[12]
            .payload1
            .clone();
        candidate.operations[binary]
            .facts
            .as_mut()
            .unwrap()
            .template[12]
            .payload1 = EventOperand::Constant(0);
        assert!(wide_operation_fact_bindings(&candidate).is_err());
        candidate.operations[binary]
            .facts
            .as_mut()
            .unwrap()
            .template[12]
            .payload1 = saved;
        assert!(wide_operation_fact_bindings(&candidate).is_ok());
        candidate.limit_suffixes[0].steps[0].activation = EventOperand::Constant(7);
        assert!(wide_all_limit_suffixes(&candidate).is_err());
    }

    #[test]
    fn short_template_linkage_is_partial_and_rejects_changed_parent_arity() {
        use super::super::plan::{EventKind, EventOperand};
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("short").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let mut candidate = plan::lower(&fixture, &contract).unwrap();
        plan::populate_short_root_entry(&mut candidate).unwrap();
        plan::populate_short_root_return(&mut candidate).unwrap();
        plan::populate_short_and(&mut candidate).unwrap();
        plan::populate_short_left_literal(&mut candidate).unwrap();
        assert!(short_template_linkage(&candidate).is_ok());
        // Unreached RHS closure and other mandatory facts are still absent.
        assert!(template_linkage(&candidate).is_err());
        let lhs = candidate
            .operations
            .iter()
            .position(|op| {
                op.function == root
                    && op
                        .expression
                        .as_ref()
                        .is_some_and(|e| matches!(&e.kind, ExprKind::BoolLiteral(false)))
            })
            .unwrap();
        let template = &mut candidate.operations[lhs].facts.as_mut().unwrap().template;
        let reached = template
            .iter_mut()
            .find(|step| step.kind == EventKind::OpReached)
            .unwrap();
        reached.payload0 = EventOperand::Pack32_16_16(
            Box::new(EventOperand::ParentWorkId),
            Box::new(EventOperand::Constant(0)),
            Box::new(EventOperand::Constant(0)),
        );
        assert!(short_template_linkage(&candidate).is_err());
    }

    #[test]
    fn short_neighbor_limit_suffixes_reject_wrong_primary_and_ancestor() {
        use super::super::plan::{EventKind, EventOperand};
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("short").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let mut candidate = plan::lower(&fixture, &contract).unwrap();
        plan::populate_short_root_entry(&mut candidate).unwrap();
        plan::populate_short_root_return(&mut candidate).unwrap();
        plan::populate_short_and(&mut candidate).unwrap();
        plan::populate_short_left_literal(&mut candidate).unwrap();
        super::super::geometry::populate_short_geometry(&mut candidate).unwrap();
        plan::populate_short_neighbor_suffixes(&mut candidate).unwrap();
        assert!(short_limit_suffixes(&candidate).is_ok());
        candidate.limit_suffixes[0].primary = 6;
        assert!(short_limit_suffixes(&candidate).is_err());
        candidate.limit_suffixes[0].primary = 4;
        let leave = &mut candidate.limit_suffixes[0].steps[1];
        assert_eq!(leave.kind, EventKind::ActivationLeave);
        leave.payload0 = EventOperand::Constant(0);
        assert!(short_limit_suffixes(&candidate).is_err());
    }

    #[test]
    fn complete_short_proposal_shapes_reject_order_and_literal_changes() {
        use super::super::plan::EventOperand;
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("short").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let mut candidate = plan::lower(&fixture, &contract).unwrap();
        plan::populate_short_proposal(&mut candidate).unwrap();
        assert!(short_template_shapes(&candidate).is_ok());
        assert!(short_all_limit_suffixes(&candidate).is_ok());
        candidate.limit_suffixes[0].primary = 9;
        assert!(short_all_limit_suffixes(&candidate).is_err());
        candidate.limit_suffixes[0].primary = 4;
        let lhs = super::super::events::short_work_relationships(&candidate).unwrap()[3].operation;
        candidate.operations[lhs].facts.as_mut().unwrap().template[5].payload0 =
            EventOperand::Constant(1);
        assert!(short_template_shapes(&candidate).is_err());
        candidate.operations[lhs].facts.as_mut().unwrap().template[5].payload0 =
            EventOperand::Constant(0);
        candidate.operations[lhs]
            .facts
            .as_mut()
            .unwrap()
            .template
            .swap(2, 3);
        assert!(short_template_shapes(&candidate).is_err());
    }

    #[test]
    fn raw_literal_pairing_requires_its_approved_producer_and_role() {
        use super::super::plan::{
            ActivationSource, GenerationRule, OperationFacts, Responsibility, SlotRole, SlotSite,
            SlotValueKind,
        };
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("wide_trap").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let mut candidate = plan::lower(&fixture, &contract).unwrap();
        for op in &mut candidate.operations {
            op.facts = Some(OperationFacts {
                fuel_charge: 1,
                structural_depth: 1,
                continuation: None,
                slots: Vec::new(),
                template: Vec::new(),
                responsibility: Responsibility::Generated,
            });
        }
        let index = candidate
            .operations
            .iter()
            .position(|op| {
                op.expression
                    .as_ref()
                    .is_some_and(|e| matches!(&e.kind, ExprKind::IntegerLiteral(_)))
            })
            .unwrap();
        let owner = candidate.operations[index].function;
        let site = SlotSite {
            operation: index,
            role: SlotRole::Expression,
            subject: u32::try_from(index).unwrap(),
            owner_function: owner,
            value_kind: SlotValueKind::Range,
            nominal_type: 0xffff_fffd,
            activation: ActivationSource::Current,
            generation: GenerationRule::FirstForSemanticIdentity,
            color: 0,
            exits: Vec::new(),
        };
        candidate.operations[index]
            .facts
            .as_mut()
            .unwrap()
            .slots
            .push(site.clone());
        // This checks only scalar pairings. The empty templates do not grant
        // plan validity, emission authority or an execution result.
        assert!(scalar_pairings(&candidate).is_ok());
        let slot = &mut candidate.operations[index].facts.as_mut().unwrap().slots[0];
        slot.nominal_type = 2;
        assert!(scalar_pairings(&candidate).is_err());
        let slot = &mut candidate.operations[index].facts.as_mut().unwrap().slots[0];
        *slot = site.clone();
        slot.value_kind = SlotValueKind::WideSigned;
        assert!(scalar_pairings(&candidate).is_err());
        let slot = &mut candidate.operations[index].facts.as_mut().unwrap().slots[0];
        *slot = site;
        slot.role = SlotRole::ControlValue;
        assert!(scalar_pairings(&candidate).is_err());
    }

    #[test]
    fn source_bound_fuel_checks_reject_recharge_duplicate_and_reordering() {
        use super::super::plan::{CutKind, EventOperand};
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("wide_trap").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let mut candidate = plan::lower(&fixture, &contract).unwrap();
        plan::populate_wide_proposal(&mut candidate).unwrap();
        assert!(fuel_charge_bindings(&candidate).is_ok());
        let index = 0;
        candidate.operations[index]
            .facts
            .as_mut()
            .unwrap()
            .fuel_charge = 2;
        assert!(fuel_charge_bindings(&candidate).is_err());
        candidate.operations[index]
            .facts
            .as_mut()
            .unwrap()
            .fuel_charge = 1;
        let first = candidate.operations[index].facts.as_ref().unwrap().template[0].clone();
        candidate.operations[index].facts.as_mut().unwrap().template[0].payload1 =
            EventOperand::Constant(2);
        assert!(fuel_charge_bindings(&candidate).is_err());
        candidate.operations[index].facts.as_mut().unwrap().template[0] = first;
        let second = candidate.operations[index].facts.as_ref().unwrap().template[1].clone();
        candidate.operations[index].facts.as_mut().unwrap().template[1].cut = Some(CutKind::Fuel);
        assert!(fuel_charge_bindings(&candidate).is_err());
        candidate.operations[index].facts.as_mut().unwrap().template[1] = second;
        candidate.operations[index]
            .facts
            .as_mut()
            .unwrap()
            .template
            .swap(0, 1);
        assert!(fuel_charge_bindings(&candidate).is_err());
        candidate.operations[index]
            .facts
            .as_mut()
            .unwrap()
            .template
            .swap(0, 1);
        assert!(fuel_charge_bindings(&candidate).is_ok());
    }

    #[test]
    fn transient_slot_owner_guard_rejects_crossed_facts_subject_and_role() {
        use super::super::plan::SlotRole;
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("wide_trap").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let mut candidate = plan::lower(&fixture, &contract).unwrap();
        plan::populate_wide_proposal(&mut candidate).unwrap();
        assert!(transient_slot_owner_bindings(&candidate).is_ok());
        let source = candidate
            .operations
            .iter()
            .position(|op| {
                op.facts.as_ref().is_some_and(|facts| {
                    facts
                        .slots
                        .iter()
                        .any(|slot| slot.role == SlotRole::Expression)
                })
            })
            .unwrap();
        let destination = (0..candidate.operations.len())
            .find(|&index| index != source)
            .unwrap();
        let position = candidate.operations[source]
            .facts
            .as_ref()
            .unwrap()
            .slots
            .iter()
            .position(|slot| slot.role == SlotRole::Expression)
            .unwrap();
        let site = candidate.operations[source]
            .facts
            .as_mut()
            .unwrap()
            .slots
            .remove(position);
        candidate.operations[destination]
            .facts
            .as_mut()
            .unwrap()
            .slots
            .push(site.clone());
        assert!(transient_slot_owner_bindings(&candidate).is_err());
        candidate.operations[destination]
            .facts
            .as_mut()
            .unwrap()
            .slots
            .pop();
        candidate.operations[source]
            .facts
            .as_mut()
            .unwrap()
            .slots
            .insert(position, site.clone());
        candidate.operations[source].facts.as_mut().unwrap().slots[position].subject = u32::MAX;
        assert!(transient_slot_owner_bindings(&candidate).is_err());
        candidate.operations[source].facts.as_mut().unwrap().slots[position] = site.clone();
        candidate.operations[source].facts.as_mut().unwrap().slots[position].role =
            SlotRole::ReturnDelivery;
        assert!(transient_slot_owner_bindings(&candidate).is_err());
        candidate.operations[source].facts.as_mut().unwrap().slots[position] = site;
        assert!(transient_slot_owner_bindings(&candidate).is_ok());
    }

    #[test]
    fn expression_pairings_reject_wrong_kind_nominal_and_producer_identity() {
        use super::super::plan::{
            ActivationSource, GenerationRule, OperationFacts, Responsibility, SlotRole, SlotSite,
            SlotValueKind,
        };
        use crate::hir::ExprType;
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        for (root_name, selector, kind, nominal, wrong_kind, wrong_nominal) in [
            (
                "short",
                0,
                SlotValueKind::Bool,
                0xffff_fffe,
                SlotValueKind::State,
                0x8000_0000,
            ),
            (
                "wide_trap",
                1,
                SlotValueKind::Range,
                2,
                SlotValueKind::Range,
                0,
            ),
            (
                "compute",
                2,
                SlotValueKind::State,
                0x8000_0000,
                SlotValueKind::Bool,
                0xffff_fffe,
            ),
        ] {
            let root = fixture.executable().entry(root_name).unwrap();
            let contract = admit::admit(&fixture, root).unwrap();
            let mut candidate = plan::lower(&fixture, &contract).unwrap();
            for op in &mut candidate.operations {
                op.facts = Some(OperationFacts {
                    fuel_charge: 1,
                    structural_depth: 1,
                    continuation: None,
                    slots: Vec::new(),
                    template: Vec::new(),
                    responsibility: Responsibility::Generated,
                });
            }
            let index = candidate
                .operations
                .iter()
                .position(|op| {
                    op.expression.as_ref().is_some_and(|expression| {
                        match (selector, expression.ty) {
                            (0, ExprType::Bool)
                            | (1, ExprType::Range(crate::hir::RangeTypeId(2)))
                            | (2, ExprType::Record(crate::hir::RecordId(0))) => true,
                            _ => false,
                        }
                    })
                })
                .unwrap();
            let site = SlotSite {
                operation: index,
                role: SlotRole::Expression,
                subject: u32::try_from(index).unwrap(),
                owner_function: candidate.operations[index].function,
                value_kind: kind,
                nominal_type: nominal,
                activation: ActivationSource::Current,
                generation: GenerationRule::FirstForSemanticIdentity,
                color: 0,
                exits: Vec::new(),
            };
            candidate.operations[index]
                .facts
                .as_mut()
                .unwrap()
                .slots
                .push(site.clone());
            // Necessary-only pairing checks do not seal or authorize this plan.
            assert!(scalar_pairings(&candidate).is_ok());
            let slot = &mut candidate.operations[index].facts.as_mut().unwrap().slots[0];
            slot.value_kind = wrong_kind;
            slot.nominal_type = wrong_nominal;
            assert!(scalar_pairings(&candidate).is_err());
            let slot = &mut candidate.operations[index].facts.as_mut().unwrap().slots[0];
            *slot = site;
            slot.subject = u32::MAX;
            assert!(scalar_pairings(&candidate).is_err());
        }
    }

    #[test]
    fn transient_scalar_roles_reject_inconsistent_producer_pairings() {
        use super::super::plan::{
            ActivationSource, GenerationRule, OperationFacts, Responsibility, SlotRole, SlotSite,
            SlotValueKind,
        };
        use crate::hir::ExprType;
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        for (root_name, role, nominal) in [
            ("short", SlotRole::ControlValue, 0xffff_fffe),
            ("short", SlotRole::CallArgument, 0),
            ("wide_trap", SlotRole::CallResult, 2),
        ] {
            let root = fixture.executable().entry(root_name).unwrap();
            let contract = admit::admit(&fixture, root).unwrap();
            let mut candidate = plan::lower(&fixture, &contract).unwrap();
            for op in &mut candidate.operations {
                op.facts = Some(OperationFacts {
                    fuel_charge: 1,
                    structural_depth: 1,
                    continuation: None,
                    slots: Vec::new(),
                    template: Vec::new(),
                    responsibility: Responsibility::Generated,
                });
            }
            let index = candidate
                .operations
                .iter()
                .position(|op| {
                    op.expression.as_ref().is_some_and(|expression| match role {
                        SlotRole::ControlValue => expression.ty == ExprType::Bool,
                        SlotRole::CallArgument => {
                            expression.ty
                                == ExprType::Range(crate::hir::RangeTypeId(nominal as usize))
                        }
                        SlotRole::CallResult => {
                            expression.ty == ExprType::Range(crate::hir::RangeTypeId(2))
                                && matches!(&expression.kind, ExprKind::Call { .. })
                        }
                        _ => false,
                    })
                })
                .unwrap();
            let kind = if role == SlotRole::ControlValue {
                SlotValueKind::Bool
            } else {
                SlotValueKind::Range
            };
            let site = SlotSite {
                operation: index,
                role,
                subject: u32::try_from(index).unwrap(),
                owner_function: candidate.operations[index].function,
                value_kind: kind,
                nominal_type: nominal,
                activation: ActivationSource::Current,
                generation: GenerationRule::FirstForSemanticIdentity,
                color: 0,
                exits: Vec::new(),
            };
            candidate.operations[index]
                .facts
                .as_mut()
                .unwrap()
                .slots
                .push(site.clone());
            // Isolated pairing controls are not an admitted or executed plan.
            assert!(scalar_pairings(&candidate).is_ok());
            let slot = &mut candidate.operations[index].facts.as_mut().unwrap().slots[0];
            slot.value_kind = SlotValueKind::State;
            slot.nominal_type = 0x8000_0000;
            assert!(scalar_pairings(&candidate).is_err());
            let slot = &mut candidate.operations[index].facts.as_mut().unwrap().slots[0];
            *slot = site;
            slot.subject = u32::MAX;
            assert!(scalar_pairings(&candidate).is_err());
        }
    }
}
