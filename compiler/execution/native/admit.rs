//! Positive, structural N1 admission. This module grants no approval.
use super::super::contract::{Contract, Limits, Role};
use super::super::*;
use crate::{
    ast::BinaryOp,
    hir::{ExprKind, ExprType, ValueType},
    mir::{Statement, Terminator},
};

fn reject() -> ExecutionError {
    ExecutionError::integrity("N1 admission")
}
fn visit(attempt: Option<&super::Attempt<'_>>) -> Result<(), ExecutionError> {
    if let Some(attempt) = attempt {
        attempt.work(1)?;
    }
    Ok(())
}
fn expected_origin(function: usize, block: usize) -> Option<crate::mir::Origin> {
    use crate::mir::OriginKind::{If, Statement, While};
    let (kind, line, column, start, end) = match (function, block) {
        (0, 0) => (Statement, 8, 5, 257, 290),
        (1, 0) => (Statement, 11, 5, 334, 352),
        (2, 0 | 1 | 6) => (While, 15, 5, 421, 632),
        (2, 2 | 4 | 5) => (If, 17, 9, 487, 589),
        (2, 3) => (Statement, 24, 5, 637, 650),
        (3, 0) => (Statement, 29, 5, 733, 750),
        (4, 0) => (Statement, 32, 5, 784, 817),
        (5, 0) => (Statement, 35, 5, 855, 883),
        (6, 0) => (Statement, 38, 5, 921, 944),
        _ => return None,
    };
    Some(crate::mir::Origin {
        kind,
        span: crate::lexer::Span {
            line,
            column,
            start,
            end,
        },
    })
}
fn admitted_type(ty: ExprType) -> bool {
    match ty {
        ExprType::Bool | ExprType::IntegerLiteral => true,
        ExprType::Range(id) => id.0 < 3,
        ExprType::Record(id) => id.0 == 0,
        _ => false,
    }
}
fn admitted_value(ty: ValueType) -> bool {
    match ty {
        ValueType::Bool => true,
        ValueType::Range(id) => id.0 < 3,
        ValueType::Record(id) => id.0 == 0,
        _ => false,
    }
}
fn admitted_expr(
    e: &hir::TypedExpr,
    depth: usize,
    caller: FunctionId,
    attempt: Option<&super::Attempt<'_>>,
) -> Result<bool, ExecutionError> {
    visit(attempt)?;
    if depth > 4 || !admitted_type(e.ty) {
        return Ok(false);
    }
    let accepted = match &e.kind {
        ExprKind::BoolLiteral(_)
        | ExprKind::IntegerLiteral(_)
        | ExprKind::FormedRangeLiteral(_)
        | ExprKind::Parameter(_)
        | ExprKind::Local(_) => true,
        ExprKind::CopyFieldRead { record, field, .. } => record.0 == 0 && field.0 < 2,
        ExprKind::RecordConstruct { record, fields } => {
            if record.0 != 0 || caller.0 != 0 || fields.len() != 2 {
                return Ok(false);
            }
            for (field, expected) in fields.iter().zip([1, 0]) {
                visit(attempt)?;
                if field.field.0 != expected {
                    return Ok(false);
                }
            }
            for field in fields {
                visit(attempt)?;
                if !admitted_expr(&field.value, depth + 1, caller, attempt)? {
                    return Ok(false);
                }
            }
            true
        }
        ExprKind::Call {
            function,
            arguments,
        } => {
            if !matches!((caller.0, function.0), (2 | 3, 0 | 1) | (4, 1) | (6, 5))
                || arguments.len() != (if function.0 == 1 { 1 } else { 0 })
            {
                false
            } else {
                let mut all = true;
                for argument in arguments {
                    if !admitted_expr(argument, depth + 1, caller, attempt)? {
                        all = false;
                        break;
                    }
                }
                all
            }
        }
        ExprKind::Binary { op, left, right } => {
            matches!(
                op,
                BinaryOp::Subtract | BinaryOp::LessEqual | BinaryOp::Equal | BinaryOp::And
            ) && admitted_expr(left, depth + 1, caller, attempt)?
                && admitted_expr(right, depth + 1, caller, attempt)?
        }
        _ => false,
    };
    Ok(accepted)
}

