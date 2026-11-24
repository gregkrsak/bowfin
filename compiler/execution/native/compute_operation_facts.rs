//! Source-bound control facts for the four original compute Gotos.
//!
//! A Drive has freed one task cell when it reaches a Goto. The successor
//! Drive uses that cell, so Goto contributes a fuel cut but no queue-growth
//! cut, suspension, or separate branch event. Dynamic work identities and
//! the actual first failed cut still require invocation-local evidence.

use super::{
    block_first, contained_relationship, entry_operation, finish_template, goto_edge, pack32,
    template_base, Completion, CompletionDisposition, CompletionTarget, CutKind, EventCondition,
    EventKind, EventOperand, ExitTarget, LimitSuffix, NativePlanV1, OperationFacts, PlanRole,
    ReachRelationship, Responsibility, TemplateStep, NO_OPERAND, NO_OPERATION,
};
use crate::{
    execution::{
        contract::{Contract, Role},
        ExecutionError,
    },
    hir::FunctionId,
    mir::{BasicBlockId, Terminator},
};

const COMPUTE: FunctionId = FunctionId(2);

fn mismatch() -> ExecutionError {
    ExecutionError::integrity("N1 compute Goto facts and fuel suffix")
}

fn normal_facts(entry: usize, next: ReachRelationship) -> OperationFacts {
    use EventCondition::{Always, OnSuccess};
    use EventKind::{Cut, OpComplete, OpReached};
    use EventOperand as O;

    let mut fuel = template_base(
        Cut,
        Always,
        O::Constant(1),
        O::CurrentFuel,
        O::AttemptedFuel,
    );
    fuel.cut = Some(CutKind::Fuel);
    let reached = template_base(
        OpReached,
        Always,
        O::WorkId,
        O::Pack32_16_16(
            Box::new(O::ParentWorkId),
            Box::new(O::Constant(u64::from(NO_OPERAND))),
            Box::new(O::Constant(0)),
        ),
        pack32(O::ContinuationOperation, O::ProducerOperation),
    );
    let mut complete = template_base(
        OpComplete,
        OnSuccess,
        O::WorkId,
        pack32(O::Constant(2), O::Constant(u64::from(NO_OPERATION))),
        pack32(O::NextWorkId, O::Constant(u64::from(next.operation))),
    );
    complete.completion = Some(Completion {
        disposition: CompletionDisposition::Control,
        result_slot: None,
        target: CompletionTarget::Fresh { relationship: next },
    });
    let mut template = vec![fuel, reached, complete];
    finish_template(&mut template);
    OperationFacts {
        fuel_charge: 1,
        structural_depth: 0,
        continuation: Some(entry),
        slots: Vec::new(),
        template,
        responsibility: Responsibility::Generated,
    }
}

fn fuel_suffix(operation: usize, entry: usize) -> LimitSuffix {
    use EventCondition::OnFailure;
    use EventKind::{ActivationLeave, LimitStop, Terminal};
    use EventOperand as O;

    let mut stop = template_base(
        LimitStop,
        OnFailure,
        O::Constant(1),
        O::CurrentFuel,
        O::AttemptedFuel,
    );
    stop.cut = Some(CutKind::Fuel);
    stop.success_target = ExitTarget::Continue(1);
    stop.failure_target = ExitTarget::LimitUnwind;
    let mut leave = template_base(
        ActivationLeave,
        OnFailure,
        O::ActivationId,
        pack32(O::Constant(operation as u64), O::Constant(entry as u64)),
        pack32(O::Constant(u64::from(NO_OPERATION)), O::Constant(3)),
    );
    leave.activation = O::Constant(0);
    leave.success_target = ExitTarget::Continue(2);
    leave.failure_target = ExitTarget::LimitUnwind;
    let mut terminal = template_base(
        Terminal,
        OnFailure,
        O::Constant(4),
        O::CurrentFuel,
        O::StorageHighWater,
    );
    terminal.success_target = ExitTarget::LimitUnwind;
    terminal.failure_target = ExitTarget::LimitUnwind;
    LimitSuffix {
        operation,
        cut: CutKind::Fuel,
        cut_template_index: 0,
        storage_ordinal: None,
        primary: 4,
        steps: vec![stop, leave, terminal],
    }
}

