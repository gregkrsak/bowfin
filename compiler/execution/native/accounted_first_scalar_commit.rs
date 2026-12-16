//! Bounded FA10 binding evidence for the first `let next = step(state.x)`.

use super::accounted_machine_next::NextTask;
use super::accounted_machine_scalar_commit::{
    CheckedFirstScalarCommit, LocalPublication, ScalarCommit,
};
use super::accounted_machine_step_body::StepBody;
use super::accounted_machine_step_entry::StepEntry;
use super::admit::AdmittedAttempt;
use super::plan::Transfer;
use crate::execution::ExecutionError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct CallResult {
    pub(super) invoke: NextTask,
    pub(super) returned: NextTask,
    pub(super) occurrence: u8,
    pub(super) value_position: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Boundary {
    Select(NextTask),
    CheckDestination,
    AdmitPublication,
    DenyPublication,
    ReserveLocal,
    Bind(Transfer, CallResult),
    VacateSource(CallResult),
    Complete(NextTask),
    // Mutants can propose a physical pop, unrelated work, or redundant
    // availability in place of a required semantic boundary.
    TakeValue,
    Drive,
    PublishAvailable,
}

pub(super) struct FirstScalarCommit {
    pub(super) source: CallResult,
    pub(super) local: LocalPublication,
    pub(super) drive: NextTask,
    pub(super) cut_owner: NextTask,
    pub(super) storage: [u64; 3],
    pub(super) success: [Option<Boundary>; 7],
    pub(super) stopped: [Option<Boundary>; 7],
}

fn mismatch() -> ExecutionError {
    ExecutionError::integrity("N1 first scalar Commit custody")
}

pub(super) fn propose(
    admitted: &AdmittedAttempt<'_, '_>,
    entry: &StepEntry,
    body: &StepBody,
    commit: &ScalarCommit,
) -> Result<FirstScalarCommit, ExecutionError> {
    use Boundary::*;
    let attempt = admitted.attempt();
    (|| {
        entry.require(admitted)?;
        body.require(admitted)?;
        commit.require(admitted)?;
        attempt.work(5)?;
        let [pop, _, cut, store] = commit.rows.as_slice() else {
            return Err(mismatch());
        };
        let source = CallResult {
            invoke: entry.rows.last().ok_or_else(mismatch)?.task,
            returned: body.rows.last().ok_or_else(mismatch)?.task,
            occurrence: entry.occurrence(),
            value_position: 0,
        };
        let receiver = pop.task;
        Ok(FirstScalarCommit {
            source,
            local: store.after.publication.ok_or_else(mismatch)?,
            drive: store.after.machine.next.machine.machine.queue[0].ok_or_else(mismatch)?,
            cut_owner: cut.task,
            storage: [
                cut.before.machine.next.machine.machine.storage,
                cut.gate.ok_or_else(mismatch)?.prospective,
                cut.after.machine.next.machine.machine.storage,
            ],
            success: [
                Some(Select(receiver)),
                Some(CheckDestination),
                Some(AdmitPublication),
                Some(ReserveLocal),
                Some(Bind(Transfer::Copy, source)),
                Some(VacateSource(source)),
                Some(Complete(receiver)),
            ],
            stopped: [
                Some(Select(receiver)),
                Some(CheckDestination),
                Some(DenyPublication),
                None,
                None,
                None,
                None,
            ],
        })
    })()
    .map_err(|error| attempt.fail(error))
}

pub(super) fn validate(
    admitted: &AdmittedAttempt<'_, '_>,
    checked: &CheckedFirstScalarCommit,
    proposal: &FirstScalarCommit,
) -> Result<(), ExecutionError> {
    use Boundary::*;
    let attempt = admitted.attempt();
    let require = |lawful| {
        attempt.work(1)?;
        if lawful {
            Ok(())
        } else {
            Err(mismatch())
        }
    };
    (|| {
        // The independently checked Return names the exact CALL_RESULT.
        // A physical Pop only stages it in the Commit action. FA10 keeps its
        // semantic generation available through the cut, reserve and Copy.
        let source = CallResult {
            invoke: checked.invoke,
            returned: checked.returned,
            occurrence: checked.publication.occurrence,
            value_position: 0,
        };
        let receiver = checked.receiver;
        require(proposal.source == source)?;
        require(proposal.local == checked.publication)?;
        require(proposal.drive == checked.drive)?;
        require(proposal.cut_owner == receiver)?;
        require(proposal.storage == [checked.storage; 3])?;

        let mut success = proposal.success.into_iter();
        let mut expect = |event| require(success.next() == Some(Some(event)));
        expect(Select(receiver))?;
        expect(CheckDestination)?;
        expect(AdmitPublication)?;
        expect(ReserveLocal)?;
        expect(Bind(Transfer::Copy, source))?;
        expect(VacateSource(source))?;
        expect(Complete(receiver))?;

        // Conditional FA10 denial at the existing cut. The source above
        // remains live, and absence of subsequent events leaves LOCAL absent.
        let mut stopped = proposal.stopped.into_iter();
        for event in [Select(receiver), CheckDestination, DenyPublication] {
            require(stopped.next() == Some(Some(event)))?;
        }
        for row in stopped {
            require(row.is_none())?;
        }
        Ok(())
    })()
    .map_err(|error| attempt.fail(error))
}
