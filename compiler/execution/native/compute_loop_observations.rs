//! Configured stops in actual ordinary compute Sessions. The source/ledger
//! locates a cut to test, while the independently bound capture proves that
//! the configured run reaches it and preserves the live predecessors.

use super::*;
use crate::execution::{
    machine::conformance::n1::{ObservedFinalFrame, ObservedFinalSlot},
    native::{compute_plan, plan},
};

#[derive(Clone, Copy)]
struct Stop<'a> {
    name: &'static str,
    semantic_index: usize,
    cut: ComputeCut,
    frame: ObservedFinalFrame,
    tasks: usize,
    values: usize,
    operand: Option<ObservedOperand>,
    slots: &'a [ObservedFinalSlot],
}

fn verify_stop(
    stop: Stop<'_>,
    terminal: &ObservedTerminal<'_, '_, '_, '_>,
    failure: (usize, u32),
    failed: ObservedCut,
    slots: &[ObservedFinalSlot],
    fuel_limit: u64,
) -> Result<(), ExecutionError> {
    let final_cut = terminal.final_cut;
    let (kind, tag) = match stop.cut.kind {
        NextGate::Fuel => (ObservedCutKind::Fuel, 4),
        NextGate::Storage => (
            ObservedCutKind::Storage(
                usize::try_from(
                    stop.cut
                        .prospective
                        .checked_sub(stop.cut.before)
                        .ok_or_else(mismatch)?,
                )
                .map_err(|_| mismatch())?,
            ),
            7,
        ),
        _ => return Err(mismatch()),
    };
    if terminal.primary_tag != tag
        || failure != (failed.record_index, tag)
        || failed.kind != kind
        || failed.fuel_observed != fuel_limit
        || failed.fuel_observed != final_cut.fuel_observed
        || failed.actual_storage != final_cut.actual_storage
        || !final_cut.terminal
        || terminal.final_frame != Some(stop.frame)
        || final_cut.frame_count
            != if stop.frame.parent_frame.is_some() {
                2
            } else {
                1
            }
        || (final_cut.task_count, final_cut.value_count) != (stop.tasks, stop.values)
        || slots != stop.slots
    {
        return Err(mismatch());
    }
    Ok(())
}

