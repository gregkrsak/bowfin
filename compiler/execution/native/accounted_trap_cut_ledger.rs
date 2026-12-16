//! Ordered nominal cuts for the admitted trap root.
//!
//! Project independently checked Machine segments and compare them with a
//! finite original-MIR and sealed-schedule derivation. These are logical
//! predecessor cuts. No native event, slot index, or replay seal is issued.

use super::super::{CheckedExecutable, ExecutionError};
use super::accounted_machine_callee::{CalleePhase, CalleePrefix, CalleeValue};
use super::accounted_machine_commit::{CommitPhase, CommitRow};
use super::accounted_machine_commit_check::drive_after_commit;
use super::accounted_machine_follow::{FollowPhase, FollowPrefix};
use super::accounted_machine_next::{NextGate, NextPhase, NextPrefix, NextTaskKind};
use super::accounted_machine_prefix::{MachineTaskPrefix, PrefixGate, PrefixPhase};
use super::accounted_machine_trap::{TrapPhase, TrapTail};
use super::accounted_occurrences::OrderedNominal;
use super::admit::AdmittedAttempt;
use super::fixture::{Attempt, CleanupScope};
use super::plan::PlanRole;
use crate::ast::BinaryOp;
use crate::hir::{ExprKind, ExprType, FieldId, FunctionId, RangeTypeId, TypedExpr};
use crate::lexer::Span;
use crate::mir::{Statement, Terminator};

const TRAP: FunctionId = FunctionId(3);
const CUT_COUNT: usize = 52;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TrapCutSite {
    Fuel,
    Depth,
    ReserveFrame,
    RootDriveGrowth,
    ReserveLocal,
    LetCommitGrowth,
    LetOperandGrowth,
    ReturnOperandGrowth,
    RecordRightGrowth,
    RecordLeftGrowth,
    ReserveRecordFields,
    ValuePublication,
    RecordPublication,
    ReturnPublication,
    LetPublication,
    LookupFieldOwner,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct TrapCut {
    pub(super) ordinal: u32,
    pub(super) operation: u32,
    pub(super) site: TrapCutSite,
    pub(super) kind: NextGate,
    pub(super) before: u64,
    pub(super) prospective: u64,
    pub(super) held: Option<CalleeValue>,
}

type Identity = (u64, u64, FunctionId, *const CheckedExecutable);
type Owner = (u32, u32);

pub(super) struct TrapCutLedger {
    identity: Identity,
    pub(super) rows: Vec<TrapCut>,
}

pub(super) struct TrapHistory<'a> {
    pub(super) prefix: &'a MachineTaskPrefix,
    pub(super) next: &'a NextPrefix,
    pub(super) follow: &'a FollowPrefix,
    pub(super) callee: &'a CalleePrefix,
    pub(super) commit: &'a [CommitRow],
    pub(super) tail: &'a TrapTail,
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
    ExecutionError::integrity("N1 nominal trap cut ledger")
}

fn require(attempt: &Attempt<'_>, predicate: bool) -> Result<(), ExecutionError> {
    attempt.work(1)?;
    if predicate {
        Ok(())
    } else {
        Err(mismatch())
    }
}

fn one_less(depth: u64) -> Result<u64, ExecutionError> {
    depth.checked_sub(1).ok_or_else(mismatch)
}

struct Projection<'a, 'b> {
    attempt: &'a Attempt<'b>,
    rows: Vec<TrapCut>,
    owner: Option<Owner>,
    steps: u64,
    storage: u64,
}

impl Projection<'_, '_> {
    fn push(
        &mut self,
        (ordinal, operation): Owner,
        site: TrapCutSite,
        kind: NextGate,
        (before, prospective): (u64, u64),
        held: Option<CalleeValue>,
    ) -> Result<(), ExecutionError> {
        require(self.attempt, self.rows.len() < CUT_COUNT)?;
        self.rows.push(TrapCut {
            ordinal,
            operation,
            site,
            kind,
            before,
            prospective,
            held,
        });
        Ok(())
    }

