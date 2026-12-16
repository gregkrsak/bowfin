//! Source-bound control facts for the four original compute Gotos.
//!
//! A Drive has freed one task cell when it reaches a Goto. The successor
//! Drive uses that cell, so Goto contributes a fuel cut but no queue-growth
//! cut, suspension, or separate branch event. Dynamic work identities and
//! the actual first failed cut still require invocation-local evidence.

use super::{
    finish_template, template_base, Completion, CompletionDisposition, CompletionTarget, CutKind,
    EdgeKind, EventCondition, EventKind, EventOperand, ExitTarget, LimitSuffix, NativePlanV1,
    OperationFacts, PlanRole, ReachRelationship, Responsibility, TemplateAssembly, TemplateStep,
    NO_OPERAND, NO_OPERATION,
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

fn normal_facts(
    entry: usize,
    next: ReachRelationship,
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<OperationFacts, ExecutionError> {
    use EventCondition::{Always, OnSuccess};
    use EventKind::{Cut, OpComplete, OpReached};
    use EventOperand as O;

    let mut template = assembly.rows(3)?;
    assembly.work(1)?;
    let mut fuel = template_base(
        Cut,
        Always,
        O::Constant(1),
        O::CurrentFuel,
        O::AttemptedFuel,
    );
    fuel.cut = Some(CutKind::Fuel);
    template.push(fuel);
    assembly.work(1)?;
    let reached = template_base(
        OpReached,
        Always,
        O::WorkId,
        assembly.triple(
            O::ParentWorkId,
            O::Constant(u64::from(NO_OPERAND)),
            O::Constant(0),
        )?,
        assembly.pair(O::ContinuationOperation, O::ProducerOperation)?,
    );
    template.push(reached);
    assembly.work(1)?;
    let mut complete = template_base(
        OpComplete,
        OnSuccess,
        O::WorkId,
        assembly.pair(O::Constant(2), O::Constant(u64::from(NO_OPERATION)))?,
        assembly.pair(O::NextWorkId, O::Constant(u64::from(next.operation)))?,
    );
    complete.completion = Some(Completion {
        disposition: CompletionDisposition::Control,
        result_slot: None,
        target: CompletionTarget::Fresh { relationship: next },
    });
    template.push(complete);
    assembly.work(template.len() + 1)?;
    finish_template(&mut template);
    assembly.work(1)?;
    Ok(OperationFacts {
        fuel_charge: 1,
        structural_depth: 0,
        continuation: Some(entry),
        slots: Vec::new(),
        template,
        responsibility: Responsibility::Generated,
    })
}

fn fuel_suffix(
    operation: usize,
    entry: usize,
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<LimitSuffix, ExecutionError> {
    use EventCondition::OnFailure;
    use EventKind::{ActivationLeave, LimitStop, Terminal};
    use EventOperand as O;

    let mut steps = assembly.rows(3)?;
    assembly.work(1)?;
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
    steps.push(stop);
    assembly.work(1)?;
    let mut leave = template_base(
        ActivationLeave,
        OnFailure,
        O::ActivationId,
        assembly.pair(O::Constant(operation as u64), O::Constant(entry as u64))?,
        assembly.pair(O::Constant(u64::from(NO_OPERATION)), O::Constant(3))?,
    );
    leave.activation = O::Constant(0);
    leave.success_target = ExitTarget::Continue(2);
    leave.failure_target = ExitTarget::LimitUnwind;
    steps.push(leave);
    assembly.work(1)?;
    let mut terminal = template_base(
        Terminal,
        OnFailure,
        O::Constant(4),
        O::CurrentFuel,
        O::StorageHighWater,
    );
    terminal.success_target = ExitTarget::LimitUnwind;
    terminal.failure_target = ExitTarget::LimitUnwind;
    steps.push(terminal);
    assembly.work(1)?;
    Ok(LimitSuffix {
        operation,
        cut: CutKind::Fuel,
        cut_template_index: 0,
        storage_ordinal: None,
        primary: 4,
        steps,
    })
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
    assembly: &TemplateAssembly<'_, '_, '_>,
) -> Result<(), ExecutionError> {
    use EventCondition::{Always, OnFailure, OnSuccess};
    use EventKind::{ActivationLeave, Cut, LimitStop, OpComplete, OpReached, Terminal};
    use EventOperand as O;
    use ExitTarget::{Continue, LimitUnwind, Return};

    assembly.work(1)?;
    if retained.entry() != COMPUTE || retained.functions().first() != Some(&COMPUTE) {
        return Err(mismatch());
    }
    let original = assembly.source_function(retained.executable, COMPUTE)?;
    let original_block = |requested| {
        for (id, block) in original.blocks() {
            assembly.work(1)?;
            if id == requested {
                return Ok(block);
            }
        }
        Err(mismatch())
    };
    let block = original_block(source)?;
    assembly.work(1)?;
    let Terminator::Goto { target } = block.terminator() else {
        return Err(mismatch());
    };
    // The root is the first closure function. Its retained Contract
    // ordinals become plan indices by adding the sole preceding Entry.
    let site = |block, statement, role| {
        let mut found = None;
        for site in retained.sites() {
            assembly.work(1)?;
            if site.function == COMPUTE
                && site.block == block
                && site.statement == statement
                && site.role == role
                && found.replace(site.ordinal).is_some()
            {
                return Err(mismatch());
            }
        }
        found
            .ok_or_else(mismatch)?
            .checked_add(1)
            .ok_or_else(mismatch)
    };
    let target_block = original_block(*target)?;
    assembly.work(1)?;
    let target_role = if target_block.statements().is_empty() {
        Role::Terminator
    } else {
        Role::Statement
    };
    let original_operation = site(source, block.statements().len(), Role::Terminator)?;
    let target_operation = u32::try_from(site(*target, 0, target_role)?).map_err(|_| mismatch())?;
    assembly.work(1)?;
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
    for row in &facts.template {
        assembly.work(1)?;
        if !no_slot_fields(row) || row.activation != O::ActivationId {
            return Err(mismatch());
        }
    }
    assembly.work(3)?;
    if fuel.kind != Cut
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
    for row in &suffix.steps {
        assembly.work(1)?;
        if !no_slot_fields(row)
            || row.condition != OnFailure
            || row.failure_target != LimitUnwind
            || row.completion.is_some()
        {
            return Err(mismatch());
        }
    }
    assembly.work(4)?;
    if suffix.operation != original_operation
        || suffix.cut != CutKind::Fuel
        || suffix.cut_template_index != 0
        || suffix.storage_ordinal.is_some()
        || suffix.primary != 4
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
    let (gotos, suffixes) = construct(plan, retained, &mut TemplateAssembly::Retained)?;
    if gotos.iter().any(|(operation, _)| {
        plan.operations[*operation].facts.is_some()
            || plan
                .limit_suffixes
                .iter()
                .any(|suffix| suffix.operation == *operation)
    }) {
        return Err(mismatch());
    }
    plan.limit_suffixes
        .try_reserve_exact(suffixes.len())
        .map_err(|_| mismatch())?;
    for (operation, facts) in gotos {
        plan.operations[operation].facts = Some(facts);
    }
    plan.limit_suffixes.extend(suffixes);
    Ok(())
}

type GotoFacts = [(usize, OperationFacts); 4];

/// Construct from the already checked candidate CFG, and re-derive each
/// relationship and terminal suffix's operands using the retained Contract.
/// The only outer heap allocation is the exact suffix vector.
pub(super) fn construct(
    plan: &NativePlanV1<'_>,
    retained: &Contract<'_>,
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<(GotoFacts, Vec<LimitSuffix>), ExecutionError> {
    const ENTRY: usize = 0;
    let mut gotos = [None, None, None, None];
    let mut suffixes = assembly.rows(gotos.len())?;
    for (index, operation) in plan.operations.iter().enumerate() {
        assembly.work(1)?;
        if operation.function != COMPUTE || operation.role != PlanRole::Terminator {
            continue;
        }
        let mut edge = None;
        for candidate in &plan.edges {
            assembly.work(1)?;
            if candidate.function == COMPUTE
                && candidate.source == operation.block
                && candidate.kind == EdgeKind::Goto
                && edge.replace(candidate).is_some()
            {
                return Err(mismatch());
            }
        }
        let Some(edge) = edge else { continue };
        let cell = gotos.get_mut(suffixes.len()).ok_or_else(mismatch)?;
        let producer = u32::try_from(index).map_err(|_| mismatch())?;
        let mut relationship = None;
        for candidate in &plan.relationships {
            assembly.work(1)?;
            if candidate.parent_operation == ENTRY as u32
                && candidate.producer_operation == producer
                && candidate.selected_target == Some(edge.target)
                && relationship.replace(*candidate).is_some()
            {
                return Err(mismatch());
            }
        }
        let facts = normal_facts(ENTRY, relationship.ok_or_else(mismatch)?, assembly)?;
        let suffix = fuel_suffix(index, ENTRY, assembly)?;
        check_original(retained, index, operation.block, &facts, &suffix, assembly)?;
        assembly.work(2)?;
        *cell = Some((index, facts));
        suffixes.push(suffix);
    }
    assembly.work(1)?;
    let [Some(a), Some(b), Some(c), Some(d)] = gotos else {
        return Err(mismatch());
    };
    Ok(([a, b, c, d], suffixes))
}

pub(super) fn check_accounted_cuts(
    plan: &NativePlanV1<'_>,
    retained: &Contract<'_>,
    facts: &GotoFacts,
    cuts_after_entry: &[super::super::accounted_compute_cut_ledger::ComputeCut],
    assembly: &TemplateAssembly<'_, '_, '_>,
) -> Result<(), ExecutionError> {
    use super::super::{accounted_compute_cut_ledger::CutSite, accounted_machine_next::NextGate};
    use crate::mir::Origin;

    let mut seen = [false; 4];
    let unit = retained.schema().fuel_unit();
    for cut in cuts_after_entry {
        assembly.work(1)?;
        if cut.operation == 0 {
            return Err(mismatch());
        }
        for (index, (operation, _)) in facts.iter().enumerate() {
            assembly.work(1)?;
            if cut.operation as usize != *operation {
                continue;
            }
            assembly.work(1)?;
            let operation = &plan.operations[*operation];
            if cut.kind != NextGate::Fuel
                || cut.site != CutSite::Charge
                || cut.before.checked_add(unit) != Some(cut.prospective)
                || cut.origin
                    != (Origin {
                        kind: operation.origin_kind,
                        span: operation.origin,
                    })
                || cut.expression.is_some()
            {
                return Err(mismatch());
            }
            seen[index] = true;
            break;
        }
    }
    assembly.work(seen.len())?;
    if seen != [true; 4] {
        return Err(mismatch());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::pack32;
    use super::*;
    use crate::execution::native::{admit, compute_plan, fixture::Fixture, plan};

    const GOTOS: [(usize, usize, u32); 4] = [(3, 4, 1), (19, 25, 2), (24, 25, 62), (29, 4, 64)];

    #[test]
    fn compute_construction_bad_goto_successor_releases_partial_templates() {
        use crate::{
            execution::native::{
                accounted_compute_cut_ledger::{ComputeCut, CutSite},
                accounted_machine_next::NextGate,
                fixture::Request,
            },
            mir::{Origin, OriginKind},
        };
        use std::mem::size_of;

        // Prepare a retained source and a deliberately corrupt test input
        // before the attempt. The integrated positive runs on actual checked
        // cuts and a structural candidate built by the attempt itself.
        let request =
            Request::new(Fixture::prepare(Fixture::frozen_bytes()).unwrap(), COMPUTE).unwrap();
        let original = admit::admit(request.fixture(), COMPUTE).unwrap();
        let mut candidate = plan::lower(request.fixture(), &original).unwrap();
        let (operation, successor, _) = GOTOS[0];
        let relation = candidate
            .relationships
            .iter_mut()
            .find(|relationship| {
                relationship.producer_operation == operation as u32
                    && relationship.operation == successor as u32
            })
            .unwrap();
        relation.operation += 1;

        let span = original.executable.program.function(COMPUTE).span();
        let [frame, task, ..] = original.schedule().machine;
        let frame = frame as u64;
        let task = task as u64;
        let cuts = [
            (
                NextGate::Fuel,
                CutSite::Charge,
                0,
                original.schema().fuel_unit(),
            ),
            (NextGate::CallDepth, CutSite::Depth, 0, 1),
            (NextGate::Storage, CutSite::Frame, 0, frame),
            (NextGate::Storage, CutSite::Queue, frame, frame + task),
        ]
        .map(|(kind, site, before, prospective)| ComputeCut {
            operation: 0,
            occurrence: 0,
            kind,
            site,
            before,
            prospective,
            origin: Origin {
                kind: OriginKind::FunctionBoundary,
                span,
            },
            expression: None,
        });

        const WORK: usize = 5_000_000;
        const STORAGE: usize = 20_000_000;
        let attempt = request.begin_attempt(WORK, STORAGE).unwrap();
        let owner = &attempt;
        // SAFETY: candidate is re-bound as a local, so every accounted
        // allocation within its scope dies before the closure returns.
        let result = unsafe {
            attempt.with_temporary_scope(move |cleanup| {
                let mut candidate = candidate;
                let error = plan::populate_compute_control_accounted(
                    &mut candidate,
                    &original,
                    owner,
                    cleanup,
                    &cuts,
                )
                .unwrap_err();
                assert!(candidate.operations.iter().all(|op| op.facts.is_none()));
                assert!(candidate.limit_suffixes.is_empty());
                Err(error)
            })
        };
        assert_eq!(result, Err(mismatch()));
        // Entry (7 rows, 14 boxes), first Goto (6 rows, 13 boxes), and the
        // tentative shared suffix vector (four positions). None survives.
        let peak = 13 * size_of::<TemplateStep>()
            + 27 * size_of::<EventOperand>()
            + 4 * size_of::<LimitSuffix>();
        assert_eq!(request.attempt_storage_snapshot(), (0, peak, STORAGE, 31));
        let remaining = attempt.remaining();
        assert_eq!(attempt.work(0), Err(mismatch()));
        assert_eq!(attempt.remaining(), remaining);
        assert_eq!(attempt.finish_closed(), Err(mismatch()));
    }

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
            check_original(
                &retained,
                operation,
                block,
                facts,
                suffix,
                &TemplateAssembly::Retained,
            )
            .unwrap();

            let reject = |facts: &OperationFacts, suffix: &LimitSuffix| {
                assert_eq!(
                    check_original(
                        &retained,
                        operation,
                        block,
                        facts,
                        suffix,
                        &TemplateAssembly::Retained
                    ),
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
