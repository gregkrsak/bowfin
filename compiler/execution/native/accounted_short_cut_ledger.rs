//! Ordered nominal cuts for the admitted short root.
//!
//! Project the private machine segments, then check every cut against an
//! independent original-MIR derivation. This ledger owns neither an execution
//! view nor an emission, replay, or native capability.

use super::super::{contract::Role, CheckedExecutable, ExecutionError};
use super::accounted_machine_follow::{FollowPhase, FollowPrefix};
use super::accounted_machine_next::{NextGate, NextPhase, NextPrefix, NextRow, NextTaskKind};
use super::accounted_machine_prefix::{MachineTaskPrefix, PrefixGate, PrefixPhase, PrefixRow};
use super::admit::AdmittedAttempt;
use super::fixture::CleanupScope;
use crate::ast::BinaryOp;
use crate::hir::{ExprKind, ExprType, FunctionId, TypedExpr, ValueType};
use crate::lexer::Span;
use crate::mir::{BasicBlockId, Origin, OriginKind, Terminator};

const SHORT: FunctionId = FunctionId(4);
const CUT_COUNT: usize = 14;

fn mismatch() -> ExecutionError {
    ExecutionError::integrity("N1 nominal short cut ledger")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ShortCutSite {
    EntryFuel,
    EntryDepth,
    FrameReserve,
    RootDriveGrowth,
    ReturnFuel,
    ReturnOperandGrowth,
    AndFuel,
    AndDepth,
    AndLeftGrowth,
    LeftFuel,
    LeftDepth,
    LeftPublication,
    AndPublication,
    ReturnPublication,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ShortCutOwner {
    pub(super) operation: u32,
    pub(super) contract_site: Option<usize>,
    pub(super) ordinal: u32,
    pub(super) origin: Span,
    pub(super) origin_kind: OriginKind,
    pub(super) expression: Option<Span>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ShortCut {
    pub(super) site: ShortCutSite,
    pub(super) owner: ShortCutOwner,
    pub(super) kind: NextGate,
    pub(super) before: u64,
    pub(super) prospective: u64,
    /// The detached Bool carried into a continuation's publication boundary.
    pub(super) held: Option<bool>,
}

pub(super) struct ShortCutLedger {
    request: u64,
    attempt: u64,
    root: FunctionId,
    executable: *const CheckedExecutable,
    pub(super) rows: Vec<ShortCut>,
}

fn origin(admitted: &AdmittedAttempt<'_, '_>) -> Result<Origin, ExecutionError> {
    let attempt = admitted.attempt();
    let executable = admitted.contract().executable;
    let function = executable.function_with_work(SHORT, || attempt.work(1))?;
    executable.origin_with_work(SHORT, function.entry(), || attempt.work(1))
}

fn projected_owner(
    operation: u32,
    ordinal: u32,
    origin: Span,
    origin_kind: OriginKind,
    expression: Option<Span>,
) -> ShortCutOwner {
    ShortCutOwner {
        operation,
        contract_site: operation
            .checked_sub(1)
            .and_then(|index| usize::try_from(index).ok()),
        ordinal,
        origin,
        origin_kind,
        expression,
    }
}

fn prefix_owner(row: &PrefixRow, origin_kind: OriginKind) -> ShortCutOwner {
    projected_owner(
        row.operation,
        row.occurrence,
        row.origin,
        origin_kind,
        row.expression,
    )
}

fn next_owner(row: &NextRow, origin_kind: OriginKind) -> Result<ShortCutOwner, ExecutionError> {
    Ok(projected_owner(
        row.operation,
        row.nominal_ordinal.ok_or_else(mismatch)?,
        row.origin,
        origin_kind,
        row.expression,
    ))
}

fn increment(value: u64, amount: u64) -> Result<u64, ExecutionError> {
    value.checked_add(amount).ok_or_else(mismatch)
}

pub(super) fn build(
    admitted: &AdmittedAttempt<'_, '_>,
    prefix: &MachineTaskPrefix,
    next: &NextPrefix,
    follow: &FollowPrefix,
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<ShortCutLedger, ExecutionError> {
    let attempt = admitted.attempt();
    cleanup.require_attempt(attempt)?;
    let keys = (
        attempt.request_identity(),
        attempt.identity(),
        attempt.root(),
        admitted.contract().executable as *const CheckedExecutable,
    );
    for observed in [
        (
            prefix.request_id,
            prefix.attempt_id,
            prefix.root,
            prefix.executable,
        ),
        (next.request_id, next.attempt_id, next.root, next.executable),
        (
            follow.request_id,
            follow.attempt_id,
            follow.root,
            follow.executable,
        ),
    ] {
        if observed != keys {
            return Err(ExecutionError::integrity("N1 foreign short cut history"));
        }
    }
    if keys.2 != SHORT || admitted.contract().entry() != SHORT {
        return Err(attempt.fail(mismatch()));
    }

    project(admitted, prefix, next, follow, cleanup)
        .map(|rows| ShortCutLedger {
            request: keys.0,
            attempt: keys.1,
            root: keys.2,
            executable: keys.3,
            rows,
        })
        .map_err(|error| attempt.fail(error))
}

fn project(
    admitted: &AdmittedAttempt<'_, '_>,
    prefix: &MachineTaskPrefix,
    next: &NextPrefix,
    follow: &FollowPrefix,
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<Vec<ShortCut>, ExecutionError> {
    use ShortCutSite as Site;

    let attempt = admitted.attempt();
    let block_kind = origin(admitted)?.kind;
    let mut rows = Vec::new();
    cleanup.reserve_allocation(1)?;
    attempt.reserve_vec(&mut rows, CUT_COUNT, cleanup)?;
    let mut push = |row| -> Result<(), ExecutionError> {
        attempt.work(1)?;
        if rows.len() == CUT_COUNT {
            return Err(mismatch());
        }
        rows.push(row);
        Ok(())
    };

    let mut previous: Option<&PrefixRow> = None;
    for row in &prefix.rows {
        attempt.work(1)?;
        if let Some(gate) = row.gate {
            use PrefixPhase as Phase;
            let (site, owner) = match row.phase {
                Phase::EntryFuel => (
                    Site::EntryFuel,
                    prefix_owner(row, OriginKind::FunctionBoundary),
                ),
                Phase::EntryDepth => (
                    Site::EntryDepth,
                    prefix_owner(row, OriginKind::FunctionBoundary),
                ),
                Phase::FrameReserve => (
                    Site::FrameReserve,
                    prefix_owner(row, OriginKind::FunctionBoundary),
                ),
                Phase::QueueRootDrive => (
                    Site::RootDriveGrowth,
                    prefix_owner(row, OriginKind::FunctionBoundary),
                ),
                Phase::FirstSiteFuel => (Site::ReturnFuel, prefix_owner(row, block_kind)),
                Phase::QueueEval => {
                    // QueueEval labels the child pushed. Its growth belongs
                    // to the still-executing Return which queued it.
                    let parent = previous
                        .filter(|prior| prior.phase == Phase::QueueReturn)
                        .ok_or_else(mismatch)?;
                    (Site::ReturnOperandGrowth, prefix_owner(parent, block_kind))
                }
                _ => return Err(mismatch()),
            };
            let (kind, before, prospective) = match gate {
                PrefixGate::Fuel => (
                    NextGate::Fuel,
                    previous.map_or(0, |prior| prior.steps),
                    row.steps,
                ),
                PrefixGate::CallDepth => {
                    let before = u64::from(row.frame_count);
                    (NextGate::CallDepth, before, increment(before, 1)?)
                }
                PrefixGate::Storage => (
                    NextGate::Storage,
                    previous.ok_or_else(mismatch)?.storage,
                    row.prospective_storage,
                ),
            };
            push(ShortCut {
                site,
                owner,
                kind,
                before,
                prospective,
                held: None,
            })?;
        }
        previous = Some(row);
    }

    // The selected root Return's operand Eval starts at depth one. The
    // checked Prefix row records its action but does not carry a depth field.
    let operand_depth = 1;
    let mut previous: Option<&NextRow> = None;
    for row in &next.rows {
        attempt.work(1)?;
        if let Some(kind) = row.gate {
            use NextPhase as Phase;
            let prior = previous.ok_or_else(mismatch)?;
            let (site, owner) = match row.phase {
                Phase::EvalFuel => (Site::AndFuel, next_owner(row, block_kind)?),
                Phase::ExpressionDepth => (Site::AndDepth, next_owner(row, block_kind)?),
                Phase::QueueLeft if prior.phase == Phase::QueueShortCircuit => {
                    // The Eval for the left child is the push subject. The
                    // parent And is the operation executing this reserve.
                    (Site::AndLeftGrowth, next_owner(prior, block_kind)?)
                }
                _ => return Err(mismatch()),
            };
            let (before, prospective) = match kind {
                NextGate::Fuel => (prior.steps, row.steps),
                NextGate::ExpressionDepth => (0, operand_depth),
                NextGate::Storage => (prior.storage, row.prospective_storage),
                NextGate::CallDepth => return Err(mismatch()),
            };
            push(ShortCut {
                site,
                owner,
                kind,
                before,
                prospective,
                held: None,
            })?;
        }
        previous = Some(row);
    }

    attempt.work(1)?;
    let before_follow = next.rows.last().ok_or_else(mismatch)?;
    // QueueLeft has filled the top cell. Its already-checked Eval descriptor
    // supplies the attempted depth rather than a value inferred from a peer.
    let top = before_follow
        .queue_capacity
        .checked_sub(1)
        .ok_or_else(mismatch)?;
    let left_depth = before_follow
        .queue
        .get(usize::from(top))
        .and_then(Option::as_ref)
        .filter(|task| task.kind == NextTaskKind::Eval)
        .map(|task| u64::from(task.depth))
        .ok_or_else(mismatch)?;
    let mut steps = before_follow.steps;
    for row in &follow.rows {
        attempt.work(1)?;
        if let Some(kind) = row.gate {
            let site = match row.phase {
                FollowPhase::ShortLeftFuel => Site::LeftFuel,
                FollowPhase::ShortLeftDepth => Site::LeftDepth,
                FollowPhase::ValueReserve => Site::LeftPublication,
                FollowPhase::ReserveShortResult => Site::AndPublication,
                FollowPhase::ReserveShortDelivery => Site::ReturnPublication,
                _ => return Err(mismatch()),
            };
            let (before, prospective) = match kind {
                NextGate::Fuel => (steps, row.steps),
                NextGate::ExpressionDepth => (operand_depth, left_depth),
                NextGate::Storage => (row.storage, row.prospective_storage),
                NextGate::CallDepth => return Err(mismatch()),
            };
            push(ShortCut {
                site,
                owner: projected_owner(
                    row.operation,
                    row.nominal_ordinal.ok_or_else(mismatch)?,
                    row.origin,
                    block_kind,
                    row.expression,
                ),
                kind,
                before,
                prospective,
                held: row.pending_value,
            })?;
        }
        steps = row.steps;
    }
    if rows.len() != CUT_COUNT {
        return Err(mismatch());
    }
    Ok(rows)
}

fn original_owner(
    admitted: &AdmittedAttempt<'_, '_>,
    block: BasicBlockId,
    block_origin: Origin,
    expression: Option<&TypedExpr>,
    ordinal: u32,
) -> Result<ShortCutOwner, ExecutionError> {
    let attempt = admitted.attempt();
    let contract = admitted.contract();
    let mut expression_site = None;
    if let Some(expression) = expression {
        for &(original, site) in contract.expressions() {
            attempt.work(1)?;
            if std::ptr::eq(original, expression) && expression_site.replace(site).is_some() {
                return Err(mismatch());
            }
        }
        if expression_site.is_none() {
            return Err(mismatch());
        }
    }
    let (role, span) = expression.map_or((Role::Terminator, block_origin.span), |expression| {
        (Role::Expression, expression.span)
    });
    let mut site_ordinal = None;
    for site in contract.sites() {
        attempt.work(1)?;
        if site.function == SHORT
            && site.block == block
            && site.statement == 0
            && site.role == role
            && site.origin == span
            && expression_site.map_or(true, |index| site.ordinal == index)
            && site_ordinal.replace(site.ordinal).is_some()
        {
            return Err(mismatch());
        }
    }
    // The original selected root appears first in the checked closure. The
    // entry operation is zero, before the root's original Contract sites.
    let site = site_ordinal.ok_or_else(mismatch)?;
    let operation = site.checked_add(1).ok_or_else(mismatch)?;
    Ok(ShortCutOwner {
        operation: u32::try_from(operation).map_err(|_| mismatch())?,
        contract_site: Some(site),
        ordinal,
        origin: block_origin.span,
        origin_kind: block_origin.kind,
        expression: expression.map(|selected| selected.span),
    })
}

/// Derive the finite successful cut sequence directly from the approved
/// Return of And(false, rhs). Neither submitted diagnostic row nor interpreter
/// capture is an input. No dynamic authority is issued.
pub(super) fn expected(
    admitted: &AdmittedAttempt<'_, '_>,
) -> Result<[ShortCut; CUT_COUNT], ExecutionError> {
    use NextGate as Gate;
    use ShortCutSite as Site;

    let attempt = admitted.attempt();
    let contract = admitted.contract();
    attempt.require_executable(contract.executable)?;
    attempt.work(1)?;
    if attempt.root() != SHORT
        || contract.entry() != SHORT
        || contract.functions().first() != Some(&SHORT)
    {
        return Err(mismatch());
    }
    let original = contract
        .executable
        .function_with_work(SHORT, || attempt.work(1))?;
    let mut blocks = original.blocks();
    let (block, body) = blocks.next().ok_or_else(mismatch)?;
    attempt.work(1)?;
    if block != original.entry()
        || blocks.next().is_some()
        || !body.statements().is_empty()
        || original.cleanup.is_some()
        || original.temporaries.is_some()
    {
        return Err(mismatch());
    }
    let Terminator::Return { value } = body.terminator() else {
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
    if value.ty != ExprType::Bool
        || left.ty != ExprType::Bool
        || !matches!(left.kind, ExprKind::BoolLiteral(false))
    {
        return Err(mismatch());
    }
    let declaration = contract
        .executable
        .program
        .functions()
        .get(SHORT.0)
        .ok_or_else(mismatch)?;
    let function = declaration.as_ordinary().ok_or_else(mismatch)?;
    if declaration.id() != SHORT
        || !function.parameters.is_empty()
        || function.return_type != Some(ValueType::Bool)
    {
        return Err(mismatch());
    }
    let block_origin = contract
        .executable
        .origin_with_work(SHORT, block, || attempt.work(1))?;
    let entry = ShortCutOwner {
        operation: 0,
        contract_site: None,
        ordinal: 0,
        origin: declaration.span(),
        origin_kind: OriginKind::FunctionBoundary,
        expression: None,
    };
    let ret = original_owner(admitted, block, block_origin, None, 1)?;
    let and = original_owner(admitted, block, block_origin, Some(value), 2)?;
    let left = original_owner(admitted, block, block_origin, Some(left), 3)?;

    // An empty frame is reserved, then three pushes find the Task vector
    // full. The Return and ShortCircuit continuations reuse the popped Task
    // cell; each following child push is the applicable growth. The first
    // Bool publication grows Values once; later pops retain that backing.
    let schedule = contract.schedule();
    let frame = u64::try_from(schedule.machine[0]).map_err(|_| mismatch())?;
    let task = u64::try_from(schedule.machine[1]).map_err(|_| mismatch())?;
    let value = u64::try_from(schedule.machine[2]).map_err(|_| mismatch())?;
    let drive = increment(frame, task)?;
    let operand = increment(drive, task)?;
    let left_push = increment(operand, task)?;
    let published = increment(left_push, value)?;
    let fuel = contract.schema().fuel_unit();
    let second_fuel = increment(fuel, fuel)?;
    let third_fuel = increment(second_fuel, fuel)?;
    let fourth_fuel = increment(third_fuel, fuel)?;
    let cut = |site, owner, kind, before, prospective| ShortCut {
        site,
        owner,
        kind,
        before,
        prospective,
        held: None,
    };
    Ok([
        cut(Site::EntryFuel, entry, Gate::Fuel, 0, fuel),
        cut(Site::EntryDepth, entry, Gate::CallDepth, 0, 1),
        cut(Site::FrameReserve, entry, Gate::Storage, 0, frame),
        cut(Site::RootDriveGrowth, entry, Gate::Storage, frame, drive),
        cut(Site::ReturnFuel, ret, Gate::Fuel, fuel, second_fuel),
        cut(
            Site::ReturnOperandGrowth,
            ret,
            Gate::Storage,
            drive,
            operand,
        ),
        cut(Site::AndFuel, and, Gate::Fuel, second_fuel, third_fuel),
        cut(Site::AndDepth, and, Gate::ExpressionDepth, 0, 1),
        cut(Site::AndLeftGrowth, and, Gate::Storage, operand, left_push),
        cut(Site::LeftFuel, left, Gate::Fuel, third_fuel, fourth_fuel),
        cut(Site::LeftDepth, left, Gate::ExpressionDepth, 1, 2),
        cut(
            Site::LeftPublication,
            left,
            Gate::Storage,
            left_push,
            published,
        ),
        ShortCut {
            held: Some(false),
            ..cut(
                Site::AndPublication,
                and,
                Gate::Storage,
                published,
                published,
            )
        },
        ShortCut {
            held: Some(false),
            ..cut(
                Site::ReturnPublication,
                ret,
                Gate::Storage,
                published,
                published,
            )
        },
    ])
}

pub(super) fn validate(
    admitted: &AdmittedAttempt<'_, '_>,
    candidate: &ShortCutLedger,
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    if candidate.request != attempt.request_identity()
        || candidate.attempt != attempt.identity()
        || candidate.root != attempt.root()
        || candidate.executable != admitted.contract().executable
    {
        return Err(ExecutionError::integrity("N1 foreign short cut ledger"));
    }
    let check = || {
        let expected = expected(admitted)?;
        attempt.work(1)?;
        if candidate.rows.len() != expected.len() {
            return Err(mismatch());
        }
        for (observed, required) in candidate.rows.iter().zip(expected) {
            attempt.work(1)?;
            if *observed != required {
                return Err(mismatch());
            }
        }
        Ok(())
    };
    check().map_err(|error| attempt.fail(error))
}