    fn prefix(&mut self, prefix: &MachineTaskPrefix) -> Result<(), ExecutionError> {
        use NextGate as G;
        use TrapCutSite as S;

        for row in &prefix.rows {
            self.attempt.work(1)?;
            if row.gate == Some(PrefixGate::Fuel) {
                self.owner = Some((row.occurrence, row.operation));
            }
            if let Some(gate) = row.gate {
                let (site, kind, before, prospective) = match (row.phase, gate) {
                    (PrefixPhase::EntryFuel | PrefixPhase::FirstSiteFuel, PrefixGate::Fuel) => {
                        (S::Fuel, G::Fuel, self.steps, row.steps)
                    }
                    (PrefixPhase::EntryDepth, PrefixGate::CallDepth) => {
                        let before = u64::from(row.frame_count);
                        (S::Depth, G::CallDepth, before, before + 1)
                    }
                    (phase, PrefixGate::Storage) => {
                        let site = match phase {
                            PrefixPhase::FrameReserve => S::ReserveFrame,
                            PrefixPhase::QueueRootDrive => S::RootDriveGrowth,
                            PrefixPhase::SlotReserve => S::ReserveLocal,
                            PrefixPhase::QueueCommit => S::LetCommitGrowth,
                            PrefixPhase::QueueEval => S::LetOperandGrowth,
                            _ => return Err(mismatch()),
                        };
                        (site, G::Storage, self.storage, row.prospective_storage)
                    }
                    _ => return Err(mismatch()),
                };
                self.push(
                    self.owner.ok_or_else(mismatch)?,
                    site,
                    kind,
                    (before, prospective),
                    None,
                )?;
            }
            self.steps = row.steps;
            self.storage = row.storage;
        }
        Ok(())
    }

    fn next(&mut self, next: &NextPrefix) -> Result<(), ExecutionError> {
        use NextGate as G;
        use TrapCutSite as S;

        for row in &next.rows {
            self.attempt.work(1)?;
            if row.gate == Some(G::Fuel) {
                self.owner = Some((row.nominal_ordinal.ok_or_else(mismatch)?, row.operation));
            }
            if let Some(kind) = row.gate {
                let (site, before, prospective) = match (row.phase, kind) {
                    (NextPhase::EvalFuel | NextPhase::EntryFuel, G::Fuel) => {
                        (S::Fuel, self.steps, row.steps)
                    }
                    (NextPhase::ExpressionDepth, G::ExpressionDepth) => (S::Depth, 0, 1),
                    (NextPhase::EntryDepth, G::CallDepth) => {
                        let before = u64::from(row.frame_count);
                        (S::Depth, before, before + 1)
                    }
                    (NextPhase::FrameReserve, G::Storage) => {
                        (S::ReserveFrame, self.storage, row.prospective_storage)
                    }
                    _ => return Err(mismatch()),
                };
                self.push(
                    self.owner.ok_or_else(mismatch)?,
                    site,
                    kind,
                    (before, prospective),
                    None,
                )?;
            }
            self.steps = row.steps;
            self.storage = row.storage;
        }
        Ok(())
    }

    fn follow(&mut self, follow: &FollowPrefix) -> Result<(), ExecutionError> {
        use NextGate as G;
        use TrapCutSite as S;

        for row in &follow.rows {
            self.attempt.work(1)?;
            if row.gate == Some(G::Fuel) {
                self.owner = Some((row.nominal_ordinal.ok_or_else(mismatch)?, row.operation));
            }
            if let Some(kind) = row.gate {
                let (site, before, prospective) = match (row.phase, kind) {
                    (FollowPhase::ReturnFuel, G::Fuel) => (S::Fuel, self.steps, row.steps),
                    (FollowPhase::QueueOperandEval, G::Storage) => (
                        S::ReturnOperandGrowth,
                        self.storage,
                        row.prospective_storage,
                    ),
                    _ => return Err(mismatch()),
                };
                self.push(
                    self.owner.ok_or_else(mismatch)?,
                    site,
                    kind,
                    (before, prospective),
                    None,
                )?;
            }
            self.steps = row.steps;
            self.storage = row.storage;
        }
        Ok(())
    }

