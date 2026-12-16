//! Bounded EV2 custody for the first successful compute step Return.
//! The proof uses semantic work identities, with no physical colors or generations.

use super::accounted_machine_callee::CalleeValue;
use super::accounted_machine_next::{NextGate, NextTask};
use super::accounted_machine_step_body::StepBody;
use super::accounted_machine_step_body_check::CheckedFirstStepReturn;
use super::accounted_machine_step_entry::StepEntry;
use super::admit::AdmittedAttempt;
use crate::{execution::ExecutionError, hir::ParameterId};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Boundary {
    OperandLookup,
    TakeOperand,
    AdmitPublication,
    DenyPublication,
    ConvertHoldAndReserve,
    CopyIntoResult,
    VacateOperand,
    VacateParameter,
    LeaveCallee,
    CompleteReturn,
    CallerCustody,
    AbandonHold,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Publication {
    pub(super) owner: NextTask,
    pub(super) before: u64,
    pub(super) prospective: u64,
    pub(super) after: u64,
}

/// Detached nominal sequence and one counterfactual at its mandatory storage cut.
/// The latter has the same retained source and parameter and no normal successor.
pub(super) struct StepReturnSuffix {
    pub(super) occurrence: u8,
    pub(super) invoke: NextTask,
    pub(super) operand: NextTask,
    pub(super) returned: NextTask,
    pub(super) caller: NextTask,
    pub(super) parameter: ParameterId,
    pub(super) value: CalleeValue,
    pub(super) held: CalleeValue,
    pub(super) delivered: CalleeValue,
    pub(super) publication: Publication,
    pub(super) after_leave: u64,
    pub(super) success: [Option<Boundary>; 10],
    pub(super) stopped: [Option<Boundary>; 10],
}

fn mismatch() -> ExecutionError {
    ExecutionError::integrity("N1 first step Return suffix custody")
}

pub(super) fn propose(
    admitted: &AdmittedAttempt<'_, '_>,
    entry: &StepEntry,
    body: &StepBody,
) -> Result<StepReturnSuffix, ExecutionError> {
    use Boundary::*;
    let attempt = admitted.attempt();
    let result = (|| {
        entry.require(admitted)?;
        body.require(admitted)?;
        attempt.work(5)?;
        let [.., produced, selected, taken, published, retired] = body.rows.as_slice() else {
            return Err(mismatch());
        };
        let taken_state = taken.after.next.machine.machine;
        let published_state = published.after.next.machine.machine;
        let end = retired.after.next.machine.machine;
        let prospective = published.gate.ok_or_else(mismatch)?.prospective;
        Ok(StepReturnSuffix {
            occurrence: entry.occurrence(),
            invoke: entry.rows.last().ok_or_else(mismatch)?.task,
            operand: produced.task,
            returned: selected.task,
            caller: end.queue[1].ok_or_else(mismatch)?,
            parameter: taken.after.frame.ok_or_else(mismatch)?.parameter,
            value: produced.after.next.machine.machine.values[0].ok_or_else(mismatch)?,
            held: taken_state.held.ok_or_else(mismatch)?,
            delivered: end.values[0].ok_or_else(mismatch)?,
            publication: Publication {
                owner: published.task,
                before: published.before.next.machine.machine.storage,
                prospective,
                after: published_state.storage,
            },
            after_leave: end.storage,
            // Copy itself makes the reserved result available. Caller custody
            // is established after the callee's leave and Return completion.
            success: [
                Some(OperandLookup),
                Some(TakeOperand),
                Some(AdmitPublication),
                Some(ConvertHoldAndReserve),
                Some(CopyIntoResult),
                Some(VacateOperand),
                Some(VacateParameter),
                Some(LeaveCallee),
                Some(CompleteReturn),
                Some(CallerCustody),
            ],
            stopped: [
                Some(OperandLookup),
                Some(TakeOperand),
                Some(DenyPublication),
                Some(AbandonHold),
                None,
                None,
                None,
                None,
                None,
                None,
            ],
        })
    })();
    result.map_err(|error| attempt.fail(error))
}

pub(super) fn validate(
    admitted: &AdmittedAttempt<'_, '_>,
    checked: &CheckedFirstStepReturn<'_>,
    proposal: &StepReturnSuffix,
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    let require = |lawful| {
        attempt.work(1)?;
        if lawful {
            Ok(())
        } else {
            Err(mismatch())
        }
    };
    let result = (|| {
        use Boundary::*;
        let (occurrence, invoke, [produced, selected, taken, published, retired]) =
            checked.evidence(admitted)?;
        let source = produced.after.next.machine.machine;
        let held = taken.after.next.machine.machine;
        let before = published.before.next.machine.machine;
        let published_value = published.after.next.machine.machine;
        let caller = retired.after.next.machine.machine;
        let frame = taken.after.frame.ok_or_else(mismatch)?;
        let value = source.values[0].ok_or_else(mismatch)?;
        let receiver = caller.queue[1].ok_or_else(mismatch)?;
        let gate = published.gate.ok_or_else(mismatch)?;

        require(proposal.occurrence == occurrence)?;
        require(proposal.invoke == invoke)?;
        require(proposal.operand == produced.task)?;
        require(proposal.returned == selected.task)?;
        require(proposal.caller == receiver)?;
        require(proposal.parameter == frame.parameter)?;
        require(proposal.value == value && proposal.held == value && proposal.delivered == value)?;
        require(held.held == Some(value) && before.held == Some(value))?;
        require(gate.kind == NextGate::Storage && gate.prospective == before.storage)?;
        require(proposal.publication.owner == selected.task)?;
        require(
            (
                proposal.publication.before,
                proposal.publication.prospective,
                proposal.publication.after,
                proposal.after_leave,
            ) == (
                before.storage,
                gate.prospective,
                published_value.storage,
                caller.storage,
            ),
        )?;

        // Compare each boundary against the checked physical anchor and EV2
        // ownership order. In particular TakeReturn does not retire the frame
        // or free the call-result hold, and Copy never produces a second
        // AVAILABLE transition or ends its own source.
        let mut successful = proposal.success.into_iter();
        let mut expect = |event| require(successful.next() == Some(Some(event)));
        expect(OperandLookup)?;
        expect(TakeOperand)?;
        expect(AdmitPublication)?;
        expect(ConvertHoldAndReserve)?;
        expect(CopyIntoResult)?;
        expect(VacateOperand)?;
        expect(VacateParameter)?;
        expect(LeaveCallee)?;
        expect(CompleteReturn)?;
        expect(CallerCustody)?;
        require(successful.next().is_none())?;

        // This denied cut is a diagnostic prefix, not a new runtime limit.
        // The exact held operand, live parameter and invocation above remain
        // its custody until the hold is abandoned. No result is materialized.
        let mut stopped = proposal.stopped.into_iter();
        for event in [OperandLookup, TakeOperand, DenyPublication, AbandonHold] {
            require(stopped.next() == Some(Some(event)))?;
        }
        for row in stopped {
            require(row.is_none())?;
        }
        Ok(())
    })();
    result.map_err(|error| attempt.fail(error))
}
