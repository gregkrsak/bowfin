//! Compact nominal cuts projected while each independently checked compute
//! segment is live. The original-MIR oracle checks the joined sequence.

use super::super::{CheckedExecutable, ExecutionError};
use super::accounted_facts::ColorFreeFact;
use super::accounted_machine_callee::{CalleeGate, CalleePhase, CalleePrefix, CalleeState};
use super::accounted_machine_commit::{CommitPhase, CommitRow};
use super::accounted_machine_first_next::{FirstNext, FirstNextPhase};
use super::accounted_machine_follow::{FollowPhase, FollowPrefix};
use super::accounted_machine_loop_entry::{LoopEntry, LoopEntryPhase, LoopEntryState};
use super::accounted_machine_next::{
    NextGate, NextPayload, NextPhase, NextPrefix, NextTask, NextTaskKind,
};
use super::accounted_machine_prefix::{MachineTaskPrefix, PrefixGate, PrefixPhase};
use super::accounted_machine_reuse_cuts::ReuseChronology;
use super::accounted_machine_step_entry::StepEntry;
use super::accounted_occurrences::{NominalOccurrence, OrderedNominal};
use super::admit::AdmittedAttempt;
use super::fixture::{Attempt, CleanupScope};
use super::plan::PlanRole;
use crate::hir::FunctionId;
use crate::lexer::Span;
use crate::mir::{BasicBlockId, Origin, OriginKind};