    fn callee(&mut self, callee: &CalleePrefix) -> Result<(), ExecutionError> {
        use NextGate as G;
        use TrapCutSite as S;

        let returned = self.owner.ok_or_else(mismatch)?;
        let mut constructing = None;
        for row in &callee.rows {
            self.attempt.work(1)?;
            let Some(gate) = row.gate else {
                continue;
            };
            // The first Eval is the approved RecordConstruct. Later field
            // Evals own their own fuel/depth/publication, while the resumed
            // Record and Return keep the original occurrence identities.
            if row.phase == CalleePhase::Fuel {
                let owner = (
                    u32::try_from(row.before.steps).map_err(|_| mismatch())?,
                    row.task.operation,
                );
                self.owner = Some(owner);
                constructing.get_or_insert(owner);
            }
            let active = self.owner.ok_or_else(mismatch)?;
            let record = constructing.ok_or_else(mismatch)?;
            let (owner, site, before) = match (row.phase, gate.kind, row.task.kind) {
                (CalleePhase::Fuel, G::Fuel, NextTaskKind::Eval) => {
                    (active, S::Fuel, row.before.steps)
                }
                (CalleePhase::Depth, G::ExpressionDepth, NextTaskKind::Eval) => {
                    (active, S::Depth, one_less(gate.prospective)?)
                }
                (CalleePhase::QueueOperand, G::Storage, NextTaskKind::Eval) => {
                    let site = match row.before.queue_len {
                        4 => S::RecordRightGrowth,
                        5 => S::RecordLeftGrowth,
                        _ => return Err(mismatch()),
                    };
                    (record, site, row.before.storage)
                }
                (CalleePhase::ReserveRecord, G::Storage, NextTaskKind::Record) => {
                    (record, S::ReserveRecordFields, row.before.storage)
                }
                (CalleePhase::PublishValue, G::Storage, NextTaskKind::Eval) => {
                    (active, S::ValuePublication, row.before.storage)
                }
                (CalleePhase::PublishValue, G::Storage, NextTaskKind::Record) => {
                    (record, S::RecordPublication, row.before.storage)
                }
                (CalleePhase::PublishValue, G::Storage, NextTaskKind::Return) => {
                    (returned, S::ReturnPublication, row.before.storage)
                }
                _ => return Err(mismatch()),
            };
            require(self.attempt, owner.1 == row.task.operation)?;
            self.push(
                owner,
                site,
                gate.kind,
                (before, gate.prospective),
                row.before.held,
            )?;
        }
        self.steps = callee.rows.last().ok_or_else(mismatch)?.after.steps;
        Ok(())
    }

    fn commit(
        &mut self,
        admitted: &AdmittedAttempt<'_, '_>,
        rows: &[CommitRow],
    ) -> Result<(), ExecutionError> {
        use NextGate as G;
        use TrapCutSite as S;

        let drive = drive_after_commit(admitted)?;
        require(self.attempt, drive.goto.is_none())?;
        for row in rows {
            self.attempt.work(1)?;
            if let Some(prospective) = row.prospective {
                let (owner, site, kind, before, held) = match row.phase {
                    CommitPhase::ReservePublication => (
                        (
                            row.task.nominal_ordinal.ok_or_else(mismatch)?,
                            row.task.operation,
                        ),
                        S::LetPublication,
                        G::Storage,
                        row.machine.storage,
                        row.machine.held,
                    ),
                    CommitPhase::ContinuingFuel => {
                        // The retained Drive descriptor was scheduled by the
                        // Let. Its charge belongs to the *next* statement.
                        require(self.attempt, row.origin == drive.origin)?;
                        (
                            (
                                u32::try_from(self.steps).map_err(|_| mismatch())?,
                                drive.operation,
                            ),
                            S::Fuel,
                            G::Fuel,
                            self.steps,
                            None,
                        )
                    }
                    _ => return Err(mismatch()),
                };
                self.push(owner, site, kind, (before, prospective), held)?;
            }
            self.steps = row.machine.steps;
        }
        Ok(())
    }