/// Structural admission is necessary but not the complete NativePlanV1 proof.
/// The caller must retain the original executable and independently validate all
/// plan, source-association, event and geometry facts before invoking emitters.
pub(super) fn admit<'a>(
    fixture: &'a super::fixture::Fixture,
    root: FunctionId,
) -> Result<Contract<'a>, ExecutionError> {
    admit_with(fixture, root, None, None)
}

/// This witness is created only from the already retained Fixture and a
/// preexisting durable attempt. It is not a plan or replay authority.
pub(super) struct AdmittedAttempt<'a, 's> {
    // The contract must be destroyed before its owned allocation scope is
    // reconciled. Neither field may be released independently by a caller.
    contract: Option<Contract<'a>>,
    cleanup: Option<super::CleanupScope<'s, 'a>>,
    attempt: &'s super::Attempt<'a>,
}
impl<'a, 's> AdmittedAttempt<'a, 's> {
    pub(super) fn contract(&self) -> &Contract<'a> {
        self.contract.as_ref().expect("live admitted contract")
    }
    pub(super) fn attempt(&self) -> &'s super::Attempt<'a> {
        self.attempt
    }
    pub(super) fn custody_cleanup(&self) -> &super::CleanupScope<'s, 'a> {
        self.cleanup.as_ref().expect("live admitted contract scope")
    }
}
impl Drop for AdmittedAttempt<'_, '_> {
    fn drop(&mut self) {
        // The attempt consumes both the object and its scope, then destroys
        // the object before reconciling its accounted storage.
        if let Some(cleanup) = self.cleanup.take() {
            // SAFETY: this private owner was built with the matching attempt
            // and consumes its sole Contract here; the helper destroys it
            // before reconciling the scope that paid for its vectors.
            unsafe {
                cleanup.destroy_contract(self.contract.take());
            }
        }
    }
}
pub(super) fn admit_accounted<'a, 's>(
    attempt: &'s super::Attempt<'a>,
) -> Result<AdmittedAttempt<'a, 's>, ExecutionError> {
    let mut cleanup = attempt.cleanup_scope();
    let extracted = admit_with(
        attempt.fixture(),
        attempt.root(),
        Some(attempt),
        Some(&mut cleanup),
    )
    .map_err(|error| attempt.fail(error));
    match extracted {
        Ok(contract) => Ok(AdmittedAttempt {
            contract: Some(contract),
            cleanup: Some(cleanup),
            attempt,
        }),
        Err(error) => {
            // A partial extraction is already destroyed on this return path.
            // SAFETY: admit_with has returned, so its partial extraction and
            // any completed local Contract have already been destroyed.
            unsafe {
                cleanup.destroy_contract(None);
            }
            Err(error)
        }
    }
}