pub(super) fn check(
    original: &Original<'_, '_, '_>,
    expected: &[ComputeCut],
    nominal: Case,
) -> Result<(), ExecutionError> {
    let retained = original.admitted.contract();
    let plan = plan::lower(original.admitted.attempt().fixture(), retained)?;
    let shape = compute_plan::structure(&plan).map_err(|_| mismatch())?;
    let iterations = compute_plan::nominal_control_path(&plan).map_err(|_| mismatch())?;
    let [.., prior, last] = iterations.as_slice() else {
        return Err(mismatch());
    };
    let first = iterations.first().ok_or_else(mismatch)?;
    let count = iterations.len();
    let source = |op: usize| plan.operations.get(op).ok_or_else(mismatch);
    let step = source(shape.step_entry)?;
    let next = source(shape.next_let)?;
    let [Statement::Let { local, .. }] = original.body(ROOT, next.block)?.statements() else {
        return Err(mismatch());
    };
    let root_return = source(shape.root_return)?;
    let [exit_operand] = root_return.children.as_slice() else {
        return Err(mismatch());
    };
    let Some(TypedExpr {
        ty: ExprType::Record(record),
        ..
    }) = &source(*exit_operand)?.expression
    else {
        return Err(mismatch());
    };
    let Some(TypedExpr {
        ty: ExprType::Range(word),
        ..
    }) = &source(shape.step_call)?.expression
    else {
        return Err(mismatch());
    };
    let step_subtract = source(shape.step_subtract)?;
    let [step_parameter, step_raw] = step_subtract.children.as_slice() else {
        return Err(mismatch());
    };
    let Some(TypedExpr {
        kind: ExprKind::Parameter(parameter),
        ..
    }) = &source(*step_parameter)?.expression
    else {
        return Err(mismatch());
    };
    let decrement = shape
        .field_assignments
        .iter()
        .find_map(|&assignment| {
            let statement = source(assignment).ok()?;
            let [rhs] = statement.children.as_slice() else {
                return None;
            };
            let [left, right] = source(*rhs).ok()?.children.as_slice() else {
                return None;
            };
            let TypedExpr {
                ty: ExprType::Range(steps),
                kind: ExprKind::CopyFieldRead { .. },
                ..
            } = source(*left).ok()?.expression.as_ref()?
            else {
                return None;
            };
            Some((statement, *right, *steps))
        })
        .ok_or_else(mismatch)?;
    let frame = |block, statement| ObservedFinalFrame {
        raw_frame: 0,
        function: ROOT,
        block,
        statement,
        parent_frame: None,
    };
    let state_place = retained_place(original)?;
    let state = |x, left| ObservedFinalSlot {
        frame: 0,
        place: state_place,
        state: 1,
        value: FinalSlotValue::State(*record, x, left),
    };
    let next_slot = |value: Option<i64>| ObservedFinalSlot {
        frame: 0,
        place: Place::Local(*local),
        state: u8::from(value.is_some()),
        value: value.map_or(FinalSlotValue::None, |next| {
            FinalSlotValue::Range(*word, next)
        }),
    };
    let before = state(last.before_x, last.before_left);
    let late_let = [before, next_slot(Some(prior.next))];
    let late_call = [before, next_slot(None)];
    let step_frame = u64::try_from(count)
        .map_err(|_| mismatch())?
        .checked_add(1)
        .ok_or_else(mismatch)?;
    let late_raw = [
        before,
        next_slot(None),
        ObservedFinalSlot {
            frame: step_frame,
            place: Place::Parameter(*parameter),
            state: 1,
            value: FinalSlotValue::Range(*word, last.before_x),
        },
    ];
    let exit = [
        state(last.after_x, last.after_left),
        next_slot(Some(last.next)),
    ];
    let joined = [
        state(last.after_x, last.before_left),
        next_slot(Some(last.next)),
    ];
    let first_entry = [state(first.before_x, first.before_left), next_slot(None)];
    let basic = |name,
                 operation,
                 visit,
                 kind,
                 site,
                 frame,
                 tasks,
                 values,
                 slots|
     -> Result<_, ExecutionError> {
        original.work(expected.len())?;
        let operation = u32::try_from(operation).map_err(|_| mismatch())?;
        let (semantic_index, &cut) = expected
            .iter()
            .enumerate()
            .filter(|(_, cut)| (cut.operation, cut.kind, cut.site) == (operation, kind, site))
            .nth(visit)
            .ok_or_else(mismatch)?;
        Ok(Stop {
            name,
            semantic_index,
            cut,
            frame,
            tasks,
            values,
            operand: None,
            slots,
        })
    };
    let fuel = |name, operation, visit, frame, tasks, values, slots| {
        basic(
            name,
            operation,
            visit,
            NextGate::Fuel,
            CutSite::Charge,
            frame,
            tasks,
            values,
            slots,
        )
    };
    let stops = [
        fuel(
            "last recurrent Let charge",
            shape.next_let,
            count - 1,
            frame(next.block, 0),
            0,
            0,
            &late_let,
        )?,
        fuel(
            "last recurrent Call charge",
            shape.step_call,
            count - 1,
            frame(next.block, 1),
            2,
            0,
            &late_call,
        )?,
        Stop {
            operand: Some(ObservedOperand::Range(*word, last.before_x)),
            ..fuel(
                "last step raw operand charge",
                *step_raw,
                count - 1,
                ObservedFinalFrame {
                    raw_frame: step_frame,
                    function: step.function,
                    block: step.block,
                    statement: 0,
                    parent_frame: Some(0),
                },
                4,
                1,
                late_raw.as_slice(),
            )?
        },
        Stop {
            operand: Some(ObservedOperand::Range(decrement.2, last.before_left)),
            ..fuel(
                "last joined raw operand charge",
                decrement.1,
                count - 1,
                frame(decrement.0.block, 1),
                3,
                1,
                &joined,
            )?
        },
        fuel(
            "exit Return charge",
            shape.root_return,
            0,
            frame(root_return.block, 0),
            0,
            0,
            &exit,
        )?,
        fuel(
            "exit Return operand charge",
            *exit_operand,
            0,
            frame(root_return.block, 0),
            1,
            0,
            &exit,
        )?,
        Stop {
            operand: Some(ObservedOperand::Range(*word, first.before_x)),
            ..basic(
                "first step entry frame reserve",
                shape.step_entry,
                0,
                NextGate::Storage,
                CutSite::Frame,
                frame(next.block, 1),
                2,
                1,
                &first_entry,
            )?
        },
    ];
    let fit = interpreter_capture_fit::advice(original.admitted, nominal)?;
    let compare = fit.comparison();
    let issuer = NonceIssuer::new(stops.len()).map_err(|_| mismatch())?;
    let ledger = Ledger::Compute(expected);
    for stop in stops {
        let is_fuel = stop.cut.kind == NextGate::Fuel;
        let fuel = if is_fuel {
            stop.cut.before
        } else {
            u64::from(stop.cut.occurrence)
                .checked_add(retained.schema().fuel_unit())
                .ok_or_else(mismatch)?
        };
        let limits = ExecutionLimits {
            steps: if is_fuel { fuel } else { nominal.controls.fuel },
            working_storage: usize::try_from(if is_fuel {
                nominal.controls.logical_storage
            } else {
                stop.cut.prospective.checked_sub(1).ok_or_else(mismatch)?
            })
            .map_err(|_| mismatch())?,
            call_depth: usize::try_from(nominal.controls.call_depth).map_err(|_| mismatch())?,
            expression_depth: usize::try_from(nominal.controls.expression_depth)
                .map_err(|_| mismatch())?,
            ..ExecutionLimits::default()
        };
        let issued = issuer.issue_synthetic().map_err(|_| mismatch())?;
        let nonce = issued.value();
        let guard =
            SyntheticCaptureGuard::arm_synthetic(issued, compare.work).map_err(|_| mismatch())?;
        let mut session = Session::new(retained, limits, fit.observation())?;
        let _ = session.advance();
        let bound = guard
            .validate(&session, retained, nonce, compare)
            .map_err(|_| mismatch())?;
        let mut budget = ProjectionBudget {
            work: compare.work,
            storage: compare.storage,
        };
        budget.charge(bound.resources())?;
        let cuts = bound
            .project_cuts(fit.maximum_cuts(), budget.work, budget.storage)
            .map_err(|_| mismatch())?;
        budget.charge(cuts.resources())?;
        let tasks = bound
            .project_tasks(fit.maximum_tasks(), budget.work, budget.storage)
            .map_err(|_| mismatch())?;
        budget.charge(tasks.resources())?;
        let publications = bound
            .project_publications(PUBLICATIONS, budget.work, budget.storage)
            .map_err(|_| mismatch())?;
        budget.charge(publications.resources())?;
        let projection = Projection {
            cuts: cuts.rows(),
            tasks: tasks.rows(),
            publications: publications.rows(),
        };
        let mut owners = budget.buffer(tasks.rows().len())?;
        let prefix = reconcile(original, ledger, projection, limits, &mut owners)?;
        let failure = prefix.failure.ok_or_else(mismatch)?;
        if prefix.semantic_cuts.checked_sub(1) != Some(stop.semantic_index) {
            return Err(mismatch());
        }
        let enqueues = bound
            .project_enqueues(fit.maximum_tasks(), budget.work, budget.storage)
            .map_err(|_| mismatch())?;
        budget.charge(enqueues.resources())?;
        budget.charge((0, queue_custody::SCRATCH_BYTES))?;
        queue_custody::validate(
            original,
            cuts.rows(),
            tasks.rows(),
            &owners,
            enqueues.rows(),
            Some(failure.0),
        )?;
        let terminal = bound
            .project_terminal(fit.maximum_cuts(), budget.work, budget.storage)
            .map_err(|_| mismatch())?;
        budget.charge((terminal.work, terminal.storage))?;
        let slots = bound
            .project_final_slots(3, budget.work, budget.storage)
            .map_err(|_| mismatch())?;
        budget.charge(slots.resources())?;
        let actual = terminal.failed_cut.ok_or_else(mismatch)?;
        verify_stop(stop, &terminal, failure, actual, slots.rows(), fuel)?;
        let selected = tasks.rows().last().ok_or_else(mismatch)?;
        if selected.top_operands != [None, stop.operand] || selected.operand_count != stop.values {
            return Err(mismatch());
        }
        if stop.cut.operation == u32::try_from(*exit_operand).map_err(|_| mismatch())? {
            let substituted = ObservedCut {
                kind: ObservedCutKind::Transition,
                ..actual
            };
            assert_eq!(
                verify_stop(stop, &terminal, failure, substituted, slots.rows(), fuel),
                Err(mismatch())
            );
            let mut forged = budget.buffer(cuts.rows().len())?;
            forged.extend_from_slice(cuts.rows());
            forged.last_mut().ok_or_else(mismatch)?.terminal = false;
            let mut forged_owners = budget.buffer(tasks.rows().len())?;
            assert_eq!(
                reconcile(
                    original,
                    ledger,
                    Projection {
                        cuts: &forged,
                        ..projection
                    },
                    limits,
                    &mut forged_owners
                )
                .err(),
                Some(mismatch())
            );
        }
        #[cfg(test)]
        eprintln!("compute original {}: operation {}, fuel {}, storage {}, frame {:?}, {} pending tasks, {} values",
            stop.name, stop.cut.operation, fuel, actual.actual_storage, stop.frame, stop.tasks, stop.values);
    }
    Ok(())
}