    fn tail(&mut self, tail: &TrapTail) -> Result<(), ExecutionError> {
        use NextGate as G;
        use TrapCutSite as S;

        for row in &tail.rows {
            self.attempt.work(1)?;
            let Some(gate) = row.gate else {
                continue;
            };
            let before = &row.before.machine;
            let (site, current) = match (row.phase, gate.kind) {
                (_, G::Fuel) => (S::Fuel, before.steps),
                (_, G::CallDepth) => (S::Depth, u64::from(before.frame_count)),
                (_, G::ExpressionDepth) => (S::Depth, one_less(gate.prospective)?),
                (TrapPhase::ReserveParameterFrame, G::Storage) => (S::ReserveFrame, before.storage),
                (TrapPhase::LookupFieldOwner, G::Storage) => (S::LookupFieldOwner, before.storage),
                (TrapPhase::PublishValue, G::Storage) => (S::ValuePublication, before.storage),
                _ => return Err(mismatch()),
            };
            self.push(
                (
                    row.task.nominal_ordinal.ok_or_else(mismatch)?,
                    row.task.operation,
                ),
                site,
                gate.kind,
                (current, gate.prospective),
                before.held,
            )?;
        }
        Ok(())
    }
}

pub(super) fn build(
    admitted: &AdmittedAttempt<'_, '_>,
    history: &TrapHistory<'_>,
    cleanup: &mut CleanupScope<'_, '_>,
) -> Result<TrapCutLedger, ExecutionError> {
    let TrapHistory {
        prefix,
        next,
        follow,
        callee,
        commit,
        tail,
    } = *history;
    let expected = identity(admitted);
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
        (
            callee.request_id,
            callee.attempt_id,
            callee.root,
            callee.executable,
        ),
    ] {
        if observed != expected {
            return Err(ExecutionError::integrity("N1 foreign trap cut history"));
        }
    }
    tail.require(admitted)?;
    let attempt = admitted.attempt();
    cleanup.require_attempt(attempt)?;
    let result = (|| {
        require(
            attempt,
            expected.2 == TRAP && admitted.contract().entry() == TRAP,
        )?;
        for row in commit {
            require(
                attempt,
                (row.task.request_id, row.task.attempt_id, row.task.root)
                    == (expected.0, expected.1, expected.2),
            )?;
        }
        let mut rows = Vec::new();
        cleanup.reserve_allocation(1)?;
        attempt.reserve_vec(&mut rows, CUT_COUNT, cleanup)?;
        let mut projection = Projection {
            attempt,
            rows,
            owner: None,
            steps: 0,
            storage: 0,
        };
        projection.prefix(prefix)?;
        projection.next(next)?;
        projection.follow(follow)?;
        projection.callee(callee)?;
        projection.commit(admitted, commit)?;
        projection.tail(tail)?;
        require(attempt, projection.rows.len() == CUT_COUNT)?;
        Ok(TrapCutLedger {
            identity: expected,
            rows: projection.rows,
        })
    })();
    result.map_err(|error| attempt.fail(error))
}

impl TrapCutLedger {
    pub(super) fn require(&self, admitted: &AdmittedAttempt<'_, '_>) -> Result<(), ExecutionError> {
        if self.identity != identity(admitted) {
            return Err(ExecutionError::integrity("N1 foreign trap cut ledger"));
        }
        Ok(())
    }
}

