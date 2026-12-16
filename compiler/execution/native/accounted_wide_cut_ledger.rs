//! Ordered nominal EV2 cut ledger for the admitted wide-trap root.
//!
//! The proposal projects checked Machine segments. The validator binds that
//! stream to the independently checked original-MIR reach order and sealed
//! schedule. The ledger has no carrier, invocation or replay authority.

use super::super::{CheckedExecutable, ExecutionError};
use super::accounted_machine_callee::{CalleePhase, CalleePrefix, CalleeValue};
use super::accounted_machine_callee_cuts::{CalleeCutOutcome, CalleeCutPartitions};
use super::accounted_machine_follow::{FollowPhase, FollowPrefix};
use super::accounted_machine_follow_cuts::FollowCutDimension;
use super::accounted_machine_next::{NextGate, NextPhase, NextPrefix, NextTaskKind};
use super::accounted_machine_prefix::{MachineTaskPrefix, PrefixGate, PrefixPhase};
use super::accounted_occurrences::OrderedNominal;
use super::admit::AdmittedAttempt;
use super::fixture::{Attempt, CleanupScope};
use super::plan::PlanRole;
use crate::ast::BinaryOp;
use crate::hir::{ExprKind, FunctionId};
use crate::mir::Terminator;

const CUT_COUNT: usize = 24;
const ROOT: FunctionId = FunctionId(6);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CutSite {
    Charge,
    Depth,
    FrameReserve,
    RootDrive,
    RootOperand,
    QueueRight,
    QueueLeft,
    CalleeOperand,
    ValuePublication,
    ReturnPublication,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct WideCut {
    pub(super) operation: u32,
    pub(super) ordinal: u32,
    pub(super) site: CutSite,
    pub(super) kind: NextGate,
    pub(super) before: u64,
    pub(super) prospective: u64,
}

type Identity = (u64, u64, FunctionId, *const CheckedExecutable);

pub(super) struct WideCutLedger {
    identity: Identity,
    pub(super) rows: Vec<WideCut>,
}

fn identity(admitted: &AdmittedAttempt<'_, '_>) -> Identity {
    let attempt = admitted.attempt();
    (
        attempt.request_identity(),
        attempt.identity(),
        attempt.root(),
        admitted.contract().executable,
    )
}

fn mismatch() -> ExecutionError {
    ExecutionError::integrity("N1 original wide EV2 cut ledger")
}

fn require(attempt: &Attempt<'_>, predicate: bool) -> Result<(), ExecutionError> {
    attempt.work(1)?;
    if predicate {
        Ok(())
    } else {
        Err(mismatch())
    }
}

fn project(
    admitted: &AdmittedAttempt<'_, '_>,
    prefix: &MachineTaskPrefix,
    next: &NextPrefix,
    follow: &FollowPrefix,
    callee: &CalleePrefix,
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<Vec<WideCut>, ExecutionError> {
    use CutSite as S;
    use NextGate as G;

    let attempt = admitted.attempt();
    let mut cuts = Vec::new();
    cleanup.reserve_allocation(1)?;
    attempt.reserve_vec(&mut cuts, CUT_COUNT, cleanup)?;
    let mut active = None;
    let mut last_steps = 0;
    let mut last_storage = 0;
    let mut append = |site: S, kind: G, ordinal: u32, operation: u32, before, prospective| {
        attempt.work(1)?;
        if cuts.len() >= CUT_COUNT {
            return Err(mismatch());
        }
        cuts.push(WideCut {
            operation,
            ordinal,
            site,
            kind,
            before,
            prospective,
        });
        Ok(())
    };

    for row in &prefix.rows {
        attempt.work(1)?;
        if row.gate == Some(PrefixGate::Fuel) {
            active = Some((row.occurrence, row.operation));
        }
        if let Some(gate) = row.gate {
            let (ordinal, operation) = active.ok_or_else(mismatch)?;
            let (site, kind, before, prospective) = match (row.phase, gate) {
                (PrefixPhase::EntryFuel | PrefixPhase::FirstSiteFuel, PrefixGate::Fuel) => {
                    (S::Charge, G::Fuel, last_steps, row.steps)
                }
                (PrefixPhase::EntryDepth, PrefixGate::CallDepth) => (S::Depth, G::CallDepth, 0, 1),
                (PrefixPhase::FrameReserve, PrefixGate::Storage) => (
                    S::FrameReserve,
                    G::Storage,
                    last_storage,
                    row.prospective_storage,
                ),
                (PrefixPhase::QueueRootDrive | PrefixPhase::QueueEval, PrefixGate::Storage) => {
                    let site = if row.phase == PrefixPhase::QueueRootDrive {
                        S::RootDrive
                    } else {
                        S::RootOperand
                    };
                    (site, G::Storage, last_storage, row.prospective_storage)
                }
                _ => return Err(mismatch()),
            };
            append(site, kind, ordinal, operation, before, prospective)?;
        }
        last_steps = row.steps;
        last_storage = row.storage;
    }

    for row in &next.rows {
        attempt.work(1)?;
        if row.gate == Some(G::Fuel) {
            active = Some((row.nominal_ordinal.ok_or_else(mismatch)?, row.operation));
        }
        if let Some(kind) = row.gate {
            let (ordinal, operation) = active.ok_or_else(mismatch)?;
            let (site, before, prospective) = match (row.phase, kind) {
                (NextPhase::EvalFuel | NextPhase::LeftFuel | NextPhase::EntryFuel, G::Fuel) => {
                    (S::Charge, last_steps, row.steps)
                }
                (NextPhase::ExpressionDepth, G::ExpressionDepth) => (S::Depth, 0, 1),
                (NextPhase::LeftDepth, G::ExpressionDepth) => (S::Depth, 1, 2),
                (NextPhase::EntryDepth, G::CallDepth) => {
                    let current = u64::from(row.frame_count);
                    (
                        S::Depth,
                        current,
                        current.checked_add(1).ok_or_else(mismatch)?,
                    )
                }
                (NextPhase::QueueRight, G::Storage) => {
                    (S::QueueRight, last_storage, row.prospective_storage)
                }
                (NextPhase::QueueLeft, G::Storage) => {
                    (S::QueueLeft, last_storage, row.prospective_storage)
                }
                (NextPhase::FrameReserve, G::Storage) => {
                    (S::FrameReserve, last_storage, row.prospective_storage)
                }
                _ => return Err(mismatch()),
            };
            append(site, kind, ordinal, operation, before, prospective)?;
        }
        last_steps = row.steps;
        last_storage = row.storage;
    }

    for row in &follow.rows {
        attempt.work(1)?;
        if row.gate == Some(G::Fuel) {
            active = Some((row.nominal_ordinal.ok_or_else(mismatch)?, row.operation));
        }
        if let Some(kind) = row.gate {
            let (ordinal, operation) = active.ok_or_else(mismatch)?;
            let (site, before, prospective) = match (row.phase, kind) {
                (FollowPhase::ReturnFuel, G::Fuel) => (S::Charge, last_steps, row.steps),
                (FollowPhase::QueueOperandEval, G::Storage) => {
                    (S::CalleeOperand, last_storage, row.prospective_storage)
                }
                _ => return Err(mismatch()),
            };
            append(site, kind, ordinal, operation, before, prospective)?;
        }
        last_steps = row.steps;
        last_storage = row.storage;
    }

    // A later Return publication belongs to the already reached Return,
    // whereas the two expression publications belong to their own Eval.
    let return_owner = active.ok_or_else(mismatch)?;
    for row in &callee.rows {
        attempt.work(1)?;
        if let Some(gate) = row.gate {
            let (site, ordinal, before) = match (row.phase, gate.kind, row.task.kind) {
                (CalleePhase::Fuel, G::Fuel, NextTaskKind::Eval) => {
                    let ordinal = row.before.steps;
                    active = Some((
                        u32::try_from(ordinal).map_err(|_| mismatch())?,
                        row.task.operation,
                    ));
                    (S::Charge, active.ok_or_else(mismatch)?.0, row.before.steps)
                }
                (CalleePhase::Depth, G::ExpressionDepth, NextTaskKind::Eval) => (
                    S::Depth,
                    active.ok_or_else(mismatch)?.0,
                    gate.prospective.checked_sub(1).ok_or_else(mismatch)?,
                ),
                (CalleePhase::PublishValue, G::Storage, NextTaskKind::Eval) => (
                    S::ValuePublication,
                    active.ok_or_else(mismatch)?.0,
                    row.before.storage,
                ),
                (CalleePhase::PublishValue, G::Storage, NextTaskKind::Return) => {
                    (S::ReturnPublication, return_owner.0, row.before.storage)
                }
                _ => return Err(mismatch()),
            };
            if row.task.request_id != attempt.request_identity()
                || row.task.attempt_id != attempt.identity()
                || row.task.root != ROOT
            {
                return Err(mismatch());
            }
            append(
                site,
                gate.kind,
                ordinal,
                row.task.operation,
                before,
                gate.prospective,
            )?;
        }
    }
    require(attempt, cuts.len() == CUT_COUNT)?;
    Ok(cuts)
}

pub(super) fn build(
    admitted: &AdmittedAttempt<'_, '_>,
    prefix: &MachineTaskPrefix,
    next: &NextPrefix,
    follow: &FollowPrefix,
    callee: &CalleePrefix,
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<WideCutLedger, ExecutionError> {
    let expected = identity(admitted);
    if expected.2 != ROOT || admitted.contract().entry() != ROOT {
        return Err(mismatch());
    }
    macro_rules! check_owner {
        ($part:expr) => {
            if (
                $part.request_id,
                $part.attempt_id,
                $part.root,
                $part.executable,
            ) != expected
            {
                return Err(ExecutionError::integrity("N1 foreign wide EV2 source"));
            }
        };
    }
    check_owner!(prefix);
    check_owner!(next);
    check_owner!(follow);
    check_owner!(callee);
    let attempt = admitted.attempt();
    cleanup.require_attempt(attempt)?;
    let rows = project(admitted, prefix, next, follow, callee, cleanup)
        .map_err(|error| attempt.fail(error))?;
    Ok(WideCutLedger {
        identity: expected,
        rows,
    })
}

fn validate_inner(
    admitted: &AdmittedAttempt<'_, '_>,
    ordered: &OrderedNominal,
    ledger: &WideCutLedger,
) -> Result<(), ExecutionError> {
    use CutSite as S;
    use NextGate as G;
    use PlanRole as R;

    let contract = admitted.contract();
    let attempt = admitted.attempt();
    let executable = contract.executable;
    let root = executable.function_with_work(ROOT, || attempt.work(1))?;
    let Terminator::Return { value: binary } = root.block(root.entry()).terminator() else {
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
    let ExprKind::Call {
        function,
        arguments,
    } = &left.kind
    else {
        return Err(mismatch());
    };
    require(attempt, arguments.is_empty())?;
    let child = executable.function_with_work(*function, || attempt.work(1))?;
    let Terminator::Return { value: seed } = child.block(child.entry()).terminator() else {
        return Err(mismatch());
    };
    require(
        attempt,
        matches!(seed.kind, ExprKind::FormedRangeLiteral(i64::MIN)),
    )?;
    require(attempt, matches!(right.kind, ExprKind::IntegerLiteral(1)))?;
    let root_origin = executable.origin_with_work(ROOT, root.entry(), || attempt.work(1))?;
    let child_origin = executable.origin_with_work(*function, child.entry(), || attempt.work(1))?;
    let root_decl = executable
        .program
        .functions()
        .get(ROOT.0)
        .ok_or_else(mismatch)?;
    let child_decl = executable
        .program
        .functions()
        .get(function.0)
        .ok_or_else(mismatch)?;
    let sequence = [
        (ROOT, R::Entry, root_decl.span()),
        (ROOT, R::Terminator, root_origin.span),
        (ROOT, R::Expression, binary.span),
        (ROOT, R::Expression, left.span),
        (*function, R::Entry, child_decl.span()),
        (*function, R::Terminator, child_origin.span),
        (*function, R::Expression, seed.span),
        (ROOT, R::Expression, right.span),
    ];
    require(attempt, ordered.rows.len() == sequence.len())?;
    require(attempt, ledger.rows.len() == CUT_COUNT)?;
    for (index, (row, site)) in ordered.rows.iter().zip(sequence).enumerate() {
        require(
            attempt,
            usize::try_from(row.ordinal) == Ok(index)
                && (row.function, row.role, row.origin) == site,
        )?;
    }

    let unit = contract.schema().fuel_unit();
    require(attempt, unit == 1)?;
    let [frames, tasks, values, ..] = contract.schedule().machine;
    let mut current = 0usize;
    let mut cursor = 0;
    let mut check = |ordinal: usize, site, kind, before, prospective| {
        let owner = ordered.rows.get(ordinal).ok_or_else(mismatch)?;
        let row = ledger.rows.get(cursor).ok_or_else(mismatch)?;
        cursor += 1;
        require(
            attempt,
            *row == WideCut {
                operation: owner.operation,
                ordinal: owner.ordinal,
                site,
                kind,
                before,
                prospective,
            },
        )
    };
    // These are source-cut owners, not the queued target tasks. Once the
    // child frame retires its frame-capacity remains in the sealed schedule.
    macro_rules! cut {
        ($o:literal, $site:ident, $kind:ident, $before:expr, $after:expr) => {
            check($o, S::$site, G::$kind, $before, $after)?
        };
    }
    macro_rules! storage {
        ($o:literal, $site:ident, $growth:expr) => {{
            let before = u64::try_from(current).map_err(|_| mismatch())?;
            current = current.checked_add($growth).ok_or_else(mismatch)?;
            cut!(
                $o,
                $site,
                Storage,
                before,
                u64::try_from(current).map_err(|_| mismatch())?
            );
        }};
    }
    cut!(0, Charge, Fuel, 0, 1);
    cut!(0, Depth, CallDepth, 0, 1);
    storage!(0, FrameReserve, frames);
    storage!(0, RootDrive, tasks);
    cut!(1, Charge, Fuel, 1, 2);
    storage!(1, RootOperand, tasks);
    cut!(2, Charge, Fuel, 2, 3);
    cut!(2, Depth, ExpressionDepth, 0, 1);
    storage!(2, QueueRight, tasks);
    storage!(2, QueueLeft, tasks);
    cut!(3, Charge, Fuel, 3, 4);
    cut!(3, Depth, ExpressionDepth, 1, 2);
    cut!(4, Charge, Fuel, 4, 5);
    cut!(4, Depth, CallDepth, 1, 2);
    storage!(4, FrameReserve, frames);
    cut!(5, Charge, Fuel, 5, 6);
    storage!(5, CalleeOperand, tasks);
    cut!(6, Charge, Fuel, 6, 7);
    cut!(6, Depth, ExpressionDepth, 0, 1);
    storage!(6, ValuePublication, values);
    storage!(5, ReturnPublication, 0);
    cut!(7, Charge, Fuel, 7, 8);
    cut!(7, Depth, ExpressionDepth, 1, 2);
    storage!(7, ValuePublication, values);
    require(attempt, cursor == CUT_COUNT && current == 952)
}

pub(super) fn validate(
    admitted: &AdmittedAttempt<'_, '_>,
    ordered: &OrderedNominal,
    ledger: &WideCutLedger,
) -> Result<(), ExecutionError> {
    let expected = identity(admitted);
    if ledger.identity != expected
        || (
            ordered.request_id,
            ordered.attempt_id,
            ordered.root,
            ordered.executable,
        ) != expected
    {
        return Err(ExecutionError::integrity("N1 foreign wide EV2 cut ledger"));
    }
    let attempt = admitted.attempt();
    validate_inner(admitted, ordered, ledger).map_err(|error| attempt.fail(error))
}

/// The nominal rows and the first-stop partition must agree on the actual
/// source owner of the 951 failure, not only its 952 prospective byte total.
pub(super) fn validate_storage_neighbors(
    admitted: &AdmittedAttempt<'_, '_>,
    ledger: &WideCutLedger,
    callee: &CalleePrefix,
    partitions: &CalleeCutPartitions,
) -> Result<(), ExecutionError> {
    let expected = identity(admitted);
    if ledger.identity != expected
        || (
            callee.request_id,
            callee.attempt_id,
            callee.root,
            callee.executable,
        ) != expected
        || (
            partitions.request_id,
            partitions.attempt_id,
            partitions.root,
            partitions.executable,
        ) != expected
    {
        return Err(ExecutionError::integrity(
            "N1 foreign wide EV2 storage partition",
        ));
    }
    let attempt = admitted.attempt();
    let validate = || {
        let cut = ledger.rows.last().ok_or_else(mismatch)?;
        let mut failed = false;
        let mut passed = false;
        for partition in &partitions.rows {
            attempt.work(1)?;
            if partition.dimension != FollowCutDimension::WorkingStorage {
                continue;
            }
            if (partition.inclusive_min..=partition.inclusive_max).contains(&951) {
                let CalleeCutOutcome::Blocked {
                    row,
                    phase,
                    gate,
                    before,
                } = partition.outcome
                else {
                    return Err(mismatch());
                };
                let source = callee.rows.get(row).ok_or_else(mismatch)?;
                require(
                    attempt,
                    !failed
                        && phase == CalleePhase::PublishValue
                        && source.phase == phase
                        && source.task.kind == NextTaskKind::Eval
                        && source.task.operation == cut.operation
                        && source.before == before
                        && gate.kind == cut.kind
                        && gate.prospective == cut.prospective
                        && before.storage == cut.before
                        && before.steps == 8
                        && before.frame_count == 1
                        && before.values_len == 1
                        && before.held.is_none()
                        && before.queue_len == 2
                        && before.queue[0].is_some_and(|task| task.kind == NextTaskKind::Return)
                        && before.queue[1].is_some_and(|task| task.kind == NextTaskKind::Binary)
                        && matches!(before.values, [Some(CalleeValue::Range(_, i64::MIN)), None]),
                )?;
                failed = true;
            }
            if (partition.inclusive_min..=partition.inclusive_max).contains(&952) {
                let CalleeCutOutcome::Endpoint { phase, committed } = partition.outcome else {
                    return Err(mismatch());
                };
                require(
                    attempt,
                    !passed
                        && matches!(phase, CalleePhase::WideTrap { computed, .. }
                        if computed == i128::from(i64::MIN) - 1)
                        && committed.steps == 8
                        && committed.storage == cut.prospective
                        && committed.values == [None; 2]
                        && committed.held.is_none(),
                )?;
                passed = true;
            }
        }
        require(attempt, failed && passed)
    };
    validate().map_err(|error| attempt.fail(error))
}