fn admit_with<'a>(
    fixture: &'a super::fixture::Fixture,
    root: FunctionId,
    attempt: Option<&super::Attempt<'a>>,
    mut cleanup: Option<&mut super::CleanupScope<'_, 'a>>,
) -> Result<Contract<'a>, ExecutionError> {
    visit(attempt)?;
    let executable = fixture.executable();
    let (closure, statements, terminators, expressions): (&[usize], usize, usize, usize) =
        match root.0 {
            2 => (&[2, 0, 1], 5, 9, 23),
            3 => (&[3, 0, 1], 2, 3, 10),
            4 => (&[4, 1], 0, 2, 9),
            6 => (&[6, 5], 0, 2, 4),
            _ => return Err(reject()),
        };
    if attempt.is_none() {
        executable.validate()?;
    }
    // The accounted branch may skip the repeated validation only because
    // Fixture::prepare sealed and validated this exact immutable executable.
    // Contract extraction and every actual admission source visit still charge.
    let p = &executable.program;
    if p.trusted.is_some()
        || !p.results.is_empty()
        || !p.resources.leaves.is_empty()
        || !p.resources.operations.is_empty()
        || p.ranges.len() != 3
        || p.records.len() != 1
        || p.fields.len() != 2
        || p.functions.len() != 7
        || p.locals.len() != 3
        || p.parameters.len() != 1
    {
        return Err(reject());
    }
    for (index, (min, max)) in [(0, 1000), (0, 64), (i64::MIN, i64::MAX)]
        .into_iter()
        .enumerate()
    {
        visit(attempt)?;
        let range = &p.ranges[index];
        if range.id.0 != index || range.min != min || range.max != max {
            return Err(reject());
        }
    }
    visit(attempt)?;
    let record = &p.records[0];
    if record.id.0 != 0 || record.fields.len() != 2 {
        return Err(reject());
    }
    for (member, expected) in record.fields.iter().zip([0, 1]) {
        visit(attempt)?;
        if member.0 != expected {
            return Err(reject());
        }
    }
    for (index, field) in p.fields.iter().enumerate() {
        visit(attempt)?;
        if field.id.0 != index
            || field.record.0 != 0
            || field.ty != ValueType::Range(hir::RangeTypeId(index))
        {
            return Err(reject());
        }
    }
    let state = ValueType::Record(hir::RecordId(0));
    let word = ValueType::Range(hir::RangeTypeId(0));
    let wide = ValueType::Range(hir::RangeTypeId(2));
    for (i, (owner, ty, mutable)) in [(2, state, true), (2, word, false), (3, state, true)]
        .into_iter()
        .enumerate()
    {
        visit(attempt)?;
        let local = &p.locals[i];
        if local.id.0 != i
            || local.function.0 != owner
            || local.ty != ty
            || local.mutable != mutable
        {
            return Err(reject());
        }
    }
    visit(attempt)?;
    let param = &p.parameters[0];
    if param.id.0 != 0 || param.function.0 != 1 || param.ty != hir::ParameterType::Value(word) {
        return Err(reject());
    }
    let contract = match attempt {
        Some(attempt) => Contract::extract_for_native(
            executable,
            root,
            Limits::default(),
            attempt,
            cleanup.as_deref_mut().ok_or_else(reject)?,
        )?,
        None => Contract::extract(executable, root, Limits::default())?,
    };
    match attempt {
        Some(attempt) => {
            contract.validate_for_native(attempt, cleanup.as_deref_mut().ok_or_else(reject)?)?
        }
        None => contract.validate()?,
    }
    if contract.functions().len() != closure.len() {
        return Err(reject());
    }
    for (function, &expected) in contract.functions().iter().zip(closure) {
        visit(attempt)?;
        if function.0 != expected {
            return Err(reject());
        }
    }
    if contract.functions().len() > 3 || contract.sites().len() + contract.functions().len() > 64 {
        return Err(reject());
    }
    let mut sc = 0;
    let mut tc = 0;
    let mut ec = 0;
    let mut blocks = 0;
    for id in contract.functions() {
        visit(attempt)?;
        let id = *id;
        visit(attempt)?;
        let source = p.function(id).as_ordinary().ok_or_else(reject)?;
        let return_type = match id.0 {
            0 | 2 => state,
            1 | 3 => word,
            4 => ValueType::Bool,
            5 | 6 => wide,
            _ => return Err(reject()),
        };
        let parameter_count = if id.0 == 1 { 1 } else { 0 };
        if source.return_type != Some(return_type) || source.parameters.len() != parameter_count {
            return Err(reject());
        }
        if id.0 == 1 {
            visit(attempt)?;
            if source.parameters[0].0 != 0 {
                return Err(reject());
            }
        }
        if source.effects.set() != crate::effects::EffectSet::EMPTY
            || source.return_type.is_none()
            || !source.return_type.is_some_and(admitted_value)
        {
            return Err(reject());
        }
        let function = executable.function_with_work(id, || visit(attempt))?;
        if function.entry().0 != 0 || function.blocks().len() != (if id.0 == 2 { 7 } else { 1 }) {
            return Err(reject());
        }
        if function.effects().set() != crate::effects::EffectSet::EMPTY
            || function.cleanup.is_some()
            || function.temporaries.is_some()
            || !function.cleanup_effect_sites.is_empty()
            || !function.direct_effects.is_empty()
        {
            return Err(reject());
        }
        for (block_id, block) in function.blocks() {
            visit(attempt)?;
            blocks += 1;
            if block_id.0 >= 9 || blocks > 9 {
                return Err(reject());
            }
            let origin = executable.origin_with_work(id, block_id, || visit(attempt))?;
            if Some(origin) != expected_origin(id.0, block_id.0) {
                return Err(reject());
            }
            for stmt in block.statements() {
                visit(attempt)?;
                let accepted = match stmt {
                    Statement::Let { initializer, .. } => {
                        admitted_expr(initializer, 1, id, attempt)?
                    }
                    Statement::CopyFieldAssign {
                        record,
                        field,
                        value,
                        ..
                    } => record.0 == 0 && field.0 < 2 && admitted_expr(value, 1, id, attempt)?,
                    _ => false,
                };
                if !accepted {
                    return Err(reject());
                }
            }
            visit(attempt)?;
            let accepted = match block.terminator() {
                Terminator::Goto { .. } => true,
                Terminator::Branch { condition, .. } => admitted_expr(condition, 1, id, attempt)?,
                Terminator::Return { value } => admitted_expr(value, 1, id, attempt)?,
                _ => false,
            };
            if !accepted {
                return Err(reject());
            }
        }
    }
    for site in contract.sites() {
        visit(attempt)?;
        match site.role {
            Role::Statement => sc += 1,
            Role::Terminator => tc += 1,
            Role::Expression => ec += 1,
        }
    }
    if (sc, tc, ec) != (statements, terminators, expressions) {
        return Err(reject());
    }
    Ok(contract)
}