fn formed(expression: &TypedExpr) -> Result<(RangeTypeId, i64), ExecutionError> {
    match (&expression.kind, expression.ty) {
        (ExprKind::FormedRangeLiteral(value), ExprType::Range(ty)) => Ok((ty, *value)),
        _ => Err(mismatch()),
    }
}

/// Bind the expected schedule to original MIR sites. The static operation
/// indices come from the earlier independently validated OrderedNominal.
/// Neither the submitted cut rows nor the builder's task list supply this
/// expected occurrence chronology.
fn source(
    admitted: &AdmittedAttempt<'_, '_>,
    ordered: &OrderedNominal,
) -> Result<(CalleeValue, CalleeValue), ExecutionError> {
    use PlanRole as R;
    let attempt = admitted.attempt();
    let executable = admitted.contract().executable;
    let mir = |function| executable.function_with_work(function, || attempt.work(1));
    let declaration = |function: FunctionId| -> Result<Span, ExecutionError> {
        attempt.work(1)?;
        let function = executable
            .program
            .functions()
            .get(function.0)
            .ok_or_else(mismatch)?;
        Ok(function.span())
    };

    let root = mir(TRAP)?;
    let root_block = root.entry();
    let body = root.block(root_block);
    let [Statement::Let {
        local,
        initializer,
        span: let_span,
    }, Statement::CopyFieldAssign {
        owner,
        record,
        field,
        value,
        span: write_span,
        ..
    }] = body.statements()
    else {
        return Err(mismatch());
    };
    require(attempt, local == owner)?;
    let ExprKind::Call {
        function: seed,
        arguments,
    } = &initializer.kind
    else {
        return Err(mismatch());
    };
    require(
        attempt,
        arguments.is_empty() && initializer.ty == ExprType::Record(*record),
    )?;
    let Terminator::Return { value: call } = body.terminator() else {
        return Err(mismatch());
    };
    let ExprKind::Call {
        function: step,
        arguments,
    } = &call.kind
    else {
        return Err(mismatch());
    };
    let [argument] = arguments.as_slice() else {
        return Err(mismatch());
    };
    let (word, argument_value) = formed(argument)?;
    let (field_type, assigned) = formed(value)?;
    require(
        attempt,
        field_type == word && call.ty == ExprType::Range(word),
    )?;
    let root_origin = executable.origin_with_work(TRAP, root_block, || attempt.work(1))?;

    let seed_body = mir(*seed)?;
    let seed_block = seed_body.entry();
    let Terminator::Return { value: seed_value } = seed_body.block(seed_block).terminator() else {
        return Err(mismatch());
    };
    let ExprKind::RecordConstruct {
        record: seed_record,
        fields,
    } = &seed_value.kind
    else {
        return Err(mismatch());
    };
    let [first, second] = fields.as_slice() else {
        return Err(mismatch());
    };
    require(
        attempt,
        seed_record == record && first.field != second.field,
    )?;
    let field_value = |id: FieldId, expr| -> Result<_, ExecutionError> {
        attempt.work(1)?;
        let (ty, scalar) = formed(expr)?;
        Ok((id, ty, scalar))
    };
    let seed_payload = CalleeValue::Record(
        *seed_record,
        [
            field_value(first.field, &first.value)?,
            field_value(second.field, &second.value)?,
        ],
    );
    require(
        attempt,
        [first, second]
            .iter()
            .any(|field_init| field_init.field == *field),
    )?;
    let seed_origin = executable.origin_with_work(*seed, seed_block, || attempt.work(1))?;

    let step_body = mir(*step)?;
    let step_block = step_body.entry();
    let Terminator::Return { value: subtraction } = step_body.block(step_block).terminator() else {
        return Err(mismatch());
    };
    let ExprKind::Binary {
        op: BinaryOp::Subtract,
        left,
        right,
    } = &subtraction.kind
    else {
        return Err(mismatch());
    };
    let ExprKind::Parameter(parameter) = left.kind else {
        return Err(mismatch());
    };
    let ExprKind::IntegerLiteral(raw) = right.kind else {
        return Err(mismatch());
    };
    attempt.work(1)?;
    let parameter_record = executable
        .program
        .parameters()
        .get(parameter.0)
        .ok_or_else(mismatch)?;
    let range = executable
        .program
        .ranges()
        .get(word.0)
        .ok_or_else(mismatch)?;
    let computed = i128::from(argument_value)
        .checked_sub(i128::from(raw))
        .ok_or_else(mismatch)?;
    require(
        attempt,
        parameter_record.function == *step
            && left.ty == ExprType::Range(word)
            && right.ty == ExprType::IntegerLiteral
            && subtraction.ty == ExprType::Range(word)
            && (range.min..=range.max).contains(&argument_value)
            && !(i128::from(range.min)..=i128::from(range.max)).contains(&computed),
    )?;
    let step_origin = executable.origin_with_work(*step, step_block, || attempt.work(1))?;

    let required = [
        (TRAP, root_block, R::Entry, declaration(TRAP)?, 0),
        (TRAP, root_block, R::Statement, *let_span, 0),
        (TRAP, root_block, R::Expression, initializer.span, 0),
        (*seed, seed_block, R::Entry, declaration(*seed)?, 1),
        (*seed, seed_block, R::Terminator, seed_origin.span, 1),
        (*seed, seed_block, R::Expression, seed_value.span, 1),
        (*seed, seed_block, R::Expression, first.value.span, 1),
        (*seed, seed_block, R::Expression, second.value.span, 1),
        (TRAP, root_block, R::Statement, *write_span, 0),
        (TRAP, root_block, R::Expression, value.span, 0),
        (TRAP, root_block, R::Terminator, root_origin.span, 0),
        (TRAP, root_block, R::Expression, call.span, 0),
        (TRAP, root_block, R::Expression, argument.span, 0),
        (*step, step_block, R::Entry, declaration(*step)?, 2),
        (*step, step_block, R::Terminator, step_origin.span, 2),
        (*step, step_block, R::Expression, subtraction.span, 2),
        (*step, step_block, R::Expression, left.span, 2),
        (*step, step_block, R::Expression, right.span, 2),
    ];
    require(attempt, ordered.rows.len() == required.len())?;
    for (ordinal, (occurrence, expected)) in ordered.rows.iter().zip(required).enumerate() {
        require(
            attempt,
            usize::try_from(occurrence.ordinal) == Ok(ordinal)
                && (occurrence.function, occurrence.block, occurrence.role, occurrence.origin, occurrence.activation) == expected
                // FA5's exact completion set is independent of the conservative
                // completion contribution in EV2's capacity sum.
                && occurrence.completed != matches!(ordinal, 0 | 10 | 11 | 13 | 14 | 15),
        )?;
    }
    Ok((seed_payload, CalleeValue::Range(word, assigned)))
}