pub(super) const CUTS: usize = 4258;
const OPERATIONS: usize = 64;
const ROOT: FunctionId = FunctionId(2);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CutSite {
    Charge,
    Depth,
    Frame,
    Queue,
    LocalLookup,
    FieldLookup,
    ValuePublication,
    ReturnPublication,
    LocalPublication,
    RecordFields,
    MoveLookup,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ComputeCut {
    pub(super) operation: u32,
    pub(super) occurrence: u32,
    pub(super) kind: NextGate,
    pub(super) site: CutSite,
    pub(super) before: u64,
    pub(super) prospective: u64,
    /// The canonical source site can differ from the ambient origin in
    /// an actual capture (for example, during Invoke).
    pub(super) origin: Origin,
    pub(super) expression: Option<Span>,
}

pub(super) struct ComputeLedger<'a, 's> {
    attempt: &'a Attempt<'s>,
    executable: &'s CheckedExecutable,
    ordered: &'a OrderedNominal,
    facts: &'a [ColorFreeFact],
    last: [Option<u32>; OPERATIONS],
    active: Option<u32>,
    reached: usize,
    pub(super) rows: Vec<ComputeCut>,
}

fn mismatch() -> ExecutionError {
    ExecutionError::integrity("N1 ordered compute cut ledger")
}

fn require(attempt: &Attempt<'_>, predicate: bool) -> Result<(), ExecutionError> {
    attempt.work(1)?;
    if predicate {
        Ok(())
    } else {
        Err(mismatch())
    }
}

impl<'a, 's> ComputeLedger<'a, 's> {
    pub(super) fn new(
        admitted: &'a AdmittedAttempt<'s, '_>,
        ordered: &'a OrderedNominal,
        facts: &'a [ColorFreeFact],
        cleanup: &mut CleanupScope<'_, '_>,
    ) -> Result<Self, ExecutionError> {
        let attempt = admitted.attempt();
        let executable = admitted.contract().executable;
        if (
            ordered.request_id,
            ordered.attempt_id,
            ordered.root,
            ordered.executable,
        ) != (
            attempt.request_identity(),
            attempt.identity(),
            ROOT,
            executable as *const _,
        ) || attempt.root() != ROOT
            || admitted.contract().entry() != ROOT
        {
            return Err(ExecutionError::integrity("N1 foreign compute cut ledger"));
        }
        cleanup.require_attempt(attempt)?;
        require(attempt, facts.len() <= OPERATIONS)?;
        let mut rows = Vec::new();
        cleanup.reserve_allocation(1)?;
        attempt.reserve_vec(&mut rows, CUTS, cleanup)?;
        Ok(Self {
            attempt,
            executable,
            ordered,
            facts,
            last: [None; OPERATIONS],
            active: None,
            reached: 0,
            rows,
        })
    }

    fn fact(&self, operation: u32) -> Result<&ColorFreeFact, ExecutionError> {
        self.attempt.work(1)?;
        let fact = self.facts.get(operation as usize).ok_or_else(mismatch)?;
        require(
            self.attempt,
            fact.operation == operation
                && fact.root == ROOT
                && fact.request_id == self.attempt.request_identity()
                && fact.attempt_id == self.attempt.identity()
                && std::ptr::eq(fact.executable, self.executable),
        )?;
        Ok(fact)
    }

    fn event_origin(
        &self,
        occurrence: &NominalOccurrence,
    ) -> Result<(Origin, Option<Span>), ExecutionError> {
        let mut fact = self.fact(occurrence.operation)?;
        require(
            self.attempt,
            (
                fact.function,
                fact.block,
                fact.statement,
                fact.role,
                fact.origin,
            ) == (
                occurrence.function,
                occurrence.block,
                occurrence.statement,
                occurrence.role,
                occurrence.origin,
            ),
        )?;
        let expression = (fact.role == PlanRole::Expression).then_some(fact.origin);
        for _ in 0..=4 {
            let kind = match fact.role {
                PlanRole::Entry => OriginKind::FunctionBoundary,
                PlanRole::Statement => OriginKind::Statement,
                PlanRole::Terminator => fact.origin_kind,
                PlanRole::Expression => {
                    fact = self.fact(fact.parent_operation.ok_or_else(mismatch)?)?;
                    continue;
                }
            };
            return Ok((
                Origin {
                    kind,
                    span: fact.origin,
                },
                expression,
            ));
        }
        Err(mismatch())
    }

    fn append(
        &mut self,
        operation: u32,
        occurrence: u32,
        site: CutSite,
        before: u64,
        gate: CalleeGate,
    ) -> Result<(), ExecutionError> {
        require(
            self.attempt,
            self.rows.len() < CUTS && gate.prospective >= before,
        )?;
        let owner = self
            .ordered
            .rows
            .get(occurrence as usize)
            .ok_or_else(mismatch)?;
        require(
            self.attempt,
            (owner.operation, owner.ordinal) == (operation, occurrence),
        )?;
        let (origin, expression) = self.event_origin(owner)?;
        self.rows.push(ComputeCut {
            operation,
            occurrence,
            kind: gate.kind,
            site,
            before,
            prospective: gate.prospective,
            origin,
            expression,
        });
        Ok(())
    }

    fn gate(
        &mut self,
        operation: u32,
        site: CutSite,
        before: u64,
        gate: CalleeGate,
    ) -> Result<(), ExecutionError> {
        let last = self.last.get_mut(operation as usize).ok_or_else(mismatch)?;
        if gate.kind == NextGate::Fuel {
            let ordinal = u32::try_from(self.reached).map_err(|_| mismatch())?;
            require(
                self.attempt,
                u64::from(ordinal) == before && before.checked_add(1) == Some(gate.prospective),
            )?;
            *last = Some(ordinal);
            self.active = Some(operation);
            self.reached += 1;
            self.append(operation, ordinal, CutSite::Charge, before, gate)
        } else {
            let ordinal = last.ok_or_else(mismatch)?;
            self.append(operation, ordinal, site, before, gate)
        }
    }

    fn active(&self) -> Result<u32, ExecutionError> {
        self.active.ok_or_else(mismatch)
    }

    fn root_drive(
        &self,
        block: BasicBlockId,
        cursor: u8,
        origin: Origin,
    ) -> Result<u32, ExecutionError> {
        let occurrence = self.ordered.rows.get(self.reached).ok_or_else(mismatch)?;
        require(
            self.attempt,
            (
                occurrence.function,
                occurrence.block,
                occurrence.statement,
                occurrence.origin,
            ) == (ROOT, block, usize::from(cursor), origin.span)
                && matches!(occurrence.role, PlanRole::Statement | PlanRole::Terminator),
        )?;
        Ok(occurrence.operation)
    }

    fn drive(&self, state: &LoopEntryState, origin: Origin) -> Result<u32, ExecutionError> {
        self.root_drive(state.block, state.machine.statement_cursor, origin)
    }

    fn checked_task(&self, task: NextTask) -> Result<(), ExecutionError> {
        require(
            self.attempt,
            (task.request_id, task.attempt_id, task.root)
                == (
                    self.attempt.request_identity(),
                    self.attempt.identity(),
                    ROOT,
                ),
        )
    }

    fn invoke_entry(&self, task: NextTask) -> Result<u32, ExecutionError> {
        let NextPayload::Invoke {
            function,
            arguments: 1,
        } = task.payload
        else {
            return Err(mismatch());
        };
        let mut found = None;
        for fact in self.facts {
            self.attempt.work(1)?;
            if fact.function == function && fact.role == PlanRole::Entry {
                require(self.attempt, found.replace(fact.operation).is_none())?;
            }
        }
        found.ok_or_else(mismatch)
    }

    fn action(
        &mut self,
        operation: u32,
        site: CutSite,
        state: &CalleeState,
        gate: CalleeGate,
    ) -> Result<(), ExecutionError> {
        use NextGate as G;
        let (site, before) = match gate.kind {
            G::Fuel => (CutSite::Charge, state.steps),
            G::CallDepth => (CutSite::Depth, u64::from(state.frame_count)),
            G::ExpressionDepth => (
                CutSite::Depth,
                gate.prospective.checked_sub(1).ok_or_else(mismatch)?,
            ),
            G::Storage => (site, state.storage),
        };
        self.gate(operation, site, before, gate)
    }

    pub(super) fn initial(
        &mut self,
        prefix: &MachineTaskPrefix,
        next: &NextPrefix,
        follow: &FollowPrefix,
        callee: &CalleePrefix,
        commit: &[CommitRow],
    ) -> Result<(), ExecutionError> {
        use CutSite as S;
        use NextGate as G;
        let mut previous = (0, 0);
        for row in &prefix.rows {
            self.attempt.work(1)?;
            if let Some(gate) = row.gate {
                let (operation, site, kind, before, prospective) = match (gate, row.phase) {
                    (PrefixGate::Fuel, _) => {
                        (row.operation, S::Charge, G::Fuel, previous.0, row.steps)
                    }
                    (PrefixGate::CallDepth, _) => (row.operation, S::Depth, G::CallDepth, 0, 1),
                    (PrefixGate::Storage, phase) => (
                        self.active()?,
                        match phase {
                            PrefixPhase::FrameReserve => S::Frame,
                            PrefixPhase::SlotReserve => S::LocalLookup,
                            PrefixPhase::QueueRootDrive
                            | PrefixPhase::QueueContinueDrive
                            | PrefixPhase::QueueCommit
                            | PrefixPhase::QueueEval => S::Queue,
                            _ => return Err(mismatch()),
                        },
                        G::Storage,
                        previous.1,
                        row.prospective_storage,
                    ),
                };
                self.gate(operation, site, before, CalleeGate { kind, prospective })?;
            }
            previous = (row.steps, row.storage);
        }
        for row in &next.rows {
            self.attempt.work(1)?;
            if let Some(kind) = row.gate {
                let (op, site, before, prospective) = match kind {
                    G::Fuel => (row.operation, S::Charge, previous.0, row.steps),
                    G::ExpressionDepth => (row.operation, S::Depth, 0, 1),
                    G::CallDepth => (row.operation, S::Depth, 1, 2),
                    G::Storage => (
                        self.active()?,
                        if row.phase == NextPhase::FrameReserve {
                            S::Frame
                        } else {
                            S::Queue
                        },
                        previous.1,
                        row.prospective_storage,
                    ),
                };
                self.gate(op, site, before, CalleeGate { kind, prospective })?;
            }
            previous = (row.steps, row.storage);
        }
        for row in &follow.rows {
            self.attempt.work(1)?;
            if let Some(kind) = row.gate {
                let (op, site, before, prospective) = match (row.phase, kind) {
                    (FollowPhase::ReturnFuel, G::Fuel) => {
                        (row.operation, S::Charge, previous.0, row.steps)
                    }
                    (FollowPhase::QueueReturn | FollowPhase::QueueOperandEval, G::Storage) => (
                        self.active()?,
                        S::Queue,
                        previous.1,
                        row.prospective_storage,
                    ),
                    _ => return Err(mismatch()),
                };
                self.gate(op, site, before, CalleeGate { kind, prospective })?;
            }
            previous = (row.steps, row.storage);
        }
        for row in &callee.rows {
            self.attempt.work(1)?;
            let Some(gate) = row.gate else {
                continue;
            };
            self.checked_task(row.task)?;
            let site = match row.phase {
                CalleePhase::Fuel => S::Charge,
                CalleePhase::Depth => S::Depth,
                CalleePhase::QueueRecord | CalleePhase::QueueOperand => S::Queue,
                CalleePhase::ReserveRecord => S::RecordFields,
                CalleePhase::PublishValue if row.task.kind == NextTaskKind::Return => {
                    S::ReturnPublication
                }
                CalleePhase::PublishValue => S::ValuePublication,
                _ => return Err(mismatch()),
            };
            self.action(row.task.operation, site, &row.before, gate)?;
        }
        for row in commit {
            self.attempt.work(1)?;
            let Some(prospective) = row.prospective else {
                continue;
            };
            self.checked_task(row.task)?;
            let (op, site, kind, before) = match row.phase {
                CommitPhase::ReservePublication => (
                    row.task.operation,
                    S::LocalPublication,
                    G::Storage,
                    row.machine.storage,
                ),
                CommitPhase::ContinuingFuel => (
                    self.root_drive(row.block, row.machine.statement_cursor, row.origin)?,
                    S::Charge,
                    G::Fuel,
                    prospective.checked_sub(1).ok_or_else(mismatch)?,
                ),
                _ => return Err(mismatch()),
            };
            self.gate(op, site, before, CalleeGate { kind, prospective })?;
        }
        Ok(())
    }

    pub(super) fn loop_entry(
        &mut self,
        entry: &LoopEntry,
        first: &FirstNext,
    ) -> Result<(), ExecutionError> {
        for row in &entry.rows {
            self.attempt.work(1)?;
            let Some(gate) = row.gate else {
                continue;
            };
            self.checked_task(row.task)?;
            let op = match (row.phase, row.task.kind) {
                (LoopEntryPhase::Fuel, NextTaskKind::Drive) => {
                    self.drive(&row.before, row.origin)?
                }
                _ => row.task.operation,
            };
            self.action(op, CutSite::ValuePublication, &row.before.machine, gate)?;
        }
        for row in &first.rows {
            self.attempt.work(1)?;
            let Some(gate) = row.gate else {
                continue;
            };
            self.checked_task(row.task)?;
            let op = match row.phase {
                FirstNextPhase::LetFuel => self.drive(&row.before.machine, row.origin)?,
                FirstNextPhase::ReserveSlot => self.active()?,
                _ => return Err(mismatch()),
            };
            self.action(op, CutSite::LocalLookup, &row.before.machine.machine, gate)?;
        }
        Ok(())
    }

    pub(super) fn iteration(
        &mut self,
        entry: &StepEntry,
        part: &ReuseChronology<'_>,
    ) -> Result<(), ExecutionError> {
        use super::accounted_machine_first_backedge::BackedgePhase;
        use super::accounted_machine_reused_next::ReusePhase;
        use CutSite as S;
        for row in &entry.rows {
            self.attempt.work(1)?;
            let Some(gate) = row.gate else {
                continue;
            };
            self.checked_task(row.task)?;
            let (op, site) = if row.task.kind == NextTaskKind::Invoke {
                (self.invoke_entry(row.task)?, S::Frame)
            } else {
                (row.task.operation, S::ValuePublication)
            };
            self.action(op, site, &row.before.next.machine.machine, gate)?;
        }
        for row in &part.body.rows {
            self.attempt.work(1)?;
            let Some(gate) = row.gate else {
                continue;
            };
            self.checked_task(row.task)?;
            let site = if row.task.kind == NextTaskKind::Return {
                S::ReturnPublication
            } else {
                S::ValuePublication
            };
            self.action(
                row.task.operation,
                site,
                &row.before.next.machine.machine,
                gate,
            )?;
        }
        for row in &part.commit.rows {
            self.attempt.work(1)?;
            let Some(gate) = row.gate else {
                continue;
            };
            self.checked_task(row.task)?;
            self.action(
                row.task.operation,
                S::LocalPublication,
                &row.before.machine.next.machine.machine,
                gate,
            )?;
        }
        for row in &part.backedge.rows {
            self.attempt.work(1)?;
            let Some(gate) = row.gate else {
                continue;
            };
            self.checked_task(row.task)?;
            let state = &row.before.commit.machine.next.machine;
            let operation = if gate.kind == NextGate::Fuel && row.task.kind == NextTaskKind::Drive {
                self.drive(state, row.origin)?
            } else {
                row.task.operation
            };
            let site = match row.phase {
                BackedgePhase::ReserveCommit => S::FieldLookup,
                BackedgePhase::LookupRootRecord(_) => S::MoveLookup,
                BackedgePhase::PublishValue if row.task.kind == NextTaskKind::Return => {
                    S::ReturnPublication
                }
                _ => S::ValuePublication,
            };
            self.action(operation, site, &state.machine, gate)?;
        }
        if let Some(reuse) = part.reuse {
            for row in &reuse.rows {
                self.attempt.work(1)?;
                let Some(gate) = row.gate else {
                    continue;
                };
                self.checked_task(row.task)?;
                let state = &row.before.backedge.commit.machine.next.machine;
                let operation = match row.phase {
                    ReusePhase::LetFuel => self.drive(state, row.origin)?,
                    ReusePhase::ReusedLocalCut => self.active()?,
                    ReusePhase::InitializerFuel => row.task.operation,
                    _ => return Err(mismatch()),
                };
                self.action(operation, S::LocalLookup, &state.machine, gate)?;
            }
        }
        Ok(())
    }

    pub(super) fn validate(
        &self,
        admitted: &AdmittedAttempt<'_, '_>,
    ) -> Result<(), ExecutionError> {
        self.validate_to(admitted, false)
    }

    pub(super) fn validate_through_third(
        &self,
        admitted: &AdmittedAttempt<'_, '_>,
    ) -> Result<(), ExecutionError> {
        self.validate_to(admitted, true)
    }

    fn validate_to(
        &self,
        admitted: &AdmittedAttempt<'_, '_>,
        through_third: bool,
    ) -> Result<(), ExecutionError> {
        use super::accounted_compute_cut_oracle as oracle;

        if !std::ptr::eq(self.attempt, admitted.attempt())
            || !std::ptr::eq(self.executable, admitted.contract().executable)
        {
            return Err(ExecutionError::integrity("N1 foreign compute cut ledger"));
        }
        let validate = || {
            let (cuts, reached) = if through_third {
                (
                    oracle::THIRD_BACKEDGE_CUTS.iter().sum(),
                    oracle::THIRD_BACKEDGE_CUTS[0],
                )
            } else {
                (CUTS, self.ordered.rows.len())
            };
            require(
                self.attempt,
                self.rows.len() == cuts && self.reached == reached,
            )?;
            for row in &self.rows {
                let source = self
                    .ordered
                    .rows
                    .get(row.occurrence as usize)
                    .ok_or_else(mismatch)?;
                require(
                    self.attempt,
                    row.operation == source.operation
                        && self.event_origin(source)? == (row.origin, row.expression),
                )?;
            }
            if through_third {
                oracle::validate_through_third(admitted, self.ordered, &self.rows)
            } else {
                oracle::validate(admitted, self.ordered, &self.rows)
            }
        };
        validate().map_err(|error| self.attempt.fail(error))
    }
}
