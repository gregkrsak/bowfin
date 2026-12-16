//! A reused compute Let through its initializer's fuel gate.
//! A vacancy names a single previously checked publication. It assigns
//! neither a replacement generation nor a physical carrier.

use super::super::contract::Role;
use super::super::{CheckedExecutable, ExecutionError};
use super::accounted_machine_callee::CalleeGate;
use super::accounted_machine_commit_check::CommitDestination;
use super::accounted_machine_first_backedge::{Backedge, BackedgePhase, BackedgeState};
use super::accounted_machine_first_next::FirstNextSlot;
use super::accounted_machine_next::{NextGate, NextPayload, NextTask, NextTaskKind};
use super::accounted_machine_scalar_commit::LocalPublication;
use super::admit::AdmittedAttempt;
use super::fixture::{Attempt, CleanupScope};
use super::plan::{PlanFunction, PlanOperation, PlanRole};
use crate::hir::{ExprKind, FunctionId, LocalId, TypedExpr};
use crate::mir::{BasicBlockId, Origin, OriginKind, Statement, Terminator};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ReusePhase {
    PopBodyDrive,
    LetFuel,
    AdvanceCursor,
    QueueContinuingDrive,
    ReusedLocalCut,
    VacateOld,
    QueueCommit,
    QueueInitializer,
    PopInitializer,
    InitializerFuel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ReuseState {
    pub(super) backedge: BackedgeState,
    pub(super) vacancy: Option<LocalPublication>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ReuseRow {
    pub(super) phase: ReusePhase,
    pub(super) task: NextTask,
    pub(super) origin: Origin,
    pub(super) before: ReuseState,
    pub(super) after: ReuseState,
    pub(super) gate: Option<CalleeGate>,
}

pub(super) struct ReusedNext {
    request_id: u64,
    attempt_id: u64,
    root: FunctionId,
    executable: *const CheckedExecutable,
    predecessor: u8,
    pub(super) rows: Vec<ReuseRow>,
}

impl ReusedNext {
    pub(super) fn predecessor(&self) -> u8 {
        self.predecessor
    }

    pub(super) fn require(&self, admitted: &AdmittedAttempt<'_, '_>) -> Result<(), ExecutionError> {
        let attempt = admitted.attempt();
        if self.request_id != attempt.request_identity()
            || self.attempt_id != attempt.identity()
            || self.root != attempt.root()
            || !std::ptr::eq(self.executable, admitted.contract().executable)
        {
            return Err(ExecutionError::integrity("N1 foreign reused next Let"));
        }
        attempt.require_executable(admitted.contract().executable)
    }
}

fn mismatch() -> ExecutionError {
    ExecutionError::integrity("N1 second compute next Let")
}

fn check(attempt: &Attempt<'_>, holds: bool) -> Result<(), ExecutionError> {
    attempt.work(1)?;
    if holds {
        Ok(())
    } else {
        Err(mismatch())
    }
}

pub(super) fn build(
    admitted: &AdmittedAttempt<'_, '_>,
    backedge: &Backedge,
    functions: &[PlanFunction],
    operations: &[PlanOperation],
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<ReusedNext, ExecutionError> {
    build_after(admitted, backedge, functions, operations, 1, cleanup)
}

pub(super) fn build_after(
    admitted: &AdmittedAttempt<'_, '_>,
    backedge: &Backedge,
    functions: &[PlanFunction],
    operations: &[PlanOperation],
    predecessor: u8,
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<ReusedNext, ExecutionError> {
    let attempt = admitted.attempt();
    backedge.require(admitted)?;
    cleanup.require_attempt(attempt)?;
    build_inner(
        admitted,
        backedge,
        functions,
        operations,
        predecessor,
        cleanup,
    )
    .map_err(|error| attempt.fail(error))
}

fn build_inner(
    admitted: &AdmittedAttempt<'_, '_>,
    backedge: &Backedge,
    functions: &[PlanFunction],
    operations: &[PlanOperation],
    predecessor: u8,
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<ReusedNext, ExecutionError> {
    use ReusePhase::*;
    let attempt = admitted.attempt();
    attempt.work(1)?;
    let endpoint = backedge.rows.last().ok_or_else(mismatch)?;
    check(attempt, endpoint.phase == BackedgePhase::QueueSelectedDrive)?;
    let machine = endpoint.after.commit.machine.next.machine;
    let publication = endpoint.after.commit.publication.ok_or_else(mismatch)?;
    check(
        attempt,
        predecessor != 0 && publication.occurrence == predecessor,
    )?;
    let incoming = machine.machine.queue[0].ok_or_else(mismatch)?;
    let mut body = None;
    let mut header = None;
    for function in functions {
        attempt.work(1)?;
        if function.id != attempt.root() {
            continue;
        }
        for block in &function.blocks {
            attempt.work(1)?;
            if block.id == machine.block {
                check(attempt, body.replace(block).is_none())?;
            }
            if block.origin.span == incoming.origin
                && matches!(&block.terminator, Terminator::Branch { then_target, .. } if *then_target == machine.block)
            {
                check(attempt, header.replace(block.origin).is_none())?;
            }
        }
    }
    let body = body.ok_or_else(mismatch)?;
    let header = header.ok_or_else(mismatch)?;
    attempt.work(1)?;
    let [Statement::Let {
        local,
        initializer,
        span,
    }] = body.statements.as_slice()
    else {
        return Err(mismatch());
    };
    let origin = Origin {
        span: *span,
        kind: OriginKind::Statement,
    };
    check(
        attempt,
        publication.local == *local && publication.block == body.id && publication.origin == origin,
    )?;
    check(
        attempt,
        endpoint.after.commit.machine.next.local_state
            == FirstNextSlot::Available(publication.value),
    )?;
    check(
        attempt,
        machine.machine.queue_len == 1 && machine.machine.statement_cursor == 0,
    )?;
    check(
        attempt,
        incoming.kind == NextTaskKind::Drive && incoming.frame == publication.frame,
    )?;
    let mut let_id = None;
    let mut eval_id = None;
    for (index, operation) in operations.iter().enumerate() {
        attempt.work(1)?;
        if (operation.function, operation.block, operation.statement)
            != (attempt.root(), body.id, 0)
        {
            continue;
        }
        attempt.work(1)?;
        let slot = match (operation.role, operation.origin) {
            (PlanRole::Statement, site) if site == *span => &mut let_id,
            (PlanRole::Expression, site) if site == initializer.span => &mut eval_id,
            _ => continue,
        };
        check(
            attempt,
            slot.replace(u32::try_from(index).map_err(|_| mismatch())?)
                .is_none(),
        )?;
    }
    let let_id = let_id.ok_or_else(mismatch)?;
    check(
        attempt,
        publication.operation == usize::try_from(let_id).map_err(|_| mismatch())?,
    )?;
    let continuing = NextTask {
        operation: let_id,
        origin: *span,
        ..incoming
    };
    let commit = NextTask {
        kind: NextTaskKind::Commit,
        payload: NextPayload::Commit(CommitDestination {
            function: attempt.root(),
            block: body.id,
            statement: 0,
            origin,
            frame: incoming.frame,
            local: *local,
            continuation_block: body.id,
            continuation_statement: 1,
        }),
        ..continuing
    };
    let eval = NextTask {
        kind: NextTaskKind::Eval,
        operation: eval_id.ok_or_else(mismatch)?,
        expression: Some(initializer.span),
        depth: 1,
        ..continuing
    };
    let unit = admitted.contract().schema().fuel_unit();
    let let_fuel = machine
        .machine
        .steps
        .checked_add(unit)
        .ok_or_else(mismatch)?;
    let initializer_fuel = let_fuel.checked_add(unit).ok_or_else(mismatch)?;
    let mut rows = Vec::new();
    cleanup.reserve_allocation(1)?;
    attempt.reserve_vec(&mut rows, 10, cleanup)?;
    let mut before = ReuseState {
        backedge: endpoint.after,
        vacancy: None,
    };
    let mut after = before;
    let mut emit = |phase, task, origin, after, gate| {
        attempt.work(1)?;
        if rows.len() == rows.capacity() {
            return Err(mismatch());
        }
        rows.push(ReuseRow {
            phase,
            task,
            origin,
            before,
            after,
            gate,
        });
        before = after;
        Ok(())
    };
    after.backedge.commit.machine.next.machine.machine.queue[0] = None;
    after.backedge.commit.machine.next.machine.machine.queue_len = 0;
    emit(PopBodyDrive, incoming, header, after, None)?;
    after.backedge.commit.machine.next.machine.machine.steps = let_fuel;
    emit(
        LetFuel,
        incoming,
        origin,
        after,
        Some(CalleeGate {
            kind: NextGate::Fuel,
            prospective: let_fuel,
        }),
    )?;
    after
        .backedge
        .commit
        .machine
        .next
        .machine
        .machine
        .statement_cursor = 1;
    emit(AdvanceCursor, incoming, origin, after, None)?;
    after.backedge.commit.machine.next.machine.machine.queue[0] = Some(continuing);
    after.backedge.commit.machine.next.machine.machine.queue_len = 1;
    emit(QueueContinuingDrive, incoming, origin, after, None)?;
    emit(
        ReusedLocalCut,
        incoming,
        origin,
        after,
        Some(CalleeGate {
            kind: NextGate::Storage,
            prospective: machine.machine.storage,
        }),
    )?;
    after.backedge.commit.machine.next.local_state = FirstNextSlot::Uninitialized;
    after.vacancy = Some(publication);
    emit(VacateOld, incoming, origin, after, None)?;
    after.backedge.commit.machine.next.machine.machine.queue[1] = Some(commit);
    after.backedge.commit.machine.next.machine.machine.queue_len = 2;
    emit(QueueCommit, incoming, origin, after, None)?;
    after.backedge.commit.machine.next.machine.machine.queue[2] = Some(eval);
    after.backedge.commit.machine.next.machine.machine.queue_len = 3;
    emit(QueueInitializer, incoming, origin, after, None)?;
    after.backedge.commit.machine.next.machine.machine.queue[2] = None;
    after.backedge.commit.machine.next.machine.machine.queue_len = 2;
    emit(PopInitializer, eval, origin, after, None)?;
    after.backedge.commit.machine.next.machine.machine.steps = initializer_fuel;
    emit(
        InitializerFuel,
        eval,
        origin,
        after,
        Some(CalleeGate {
            kind: NextGate::Fuel,
            prospective: initializer_fuel,
        }),
    )?;
    Ok(ReusedNext {
        request_id: attempt.request_identity(),
        attempt_id: attempt.identity(),
        root: attempt.root(),
        executable: admitted.contract().executable,
        predecessor,
        rows,
    })
}

struct OriginalLet {
    header: BasicBlockId,
    body: BasicBlockId,
    local: LocalId,
    origin: Origin,
    initializer: crate::lexer::Span,
    sites: [u32; 3],
}

fn original_let(admitted: &AdmittedAttempt<'_, '_>) -> Result<OriginalLet, ExecutionError> {
    let attempt = admitted.attempt();
    let contract = admitted.contract();
    let root = contract.entry();
    let executable = contract.executable;
    check(attempt, root == attempt.root())?;
    let mir = executable.function_with_work(root, || attempt.work(1))?;
    check(attempt, mir.cleanup.is_none() && mir.temporaries.is_none())?;
    attempt.work(1)?;
    let Terminator::Goto { target: header } = mir.block(mir.entry()).terminator() else {
        return Err(mismatch());
    };
    attempt.work(1)?;
    let Terminator::Branch {
        then_target: body,
        else_target,
        ..
    } = mir.block(*header).terminator()
    else {
        return Err(mismatch());
    };
    check(attempt, body != else_target)?;
    attempt.work(1)?;
    let [Statement::Let {
        local,
        initializer,
        span,
    }] = mir.block(*body).statements()
    else {
        return Err(mismatch());
    };
    check(attempt, matches!(&initializer.kind, ExprKind::Call { .. }))?;
    let header_origin = executable.origin_with_work(root, *header, || attempt.work(1))?;
    let origin = Origin {
        span: *span,
        kind: OriginKind::Statement,
    };
    let identity = [
        (*header, Role::Terminator, header_origin.span),
        (*body, Role::Statement, *span),
        (*body, Role::Expression, initializer.span),
    ];
    let mut original_expression = None;
    for &(expr, ordinal) in contract.expressions() {
        attempt.work(1)?;
        if std::ptr::eq::<TypedExpr>(expr, initializer) {
            check(attempt, original_expression.replace(ordinal).is_none())?;
        }
    }
    let original_expression = original_expression.ok_or_else(mismatch)?;
    let mut indexes = [None; 3];
    for site in contract.sites() {
        attempt.work(1)?;
        if site.function != root || site.statement != 0 {
            continue;
        }
        for (position, candidate) in identity.iter().enumerate() {
            attempt.work(1)?;
            if *candidate == (site.block, site.role, site.origin)
                && (position != 2 || original_expression == site.ordinal)
            {
                let id = site
                    .ordinal
                    .checked_add(1)
                    .and_then(|n| u32::try_from(n).ok())
                    .ok_or_else(mismatch)?;
                check(attempt, indexes[position].replace(id).is_none())?;
            }
        }
    }
    let [Some(drive), Some(statement), Some(eval)] = indexes else {
        return Err(mismatch());
    };
    Ok(OriginalLet {
        header: *header,
        body: *body,
        local: *local,
        origin,
        initializer: initializer.span,
        sites: [drive, statement, eval],
    })
}

pub(super) fn validate(
    admitted: &AdmittedAttempt<'_, '_>,
    backedge: &Backedge,
    proposal: &ReusedNext,
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<(), ExecutionError> {
    validate_after(admitted, backedge, proposal, 1, cleanup)
}

pub(super) fn validate_after(
    admitted: &AdmittedAttempt<'_, '_>,
    backedge: &Backedge,
    proposal: &ReusedNext,
    predecessor: u8,
    cleanup: &CleanupScope<'_, '_>,
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    backedge.require(admitted)?;
    proposal.require(admitted)?;
    cleanup.require_attempt(attempt)?;
    validate_inner(admitted, backedge, proposal, predecessor).map_err(|error| attempt.fail(error))
}

fn validate_inner(
    admitted: &AdmittedAttempt<'_, '_>,
    backedge: &Backedge,
    proposal: &ReusedNext,
    predecessor: u8,
) -> Result<(), ExecutionError> {
    use ReusePhase::*;
    let attempt = admitted.attempt();
    check(
        attempt,
        predecessor != 0 && proposal.predecessor() == predecessor,
    )?;
    let rows = &proposal.rows;
    let original = original_let(admitted)?;
    let executable = admitted.contract().executable;
    let header_origin =
        executable.origin_with_work(attempt.root(), original.header, || attempt.work(1))?;
    attempt.work(1)?;
    let end = backedge.rows.last().ok_or_else(mismatch)?;
    check(attempt, end.phase == BackedgePhase::QueueSelectedDrive)?;
    let mut state = ReuseState {
        backedge: end.after,
        vacancy: None,
    };
    let old = state.backedge.commit.publication.ok_or_else(mismatch)?;
    let prior = state.backedge.commit.machine;
    check(
        attempt,
        old.request_id == attempt.request_identity()
            && old.attempt_id == attempt.identity()
            && old.root == attempt.root(),
    )?;
    check(
        attempt,
        (
            old.frame,
            old.local,
            old.block,
            old.operation,
            old.origin,
            old.occurrence,
        ) == (
            0,
            original.local,
            original.body,
            usize::try_from(original.sites[1]).map_err(|_| mismatch())?,
            original.origin,
            predecessor,
        ),
    )?;
    check(
        attempt,
        prior.next.local == original.local
            && prior.next.local_state == FirstNextSlot::Available(old.value),
    )?;
    check(
        attempt,
        prior.frame.is_none() && prior.next.machine.block == original.body,
    )?;
    let saved = prior.next.machine.machine;
    let drive = NextTask {
        request_id: attempt.request_identity(),
        attempt_id: attempt.identity(),
        root: attempt.root(),
        kind: NextTaskKind::Drive,
        frame: 0,
        operation: original.sites[0],
        nominal_ordinal: None,
        origin: header_origin.span,
        expression: None,
        depth: 0,
        payload: NextPayload::None,
    };
    check(
        attempt,
        saved.queue == [Some(drive), None, None, None, None, None],
    )?;
    check(
        attempt,
        saved.queue_len == 1 && saved.statement_cursor == 0 && saved.slot_count == 2,
    )?;
    let continuing = NextTask {
        operation: original.sites[1],
        origin: original.origin.span,
        ..drive
    };
    let pending = NextTask {
        kind: NextTaskKind::Commit,
        payload: NextPayload::Commit(CommitDestination {
            function: attempt.root(),
            block: original.body,
            statement: 0,
            origin: original.origin,
            frame: 0,
            local: original.local,
            continuation_block: original.body,
            continuation_statement: 1,
        }),
        ..continuing
    };
    let expression = NextTask {
        kind: NextTaskKind::Eval,
        operation: original.sites[2],
        expression: Some(original.initializer),
        depth: 1,
        ..continuing
    };
    check(attempt, rows.len() == 10)?;
    for (row, phase) in rows.iter().zip([
        PopBodyDrive,
        LetFuel,
        AdvanceCursor,
        QueueContinuingDrive,
        ReusedLocalCut,
        VacateOld,
        QueueCommit,
        QueueInitializer,
        PopInitializer,
        InitializerFuel,
    ]) {
        check(attempt, row.before == state)?;
        let (task, origin) = match phase {
            PopBodyDrive => (drive, header_origin),
            PopInitializer | InitializerFuel => (expression, original.origin),
            _ => (drive, original.origin),
        };
        let machine = &mut state.backedge.commit.machine.next.machine.machine;
        let gate = match phase {
            PopBodyDrive => {
                machine.queue = [None; 6];
                machine.queue_len = 0;
                None
            }
            LetFuel | InitializerFuel => {
                machine.steps = machine
                    .steps
                    .checked_add(admitted.contract().schema().fuel_unit())
                    .ok_or_else(mismatch)?;
                Some(CalleeGate {
                    kind: NextGate::Fuel,
                    prospective: machine.steps,
                })
            }
            AdvanceCursor => {
                machine.statement_cursor = 1;
                None
            }
            QueueContinuingDrive => {
                machine.queue = [Some(continuing), None, None, None, None, None];
                machine.queue_len = 1;
                None
            }
            ReusedLocalCut => Some(CalleeGate {
                kind: NextGate::Storage,
                prospective: saved.storage,
            }),
            VacateOld => {
                state.backedge.commit.machine.next.local_state = FirstNextSlot::Uninitialized;
                state.vacancy = Some(old);
                None
            }
            QueueCommit | PopInitializer => {
                machine.queue = [Some(continuing), Some(pending), None, None, None, None];
                machine.queue_len = 2;
                None
            }
            QueueInitializer => {
                machine.queue = [
                    Some(continuing),
                    Some(pending),
                    Some(expression),
                    None,
                    None,
                    None,
                ];
                machine.queue_len = 3;
                None
            }
        };
        check(
            attempt,
            (row.phase, row.task, row.origin, row.gate, row.after)
                == (phase, task, origin, gate, state),
        )?;
    }
    Ok(())
}