struct Oracle<'a, 'b> {
    attempt: &'a Attempt<'b>,
    ordered: &'a OrderedNominal,
    remaining: std::slice::Iter<'a, TrapCut>,
    fuel_unit: u64,
    steps: u64,
    storage: u64,
}

impl Oracle<'_, '_> {
    fn check(
        &mut self,
        ordinal: usize,
        site: TrapCutSite,
        kind: NextGate,
        (before, prospective): (u64, u64),
        held: Option<CalleeValue>,
    ) -> Result<(), ExecutionError> {
        let owner = self.ordered.rows.get(ordinal).ok_or_else(mismatch)?;
        let expected = TrapCut {
            ordinal: owner.ordinal,
            operation: owner.operation,
            site,
            kind,
            before,
            prospective,
            held,
        };
        require(self.attempt, self.remaining.next() == Some(&expected))
    }

    fn fuel(&mut self, ordinal: usize) -> Result<(), ExecutionError> {
        let next = self
            .steps
            .checked_add(self.fuel_unit)
            .ok_or_else(mismatch)?;
        self.check(
            ordinal,
            TrapCutSite::Fuel,
            NextGate::Fuel,
            (self.steps, next),
            None,
        )?;
        self.steps = next;
        Ok(())
    }

    fn depth(
        &mut self,
        ordinal: usize,
        kind: NextGate,
        current: u64,
    ) -> Result<(), ExecutionError> {
        self.check(
            ordinal,
            TrapCutSite::Depth,
            kind,
            (current, current + 1),
            None,
        )
    }