fn packing_is(operand: &EventOperand, low: &EventOperand, high: &EventOperand) -> bool {
    matches!(operand, EventOperand::Pack32(a, b) if a.as_ref() == low && b.as_ref() == high)
}

fn no_slot_fields(row: &TemplateStep) -> bool {
    row.child.is_none()
        && row.suspension_reason.is_none()
        && row.source_slot.is_none()
        && row.destination_slot.is_none()
        && row.transfer.is_none()
        && row.slot_action.is_none()
        && row.mask_before == 0
        && row.mask_after == 0
        && row.growth_component.is_none()
        && row.detail == 0
}

/// Independently check the proposed facts. The original MIR selects the
/// target and the retained Contract locates both operations. The validator
/// does not call the builder's CFG/relationship selectors or templates.
fn check_original(
    retained: &Contract<'_>,
    operation: usize,
    source: BasicBlockId,
    facts: &OperationFacts,
    suffix: &LimitSuffix,
) -> Result<(), ExecutionError> {
    use EventCondition::{Always, OnFailure, OnSuccess};
    use EventKind::{ActivationLeave, Cut, LimitStop, OpComplete, OpReached, Terminal};
    use EventOperand as O;
    use ExitTarget::{Continue, LimitUnwind, Return};

    if retained.entry() != COMPUTE || retained.functions().first() != Some(&COMPUTE) {
        return Err(mismatch());
    }
    let original = retained.executable.function(COMPUTE)?;
    let block = original
        .blocks()
        .find_map(|(id, block)| (id == source).then_some(block))
        .ok_or_else(mismatch)?;
    let Terminator::Goto { target } = block.terminator() else {
        return Err(mismatch());
    };
    // The root is the first closure function. Its retained Contract
    // ordinals become plan indices by adding the sole preceding Entry.
    let site = |block, statement, role| {
        let mut sites = retained.sites().iter().filter(|site| {
            site.function == COMPUTE
                && site.block == block
                && site.statement == statement
                && site.role == role
        });
        let found = sites.next().ok_or_else(mismatch)?;
        if sites.next().is_some() {
            return Err(mismatch());
        }
        found.ordinal.checked_add(1).ok_or_else(mismatch)
    };
    let target_role = if original.block(*target).statements().is_empty() {
        Role::Terminator
    } else {
        Role::Statement
    };
    let original_operation = site(source, block.statements().len(), Role::Terminator)?;
    let target_operation = u32::try_from(site(*target, 0, target_role)?).map_err(|_| mismatch())?;
    if operation != original_operation
        || facts.fuel_charge != 1
        || facts.structural_depth != 0
        || facts.continuation != Some(0)
        || !facts.slots.is_empty()
        || facts.responsibility != Responsibility::Generated
    {
        return Err(mismatch());
    }
    let [fuel, reached, complete] = facts.template.as_slice() else {
        return Err(mismatch());
    };
    let operation_u32 = u32::try_from(original_operation).map_err(|_| mismatch())?;
    let expected_successor = ReachRelationship {
        operation: target_operation,
        parent_operation: 0,
        operand_ordinal: u16::MAX,
        parent_operand_arity: 0,
        continuation_operation: 0,
        producer_operation: operation_u32,
        selected_target: Some(*target),
    };
    if !facts
        .template
        .iter()
        .all(|row| no_slot_fields(row) && row.activation == O::ActivationId)
        || fuel.kind != Cut
        || fuel.condition != Always
        || fuel.cut != Some(CutKind::Fuel)
        || fuel.subject != O::Constant(1)
        || fuel.payload0 != O::CurrentFuel
        || fuel.payload1 != O::AttemptedFuel
        || fuel.success_target != Continue(1)
        || fuel.failure_target != Continue(1)
        || fuel.completion.is_some()
        || reached.kind != OpReached
        || reached.condition != Always
        || reached.cut.is_some()
        || reached.subject != O::WorkId
        || !matches!(&reached.payload0, O::Pack32_16_16(parent, ordinal, arity)
            if parent.as_ref() == &O::ParentWorkId
                && ordinal.as_ref() == &O::Constant(u64::from(u16::MAX))
                && arity.as_ref() == &O::Constant(0))
        || !packing_is(
            &reached.payload1,
            &O::ContinuationOperation,
            &O::ProducerOperation,
        )
        || reached.success_target != Continue(2)
        || reached.failure_target != LimitUnwind
        || reached.completion.is_some()
        || complete.kind != OpComplete
        || complete.condition != OnSuccess
        || complete.cut.is_some()
        || complete.subject != O::WorkId
        || !packing_is(
            &complete.payload0,
            &O::Constant(2),
            &O::Constant(u64::from(u32::MAX)),
        )
        || !packing_is(
            &complete.payload1,
            &O::NextWorkId,
            &O::Constant(u64::from(target_operation)),
        )
        || complete.success_target != Return
        || complete.failure_target != Return
        || complete.completion
            != Some(Completion {
                disposition: CompletionDisposition::Control,
                result_slot: None,
                target: CompletionTarget::Fresh {
                    relationship: expected_successor,
                },
            })
    {
        return Err(mismatch());
    }

    // At a root-body Goto no nested activation is open. FA3 gives the
    // root-entry work as the only ancestor. A failed fuel cut does not
    // select fresh successor work and emits no Goto completion.
    let [stop, leave, terminal] = suffix.steps.as_slice() else {
        return Err(mismatch());
    };
    if suffix.operation != original_operation
        || suffix.cut != CutKind::Fuel
        || suffix.cut_template_index != 0
        || suffix.storage_ordinal.is_some()
        || suffix.primary != 4
        || !suffix.steps.iter().all(|row| {
            no_slot_fields(row)
                && row.condition == OnFailure
                && row.failure_target == LimitUnwind
                && row.completion.is_none()
        })
        || stop.kind != LimitStop
        || stop.cut != Some(CutKind::Fuel)
        || stop.activation != O::ActivationId
        || stop.subject != O::Constant(1)
        || stop.payload0 != O::CurrentFuel
        || stop.payload1 != O::AttemptedFuel
        || stop.success_target != Continue(1)
        || leave.kind != ActivationLeave
        || leave.cut.is_some()
        || leave.activation != O::Constant(0)
        || leave.subject != O::ActivationId
        || !packing_is(
            &leave.payload0,
            &O::Constant(u64::from(operation_u32)),
            &O::Constant(0),
        )
        || !packing_is(
            &leave.payload1,
            &O::Constant(u64::from(u32::MAX)),
            &O::Constant(3),
        )
        || leave.success_target != Continue(2)
        || terminal.kind != Terminal
        || terminal.cut.is_some()
        || terminal.activation != O::ActivationId
        || terminal.subject != O::Constant(4)
        || terminal.payload0 != O::CurrentFuel
        || terminal.payload1 != O::StorageHighWater
        || terminal.success_target != LimitUnwind
    {
        return Err(mismatch());
    }
    Ok(())
}