#[cfg(test)]
mod tests {
    use super::super::fixture::{Fixture, Request};
    use super::*;
    use crate::mir::BasicBlockId;

    const STORAGE: usize = 20_000_000;

    #[test]
    fn frozen_short_admission_exact_work_and_one_short() {
        let root = FunctionId(4);
        let request =
            Request::new(Fixture::prepare(Fixture::frozen_bytes()).unwrap(), root).unwrap();
        // Terminal escrow, 13 declarations/admission visits, 59 extraction
        // units, 181 validation units, and 56 closure/structural/site visits.
        let exact = 1 + 13 + 59 + 181 + 56;
        for work in [exact, exact - 1] {
            let attempt = request.begin_attempt(work, STORAGE).unwrap();
            let result = admit_accounted(&attempt);
            if work == exact {
                let admitted = result.unwrap();
                assert_eq!(admitted.contract().functions(), &[root, FunctionId(1)]);
                assert_eq!(admitted.contract().sites().len(), 11);
                drop(admitted);
                assert_eq!(attempt.remaining(), (0, STORAGE, 1));
                attempt.finish_closed().unwrap();
            } else {
                let error = result.err().unwrap();
                assert_eq!(error.kind, ErrorKind::ConfiguredLimit("N1 attempt work"));
                assert_eq!(attempt.remaining(), (0, STORAGE, 1));
                assert_eq!(attempt.finish_closed().unwrap_err(), error);
            }
        }
    }

    #[test]
    fn frozen_compute_origin_charges_first_matches_and_origin_row() {
        let root = FunctionId(2);
        let request =
            Request::new(Fixture::prepare(Fixture::frozen_bytes()).unwrap(), root).unwrap();
        let executable = request.fixture().executable();
        // Escrow, three MIR functions through compute, one block, one origin.
        let exact = 1 + 3 + 1 + 1;
        for work in [exact, exact - 1] {
            let attempt = request.begin_attempt(work, STORAGE).unwrap();
            attempt.require_executable(executable).unwrap();
            let result = executable.origin_with_work(root, BasicBlockId(0), || attempt.work(1));
            assert_eq!(attempt.remaining(), (0, STORAGE, 1));
            if work == exact {
                assert_eq!(Some(result.unwrap()), expected_origin(2, 0));
                attempt.finish_closed().unwrap();
            } else {
                let error = result.unwrap_err();
                assert_eq!(error.kind, ErrorKind::ConfiguredLimit("N1 attempt work"));
                assert_eq!(attempt.finish_closed().unwrap_err(), error);
            }
        }
    }
}