    fn storage(
        &mut self,
        ordinal: usize,
        site: TrapCutSite,
        extra: u64,
        held: Option<CalleeValue>,
    ) -> Result<u64, ExecutionError> {
        let next = self.storage.checked_add(extra).ok_or_else(mismatch)?;
        self.check(ordinal, site, NextGate::Storage, (self.storage, next), held)?;
        Ok(next)
    }
}

fn check(
    admitted: &AdmittedAttempt<'_, '_>,
    ordered: &OrderedNominal,
    ledger: &TrapCutLedger,
) -> Result<(), ExecutionError> {
    use NextGate as G;
    use TrapCutSite as S;

    let attempt = admitted.attempt();
    let (seed, assigned) = source(admitted, ordered)?;
    let contract = admitted.contract();
    let [frames, tasks, values, slots, _, fields, ..] = contract.schedule().machine;
    let qty = |amount| u64::try_from(amount).map_err(|_| mismatch());
    let (frame, task, value, slot) = (qty(frames)?, qty(tasks)?, qty(values)?, qty(slots)?);
    let payload = qty(fields)?.checked_mul(2).ok_or_else(mismatch)?;
    require(
        attempt,
        contract.schema().fuel_unit() == 1 && ledger.rows.len() == CUT_COUNT,
    )?;
    let mut expected = Oracle {
        attempt,
        ordered,
        remaining: ledger.rows.iter(),
        fuel_unit: contract.schema().fuel_unit(),
        steps: 0,
        storage: 0,
    };

    expected.fuel(0)?;
    expected.depth(0, G::CallDepth, 0)?;
    expected.storage = expected.storage(0, S::ReserveFrame, frame, None)?;
    expected.storage = expected.storage(0, S::RootDriveGrowth, task, None)?;
    expected.fuel(1)?;
    expected.storage = expected.storage(1, S::ReserveLocal, slot, None)?;
    expected.storage = expected.storage(1, S::LetCommitGrowth, task, None)?;
    expected.storage = expected.storage(1, S::LetOperandGrowth, task, None)?;
    expected.fuel(2)?;
    expected.depth(2, G::ExpressionDepth, 0)?;
    expected.fuel(3)?;
    expected.depth(3, G::CallDepth, 1)?;
    expected.storage = expected.storage(3, S::ReserveFrame, frame, None)?;
    expected.fuel(4)?;
    expected.storage = expected.storage(4, S::ReturnOperandGrowth, task, None)?;
    expected.fuel(5)?;
    expected.depth(5, G::ExpressionDepth, 0)?;
    expected.storage = expected.storage(5, S::RecordRightGrowth, task, None)?;
    expected.storage = expected.storage(5, S::RecordLeftGrowth, task, None)?;
    for ordinal in [6, 7] {
        expected.fuel(ordinal)?;
        expected.depth(ordinal, G::ExpressionDepth, 1)?;
        expected.storage = expected.storage(ordinal, S::ValuePublication, value, None)?;
    }

    // Reserving staged public fields does not attach their bytes to the
    // Machine. Publication does. The moves through Return and Commit each
    // detach and reattach that payload even though their prospective totals
    // agree with each other and with the earlier independent field reserve.
    expected.storage(5, S::ReserveRecordFields, payload, None)?;
    let detached = expected.storage;
    expected.storage = expected.storage(5, S::RecordPublication, payload, Some(seed))?;
    expected.storage = detached;
    expected.storage(4, S::ReturnPublication, payload, Some(seed))?;
    expected.storage = expected.storage(1, S::LetPublication, payload, Some(seed))?;

    expected.fuel(8)?;
    expected.fuel(9)?;
    expected.depth(9, G::ExpressionDepth, 0)?;
    expected.storage(9, S::ValuePublication, 0, None)?;
    expected.storage(8, S::LookupFieldOwner, 0, Some(assigned))?;
    expected.fuel(10)?;
    expected.fuel(11)?;
    expected.depth(11, G::ExpressionDepth, 0)?;
    expected.fuel(12)?;
    expected.depth(12, G::ExpressionDepth, 1)?;
    expected.storage(12, S::ValuePublication, 0, None)?;
    expected.fuel(13)?;
    expected.depth(13, G::CallDepth, 1)?;
    // Seed's retired frame leaves reusable frame capacity. Only the new
    // parameter slot grows. The argument value is still held by the stack
    // until parameter insertion succeeds.
    expected.storage = expected.storage(13, S::ReserveFrame, slot, None)?;
    expected.fuel(14)?;
    expected.fuel(15)?;
    expected.depth(15, G::ExpressionDepth, 0)?;
    for ordinal in [16, 17] {
        expected.fuel(ordinal)?;
        expected.depth(ordinal, G::ExpressionDepth, 1)?;
        expected.storage(ordinal, S::ValuePublication, 0, None)?;
    }
    require(
        attempt,
        expected.remaining.next().is_none() && expected.steps == 18 && expected.storage == 1264,
    )
}