pub(in crate::execution::native) fn populate_compute_gotos(
    plan: &mut NativePlanV1<'_>,
    retained: &Contract<'_>,
) -> Result<(), ExecutionError> {
    use crate::execution::native::validate;
    validate::structural_approval(plan, retained, COMPUTE)?;
    validate::relationships(plan)?;
    validate::edges(plan)?;
    let entry = entry_operation(plan, COMPUTE)?;
    let mut proposals = Vec::new();
    proposals.try_reserve_exact(4).map_err(|_| mismatch())?;
    for (index, operation) in plan.operations.iter().enumerate() {
        if operation.function != COMPUTE || operation.role != PlanRole::Terminator {
            continue;
        }
        let function = plan.executable.function(COMPUTE)?;
        if !matches!(
            function.block(operation.block).terminator(),
            Terminator::Goto { .. }
        ) {
            continue;
        }
        if proposals.len() == 4
            || operation.facts.is_some()
            || plan
                .limit_suffixes
                .iter()
                .any(|suffix| suffix.operation == index)
        {
            return Err(mismatch());
        }
        let edge = goto_edge(plan, COMPUTE, operation.block)?;
        let next = block_first(plan, COMPUTE, edge.target)?;
        let relation = contained_relationship(plan, entry, index, next, Some(edge.target))?;
        let facts = normal_facts(entry, relation);
        let suffix = fuel_suffix(index, entry);
        check_original(retained, index, operation.block, &facts, &suffix)?;
        proposals.push((index, facts, suffix));
    }
    if proposals.len() != 4 {
        return Err(mismatch());
    }
    plan.limit_suffixes
        .try_reserve_exact(proposals.len())
        .map_err(|_| mismatch())?;
    for (index, facts, suffix) in proposals {
        plan.operations[index].facts = Some(facts);
        plan.limit_suffixes.push(suffix);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::execution::native::{admit, compute_plan, fixture::Fixture, plan};

    const GOTOS: [(usize, usize, u32); 4] = [(3, 4, 1), (19, 25, 2), (24, 25, 62), (29, 4, 64)];

    #[test]
    fn compute_evidence_slice_gotos_bind_original_successors_and_failed_fuel() {
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("compute").unwrap();
        let retained = admit::admit(&fixture, root).unwrap();
        let mut candidate = plan::lower(&fixture, &retained).unwrap();
        let occurrences = compute_plan::occurrence_proposal(&candidate).unwrap();
        let geometry = compute_plan::nominal_complete_geometry(&candidate).unwrap();
        populate_compute_gotos(&mut candidate, &retained).unwrap();
        assert_eq!(candidate.limit_suffixes.len(), GOTOS.len());
        for (suffix, (operation, next, visits)) in candidate.limit_suffixes.iter().zip(GOTOS) {
            assert_eq!(
                (suffix.operation, occurrences.by_operation[operation]),
                (operation, visits)
            );
            assert!(!geometry.rows().iter().any(|cut| cut.operation == operation));
            let facts = candidate.operations[operation].facts.as_ref().unwrap();
            let successor = facts.template[2].completion.unwrap();
            assert!(
                matches!(successor.target, CompletionTarget::Fresh { relationship }
                if relationship.operation as usize == next)
            );
            let block = candidate.operations[operation].block;
            check_original(&retained, operation, block, facts, suffix).unwrap();

            let reject = |facts: &OperationFacts, suffix: &LimitSuffix| {
                assert_eq!(
                    check_original(&retained, operation, block, facts, suffix),
                    Err(mismatch())
                );
            };
            let mut wrong = facts.clone();
            wrong.template[2].payload1 = pack32(
                EventOperand::ParentWorkId,
                EventOperand::Constant(next as u64),
            );
            reject(&wrong, suffix);
            let mut wrong = facts.clone();
            wrong.template[2].payload1 = pack32(
                EventOperand::NextWorkId,
                EventOperand::Constant(operation as u64),
            );
            reject(&wrong, suffix);
            let mut wrong = facts.clone();
            wrong.template.remove(2);
            reject(&wrong, suffix);
            let mut wrong = suffix.clone();
            wrong.steps[1].payload0 = pack32(
                EventOperand::Constant(operation as u64),
                EventOperand::Constant(u64::from(u32::MAX)),
            );
            reject(facts, &wrong);
            let mut wrong = suffix.clone();
            wrong.steps.insert(1, facts.template[2].clone());
            reject(facts, &wrong);
        }
    }

    #[test]
    fn compute_evidence_slice_ordinary_goto_fuel_neighbors() {
        use super::super::{lower_accounted_with, CandidateFault};
        use crate::execution::{
            machine::conformance::{
                n1::{ObservedCutKind, ObservedTaskKind, SyntheticCaptureGuard},
                Session,
            },
            native::{
                accounted_machine_next::NextGate,
                carrier::NonceIssuer,
                fixture::Request,
                fixture_test::{Boundary, FixtureApproval},
                interpreter_capture_fit,
            },
            ErrorKind, ExecutionLimits,
        };

        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let request = Request::new(fixture, COMPUTE).unwrap();
        let attempt = request.begin_attempt(5_000_000, 20_000_000).unwrap();
        {
            let admitted = admit::admit_accounted(&attempt).unwrap();
            let retained = admitted.contract();
            let nominal = FixtureApproval::case_rows("compute")
                .unwrap()
                .into_iter()
                .find(|row| {
                    row.boundary == Boundary::Semantic
                        && row.dimension == "fuel"
                        && row.controls.fuel == 1_675
                })
                .unwrap();
            let fit = interpreter_capture_fit::advice(&admitted, nominal).unwrap();
            let comparison = fit.comparison();
            let issuer = NonceIssuer::new(GOTOS.len() * 2).unwrap();
            let mut floors = [None; GOTOS.len()];
            lower_accounted_with(&admitted, |stage| {
                if let CandidateFault::CheckedComputeCuts(rows) = stage {
                    for (index, (operation, _, _)) in GOTOS.into_iter().enumerate() {
                        let first = rows
                            .iter()
                            .find(|row| row.operation as usize == operation)
                            .unwrap();
                        assert_eq!(first.kind, NextGate::Fuel);
                        assert_eq!(first.prospective, first.before + 1);
                        floors[index] = Some(first.before);
                    }
                }
            })
            .unwrap();

            let original = retained.executable.function(COMPUTE).unwrap();
            for (index, (operation, next, _)) in GOTOS.into_iter().enumerate() {
                let source = retained.sites()[operation - 1];
                let successor = retained.sites()[next - 1];
                assert_eq!(
                    original.block(source.block).terminator(),
                    &Terminator::Goto {
                        target: successor.block
                    }
                );
                let fuel_floor = floors[index].unwrap();
                let mut denied_storage = None;
                for passed in [false, true] {
                    let steps = fuel_floor + u64::from(passed);
                    let limits = ExecutionLimits {
                        steps,
                        working_storage: usize::try_from(nominal.controls.logical_storage).unwrap(),
                        call_depth: 2,
                        expression_depth: 2,
                        ..ExecutionLimits::default()
                    };
                    let issued = issuer.issue_synthetic().unwrap();
                    let nonce = issued.value();
                    let guard =
                        SyntheticCaptureGuard::arm_synthetic(issued, comparison.work).unwrap();
                    let mut session = Session::new(retained, limits, fit.observation()).unwrap();
                    assert_eq!(
                        session.advance().unwrap_err().kind,
                        ErrorKind::ConfiguredLimit("steps")
                    );
                    let bound = guard
                        .validate(&session, retained, nonce, comparison)
                        .unwrap();
                    let (work, storage) = bound.resources();
                    let work = comparison.work.checked_sub(work).unwrap();
                    let storage = comparison.storage.checked_sub(storage).unwrap();
                    let tasks = bound
                        .project_tasks(fit.maximum_tasks(), work, storage)
                        .unwrap();
                    let (task_work, task_storage) = tasks.resources();
                    let terminal = bound
                        .project_terminal(
                            fit.maximum_cuts(),
                            work.checked_sub(task_work).unwrap(),
                            storage.checked_sub(task_storage).unwrap(),
                        )
                        .unwrap();
                    let failed = terminal.failed_cut.unwrap();
                    assert_eq!(terminal.primary_tag, 4);
                    assert_eq!(failed.kind, ObservedCutKind::Fuel);
                    assert_eq!(failed.fuel_observed, steps);
                    assert_eq!(
                        (failed.frame_count, failed.value_count, failed.task_count),
                        (1, 0, 0)
                    );
                    assert_eq!(
                        (
                            terminal.final_cut.frame_count,
                            terminal.final_cut.value_count,
                            terminal.final_cut.task_count
                        ),
                        (1, 0, 0)
                    );
                    assert_eq!(terminal.final_cut.actual_storage, failed.actual_storage);
                    let frame = terminal.final_frame.unwrap();
                    let expected = if passed { successor } else { source };
                    let stopped = tasks.rows().last().unwrap();
                    assert_eq!(
                        (frame.function, frame.block, frame.statement),
                        (COMPUTE, expected.block, expected.statement)
                    );
                    assert_eq!(
                        (stopped.function, stopped.block, stopped.statement),
                        (COMPUTE, expected.block, expected.statement)
                    );
                    assert_eq!(stopped.kind, ObservedTaskKind::Drive);
                    assert!(stopped.record_index < failed.record_index);
                    if passed {
                        assert_eq!(denied_storage, Some(failed.actual_storage));
                        let successful = tasks.rows()[tasks.rows().len() - 2];
                        assert_eq!(
                            (successful.function, successful.block, successful.statement),
                            (COMPUTE, source.block, source.statement)
                        );
                        assert_eq!(successful.kind, ObservedTaskKind::Drive);
                        assert_eq!(successful.frame, stopped.frame);
                        assert_eq!(
                            stopped.enqueued_by_task_record,
                            Some(successful.record_index)
                        );
                        assert!(successful.record_index < stopped.enqueued_record);
                        assert!(stopped.enqueued_record < stopped.record_index);
                    } else {
                        denied_storage = Some(failed.actual_storage);
                    }
                    eprintln!("ordinary Goto {operation}: fuel {steps}, stop at bb{}:{}, retained storage {}",
                        frame.block.0, frame.statement, failed.actual_storage);
                }
            }
        }
        attempt.finish_closed().unwrap();
    }
}