pub(super) fn validate(
    admitted: &AdmittedAttempt<'_, '_>,
    ordered: &OrderedNominal,
    ledger: &TrapCutLedger,
) -> Result<(), ExecutionError> {
    ledger.require(admitted)?;
    if (
        ordered.request_id,
        ordered.attempt_id,
        ordered.root,
        ordered.executable,
    ) != identity(admitted)
    {
        return Err(ExecutionError::integrity(
            "N1 foreign trap occurrence ledger",
        ));
    }
    let result = (|| {
        check(admitted, ordered, ledger)?;
        check_neighbors(admitted.attempt(), &ledger.rows)
    })();
    result.map_err(|error| admitted.attempt().fail(error))
}

/// Select the first attempted gate outside the configured limits. Nominal
/// custody remains in the already checked segment snapshots, including
/// the left operand before fuel 18 and the argument before slot reserve.
/// This calculation names a stopped prefix. It does not execute that prefix.
fn first_rejection(
    attempt: &Attempt<'_>,
    rows: &[TrapCut],
    limits: [u64; 4],
) -> Result<Option<usize>, ExecutionError> {
    use NextGate as G;

    for (index, row) in rows.iter().enumerate() {
        attempt.work(1)?;
        let limit = match row.kind {
            G::Fuel => limits[0],
            G::CallDepth => limits[1],
            G::ExpressionDepth => limits[2],
            G::Storage => limits[3],
        };
        if row.prospective > limit {
            return Ok(Some(index));
        }
    }
    Ok(None)
}

fn check_neighbors(attempt: &Attempt<'_>, rows: &[TrapCut]) -> Result<(), ExecutionError> {
    let nominal = [18, 2, 2, 1264];
    require(attempt, first_rejection(attempt, rows, nominal)?.is_none())?;
    // FC6's positive limit neighbors. The failed reserve precedes
    // parameter transfer. The failed fuel gate precedes the raw RHS.
    for (limits, index) in [
        ([17, 2, 2, 1264], 49),
        ([18, 1, 2, 1264], 11),
        ([18, 2, 1, 1264], 20),
        ([18, 2, 2, 1263], 42),
    ] {
        require(
            attempt,
            first_rejection(attempt, rows, limits)? == Some(index),
        )?;
    }
    Ok(())
}
