//! Private representation of the original-approved N1 closure.
//!
//! This is a structural plan foundation.  Geometry, event templates and
//! canonical serialization remain separate required pre-entry obligations.
use super::super::*;
use crate::{
    hir::TypedExpr,
    mir::{BasicBlockId, Origin, Statement, Terminator},
};

#[path = "compute_exit_operations.rs"]
pub(super) mod compute_exit_operations;
#[path = "compute_initial_let.rs"]
pub(super) mod compute_initial_let;
#[path = "compute_loop_assignments.rs"]
pub(super) mod compute_loop_assignments;
#[path = "compute_loop_branches.rs"]
pub(super) mod compute_loop_branches;
#[path = "compute_loop_next.rs"]
pub(super) mod compute_loop_next;
#[path = "compute_operation_facts.rs"]
mod compute_operation_facts;
pub(super) use self::compute_operation_facts::populate_compute_gotos;
#[path = "compute_schedule.rs"]
pub(super) mod compute_schedule;
#[path = "compute_seed_operations.rs"]
pub(super) mod compute_seed_operations;
#[path = "compute_step_operations.rs"]
pub(super) mod compute_step_operations;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PlanBlock {
    pub(super) id: BasicBlockId,
    pub(super) origin: Origin,
    pub(super) statements: Vec<Statement>,
    pub(super) terminator: Terminator,
}

#[cfg(test)]
mod accounted_core_tests {
    use super::super::{
        fixture::{Fixture, Request},
        run_accounted_slice,
    };
    use super::*;

    mod first_scalar_commit_controls {
        include!("accounted_machine_scalar_commit_controls.rs");
    }

    mod first_caller_drive_controls {
        include!("accounted_first_caller_drive_controls.rs");
    }

    mod first_true_assignment_controls {
        include!("accounted_first_true_assignment_controls.rs");
    }

    mod first_true_goto_controls {
        include!("accounted_first_true_goto_controls.rs");
    }

    mod first_joined_statement_controls {
        include!("accounted_first_joined_statement_controls.rs");
    }

    mod first_joined_binary_controls {
        include!("accounted_first_joined_binary_controls.rs");
    }

    mod first_joined_left_controls {
        include!("accounted_first_joined_left_controls.rs");
    }

    mod first_joined_right_controls {
        include!("accounted_first_joined_right_controls.rs");
    }

    mod first_joined_subtraction_controls {
        include!("accounted_first_joined_subtraction_controls.rs");
    }

    mod first_joined_commit_controls {
        include!("accounted_first_joined_commit_controls.rs");
    }

    mod through_third_iteration_controls {
        include!("accounted_through_third_iteration_controls.rs");
    }

    mod compute_completion_controls {
        include!("accounted_compute_completion_controls.rs");
    }

    mod fixture_trap_controls {
        include!("accounted_fixture_trap_controls.rs");
    }

    mod fixture_wide_controls {
        include!("accounted_fixture_wide_controls.rs");
    }

    mod fixture_view {
        include!("accounted_fixture_view_controls.rs");
    }

    pub(super) fn check_frozen_nominal_paths() -> Result<(), ExecutionError> {
        fixture_view::check_frozen_nominal_paths()
    }

    #[test]
    fn first_scalar_commit_semantic_corruptions_reject_at_the_commit_boundary() {
        use super::super::accounted_first_scalar_commit::{Boundary as B, FirstScalarCommit};
        use super::super::accounted_machine_callee::CalleeValue;

        type Edit = fn(&mut FirstScalarCommit);
        let cases: &[(&str, usize, Edit)] = &[
            ("wrong source invocation", 1, |s| {
                s.source.invoke.operation ^= 1
            }),
            ("wrong source frame", 1, |s| {
                s.source.returned.frame = s.drive.frame
            }),
            ("wrong source position", 1, |s| s.source.value_position = 1),
            ("wrong local", 2, |s| s.local.local.0 += 1),
            ("wrong Let", 2, |s| s.local.operation ^= 1),
            ("wrong local origin", 2, |s| s.local.origin.span.start ^= 1),
            ("wrong local type", 2, |s| {
                let CalleeValue::Range(mut ty, value) = s.local.value else {
                    unreachable!();
                };
                ty.0 ^= 1;
                s.local.value = CalleeValue::Range(ty, value);
            }),
            ("wrong local occurrence", 2, |s| s.local.occurrence = 2),
            ("wrong local attempt", 2, |s| s.local.attempt_id ^= 1),
            ("wrong continuation", 3, |s| s.drive.operation ^= 1),
            ("wrong cut owner", 4, |s| s.cut_owner = s.source.returned),
            ("wrong cut cost", 5, |s| s.storage[1] += 1),
            ("wrong selected Commit", 6, |s| {
                s.success[0] = Some(B::Select(s.drive))
            }),
            ("consumed before destination validation", 7, |s| {
                s.success[1] = Some(B::TakeValue)
            }),
            ("consumed before publication", 8, |s| {
                s.success[2] = Some(B::TakeValue)
            }),
            ("reserve before publication", 8, |s| {
                s.success[2] = Some(B::ReserveLocal)
            }),
            ("unrelated Drive before reserve", 9, |s| {
                s.success[3] = Some(B::Drive)
            }),
            ("reserve omitted", 9, |s| s.success[3] = None),
            ("reserve delayed until after Copy", 9, |s| {
                s.success[3] = Some(B::Bind(Transfer::Copy, s.source));
            }),
            ("reserve duplicated", 10, |s| {
                s.success[4] = Some(B::ReserveLocal)
            }),
            ("Move in place of Copy", 10, |s| {
                s.success[4] = Some(B::Bind(Transfer::Move, s.source))
            }),
            ("Copy from equal-valued wrong generation", 10, |s| {
                let mut wrong = s.source;
                wrong.occurrence = 2;
                s.success[4] = Some(B::Bind(Transfer::Copy, wrong));
            }),
            ("Copy omitted", 10, |s| s.success[4] = None),
            ("vacancy substituted for Copy", 10, |s| {
                s.success[4] = Some(B::VacateSource(s.source))
            }),
            ("Copy repeated instead of separate vacancy", 11, |s| {
                s.success[5] = Some(B::Bind(Transfer::Copy, s.source));
            }),
            ("vacancy omitted", 11, |s| s.success[5] = None),
            ("vacancy for wrong source", 11, |s| {
                let mut wrong = s.source;
                wrong.invoke.operation ^= 1;
                s.success[5] = Some(B::VacateSource(wrong));
            }),
            ("completion before vacancy", 11, |s| {
                s.success[5] = Some(B::Complete(s.cut_owner))
            }),
            ("wrong completion owner", 12, |s| {
                s.success[6] = Some(B::Complete(s.drive))
            }),
            ("completion omitted", 12, |s| s.success[6] = None),
            ("duplicate destination availability", 12, |s| {
                s.success[6] = Some(B::PublishAvailable)
            }),
            ("repeated source vacancy", 12, |s| {
                s.success[6] = Some(B::VacateSource(s.source))
            }),
            ("Drive before Commit completion", 12, |s| {
                s.success[6] = Some(B::Drive)
            }),
            ("reserve after denial", 16, |s| {
                s.stopped[3] = Some(B::ReserveLocal)
            }),
            ("completion after denial", 17, |s| {
                s.stopped[4] = Some(B::Complete(s.cut_owner))
            }),
            ("Drive after denial", 18, |s| s.stopped[5] = Some(B::Drive)),
        ];
        for (label, comparisons, edit) in cases {
            let retained = request(FunctionId(2));
            let attempt = retained.begin_attempt(WORK, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&attempt).unwrap();
            let mut before = None;
            let result = lower_accounted_with(&admitted, |fault| match fault {
                CandidateFault::FirstScalarCommit(proposal) => {
                    assert!(before.replace(attempt.remaining().0).is_none());
                    edit(proposal);
                }
                CandidateFault::FirstScalarCommitChecked(_) => {
                    panic!("admitted first scalar Commit mutation before caller Drive: {label}")
                }
                _ => (),
            });
            let failure = ExecutionError::integrity("N1 first scalar Commit custody");
            assert_eq!(result, Err(failure.clone()), "{label}");
            let budget = attempt.remaining();
            assert_eq!(before.unwrap() - budget.0, *comparisons, "{label}");
            let retry = lower_accounted_with(&admitted, |_| panic!("rejected Commit resumed"));
            assert_eq!(retry, Err(failure.clone()), "{label}");
            assert_eq!(attempt.remaining(), budget, "{label}");
            drop(admitted);
            assert_eq!(attempt.finish_closed(), Err(failure), "{label}");
            assert_eq!(retained.attempt_storage_snapshot().0, 0, "{label}");
        }
    }

    // This harness funds all 64 checked occurrences. Exact and one-unit-short
    // attempts below still use the measured cost of the full diagnostic.
    const WORK: usize = 4_000_000;
    const STORAGE: usize = 20_000_000;

    fn request(root: FunctionId) -> Request {
        Request::new(Fixture::prepare(Fixture::frozen_bytes()).unwrap(), root).unwrap()
    }

    #[test]
    fn ev2_trap_step_binary_accounted_operand_custody_and_abandonment() {
        use super::super::accounted_machine_callee::{CalleeGate, CalleeValue};
        use super::super::accounted_machine_next::{NextGate, NextPayload, NextTaskKind};
        use super::super::accounted_machine_trap::TrapPhase as P;
        use crate::ast::BinaryOp;
        use crate::hir::{ExprKind, ExprType};

        let retained = request(FunctionId(3));
        let attempt = retained.begin_attempt(WORK, STORAGE).unwrap();
        let admitted = super::super::admit::admit_accounted(&attempt).unwrap();
        let executable = admitted.contract().executable;
        let root = executable.function(attempt.root()).unwrap();
        let Terminator::Return { value: call } = root.block(root.entry()).terminator() else {
            panic!("missing original trap Return")
        };
        let ExprKind::Call {
            function,
            arguments,
        } = &call.kind
        else {
            panic!("missing original step Call")
        };
        let [argument] = arguments.as_slice() else {
            panic!("missing original step argument")
        };
        let ExprKind::FormedRangeLiteral(argument) = argument.kind else {
            panic!("missing exact formed argument")
        };
        let callee = executable.function(*function).unwrap();
        let Terminator::Return { value: binary } = callee.block(callee.entry()).terminator() else {
            panic!("missing original step Return")
        };
        let ExprKind::Binary { op, left, right } = &binary.kind else {
            panic!("missing original Binary")
        };
        let ExprKind::Parameter(parameter) = left.kind else {
            panic!("missing original parameter")
        };
        let ExprKind::IntegerLiteral(literal) = right.kind else {
            panic!("missing original signed literal")
        };
        let ExprType::Range(range) = binary.ty else {
            panic!("missing original Binary result range")
        };
        let bounds = &executable.program.ranges()[range.0];
        let computed = i128::from(argument) - i128::from(literal);
        let trap = P::RangeTrap {
            range,
            min: bounds.min,
            max: bounds.max,
            computed,
        };
        let rhs = CalleeValue::Raw(literal);
        let lhs = CalleeValue::Range(range, argument);
        let operation = |expression: &TypedExpr| {
            let contract = admitted.contract();
            let function_index = contract
                .functions()
                .iter()
                .position(|id| id == function)
                .unwrap();
            let (_, site) = contract
                .expressions()
                .iter()
                .find(|(candidate, _)| std::ptr::eq(*candidate, expression))
                .unwrap();
            u32::try_from(site + function_index + 1).unwrap()
        };
        let binary_op = operation(binary);
        let left_op = operation(left);
        let right_op = operation(right);
        let mut checked = false;
        lower_accounted_with(&admitted, |view| {
            let CandidateFault::TrapTail(rows) = view else {
                return;
            };
            checked = true;
            let start = rows
                .iter()
                .position(|row| row.task.operation == binary_op && row.phase == P::PopTask)
                .unwrap();
            let suffix = &rows[start..];
            let expected = [
                (P::PopTask, binary_op),
                (P::Fuel, binary_op),
                (P::ExpressionDepth, binary_op),
                (P::QueueTask, binary_op),
                (P::QueueTask, binary_op),
                (P::QueueTask, binary_op),
                (P::PopTask, left_op),
                (P::Fuel, left_op),
                (P::ExpressionDepth, left_op),
                (P::CopyParameter, left_op),
                (P::PublishValue, left_op),
                (P::PopTask, right_op),
                (P::Fuel, right_op),
                (P::ExpressionDepth, right_op),
                (P::PublishValue, right_op),
                (P::PopTask, binary_op),
                (P::TakeRight, binary_op),
                (P::TakeLeft, binary_op),
                (trap, binary_op),
            ];
            assert_eq!(suffix.len(), expected.len());
            let frames = suffix[0].before.frame.unwrap();
            assert_eq!(
                (frames.function, frames.block, frames.parameter),
                (*function, callee.entry(), parameter)
            );
            assert_eq!(frames.parameter_value, Some(lhs));
            let returns = &suffix[0].before.machine.queue[..2];
            let caller = returns[0].unwrap();
            let callee_return = returns[1].unwrap();
            assert_eq!((caller.kind, caller.frame), (NextTaskKind::Return, 0));
            assert_eq!(
                (callee_return.kind, callee_return.frame),
                (NextTaskKind::Return, frames.frame)
            );
            let units = admitted.contract().schedule().machine;
            let storage = u64::try_from(
                2 * units[0] + 6 * units[1] + 2 * units[2] + 2 * units[3] + 2 * units[5],
            )
            .unwrap();
            for (row, (phase, operation)) in suffix.iter().zip(expected) {
                assert_eq!((row.phase, row.task.operation), (phase, operation));
                assert_eq!(
                    (row.task.frame, row.task.request_id, row.task.attempt_id),
                    (frames.frame, attempt.request_identity(), attempt.identity())
                );
                for state in [row.before, row.after] {
                    assert_eq!(state.frame, Some(frames));
                    assert_eq!(&state.machine.queue[..2], returns);
                    assert_eq!(
                        (state.machine.frame_count, state.machine.queue_capacity),
                        (2, 6)
                    );
                    assert_eq!(
                        (state.machine.storage, state.machine.values_capacity),
                        (storage, 2)
                    );
                }
            }

            let binary_fuel = suffix[1];
            assert_eq!(
                (
                    binary_fuel.before.machine.steps,
                    binary_fuel.after.machine.steps
                ),
                (15, 16)
            );
            let gate = |kind, prospective| Some(CalleeGate { kind, prospective });
            use NextGate as G;
            let expected_cuts = [
                gate(G::Fuel, 16),
                gate(G::ExpressionDepth, 1),
                gate(G::Fuel, 17),
                gate(G::ExpressionDepth, 2),
                gate(G::Storage, storage),
                gate(G::Fuel, 18),
                gate(G::ExpressionDepth, 2),
                gate(G::Storage, storage),
            ];
            assert!(suffix
                .iter()
                .filter_map(|row| row.gate)
                .map(Some)
                .eq(expected_cuts));
            assert_eq!(
                [3, 4, 5].map(|row| suffix[row].after.machine.queue_len),
                [3, 4, 5]
            );
            let continuation = suffix[3].after.machine.queue[2].unwrap();
            assert_eq!(
                continuation.payload,
                NextPayload::Binary {
                    op: BinaryOp::Subtract,
                    ty: binary.ty
                }
            );
            assert_eq!(*op, BinaryOp::Subtract);
            assert_eq!(suffix[4].after.machine.queue[3], Some(suffix[11].task));
            assert_eq!(suffix[5].after.machine.queue[4], Some(suffix[6].task));
            assert_eq!(suffix[10].after.machine.values, [Some(lhs), None]);
            assert_eq!(suffix[14].after.machine.values, [Some(lhs), Some(rhs)]);
            assert_eq!(suffix[16].after.machine.held, Some(rhs));
            assert_eq!(suffix[17].after.machine.left_operand, Some(lhs));
            let terminal = suffix.last().unwrap();
            assert_eq!(terminal.task, continuation);
            assert_eq!(
                (
                    terminal.before.machine.left_operand,
                    terminal.before.machine.held
                ),
                (Some(lhs), Some(rhs))
            );
            assert_eq!(
                (
                    terminal.after.machine.left_operand,
                    terminal.after.machine.held
                ),
                (None, None)
            );
            assert_eq!(terminal.after.machine.queue_len, 2);
            assert_eq!(
                (
                    terminal.after.machine.values,
                    terminal.after.machine.values_len
                ),
                ([None; 2], 0)
            );
            assert!(computed > i128::from(bounds.max));
        })
        .unwrap();
        assert!(checked);
        drop(admitted);
        attempt.finish_closed().unwrap();
        assert_eq!(retained.attempt_storage_snapshot().0, 0);
    }

    fn check_step_binary_accounted_rejection(
        diagnostic: &'static str,
        label: &str,
        mut fault: impl FnMut(CandidateFault<'_>, &mut bool),
    ) -> usize {
        let retained = request(FunctionId(3));
        let attempt = retained.begin_attempt(WORK, STORAGE).unwrap();
        let admitted = super::super::admit::admit_accounted(&attempt).unwrap();
        let mut edited = false;
        let error = ExecutionError::integrity(diagnostic);
        let result = lower_accounted_with(&admitted, |view| fault(view, &mut edited));
        assert!(edited, "{label}");
        assert_eq!(result, Err(error.clone()), "{label}");
        let remaining = attempt.remaining();
        assert_eq!(lower_accounted(&admitted), Err(error.clone()), "{label}");
        assert_eq!(attempt.remaining(), remaining, "{label}");
        drop(admitted);
        assert_eq!(attempt.finish_closed(), Err(error), "{label}");
        assert_eq!(retained.attempt_storage_snapshot().0, 0, "{label}");
        remaining.0
    }

    #[test]
    fn ev2_trap_step_binary_accounted_rejects_corruptions_at_their_own_rows() {
        use super::super::accounted_machine_callee::CalleeValue;
        use super::super::accounted_machine_next::{NextPayload, NextTask, NextTaskKind};
        use super::super::accounted_machine_trap::{TrapPhase as P, TrapRow};
        use crate::ast::BinaryOp;
        use crate::hir::{ExprType, ParameterId, RangeTypeId};

        type Edit = fn(&mut TrapRow, NextTask);
        let terminal = |row: &mut TrapRow, transform: fn(i128) -> i128| {
            let P::RangeTrap {
                range,
                min,
                max,
                computed,
            } = row.phase
            else {
                panic!("expected terminal Binary")
            };
            row.phase = P::RangeTrap {
                range,
                min,
                max,
                computed: transform(computed),
            };
        };
        // Offset is measured from selection of the pending Binary, after the
        // already checked two Return queues. Each edit changes one row only.
        let controls: &[(usize, &str, Edit)] = &[
            (0, "wrong Binary operation (task)", |row, caller| {
                row.task.operation = caller.operation
            }),
            (0, "caller substituted for callee (task)", |row, caller| {
                row.task = caller
            }),
            (0, "wrong attempt (task)", |row, _| row.task.attempt_id ^= 1),
            (0, "wrong root custody (task)", |row, _| {
                row.task.root = FunctionId(2)
            }),
            (0, "wrong origin (row)", |row, caller| {
                row.origin.span = caller.origin
            }),
            (0, "wrong occurrence (task)", |row, _| {
                row.task.nominal_ordinal = Some(16)
            }),
            (1, "wrong prospective fuel (gate)", |row, _| {
                row.gate.as_mut().unwrap().prospective += 1
            }),
            (2, "wrong prospective expression depth (gate)", |row, _| {
                row.gate.as_mut().unwrap().prospective += 1
            }),
            (3, "wrong operator (queued continuation)", |row, _| {
                let payload = &mut row.after.machine.queue[2].as_mut().unwrap().payload;
                let NextPayload::Binary { op, .. } = payload else {
                    unreachable!()
                };
                *op = BinaryOp::LessEqual;
            }),
            (3, "wrong result type (queued continuation)", |row, _| {
                let payload = &mut row.after.machine.queue[2].as_mut().unwrap().payload;
                let NextPayload::Binary { ty, .. } = payload else {
                    unreachable!()
                };
                *ty = ExprType::IntegerLiteral;
            }),
            (5, "reversed operand scheduling (queue)", |row, _| {
                row.after.machine.queue.swap(3, 4)
            }),
            (5, "fabricated Task growth (queue)", |row, _| {
                row.after.machine.queue_capacity += 1
            }),
            (6, "wrong callee frame (task)", |row, caller| {
                row.task.frame = caller.frame
            }),
            (
                9,
                "value-equal wrong parameter source (predecessor frame)",
                |row, _| {
                    let frame = row.before.frame.as_mut().unwrap();
                    frame.parameter = ParameterId(frame.parameter.0 + 1);
                },
            ),
            (
                9,
                "premature parameter vacancy (successor frame)",
                |row, _| row.after.frame.as_mut().unwrap().parameter_value = None,
            ),
            (
                10,
                "wrong prospective left-publication storage (gate)",
                |row, _| row.gate.as_mut().unwrap().prospective += 48,
            ),
            (
                12,
                "lost left value before right admission (predecessor custody)",
                |row, _| row.before.machine.values[0] = None,
            ),
            (14, "wrong sign (right publication)", |row, _| {
                row.after.machine.values[1] = Some(CalleeValue::Raw(3))
            }),
            (
                14,
                "wrong signed-literal type (right publication)",
                |row, _| row.after.machine.values[1] = Some(CalleeValue::Range(RangeTypeId(0), -3)),
            ),
            (
                16,
                "missing detached right operand (after custody)",
                |row, _| row.after.machine.held = None,
            ),
            (
                17,
                "fabricated detached left operand (after custody)",
                |row, _| row.after.machine.left_operand = Some(CalleeValue::Raw(999)),
            ),
            (18, "wrong abandonment owner frame (task)", |row, caller| {
                row.task.frame = caller.frame
            }),
            (18, "wrong abandonment operation (task)", |row, caller| {
                row.task.operation = caller.operation
            }),
            (18, "wrong admitted maximum (terminal range)", |row, _| {
                let P::RangeTrap { max, .. } = &mut row.phase else {
                    unreachable!()
                };
                *max += 1;
            }),
            (
                18,
                "wrong admitted range identity (terminal range)",
                |row, _| {
                    let P::RangeTrap { range, .. } = &mut row.phase else {
                        unreachable!()
                    };
                    range.0 += 1;
                },
            ),
            (
                18,
                "fabricated result publication (terminal state)",
                |row, _| {
                    row.after.machine.values =
                        [Some(CalleeValue::Range(RangeTypeId(0), 1002)), None];
                    row.after.machine.values_len = 1;
                },
            ),
            (18, "normal callee retirement (terminal state)", |row, _| {
                row.after.machine.frame_count -= 1;
                row.after.frame = None;
            }),
            (
                18,
                "premature callee Return resumption (terminal state)",
                |row, _| {
                    assert_eq!(
                        row.after.machine.queue[1].unwrap().kind,
                        NextTaskKind::Return
                    );
                    row.after.machine.queue[1] = None;
                    row.after.machine.queue_len -= 1;
                },
            ),
            (
                18,
                "leaked detached right operand (terminal state)",
                |row, _| row.after.machine.held = row.before.machine.held,
            ),
        ];
        let run = |offset, label, mutate: &dyn Fn(&mut TrapRow, NextTask)| {
            check_step_binary_accounted_rejection(
                "N1 original trap Machine tail",
                label,
                |view, done| {
                    if let CandidateFault::TrapTail(mut rows) = view {
                        // The exact ordered suffix was separately derived from
                        // the original Contract and checked in the positive.
                        let start = rows.len() - 19;
                        let caller = rows[start].before.machine.queue[0].unwrap();
                        mutate(&mut rows[start + offset], caller);
                        *done = true;
                    }
                },
            )
        };
        let sentinel = |row: &mut TrapRow, _| row.phase = P::AdvanceStatement;
        for &(offset, label, mutate) in controls {
            // Every later row consumes new work. Matching a corrupted phase
            // at the same row detects any false green from a stale successor.
            assert_eq!(
                run(offset, label, &mutate),
                run(offset, "same-row phase sentinel", &sentinel),
                "{label}"
            );
        }
        for (label, transform) in [
            ("clamp at admitted maximum", (|_| 1000) as fn(i128) -> i128),
            ("wrap into nominal range", |_| 1),
            ("truncate to 8 bits", |computed| i128::from(computed as u8)),
        ] {
            let mutate = |row: &mut TrapRow, _| terminal(row, transform);
            assert_eq!(
                run(18, label, &mutate),
                run(18, "terminal phase sentinel", &sentinel),
                "{label}"
            );
        }
        for (offset, length, label) in [
            (6, 5, "omit left evaluation and publication"),
            (11, 4, "omit right evaluation and publication"),
            (11, 0, "duplicate left publication"),
            (15, 0, "duplicate right publication"),
        ] {
            let remaining = check_step_binary_accounted_rejection(
                "N1 original trap Machine tail",
                label,
                |view, done| {
                    if let CandidateFault::TrapTail(mut rows) = view {
                        let position = rows.len() - 19 + offset;
                        if length == 0 {
                            rows[position] = rows[position - 1];
                        } else {
                            rows.copy_within(position + length.., position);
                            for _ in 0..length {
                                rows.pop();
                            }
                        }
                        *done = true;
                    }
                },
            );
            assert_eq!(
                remaining,
                run(offset, "operand-row phase sentinel", &sentinel),
                "{label}"
            );
        }
    }

    #[test]
    fn ev2_trap_step_binary_accounted_rejects_cut_chronology_and_hold_corruptions() {
        use super::super::accounted_machine_next::NextGate;
        use super::super::accounted_trap_cut_ledger::TrapCutSite;

        for (case, label) in [
            "omit final value-publication cut (ledger cardinality)",
            "duplicate left fuel over left depth",
            "relocate right depth before right fuel",
            "merge Binary fuel and depth accounting",
            "claim storage growth at zero-growth right publication",
            "erase caller result-index hold at right fuel denial",
            "erase live left operand at right fuel denial",
            "fabricate held left operand at right fuel denial",
            "erase first fuel failure",
        ]
        .into_iter()
        .enumerate()
        {
            let diagnostic = if case < 5 {
                "N1 nominal trap cut ledger"
            } else {
                "N1 nominal trap cut occupancy"
            };
            check_step_binary_accounted_rejection(diagnostic, label, |view, done| match view {
                CandidateFault::TrapCutLedger(mut rows) if case < 5 => {
                    let first = rows.iter().position(|row| row.ordinal == 15).unwrap();
                    assert_eq!(rows.len() - first, 8);
                    let last = rows.len() - 1;
                    assert_eq!(rows[last].site, TrapCutSite::ValuePublication);
                    match case {
                        0 => {
                            // This exercises the length check before the ledger cursor.
                            rows.pop();
                        }
                        1 => rows[first + 3] = rows[first + 2],
                        2 => rows.swap(first + 5, first + 6),
                        3 => {
                            rows[first].kind = NextGate::ExpressionDepth;
                            rows[first].prospective = rows[first + 1].prospective;
                        }
                        4 => rows[last].prospective += 48,
                        _ => unreachable!(),
                    }
                    *done = true;
                }
                CandidateFault::TrapLiveCuts(mut rows) if case >= 5 => {
                    let index = rows
                        .iter()
                        .position(|row| row.cut.ordinal == 17 && row.cut.kind == NextGate::Fuel)
                        .unwrap();
                    let stop = &mut rows[index];
                    let left = 1 << 9;
                    assert_eq!(stop.first_stop.unwrap().limits, (17, 17));
                    assert_eq!(stop.boundary.held, 1 << 7);
                    assert_ne!(stop.boundary.live & left, 0);
                    match case {
                        5 => stop.boundary.held = 0,
                        6 => stop.boundary.live &= !left,
                        7 => stop.boundary.held |= left,
                        8 => stop.first_stop = None,
                        _ => unreachable!(),
                    }
                    *done = true;
                }
                CandidateFault::CheckedTrapCuts(_) => {
                    panic!("accepted corrupted Binary cuts: {label}")
                }
                _ => (),
            });
        }
    }

    #[test]
    fn ev2_trap_step_binary_stb_repair_final_publication_owner() {
        use super::super::accounted_machine_next::NextGate;
        use super::super::accounted_trap_cut_ledger::{TrapCut, TrapCutSite};

        check_step_binary_accounted_rejection(
            "N1 nominal trap cut ledger",
            "STB-02 final right publication owner",
            |view, done| match view {
                CandidateFault::TrapCutLedger(mut rows) => {
                    assert_eq!(rows.len(), 52);
                    let left = *rows
                        .iter()
                        .find(|row| row.ordinal == 16 && row.site == TrapCutSite::ValuePublication)
                        .unwrap();
                    let right = rows[51];
                    assert_eq!(right.ordinal, 17);
                    assert_eq!(right.site, TrapCutSite::ValuePublication);
                    assert_eq!(right.kind, NextGate::Storage);
                    assert_eq!((right.before, right.prospective), (1264, 1264));
                    assert_ne!(left.operation, right.operation);
                    rows[51].operation = left.operation;
                    assert_eq!(rows.len(), 52);
                    assert_eq!(
                        TrapCut {
                            operation: right.operation,
                            ..rows[51]
                        },
                        right,
                    );
                    *done = true;
                }
                CandidateFault::TrapLiveCuts(_) => {
                    panic!("STB-02 ledger admitted wrong final owner before occupancy")
                }
                _ => (),
            },
        );
    }

    #[test]
    fn ev2_first_step_return_suffix_rejects_substitutions_at_the_delivery_boundary() {
        use super::super::accounted_step_return_suffix::{Boundary as B, StepReturnSuffix};

        type Edit = fn(&mut StepReturnSuffix);
        let cases: &[(&str, Edit)] = &[
            ("operand operation", |s| s.operand.operation ^= 1),
            ("operand occurrence", |s| {
                s.operand.nominal_ordinal = Some(18)
            }),
            ("operand frame", |s| s.operand.frame = s.caller.frame),
            ("return occurrence", |s| s.occurrence = 2),
            ("invoking call", |s| s.invoke.operation ^= 1),
            ("caller activation", |s| s.caller.frame = s.returned.frame),
            ("caller attempt", |s| s.caller.attempt_id ^= 1),
            ("equal-cost publication owner", |s| {
                s.publication.owner = s.operand
            }),
            ("omitted operand lookup", |s| s.success[0] = None),
            ("merged hold and lookup", |s| {
                s.success[1] = Some(B::OperandLookup)
            }),
            ("premature reserve", |s| {
                s.success[2] = Some(B::ConvertHoldAndReserve)
            }),
            ("transfer without reserve", |s| {
                s.success[3] = Some(B::CopyIntoResult)
            }),
            ("copy replaced by source termination", |s| {
                s.success[4] = Some(B::VacateOperand)
            }),
            ("missing source vacancy", |s| s.success[5] = None),
            ("premature retirement", |s| {
                s.success[6] = Some(B::LeaveCallee)
            }),
            ("missing leave", |s| s.success[7] = None),
            ("duplicate availability at completion", |s| {
                s.success[8] = Some(B::CopyIntoResult)
            }),
            ("missing caller custody", |s| s.success[9] = None),
            ("delivery after denial", |s| {
                s.stopped[4] = Some(B::CallerCustody)
            }),
            ("normal retirement after denial", |s| {
                s.stopped[5] = Some(B::LeaveCallee)
            }),
        ];
        for (label, edit) in cases {
            let retained = request(FunctionId(2));
            let attempt = retained.begin_attempt(WORK, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&attempt).unwrap();
            let mut changed = false;
            let result = lower_accounted_with(&admitted, |fault| match fault {
                CandidateFault::StepReturnSuffix(suffix) => {
                    assert_eq!(suffix.value, suffix.delivered);
                    edit(suffix);
                    changed = true;
                }
                CandidateFault::ScalarCommitQueue(..) => {
                    panic!("admitted Return suffix mutation before caller computation: {label}")
                }
                _ => (),
            });
            let failure = ExecutionError::integrity("N1 first step Return suffix custody");
            assert!(changed, "{label}");
            assert_eq!(result, Err(failure.clone()), "{label}");
            let budget = attempt.remaining();
            let retry = lower_accounted_with(&admitted, |_| panic!("rejected Return resumed"));
            assert_eq!(retry, Err(failure.clone()), "{label}");
            assert_eq!(attempt.remaining(), budget, "{label}");
            drop(admitted);
            assert_eq!(attempt.finish_closed(), Err(failure), "{label}");
            assert_eq!(retained.attempt_storage_snapshot().0, 0, "{label}");
        }
    }

    #[test]
    fn ev2_compute_full_ordered_cuts_match_original_and_keep_root_custody_boundaries() {
        use super::super::accounted_compute_cut_ledger::CutSite;
        use super::super::accounted_machine_next::NextGate;
        let retained = request(FunctionId(2));
        let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
        let admitted = super::super::admit::admit_accounted(&owner).unwrap();
        let mut checked = false;
        lower_accounted_with(&admitted, |view| {
            let CandidateFault::CheckedComputeCuts(rows) = view else {
                return;
            };
            checked = true;
            let mut counts = [0; 4];
            for row in rows {
                let axis = match row.kind {
                    NextGate::Fuel => 0,
                    NextGate::CallDepth => 1,
                    NextGate::ExpressionDepth => 2,
                    NextGate::Storage => 3,
                };
                counts[axis] += 1;
            }
            assert_eq!(counts, [1675, 66, 1092, 1425]);
            assert_eq!(
                rows.iter().filter(|row| row.site == CutSite::Queue).count(),
                6
            );
            let [lookup, operand, returned] = &rows[rows.len() - 3..] else {
                unreachable!()
            };
            assert_eq!(
                (
                    lookup.site,
                    lookup.occurrence,
                    lookup.before,
                    lookup.prospective
                ),
                (CutSite::MoveLookup, 1674, 1264, 1264)
            );
            assert_eq!(
                (
                    operand.site,
                    operand.operation,
                    operand.before,
                    operand.prospective
                ),
                (CutSite::ValuePublication, lookup.operation, 1216, 1264)
            );
            assert_eq!(
                (
                    returned.site,
                    returned.occurrence,
                    returned.before,
                    returned.prospective
                ),
                (CutSite::ReturnPublication, 1673, 1216, 1264)
            );
        })
        .unwrap();
        assert!(checked);
        drop(admitted);
        owner.finish_closed().unwrap();
        assert_eq!(retained.attempt_storage_snapshot().0, 0);
    }

    #[test]
    fn ev2_compute_full_cut_ledger_rejects_order_origin_and_ownership_mutations() {
        for case in 0..7 {
            let retained = request(FunctionId(2));
            let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            let mut reached = false;
            let error = lower_accounted_with(&admitted, |view| match view {
                CandidateFault::ComputeCutLedger(mut rows) => {
                    reached = true;
                    let end = rows.len() - 1;
                    assert_eq!(end, 4257);
                    match case {
                        0 => {
                            rows.pop();
                        }
                        1 => rows[end] = rows[end - 1],
                        2 => rows.swap(end, end - 1),
                        3 => rows[end - 2].operation = rows[end].operation,
                        4 => rows[end - 1].occurrence -= 1,
                        5 => rows[end - 2].origin = rows[0].origin,
                        6 => rows[end - 2].prospective -= 1,
                        _ => unreachable!(),
                    }
                }
                CandidateFault::CheckedComputeCuts(_) => panic!("forged ledger survived"),
                _ => (),
            })
            .unwrap_err();
            assert!(reached);
            assert!(matches!(&error.kind, ErrorKind::Integrity(_)));
            let balance = owner.remaining();
            assert_eq!(lower_accounted(&admitted).unwrap_err(), error);
            assert_eq!(owner.remaining(), balance);
            drop(admitted);
            assert_eq!(owner.finish_closed().unwrap_err(), error);
            assert_eq!(retained.attempt_storage_snapshot().0, 0);
        }
    }

    #[test]
    fn ev2_trap_full_nominal_cut_and_hold_prefix() {
        use super::super::accounted_machine_next::NextTaskKind;
        use super::super::accounted_machine_trap::TrapPhase;
        use super::super::accounted_trap_cut_ledger::TrapCutSite;
        let retained = request(FunctionId(3));
        let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
        let admitted = super::super::admit::admit_accounted(&owner).unwrap();
        let mut visited = [false; 3];
        lower_accounted_with(&admitted, |view| match view {
            CandidateFault::TrapTail(rows) => {
                visited[0] = true;
                assert_eq!(rows.len(), 56);
                let last = rows.last().unwrap();
                assert!(matches!(
                    last.phase,
                    TrapPhase::RangeTrap { computed: 1002, .. }
                ));
                assert_eq!(
                    (last.after.machine.steps, last.after.machine.storage),
                    (18, 1264)
                );
                assert_eq!(last.after.machine.queue_len, 2);
                assert!(last.after.machine.queue[..2]
                    .iter()
                    .all(|task| task.is_some_and(|task| task.kind == NextTaskKind::Return)));
                assert!(matches!(last.after.record,
                    super::super::accounted_machine_callee::CalleeValue::Record(_, fields)
                        if fields.iter().any(|(field, _, value)| field.0 == 0 && *value == 11)));
            }
            CandidateFault::TrapCutLedger(rows) => {
                visited[1] = true;
                assert_eq!(rows.len(), 52);
                let sites = [
                    TrapCutSite::ReserveRecordFields,
                    TrapCutSite::RecordPublication,
                    TrapCutSite::ReturnPublication,
                    TrapCutSite::LetPublication,
                ];
                for (row, site) in rows[25..29].iter().zip(sites) {
                    assert_eq!((row.site, row.before, row.prospective), (site, 1152, 1200));
                }
                assert_eq!(rows[33].site, TrapCutSite::LookupFieldOwner);
                assert_eq!((rows[42].before, rows[42].prospective), (1200, 1264));
            }
            CandidateFault::TrapLiveCuts(rows) => {
                visited[2] = true;
                assert_eq!(rows.len(), 52);
                assert_eq!(
                    rows.iter().filter(|row| row.first_stop.is_some()).count(),
                    32
                );
                assert!(rows[33].first_stop.is_none());
                assert_eq!(rows[42].first_stop.unwrap().limits.1, 1263);
                assert_eq!(rows[49].first_stop.unwrap().limits, (17, 17));
            }
            _ => (),
        })
        .unwrap();
        assert_eq!(visited, [true; 3]);
        drop(admitted);
        owner.finish_closed().unwrap();
        assert_eq!(retained.attempt_storage_snapshot().0, 0);
    }

    #[test]
    fn ev2_trap_rejects_forged_machine_tail_cut_owners_and_live_prefix() {
        let cases = [
            "N1 original trap Machine tail",
            "N1 nominal trap cut ledger",
            "N1 nominal trap cut ledger",
            "N1 nominal trap cut occupancy",
            "N1 nominal trap cut occupancy",
        ];
        for (case, expected) in cases.into_iter().enumerate() {
            let retained = request(FunctionId(3));
            let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            let mut reached = false;
            let error = lower_accounted_with(&admitted, |view| match view {
                CandidateFault::TrapTail(mut rows) if case == 0 => {
                    reached = true;
                    let last = rows.len() - 1;
                    rows[last - 1] = rows[last];
                }
                CandidateFault::TrapCutLedger(mut rows) if (1..=2).contains(&case) => {
                    reached = true;
                    if case == 1 {
                        rows.swap(25, 26);
                    } else {
                        rows[33].operation = rows[32].operation;
                    }
                }
                CandidateFault::TrapLiveCuts(mut rows) if case >= 3 => {
                    reached = true;
                    if case == 3 {
                        rows[26].builder = rows[25].builder;
                    } else {
                        rows[42].first_stop = rows[49].first_stop;
                    }
                }
                _ => (),
            })
            .unwrap_err();
            assert!(reached, "{case}");
            assert_eq!(error, ExecutionError::integrity(expected));
            drop(admitted);
            assert_eq!(owner.finish_closed().unwrap_err(), error);
            assert_eq!(retained.attempt_storage_snapshot().0, 0);
        }
    }

    #[test]
    fn ev2_trap_step_return_rejects_corrupted_accounted_prefix_and_releases_storage() {
        use super::super::accounted_machine_callee::{CalleeGate, CalleeValue};
        use super::super::accounted_machine_next::{NextGate, NextTaskKind};
        use super::super::accounted_machine_trap::TrapPhase;
        use super::super::accounted_trap_cut_ledger::TrapCutSite;

        let cases = [
            "lawful",
            "duplicate drive or continuation",
            "relocate the two pushes",
            "wrong operation",
            "wrong occurrence",
            "wrong frame",
            "wrong task origin",
            "wrong attempt",
            "wrong operand operation",
            "wrong operand expression",
            "wrong operand attempt",
            "missing parameter custody",
            "premature operand publication",
            "deny fuel at a different limit",
            "lose caller result-index hold at denial",
        ];
        for (case, label) in cases.into_iter().enumerate() {
            let retained = request(FunctionId(3));
            let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            let mut prefix_seen = false;
            let mut stop_seen = false;
            let result = lower_accounted_with(&admitted, |view| match view {
                CandidateFault::TrapTail(mut rows) => {
                    let fuel_at = rows
                        .iter()
                        .position(|row| {
                            row.phase == TrapPhase::Fuel && row.task.nominal_ordinal == Some(14)
                        })
                        .unwrap();
                    let resume_at = fuel_at + 1;
                    let suspend_at = fuel_at + 2;
                    let fuel = rows[fuel_at];
                    let resume = rows[resume_at];
                    let suspend = rows[suspend_at];
                    prefix_seen = true;

                    assert_eq!(
                        (fuel.before.machine.steps, fuel.after.machine.steps),
                        (14, 15)
                    );
                    assert_eq!(
                        fuel.gate,
                        Some(CalleeGate {
                            kind: NextGate::Fuel,
                            prospective: 15,
                        }),
                    );
                    assert_eq!(
                        (resume.phase, suspend.phase),
                        (TrapPhase::QueueTask, TrapPhase::QueueTask)
                    );
                    assert_eq!(resume.task, fuel.task);
                    assert_eq!(suspend.task, fuel.task);
                    assert_eq!(fuel.task.frame, 2);
                    assert_eq!(fuel.task.request_id, owner.request_identity());
                    assert_eq!(fuel.task.attempt_id, owner.identity());
                    assert_eq!(suspend.origin, fuel.origin);
                    assert_eq!((resume.gate, suspend.gate), (None, None));
                    assert_eq!(
                        [fuel.before, fuel.after, resume.after, suspend.after]
                            .map(|state| state.machine.queue_len),
                        [1, 1, 2, 3],
                    );
                    let caller = fuel.before.machine.queue[0].unwrap();
                    let continuation = suspend.after.machine.queue[1].unwrap();
                    let operand = suspend.after.machine.queue[2].unwrap();
                    assert_eq!(
                        (caller.kind, caller.frame, caller.nominal_ordinal),
                        (NextTaskKind::Return, 0, Some(10))
                    );
                    assert_eq!(
                        continuation,
                        super::super::accounted_machine_next::NextTask {
                            kind: NextTaskKind::Return,
                            ..fuel.task
                        },
                    );
                    assert_eq!(
                        (operand.kind, operand.frame, operand.nominal_ordinal),
                        (NextTaskKind::Eval, 2, Some(15))
                    );
                    assert_ne!(operand.operation, fuel.task.operation);
                    assert!(operand.expression.is_some());
                    let parameter = fuel.before.frame.unwrap();
                    assert_eq!(parameter.function, FunctionId(1));
                    assert_eq!(
                        parameter.parameter_value,
                        Some(CalleeValue::Range(crate::hir::RangeTypeId(0), 999))
                    );
                    for state in [fuel.before, fuel.after, resume.after, suspend.after] {
                        assert_eq!(state.frame, Some(parameter));
                        assert_eq!(state.machine.queue[0], Some(caller));
                        assert_eq!(state.machine.queue_capacity, 6);
                        assert_eq!(state.machine.frame_count, 2);
                        assert_eq!(state.machine.storage, 1264);
                        assert_eq!(state.machine.values, [None; 2]);
                        assert_eq!(state.machine.values_len, 0);
                        assert_eq!(state.machine.held, None);
                        assert_eq!(state.machine.left_operand, None);
                        assert!(!state.argument_completion);
                    }

                    match case {
                        0 | 13 | 14 => (),
                        1 => rows[suspend_at] = resume,
                        2 => rows.swap(resume_at, suspend_at),
                        3 => rows[suspend_at].task.operation = operand.operation,
                        4 => rows[suspend_at].task.nominal_ordinal = Some(13),
                        5 => rows[suspend_at].task.frame = caller.frame,
                        6 => rows[suspend_at].task.origin = caller.origin,
                        7 => rows[suspend_at].task.attempt_id ^= 1,
                        8 => {
                            rows[suspend_at].after.machine.queue[2]
                                .as_mut()
                                .unwrap()
                                .operation = caller.operation
                        }
                        9 => {
                            rows[suspend_at].after.machine.queue[2]
                                .as_mut()
                                .unwrap()
                                .expression = Some(caller.origin)
                        }
                        10 => {
                            rows[suspend_at].after.machine.queue[2]
                                .as_mut()
                                .unwrap()
                                .attempt_id ^= 1
                        }
                        11 => {
                            rows[suspend_at]
                                .after
                                .frame
                                .as_mut()
                                .unwrap()
                                .parameter_value = None
                        }
                        12 => {
                            rows[suspend_at].after.machine.values[0] = parameter.parameter_value;
                        }
                        _ => unreachable!(),
                    }
                }
                CandidateFault::TrapLiveCuts(mut rows) => {
                    let mut matching = rows.iter().filter(|row| row.cut.ordinal == 14);
                    let stop = *matching.next().unwrap();
                    assert!(
                        matching.next().is_none(),
                        "Return owns no nominal storage cut"
                    );
                    stop_seen = true;
                    assert_eq!(
                        (stop.cut.site, stop.cut.kind),
                        (TrapCutSite::Fuel, NextGate::Fuel)
                    );
                    assert_eq!((stop.cut.before, stop.cut.prospective), (14, 15));
                    assert_eq!(stop.first_stop.unwrap().limits, (14, 14));
                    // Original site order: the caller's local and callee's
                    // parameter are live, while the call-result index is held.
                    assert_eq!(stop.boundary.live, (1 << 4) | (1 << 8));
                    assert_eq!(stop.boundary.held, 1 << 7);
                    match case {
                        0 => (),
                        13 => rows[stop.index].first_stop.as_mut().unwrap().limits = (15, 15),
                        14 => rows[stop.index].boundary.held = 0,
                        _ => panic!("corrupted Return reached the cut checker: {label}"),
                    }
                }
                _ => (),
            });
            assert!(prefix_seen, "{label}");
            assert_eq!(stop_seen, matches!(case, 0 | 13 | 14), "{label}");
            if case == 0 {
                result.unwrap();
                drop(admitted);
                owner.finish_closed().unwrap();
            } else {
                let error = ExecutionError::integrity(if case < 13 {
                    "N1 original trap Machine tail"
                } else {
                    "N1 nominal trap cut occupancy"
                });
                assert_eq!(result, Err(error.clone()), "{label}");
                let balance = owner.remaining();
                assert_eq!(lower_accounted(&admitted), Err(error.clone()), "{label}");
                assert_eq!(owner.remaining(), balance, "{label}");
                drop(admitted);
                assert_eq!(owner.finish_closed(), Err(error), "{label}");
            }
            assert_eq!(retained.attempt_storage_snapshot().0, 0, "{label}");
        }
    }

    #[test]
    fn ev2_trap_nominal_interference_checks_exact_edges_and_least_free_colors() {
        for case in 0..4 {
            let retained = request(FunctionId(3));
            let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            let mut reached = false;
            let checked = lower_accounted_with(&admitted, |view| {
                let CandidateFault::TrapInterference(edges, colors) = view else {
                    return;
                };
                reached = true;
                assert_eq!(edges.len(), 26);
                assert_eq!(colors.len(), 12);
                assert_eq!(colors.iter().max(), Some(&5));
                match case {
                    0 => (),
                    1 => {
                        let wrong = (0..12)
                            .flat_map(|first| (first + 1..12).map(move |second| (first, second)))
                            .find(|pair| !edges.contains(pair))
                            .unwrap();
                        edges[1] = wrong;
                        edges.sort_unstable();
                    }
                    2 => colors[10] = colors[3],
                    3 => colors[0] = 6,
                    _ => unreachable!(),
                }
            });
            assert!(reached);
            drop(admitted);
            if case == 0 {
                checked.unwrap();
                owner.finish_closed().unwrap();
            } else {
                let error = checked.unwrap_err();
                assert_eq!(
                    error,
                    ExecutionError::integrity("N1 nominal trap interference")
                );
                assert_eq!(owner.finish_closed().unwrap_err(), error);
            }
            assert_eq!(retained.attempt_storage_snapshot().0, 0);
        }
    }

    #[test]
    fn ev2_compute_cut_ledger_matches_actual_interpreter() {
        check_compute_interpreter(true).unwrap();
    }

    #[test]
    fn ev2_fa9_copy_source_substitution_poisons_attempt_and_releases_storage() {
        let retained = request(FunctionId(2));
        let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
        let admitted = super::super::admit::admit_accounted(&owner).unwrap();
        let mut checked = None;
        let constructed = lower_accounted_with(&admitted, |view| {
            if let CandidateFault::CheckedComputeCuts(rows) = view {
                checked = Some(
                    super::super::interpreter_ordered_cuts::reject_fa9_source_control(
                        &admitted, rows,
                    ),
                );
            }
        });
        let expected = ExecutionError::integrity("N1 FA9 reused scalar binding chronology");
        assert_eq!(
            constructed.and(checked.expect("the checked compute ledger was offered")),
            Err(expected.clone())
        );
        let remaining = owner.remaining();
        assert_eq!(lower_accounted(&admitted), Err(expected.clone()));
        assert_eq!(owner.remaining(), remaining);
        drop(admitted);
        assert_eq!(owner.finish_closed(), Err(expected));
        assert_eq!(retained.attempt_storage_snapshot().0, 0);
    }

    #[test]
    fn ev2_fa10_first_use_source_substitution_poisons_attempt_and_releases_storage() {
        use super::super::interpreter_ordered_cuts::{
            reject_fa10_compute_source_control, reject_fa10_trap_source_control,
        };
        for root in [FunctionId(2), FunctionId(3)] {
            let retained = request(root);
            let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            let mut checked = None;
            let constructed = lower_accounted_with(&admitted, |view| match view {
                CandidateFault::CheckedComputeCuts(rows) => {
                    checked = Some(reject_fa10_compute_source_control(&admitted, rows));
                }
                CandidateFault::CheckedTrapCuts(ledger) => {
                    checked = Some(reject_fa10_trap_source_control(&admitted, ledger));
                }
                _ => {}
            });
            let expected = ExecutionError::integrity("N1 FA10 first-use source substitution");
            assert_eq!(
                constructed.and(checked.expect("the checked cut ledger was offered")),
                Err(expected.clone())
            );
            let remaining = owner.remaining();
            assert_eq!(lower_accounted(&admitted), Err(expected.clone()));
            assert_eq!(owner.remaining(), remaining);
            drop(admitted);
            assert_eq!(owner.finish_closed(), Err(expected));
            assert_eq!(retained.attempt_storage_snapshot().0, 0);
        }
    }

    #[test]
    fn ev2_invocation_missing_edge_poisons_attempt_and_releases_storage() {
        let retained = request(FunctionId(3));
        let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
        let admitted = super::super::admit::admit_accounted(&owner).unwrap();
        let mut checked = None;
        let constructed = lower_accounted_with(&admitted, |view| {
            if let CandidateFault::CheckedTrapCuts(ledger) = view {
                checked = Some(
                    super::super::interpreter_ordered_cuts::reject_invocation_edge_control(
                        &admitted, ledger,
                    ),
                );
            }
        });
        let expected = ExecutionError::integrity("N1 invocation missing interference edge");
        assert_eq!(
            constructed.and(checked.expect("the checked trap ledger was offered")),
            Err(expected.clone())
        );
        let remaining = owner.remaining();
        assert_eq!(lower_accounted(&admitted), Err(expected.clone()));
        assert_eq!(owner.remaining(), remaining);
        drop(admitted);
        assert_eq!(owner.finish_closed(), Err(expected));
        assert_eq!(retained.attempt_storage_snapshot().0, 0);
    }

    #[test]
    fn ev2_interpreter_record_custody_failure_poisons_attempt_and_releases_storage() {
        let retained = request(FunctionId(3));
        let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
        let admitted = super::super::admit::admit_accounted(&owner).unwrap();
        let mut checked = None;
        let constructed = lower_accounted_with(&admitted, |view| {
            if let CandidateFault::CheckedTrapCuts(ledger) = view {
                checked = Some(
                    super::super::interpreter_ordered_cuts::reject_record_owner_control(
                        &admitted, ledger,
                    ),
                );
            }
        });
        let expected = ExecutionError::integrity("N1 interpreter record custody");
        assert_eq!(
            constructed.and(checked.expect("the checked ledger was offered")),
            Err(expected.clone())
        );
        let remaining = owner.remaining();
        assert_eq!(lower_accounted(&admitted), Err(expected.clone()));
        assert_eq!(owner.remaining(), remaining);
        drop(admitted);
        assert_eq!(owner.finish_closed(), Err(expected));
        assert_eq!(retained.attempt_storage_snapshot().0, 0);
    }

    #[test]
    fn ev2_interpreter_call_result_substitution_poisons_attempt_and_releases_storage() {
        let retained = request(FunctionId(3));
        let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
        let admitted = super::super::admit::admit_accounted(&owner).unwrap();
        let mut checked = None;
        let constructed = lower_accounted_with(&admitted, |view| {
            if let CandidateFault::CheckedTrapCuts(ledger) = view {
                checked = Some(
                    super::super::interpreter_ordered_cuts::reject_call_result_control(
                        &admitted, ledger,
                    ),
                );
            }
        });
        let expected = ExecutionError::integrity("N1 interpreter call-result hold custody");
        assert_eq!(
            constructed.and(checked.expect("the checked ledger was offered")),
            Err(expected.clone())
        );
        let remaining = owner.remaining();
        assert_eq!(lower_accounted(&admitted), Err(expected.clone()));
        assert_eq!(owner.remaining(), remaining);
        drop(admitted);
        assert_eq!(owner.finish_closed(), Err(expected));
        assert_eq!(retained.attempt_storage_snapshot().0, 0);
    }

    #[test]
    fn ev2_interpreter_held_lifetime_substitution_poisons_attempt_and_releases_storage() {
        let retained = request(FunctionId(3));
        let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
        let admitted = super::super::admit::admit_accounted(&owner).unwrap();
        let mut checked = None;
        let constructed = lower_accounted_with(&admitted, |view| {
            if let CandidateFault::CheckedTrapCuts(ledger) = view {
                checked = Some(
                    super::super::interpreter_ordered_cuts::reject_held_lifetime_control(
                        &admitted, ledger,
                    ),
                );
            }
        });
        let expected = ExecutionError::integrity("N1 EV2 nonroot Return lifetime");
        assert_eq!(
            constructed.and(checked.expect("the checked ledger was offered")),
            Err(expected.clone())
        );
        let remaining = owner.remaining();
        assert_eq!(lower_accounted(&admitted), Err(expected.clone()));
        assert_eq!(owner.remaining(), remaining);
        drop(admitted);
        assert_eq!(owner.finish_closed(), Err(expected));
        assert_eq!(retained.attempt_storage_snapshot().0, 0);
    }

    #[test]
    fn ev2_trap_cut_ledger_matches_actual_interpreter() {
        check_trap_interpreter(true).unwrap();
    }

    #[test]
    fn real_compute_core_reaches_only_closed_boundary_with_exact_work() {
        let original = request(FunctionId(2));
        ACCOUNTED_CLONE_VISITS.with(|v| v.set(0));
        run_accounted_slice(&original, WORK, STORAGE).unwrap();
        let visits = ACCOUNTED_CLONE_VISITS.with(|v| v.get());
        assert!(visits > 0, "real source expressions were not constructed");
        let (left, _, failed, closed) = original.attempt_snapshot();
        assert!(!failed && closed);
        let paid = WORK - left;
        assert!(paid > visits && paid < WORK);
        // A later invocation has a newly issued identity and own account.
        run_accounted_slice(&original, WORK, STORAGE).unwrap();
        let exact = request(FunctionId(2));
        run_accounted_slice(&exact, paid, STORAGE).unwrap();
        let (exact_left, _, failed, closed) = exact.attempt_snapshot();
        assert_eq!(exact_left, 0);
        assert!(!failed && closed);
        let short = request(FunctionId(2));
        ACCOUNTED_CLONE_VISITS.with(|v| v.set(0));
        assert!(run_accounted_slice(&short, paid - 1, STORAGE).is_err());
        assert!(
            ACCOUNTED_CLONE_VISITS.with(|v| v.get()) > 0,
            "the one-unit-short failure did not reach construction"
        );
        let (_, _, failed, closed) = short.attempt_snapshot();
        assert!(failed && closed);
        run_accounted_slice(&short, WORK, STORAGE).unwrap();
    }

    #[test]
    fn real_compute_core_charges_nested_storage_and_preserves_independent_approval() {
        let original = request(FunctionId(2));
        run_accounted_slice(&original, WORK, STORAGE).unwrap();
        let (_, remaining, failed, closed) = original.attempt_snapshot();
        assert!(!failed && closed);
        assert_eq!(remaining, STORAGE); // all actual owned storage was destroyed
        let paid = original.attempt_storage_snapshot().1;
        assert!(paid > std::mem::size_of::<PlanFunction>());
        let exact = request(FunctionId(2));
        run_accounted_slice(&exact, WORK, paid).unwrap();
        assert_eq!(exact.attempt_snapshot().1, paid);
        let short = request(FunctionId(2));
        ACCOUNTED_CLONE_VISITS.with(|v| v.set(0));
        let failure = run_accounted_slice(&short, WORK, paid - 1).unwrap_err();
        assert_eq!(
            failure.kind,
            ErrorKind::ConfiguredLimit("N1 attempt storage")
        );
        // The observed peak can occur during validation's second temporary
        // Contract, before MIR cloning. Work-limit controls exercise clone
        // traversal independently; do not call this a nested-clone failure.
        assert!(short.attempt_snapshot().2);
        // An independently prepared approval remains free to issue its own
        // root attempt; the rejected original cannot be reconstructed.
        let separate = request(FunctionId(2));
        run_accounted_slice(&separate, WORK, STORAGE).unwrap();
        assert!(!separate.attempt_snapshot().2);
    }

    #[test]
    fn admitted_owners_construct_independently_without_crossed_accounting() {
        let retained = request(FunctionId(4));
        let foreign = request(FunctionId(4));
        let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
        let other = foreign.begin_attempt(WORK, STORAGE).unwrap();
        let admitted = super::super::admit::admit_accounted(&owner).unwrap();
        let foreign_admitted = super::super::admit::admit_accounted(&other).unwrap();
        let foreign_before = foreign.attempt_snapshot();
        lower_accounted(&admitted).unwrap();
        assert_eq!(foreign.attempt_snapshot(), foreign_before);
        let own_after = retained.attempt_snapshot();
        lower_accounted(&foreign_admitted).unwrap();
        assert_eq!(retained.attempt_snapshot(), own_after);
        drop(admitted);
        drop(foreign_admitted);
        owner.finish_closed().unwrap();
        other.finish_closed().unwrap();
    }

    #[test]
    fn real_compute_cfg_edges_keep_independent_attempts_isolated() {
        let root = FunctionId(2);
        let retained = request(root);
        let foreign = request(root);
        let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
        let other = foreign.begin_attempt(WORK + 1, STORAGE + 1).unwrap();
        assert_ne!(owner.identity(), other.identity());
        let admitted = super::super::admit::admit_accounted(&owner).unwrap();
        let foreign_admitted = super::super::admit::admit_accounted(&other).unwrap();
        let snapshot = |request: &Request| {
            (
                request.attempt_snapshot(),
                request.attempt_storage_snapshot(),
            )
        };
        let before = owner.remaining();
        let foreign_before = snapshot(&foreign);
        let foreign_balance = other.remaining();
        lower_accounted(&admitted).unwrap();
        assert!(owner.remaining().0 < before.0);
        assert_eq!(owner.remaining().1, before.1);
        assert_eq!(snapshot(&foreign), foreign_before);
        assert_eq!(other.remaining(), foreign_balance);

        let retained_after = (snapshot(&retained), owner.remaining());
        lower_accounted(&foreign_admitted).unwrap();
        assert!(other.remaining().0 < foreign_balance.0);
        assert_eq!(other.remaining().1, foreign_balance.1);
        assert_eq!((snapshot(&retained), owner.remaining()), retained_after);

        drop(admitted);
        drop(foreign_admitted);
        owner.finish_closed().unwrap();
        other.finish_closed().unwrap();
        for (fixture, storage) in [(&retained, STORAGE), (&foreign, STORAGE + 1)] {
            let (balance, memory) = snapshot(fixture);
            assert_eq!((balance.1, balance.2, balance.3), (storage, false, true));
            assert_eq!((memory.0, memory.2), (0, storage));
        }
    }

    fn compute_edges() -> [PlanEdge; 8] {
        use EdgeKind::{BranchFalse, BranchTrue, Goto};

        [
            (0, 0, 1, Goto),
            (1, 1, 2, BranchTrue),
            (2, 1, 3, BranchFalse),
            (3, 2, 4, BranchTrue),
            (4, 2, 5, BranchFalse),
            (5, 4, 6, Goto),
            (6, 5, 6, Goto),
            (7, 6, 1, Goto),
        ]
        .map(|(id, source, target, kind)| PlanEdge {
            id,
            function: FunctionId(2),
            source: BasicBlockId(source),
            target: BasicBlockId(target),
            kind,
        })
    }

    #[test]
    fn real_cfg_edge_check_rejects_redirected_and_reordered_rows() {
        let fixture = request(FunctionId(2));
        let expected = compute_edges();
        let mut redirected_branch = expected;
        redirected_branch[1].target = expected[2].target;
        let mut reordered = expected;
        reordered.swap(1, 2);
        let mut redirected_backedge = expected;
        redirected_backedge[7].target = BasicBlockId(0);
        for bad in [
            &[expected[0]; 8][..],
            &redirected_branch,
            &reordered,
            &redirected_backedge,
            &expected[..7],
        ] {
            let attempt = fixture.begin_attempt(WORK, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&attempt).unwrap();
            validate_edges_accounted(&admitted, &expected).unwrap();
            let error = validate_edges_accounted(&admitted, bad).unwrap_err();
            assert_eq!(
                error.kind,
                ErrorKind::Integrity("N1 accounted CFG edge correspondence")
            );
            drop(admitted);
            assert_eq!(attempt.finish_closed().unwrap_err(), error);
        }

        for root in [FunctionId(3), FunctionId(4), FunctionId(6)] {
            let other = request(root);
            let attempt = other.begin_attempt(WORK, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&attempt).unwrap();
            validate_edges_accounted(&admitted, &[]).unwrap();
            assert_eq!(
                validate_edges_accounted(&admitted, &expected[..1])
                    .unwrap_err()
                    .kind,
                ErrorKind::Integrity("N1 accounted CFG edge correspondence")
            );
            drop(admitted);
            assert!(attempt.finish_closed().is_err());
            run_accounted_slice(&other, WORK, STORAGE).unwrap();
        }
    }

    #[test]
    fn cfg_edge_allocation_component_charges_exact_capacity_and_releases_it() {
        let root = FunctionId(2);
        let fixture = request(root);
        let retained = super::super::admit::admit(fixture.fixture(), root).unwrap();
        // Supply the real approved shape before the component account opens
        // so an exact shortage reaches this buffer rather than admission.
        let core = lower(fixture.fixture(), &retained).unwrap();
        let expected = compute_edges();
        let bytes = std::mem::size_of_val(&expected);
        for storage in [bytes, bytes - 1] {
            let attempt = fixture.begin_attempt(WORK, storage).unwrap();
            // SAFETY: only the returned edge buffer is allocated in the
            // scope. It is dropped before scope reconciliation on every path.
            let result = unsafe {
                attempt.with_temporary_scope(|cleanup| {
                    let edges = edge_table_accounted(&attempt, cleanup, &core.functions)?;
                    assert_eq!(edges.as_slice(), &expected);
                    assert_eq!(edges.capacity(), expected.len());
                    assert_eq!(attempt.remaining().1, 0);
                    drop(edges);
                    Ok(())
                })
            };
            let (live, peak, available, disposed) = fixture.attempt_storage_snapshot();
            assert_eq!((live, available), (0, storage));
            if storage == bytes {
                result.unwrap();
                assert_eq!((peak, disposed), (bytes, 1));
                attempt.finish_closed().unwrap();
            } else {
                let error = result.unwrap_err();
                assert_eq!(error.kind, ErrorKind::ConfiguredLimit("N1 attempt storage"));
                assert_eq!((peak, disposed), (0, 0));
                assert_eq!(attempt.finish_closed().unwrap_err(), error);
            }
        }
    }

    #[test]
    fn real_cfg_slice_exact_work_and_final_validation_shortage_close() {
        let root = FunctionId(2);
        let fixture = request(root);
        run_accounted_slice(&fixture, WORK, STORAGE).unwrap();
        let (work_left, _, _, _) = fixture.attempt_snapshot();
        let required = WORK - work_left;
        let lawful_storage = fixture.attempt_storage_snapshot();

        run_accounted_slice(&fixture, required, STORAGE).unwrap();
        assert_eq!(fixture.attempt_snapshot(), (0, STORAGE, false, true));

        // The final work unit checks table exhaustion in the independent
        // FA3 walk. The one-short attempt still owns the complete table.
        let error = run_accounted_slice(&fixture, required - 1, STORAGE).unwrap_err();
        assert_eq!(error.kind, ErrorKind::ConfiguredLimit("N1 attempt work"));
        assert_eq!(fixture.attempt_snapshot(), (0, STORAGE, true, true));
        assert_eq!(fixture.attempt_storage_snapshot(), lawful_storage);
        run_accounted_slice(&fixture, required, STORAGE).unwrap();
    }

    #[test]
    fn original_mir_core_rejects_missing_swapped_and_crossed_identities() {
        let root = FunctionId(2);
        for case in 0..7 {
            let retained = request(root);
            let foreign = request(root);
            let foreign_owner = foreign.begin_attempt(WORK, STORAGE).unwrap();
            let foreign_before = (
                foreign.attempt_snapshot(),
                foreign.attempt_storage_snapshot(),
            );
            let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            let error = lower_accounted_with(&admitted, |view| {
                let CandidateFault::Core(mut core) = view else {
                    return;
                };
                match case {
                    0 => core.omit_last_operation(),
                    1 => core.swap_operations(1, 2),
                    2 => core.set_contract_site(1, Some(1)),
                    3 => core.set_operation_function(1, FunctionId(3)),
                    4 => core.set_block_id(0, 0, BasicBlockId(1)),
                    5 => core.advance_origin(2),
                    6 => core.set_request_id(foreign.identity()),
                    _ => unreachable!(),
                }
            })
            .unwrap_err();
            let expected = if case == 6 {
                "N1 foreign static candidate"
            } else {
                "N1 accounted core correspondence"
            };
            assert_eq!(error.kind, ErrorKind::Integrity(expected));
            drop(admitted);
            assert_eq!(owner.finish_closed().unwrap_err(), error);
            assert_eq!(retained.attempt_storage_snapshot().0, 0);
            assert_eq!(
                (
                    foreign.attempt_snapshot(),
                    foreign.attempt_storage_snapshot()
                ),
                foreign_before
            );
            foreign_owner.finish_closed().unwrap();
            run_accounted_slice(&retained, WORK, STORAGE).unwrap();
        }
    }

    #[test]
    fn real_path_rejects_edge_mutations_before_reach_construction() {
        let root = FunctionId(2);
        for case in 0..4 {
            let retained = request(root);
            let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            let error = lower_accounted_with(&admitted, |view| {
                let CandidateFault::Edges(mut edges) = view else {
                    return;
                };
                match case {
                    0 => {
                        edges.pop();
                    }
                    1 => edges.swap(1, 2),
                    2 => edges[1].target = edges[2].target,
                    3 => edges[7].function = FunctionId(4),
                    _ => unreachable!(),
                }
            })
            .unwrap_err();
            assert_eq!(
                error.kind,
                ErrorKind::Integrity("N1 accounted CFG edge correspondence")
            );
            drop(admitted);
            assert_eq!(owner.finish_closed().unwrap_err(), error);
            assert_eq!(retained.attempt_storage_snapshot().0, 0);
            run_accounted_slice(&retained, WORK, STORAGE).unwrap();
        }
    }

    #[test]
    fn real_path_rejects_reach_mutations_and_reconciles_storage() {
        let root = FunctionId(2);
        for case in 0..9 {
            let retained = request(root);
            let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            let error = lower_accounted_with(&admitted, |view| {
                let CandidateFault::Relationships(mut rows) = view else {
                    return;
                };
                assert!(!rows.is_empty());
                match case {
                    0 => {
                        rows.pop();
                    }
                    1 => rows.swap(1, 2),
                    2 => rows[1] = rows[0],
                    3 => rows[0].operation = u32::MAX,
                    4 => rows[1].parent_operation = u32::MAX,
                    5 => rows[1].producer_operation = u32::MAX,
                    6 | 7 => {
                        let operand = rows
                            .iter()
                            .position(|row| row.operand_ordinal != u16::MAX)
                            .unwrap();
                        if case == 6 {
                            rows[operand].operand_ordinal = u16::MAX;
                        } else {
                            rows[operand].parent_operand_arity = 0;
                        }
                    }
                    8 => rows[1].selected_target = Some(BasicBlockId(6)),
                    _ => unreachable!(),
                }
            })
            .unwrap_err();
            assert_eq!(
                error.kind,
                ErrorKind::Integrity("N1 accounted reach correspondence")
            );
            drop(admitted);
            assert_eq!(owner.finish_closed().unwrap_err(), error);
            assert_eq!(retained.attempt_storage_snapshot().0, 0);
            run_accounted_slice(&retained, WORK, STORAGE).unwrap();
        }
    }

    #[test]
    fn reach_buffer_exact_bytes_and_one_short_fail_at_its_allocation() {
        let root = FunctionId(2);
        // This is a component pressure control: the older diagnostic lower
        // supplies a real source-shaped core before the metered attempt. The
        // integrated path above constructs that same core after issuance.
        let baseline = request(root);
        let owner = baseline.begin_attempt(WORK, STORAGE).unwrap();
        let admitted = super::super::admit::admit_accounted(&owner).unwrap();
        let (live, admission_peak, _, _) = baseline.attempt_storage_snapshot();
        drop(admitted);
        owner.finish_closed().unwrap();
        assert!(live > 0 && admission_peak >= live);

        for short in [false, true] {
            let retained = request(root);
            let contract = super::super::admit::admit(retained.fixture(), root).unwrap();
            let core = lower(retained.fixture(), &contract).unwrap();
            let bytes = core.relationships.len() * std::mem::size_of::<ReachRelationship>();
            let dummy_bytes = admission_peak - live + 1;
            let exact = live + dummy_bytes + bytes;
            let storage = exact - usize::from(short);
            let owner = retained.begin_attempt(WORK, storage).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            assert_eq!(retained.attempt_storage_snapshot().0, live);
            // SAFETY: the dummy and relationship vectors remain in this
            // closure and are destroyed before its scope reconciliation.
            let result = unsafe {
                owner.with_temporary_scope(|cleanup| {
                    let mut dummy = Vec::<u8>::new();
                    cleanup.reserve_allocation(1)?;
                    owner.reserve_vec(&mut dummy, dummy_bytes, cleanup)?;
                    let rows = super::super::accounted_relations::build(
                        &admitted,
                        &core.functions,
                        &core.operations,
                        cleanup,
                    )?;
                    assert_eq!(rows.len(), core.relationships.len());
                    assert_eq!(rows.capacity(), rows.len());
                    drop(rows);
                    drop(dummy);
                    Ok(())
                })
            };
            drop(admitted);
            assert_eq!(retained.attempt_storage_snapshot().0, 0);
            if short {
                let error = result.unwrap_err();
                assert_eq!(error.kind, ErrorKind::ConfiguredLimit("N1 attempt storage"));
                assert_eq!(owner.finish_closed().unwrap_err(), error);
            } else {
                result.unwrap();
                owner.finish_closed().unwrap();
            }
            assert_eq!(retained.attempt_storage_snapshot().2, storage);
        }
    }

    #[test]
    fn original_mir_checker_rejects_an_extra_reach_row() {
        let root = FunctionId(2);
        // Supplementary component mutation: the extra proposal lives in a
        // test stack array. The checker itself uses the real attempt account.
        let retained = request(root);
        let contract = super::super::admit::admit(retained.fixture(), root).unwrap();
        let core = lower(retained.fixture(), &contract).unwrap();
        let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
        let admitted = super::super::admit::admit_accounted(&owner).unwrap();
        let error = unsafe {
            owner.with_temporary_scope(|cleanup| {
                super::super::accounted_relations::validate(
                    &admitted,
                    &core.relationships,
                    &core.operations,
                    cleanup,
                )?;
                let mut extra = [core.relationships[0]; 128];
                let count = core.relationships.len();
                extra[..count].copy_from_slice(&core.relationships);
                extra[count] = core.relationships[0];
                super::super::accounted_relations::validate(
                    &admitted,
                    &extra[..count + 1],
                    &core.operations,
                    cleanup,
                )
            })
        }
        .unwrap_err();
        assert_eq!(
            error.kind,
            ErrorKind::Integrity("N1 accounted reach correspondence")
        );
        drop(admitted);
        assert_eq!(owner.finish_closed().unwrap_err(), error);
        assert_eq!(retained.attempt_storage_snapshot().0, 0);
    }

    #[test]
    fn all_approved_roots_keep_exact_static_reach_rows_and_closed_authority() {
        for (root, expected) in [(2, 42), (3, 18), (4, 13), (6, 8)] {
            let retained = request(FunctionId(root));
            let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            let mut observed = false;
            lower_accounted_with(&admitted, |view| {
                if let CandidateFault::Relationships(rows) = view {
                    observed = true;
                    assert_eq!(rows.len(), expected);
                    if root == 4 {
                        assert!(rows
                            .iter()
                            .any(|row| row.operand_ordinal == 1 && row.parent_operand_arity == 2));
                    }
                }
            })
            .unwrap();
            assert!(observed);
            drop(admitted);
            owner.finish_closed().unwrap();
            assert_eq!(retained.attempt_storage_snapshot().0, 0);
        }
    }
    #[test]
    fn real_path_rejects_color_free_fact_identity_and_semantic_mutations() {
        for case in 0..21 {
            let retained = request(FunctionId(2));
            let foreign = request(FunctionId(2));
            let foreign_owner = foreign.begin_attempt(WORK, STORAGE).unwrap();
            let foreign_before = (
                foreign.attempt_snapshot(),
                foreign.attempt_storage_snapshot(),
            );
            let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            let mut reached = false;
            let error = lower_accounted_with(&admitted, |view| {
                let CandidateFault::Facts(mut rows) = view else {
                    return;
                };
                reached = true;
                assert!(rows.len() > 3);
                match case {
                    0 => {
                        rows.pop();
                    }
                    1 => rows.swap(1, 2),
                    2 => rows[1] = rows[0],
                    3 => rows[1].operation = u32::MAX,
                    4 => rows[1].function = FunctionId(6),
                    5 => rows[1].block = BasicBlockId(6),
                    6 => rows[1].origin.start += 1,
                    7 => rows[1].fuel_charge = 0,
                    8 => rows[1].returns_from_function = !rows[1].returns_from_function,
                    9 => rows[1].kind = super::super::accounted_facts::FactKind::Return,
                    10 => {
                        let child = rows
                            .iter()
                            .position(|row| row.parent_operation.is_some())
                            .unwrap();
                        rows[child].parent_operation = None;
                    }
                    11 => rows[1].request_id = foreign.identity(),
                    12 => rows[1].responsibility = Responsibility::Primitive("forged"),
                    13 => rows[1].root = FunctionId(6),
                    14 => rows[1].attempt_id = foreign_owner.identity(),
                    15 => rows[1].contract_site = None,
                    16 => {
                        rows[1].task_origin = super::super::accounted_facts::TaskOriginRule::Block
                    }
                    17 => rows[1].operand_arity = 3,
                    18 => {
                        let entry = rows
                            .iter()
                            .position(|row| {
                                matches!(
                                    row.kind,
                                    super::super::accounted_facts::FactKind::Entry {
                                        parameter: Some(_),
                                        ..
                                    }
                                )
                            })
                            .unwrap();
                        let super::super::accounted_facts::FactKind::Entry {
                            entry: block,
                            parameters,
                            ..
                        } = rows[entry].kind
                        else {
                            unreachable!()
                        };
                        rows[entry].kind = super::super::accounted_facts::FactKind::Entry {
                            entry: block,
                            parameters,
                            parameter: None,
                        };
                    }
                    19 => {
                        let row = rows
                            .iter()
                            .position(|row| {
                                matches!(
                                    row.kind,
                                    super::super::accounted_facts::FactKind::Let { .. }
                                )
                            })
                            .unwrap();
                        let super::super::accounted_facts::FactKind::Let { local, .. } =
                            rows[row].kind
                        else {
                            unreachable!()
                        };
                        rows[row].kind = super::super::accounted_facts::FactKind::Let {
                            local,
                            initializer_type: crate::hir::ExprType::Bool,
                        };
                    }
                    20 => {
                        let row = rows
                            .iter()
                            .position(|row| {
                                matches!(
                                    row.kind,
                                    super::super::accounted_facts::FactKind::CopyFieldAssign { .. }
                                )
                            })
                            .unwrap();
                        let super::super::accounted_facts::FactKind::CopyFieldAssign {
                            owner,
                            record,
                            field,
                        } = rows[row].kind
                        else {
                            unreachable!()
                        };
                        rows[row].kind = super::super::accounted_facts::FactKind::CopyFieldAssign {
                            owner,
                            record,
                            field: crate::hir::FieldId(field.0 ^ 1),
                        };
                    }
                    _ => unreachable!(),
                }
            })
            .unwrap_err();
            assert!(reached, "the mutation must reach the fact-check stage");
            assert_eq!(
                error.kind,
                ErrorKind::Integrity("N1 color-free fact correspondence")
            );
            drop(admitted);
            assert_eq!(owner.finish_closed().unwrap_err(), error);
            assert_eq!(retained.attempt_storage_snapshot().0, 0);
            assert_eq!(
                (
                    foreign.attempt_snapshot(),
                    foreign.attempt_storage_snapshot()
                ),
                foreign_before,
            );
            foreign_owner.finish_closed().unwrap();
            run_accounted_slice(&retained, WORK, STORAGE).unwrap();
        }
    }

    #[test]
    fn all_approved_roots_have_exact_static_color_free_facts_and_closed_storage() {
        for (root, expected, roles) in [
            (2, 40, (3, 5, 9, 23)),
            (3, 18, (3, 2, 3, 10)),
            (4, 13, (2, 0, 2, 9)),
            (6, 8, (2, 0, 2, 4)),
        ] {
            let retained = request(FunctionId(root));
            let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            let mut observed = false;
            lower_accounted_with(&admitted, |view| {
                if let CandidateFault::Facts(rows) = view {
                    observed = true;
                    assert_eq!(rows.len(), expected);
                    let actual = (
                        rows.iter()
                            .filter(|row| row.role == PlanRole::Entry)
                            .count(),
                        rows.iter()
                            .filter(|row| row.role == PlanRole::Statement)
                            .count(),
                        rows.iter()
                            .filter(|row| row.role == PlanRole::Terminator)
                            .count(),
                        rows.iter()
                            .filter(|row| row.role == PlanRole::Expression)
                            .count(),
                    );
                    assert_eq!(actual, roles);
                    assert!(rows.iter().any(|row| matches!(
                        row.kind,
                        super::super::accounted_facts::FactKind::Entry { .. }
                    )));
                    assert!(rows.iter().any(|row| matches!(
                        row.kind,
                        super::super::accounted_facts::FactKind::Return
                    )));
                    assert!(rows.iter().all(|row| row.request_id == retained.identity()
                        && row.attempt_id == owner.identity()
                        && row.root == FunctionId(root)));
                }
            })
            .unwrap_or_else(|error| {
                panic!("root {root}, census stage reached {observed}: {error:?}")
            });
            assert!(observed);
            drop(admitted);
            owner.finish_closed().unwrap();
            assert_eq!(retained.attempt_storage_snapshot().0, 0);
            assert_eq!(retained.attempt_snapshot().1, STORAGE);
        }
    }

    #[test]
    fn fact_buffer_exact_bytes_and_one_short_fail_at_its_allocation() {
        let root = FunctionId(2);
        let baseline = request(root);
        let owner = baseline.begin_attempt(WORK, STORAGE).unwrap();
        let admitted = super::super::admit::admit_accounted(&owner).unwrap();
        let (admission_live, admission_peak, _, _) = baseline.attempt_storage_snapshot();
        drop(admitted);
        owner.finish_closed().unwrap();
        assert!(admission_live > 0 && admission_peak >= admission_live);

        for short in [false, true] {
            let retained = request(root);
            // This component control supplies the genuine source shape
            // separately. The integrated tests construct it after issuance.
            let contract = super::super::admit::admit(retained.fixture(), root).unwrap();
            let core = lower(retained.fixture(), &contract).unwrap();
            let bytes = core.operations.len()
                * std::mem::size_of::<super::super::accounted_facts::ColorFreeFact>();
            let dummy_bytes = admission_peak - admission_live + 1;
            let exact = admission_live + dummy_bytes + bytes;
            let storage = exact - usize::from(short);
            let owner = retained.begin_attempt(WORK, storage).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            assert_eq!(retained.attempt_storage_snapshot().0, admission_live);
            // SAFETY: both buffers die before scope reconciliation on all exits.
            let result = unsafe {
                owner.with_temporary_scope(|cleanup| {
                    let mut dummy = Vec::<u8>::new();
                    cleanup.reserve_allocation(1)?;
                    owner.reserve_vec(&mut dummy, dummy_bytes, cleanup)?;
                    let facts = super::super::accounted_facts::build(
                        &admitted,
                        &core.functions,
                        &core.operations,
                        cleanup,
                    )?;
                    assert_eq!(facts.len(), core.operations.len());
                    assert_eq!(facts.capacity(), facts.len());
                    drop(facts);
                    drop(dummy);
                    Ok(())
                })
            };
            drop(admitted);
            assert_eq!(retained.attempt_storage_snapshot().0, 0);
            if short {
                let error = result.unwrap_err();
                assert_eq!(error.kind, ErrorKind::ConfiguredLimit("N1 attempt storage"));
                assert_eq!(owner.finish_closed().unwrap_err(), error);
            } else {
                result.unwrap();
                owner.finish_closed().unwrap();
            }
            assert_eq!(retained.attempt_storage_snapshot().2, storage);
        }
    }

    #[test]
    fn original_mir_fact_checker_has_an_exact_final_work_boundary() {
        let root = FunctionId(2);
        let mut paid = 0;
        for case in 0..3 {
            let retained = request(root);
            // Supplementary fact-component check. The integrated path above
            // separately proves source construction after issuance.
            let contract = super::super::admit::admit(retained.fixture(), root).unwrap();
            let core = lower(retained.fixture(), &contract).unwrap();
            let budget = match case {
                0 => WORK,
                1 => paid,
                _ => paid - 1,
            };
            let owner = retained.begin_attempt(budget, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            let mut reached_checker = false;
            let result = unsafe {
                owner.with_temporary_scope(|cleanup| {
                    let facts = super::super::accounted_facts::build(
                        &admitted,
                        &core.functions,
                        &core.operations,
                        cleanup,
                    )?;
                    reached_checker = true;
                    let result =
                        super::super::accounted_facts::validate(&admitted, &facts, cleanup);
                    drop(facts);
                    result
                })
            };
            assert!(reached_checker);
            drop(admitted);
            assert_eq!(retained.attempt_storage_snapshot().0, 0);
            if case == 2 {
                let error = result.unwrap_err();
                assert_eq!(error.kind, ErrorKind::ConfiguredLimit("N1 attempt work"));
                assert_eq!(owner.finish_closed().unwrap_err(), error);
            } else {
                result.unwrap();
                if case == 0 {
                    paid = budget - retained.attempt_snapshot().0;
                    assert!(paid > core.operations.len());
                } else {
                    assert_eq!(retained.attempt_snapshot().0, 0);
                }
                owner.finish_closed().unwrap();
            }
        }
    }

    #[test]
    fn nominal_site_multiplicity_and_capacity_columns_stay_distinct() {
        let cases = [
            (2, (66, 193, 324, 1_092, 1_675, 1_675, 1_675, 15_266), 64),
            (3, (3, 2, 3, 10, 18, 12, 14, 160), 0),
            (4, (1, 0, 1, 2, 4, 4, 4, 44), 0),
            (6, (2, 0, 2, 4, 8, 5, 6, 69), 0),
        ];
        for (root, expected, decision_count) in cases {
            let retained = request(FunctionId(root));
            let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            let mut observed = false;
            lower_accounted_with(&admitted, |view| {
                if let CandidateFault::Census(census) = view {
                    observed = true;
                    let totals = &*census.totals;
                    assert_eq!(
                        (
                            totals.entries,
                            totals.statements,
                            totals.terminators,
                            totals.expressions,
                            totals.reached,
                            totals.completed,
                            totals.conservative_complete,
                            totals.event_envelope
                        ),
                        expected
                    );
                    assert_eq!(census.decisions.len(), decision_count);
                    if root == 2 {
                        assert_eq!(census.decisions.iter().filter(|d| d.inner_true).count(), 2);
                        assert_eq!(
                            census.decisions.iter().filter(|d| !d.inner_true).count(),
                            62
                        );
                    }
                    assert_eq!(*census.request_id, retained.identity());
                    assert_eq!(*census.attempt_id, owner.identity());
                }
            })
            .unwrap();
            assert!(observed);
            drop(admitted);
            owner.finish_closed().unwrap();
            assert_eq!(retained.attempt_storage_snapshot().0, 0);
            assert_eq!(retained.attempt_snapshot().1, STORAGE);
        }
    }

    #[test]
    fn real_path_rejects_nominal_site_path_and_bound_mutations() {
        for case in 0..16 {
            let root = match case {
                10 | 11 | 14 => 3,
                12 => 4,
                13 | 15 => 6,
                _ => 2,
            };
            let retained = request(FunctionId(root));
            let foreign = request(FunctionId(root));
            let foreign_owner = foreign.begin_attempt(WORK, STORAGE).unwrap();
            let foreign_before = (
                foreign.attempt_snapshot(),
                foreign.attempt_storage_snapshot(),
            );
            let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            let mut observed = false;
            let error = lower_accounted_with(&admitted, |view| {
                let CandidateFault::Census(mut census) = view else {
                    return;
                };
                observed = true;
                match case {
                    0 => {
                        census.rows.pop();
                    }
                    1 => census.rows.swap(1, 2),
                    2 => census.rows[1] = census.rows[0],
                    3 => census.rows[1].operation = u32::MAX,
                    4 => census.rows[1].function = FunctionId(6),
                    5 => census.rows[1].completed = 0,
                    6 => census.decisions[0].selected_inner = BasicBlockId(5),
                    7 => census.decisions.swap(0, 1),
                    8 => census.totals.reached -= 1,
                    9 => *census.request_id = foreign.identity(),
                    10 => {
                        let complete = census
                            .rows
                            .iter()
                            .position(|row| row.completed == 1)
                            .unwrap();
                        let terminal = census
                            .rows
                            .iter()
                            .position(|row| row.reached == 1 && row.completed == 0)
                            .unwrap();
                        census.rows[complete].completed = 0;
                        census.rows[terminal].completed = 1;
                    }
                    11 => census.totals.completed = census.totals.conservative_complete,
                    12 => {
                        let skipped = census.rows.iter().position(|row| row.reached == 0).unwrap();
                        census.rows[skipped].reached = 1;
                        census.rows[skipped].completed = 1;
                    }
                    13 => census.totals.completed = census.totals.conservative_complete,
                    14 => census.totals.event_envelope = 158,
                    15 => census.totals.event_envelope = 68,
                    _ => unreachable!(),
                }
            })
            .unwrap_err();
            assert!(observed, "mutation must reach the nominal checker");
            let expected = if case == 9 {
                "N1 foreign nominal census"
            } else {
                "N1 accounted nominal census"
            };
            assert_eq!(error.kind, ErrorKind::Integrity(expected));
            drop(admitted);
            assert_eq!(owner.finish_closed().unwrap_err(), error);
            assert_eq!(retained.attempt_storage_snapshot().0, 0);
            assert_eq!(
                (
                    foreign.attempt_snapshot(),
                    foreign.attempt_storage_snapshot()
                ),
                foreign_before
            );
            foreign_owner.finish_closed().unwrap();
            run_accounted_slice(&retained, WORK, STORAGE).unwrap();
        }
    }

    #[test]
    fn nominal_census_buffers_reconcile_exact_and_one_byte_short_storage() {
        let root = FunctionId(2);
        let baseline = request(root);
        let owner = baseline.begin_attempt(WORK, STORAGE).unwrap();
        let admitted = super::super::admit::admit_accounted(&owner).unwrap();
        let (admission_live, admission_peak, _, _) = baseline.attempt_storage_snapshot();
        drop(admitted);
        owner.finish_closed().unwrap();

        for short in [false, true] {
            let retained = request(root);
            // Supplementary component pressure: these source-shaped core
            // objects are prepared outside the attempt only for this test.
            let contract = super::super::admit::admit(retained.fixture(), root).unwrap();
            let core = lower(retained.fixture(), &contract).unwrap();
            let fact_bytes = core.operations.len()
                * std::mem::size_of::<super::super::accounted_facts::ColorFreeFact>();
            let decision_bytes =
                64 * std::mem::size_of::<super::super::accounted_census::ComputeDecision>();
            let row_bytes = core.operations.len()
                * std::mem::size_of::<super::super::accounted_census::NominalCount>();
            let dummy_bytes = admission_peak - admission_live + 1;
            let exact = admission_live + dummy_bytes + fact_bytes + decision_bytes + row_bytes;
            let storage = exact - usize::from(short);
            let owner = retained.begin_attempt(WORK, storage).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            assert_eq!(retained.attempt_storage_snapshot().0, admission_live);
            // SAFETY: dummy, facts, and census remain local and are destroyed
            // before the attempt's scope reconciles their actual storage.
            let result = unsafe {
                owner.with_temporary_scope(|cleanup| {
                    let mut dummy = Vec::<u8>::new();
                    cleanup.reserve_allocation(1)?;
                    owner.reserve_vec(&mut dummy, dummy_bytes, cleanup)?;
                    let facts = super::super::accounted_facts::build(
                        &admitted,
                        &core.functions,
                        &core.operations,
                        cleanup,
                    )?;
                    let census = super::super::accounted_census::build(
                        &admitted,
                        &core.functions,
                        &core.operations,
                        &facts,
                        cleanup,
                    )?;
                    assert_eq!(census.rows.capacity(), census.rows.len());
                    assert_eq!(census.decisions.capacity(), 64);
                    assert_eq!(
                        retained.attempt_storage_snapshot().0,
                        admission_live + dummy_bytes + fact_bytes + decision_bytes + row_bytes
                    );
                    drop(census);
                    drop(facts);
                    drop(dummy);
                    Ok(())
                })
            };
            drop(admitted);
            assert_eq!(retained.attempt_storage_snapshot().0, 0);
            if short {
                let error = result.unwrap_err();
                assert_eq!(error.kind, ErrorKind::ConfiguredLimit("N1 attempt storage"));
                assert_eq!(owner.finish_closed().unwrap_err(), error);
            } else {
                result.unwrap();
                owner.finish_closed().unwrap();
            }
            assert_eq!(retained.attempt_storage_snapshot().2, storage);
        }
    }

    #[test]
    fn original_mir_nominal_checker_has_an_exact_final_work_boundary() {
        let root = FunctionId(2);
        let mut paid = 0;
        for case in 0..3 {
            let retained = request(root);
            // Supplementary component boundary; integrated construction
            // separately traverses the genuine core after issuance.
            let contract = super::super::admit::admit(retained.fixture(), root).unwrap();
            let core = lower(retained.fixture(), &contract).unwrap();
            let budget = match case {
                0 => WORK,
                1 => paid,
                _ => paid - 1,
            };
            let owner = retained.begin_attempt(budget, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            let mut reached_checker = false;
            let result = unsafe {
                // SAFETY: the fact and census owners die within this scope.
                owner.with_temporary_scope(|cleanup| {
                    let facts = super::super::accounted_facts::build(
                        &admitted,
                        &core.functions,
                        &core.operations,
                        cleanup,
                    )?;
                    let census = super::super::accounted_census::build(
                        &admitted,
                        &core.functions,
                        &core.operations,
                        &facts,
                        cleanup,
                    )?;
                    reached_checker = true;
                    let result =
                        super::super::accounted_census::validate(&admitted, &census, cleanup);
                    drop(census);
                    drop(facts);
                    result
                })
            };
            assert!(reached_checker);
            drop(admitted);
            assert_eq!(retained.attempt_storage_snapshot().0, 0);
            if case == 2 {
                let error = result.unwrap_err();
                assert_eq!(error.kind, ErrorKind::ConfiguredLimit("N1 attempt work"));
                assert_eq!(owner.finish_closed().unwrap_err(), error);
            } else {
                result.unwrap();
                if case == 0 {
                    paid = budget - retained.attempt_snapshot().0;
                    assert!(paid > core.operations.len());
                } else {
                    assert_eq!(retained.attempt_snapshot().0, 0);
                }
                owner.finish_closed().unwrap();
            }
        }
    }

    #[test]
    fn ordered_nominal_source_reaches_keep_path_and_activation_identities() {
        for (root, reached, completed, activations) in [
            (2, 1_675, 1_675, 66),
            (3, 18, 12, 3),
            (4, 4, 4, 1),
            (6, 8, 5, 2),
        ] {
            let retained = request(FunctionId(root));
            let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            let mut observed = false;
            lower_accounted_with(&admitted, |view| {
                if let CandidateFault::Ordered(table) = view {
                    observed = true;
                    assert_eq!(table.rows.len(), reached);
                    assert_eq!(
                        table.rows.iter().filter(|row| row.completed).count(),
                        completed
                    );
                    assert_eq!(
                        table.rows.iter().map(|row| row.activation).max(),
                        Some(activations - 1)
                    );
                    assert!(table.rows.iter().enumerate().all(|(index, row)| {
                        row.ordinal as usize == index
                            && row.predecessor == (index as u32).checked_sub(1)
                            && row.request_id == retained.identity()
                            && row.attempt_id == owner.identity()
                    }));
                    if root == 2 {
                        let inner =
                            |row: &&super::super::accounted_occurrences::NominalOccurrence| {
                                row.function == FunctionId(2)
                                    && row.block == BasicBlockId(2)
                                    && row.role == PlanRole::Terminator
                            };
                        assert_eq!(table.rows.iter().filter(inner).count(), 64);
                        assert_eq!(
                            table
                                .rows
                                .iter()
                                .filter(inner)
                                .filter(|row| row.selected_successor == Some(BasicBlockId(4)))
                                .count(),
                            2
                        );
                        assert_eq!(
                            table
                                .rows
                                .iter()
                                .filter(inner)
                                .filter(|row| row.selected_successor == Some(BasicBlockId(5)))
                                .count(),
                            62
                        );
                    }
                    if root == 4 {
                        assert!(table.rows.iter().all(|row| row.function != FunctionId(1)));
                    }
                }
            })
            .unwrap_or_else(|error| panic!("root {root}: {error:?}"));
            assert!(observed);
            drop(admitted);
            owner.finish_closed().unwrap();
            assert_eq!(retained.attempt_storage_snapshot().0, 0);
            assert_eq!(retained.attempt_snapshot().1, STORAGE);
        }
    }

    #[test]
    fn ordered_nominal_checker_rejects_identity_path_and_completion_swaps() {
        for case in 0..17 {
            let root = if case == 15 {
                3
            } else if case == 16 {
                4
            } else {
                2
            };
            let retained = request(FunctionId(root));
            let foreign = request(FunctionId(root));
            let foreign_owner = foreign.begin_attempt(WORK, STORAGE).unwrap();
            let foreign_before = (
                foreign.attempt_snapshot(),
                foreign.attempt_storage_snapshot(),
            );
            let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            let mut observed = false;
            let error = lower_accounted_with(&admitted, |view| {
                let CandidateFault::Ordered(mut table) = view else {
                    return;
                };
                observed = true;
                match case {
                    0 => {
                        table.rows.pop();
                    }
                    1 => table.rows.swap(2, 3),
                    2 => table.rows[2] = table.rows[1],
                    3 => table.rows[2].operation = u32::MAX,
                    4 => table.rows[2].activation = u32::MAX,
                    5 => table.rows[2].lexical_parent = None,
                    6 => table.rows[2].predecessor = None,
                    7 => table.rows[2].loop_iteration = Some(63),
                    8 => {
                        let branch = table
                            .rows
                            .iter()
                            .position(|row| {
                                row.function == FunctionId(2)
                                    && row.block == BasicBlockId(2)
                                    && row.role == PlanRole::Terminator
                            })
                            .unwrap();
                        table.rows[branch].selected_successor = Some(BasicBlockId(5));
                    }
                    9 => table.rows[2].completed = false,
                    10 => table.rows[2].origin.start += 1,
                    11 => table.rows[2].function = FunctionId(6),
                    12 => table.rows[2].contract_site = None,
                    13 => table.rows[2].request_id = foreign.identity(),
                    14 => *table.request_id = foreign.identity(),
                    15 => {
                        let done = table.rows.iter().position(|row| row.completed).unwrap();
                        let terminal = table.rows.iter().position(|row| !row.completed).unwrap();
                        table.rows[done].completed = false;
                        table.rows[terminal].completed = true;
                    }
                    16 => table.rows[3].operation = table.rows[2].operation,
                    _ => unreachable!(),
                }
            })
            .unwrap_err();
            assert!(observed);
            let expected = if case == 14 {
                "N1 foreign ordered occurrence"
            } else {
                "N1 ordered nominal occurrence"
            };
            assert_eq!(error.kind, ErrorKind::Integrity(expected));
            drop(admitted);
            assert_eq!(owner.finish_closed().unwrap_err(), error);
            assert_eq!(retained.attempt_storage_snapshot().0, 0);
            assert_eq!(
                (
                    foreign.attempt_snapshot(),
                    foreign.attempt_storage_snapshot()
                ),
                foreign_before
            );
            foreign_owner.finish_closed().unwrap();
            run_accounted_slice(&retained, WORK, STORAGE).unwrap();
        }
    }

    #[test]
    fn ordered_occurrence_buffer_exact_and_one_byte_short_storage() {
        let root = FunctionId(2);
        let baseline = request(root);
        let owner = baseline.begin_attempt(WORK, STORAGE).unwrap();
        let admitted = super::super::admit::admit_accounted(&owner).unwrap();
        let (admission_live, admission_peak, _, _) = baseline.attempt_storage_snapshot();
        drop(admitted);
        owner.finish_closed().unwrap();

        for short in [false, true] {
            let retained = request(root);
            // Component pressure uses unmetered source shape solely as a
            // fixture; the integrated entry constructs it after issuance.
            let contract = super::super::admit::admit(retained.fixture(), root).unwrap();
            let core = lower(retained.fixture(), &contract).unwrap();
            let count = core.operations.len();
            let bytes = count * std::mem::size_of::<super::super::accounted_facts::ColorFreeFact>()
                + 64 * std::mem::size_of::<super::super::accounted_census::ComputeDecision>()
                + count * std::mem::size_of::<super::super::accounted_census::NominalCount>()
                + 1_675
                    * std::mem::size_of::<super::super::accounted_occurrences::NominalOccurrence>();
            let dummy_bytes = admission_peak - admission_live + 1;
            let exact = admission_live + dummy_bytes + bytes;
            let storage = exact - usize::from(short);
            let owner = retained.begin_attempt(WORK, storage).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            let result = unsafe {
                // SAFETY: all four owned buffers and the source Contract die
                // before their original attempt scopes release live storage.
                owner.with_temporary_scope(|cleanup| {
                    let mut dummy = Vec::<u8>::new();
                    cleanup.reserve_allocation(1)?;
                    owner.reserve_vec(&mut dummy, dummy_bytes, cleanup)?;
                    let facts = super::super::accounted_facts::build(
                        &admitted,
                        &core.functions,
                        &core.operations,
                        cleanup,
                    )?;
                    let census = super::super::accounted_census::build(
                        &admitted,
                        &core.functions,
                        &core.operations,
                        &facts,
                        cleanup,
                    )?;
                    let ordered = super::super::accounted_occurrences::build(
                        &admitted, &facts, &census, cleanup,
                    )?;
                    assert_eq!(ordered.rows.len(), 1_675);
                    assert_eq!(ordered.rows.capacity(), ordered.rows.len());
                    assert_eq!(retained.attempt_storage_snapshot().0, exact);
                    drop(ordered);
                    drop(census);
                    drop(facts);
                    drop(dummy);
                    Ok(())
                })
            };
            drop(admitted);
            assert_eq!(retained.attempt_storage_snapshot().0, 0);
            if short {
                let error = result.unwrap_err();
                assert_eq!(error.kind, ErrorKind::ConfiguredLimit("N1 attempt storage"));
                assert_eq!(owner.finish_closed().unwrap_err(), error);
            } else {
                result.unwrap();
                owner.finish_closed().unwrap();
            }
            assert_eq!(retained.attempt_storage_snapshot().2, storage);
        }
    }

    #[test]
    fn initial_machine_task_prefix_binds_lifo_work_and_closed_storage() {
        use super::super::accounted_machine_prefix::{PrefixGate, PrefixPhase, QueueAction};
        for (root, rows, final_storage, is_let) in [
            (2, 11, 560, true),
            (3, 11, 560, true),
            (4, 8, 360, false),
            (6, 8, 360, false),
        ] {
            let retained = request(FunctionId(root));
            let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            let mut observed = false;
            lower_accounted_with(&admitted, |view| {
                let CandidateFault::Machine(table) = view else {
                    return;
                };
                observed = true;
                assert_eq!(table.len(), rows);
                assert_eq!(table[0].phase, PrefixPhase::EntryFuel);
                assert_eq!(table[1].phase, PrefixPhase::EntryDepth);
                assert_eq!(table[2].phase, PrefixPhase::FrameReserve);
                assert_eq!(table[3].phase, PrefixPhase::QueueRootDrive);
                assert_eq!(table[4].phase, PrefixPhase::PopRootDrive);
                assert_eq!(table[5].phase, PrefixPhase::FirstSiteFuel);
                assert_eq!(table[0].steps, 1);
                assert_eq!(table[5].steps, 2);
                assert_eq!(table[2].storage, 88);
                assert_eq!(table[3].storage, 224);
                assert!(table[4].queue.iter().all(Option::is_none));
                assert_eq!(table[4].queue_capacity, 1);
                if is_let {
                    assert_eq!(table[6].phase, PrefixPhase::QueueContinueDrive);
                    assert_eq!(table[6].statement_cursor, 1);
                    assert_eq!(table[6].queue[0].unwrap().action, QueueAction::Drive);
                    assert_eq!(table[7].phase, PrefixPhase::SlotReserve);
                    assert_eq!(table[7].gate, Some(PrefixGate::Storage));
                    assert_eq!(table[7].storage, 288);
                    assert_eq!(table[8].phase, PrefixPhase::SlotUninitialized);
                    assert_eq!(table[9].phase, PrefixPhase::QueueCommit);
                    assert_eq!(table[9].storage, 424);
                    assert_eq!(table[10].queue[0].unwrap().action, QueueAction::Drive);
                    assert_eq!(table[10].queue[1].unwrap().action, QueueAction::Commit);
                    assert_eq!(table[10].queue[2].unwrap().action, QueueAction::Eval);
                } else {
                    assert_eq!(table[6].phase, PrefixPhase::QueueReturn);
                    assert_eq!(table[6].queue[0].unwrap().action, QueueAction::Return);
                    assert_eq!(table[7].queue[1].unwrap().action, QueueAction::Eval);
                    assert_eq!(table[7].statement_cursor, 0);
                }
                assert_eq!(table.last().unwrap().phase, PrefixPhase::QueueEval);
                assert_eq!(table.last().unwrap().storage, final_storage);
                assert!(table
                    .iter()
                    .all(|row| row.queue.iter().flatten().all(|task| task.request_id
                        == retained.identity()
                        && task.attempt_id == owner.identity()
                        && task.root == FunctionId(root)
                        && task.frame == 0)));
            })
            .unwrap();
            assert!(observed);
            drop(admitted);
            owner.finish_closed().unwrap();
            assert_eq!(retained.attempt_storage_snapshot().0, 0);
            assert_eq!(retained.attempt_snapshot().1, STORAGE);
            run_accounted_slice(&retained, WORK, STORAGE).unwrap();
        }
    }

    #[test]
    fn original_machine_task_checker_rejects_order_identity_gate_and_capacity_faults() {
        use super::super::accounted_machine_prefix::{PrefixGate, PrefixPhase, QueueAction};
        for case in 0..20 {
            let retained = request(FunctionId(2));
            let foreign = request(FunctionId(2));
            let foreign_owner = foreign.begin_attempt(WORK, STORAGE).unwrap();
            let foreign_before = (
                foreign.attempt_snapshot(),
                foreign.attempt_storage_snapshot(),
            );
            let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            let mut reached = false;
            let error = lower_accounted_with(&admitted, |view| {
                let CandidateFault::Machine(mut table) = view else {
                    return;
                };
                reached = true;
                match case {
                    0 => {
                        table.pop();
                    }
                    1 => table.swap(3, 4),
                    2 => table[3] = table[2],
                    3 => table[6].phase = PrefixPhase::SlotReserve,
                    4 => table[6].operation = u32::MAX,
                    5 => table[6].occurrence = u32::MAX,
                    6 => table[6].origin.start += 1,
                    7 => table[10].expression = None,
                    8 => table[6].queue[0].as_mut().unwrap().action = QueueAction::Commit,
                    9 => table[9].queue[1].as_mut().unwrap().frame = 2,
                    10 => table[10].queue[2].as_mut().unwrap().request_id = foreign.identity(),
                    11 => {
                        table[10].queue[2].as_mut().unwrap().attempt_id = foreign_owner.identity()
                    }
                    12 => table[10].queue[2].as_mut().unwrap().root = FunctionId(6),
                    13 => table[7].gate = Some(PrefixGate::Fuel),
                    14 => table[9].queue_capacity = 1,
                    15 => table[5].steps = 1,
                    16 => table[7].storage -= 1,
                    17 => table[6].statement_cursor = 0,
                    18 => table[8].slot_count = 0,
                    19 => table[2].frame_count = 0,
                    _ => unreachable!(),
                }
            })
            .unwrap_err();
            assert!(reached, "case {case} failed at an earlier stage");
            assert_eq!(
                error.kind,
                ErrorKind::Integrity("N1 original machine-task prefix")
            );
            drop(admitted);
            assert_eq!(owner.finish_closed().unwrap_err(), error);
            assert_eq!(retained.attempt_storage_snapshot().0, 0);
            assert_eq!(
                (
                    foreign.attempt_snapshot(),
                    foreign.attempt_storage_snapshot()
                ),
                foreign_before
            );
            foreign_owner.finish_closed().unwrap();
            run_accounted_slice(&retained, WORK, STORAGE).unwrap();
        }
    }

    #[test]
    fn initial_machine_prefix_final_checker_work_and_owned_storage_are_bounded() {
        let root = FunctionId(2);
        let baseline = request(root);
        run_accounted_slice(&baseline, WORK, STORAGE).unwrap();
        let paid_work = WORK - baseline.attempt_snapshot().0;
        let peak = baseline.attempt_storage_snapshot().1;
        assert!(paid_work > 1 && peak > 1);

        let exact = request(root);
        run_accounted_slice(&exact, paid_work, peak).unwrap();
        assert_eq!(exact.attempt_snapshot(), (0, peak, false, true));
        assert_eq!(exact.attempt_storage_snapshot().0, 0);
        let short_work = request(root);
        let owner = short_work.begin_attempt(paid_work - 1, peak).unwrap();
        let admitted = super::super::admit::admit_accounted(&owner).unwrap();
        let mut reached_machine = false;
        let error = lower_accounted_with(&admitted, |view| {
            reached_machine |= matches!(view, CandidateFault::Machine(_));
        })
        .unwrap_err();
        assert!(
            reached_machine,
            "short work failed before the machine checker"
        );
        assert_eq!(error.kind, ErrorKind::ConfiguredLimit("N1 attempt work"));
        drop(admitted);
        assert_eq!(owner.finish_closed().unwrap_err(), error);
        assert_eq!(short_work.attempt_storage_snapshot().0, 0);

        // The integrated peak can occur during admission's temporary second
        // Contract, so its one-byte-short neighbor need not reach this buffer.
        // Isolate the later buffer with a source-shaped core and a paid padding
        // owner. This is component pressure, not an end-to-end admission claim.
        let probe = request(root);
        let probe_owner = probe.begin_attempt(WORK, STORAGE).unwrap();
        let probe_admitted = super::super::admit::admit_accounted(&probe_owner).unwrap();
        let (admission_live, admission_peak, _, _) = probe.attempt_storage_snapshot();
        drop(probe_admitted);
        probe_owner.finish_closed().unwrap();
        let dummy_bytes = admission_peak - admission_live + 1;
        for short in [false, true] {
            let retained = request(root);
            let contract = super::super::admit::admit(retained.fixture(), root).unwrap();
            let core = lower(retained.fixture(), &contract).unwrap();
            let count = core.operations.len();
            let table_bytes = count
                * std::mem::size_of::<super::super::accounted_facts::ColorFreeFact>()
                + count * std::mem::size_of::<super::super::accounted_census::NominalCount>()
                + 64 * std::mem::size_of::<super::super::accounted_census::ComputeDecision>()
                + 1_675
                    * std::mem::size_of::<super::super::accounted_occurrences::NominalOccurrence>()
                + 11 * std::mem::size_of::<super::super::accounted_machine_prefix::PrefixRow>();
            let storage = admission_live + dummy_bytes + table_bytes - usize::from(short);
            let owner = retained.begin_attempt(WORK, storage).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            let mut reached_buffer = false;
            let result = unsafe {
                // SAFETY: every owner below is destroyed before scope return.
                owner.with_temporary_scope(|cleanup| {
                    let mut padding = Vec::<u8>::new();
                    cleanup.reserve_allocation(1)?;
                    owner.reserve_vec(&mut padding, dummy_bytes, cleanup)?;
                    let facts = super::super::accounted_facts::build(
                        &admitted,
                        &core.functions,
                        &core.operations,
                        cleanup,
                    )?;
                    let census = super::super::accounted_census::build(
                        &admitted,
                        &core.functions,
                        &core.operations,
                        &facts,
                        cleanup,
                    )?;
                    let ordered = super::super::accounted_occurrences::build(
                        &admitted, &facts, &census, cleanup,
                    )?;
                    reached_buffer = true;
                    let result = super::super::accounted_machine_prefix::build(
                        &admitted,
                        &core.functions,
                        &facts,
                        &ordered,
                        cleanup,
                    );
                    drop(ordered);
                    drop(census);
                    drop(facts);
                    drop(padding);
                    result.map(|machine| {
                        drop(machine);
                    })
                })
            };
            assert!(reached_buffer, "one-byte shortage reached an earlier table");
            drop(admitted);
            assert_eq!(retained.attempt_storage_snapshot().0, 0);
            if short {
                let error = result.unwrap_err();
                assert_eq!(error.kind, ErrorKind::ConfiguredLimit("N1 attempt storage"));
                assert_eq!(owner.finish_closed().unwrap_err(), error);
            } else {
                result.unwrap();
                owner.finish_closed().unwrap();
            }
        }
    }

    #[test]
    fn initial_machine_cut_classes_preserve_failed_gate_state_without_future_work() {
        use super::super::accounted_machine_cuts::CutDimension;
        use super::super::accounted_machine_prefix::{PrefixGate, PrefixPhase, QueueAction};
        for (root, expected) in [
            (
                2,
                &[
                    (1, 87, PrefixPhase::FrameReserve, 88),
                    (88, 223, PrefixPhase::QueueRootDrive, 224),
                    (224, 287, PrefixPhase::SlotReserve, 288),
                    (288, 423, PrefixPhase::QueueCommit, 424),
                    (424, 559, PrefixPhase::QueueEval, 560),
                ][..],
            ),
            (
                3,
                &[
                    (1, 87, PrefixPhase::FrameReserve, 88),
                    (88, 223, PrefixPhase::QueueRootDrive, 224),
                    (224, 287, PrefixPhase::SlotReserve, 288),
                    (288, 423, PrefixPhase::QueueCommit, 424),
                    (424, 559, PrefixPhase::QueueEval, 560),
                ][..],
            ),
            (
                4,
                &[
                    (1, 87, PrefixPhase::FrameReserve, 88),
                    (88, 223, PrefixPhase::QueueRootDrive, 224),
                    (224, 359, PrefixPhase::QueueEval, 360),
                ][..],
            ),
            (
                6,
                &[
                    (1, 87, PrefixPhase::FrameReserve, 88),
                    (88, 223, PrefixPhase::QueueRootDrive, 224),
                    (224, 359, PrefixPhase::QueueEval, 360),
                ][..],
            ),
        ] {
            let retained = request(FunctionId(root));
            let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            let mut observed = false;
            lower_accounted_with(&admitted, |view| {
                let CandidateFault::InitialCuts(table) = view else {
                    return;
                };
                observed = true;
                assert_eq!(table.len(), expected.len() + 3);
                assert_eq!(
                    (
                        table[0].dimension,
                        table[0].inclusive_min,
                        table[0].inclusive_max,
                        table[0].failed_at
                    ),
                    (CutDimension::Fuel, 1, 1, Some(PrefixPhase::FirstSiteFuel))
                );
                assert_eq!(table[0].committed.queue, [None; 3]);
                assert_eq!(table[0].committed.queue_capacity, 1);
                assert_eq!(table[0].committed.frame_count, 1);
                assert_eq!(table[1].dimension, CutDimension::Fuel);
                assert_eq!(table[1].inclusive_min, 2);
                assert_eq!(table[1].failed_at, None);
                for (position, &(lo, hi, phase, prospective)) in expected.iter().enumerate() {
                    let row = &table[position + 2];
                    assert_eq!(row.dimension, CutDimension::WorkingStorage);
                    assert_eq!((row.inclusive_min, row.inclusive_max), (lo, hi));
                    assert_eq!(row.representative, lo);
                    assert_eq!(row.failed_at, Some(phase));
                    assert_eq!(row.failed_gate, Some(PrefixGate::Storage));
                    assert_eq!(row.prospective, prospective);
                    assert!(row.committed.storage < prospective);
                    if phase == PrefixPhase::SlotReserve {
                        assert_eq!(row.committed.statement_cursor, 1);
                        assert_eq!(row.committed.slot_count, 0);
                        assert_eq!(row.committed.queue[0].unwrap().action, QueueAction::Drive);
                        assert!(row.committed.queue[1].is_none());
                    }
                    if phase == PrefixPhase::QueueEval && root <= 3 {
                        assert_eq!(row.committed.queue[1].unwrap().action, QueueAction::Commit);
                        assert!(row.committed.queue[2].is_none());
                    }
                }
                let success = table.last().unwrap();
                assert_eq!(success.dimension, CutDimension::WorkingStorage);
                assert_eq!(success.inclusive_min, expected.last().unwrap().3);
                assert_eq!(success.failed_at, None);
                assert_eq!(success.committed.storage, success.inclusive_min);
            })
            .unwrap();
            assert!(observed);
            drop(admitted);
            owner.finish_closed().unwrap();
            assert_eq!(retained.attempt_storage_snapshot().0, 0);
            run_accounted_slice(&retained, WORK, STORAGE).unwrap();
        }
    }

    #[test]
    fn original_initial_cut_checker_rejects_bounds_gates_queue_and_foreign_rows() {
        use super::super::accounted_machine_cuts::CutDimension;
        use super::super::accounted_machine_prefix::{PrefixGate, PrefixPhase, QueueAction};
        for case in 0..18 {
            let retained = request(FunctionId(2));
            let foreign = request(FunctionId(2));
            let foreign_owner = foreign.begin_attempt(WORK, STORAGE).unwrap();
            let foreign_before = (
                foreign.attempt_snapshot(),
                foreign.attempt_storage_snapshot(),
            );
            let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            let mut reached = false;
            let error = lower_accounted_with(&admitted, |view| {
                let CandidateFault::InitialCuts(mut rows) = view else {
                    return;
                };
                reached = true;
                match case {
                    0 => {
                        rows.pop();
                    }
                    1 => rows.swap(3, 4),
                    2 => rows[4] = rows[3],
                    3 => rows[4].dimension = CutDimension::Fuel,
                    4 => rows[4].inclusive_min += 1,
                    5 => rows[4].inclusive_max += 1,
                    6 => rows[4].representative += 1,
                    7 => rows[4].failed_at = Some(PrefixPhase::QueueCommit),
                    8 => rows[4].failed_gate = Some(PrefixGate::Fuel),
                    9 => rows[4].failed_origin.as_mut().unwrap().start += 1,
                    10 => rows[4].prospective += 1,
                    11 => rows[4].committed.queue[0].as_mut().unwrap().action = QueueAction::Return,
                    12 => {
                        rows[4].committed.queue[0].as_mut().unwrap().request_id = foreign.identity()
                    }
                    13 => {
                        rows[4].committed.queue[0].as_mut().unwrap().attempt_id =
                            foreign_owner.identity()
                    }
                    14 => rows[4].committed.statement_cursor = 0,
                    15 => rows[4].committed.slot_count = 1,
                    16 => rows[4].committed.storage += 1,
                    17 => rows[0].committed.steps += 1,
                    _ => unreachable!(),
                }
            })
            .unwrap_err();
            assert!(reached, "case {case} failed before cut validation");
            assert_eq!(
                error.kind,
                ErrorKind::Integrity("N1 original initial-cut partition")
            );
            drop(admitted);
            assert_eq!(owner.finish_closed().unwrap_err(), error);
            assert_eq!(retained.attempt_storage_snapshot().0, 0);
            assert_eq!(
                (
                    foreign.attempt_snapshot(),
                    foreign.attempt_storage_snapshot()
                ),
                foreign_before
            );
            foreign_owner.finish_closed().unwrap();
            run_accounted_slice(&retained, WORK, STORAGE).unwrap();
        }
    }

    #[test]
    fn next_machine_segment_preserves_lifo_child_order_and_callee_entry() {
        use super::super::accounted_machine_next::{NextPhase, NextTaskKind};
        for (root, rows, frames, storage) in [
            (2, 9, 2, 648),
            (3, 9, 2, 648),
            (4, 5, 1, 496),
            (6, 15, 2, 720),
        ] {
            let retained = request(FunctionId(root));
            let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            let mut observed = false;
            lower_accounted_with(&admitted, |view| {
                let CandidateFault::NextMachine(table) = view else {
                    return;
                };
                observed = true;
                assert_eq!(table.len(), rows, "root {root}");
                assert_eq!(table[0].phase, NextPhase::PopInitialEval);
                assert_eq!(table[1].phase, NextPhase::EvalFuel);
                assert_eq!(table[2].phase, NextPhase::ExpressionDepth);
                assert_eq!(table[0].steps, 2);
                assert_eq!(table[1].steps, 3);
                assert_eq!(table.last().unwrap().frame_count, frames);
                assert_eq!(table.last().unwrap().storage, storage);
                if root == 6 {
                    assert_eq!(table[4].phase, NextPhase::QueueRight);
                    assert_eq!(table[5].phase, NextPhase::QueueLeft);
                    assert_eq!(table[5].queue[2].unwrap().kind, NextTaskKind::Eval);
                    assert_eq!(table[5].queue[3].unwrap().kind, NextTaskKind::Eval);
                    assert_ne!(
                        table[5].queue[2].unwrap().operation,
                        table[5].queue[3].unwrap().operation
                    );
                    assert_eq!(table.last().unwrap().phase, NextPhase::QueueCalleeDrive);
                    assert_eq!(
                        table.last().unwrap().queue[3].unwrap().kind,
                        NextTaskKind::Drive
                    );
                    assert_eq!(table.last().unwrap().queue[3].unwrap().frame, 1);
                    assert_eq!(table.last().unwrap().steps, 5);
                } else if root == 4 {
                    assert_eq!(table[3].phase, NextPhase::QueueShortCircuit);
                    assert_eq!(table[4].phase, NextPhase::QueueLeft);
                    assert_eq!(table[4].queue[1].unwrap().kind, NextTaskKind::ShortCircuit);
                    assert_eq!(table[4].queue[2].unwrap().kind, NextTaskKind::Eval);
                    assert!(table[4].queue[3].is_none());
                    assert_eq!(table[4].queue[2].unwrap().depth, 2);
                    assert_eq!(table.last().unwrap().steps, 3);
                } else {
                    assert_eq!(table[3].phase, NextPhase::QueueInvoke);
                    assert_eq!(table[5].phase, NextPhase::EntryFuel);
                    assert_eq!(table[7].phase, NextPhase::FrameReserve);
                    assert_eq!(table[8].phase, NextPhase::QueueCalleeDrive);
                    assert_eq!(table[8].queue[0].unwrap().kind, NextTaskKind::Drive);
                    assert_eq!(table[8].queue[1].unwrap().kind, NextTaskKind::Commit);
                    assert_eq!(table[8].queue[2].unwrap().kind, NextTaskKind::Drive);
                    assert_eq!(table[8].queue[2].unwrap().frame, 1);
                    assert_eq!(table[8].steps, 4);
                }
                assert!(table
                    .iter()
                    .all(|row| row
                        .queue
                        .iter()
                        .flatten()
                        .all(|task| task.request_id == retained.identity()
                            && task.attempt_id == owner.identity()
                            && task.root == FunctionId(root))));
            })
            .unwrap();
            assert!(observed);
            drop(admitted);
            owner.finish_closed().unwrap();
            assert_eq!(retained.attempt_storage_snapshot().0, 0);
            run_accounted_slice(&retained, WORK, STORAGE).unwrap();
        }
    }

    #[test]
    fn original_next_machine_checker_rejects_count_preserving_task_and_gate_swaps() {
        use super::super::accounted_machine_next::{NextGate, NextPhase, NextTaskKind};
        for case in 0..19 {
            let root = if case == 17 {
                6
            } else if case == 18 {
                4
            } else {
                2
            };
            let retained = request(FunctionId(root));
            let foreign = request(FunctionId(root));
            let foreign_owner = foreign.begin_attempt(WORK, STORAGE).unwrap();
            let foreign_before = (
                foreign.attempt_snapshot(),
                foreign.attempt_storage_snapshot(),
            );
            let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            let mut reached = false;
            let error = lower_accounted_with(&admitted, |view| {
                let CandidateFault::NextMachine(mut rows) = view else {
                    return;
                };
                reached = true;
                match case {
                    0 => {
                        rows.pop();
                    }
                    1 => rows.swap(1, 2),
                    2 => rows[3] = rows[2],
                    3 => rows[3].phase = NextPhase::PopInvoke,
                    4 => rows[3].operation = u32::MAX,
                    5 => rows[3].nominal_ordinal = Some(123),
                    6 => rows[3].origin.start += 1,
                    7 => rows[3].expression = None,
                    8 => rows[3].queue[2].as_mut().unwrap().kind = NextTaskKind::Return,
                    9 => rows[3].queue[2].as_mut().unwrap().frame = 8,
                    10 => rows[3].queue[2].as_mut().unwrap().request_id = foreign.identity(),
                    11 => rows[3].queue[2].as_mut().unwrap().attempt_id = foreign_owner.identity(),
                    12 => rows[3].queue[2].as_mut().unwrap().root = FunctionId(6),
                    13 => rows[1].gate = Some(NextGate::CallDepth),
                    14 => rows[3].queue_capacity = 2,
                    15 => rows[1].steps = 2,
                    16 => rows[7].storage -= 1,
                    17 => rows[5].queue.swap(2, 3),
                    18 => rows[4].queue[1].as_mut().unwrap().kind = NextTaskKind::Binary,
                    _ => unreachable!(),
                }
            })
            .unwrap_err();
            assert!(reached, "case {case} failed before the next checker");
            assert_eq!(
                error.kind,
                ErrorKind::Integrity("N1 original next machine-task segment")
            );
            drop(admitted);
            assert_eq!(owner.finish_closed().unwrap_err(), error);
            assert_eq!(retained.attempt_storage_snapshot().0, 0);
            assert_eq!(
                (
                    foreign.attempt_snapshot(),
                    foreign.attempt_storage_snapshot()
                ),
                foreign_before
            );
            foreign_owner.finish_closed().unwrap();
            run_accounted_slice(&retained, WORK, STORAGE).unwrap();
        }
    }

    #[test]
    fn original_next_checker_rejects_wrong_action_payloads_with_lawful_pairs() {
        use super::super::accounted_machine_next::NextPayload;
        use crate::ast::BinaryOp;
        use crate::hir::ExprType;
        for case in 0..8 {
            let root = if case < 2 {
                2
            } else if case < 4 {
                6
            } else {
                4
            };
            let retained = request(FunctionId(root));
            let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            let mut reached = false;
            let error = lower_accounted_with(&admitted, |view| {
                let CandidateFault::NextMachine(mut rows) = view else {
                    return;
                };
                reached = true;
                let task = rows[3].queue[if root == 2 { 2 } else { 1 }]
                    .as_mut()
                    .unwrap();
                match (&mut task.payload, case) {
                    (NextPayload::Invoke { function, .. }, 0) => *function = FunctionId(5),
                    (NextPayload::Invoke { arguments, .. }, 1) => *arguments = 1,
                    (NextPayload::Binary { op, .. }, 2) => *op = BinaryOp::Equal,
                    (NextPayload::Binary { ty, .. }, 3) => *ty = ExprType::Bool,
                    (NextPayload::ShortCircuit { op, .. }, 4) => *op = BinaryOp::Or,
                    (
                        NextPayload::ShortCircuit {
                            right_operation, ..
                        },
                        5,
                    ) => *right_operation = u32::MAX,
                    (NextPayload::ShortCircuit { right_origin, .. }, 6) => right_origin.start += 1,
                    (NextPayload::ShortCircuit { depth, .. }, 7) => *depth = 3,
                    _ => panic!("wrong source-bound action for case {case}"),
                }
            })
            .unwrap_err();
            assert!(reached, "case {case} stopped before the next checker");
            assert_eq!(
                error.kind,
                ErrorKind::Integrity("N1 original next machine-task segment")
            );
            drop(admitted);
            assert_eq!(owner.finish_closed().unwrap_err(), error);
            assert_eq!(retained.attempt_storage_snapshot().0, 0);
            run_accounted_slice(&retained, WORK, STORAGE).unwrap();
        }
    }

    #[test]
    fn combined_initial_next_cuts_partition_valid_limit_axes_without_future_work() {
        use super::super::accounted_machine_next::{NextGate, NextPhase, NextTaskKind};
        use super::super::accounted_machine_next_cuts::{CombinedPhase, NextCutDimension};
        use super::super::accounted_machine_prefix::PrefixPhase;
        for (root, count, fuel_cut, last_storage, last_phase) in [
            (2, 14, 4, 648, NextPhase::FrameReserve),
            (3, 14, 4, 648, NextPhase::FrameReserve),
            (4, 10, 3, 496, NextPhase::QueueLeft),
            (6, 16, 5, 720, NextPhase::FrameReserve),
        ] {
            let retained = request(FunctionId(root));
            let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            let mut observed = false;
            lower_accounted_with(&admitted, |view| {
                let CandidateFault::NextCuts(table) = view else {
                    return;
                };
                observed = true;
                assert_eq!(table.len(), count, "root {root}");
                assert_eq!(table[0].dimension, NextCutDimension::Fuel);
                assert_eq!((table[0].inclusive_min, table[0].inclusive_max), (1, 1));
                assert_eq!(
                    table[0].failed_at,
                    Some(CombinedPhase::Initial(PrefixPhase::FirstSiteFuel))
                );
                assert_eq!(
                    table[1].failed_at,
                    Some(CombinedPhase::Next(NextPhase::EvalFuel))
                );
                assert_eq!(table[fuel_cut - 1].failed_at, None);
                assert_eq!(table[fuel_cut - 1].dimension, NextCutDimension::Fuel);
                assert_eq!(table[fuel_cut].dimension, NextCutDimension::CallDepth);
                if root != 4 {
                    assert_eq!(
                        table[fuel_cut].failed_at,
                        Some(CombinedPhase::Next(NextPhase::EntryDepth))
                    );
                    assert_eq!(table[fuel_cut].prospective, 2);
                    assert_eq!(table[fuel_cut].committed.frame_count, 1);
                }
                let storage = table
                    .iter()
                    .filter(|row| row.dimension == NextCutDimension::WorkingStorage)
                    .collect::<Vec<_>>();
                assert_eq!(
                    storage[0].failed_at,
                    Some(CombinedPhase::Initial(PrefixPhase::FrameReserve))
                );
                assert_eq!(
                    (storage[0].inclusive_min, storage[0].inclusive_max),
                    (1, 87)
                );
                for pair in storage.windows(2) {
                    assert_eq!(
                        pair[0].inclusive_max.checked_add(1),
                        Some(pair[1].inclusive_min)
                    );
                    assert_eq!(pair[0].representative, pair[0].inclusive_min);
                    assert_eq!(pair[0].failed_gate, Some(NextGate::Storage));
                    assert!(pair[0].committed.storage < pair[0].prospective);
                }
                assert_eq!(storage.last().unwrap().inclusive_min, last_storage);
                assert_eq!(storage.last().unwrap().failed_at, None);
                assert_eq!(storage.last().unwrap().committed.storage, last_storage);
                if root == 4 {
                    assert_eq!(
                        storage[storage.len() - 2].failed_at,
                        Some(CombinedPhase::Next(last_phase))
                    );
                    assert_eq!(
                        storage.last().unwrap().committed.queue[2].unwrap().kind,
                        NextTaskKind::Eval
                    );
                    assert!(storage.last().unwrap().committed.queue[3].is_none());
                } else {
                    assert_eq!(
                        storage[storage.len() - 2].failed_at,
                        Some(CombinedPhase::Next(last_phase))
                    );
                    assert_eq!(storage.last().unwrap().committed.frame_count, 2);
                    assert_eq!(
                        storage
                            .last()
                            .unwrap()
                            .committed
                            .queue
                            .iter()
                            .flatten()
                            .last()
                            .unwrap()
                            .kind,
                        NextTaskKind::Drive
                    );
                }
            })
            .unwrap();
            assert!(observed, "root {root} did not reach combined cuts");
            drop(admitted);
            owner.finish_closed().unwrap();
            assert_eq!(retained.attempt_storage_snapshot().0, 0);
            run_accounted_slice(&retained, WORK, STORAGE).unwrap();
        }
    }

    #[test]
    fn original_combined_cut_checker_rejects_crossed_bounds_gates_and_states() {
        use super::super::accounted_machine_next::{NextGate, NextTaskKind};
        use super::super::accounted_machine_next_cuts::{CombinedPhase, NextCutDimension};
        use super::super::accounted_machine_prefix::PrefixPhase;
        for case in 0..18 {
            let retained = request(FunctionId(2));
            let foreign = request(FunctionId(2));
            let foreign_owner = foreign.begin_attempt(WORK, STORAGE).unwrap();
            let foreign_before = (
                foreign.attempt_snapshot(),
                foreign.attempt_storage_snapshot(),
            );
            let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            let mut reached = false;
            let error = lower_accounted_with(&admitted, |view| {
                let CandidateFault::NextCuts(mut rows) = view else {
                    return;
                };
                reached = true;
                match case {
                    0 => {
                        rows.pop();
                    }
                    1 => rows.swap(11, 12),
                    2 => rows[12] = rows[11],
                    3 => rows[12].dimension = NextCutDimension::Fuel,
                    4 => rows[12].inclusive_min += 1,
                    5 => rows[12].inclusive_max += 1,
                    6 => rows[12].representative += 1,
                    7 => {
                        rows[12].failed_at = Some(CombinedPhase::Initial(PrefixPhase::FrameReserve))
                    }
                    8 => rows[12].failed_gate = Some(NextGate::Fuel),
                    9 => rows[12].failed_origin.as_mut().unwrap().start += 1,
                    10 => rows[12].failed_expression = None,
                    11 => rows[12].prospective += 1,
                    12 => rows[12].committed.queue[0].as_mut().unwrap().kind = NextTaskKind::Return,
                    13 => {
                        rows[12].committed.queue[0].as_mut().unwrap().request_id =
                            foreign.identity()
                    }
                    14 => {
                        rows[12].committed.queue[0].as_mut().unwrap().attempt_id =
                            foreign_owner.identity()
                    }
                    15 => rows[12].committed.statement_cursor = 0,
                    16 => rows[12].committed.storage += 1,
                    17 => rows[12].committed.steps += 1,
                    _ => unreachable!(),
                }
            })
            .unwrap_err();
            assert!(reached, "case {case} failed before combined cut validation");
            assert_eq!(
                error.kind,
                ErrorKind::Integrity("N1 original combined machine cut")
            );
            drop(admitted);
            assert_eq!(owner.finish_closed().unwrap_err(), error);
            assert_eq!(retained.attempt_storage_snapshot().0, 0);
            assert_eq!(
                (
                    foreign.attempt_snapshot(),
                    foreign.attempt_storage_snapshot()
                ),
                foreign_before
            );
            foreign_owner.finish_closed().unwrap();
            run_accounted_slice(&retained, WORK, STORAGE).unwrap();
        }
    }

    #[test]
    fn combined_cut_work_and_storage_are_exact_after_closed_destruction() {
        let baseline = request(FunctionId(2));
        run_accounted_slice(&baseline, WORK, STORAGE).unwrap();
        let (work_left, storage_left, failed, closed) = baseline.attempt_snapshot();
        assert!(!failed && closed);
        assert_eq!(storage_left, STORAGE);
        let paid_work = WORK - work_left;
        let peak = baseline.attempt_storage_snapshot().1;
        let exact = request(FunctionId(2));
        run_accounted_slice(&exact, paid_work, peak).unwrap();
        assert_eq!(exact.attempt_snapshot().0, 0);
        assert_eq!(exact.attempt_storage_snapshot().0, 0);
        let short = request(FunctionId(2));
        assert!(run_accounted_slice(&short, paid_work - 1, peak).is_err());
        assert!(short.attempt_snapshot().2);
        assert_eq!(short.attempt_storage_snapshot().0, 0);
        let storage_short = request(FunctionId(2));
        assert!(run_accounted_slice(&storage_short, WORK, peak - 1).is_err());
        assert_eq!(storage_short.attempt_storage_snapshot().0, 0);
    }

    #[test]
    fn following_task_segment_preserves_callee_return_and_short_delivery() {
        use super::super::accounted_machine_follow::FollowPhase;
        use super::super::accounted_machine_next::{NextGate, NextTaskKind};
        for (root, expected_rows, expected_storage) in
            [(2, 4, 784), (3, 4, 784), (4, 15, 544), (6, 4, 856)]
        {
            let retained = request(FunctionId(root));
            let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            let mut observed = false;
            lower_accounted_with(&admitted, |view| {
                let CandidateFault::Follow(rows) = view else {
                    return;
                };
                observed = true;
                assert_eq!(rows.len(), expected_rows);
                let final_row = rows.last().unwrap();
                assert_eq!(final_row.storage, expected_storage);
                assert!(rows
                    .iter()
                    .all(|row| row
                        .queue
                        .iter()
                        .flatten()
                        .all(|task| task.request_id == retained.identity()
                            && task.attempt_id == owner.identity()
                            && task.root == FunctionId(root))));
                if root == 4 {
                    assert_eq!(rows[0].phase, FollowPhase::PopShortLeftEval);
                    assert_eq!(rows[1].phase, FollowPhase::ShortLeftFuel);
                    assert_eq!(rows[2].phase, FollowPhase::ShortLeftDepth);
                    assert_eq!(rows[3].phase, FollowPhase::ValueReserve);
                    assert_eq!(rows[3].gate, Some(NextGate::Storage));
                    assert_eq!((rows[3].storage, rows[3].prospective_storage), (496, 544));
                    let left = rows[4];
                    assert_eq!(left.phase, FollowPhase::ValuePublish);
                    assert_eq!((left.values_len, left.values_capacity), (1, 1));
                    assert_eq!(left.value, Some(false));
                    assert_eq!(left.queue[1].unwrap().kind, NextTaskKind::ShortCircuit);
                    assert!(left.queue[2].is_none());
                    for phase in [rows[7], rows[11]] {
                        assert_eq!(phase.gate, Some(NextGate::Storage));
                        assert_eq!((phase.storage, phase.prospective_storage), (544, 544));
                        assert_eq!(phase.value, None);
                        assert_eq!(phase.pending_value, Some(false));
                    }
                    assert_eq!(rows[8].phase, FollowPhase::PublishShortResult);
                    assert_eq!(rows[12].phase, FollowPhase::PublishShortDelivery);
                    assert_eq!(rows[12].frame_count, 1);
                    assert_eq!(rows[13].phase, FollowPhase::RetireShortFrame);
                    assert_eq!(rows[13].value, Some(false));
                    assert_eq!(final_row.phase, FollowPhase::DeliverShortRoot);
                    assert_eq!(final_row.delivered, Some(false));
                    assert_eq!(final_row.frame_count, 0);
                    assert_eq!((final_row.values_len, final_row.values_capacity), (0, 1));
                    assert_eq!(final_row.value, None);
                    assert_eq!(final_row.steps, 4);
                    assert!(final_row.queue.iter().all(Option::is_none));
                } else {
                    assert_eq!(rows[0].phase, FollowPhase::PopCalleeDrive);
                    assert_eq!(rows[1].phase, FollowPhase::ReturnFuel);
                    assert_eq!(rows[1].gate, Some(NextGate::Fuel));
                    assert_eq!(rows[2].phase, FollowPhase::QueueReturn);
                    assert_eq!(final_row.phase, FollowPhase::QueueOperandEval);
                    assert_eq!(final_row.gate, Some(NextGate::Storage));
                    assert_eq!(
                        final_row.queue.iter().flatten().last().unwrap().kind,
                        NextTaskKind::Eval
                    );
                    assert_eq!(final_row.queue.iter().flatten().last().unwrap().frame, 1);
                    assert_eq!(final_row.values_len, 0);
                    assert_eq!(final_row.steps, if root == 6 { 6 } else { 5 });
                }
            })
            .unwrap();
            assert!(observed, "root {root} did not reach following Task segment");
            drop(admitted);
            owner.finish_closed().unwrap();
            assert_eq!(retained.attempt_storage_snapshot().0, 0);
            run_accounted_slice(&retained, WORK, STORAGE).unwrap();
        }
    }

    #[test]
    fn original_following_checker_rejects_redirected_task_and_value_states() {
        use super::super::accounted_machine_follow::FollowPhase;
        use super::super::accounted_machine_next::{NextGate, NextTaskKind};
        for case in 0..14 {
            let root = if case >= 10 { 4 } else { 2 };
            let retained = request(FunctionId(root));
            let foreign = request(FunctionId(root));
            let foreign_owner = foreign.begin_attempt(WORK, STORAGE).unwrap();
            let foreign_before = (
                foreign.attempt_snapshot(),
                foreign.attempt_storage_snapshot(),
            );
            let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            let mut reached = false;
            let error = lower_accounted_with(&admitted, |view| {
                let CandidateFault::Follow(mut rows) = view else {
                    return;
                };
                reached = true;
                match case {
                    0 => {
                        rows.pop();
                    }
                    1 => rows.swap(1, 2),
                    2 => rows[2] = rows[1],
                    3 => rows[2].phase = FollowPhase::ReturnFuel,
                    4 => rows[2].operation = u32::MAX,
                    5 => rows[2].origin.start += 1,
                    6 => rows[2].queue[2].as_mut().unwrap().kind = NextTaskKind::Invoke,
                    7 => rows[2].queue[2].as_mut().unwrap().request_id = foreign.identity(),
                    8 => rows[2].queue[2].as_mut().unwrap().attempt_id = foreign_owner.identity(),
                    9 => rows[3].storage -= 1,
                    10 => rows[3].prospective_storage -= 1,
                    11 => rows[4].value = Some(true),
                    12 => rows[4].values_capacity = 0,
                    13 => rows[1].gate = Some(NextGate::Storage),
                    _ => unreachable!(),
                }
            })
            .unwrap_err();
            assert!(reached, "case {case} stopped before following checker");
            assert_eq!(
                error.kind,
                ErrorKind::Integrity("N1 original following machine-task segment")
            );
            drop(admitted);
            assert_eq!(owner.finish_closed().unwrap_err(), error);
            assert_eq!(retained.attempt_storage_snapshot().0, 0);
            assert_eq!(
                (
                    foreign.attempt_snapshot(),
                    foreign.attempt_storage_snapshot()
                ),
                foreign_before
            );
            foreign_owner.finish_closed().unwrap();
            run_accounted_slice(&retained, WORK, STORAGE).unwrap();
        }
    }

    #[test]
    fn final_following_checker_charges_exact_work_and_releases_owned_storage() {
        let baseline = request(FunctionId(4));
        let mut observed = false;
        let owner = baseline.begin_attempt(WORK, STORAGE).unwrap();
        let admitted = super::super::admit::admit_accounted(&owner).unwrap();
        lower_accounted_with(&admitted, |view| {
            if let CandidateFault::Follow(rows) = view {
                observed = true;
                assert_eq!(
                    rows.last().unwrap().phase,
                    super::super::accounted_machine_follow::FollowPhase::DeliverShortRoot
                );
            }
        })
        .unwrap();
        assert!(observed);
        drop(admitted);
        owner.finish_closed().unwrap();
        let paid_work = WORK - baseline.attempt_snapshot().0;
        let exact_storage = baseline.attempt_storage_snapshot().1;
        assert_eq!(baseline.attempt_storage_snapshot().0, 0);
        let exact = request(FunctionId(4));
        run_accounted_slice(&exact, paid_work, exact_storage).unwrap();
        assert_eq!(exact.attempt_snapshot().0, 0);
        assert_eq!(exact.attempt_storage_snapshot().0, 0);
        let short = request(FunctionId(4));
        assert!(run_accounted_slice(&short, paid_work - 1, exact_storage).is_err());
        assert_eq!(short.attempt_storage_snapshot().0, 0);
        let storage_short = request(FunctionId(4));
        assert!(run_accounted_slice(&storage_short, WORK, exact_storage - 1).is_err());
        assert_eq!(storage_short.attempt_storage_snapshot().0, 0);
    }

    #[test]
    fn following_cut_classes_stop_at_exact_storage_gate_without_post_cut_work() {
        use super::super::accounted_machine_follow::FollowPhase;
        use super::super::accounted_machine_follow_cuts::{
            FollowCombinedPhase, FollowCutDimension,
        };
        use super::super::accounted_machine_next::{NextGate, NextTaskKind};
        for (root, count, fail_index, failed_upper, success_lower, phase) in [
            (2, 16, 14, 783, 784, FollowPhase::QueueOperandEval),
            (3, 16, 14, 783, 784, FollowPhase::QueueOperandEval),
            (4, 13, 11, 543, 544, FollowPhase::ValueReserve),
            (6, 18, 16, 855, 856, FollowPhase::QueueOperandEval),
        ] {
            let retained = request(FunctionId(root));
            let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            let mut observed = false;
            lower_accounted_with(&admitted, |view| {
                let CandidateFault::FollowCuts(rows) = view else {
                    return;
                };
                observed = true;
                assert_eq!(rows.len(), count);
                let failed = rows[fail_index];
                assert_eq!(failed.dimension, FollowCutDimension::WorkingStorage);
                assert_eq!(failed.inclusive_max, failed_upper);
                assert_eq!(failed.failed_at, Some(FollowCombinedPhase::Follow(phase)));
                assert_eq!(failed.failed_gate, Some(NextGate::Storage));
                assert_eq!(failed.prospective, success_lower);
                assert!(failed.committed.storage < success_lower);
                assert_eq!(failed.committed.values_len, 0);
                let success = rows[fail_index + 1];
                assert_eq!(success.inclusive_min, success_lower);
                assert_eq!(success.representative, success_lower);
                assert_eq!(success.failed_at, None);
                assert_eq!(success.committed.storage, success_lower);
                if root == 4 {
                    assert_eq!(failed.committed.storage, 496);
                    assert_eq!(failed.committed.steps, 4);
                    assert_eq!(
                        failed.committed.queue[1].unwrap().kind,
                        NextTaskKind::ShortCircuit
                    );
                    assert!(failed.committed.queue[2].is_none());
                    assert_eq!(
                        (
                            success.committed.values_len,
                            success.committed.values_capacity
                        ),
                        (0, 1)
                    );
                    assert_eq!(success.committed.value, None);
                    assert_eq!(success.committed.delivered, Some(false));
                    assert_eq!(success.committed.frame_count, 0);
                    assert_eq!(failed.committed.delivered, None);
                    assert_eq!(
                        rows[5].failed_at,
                        Some(FollowCombinedPhase::Follow(FollowPhase::ShortLeftDepth))
                    );
                    assert_eq!((rows[5].inclusive_min, rows[5].inclusive_max), (1, 1));
                } else {
                    assert_eq!(failed.committed.frame_count, 2);
                    assert_eq!(
                        failed.committed.queue.iter().flatten().last().unwrap().kind,
                        NextTaskKind::Return
                    );
                    assert_eq!(
                        success
                            .committed
                            .queue
                            .iter()
                            .flatten()
                            .last()
                            .unwrap()
                            .kind,
                        NextTaskKind::Eval
                    );
                }
                assert!(rows
                    .iter()
                    .all(|row| row
                        .committed
                        .queue
                        .iter()
                        .flatten()
                        .all(|task| task.request_id == retained.identity()
                            && task.attempt_id == owner.identity()
                            && task.root == FunctionId(root))));
            })
            .unwrap();
            assert!(observed, "root {root} did not reach following cuts");
            drop(admitted);
            owner.finish_closed().unwrap();
            assert_eq!(retained.attempt_storage_snapshot().0, 0);
            run_accounted_slice(&retained, WORK, STORAGE).unwrap();
        }
    }

    #[test]
    fn original_short_checker_rejects_fabricated_suffix_and_delivery() {
        use super::super::accounted_machine_follow::FollowPhase;
        use super::super::accounted_machine_next::NextTaskKind;

        let retained = request(FunctionId(4));
        for case in 0..9 {
            let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            let mut reached_suffix = false;
            let mut reached_cuts = false;
            let error = lower_accounted_with(&admitted, |view| match view {
                CandidateFault::Follow(mut rows) => {
                    reached_suffix = true;
                    match case {
                        0 => rows[5].queue[0].as_mut().unwrap().kind = NextTaskKind::Eval,
                        1 => rows[6].pending_value = None,
                        2 => rows[7].prospective_storage += 1,
                        3 => rows[8].value = Some(true),
                        4 => rows[10].phase = FollowPhase::DeliverShortRoot,
                        5 => rows[11].gate = None,
                        6 => rows[12].frame_count = 0,
                        7 => rows[14].value = Some(false),
                        8 => rows[14].delivered = None,
                        _ => unreachable!(),
                    }
                }
                CandidateFault::FollowCuts(_) => reached_cuts = true,
                _ => {}
            })
            .unwrap_err();
            assert!(reached_suffix);
            assert!(!reached_cuts);
            assert_eq!(
                error.kind,
                ErrorKind::Integrity("N1 original following machine-task segment")
            );
            drop(admitted);
            assert_eq!(owner.finish_closed().unwrap_err(), error);
            assert_eq!(retained.attempt_storage_snapshot().0, 0);
        }
        run_accounted_slice(&retained, WORK, STORAGE).unwrap();
    }

    #[test]
    fn original_short_cut_checker_rejects_terminal_effects_on_failed_storage() {
        let retained = request(FunctionId(4));
        for failed_cut in [true, false] {
            let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            let mut reached = false;
            let error = lower_accounted_with(&admitted, |view| {
                if let CandidateFault::FollowCuts(mut rows) = view {
                    reached = true;
                    if failed_cut {
                        rows[11].committed.delivered = Some(false);
                    } else {
                        rows[12].committed.delivered = None;
                    }
                }
            })
            .unwrap_err();
            assert!(reached);
            assert_eq!(
                error.kind,
                ErrorKind::Integrity("N1 original following machine cut")
            );
            drop(admitted);
            assert_eq!(owner.finish_closed().unwrap_err(), error);
            assert_eq!(retained.attempt_storage_snapshot().0, 0);
        }
        run_accounted_slice(&retained, WORK, STORAGE).unwrap();
    }

    #[test]
    fn original_following_cut_checker_rejects_mutated_axes_gates_and_foreign_state() {
        use super::super::accounted_machine_follow::FollowPhase;
        use super::super::accounted_machine_follow_cuts::{
            FollowCombinedPhase, FollowCutDimension,
        };
        use super::super::accounted_machine_next::{NextGate, NextTaskKind};
        for case in 0..14 {
            let retained = request(FunctionId(2));
            let foreign = request(FunctionId(2));
            let foreign_owner = foreign.begin_attempt(WORK, STORAGE).unwrap();
            let foreign_before = (
                foreign.attempt_snapshot(),
                foreign.attempt_storage_snapshot(),
            );
            let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            let mut reached = false;
            let error = lower_accounted_with(&admitted, |view| {
                let CandidateFault::FollowCuts(mut rows) = view else {
                    return;
                };
                reached = true;
                match case {
                    0 => {
                        rows.pop();
                    }
                    1 => rows.swap(14, 15),
                    2 => rows[14] = rows[13],
                    3 => rows[14].dimension = FollowCutDimension::Fuel,
                    4 => rows[14].inclusive_min += 1,
                    5 => rows[14].inclusive_max += 1,
                    6 => rows[14].representative += 1,
                    7 => {
                        rows[14].failed_at =
                            Some(FollowCombinedPhase::Follow(FollowPhase::ReturnFuel))
                    }
                    8 => rows[14].failed_gate = Some(NextGate::Fuel),
                    9 => rows[14].failed_origin.as_mut().unwrap().start += 1,
                    10 => {
                        let origin = rows[14].failed_origin;
                        rows[14].failed_expression = origin;
                    }
                    11 => rows[14].prospective += 1,
                    12 => {
                        rows[14].committed.queue[0].as_mut().unwrap().attempt_id =
                            foreign_owner.identity()
                    }
                    13 => rows[14].committed.queue[2].as_mut().unwrap().kind = NextTaskKind::Invoke,
                    _ => unreachable!(),
                }
            })
            .unwrap_err();
            assert!(reached, "case {case} stopped before following cut checker");
            assert_eq!(
                error.kind,
                ErrorKind::Integrity("N1 original following machine cut")
            );
            drop(admitted);
            assert_eq!(owner.finish_closed().unwrap_err(), error);
            assert_eq!(retained.attempt_storage_snapshot().0, 0);
            assert_eq!(
                (
                    foreign.attempt_snapshot(),
                    foreign.attempt_storage_snapshot()
                ),
                foreign_before
            );
            foreign_owner.finish_closed().unwrap();
            run_accounted_slice(&retained, WORK, STORAGE).unwrap();
        }
    }

    #[test]
    fn following_cut_final_checker_has_exact_work_and_storage_edges() {
        let retained = request(FunctionId(4));
        run_accounted_slice(&retained, WORK, STORAGE).unwrap();
        let paid_work = WORK - retained.attempt_snapshot().0;
        let peak = retained.attempt_storage_snapshot().1;
        let exact = request(FunctionId(4));
        run_accounted_slice(&exact, paid_work, peak).unwrap();
        assert_eq!(exact.attempt_snapshot().0, 0);
        assert_eq!(exact.attempt_storage_snapshot().0, 0);
        let short = request(FunctionId(4));
        let owner = short.begin_attempt(paid_work - 1, peak).unwrap();
        let admitted = super::super::admit::admit_accounted(&owner).unwrap();
        let mut reached = false;
        let failure = lower_accounted_with(&admitted, |view| {
            if let CandidateFault::FollowCuts(_) = view {
                reached = true;
            }
        })
        .unwrap_err();
        assert!(
            reached,
            "the one-unit-short control did not reach final cut checking"
        );
        assert_eq!(failure.kind, ErrorKind::ConfiguredLimit("N1 attempt work"));
        drop(admitted);
        assert_eq!(owner.finish_closed().unwrap_err(), failure);
        assert_eq!(short.attempt_storage_snapshot().0, 0);
        let storage_short = request(FunctionId(4));
        assert!(run_accounted_slice(&storage_short, WORK, peak - 1).is_err());
        assert_eq!(storage_short.attempt_storage_snapshot().0, 0);
    }
    #[test]
    fn first_root_commit_is_guarded_and_publication_precedes_continuing_drive() {
        use super::super::accounted_machine_commit::CommitPhase;
        use super::super::accounted_machine_next::{NextPayload, NextTaskKind};
        for root in [FunctionId(2), FunctionId(3)] {
            let retained = request(root);
            let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            let mut proposed = None;
            let mut consumed = false;
            lower_accounted_with(&admitted, |view| match view {
                CandidateFault::CommitQueue(queue) => {
                    let queued = queue[1].unwrap();
                    let NextPayload::Commit(destination) = queued.payload else {
                        panic!("missing local destination");
                    };
                    assert_eq!(queued.kind, NextTaskKind::Commit);
                    assert_eq!(destination.function, root);
                    assert_eq!(destination.frame, 0);
                    assert_eq!(destination.origin.span, queued.origin);
                    assert_eq!(destination.continuation_statement, 1);
                    proposed = Some(destination);
                }
                CandidateFault::CommitRows(rows) => {
                    let destination = proposed.unwrap();
                    assert_eq!(rows[0].phase, CommitPhase::PopCommit);
                    assert_eq!(rows[0].task.payload, NextPayload::Commit(destination));
                    assert_eq!(rows[0].machine.queue_len, 1);
                    assert_eq!(rows[1].phase, CommitPhase::TakeValue);
                    assert_eq!(rows[1].machine.storage, 1152);
                    assert_eq!(rows[2].prospective, Some(1200));
                    assert_eq!(rows[3].phase, CommitPhase::PublishLocal);
                    assert!(rows[3].slot_value.is_some());
                    assert_eq!(rows[3].machine.storage, 1200);
                    assert_eq!(rows[4].phase, CommitPhase::PopContinuingDrive);
                    assert_eq!(rows[5].prospective, Some(9));
                    if root == FunctionId(2) {
                        assert_eq!(rows[6].phase, CommitPhase::QueueGotoDrive);
                        assert_eq!(rows[6].machine.queue[0].unwrap().kind, NextTaskKind::Drive);
                        assert_eq!(rows[6].machine.statement_cursor, 0);
                    } else {
                        assert_eq!(rows.len(), 6);
                    }
                    consumed = true;
                }
                _ => {}
            })
            .unwrap();
            assert!(consumed);
            drop(admitted);
            owner.finish_closed().unwrap();
            assert_eq!(retained.attempt_storage_snapshot().0, 0);
        }
    }

    #[test]
    fn queued_commit_corruption_poisoning_precedes_every_pop() {
        use super::super::accounted_machine_commit_check;
        use super::super::accounted_machine_next::NextPayload;
        let canonical_local = |root| {
            let retained = request(root);
            let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            let local = accounted_machine_commit_check::derive(&admitted)
                .unwrap()
                .local;
            drop(admitted);
            owner.finish_closed().unwrap();
            local
        };
        let compute = canonical_local(FunctionId(2));
        let trap = canonical_local(FunctionId(3));
        assert_ne!(compute, trap);

        for (root, foreign_local) in [(FunctionId(2), trap), (FunctionId(3), compute)] {
            for case in 0..9 {
                let retained = request(root);
                let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
                let admitted = super::super::admit::admit_accounted(&owner).unwrap();
                let mut reached_guard = false;
                let mut popped = false;
                let failure = lower_accounted_with(&admitted, |view| match view {
                    CandidateFault::CommitQueue(queue) => {
                        reached_guard = true;
                        let original = *queue;
                        let task = queue[1].as_mut().unwrap();
                        let NextPayload::Commit(mut destination) = task.payload else {
                            panic!("missing local destination");
                        };
                        match case {
                            0 => destination.origin.span.start += 1,
                            1 => destination.frame += 1,
                            2 => destination.local = foreign_local,
                            3 => destination.continuation_statement += 1,
                            4 => destination.continuation_block.0 += 1,
                            5 => task.frame += 1,
                            6 => task.origin.start += 1,
                            7 | 8 => destination.local = foreign_local,
                            _ => unreachable!(),
                        }
                        task.payload = NextPayload::Commit(destination);
                        if case == 7 {
                            queue.swap(0, 1);
                        }
                        if case == 8 {
                            // An observed substitution poisons this attempt.
                            // Restoring the queue cannot erase that failure.
                            let original_error =
                                accounted_machine_commit_check::validate(&admitted, queue, 1, 1)
                                    .unwrap_err();
                            *queue = original;
                            let restored_error =
                                accounted_machine_commit_check::validate(&admitted, queue, 1, 1)
                                    .unwrap_err();
                            assert_eq!(restored_error, original_error);
                        }
                    }
                    CandidateFault::CommitRows(_) => popped = true,
                    _ => {}
                })
                .unwrap_err();
                assert!(reached_guard);
                assert!(!popped);
                assert_eq!(
                    failure.kind,
                    ErrorKind::Integrity("N1 independent Commit destination")
                );
                assert_eq!(owner.work(0).unwrap_err(), failure);
                drop(admitted);
                assert_eq!(owner.finish_closed().unwrap_err(), failure);
                assert_eq!(retained.attempt_storage_snapshot().0, 0);
            }
        }
    }

    #[test]
    fn post_commit_trace_is_independently_checked() {
        for case in 0..6 {
            let retained = request(FunctionId(2));
            let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            let mut reached = false;
            let failure = lower_accounted_with(&admitted, |view| {
                let CandidateFault::CommitRows(mut rows) = view else {
                    return;
                };
                reached = true;
                match case {
                    0 => rows[2].prospective = Some(1199),
                    1 => rows[3].slot_value = None,
                    2 => rows[4].machine.queue_len = 1,
                    3 => rows[5].machine.steps -= 1,
                    4 => rows[6].block.0 += 1,
                    5 => rows[6].machine.queue[0].as_mut().unwrap().operation = 1,
                    _ => unreachable!(),
                }
            })
            .unwrap_err();
            assert!(reached);
            assert!(matches!(failure.kind, ErrorKind::Integrity(_)));
            drop(admitted);
            assert_eq!(owner.finish_closed().unwrap_err(), failure);
            assert_eq!(retained.attempt_storage_snapshot().0, 0);
        }
    }

    #[test]
    fn ev2_short_cut_ledger_distinguishes_queue_owners_and_equal_reserves() {
        use super::super::accounted_short_cut_ledger::ShortCutSite;
        let retained = request(FunctionId(4));
        let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
        let admitted = super::super::admit::admit_accounted(&owner).unwrap();
        let mut seen = false;
        lower_accounted_with(&admitted, |view| {
            if let CandidateFault::ShortCutLedger(rows) = view {
                seen = true;
                assert_eq!(rows.len(), 14);
                assert_eq!(rows[5].site, ShortCutSite::ReturnOperandGrowth);
                assert_eq!(rows[5].owner, rows[4].owner);
                assert_eq!(rows[8].site, ShortCutSite::AndLeftGrowth);
                assert_eq!(rows[8].owner, rows[6].owner);
                let and = rows[12];
                let ret = rows[13];
                assert_eq!(and.site, ShortCutSite::AndPublication);
                assert_eq!(ret.site, ShortCutSite::ReturnPublication);
                assert_eq!((and.before, and.prospective), (544, 544));
                assert_eq!((ret.before, ret.prospective), (544, 544));
                assert_eq!((and.held, ret.held), (Some(false), Some(false)));
                assert_ne!(and.owner, ret.owner);
            }
        })
        .unwrap();
        assert!(seen);
        drop(admitted);
        owner.finish_closed().unwrap();
        assert_eq!(retained.attempt_storage_snapshot().0, 0);
    }

    #[test]
    fn ev2_short_cut_ledger_rejects_order_owner_and_custody_substitutions() {
        for case in 0..10 {
            let retained = request(FunctionId(4));
            let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            let mut seen = false;
            let failure = lower_accounted_with(&admitted, |view| match view {
                CandidateFault::ShortCutLedger(mut rows) => {
                    seen = true;
                    match case {
                        0 => {
                            rows.pop();
                        }
                        1 => rows[13] = rows[12],
                        2 => rows.swap(12, 13),
                        3 => rows[5].owner = rows[6].owner,
                        4 => rows[8].owner = rows[9].owner,
                        5 => rows[13].site = rows[12].site,
                        6 => rows[12].held = None,
                        7 => rows[12].owner.origin = rows[3].owner.origin,
                        8 => rows[12].owner.ordinal = rows[13].owner.ordinal,
                        9 => rows[12].owner.contract_site = None,
                        _ => unreachable!(),
                    }
                }
                CandidateFault::FollowCuts(_) if seen => {
                    panic!("a malformed short ledger reached partition construction");
                }
                _ => (),
            })
            .unwrap_err();
            assert!(seen);
            assert_eq!(
                failure,
                ExecutionError::integrity("N1 nominal short cut ledger")
            );
            let after_failure = owner.remaining();
            assert_eq!(lower_accounted(&admitted).unwrap_err(), failure);
            assert_eq!(owner.remaining(), after_failure);
            drop(admitted);
            assert_eq!(owner.finish_closed().unwrap_err(), failure);
            assert_eq!(retained.attempt_storage_snapshot().0, 0);
        }
    }

    #[test]
    fn ev2_wide_cut_ledger_preserves_original_cut_owners_and_storage_neighbor() {
        use super::super::accounted_machine_next::NextGate;
        use super::super::accounted_wide_cut_ledger::CutSite;

        let retained = request(FunctionId(6));
        let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
        let admitted = super::super::admit::admit_accounted(&owner).unwrap();
        let mut seen = false;
        lower_accounted_with(&admitted, |view| {
            if let CandidateFault::WideCutLedger(rows) = view {
                seen = true;
                assert_eq!(rows.len(), 24);
                assert_eq!(
                    rows.iter()
                        .filter(|row| row.kind == NextGate::Storage)
                        .count(),
                    10
                );
                assert_eq!(rows[8].site, CutSite::QueueRight);
                assert_eq!(rows[9].site, CutSite::QueueLeft);
                assert_eq!(rows[8].operation, rows[6].operation);
                assert_eq!(rows[9].operation, rows[6].operation);
                assert_eq!(rows[20].site, CutSite::ReturnPublication);
                assert_eq!((rows[20].before, rows[20].prospective), (904, 904));
                assert_eq!(rows[23].site, CutSite::ValuePublication);
                assert_eq!((rows[23].before, rows[23].prospective), (904, 952));
                assert_ne!(rows[20].operation, rows[23].operation);
            }
        })
        .unwrap();
        assert!(seen);
        drop(admitted);
        owner.finish_closed().unwrap();
        assert_eq!(retained.attempt_storage_snapshot().0, 0);
    }

    #[test]
    fn ev2_wide_cut_ledger_rejects_omission_and_substitution() {
        for case in 0..9 {
            let retained = request(FunctionId(6));
            let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            let mut seen = false;
            let failure = lower_accounted_with(&admitted, |view| {
                if let CandidateFault::WideCutLedger(mut rows) = view {
                    seen = true;
                    match case {
                        0 => {
                            rows.pop();
                        }
                        1 => rows[23] = rows[22],
                        2 => rows.swap(8, 9),
                        3 => rows[8].operation = rows[21].operation,
                        4 => rows[20].ordinal = rows[19].ordinal,
                        5 => rows[20].site = rows[19].site,
                        6 => rows[20].prospective = rows[23].prospective,
                        7 => rows[23].before -= 1,
                        8 => rows[20].kind = super::super::accounted_machine_next::NextGate::Fuel,
                        _ => unreachable!(),
                    }
                }
            })
            .unwrap_err();
            assert!(seen);
            assert_eq!(
                failure,
                ExecutionError::integrity("N1 original wide EV2 cut ledger")
            );
            let after_failure = owner.remaining();
            assert_eq!(lower_accounted(&admitted).unwrap_err(), failure);
            assert_eq!(owner.remaining(), after_failure);
            drop(admitted);
            assert_eq!(owner.finish_closed().unwrap_err(), failure);
            assert_eq!(retained.attempt_storage_snapshot().0, 0);
        }
    }

    #[test]
    fn callee_cut_neighbors_preserve_exact_pre_gate_state() {
        use super::super::accounted_machine_callee::{CalleePhase, CalleeValue};
        use super::super::accounted_machine_callee_cuts::CalleeCutOutcome;
        use super::super::accounted_machine_follow_cuts::FollowCutDimension;
        use super::super::accounted_machine_next::{NextGate, NextTaskKind};
        for (root, storage, queue, classes, row_phase) in [
            (2, 1200, 6, 25, CalleePhase::ReserveRecord),
            (3, 1200, 6, 25, CalleePhase::ReserveRecord),
            (6, 952, 5, 22, CalleePhase::PublishValue),
        ] {
            let retained = request(FunctionId(root));
            let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            let mut seen = false;
            lower_accounted_with(&admitted, |view| {
                let CandidateFault::CalleeCuts(rows) = view else {
                    return;
                };
                assert_eq!(rows.len(), classes);
                let blocked = rows[rows.len() - 2];
                assert_eq!(blocked.dimension, FollowCutDimension::WorkingStorage);
                assert_eq!(blocked.inclusive_max, storage - 1);
                let CalleeCutOutcome::Blocked {
                    phase,
                    gate,
                    before,
                    ..
                } = blocked.outcome
                else {
                    panic!("expected the first failed storage gate");
                };
                assert_eq!(phase, row_phase);
                assert_eq!(gate.kind, NextGate::Storage);
                assert_eq!(gate.prospective, storage);
                assert_eq!(before.queue_capacity, queue);
                assert!(before.storage < storage);
                let passing = rows.last().unwrap();
                assert_eq!(passing.inclusive_min, storage);
                let CalleeCutOutcome::Endpoint { phase, committed } = passing.outcome else {
                    panic!("missing passing storage interval");
                };
                assert_eq!(committed.storage, storage);
                assert_eq!(committed.frame_count, 1);
                if root == 6 {
                    assert!(matches!(phase, CalleePhase::WideTrap { computed, .. }
                        if computed == i128::from(i64::MIN) - 1));
                    assert_eq!(committed.values, [None; 2]);
                    assert_eq!(committed.queue[0].unwrap().kind, NextTaskKind::Return);
                    assert_eq!(before.values_len, 1);
                    assert_eq!(before.storage, 904);
                } else {
                    assert_eq!(phase, CalleePhase::RetireFrame);
                    assert!(matches!(
                        committed.values[0],
                        Some(CalleeValue::Record(_, _))
                    ));
                    assert_eq!(committed.queue[1].unwrap().kind, NextTaskKind::Commit);
                    assert_eq!(before.values_len, 2);
                    assert_eq!(before.storage, 1152);
                }
                seen = true;
            })
            .unwrap();
            assert!(seen);
            drop(admitted);
            owner.finish_closed().unwrap();
            assert_eq!(retained.attempt_storage_snapshot().0, 0);
        }
    }

    #[test]
    fn independently_checked_callee_rejects_row_or_cut_substitutions() {
        use super::super::accounted_machine_callee::CalleePhase;
        use super::super::accounted_machine_callee_cuts::CalleeCutOutcome;
        use super::super::accounted_machine_next::{NextPayload, NextTaskKind};
        for case in 0..8 {
            let retained = request(FunctionId(if case == 3 { 6 } else { 2 }));
            let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            let mut seen = false;
            let failure = lower_accounted_with(&admitted, |view| match view {
                CandidateFault::Callee(mut rows) if case < 4 => {
                    seen = true;
                    match case {
                        0 => { rows.pop(); }
                        1 => {
                            let row = rows.iter_mut().find(|r| r.phase == CalleePhase::QueueRecord).unwrap();
                            let task = row.after.queue.iter_mut().flatten()
                                .find(|task| task.kind == NextTaskKind::Record).unwrap();
                            let NextPayload::Record { fields, .. } = &mut task.payload else {
                                panic!("record payload missing");
                            };
                            fields.swap(0, 1);
                        }
                        2 => rows.last_mut().unwrap().after.storage -= 1,
                        3 => {
                            let CalleePhase::WideTrap { computed, .. } = &mut rows.last_mut().unwrap().phase else {
                                panic!("terminal trap missing");
                            };
                            *computed += 1;
                        }
                        _ => unreachable!(),
                    }
                }
                CandidateFault::CalleeCuts(mut rows) if case >= 4 => {
                    seen = true;
                    let end = rows.len() - 1;
                    match case {
                        4 => rows[end].inclusive_min -= 1,
                        5 => rows[end - 1].outcome = rows[end].outcome,
                        6 => {
                            let CalleeCutOutcome::Blocked { before, .. } = &mut rows[end - 1].outcome else {
                                panic!("missing failed cut");
                            };
                            before.values_len = 0;
                        }
                        7 => {
                            let first = rows.iter().position(|row| row.dimension
                                == super::super::accounted_machine_follow_cuts::FollowCutDimension::WorkingStorage).unwrap();
                            rows[first + 1] = rows[first];
                            let split = rows[first].inclusive_max / 2;
                            rows[first].inclusive_max = split;
                            rows[first + 1].inclusive_min = split + 1;
                            rows[first + 1].representative = split + 1;
                        }
                        _ => unreachable!(),
                    }
                }
                _ => {}
            }).unwrap_err();
            assert!(seen);
            assert!(matches!(failure.kind, ErrorKind::Integrity(_)));
            if case == 7 {
                assert_eq!(
                    failure.kind,
                    ErrorKind::Integrity("N1 nonmaximal callee machine cut")
                );
            }
            drop(admitted);
            assert_eq!(owner.finish_closed().unwrap_err(), failure);
            assert_eq!(retained.attempt_storage_snapshot().0, 0);
        }
    }

    #[test]
    fn commit_successor_uses_the_same_exact_attempt_allowances() {
        let baseline = request(FunctionId(2));
        run_accounted_slice(&baseline, WORK, STORAGE).unwrap();
        let paid = WORK - baseline.attempt_snapshot().0;
        let peak = baseline.attempt_storage_snapshot().1;
        let exact = request(FunctionId(2));
        run_accounted_slice(&exact, paid, peak).unwrap();
        assert_eq!(exact.attempt_snapshot().0, 0);
        assert_eq!(exact.attempt_storage_snapshot().0, 0);
        let short_work = request(FunctionId(2));
        let owner = short_work.begin_attempt(paid - 1, peak).unwrap();
        let admitted = super::super::admit::admit_accounted(&owner).unwrap();
        let mut reached = false;
        let failure = lower_accounted_with(&admitted, |view| {
            if let CandidateFault::CommitRows(_) = view {
                reached = true;
            }
        })
        .unwrap_err();
        assert!(reached);
        assert_eq!(failure.kind, ErrorKind::ConfiguredLimit("N1 attempt work"));
        drop(admitted);
        assert_eq!(owner.finish_closed().unwrap_err(), failure);
        assert_eq!(short_work.attempt_storage_snapshot().0, 0);

        let short_storage = request(FunctionId(2));
        let failure = run_accounted_slice(&short_storage, WORK, peak - 1).unwrap_err();
        assert_eq!(
            failure.kind,
            ErrorKind::ConfiguredLimit("N1 attempt storage")
        );
        assert_eq!(short_storage.attempt_storage_snapshot().0, 0);
    }

    #[test]
    fn compute_first_selection_and_let_cuts_keep_committed_prefixes_distinct() {
        use super::super::accounted_machine_first_next::FirstNextPhase;
        use super::super::accounted_machine_follow_cuts::FollowCutDimension;
        use super::super::accounted_machine_loop_entry::LoopEntryPhase;
        use super::super::accounted_machine_next::{NextPayload, NextTaskKind};
        use super::super::accounted_machine_post_commit_cuts::PostCommitCutOutcome;
        let retained = request(FunctionId(2));
        let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
        let admitted = super::super::admit::admit_accounted(&owner).unwrap();
        let mut observed = [false; 3];
        lower_accounted_with(&admitted, |view| match view {
            CandidateFault::LoopEntry(rows) => {
                assert_eq!(rows.len(), 28);
                assert_eq!(rows[0].origin.span, rows[0].task.origin);
                assert_eq!(rows[22].after.pending_predicate, Some(true));
                assert_eq!(rows[27].phase, LoopEntryPhase::QueueSelectedDrive);
                assert_eq!(rows[27].after.block, BasicBlockId(2));
                assert_eq!(rows[27].after.machine.steps, 13);
                assert_eq!(rows[27].after.machine.storage, 1200);
                observed[0] = true;
            }
            CandidateFault::FirstNext(rows) => {
                let endpoint = rows.last().unwrap();
                assert_eq!(endpoint.after.machine.machine.steps, 14);
                assert_eq!(endpoint.after.machine.machine.storage, 1264);
                assert!(
                    matches!(endpoint.after.machine.machine.queue[1].unwrap().payload,
                    NextPayload::Commit(destination) if destination.block == BasicBlockId(2)
                        && destination.continuation_statement == 1)
                );
                assert_eq!(
                    endpoint.after.machine.machine.queue[2].unwrap().kind,
                    NextTaskKind::Eval
                );
                assert!(!rows.iter().any(|row| row.task.kind == NextTaskKind::Commit));
                assert!(rows
                    .iter()
                    .any(|row| row.phase == FirstNextPhase::ReserveSlot));
                observed[1] = true;
            }
            CandidateFault::PostCommitCuts(rows) => {
                assert_eq!(rows.len(), 11);
                let mut neighbors = [false; 4];
                for row in rows.iter() {
                    match (row.dimension, row.inclusive_min, row.outcome) {
                        (
                            FollowCutDimension::Fuel,
                            8,
                            PostCommitCutOutcome::BlockedCommit { before, .. },
                        ) => {
                            assert!(before.slot_value.is_some());
                            assert_eq!(before.machine.queue_len, 0);
                            neighbors[0] = true;
                        }
                        (
                            FollowCutDimension::Fuel,
                            13,
                            PostCommitCutOutcome::BlockedFirstNext { before, .. },
                        ) => {
                            assert_eq!(before.machine.machine.queue_len, 0);
                            assert_eq!(before.machine.machine.statement_cursor, 0);
                            neighbors[1] = true;
                        }
                        (
                            FollowCutDimension::WorkingStorage,
                            1200,
                            PostCommitCutOutcome::BlockedFirstNext { before, .. },
                        ) => {
                            assert_eq!(row.inclusive_max, 1263);
                            assert_eq!(before.machine.machine.queue_len, 1);
                            assert_eq!(before.machine.machine.slot_count, 1);
                            assert_eq!(before.machine.machine.statement_cursor, 1);
                            neighbors[2] = true;
                        }
                        (
                            FollowCutDimension::WorkingStorage,
                            1264,
                            PostCommitCutOutcome::EndpointFirstNext(after),
                        ) => {
                            assert_eq!(after.machine.machine.queue_len, 3);
                            assert_eq!(after.machine.machine.slot_count, 2);
                            neighbors[3] = true;
                        }
                        _ => {}
                    }
                }
                assert_eq!(neighbors, [true; 4]);
                observed[2] = true;
            }
            _ => {}
        })
        .unwrap();
        assert_eq!(observed, [true; 3]);
        drop(admitted);
        owner.finish_closed().unwrap();
        assert_eq!(retained.attempt_storage_snapshot().0, 0);
    }

    #[test]
    fn first_loop_and_let_checkers_reject_redirected_work_and_failed_snapshots() {
        use super::super::accounted_machine_follow_cuts::FollowCutDimension;
        use super::super::accounted_machine_post_commit_cuts::PostCommitCutOutcome;
        for case in 0..7 {
            let retained = request(FunctionId(2));
            let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            let mut reached = false;
            let failure = lower_accounted_with(&admitted, |view| match view {
                CandidateFault::LoopEntry(mut rows) if case < 3 => {
                    reached = true;
                    match case {
                        0 => rows[0].origin.span.start += 1,
                        1 => rows[22].after.pending_predicate = Some(false),
                        2 => rows[26].after.block = BasicBlockId(3),
                        _ => unreachable!(),
                    }
                }
                CandidateFault::FirstNext(mut rows) if (3..5).contains(&case) => {
                    reached = true;
                    if case == 3 {
                        rows.last_mut()
                            .unwrap()
                            .after
                            .machine
                            .machine
                            .queue
                            .swap(1, 2);
                    } else {
                        rows.last_mut().unwrap().after.machine.machine.slot_count = 1;
                    }
                }
                CandidateFault::PostCommitCuts(mut rows) if case >= 5 => {
                    reached = true;
                    if case == 5 {
                        let wrong = rows
                            .iter()
                            .find(|row| {
                                row.dimension == FollowCutDimension::Fuel && row.inclusive_min == 13
                            })
                            .unwrap()
                            .outcome;
                        rows.iter_mut()
                            .find(|row| {
                                row.dimension == FollowCutDimension::WorkingStorage
                                    && row.inclusive_min == 1200
                            })
                            .unwrap()
                            .outcome = wrong;
                    } else {
                        let blocked = rows
                            .iter_mut()
                            .find(|row| {
                                row.dimension == FollowCutDimension::Fuel && row.inclusive_min == 13
                            })
                            .unwrap();
                        let PostCommitCutOutcome::BlockedFirstNext { before, .. } =
                            &mut blocked.outcome
                        else {
                            panic!("missing fuel stop");
                        };
                        before.machine.machine.statement_cursor = 1;
                    }
                }
                _ => {}
            })
            .unwrap_err();
            assert!(reached);
            assert!(matches!(failure.kind, ErrorKind::Integrity(_)));
            drop(admitted);
            assert_eq!(owner.finish_closed().unwrap_err(), failure);
            assert_eq!(retained.attempt_storage_snapshot().0, 0);
        }
    }

    #[test]
    fn first_step_parameter_cut_distinguishes_retained_argument_and_transfer() {
        use super::super::accounted_machine_callee::CalleeValue;
        use super::super::accounted_machine_follow_cuts::FollowCutDimension;
        use super::super::accounted_machine_next::{NextPayload, NextTaskKind};
        use super::super::accounted_machine_step_entry::StepEntryPhase;
        use super::super::accounted_machine_step_entry_cuts::StepEntryCutOutcome;
        let retained = request(FunctionId(2));
        let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
        let admitted = super::super::admit::admit_accounted(&owner).unwrap();
        let mut observed = [false; 2];
        lower_accounted_with(&admitted, |view| match view {
            CandidateFault::StepEntry(rows) => {
                assert_eq!(rows.len(), 18);
                let transfer = rows.iter().find(|r| r.phase == StepEntryPhase::TransferParameter).unwrap();
                assert!(transfer.after.argument_completion);
                assert_eq!(transfer.after.next.machine.machine.values[0], None);
                assert!(matches!(transfer.after.frame.unwrap().parameter_value,
                    Some(CalleeValue::Range(_, 10))));
                let endpoint = rows.last().unwrap();
                assert_eq!(endpoint.phase, StepEntryPhase::QueueDrive);
                assert!(!endpoint.after.argument_completion);
                assert_eq!(endpoint.after.frame.unwrap().frame, 2);
                assert_eq!(endpoint.after.next.machine.machine.queue[2].unwrap().kind, NextTaskKind::Drive);
                assert!(matches!(endpoint.after.next.machine.machine.queue[1].unwrap().payload,
                    NextPayload::Commit(destination) if destination.local == endpoint.after.next.local));
                observed[0] = true;
            }
            CandidateFault::StepEntryCuts(rows) => {
                assert_eq!(rows.len(), 8);
                let blocked = rows.iter().find(|r| r.dimension == FollowCutDimension::WorkingStorage
                    && r.inclusive_min == 1264).unwrap();
                assert_eq!(blocked.inclusive_max, 1327);
                let StepEntryCutOutcome::Blocked { phase, gate, before, .. } = blocked.outcome else {
                    panic!("expected parameter reservation cut");
                };
                assert_eq!(phase, StepEntryPhase::ReserveParameter);
                assert_eq!(gate.prospective, 1328);
                assert!(before.frame.is_none());
                assert!(matches!(before.next.machine.machine.values[0], Some(CalleeValue::Range(_, 10))));
                assert_eq!(before.next.machine.machine.steps, 17);
                let passing = rows.last().unwrap();
                assert_eq!(passing.inclusive_min, 1328);
                let StepEntryCutOutcome::Endpoint(after) = passing.outcome else {
                    panic!("expected committed parameter transfer");
                };
                assert_eq!(after.next.machine.machine.storage, 1328);
                assert_eq!(after.next.machine.machine.values_len, 0);
                assert!(matches!(after.frame.unwrap().parameter_value, Some(CalleeValue::Range(_, 10))));
                observed[1] = true;
            }
            _ => {}
        }).unwrap();
        assert_eq!(observed, [true; 2]);
        drop(admitted);
        owner.finish_closed().unwrap();
        assert_eq!(retained.attempt_storage_snapshot().0, 0);
    }

    #[test]
    fn first_step_entry_rejects_mutated_parameter_and_cut_order() {
        use super::super::accounted_machine_step_entry::StepEntryPhase;
        use super::super::accounted_machine_step_entry_cuts::StepEntryCutOutcome;
        for case in 0..6 {
            let retained = request(FunctionId(2));
            let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            let mut reached = false;
            let failure = lower_accounted_with(&admitted, |view| match view {
                CandidateFault::StepEntry(mut rows) if case < 4 => {
                    reached = true;
                    let transfer = rows
                        .iter_mut()
                        .find(|row| row.phase == StepEntryPhase::TransferParameter)
                        .unwrap();
                    match case {
                        0 => transfer.after.frame.as_mut().unwrap().frame = 1,
                        1 => transfer.after.frame.as_mut().unwrap().parameter_value = None,
                        2 => transfer.after.argument_completion = false,
                        3 => transfer.after.next.machine.machine.queue.swap(0, 1),
                        _ => unreachable!(),
                    }
                }
                CandidateFault::StepEntryCuts(mut rows) if case >= 4 => {
                    reached = true;
                    let penultimate = rows.len() - 2;
                    if case == 4 {
                        rows[penultimate].inclusive_max += 1;
                    } else {
                        let StepEntryCutOutcome::Blocked { before, .. } =
                            &mut rows[penultimate].outcome
                        else {
                            panic!("expected parameter cut");
                        };
                        before.next.machine.machine.values_len = 0;
                    }
                }
                _ => {}
            })
            .unwrap_err();
            assert!(reached);
            assert!(matches!(failure.kind, ErrorKind::Integrity(_)));
            drop(admitted);
            assert_eq!(owner.finish_closed().unwrap_err(), failure);
            assert_eq!(retained.attempt_storage_snapshot().0, 0);
        }
    }
    #[test]
    fn first_step_return_delivers_word_thirteen_to_the_pending_scalar_commit() {
        use super::super::accounted_machine_callee::CalleeValue;
        use super::super::accounted_machine_next::NextTaskKind;
        use super::super::accounted_machine_step_body::StepBodyPhase;

        let retained = request(FunctionId(2));
        let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
        let admitted = super::super::admit::admit_accounted(&owner).unwrap();
        let mut reached = false;
        lower_accounted_with(&admitted, |view| {
            let CandidateFault::StepBody(rows) = view else {
                return;
            };
            reached = true;
            assert_eq!(rows.len(), 28);
            let initial = rows.first().unwrap().before;
            let frame = initial.frame.unwrap();
            assert_eq!(frame.frame, 2);
            let Some(CalleeValue::Range(ty, 10)) = frame.parameter_value else {
                panic!("expected the first step parameter");
            };
            let result = CalleeValue::Range(ty, 13);
            let caller_queue = initial.next.machine.machine.queue;
            assert_eq!(caller_queue[0].unwrap().kind, NextTaskKind::Drive);
            assert_eq!(caller_queue[1].unwrap().kind, NextTaskKind::Commit);
            for row in rows.iter() {
                assert_eq!(row.after.next.machine.machine.queue[..2], caller_queue[..2]);
            }
            let returned = rows
                .iter()
                .find(|row| row.phase == StepBodyPhase::TakeReturn)
                .unwrap();
            assert_eq!(
                (returned.task.kind, returned.task.frame),
                (NextTaskKind::Return, 2)
            );
            assert_eq!(returned.after.frame, Some(frame));
            assert_eq!(returned.after.next.machine.machine.held, Some(result));
            let retired = rows.last().unwrap();
            assert_eq!(retired.phase, StepBodyPhase::RetireFrame);
            assert_eq!(retired.before.frame, Some(frame));
            assert!(retired.after.frame.is_none());
            let machine = retired.after.next.machine.machine;
            assert_eq!((machine.frame_count, machine.queue_len), (1, 2));
            assert_eq!((machine.steps, machine.storage), (21, 1264));
            assert_eq!(machine.values, [Some(result), None]);
        })
        .unwrap();
        assert!(reached);
        drop(admitted);
        owner.finish_closed().unwrap();
        assert_eq!(retained.attempt_storage_snapshot().0, 0);
    }

    #[test]
    fn first_step_return_rejects_unrelated_custody_and_cannot_resume() {
        use super::super::accounted_machine_callee::CalleeValue;
        use super::super::accounted_machine_next::NextPayload;
        use super::super::accounted_machine_step_body::StepBodyPhase;

        for case in 0..9 {
            let retained = request(FunctionId(2));
            let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            let mut reached = false;
            let failure = lower_accounted_with(&admitted, |view| {
                let CandidateFault::StepBody(mut rows) = view else {
                    return;
                };
                reached = true;
                let returned = rows
                    .iter()
                    .position(|row| row.phase == StepBodyPhase::TakeReturn)
                    .unwrap();
                let final_row = rows.len() - 1;
                match case {
                    0 => {
                        rows[returned].before.next.machine.machine.queue[0]
                            .as_mut()
                            .unwrap()
                            .frame = 1;
                    }
                    1 => rows[returned].before.frame.as_mut().unwrap().function = FunctionId(2),
                    2 => rows[returned].task.frame = 0,
                    3 => rows[returned].task.origin.start += 1,
                    4 => {
                        let held = &mut rows[returned].after.next.machine.machine.held;
                        let Some(CalleeValue::Range(ty, 13)) = *held else {
                            panic!("expected the lawful Return operand");
                        };
                        *held = Some(CalleeValue::Range(ty, 10));
                    }
                    5 => {
                        let task = rows[final_row].after.next.machine.machine.queue[1]
                            .as_mut()
                            .unwrap();
                        let NextPayload::Commit(mut destination) = task.payload else {
                            panic!("expected the caller's scalar Commit");
                        };
                        destination.continuation_statement += 1;
                        task.payload = NextPayload::Commit(destination);
                    }
                    6 => rows.swap(1, returned),
                    7 => rows[returned + 1] = rows[returned],
                    8 => rows[returned].task.operation ^= 1,
                    _ => unreachable!(),
                }
            })
            .unwrap_err();
            assert!(reached, "control {case} stopped before the Return checker");
            assert_eq!(
                failure.kind,
                ErrorKind::Integrity("N1 original first step Return")
            );
            assert_eq!(owner.work(0).unwrap_err(), failure);
            let resumed = lower_accounted_with(&admitted, |_| panic!("rejected attempt resumed"));
            assert_eq!(resumed.unwrap_err(), failure);
            drop(admitted);
            assert_eq!(owner.finish_closed().unwrap_err(), failure);
            assert_eq!(retained.attempt_storage_snapshot().0, 0);
        }
    }
    #[test]
    fn ev2_first_step_return_suffix_preserves_publication_and_caller_custody() {
        use super::super::accounted_machine_callee::{CalleeGate, CalleeValue};
        use super::super::accounted_machine_first_next::FirstNextSlot;
        use super::super::accounted_machine_next::{NextGate, NextTaskKind};
        use super::super::accounted_machine_step_body::StepBodyPhase as P;

        let retained = request(FunctionId(2));
        let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
        let admitted = super::super::admit::admit_accounted(&owner).unwrap();
        let schedule = admitted.contract().schedule().machine;
        let slot_bytes = u64::try_from(schedule[3]).unwrap();
        let full_storage = u64::try_from(
            2 * schedule[0] + 6 * schedule[1] + 2 * schedule[2] + 3 * schedule[3] + 2 * schedule[5],
        )
        .unwrap();
        let mut caller_queue = None;
        let mut stopped = false;
        let cutoff = ExecutionError::integrity("N1 test stopped at first step caller custody");
        let result = lower_accounted_with(&admitted, |view| {
            let rows = match view {
                CandidateFault::StepBody(rows) => rows,
                CandidateFault::ScalarCommitQueue(queue, check_destination) => {
                    assert_eq!(Some(*queue), caller_queue);
                    check_destination(queue).unwrap();
                    stopped = true;
                    // End this test at the checked custody boundary, before
                    // the Commit claims or consumes the caller's result.
                    owner.fail(cutoff.clone());
                    return;
                }
                _ => return,
            };
            let [.., operand, pop, take, publish, retire] = &*rows else {
                panic!("missing first successful step Return")
            };
            assert_eq!(
                [operand, pop, take, publish, retire].map(|r| r.phase),
                [
                    P::PublishValue,
                    P::PopTask,
                    P::TakeReturn,
                    P::PublishValue,
                    P::RetireFrame
                ],
            );
            let frame = pop.before.frame.unwrap();
            let Some(CalleeValue::Range(ty, 10)) = frame.parameter_value else {
                panic!("missing original first step parameter custody")
            };
            let result = CalleeValue::Range(ty, 13);
            assert_eq!(operand.task.kind, NextTaskKind::Binary);
            assert_eq!(pop.task.kind, NextTaskKind::Return);
            assert_eq!(pop.task.frame, frame.frame);
            assert_ne!(operand.task.operation, pop.task.operation);
            assert_eq!(take.task, pop.task);
            assert_eq!(publish.task, pop.task);
            assert_eq!(retire.task, pop.task);
            assert_eq!(pop.before, operand.after);
            let pre = pop.before.next.machine.machine;
            let caller_drive = pre.queue[0].unwrap();
            let caller_commit = pre.queue[1].unwrap();
            assert_eq!(
                (caller_drive.kind, caller_commit.kind),
                (NextTaskKind::Drive, NextTaskKind::Commit)
            );
            assert_eq!((caller_drive.frame, caller_commit.frame), (0, 0));
            assert_eq!(pre.queue[2], Some(pop.task));
            assert_eq!((pre.steps, pre.storage), (21, full_storage));
            assert_eq!((pre.values_len, pre.values_capacity), (1, 2));
            assert_eq!(
                (pre.values, pre.held, pre.left_operand),
                ([Some(result), None], None, None)
            );

            let mut expected = pop.before;
            expected.next.machine.machine.queue[2] = None;
            expected.next.machine.machine.queue_len = 2;
            assert_eq!((pop.after, take.before), (expected, expected));
            expected.next.machine.machine.values[0] = None;
            expected.next.machine.machine.values_len = 0;
            expected.next.machine.machine.held = Some(result);
            assert_eq!((take.after, publish.before), (expected, expected));
            assert_eq!(
                publish.gate,
                Some(CalleeGate {
                    kind: NextGate::Storage,
                    prospective: full_storage
                })
            );
            assert_eq!([pop.gate, take.gate, retire.gate], [None; 3]);
            expected.next.machine.machine.values[0] = Some(result);
            expected.next.machine.machine.values_len = 1;
            expected.next.machine.machine.held = None;
            assert_eq!((publish.after, retire.before), (expected, expected));
            expected.frame = None;
            expected.next.machine.machine.frame_count = 1;
            expected.next.machine.machine.storage -= slot_bytes;
            assert_eq!(retire.after, expected);
            assert_eq!(retire.after.next.local_state, FirstNextSlot::Uninitialized);
            assert_eq!(
                retire.after.next.machine.machine.queue[1],
                Some(caller_commit)
            );
            caller_queue = Some(expected.next.machine.machine.queue);
        });
        assert!(stopped);
        assert_eq!(result, Err(cutoff.clone()));
        drop(admitted);
        assert_eq!(owner.finish_closed(), Err(cutoff));
        assert_eq!(retained.attempt_storage_snapshot().0, 0);
    }

    #[test]
    fn ev2_first_step_return_suffix_rejects_corruption_before_caller_custody() {
        use super::super::accounted_machine_next::{NextGate, NextPayload};
        use super::super::accounted_machine_step_body::{StepBodyPhase as P, StepBodyRow};

        type Edit = fn(&mut StepBodyRow);
        let cases: &[(usize, &str, Edit)] = &[
            (0, "Return takes another attempt's value", |r| {
                r.task.attempt_id ^= 1
            }),
            (0, "Return takes in the caller frame", |r| r.task.frame = 0),
            (0, "Return uses another operation", |r| {
                r.task.operation ^= 1
            }),
            (0, "Return substitutes task origin", |r| {
                r.origin.span.start += 1
            }),
            (0, "Return loses its detached source", |r| {
                r.after.next.machine.machine.held = None
            }),
            (1, "publication omits its storage cut", |r| r.gate = None),
            (1, "publication merges storage into fuel", |r| {
                r.gate.as_mut().unwrap().kind = NextGate::Fuel
            }),
            (1, "publication invents growth", |r| {
                r.gate.as_mut().unwrap().prospective += 48
            }),
            (
                1,
                "publication substitutes an equal-valued parameter's identity",
                |r| {
                    r.before.frame.as_mut().unwrap().parameter.0 ^= 1;
                },
            ),
            (1, "publication leaks a detached source copy", |r| {
                r.after.next.machine.machine.held = r.before.next.machine.machine.held
            }),
            (
                1,
                "publication loses the callee parameter prematurely",
                |r| r.after.frame.as_mut().unwrap().parameter_value = None,
            ),
            (1, "publication retires the callee prematurely", |r| {
                r.after.frame = None
            }),
            (1, "publication duplicates the value", |r| {
                let machine = &mut r.after.next.machine.machine;
                machine.values[1] = machine.values[0];
                machine.values_len = 2;
            }),
            (2, "retirement retains the callee frame", |r| {
                r.after.frame = r.before.frame
            }),
            (2, "retirement drops retained frame capacity", |r| {
                r.after.next.machine.machine.frame_capacity -= 1
            }),
            (2, "retirement omits parameter storage release", |r| {
                r.after.next.machine.machine.storage = r.before.next.machine.machine.storage
            }),
            (2, "retirement loses the published result", |r| {
                r.after.next.machine.machine.values[0] = None
            }),
            (
                2,
                "retirement offers the same result to a different continuation",
                |r| {
                    let task = r.after.next.machine.machine.queue[1].as_mut().unwrap();
                    let NextPayload::Commit(destination) = &mut task.payload else {
                        unreachable!()
                    };
                    destination.continuation_statement += 1;
                },
            ),
        ];
        let run = |offset, label, edit: Edit| {
            let retained = request(FunctionId(2));
            let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            let mut before = None;
            let expected = ExecutionError::integrity("N1 original first step Return");
            let result = lower_accounted_with(&admitted, |view| match view {
                CandidateFault::StepBody(mut rows) => {
                    let start = rows.len() - 3;
                    assert_eq!(rows[start].phase, P::TakeReturn);
                    assert_eq!(rows[start + 1].phase, P::PublishValue);
                    assert_eq!(rows[start + 2].phase, P::RetireFrame);
                    before = Some(owner.remaining().0);
                    edit(&mut rows[start + offset]);
                }
                CandidateFault::ScalarCommitQueue(..) => {
                    panic!("corrupted Return reached caller custody: {label}");
                }
                _ => (),
            });
            assert_eq!(result, Err(expected.clone()), "{label}");
            let remaining = owner.remaining();
            let consumed = before.unwrap() - remaining.0;
            assert_eq!(lower_accounted(&admitted), Err(expected.clone()), "{label}");
            assert_eq!(owner.remaining(), remaining, "{label}");
            drop(admitted);
            assert_eq!(owner.finish_closed(), Err(expected), "{label}");
            assert_eq!(retained.attempt_storage_snapshot().0, 0, "{label}");
            consumed
        };
        let sentinel = |r: &mut StepBodyRow| r.phase = P::Calculate;
        let sentinel_costs = [0, 1, 2].map(|offset| run(offset, "phase-only sentinel", sentinel));
        for &(offset, label, edit) in cases {
            let consumed = run(offset, label, edit);
            assert!(
                consumed >= sentinel_costs[offset],
                "rejected before intended row: {label}"
            );
            if let Some(next) = sentinel_costs.get(offset + 1) {
                assert!(consumed < *next, "rejected only on the next row: {label}");
            }
        }
    }

    #[test]
    fn first_reuse_cut_partitions_preserve_exact_fuel_neighbors_and_storage_boundary() {
        use super::super::accounted_machine_callee::CalleeValue;
        use super::super::accounted_machine_first_next::FirstNextSlot;
        use super::super::accounted_machine_follow_cuts::FollowCutDimension;
        use super::super::accounted_machine_next::{NextGate, NextTaskKind};
        use super::super::accounted_machine_reuse_cuts::{ReuseCutOutcome, ReuseSegment};
        use super::super::accounted_machine_reused_next::ReusePhase;
        use super::super::accounted_machine_step_entry::StepEntryPhase;
        use super::super::accounted_machine_step_entry_cuts::StepEntryCutOutcome;

        let retained = request(FunctionId(2));
        let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
        let admitted = super::super::admit::admit_accounted(&owner).unwrap();
        let mut prior_storage = false;
        let mut let_cut = None;
        let mut initializer_cut = None;
        let mut reuse_partition = false;
        lower_accounted_with(&admitted, |view| match view {
            CandidateFault::StepEntryCuts(rows) => {
                let failed = &rows[rows.len() - 2];
                assert_eq!(failed.dimension, FollowCutDimension::WorkingStorage);
                assert_eq!(failed.inclusive_max, 1327);
                let StepEntryCutOutcome::Blocked {
                    before,
                    phase,
                    gate,
                    ..
                } = failed.outcome
                else {
                    panic!("fuel and storage partitions lost the parameter reservation");
                };
                assert_eq!(phase, StepEntryPhase::ReserveParameter);
                assert_eq!(gate.prospective, 1328);
                assert!(matches!(
                    before.next.machine.machine.values[0],
                    Some(CalleeValue::Range(_, 10))
                ));
                assert!(before.frame.is_none());
                let passed = rows.last().unwrap();
                assert_eq!(passed.inclusive_min, 1328);
                let StepEntryCutOutcome::Endpoint(after) = passed.outcome else {
                    panic!("1,328-byte machine storage should permit parameter transfer");
                };
                assert!(matches!(
                    after.frame.unwrap().parameter_value,
                    Some(CalleeValue::Range(_, 10))
                ));
                prior_storage = true;
            }
            CandidateFault::ReusedNext(rows) => {
                let (let_index, reused) = rows
                    .iter()
                    .enumerate()
                    .find(|(_, row)| row.phase == ReusePhase::LetFuel)
                    .unwrap();
                let before = reused.before.backedge.commit.machine;
                assert_eq!(before.next.machine.machine.steps, 37);
                assert_eq!(before.next.machine.machine.statement_cursor, 0);
                assert_eq!(before.next.machine.machine.queue, [None; 6]);
                assert_eq!(before.next.machine.machine.values_len, 0);
                assert!(before.frame.is_none());
                assert!(matches!(
                    before.next.local_state,
                    FirstNextSlot::Available(CalleeValue::Range(_, 13))
                ));
                assert!(reused.before.vacancy.is_none());
                let_cut = Some(let_index);

                let (initializer_index, initializer) = rows
                    .iter()
                    .enumerate()
                    .find(|(_, row)| row.phase == ReusePhase::InitializerFuel)
                    .unwrap();
                let before = initializer.before.backedge.commit.machine;
                let old = initializer.before.vacancy.unwrap();
                assert_eq!(old.occurrence, 1);
                assert_eq!(old.local, before.next.local);
                assert!(matches!(old.value, CalleeValue::Range(_, 13)));
                assert_eq!(before.next.local_state, FirstNextSlot::Uninitialized);
                assert_eq!(before.next.machine.machine.steps, 38);
                assert_eq!(before.next.machine.machine.statement_cursor, 1);
                assert_eq!(before.next.machine.machine.queue_len, 2);
                assert_eq!(
                    before.next.machine.machine.queue[0].unwrap().kind,
                    NextTaskKind::Drive
                );
                assert_eq!(
                    before.next.machine.machine.queue[1].unwrap().kind,
                    NextTaskKind::Commit
                );
                assert!(before.next.machine.machine.queue[2..]
                    .iter()
                    .all(Option::is_none));
                assert_eq!(before.next.machine.machine.values_len, 0);
                assert!(before.frame.is_none());
                assert_eq!(initializer.after.vacancy, Some(old));
                assert_eq!(
                    initializer
                        .after
                        .backedge
                        .commit
                        .machine
                        .next
                        .machine
                        .machine
                        .steps,
                    39
                );
                assert_eq!(initializer_index, rows.len() - 1);
                initializer_cut = Some(initializer_index);
            }
            CandidateFault::ReuseCuts(rows) => {
                assert_eq!(rows.len(), 26);
                for (allowance, expected_index) in [(37, let_cut), (38, initializer_cut)] {
                    let cut = rows
                        .iter()
                        .find(|row| {
                            row.dimension == FollowCutDimension::Fuel
                                && row.inclusive_min == allowance
                        })
                        .unwrap();
                    assert_eq!(cut.inclusive_max, allowance);
                    assert_eq!(cut.representative, allowance);
                    let ReuseCutOutcome::Blocked { point, gate } = cut.outcome else {
                        panic!("fuel {allowance} should stop at the independently checked gate");
                    };
                    assert_eq!(point.segment, ReuseSegment::Reuse);
                    assert_eq!(Some(point.row), expected_index);
                    assert_eq!(gate.kind, NextGate::Fuel);
                    assert_eq!(gate.prospective, allowance + 1);
                }
                let reached = rows
                    .iter()
                    .find(|row| {
                        row.dimension == FollowCutDimension::Fuel && row.inclusive_min == 39
                    })
                    .unwrap();
                let ReuseCutOutcome::Endpoint(point) = reached.outcome else {
                    panic!("fuel 39 should reach the closed post-gate endpoint");
                };
                assert_eq!(point.segment, ReuseSegment::Reuse);
                assert_eq!(Some(point.row), initializer_cut);
                for dimension in [
                    FollowCutDimension::CallDepth,
                    FollowCutDimension::ExpressionDepth,
                    FollowCutDimension::WorkingStorage,
                ] {
                    let mut extension = rows.iter().filter(|row| row.dimension == dimension);
                    assert_eq!(extension.next().unwrap().outcome, reached.outcome);
                    assert!(extension.next().is_none());
                }
                let storage = rows.last().unwrap();
                assert_eq!(storage.dimension, FollowCutDimension::WorkingStorage);
                assert_eq!(storage.inclusive_min, 1328);
                assert_eq!(storage.outcome, reached.outcome);
                reuse_partition = true;
            }
            _ => {}
        })
        .unwrap();
        assert!(prior_storage && reuse_partition);
        drop(admitted);
        owner.finish_closed().unwrap();
        assert_eq!(retained.attempt_storage_snapshot().0, 0);
    }

    #[test]
    fn first_reuse_cut_checker_rejects_partition_and_snapshot_substitution() {
        use super::super::accounted_machine_follow_cuts::FollowCutDimension;
        for case in 0..4 {
            let retained = request(FunctionId(2));
            let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            let mut reached = false;
            let failure = lower_accounted_with(&admitted, |view| {
                if let CandidateFault::ReuseCuts(mut rows) = view {
                    reached = true;
                    let at = rows
                        .iter()
                        .position(|row| {
                            row.dimension == FollowCutDimension::Fuel && row.inclusive_min == 37
                        })
                        .unwrap();
                    match case {
                        0 => rows[at].inclusive_max = 38,
                        1 => rows[at].outcome = rows[at + 1].outcome,
                        2 => rows[at + 1].representative = 37,
                        3 => rows.swap(at + 1, at + 2),
                        _ => unreachable!(),
                    }
                }
            })
            .unwrap_err();
            assert!(reached);
            assert_eq!(failure.kind, ErrorKind::Integrity("N1 reuse machine cuts"));
            let after_rejection = owner.remaining();
            assert_eq!(lower_accounted(&admitted).unwrap_err(), failure);
            assert_eq!(owner.remaining(), after_rejection);
            drop(admitted);
            assert_eq!(owner.finish_closed().unwrap_err(), failure);
            assert_eq!(retained.attempt_storage_snapshot().0, 0);
        }
    }

    #[test]
    fn first_reuse_cut_table_has_exact_accounted_allocation_and_final_check_edges() {
        use super::super::accounted_machine_reuse_cuts::ReuseCut;

        let retained = request(FunctionId(2));
        let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
        let admitted = super::super::admit::admit_accounted(&owner).unwrap();
        let mut before_cuts = None;
        let mut cut_bytes = None;
        lower_accounted_with(&admitted, |view| match view {
            CandidateFault::ReusedNext(_) => before_cuts = Some(owner.remaining().1),
            CandidateFault::ReuseCuts(rows) => {
                let bytes = std::mem::size_of::<ReuseCut>() * rows.len();
                assert_eq!(before_cuts.unwrap() - owner.remaining().1, bytes);
                cut_bytes = Some(bytes);
            }
            _ => {}
        })
        .unwrap();
        drop(admitted);
        owner.finish_closed().unwrap();
        let exact_work = WORK - retained.attempt_snapshot().0;
        let final_live = STORAGE - before_cuts.unwrap() + cut_bytes.unwrap();
        let exact_storage = retained.attempt_storage_snapshot().1;
        // The earlier canonical transcript has a larger temporary peak.
        // A global one-byte shortage therefore does not reach this table.
        assert!(final_live < exact_storage);
        assert_eq!(retained.attempt_storage_snapshot().0, 0);

        let exact = request(FunctionId(2));
        run_accounted_slice(&exact, exact_work, exact_storage).unwrap();
        assert_eq!(exact.attempt_snapshot().0, 0);
        assert_eq!(exact.attempt_storage_snapshot().0, 0);
        let short = request(FunctionId(2));
        let owner = short.begin_attempt(exact_work - 1, exact_storage).unwrap();
        let admitted = super::super::admit::admit_accounted(&owner).unwrap();
        let mut reached_cut_check = false;
        let failure = lower_accounted_with(&admitted, |view| {
            reached_cut_check |= matches!(view, CandidateFault::FollowingCuts(64, _));
        })
        .unwrap_err();
        assert!(reached_cut_check);
        assert_eq!(failure.kind, ErrorKind::ConfiguredLimit("N1 attempt work"));
        drop(admitted);
        assert_eq!(owner.finish_closed().unwrap_err(), failure);
        assert_eq!(short.attempt_storage_snapshot().0, 0);
    }

    #[test]
    fn first_compute_backedge_preserves_local_and_queues_second_let() {
        use super::super::accounted_machine_callee::CalleeValue;
        use super::super::accounted_machine_first_backedge::BackedgePhase;
        use super::super::accounted_machine_first_next::FirstNextSlot;
        use super::super::accounted_machine_next::{NextPayload, NextTaskKind};

        let retained = request(FunctionId(2));
        let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
        let admitted = super::super::admit::admit_accounted(&owner).unwrap();
        let mut reached = false;
        lower_accounted_with(&admitted, |view| {
            let CandidateFault::Backedge(rows) = view else {
                return;
            };
            reached = true;
            let initial = rows.first().unwrap().before.commit;
            let publication = initial.publication.unwrap();
            assert!(matches!(publication.value, CalleeValue::Range(_, 13)));
            assert_eq!(initial.machine.next.machine.machine.steps, 21);
            let mut updates = rows
                .iter()
                .filter(|row| row.phase == BackedgePhase::PublishField);
            for expected in [13, 63] {
                let update = updates.next().unwrap();
                let NextPayload::CommitField { local, field, .. } = update.task.payload else {
                    panic!("expected a field destination");
                };
                assert_ne!(local, publication.local);
                let (CalleeValue::Record(_, before), CalleeValue::Record(_, after)) = (
                    update.before.commit.machine.next.machine.slot_value,
                    update.after.commit.machine.next.machine.slot_value,
                ) else {
                    panic!("the record owner remains available across the update");
                };
                for (old, new) in before.into_iter().zip(after) {
                    assert_eq!(old.0, new.0);
                    assert_eq!(old.1, new.1);
                    assert_eq!(new.2, if old.0 == field { expected } else { old.2 });
                }
            }
            assert!(updates.next().is_none());
            for row in rows.iter() {
                assert_eq!(row.after.commit.publication, Some(publication));
                assert_eq!(
                    row.after.commit.machine.next.local_state,
                    FirstNextSlot::Available(publication.value),
                );
            }
            let endpoint = rows.last().unwrap();
            assert_eq!(endpoint.phase, BackedgePhase::QueueSelectedDrive);
            let state = endpoint.after.commit.machine.next.machine;
            assert_eq!(state.block, publication.block);
            assert_eq!(state.machine.statement_cursor, 0);
            assert_eq!((state.machine.steps, state.machine.storage), (37, 1264));
            assert_eq!((state.machine.queue_len, state.machine.values_len), (1, 0));
            assert_eq!(state.machine.queue[0].unwrap().kind, NextTaskKind::Drive);
        })
        .unwrap();
        assert!(reached);
        drop(admitted);
        owner.finish_closed().unwrap();
        assert_eq!(retained.attempt_storage_snapshot().0, 0);
    }

    #[test]
    fn first_compute_backedge_rejects_mutated_updates_and_cannot_resume() {
        use super::super::accounted_machine_first_backedge::BackedgePhase;
        use super::super::accounted_machine_next::{NextPayload, NextTaskKind};

        for case in 0..8 {
            let retained = request(FunctionId(2));
            let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            let mut reached = false;
            let failure = lower_accounted_with(&admitted, |view| {
                let CandidateFault::Backedge(mut rows) = view else {
                    return;
                };
                reached = true;
                let update = rows
                    .iter()
                    .position(|row| row.phase == BackedgePhase::PublishField)
                    .unwrap();
                let decrement = rows
                    .iter()
                    .rposition(|row| row.phase == BackedgePhase::PublishField)
                    .unwrap();
                let backedge = rows
                    .iter()
                    .rposition(|row| row.phase == BackedgePhase::FollowGoto)
                    .unwrap();
                let commit = rows
                    .iter()
                    .position(|row| {
                        row.phase == BackedgePhase::PopTask && row.task.kind == NextTaskKind::Commit
                    })
                    .unwrap();
                match case {
                    0 => rows[backedge].after.commit.machine.next.machine.block = BasicBlockId(2),
                    1 => rows[update] = rows[update + 1],
                    2 => rows[decrement] = rows[update],
                    3 => {
                        let wrong = rows[update].after.commit.machine.next.local;
                        let NextPayload::CommitField { local, .. } = &mut rows[update].task.payload
                        else {
                            panic!("expected a field destination");
                        };
                        *local = wrong;
                    }
                    4 => {
                        rows[backedge]
                            .before
                            .commit
                            .machine
                            .next
                            .machine
                            .machine
                            .statement_cursor = 0;
                    }
                    5 => {
                        let queue = &mut rows[commit]
                            .before
                            .commit
                            .machine
                            .next
                            .machine
                            .machine
                            .queue;
                        assert!(queue[0].is_some() && queue[1].is_some());
                        queue.swap(0, 1);
                    }
                    6 => rows.swap(update, decrement),
                    7 => {
                        let endpoint = rows.last_mut().unwrap();
                        let queued = &mut endpoint.after.commit.machine.next.machine.machine.queue;
                        queued[0].as_mut().unwrap().attempt_id ^= 1;
                    }
                    _ => unreachable!(),
                }
            })
            .unwrap_err();
            assert!(
                reached,
                "control {case} stopped before the backedge checker"
            );
            assert_eq!(
                failure.kind,
                ErrorKind::Integrity("N1 original compute first backedge")
            );
            assert_eq!(owner.work(0).unwrap_err(), failure);
            assert_eq!(
                lower_accounted_with(&admitted, |_| panic!("rejected attempt resumed"))
                    .unwrap_err(),
                failure,
            );
            drop(admitted);
            assert_eq!(owner.finish_closed().unwrap_err(), failure);
            assert_eq!(retained.attempt_storage_snapshot().0, 0);
        }
    }

    #[test]
    fn scalar_commit_consumes_the_checked_return_and_preserves_the_continuing_drive() {
        use super::super::accounted_machine_callee::CalleeValue;
        use super::super::accounted_machine_first_next::FirstNextSlot;
        use super::super::accounted_machine_next::NextPayload;

        let retained = request(FunctionId(2));
        let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
        let admitted = super::super::admit::admit_accounted(&owner).unwrap();
        let mut pending = None;
        let mut observed = false;
        lower_accounted_with(&admitted, |view| match view {
            CandidateFault::ScalarCommitQueue(queue, validate) => {
                validate(queue).unwrap();
                pending = Some((queue[0].unwrap(), queue[1].unwrap()));
            }
            CandidateFault::Backedge(rows) => {
                let (drive, commit) = pending.unwrap();
                let NextPayload::Commit(destination) = commit.payload else {
                    panic!("expected the original scalar destination");
                };
                let previous = rows.first().unwrap().before.commit;
                let publication = previous.publication.unwrap();
                assert_eq!(publication.request_id, commit.request_id);
                assert_eq!(publication.attempt_id, owner.identity());
                assert_eq!(publication.root, FunctionId(2));
                assert_eq!(publication.frame, 0);
                assert_eq!(publication.local, destination.local);
                assert_eq!(publication.block, destination.block);
                assert_eq!(
                    publication.operation,
                    usize::try_from(commit.operation).unwrap()
                );
                assert_eq!(publication.origin, destination.origin);
                assert_eq!(publication.occurrence, 1);
                assert!(matches!(publication.value, CalleeValue::Range(_, 13)));
                assert_eq!(
                    previous.machine.next.local_state,
                    FirstNextSlot::Available(publication.value)
                );
                assert!(previous.machine.frame.is_none());
                let machine = previous.machine.next.machine.machine;
                assert_eq!(machine.queue, [Some(drive), None, None, None, None, None]);
                assert_eq!(machine.queue_len, 1);
                assert_eq!(machine.values, [None; 2]);
                assert_eq!(machine.values_len, 0);
                assert_eq!(machine.held, None);
                assert_eq!(
                    (machine.statement_cursor, machine.steps, machine.storage),
                    (1, 21, 1264)
                );
                observed = true;
            }
            _ => {}
        })
        .unwrap();
        assert!(observed);
        drop(admitted);
        owner.finish_closed().unwrap();
        assert_eq!(retained.attempt_storage_snapshot().0, 0);
    }

    #[test]
    fn scalar_commit_rejects_restored_or_redirected_live_queue_before_pop() {
        use super::super::accounted_machine_next::NextPayload;

        for case in 0..10 {
            let retained = request(FunctionId(2));
            let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            let mut reached_guard = false;
            let mut reached_backedge = false;
            let failure = lower_accounted_with(&admitted, |view| match view {
                CandidateFault::ScalarCommitQueue(queue, validate) => {
                    reached_guard = true;
                    let original = *queue;
                    let task = queue[1].as_mut().unwrap();
                    let NextPayload::Commit(mut destination) = task.payload else {
                        panic!("expected scalar destination");
                    };
                    match case {
                        0 => destination.frame = 2,
                        1 | 9 => destination.local.0 ^= 1,
                        2 => destination.origin.span.start += 1,
                        3 => task.operation += 1,
                        4 => task.expression = Some(task.origin),
                        5 => destination.continuation_statement = 0,
                        6 => destination.continuation_block.0 += 1,
                        7 | 8 => {}
                        _ => unreachable!(),
                    }
                    task.payload = NextPayload::Commit(destination);
                    match case {
                        7 => queue.swap(0, 1),
                        8 => {
                            // Exchange destination-bearing payloads while
                            // retaining queue length and both task identities.
                            let redirected = task.payload;
                            queue[0].as_mut().unwrap().payload = redirected;
                            queue[1].as_mut().unwrap().payload = NextPayload::None;
                        }
                        9 => {
                            let failed = validate(queue).unwrap_err();
                            *queue = original;
                            assert_eq!(validate(queue).unwrap_err(), failed);
                        }
                        _ => {}
                    }
                }
                CandidateFault::Backedge(_) => reached_backedge = true,
                _ => {}
            })
            .unwrap_err();
            assert!(
                reached_guard,
                "case {case} stopped before the scalar destination guard"
            );
            assert!(!reached_backedge, "case {case} resumed caller work");
            assert_eq!(
                failure.kind,
                ErrorKind::Integrity("N1 independent scalar Commit destination")
            );
            assert_eq!(owner.work(0).unwrap_err(), failure);
            let resumed = lower_accounted_with(&admitted, |_| panic!("rejected attempt resumed"));
            assert_eq!(resumed.unwrap_err(), failure);
            drop(admitted);
            assert_eq!(owner.finish_closed().unwrap_err(), failure);
            assert_eq!(retained.attempt_storage_snapshot().0, 0);
            run_accounted_slice(&retained, WORK, STORAGE).unwrap();
        }
    }
    #[test]
    fn reused_next_vacates_only_the_available_first_publication() {
        use super::super::accounted_machine_callee::CalleeValue;
        use super::super::accounted_machine_first_next::FirstNextSlot;
        use super::super::accounted_machine_reused_next::ReusePhase;
        let retained = request(FunctionId(2));
        let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
        let admitted = super::super::admit::admit_accounted(&owner).unwrap();
        let mut checked = false;
        lower_accounted_with(&admitted, |view| {
            let CandidateFault::ReusedNext(rows) = view else {
                return;
            };
            checked = true;
            let at = rows
                .iter()
                .position(|row| row.phase == ReusePhase::ReusedLocalCut)
                .unwrap();
            let cut = rows[at];
            let vacancy = rows[at + 1];
            let old = cut.before.backedge.commit.publication.unwrap();
            assert_eq!(old.request_id, owner.request_identity());
            assert_eq!(old.attempt_id, owner.identity());
            assert_eq!(old.occurrence, 1);
            assert!(matches!(old.value, CalleeValue::Range(_, 13)));
            assert_eq!(cut.after, cut.before);
            assert_eq!(
                cut.after.backedge.commit.machine.next.local_state,
                FirstNextSlot::Available(old.value)
            );
            assert_eq!(cut.gate.unwrap().prospective, 1264);
            assert!(rows[..=at].iter().all(|row| row.after.vacancy.is_none()));
            assert_eq!(vacancy.phase, ReusePhase::VacateOld);
            assert_eq!(vacancy.after.vacancy, Some(old));
            assert_eq!(
                vacancy.after.backedge.commit.machine.next.local_state,
                FirstNextSlot::Uninitialized
            );
            assert_eq!(
                vacancy.before.backedge.commit.machine.next.machine.machine,
                vacancy.after.backedge.commit.machine.next.machine.machine
            );
            assert!(rows[at + 1..]
                .iter()
                .all(|row| row.after.vacancy == Some(old)));
        })
        .unwrap();
        assert!(checked);
        // A stale StepEntry can be reconstructed as data, but the attempt
        // owns the one-shot claim for building the actual Return chronology.
        let mut reached_return = false;
        let duplicate = lower_accounted_with(&admitted, |view| {
            reached_return |= matches!(view, CandidateFault::StepBody(_));
        })
        .unwrap_err();
        assert!(!reached_return);
        assert_eq!(
            duplicate.kind,
            ErrorKind::Integrity("N1 duplicate compute step body")
        );
        drop(admitted);
        assert_eq!(owner.finish_closed().unwrap_err(), duplicate);
        assert_eq!(retained.attempt_storage_snapshot().0, 0);
        run_accounted_slice(&retained, WORK, STORAGE).unwrap();
        assert_eq!(retained.attempt_storage_snapshot().0, 0);
    }

    #[test]
    fn reused_next_checker_rejects_forged_vacancy_and_reordered_suffix() {
        use super::super::accounted_machine_reused_next::ReusePhase;
        for case in 0..8 {
            let retained = request(FunctionId(2));
            let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            let mut reached = false;
            let failed = lower_accounted_with(&admitted, |view| match view {
                CandidateFault::ReusedNext(mut rows) => {
                    reached = true;
                    let at = rows.iter().position(|row| row.phase == ReusePhase::VacateOld).unwrap();
                    match case {
                        0 => rows.swap(at - 1, at),
                        1 => rows[at].after.vacancy = None,
                        2 => rows[at].after.vacancy.as_mut().unwrap().attempt_id += 1,
                        3 => rows[at].after.vacancy.as_mut().unwrap().occurrence = 2,
                        4 => rows[at].after.vacancy.as_mut().unwrap().local = crate::hir::LocalId(0),
                        5 => rows[at + 1] = rows[at],
                        6 => rows.swap(at, at + 2),
                        7 => {
                            let last = rows.last_mut().unwrap();
                            last.after.backedge.commit.machine.next.local_state = last.before.backedge.commit.publication
                                .map(|old| super::super::accounted_machine_first_next::FirstNextSlot::Available(old.value))
                                .unwrap();
                        }
                        _ => unreachable!(),
                    }
                }
                CandidateFault::ReuseCuts(_) => panic!("rejected reuse reached cut computation"),
                _ => {}
            }).unwrap_err();
            assert!(reached);
            assert_eq!(
                failed.kind,
                ErrorKind::Integrity("N1 second compute next Let")
            );
            assert_eq!(lower_accounted(&admitted).unwrap_err(), failed);
            drop(admitted);
            assert_eq!(owner.finish_closed().unwrap_err(), failed);
            assert_eq!(retained.attempt_storage_snapshot().0, 0);
        }
    }
    #[test]
    fn second_compute_step_binds_successor_and_next_reuse() {
        use super::super::accounted_machine_callee::CalleeValue;
        use super::super::accounted_machine_first_next::FirstNextSlot;
        use super::super::accounted_machine_follow_cuts::FollowCutDimension;
        use super::super::accounted_machine_reuse_cuts::{ReuseCutOutcome, ReuseSegment};
        use super::super::accounted_machine_reused_next::ReusePhase;
        let retained = request(FunctionId(2));
        let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
        let admitted = super::super::admit::admit_accounted(&owner).unwrap();
        let mut first = None;
        let mut second = None;
        let mut following = [None; 2];
        lower_accounted_with(&admitted, |view| match view {
            CandidateFault::ReusedNext(rows) => {
                first = rows.last().unwrap().after.vacancy;
                assert_eq!(first.unwrap().occurrence, 1);
            }
            CandidateFault::ReusedEntry(2, rows) => {
                assert_eq!(rows.len(), 16);
                assert_eq!(rows[0].before.next.machine.machine.steps, 39);
                let frame = rows.last().unwrap().after.frame.unwrap();
                assert_eq!(frame.frame, 3);
                assert!(matches!(
                    frame.parameter_value,
                    Some(CalleeValue::Range(_, 13))
                ));
            }
            CandidateFault::ReusedBody(2, rows) => {
                let after = rows.last().unwrap().after;
                let state = after.next.machine.machine;
                assert!(after.frame.is_none());
                assert_eq!((state.steps, state.storage, state.queue_len), (45, 1264, 2));
                assert!(matches!(state.values[0], Some(CalleeValue::Range(_, 16))));
            }
            CandidateFault::ReusedCommit(2, rows) => {
                let publish = rows.last().unwrap().after;
                let id = publish.publication.unwrap();
                assert_eq!(id.occurrence, 2);
                assert_ne!(Some(id), first);
                assert_eq!(
                    publish.machine.next.local_state,
                    FirstNextSlot::Available(id.value)
                );
                assert!(matches!(id.value, CalleeValue::Range(_, 16)));
                second = Some(id);
            }
            CandidateFault::ReusedBackedge(2, rows) => {
                let last = rows.last().unwrap().after.commit;
                assert_eq!(last.publication, second);
                assert_eq!(last.machine.next.machine.machine.steps, 61);
                let CalleeValue::Record(_, fields) = last.machine.next.machine.slot_value else {
                    panic!("caller record is live");
                };
                assert!(fields
                    .iter()
                    .any(|field| field.0 == crate::hir::FieldId(0) && field.2 == 16));
                assert!(fields
                    .iter()
                    .any(|field| field.0 == crate::hir::FieldId(1) && field.2 == 62));
            }
            CandidateFault::FollowingReuse(2, rows) => {
                let i = rows
                    .iter()
                    .position(|row| row.phase == ReusePhase::ReusedLocalCut)
                    .unwrap();
                assert_eq!(rows[i].before, rows[i].after);
                assert_eq!(rows[i].after.vacancy, None);
                assert_eq!(rows[i + 1].phase, ReusePhase::VacateOld);
                assert_eq!(rows[i + 1].after.vacancy, second);
                let let_gate = rows
                    .iter()
                    .position(|row| row.phase == ReusePhase::LetFuel)
                    .unwrap();
                following = [Some(let_gate), Some(rows.len() - 1)];
                assert_eq!(
                    rows[let_gate]
                        .before
                        .backedge
                        .commit
                        .machine
                        .next
                        .machine
                        .machine
                        .steps,
                    61
                );
                let end = rows.last().unwrap().after;
                assert_eq!(end.vacancy, second);
                assert_eq!(end.backedge.commit.machine.next.machine.machine.steps, 63);
            }
            CandidateFault::FollowingCuts(2, rows) => {
                assert_eq!(rows.len(), 28);
                assert!(rows.iter().all(|row| row.prior_vacancy == first));
                for (fuel, index) in [(61, following[0]), (62, following[1])] {
                    let stop = rows
                        .iter()
                        .find(|r| {
                            r.dimension == FollowCutDimension::Fuel && r.inclusive_min == fuel
                        })
                        .unwrap();
                    let ReuseCutOutcome::Blocked { point, gate } = stop.outcome else {
                        panic!("must stop at the original fuel gate");
                    };
                    assert_eq!((stop.inclusive_max, gate.prospective), (fuel, fuel + 1));
                    assert_eq!(point.segment, ReuseSegment::Reuse);
                    assert_eq!(Some(point.row), index);
                }
                let allowance = rows
                    .iter()
                    .find(|r| r.dimension == FollowCutDimension::Fuel && r.inclusive_min == 63)
                    .unwrap();
                assert!(matches!(allowance.outcome, ReuseCutOutcome::Endpoint(point)
                    if point.segment == ReuseSegment::Reuse && Some(point.row) == following[1]));
                assert_eq!(rows.last().unwrap().inclusive_min, 1328);
            }
            _ => {}
        })
        .unwrap();
        assert!(second.is_some() && following.iter().all(Option::is_some));
        drop(admitted);
        owner.finish_closed().unwrap();
        assert_eq!(retained.attempt_storage_snapshot().0, 0);
    }

    #[test]
    fn second_compute_continuation_rejects_changed_tasks_publications_and_stop_states() {
        use super::super::accounted_machine_first_backedge::BackedgePhase;
        use super::super::accounted_machine_next::NextPayload;
        use super::super::accounted_machine_reused_next::ReusePhase;
        use super::super::accounted_machine_step_entry::ReusedEntryPop;

        for case in 0..10 {
            let retained = request(FunctionId(2));
            let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            let mut injected = false;
            let mut restored_error = None;
            let failure = lower_accounted_with(&admitted, |view| {
                assert!(!injected, "rejection reached a later stage");
                match view {
                    CandidateFault::ReusedEntryQueue(2, phase, queue)
                        if matches!(
                            (case, phase),
                            (0, ReusedEntryPop::Argument) | (1, ReusedEntryPop::Invoke)
                        ) =>
                    {
                        let top = queue.iter_mut().rfind(|slot| slot.is_some()).unwrap();
                        top.as_mut().unwrap().operation += 1;
                        injected = true;
                    }
                    CandidateFault::ReusedEntry(2, mut rows) if case == 2 => {
                        rows.last_mut().unwrap().after.frame.as_mut().unwrap().frame = 2;
                        injected = true;
                    }
                    CandidateFault::ReusedBody(2, mut rows) if case == 3 => {
                        let end = rows.last_mut().unwrap();
                        end.after.next.machine.machine.queue.swap(0, 1);
                        injected = true;
                    }
                    CandidateFault::ReusedCommitQueue(2, queue, probe) if case == 4 => {
                        let saved = *queue;
                        let NextPayload::Commit(destination) =
                            &mut queue[1].as_mut().unwrap().payload
                        else {
                            panic!("scalar Commit")
                        };
                        destination.local = crate::hir::LocalId(0);
                        let error = probe(queue).unwrap_err();
                        *queue = saved;
                        assert_eq!(probe(queue).unwrap_err(), error);
                        restored_error = Some(error);
                        injected = true;
                    }
                    CandidateFault::ReusedCommit(2, mut rows) if case == 5 || case == 6 => {
                        let last = &mut rows.last_mut().unwrap().after.publication;
                        if case == 5 {
                            *last = None;
                        } else {
                            last.as_mut().unwrap().occurrence = 1;
                        }
                        injected = true;
                    }
                    CandidateFault::ReusedBackedge(2, mut rows) if case == 7 => {
                        let jump = rows
                            .iter_mut()
                            .rev()
                            .find(|row| row.phase == BackedgePhase::FollowGoto)
                            .unwrap();
                        jump.after.commit.machine.next.machine.block =
                            jump.before.commit.machine.next.machine.block;
                        injected = true;
                    }
                    CandidateFault::FollowingReuse(2, mut rows) if case == 8 => {
                        let old = rows
                            .iter_mut()
                            .find(|row| row.phase == ReusePhase::VacateOld)
                            .unwrap()
                            .after
                            .vacancy
                            .as_mut()
                            .unwrap();
                        old.occurrence = 1;
                        injected = true;
                    }
                    CandidateFault::FollowingCuts(2, mut rows) if case == 9 => {
                        rows[0].outcome = rows[1].outcome;
                        injected = true;
                    }
                    _ => {}
                }
            })
            .unwrap_err();
            assert!(injected);
            assert!(matches!(failure.kind, ErrorKind::Integrity(_)));
            if let Some(observed) = restored_error {
                assert_eq!(observed, failure);
            }
            let balance = owner.remaining();
            assert_eq!(lower_accounted(&admitted).unwrap_err(), failure);
            assert_eq!(owner.remaining(), balance);
            drop(admitted);
            assert_eq!(owner.finish_closed().unwrap_err(), failure);
            assert_eq!(retained.attempt_storage_snapshot().0, 0);
        }
    }

    #[test]
    fn third_compute_step_checks_false_arm_and_fourth_reuse() {
        use super::super::accounted_machine_callee::{CalleeGate, CalleeValue};
        use super::super::accounted_machine_first_backedge::BackedgePhase;
        use super::super::accounted_machine_first_next::FirstNextSlot;
        use super::super::accounted_machine_follow_cuts::FollowCutDimension;
        use super::super::accounted_machine_next::{NextGate, NextPayload};
        use super::super::accounted_machine_reuse_cuts::{ReuseCutOutcome, ReuseSegment};
        use super::super::accounted_machine_reused_next::ReusePhase;
        use super::super::accounted_machine_step_entry::StepEntryPhase;
        use crate::hir::FieldId;

        let retained = request(FunctionId(2));
        let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
        let admitted = super::super::admit::admit_accounted(&owner).unwrap();
        let mut second = None;
        let mut third = None;
        let mut reached = [false; 7];
        let mut next_points = [None; 2];
        lower_accounted_with(&admitted, |view| match view {
            CandidateFault::FollowingReuse(2, rows) => {
                second = rows.last().unwrap().after.vacancy;
                assert_eq!(second.unwrap().occurrence, 2);
            }
            CandidateFault::ReusedEntry(3, rows) => {
                reached[0] = true;
                let depth = rows.first().unwrap();
                assert_eq!(depth.phase, StepEntryPhase::ExpressionDepth);
                assert_eq!(
                    depth.gate,
                    Some(CalleeGate {
                        kind: NextGate::ExpressionDepth,
                        prospective: 1
                    })
                );
                assert_eq!(depth.before, depth.after);
                assert_eq!(depth.before.next.machine.machine.steps, 63);
                assert_eq!(depth.before.next.local_state, FirstNextSlot::Uninitialized);
                assert!(depth.before.frame.is_none());
                let after = rows.last().unwrap().after;
                assert_eq!(after.next.machine.machine.steps, 65);
                let frame = after.frame.unwrap();
                assert_eq!(frame.frame, 4);
                assert!(matches!(
                    frame.parameter_value,
                    Some(CalleeValue::Range(_, 16))
                ));
            }
            CandidateFault::ReusedBody(3, rows) => {
                reached[1] = true;
                let after = rows.last().unwrap().after;
                let machine = after.next.machine.machine;
                assert!(after.frame.is_none());
                assert_eq!(
                    (machine.steps, machine.storage, machine.queue_len),
                    (69, 1264, 2)
                );
                assert!(matches!(machine.values[0], Some(CalleeValue::Range(_, 19))));
            }
            CandidateFault::ReusedCommit(3, rows) => {
                reached[2] = true;
                let stored = rows.last().unwrap().after;
                let publication = stored.publication.unwrap();
                assert_eq!(publication.occurrence, 3);
                assert_ne!(Some(publication), second);
                assert!(matches!(publication.value, CalleeValue::Range(_, 19)));
                assert_eq!(
                    stored.machine.next.local_state,
                    FirstNextSlot::Available(publication.value)
                );
                third = Some(publication);
            }
            CandidateFault::ReusedBackedge(3, rows) => {
                reached[3] = true;
                assert_eq!(rows.len(), 124);
                let branch = rows
                    .iter()
                    .find(|r| r.phase == BackedgePhase::SelectBlock)
                    .unwrap();
                let NextPayload::Select {
                    then_target,
                    else_target,
                } = branch.task.payload
                else {
                    panic!("inner Select");
                };
                assert_ne!(then_target, else_target);
                assert_eq!(
                    branch.before.commit.machine.next.machine.pending_predicate,
                    Some(false)
                );
                assert_eq!(branch.after.commit.machine.next.machine.block, else_target);
                let mut writes = rows
                    .iter()
                    .filter(|r| r.phase == BackedgePhase::PublishField);
                for (left, fuel) in [(62, 77), (61, 82)] {
                    let state = writes.next().unwrap().after.commit;
                    assert_eq!(state.publication, third);
                    assert_eq!(state.machine.next.machine.machine.steps, fuel);
                    let CalleeValue::Record(_, fields) = state.machine.next.machine.slot_value
                    else {
                        panic!("checked state record");
                    };
                    for (field, number) in [(FieldId(0), 18), (FieldId(1), left)] {
                        assert!(fields
                            .iter()
                            .any(|item| item.0 == field && item.2 == number));
                    }
                }
                assert!(writes.next().is_none());
                assert_eq!(
                    rows.last()
                        .unwrap()
                        .after
                        .commit
                        .machine
                        .next
                        .machine
                        .machine
                        .steps,
                    87
                );
            }
            CandidateFault::FollowingReuse(3, rows) => {
                reached[4] = true;
                let old = third.unwrap();
                let cut = rows
                    .iter()
                    .position(|r| r.phase == ReusePhase::ReusedLocalCut)
                    .unwrap();
                assert_eq!(rows[cut].before, rows[cut].after);
                assert!(rows[..=cut].iter().all(|r| r.after.vacancy.is_none()));
                assert_eq!(
                    rows[cut].after.backedge.commit.machine.next.local_state,
                    FirstNextSlot::Available(old.value),
                );
                assert_eq!(rows[cut + 1].phase, ReusePhase::VacateOld);
                assert!(rows[cut + 1..].iter().all(|r| r.after.vacancy == Some(old)));
                next_points = [
                    rows.iter().position(|r| r.phase == ReusePhase::LetFuel),
                    Some(rows.len() - 1),
                ];
                let last = rows.last().unwrap();
                assert_eq!(last.phase, ReusePhase::InitializerFuel);
                assert_eq!(
                    last.after
                        .backedge
                        .commit
                        .machine
                        .next
                        .machine
                        .machine
                        .steps,
                    89
                );
            }
            CandidateFault::FollowingCuts(3, rows) => {
                reached[5] = true;
                assert_eq!(rows.len(), 30);
                assert!(rows.iter().all(|r| r.prior_vacancy == second));
                let fuel_row = |limit| {
                    rows.iter()
                        .find(|r| {
                            r.dimension == FollowCutDimension::Fuel && r.inclusive_min == limit
                        })
                        .unwrap()
                };
                for (limit, expected_row) in [(87, next_points[0]), (88, next_points[1])] {
                    let row = fuel_row(limit);
                    let ReuseCutOutcome::Blocked { point, gate } = row.outcome else {
                        panic!("fourth Let must stop at its original gate");
                    };
                    assert_eq!((row.inclusive_max, gate.prospective), (limit, limit + 1));
                    assert_eq!(point.segment, ReuseSegment::Reuse);
                    assert_eq!(Some(point.row), expected_row);
                }
                assert!(
                    matches!(fuel_row(89).outcome, ReuseCutOutcome::Endpoint(point)
                    if point.segment == ReuseSegment::Reuse && Some(point.row) == next_points[1])
                );
                assert_eq!(rows.last().unwrap().inclusive_min, 1328);
            }
            CandidateFault::ReusedEntry(4, rows) => {
                reached[6] = true;
                let depth = rows.first().unwrap();
                assert_eq!(depth.phase, StepEntryPhase::ExpressionDepth);
                assert_eq!(depth.gate.unwrap().prospective, 1);
                assert_eq!(depth.before, depth.after);
                assert_eq!(depth.before.next.machine.machine.steps, 89);
                assert_eq!(depth.before.next.local_state, FirstNextSlot::Uninitialized);
                assert!(depth.before.frame.is_none());
            }
            _ => {}
        })
        .unwrap();
        assert_eq!(reached, [true; 7]);
        drop(admitted);
        owner.finish_closed().unwrap();
        assert_eq!(retained.attempt_storage_snapshot().0, 0);
    }

    fn check_root_return_storage_cuts(
        rows: &[super::super::accounted_machine_first_backedge::BackedgeRow],
        admitted: &super::super::admit::AdmittedAttempt<'_, '_>,
    ) {
        use super::super::accounted_machine_callee::{CalleeGate, CalleeValue};
        use super::super::accounted_machine_first_backedge::{BackedgePhase, RootReturnState};
        use super::super::accounted_machine_next::{NextGate, NextTaskKind};
        use crate::execution::contract::Role;
        use crate::hir::{ExprKind, ExprType};

        let attempt = admitted.attempt();
        let contract = admitted.contract();
        let root = attempt.root();
        let function = contract.executable.function(root).unwrap();
        let mut returns = function.blocks().filter_map(|(id, block)| {
            let Terminator::Return { value } = block.terminator() else {
                return None;
            };
            Some((id, block.statements().len(), value))
        });
        let (exit, statement, operand) = returns.next().unwrap();
        assert!(returns.next().is_none());
        let (ExprKind::Local(local), ExprType::Record(record)) = (&operand.kind, operand.ty) else {
            panic!("the original Return must move its record local");
        };
        let origin = contract.executable.origin(root, exit).unwrap();
        let operation = |role, span| {
            let site = contract
                .sites()
                .iter()
                .find(|site| {
                    (
                        site.function,
                        site.block,
                        site.statement,
                        site.role,
                        site.origin,
                    ) == (root, exit, statement, role, span)
                })
                .unwrap();
            u32::try_from(site.ordinal + 1).unwrap()
        };

        assert_eq!(rows.len(), 139);
        let tail = &rows[rows.len() - 15..];
        assert!(tail
            .iter()
            .filter_map(|row| row.gate.map(|gate| (gate.kind, gate.prospective)))
            .eq([
                (NextGate::Fuel, 1674),
                (NextGate::Fuel, 1675),
                (NextGate::ExpressionDepth, 1),
                (NextGate::Storage, 1264),
                (NextGate::Storage, 1264),
                (NextGate::Storage, 1264),
            ]));
        let [_, _, _, _, _, _, depth, lookup, moved, operand_pub, _, taken, return_pub, _, _] =
            tail
        else {
            panic!("the terminating occurrence must retain all fifteen Return rows");
        };
        assert_eq!(depth.phase, BackedgePhase::Depth);
        assert_eq!(lookup.phase, BackedgePhase::LookupRootRecord(*local));
        assert_eq!(moved.phase, BackedgePhase::MoveRootRecord);
        assert_eq!(operand_pub.phase, BackedgePhase::PublishValue);
        assert_eq!(taken.phase, BackedgePhase::TakeRootReturn);
        assert_eq!(return_pub.phase, BackedgePhase::PublishValue);
        for boundary in [lookup, operand_pub, return_pub] {
            assert_eq!(
                boundary.gate,
                Some(CalleeGate {
                    kind: NextGate::Storage,
                    prospective: 1264,
                })
            );
        }
        assert_eq!(moved.gate, None);
        assert_eq!(taken.gate, None);
        assert_eq!(lookup.task, depth.task);
        assert_eq!(lookup.task, moved.task);
        assert_eq!(lookup.task, operand_pub.task);
        assert_eq!(lookup.task.kind, NextTaskKind::Eval);
        assert_eq!(
            lookup.task.operation,
            operation(Role::Expression, operand.span)
        );
        assert_eq!(lookup.task.expression, Some(operand.span));
        assert_eq!(lookup.task.origin, origin.span);
        assert_eq!(lookup.origin, origin);
        assert_eq!(lookup.task.root, root);
        assert_eq!(lookup.task.frame, 0);
        assert_eq!(lookup.task.request_id, attempt.request_identity());
        assert_eq!(lookup.task.attempt_id, attempt.identity());
        assert_eq!(return_pub.task.kind, NextTaskKind::Return);
        assert_eq!(
            return_pub.task.operation,
            operation(Role::Terminator, origin.span)
        );
        assert_eq!(return_pub.task, taken.task);

        assert_eq!(depth.after, lookup.before);
        assert_eq!(lookup.before, lookup.after);
        assert_eq!(lookup.after, moved.before);
        assert_eq!(moved.after, operand_pub.before);
        assert_eq!(taken.after, return_pub.before);
        assert_eq!(lookup.before.root_return, RootReturnState::Live);
        assert_eq!(lookup.before.commit.publication.unwrap().occurrence, 64);
        let source = lookup.before.commit.machine.next.machine;
        assert!(matches!(source.slot_value, CalleeValue::Record(id, _) if id == record));
        assert_eq!((source.machine.held, source.machine.values_len), (None, 0));
        assert_eq!(source.machine.steps, 1675);
        assert_eq!(source.machine.frame_count, 1);
        assert_eq!(source.block, exit);
        assert_eq!(source.machine.storage, 1264);
        for publication in [operand_pub, return_pub] {
            assert_eq!(publication.before.root_return, RootReturnState::Moved);
            let before = publication.before.commit.machine.next.machine.machine;
            let after = publication.after.commit.machine.next.machine.machine;
            assert_eq!(
                (before.storage, before.held),
                (1216, Some(source.slot_value))
            );
            assert_eq!((after.storage, after.held), (1264, None));
            assert_eq!(after.values, [Some(source.slot_value), None]);
        }
    }

    #[test]
    fn compute_recurrence_checks_every_publication_and_closes_at_root_return() {
        use super::super::accounted_machine_callee::CalleeValue;
        use super::super::accounted_machine_first_backedge::BackedgePhase;
        use super::super::accounted_machine_first_next::FirstNextSlot;
        use super::super::accounted_machine_follow_cuts::FollowCutDimension;
        use super::super::accounted_machine_next::NextGate;
        use super::super::accounted_machine_reuse_cuts::{ReuseCutOutcome, ReuseSegment};
        use super::super::accounted_machine_reused_next::ReusePhase;
        use crate::hir::FieldId;

        let retained = request(FunctionId(2));
        let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
        let admitted = super::super::admit::admit_accounted(&owner).unwrap();
        let mut occurrence = 1;
        let mut last_vacancy = None;
        let mut publication = None;
        let mut terminal_row = None;
        let mut terminal_cuts = false;
        lower_accounted_with(&admitted, |view| match view {
            CandidateFault::ReusedNext(rows) => {
                last_vacancy = rows.last().unwrap().after.vacancy;
                assert_eq!(last_vacancy.unwrap().occurrence, 1);
            }
            CandidateFault::ReusedEntry(current, rows) => {
                occurrence += 1;
                assert_eq!(current, occurrence);
                let frame = rows.last().unwrap().after.frame.unwrap();
                assert_eq!(frame.frame, u32::from(current) + 1);
                if current >= 4 {
                    assert!(
                        matches!(frame.parameter_value, Some(CalleeValue::Range(_, value))
                        if value == 2 * i64::from(current) + 10)
                    );
                    assert_eq!(
                        rows.first().unwrap().before.next.machine.machine.steps,
                        89 + 26 * (u64::from(current) - 4)
                    );
                }
            }
            CandidateFault::ReusedCommit(current, rows) => {
                let published = rows.last().unwrap().after.publication.unwrap();
                assert_eq!(published.occurrence, current);
                assert_eq!(last_vacancy.unwrap().occurrence + 1, current);
                if current >= 3 {
                    assert!(matches!(published.value, CalleeValue::Range(_, value)
                        if value == 2 * i64::from(current) + 13));
                }
                publication = Some(published);
            }
            CandidateFault::FollowingReuse(current, rows) => {
                assert!((2..64).contains(&current));
                let mut vacated = rows.iter().filter(|row| row.phase == ReusePhase::VacateOld);
                let vacancy = vacated.next().unwrap();
                assert_eq!(vacancy.before.vacancy, None);
                assert_eq!(vacancy.after.vacancy, publication);
                assert_eq!(rows.last().unwrap().after.vacancy, publication);
                assert!(vacated.next().is_none());
                last_vacancy = publication;
            }
            CandidateFault::ReusedBackedge(64, rows) => {
                check_root_return_storage_cuts(&rows, &admitted);
                let end = rows.last().unwrap();
                assert_eq!(end.phase, BackedgePhase::DeliverRootReturn);
                assert_eq!(end.after.commit.publication, publication);
                assert_eq!(
                    end.after.commit.machine.next.local_state,
                    FirstNextSlot::Absent
                );
                let machine = end.after.commit.machine.next.machine.machine;
                assert_eq!(
                    (machine.steps, machine.frame_count, machine.queue_len),
                    (1675, 0, 0)
                );
                let Some(CalleeValue::Record(_, fields)) = machine.held else {
                    panic!("the root Return must deliver the moved record");
                };
                for (id, value) in [(FieldId(0), 140), (FieldId(1), 0)] {
                    assert!(fields.iter().any(|field| field.0 == id && field.2 == value));
                }
                terminal_row = Some(rows.len() - 1);
            }
            CandidateFault::FollowingCuts(64, rows) => {
                let last = last_vacancy.unwrap();
                assert_eq!(last.occurrence, 63);
                assert!(rows.iter().all(|row| row.prior_vacancy == Some(last)));
                let fuel_cut = |fuel| {
                    rows.iter()
                        .find(|row| {
                            row.dimension == FollowCutDimension::Fuel && row.inclusive_min == fuel
                        })
                        .unwrap()
                        .outcome
                };
                for fuel in [1673, 1674] {
                    let ReuseCutOutcome::Blocked { point, gate } = fuel_cut(fuel) else {
                        panic!("a terminal Return boundary was skipped");
                    };
                    assert_eq!(point.segment, ReuseSegment::Backedge);
                    assert_eq!((gate.kind, gate.prospective), (NextGate::Fuel, fuel + 1));
                }
                assert!(matches!(fuel_cut(1675), ReuseCutOutcome::Endpoint(point)
                    if point.segment == ReuseSegment::Backedge && Some(point.row) == terminal_row));
                let mut storage = rows
                    .iter()
                    .filter(|row| row.dimension == FollowCutDimension::WorkingStorage);
                let funded = storage.next().unwrap();
                assert_eq!(funded.inclusive_min, 1328);
                assert_eq!(funded.outcome, fuel_cut(1675));
                assert!(storage.next().is_none());
                terminal_cuts = true;
            }
            _ => {}
        })
        .unwrap();
        assert_eq!(occurrence, 64);
        assert!(terminal_cuts);
        drop(admitted);
        owner.finish_closed().unwrap();
        assert_eq!(retained.attempt_storage_snapshot().0, 0);
    }

    #[test]
    fn compute_terminal_rejects_forged_root_source_lookup_cut() {
        use super::super::accounted_machine_first_backedge::{BackedgePhase, RootReturnState};
        use super::super::accounted_machine_next::NextGate;
        use crate::hir::LocalId;

        for case in [
            "omission",
            "operand publication merger",
            "Return publication merger",
            "relocation after Move",
            "duplication",
            "wrong prospective storage",
            "wrong source local",
            "wrong task",
            "wrong origin",
            "wrong occurrence",
            "wrong attempt",
            "wrong custody",
            "prematurely held source",
            "equal storage at the wrong boundary",
        ] {
            let retained = request(FunctionId(2));
            let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            let mut injected = false;
            let error = lower_accounted_with(&admitted, |view| {
                assert!(!injected, "{case}: rejection reached a later stage");
                let CandidateFault::ReusedBackedge(64, mut rows) = view else {
                    return;
                };
                let lookup = rows
                    .iter()
                    .position(|row| matches!(row.phase, BackedgePhase::LookupRootRecord(_)))
                    .unwrap();
                let BackedgePhase::LookupRootRecord(local) = rows[lookup].phase else {
                    unreachable!();
                };
                let operand_pub = lookup + 2;
                let return_pub = lookup + 5;
                for index in [operand_pub, return_pub] {
                    assert_eq!(rows[index].phase, BackedgePhase::PublishValue);
                    assert_eq!(rows[index].gate, rows[lookup].gate);
                }
                match case {
                    "omission" => {
                        rows[lookup..].rotate_left(1);
                        rows.pop().unwrap();
                    }
                    "operand publication merger" | "Return publication merger" => {
                        let publication = if case == "operand publication merger" {
                            operand_pub
                        } else {
                            return_pub
                        };
                        // One storage row now bears lookup's phase and the
                        // publication's task and custody transition.
                        rows[publication].phase = rows[lookup].phase;
                        rows[lookup..].rotate_left(1);
                        rows.pop().unwrap();
                    }
                    "relocation after Move" => rows.swap(lookup, lookup + 1),
                    "duplication" => {
                        // The bounded fault view has no spare row. Insert a
                        // duplicate ahead of Move and displace delivery.
                        rows[lookup + 1..].rotate_right(1);
                        rows[lookup + 1] = rows[lookup];
                    }
                    "wrong prospective storage" => {
                        let gate = rows[lookup].gate.as_mut().unwrap();
                        assert_eq!(gate.kind, NextGate::Storage);
                        gate.prospective += 1;
                    }
                    "wrong source local" => {
                        rows[lookup].phase = BackedgePhase::LookupRootRecord(LocalId(local.0 + 1));
                    }
                    "wrong task" => rows[lookup].task = rows[return_pub].task,
                    "wrong origin" => rows[lookup].origin.span.column += 1,
                    "wrong occurrence" => {
                        let row = &mut rows[lookup];
                        row.before.commit.publication.as_mut().unwrap().occurrence = 63;
                        row.after.commit.publication.as_mut().unwrap().occurrence = 63;
                    }
                    "wrong attempt" => rows[lookup].task.attempt_id ^= 1,
                    "wrong custody" => {
                        let row = &mut rows[lookup];
                        row.before.root_return = RootReturnState::Moved;
                        row.after.root_return = RootReturnState::Moved;
                    }
                    "prematurely held source" => {
                        let row = &mut rows[lookup];
                        let before = &mut row.before.commit.machine.next.machine;
                        let after = &mut row.after.commit.machine.next.machine;
                        before.machine.held = Some(before.slot_value);
                        after.machine.held = Some(after.slot_value);
                    }
                    "equal storage at the wrong boundary" => rows.swap(lookup, operand_pub),
                    _ => unreachable!(),
                }
                injected = true;
            })
            .unwrap_err();
            assert!(
                injected,
                "{case}: fault did not reach the terminal backedge"
            );
            assert_eq!(
                error.kind,
                ErrorKind::Integrity("N1 original compute first backedge"),
                "{case}"
            );
            let remaining = owner.remaining();
            assert_eq!(
                lower_accounted_with(&admitted, |_| panic!("retry reached plan work")).unwrap_err(),
                error
            );
            assert_eq!(owner.remaining(), remaining, "{case}");
            drop(admitted);
            drop(owner);
            assert_eq!(retained.attempt_storage_snapshot().0, 0, "{case}");
        }
    }

    #[test]
    fn compute_terminal_rejects_forged_delivery_retirement_and_cut() {
        use super::super::accounted_machine_first_next::FirstNextSlot;
        use super::super::accounted_machine_follow_cuts::FollowCutDimension;

        for case in 0..3 {
            let retained = request(FunctionId(2));
            let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            let mut injected = false;
            let error = lower_accounted_with(&admitted, |view| {
                assert!(!injected, "rejection reached a later stage");
                match view {
                    CandidateFault::ReusedBackedge(64, mut rows) if case == 0 => {
                        rows.last_mut()
                            .unwrap()
                            .after
                            .commit
                            .machine
                            .next
                            .machine
                            .machine
                            .held = None;
                        injected = true;
                    }
                    CandidateFault::ReusedBackedge(64, mut rows) if case == 1 => {
                        let end = &mut rows.last_mut().unwrap().after.commit;
                        end.machine.next.local_state =
                            FirstNextSlot::Available(end.publication.unwrap().value);
                        injected = true;
                    }
                    CandidateFault::FollowingCuts(64, mut rows) if case == 2 => {
                        let stop = rows
                            .iter_mut()
                            .find(|row| {
                                row.dimension == FollowCutDimension::Fuel
                                    && row.inclusive_min == 1674
                            })
                            .unwrap();
                        stop.prior_vacancy = None;
                        injected = true;
                    }
                    _ => {}
                }
            })
            .unwrap_err();
            assert!(injected);
            assert!(matches!(error.kind, ErrorKind::Integrity(_)));
            let remaining = owner.remaining();
            assert_eq!(
                lower_accounted_with(&admitted, |_| panic!("retry reached plan work")).unwrap_err(),
                error
            );
            assert_eq!(owner.remaining(), remaining);
            drop(admitted);
            drop(owner);
            assert_eq!(retained.attempt_storage_snapshot().0, 0);
        }
    }

    #[test]
    fn third_compute_step_rejects_crossed_entry_arm_publication_and_cut() {
        use super::super::accounted_machine_first_backedge::BackedgePhase;
        use super::super::accounted_machine_reused_next::ReusePhase;
        use super::super::accounted_machine_step_entry::ReusedEntryPop;

        for case in 0..6 {
            let retained = request(FunctionId(2));
            let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
            let admitted = super::super::admit::admit_accounted(&owner).unwrap();
            let mut earlier_arm = None;
            let mut earlier_publication = None;
            let mut injected = false;
            let failure = lower_accounted_with(&admitted, |view| {
                assert!(!injected, "rejection reached a later stage");
                match view {
                    CandidateFault::ReusedBackedge(2, rows) => {
                        let branch = rows
                            .iter()
                            .find(|r| r.phase == BackedgePhase::SelectBlock)
                            .unwrap();
                        earlier_arm = Some(branch.after.commit.machine.next.machine.block);
                    }
                    CandidateFault::FollowingReuse(2, rows) => {
                        earlier_publication = rows.last().unwrap().after.vacancy;
                    }
                    CandidateFault::ReusedEntryQueue(3, ReusedEntryPop::Argument, queue)
                        if case == 0 =>
                    {
                        queue[3].as_mut().unwrap().operation += 1;
                        injected = true;
                    }
                    CandidateFault::ReusedEntry(3, mut rows) if case == 1 => {
                        rows.last_mut().unwrap().after.frame.as_mut().unwrap().frame = 3;
                        injected = true;
                    }
                    CandidateFault::ReusedCommit(3, mut rows) if case == 2 => {
                        rows.last_mut().unwrap().after.publication = earlier_publication;
                        injected = true;
                    }
                    CandidateFault::ReusedBackedge(3, mut rows) if case == 3 => {
                        let branch = rows
                            .iter_mut()
                            .find(|r| r.phase == BackedgePhase::SelectBlock)
                            .unwrap();
                        assert_ne!(
                            Some(branch.after.commit.machine.next.machine.block),
                            earlier_arm
                        );
                        branch.after.commit.machine.next.machine.block = earlier_arm.unwrap();
                        injected = true;
                    }
                    CandidateFault::FollowingReuse(3, mut rows) if case == 4 => {
                        let vacancy = rows
                            .iter_mut()
                            .find(|r| r.phase == ReusePhase::VacateOld)
                            .unwrap();
                        vacancy.after.vacancy = earlier_publication;
                        injected = true;
                    }
                    CandidateFault::FollowingCuts(3, mut rows) if case == 5 => {
                        rows[0].prior_vacancy = None;
                        injected = true;
                    }
                    _ => {}
                }
            })
            .unwrap_err();
            assert!(injected);
            assert!(matches!(failure.kind, ErrorKind::Integrity(_)));
            let balance = owner.remaining();
            assert_eq!(lower_accounted(&admitted).unwrap_err(), failure);
            assert_eq!(owner.remaining(), balance);
            drop(admitted);
            assert_eq!(owner.finish_closed().unwrap_err(), failure);
            assert_eq!(retained.attempt_storage_snapshot().0, 0);
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PlanFunction {
    pub(super) id: FunctionId,
    pub(super) entry: BasicBlockId,
    pub(super) blocks: Vec<PlanBlock>,
}
/// Canonical CFG edge identity: approved function/block structural order,
/// with a Branch's true edge before its false edge. Goto owns one edge.
/// Dynamic selected-branch evidence must still prove the actual condition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum EdgeKind {
    Goto,
    BranchTrue,
    BranchFalse,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PlanEdge {
    pub(super) id: u32,
    pub(super) function: FunctionId,
    pub(super) source: BasicBlockId,
    pub(super) target: BasicBlockId,
    pub(super) kind: EdgeKind,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PlanRole {
    Entry,
    Statement,
    Terminator,
    Expression,
}

/// The logical vectors in the machine schedule. A site may reserve more than
/// one vector atomically; reserve(0) still owns a logical-storage cut.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum GeometryVector {
    Frames,
    Tasks,
    Values,
    FrameSlots,
    RecordFields,
    PublicFields,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct VectorState {
    pub(super) length: u32,
    pub(super) capacity: u32,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ReserveComponent {
    pub(super) vector: GeometryVector,
    /// Distinguishes simultaneously live per-frame and per-record vectors.
    pub(super) instance: u32,
    pub(super) before: VectorState,
    pub(super) after: VectorState,
    pub(super) unit_bytes: u64,
    pub(super) grows: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct GeometryCut {
    pub(super) operation: usize,
    pub(super) occurrence: u32,
    pub(super) cut_ordinal: u16,
    pub(super) components: Vec<ReserveComponent>,
    pub(super) current_bytes: u64,
    pub(super) prospective_bytes: u64,
    pub(super) live_frames_before: u32,
    pub(super) live_tasks_before: u32,
    pub(super) live_values_before: u32,
    pub(super) limit: u64,
    pub(super) succeeded: bool,
    pub(super) retained: bool,
    pub(super) publication: Publication,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Publication {
    Frame,
    Task,
    Value,
    FrameSlot,
    RecordField,
    PublicField,
    LookupOnly,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Transfer {
    Copy,
    Move,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SlotRole {
    Parameter,
    Local,
    Expression,
    RecordBuild,
    CallArgument,
    CallResult,
    ReturnDelivery,
    TrapOperand,
    ControlValue,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SlotValueKind {
    Bool,
    Range,
    State,
    WideSigned,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ActivationSource {
    Current,
    Parent,
    Child,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum GenerationRule {
    FirstForSemanticIdentity,
    NextForSemanticIdentity,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LifetimeExitKind {
    Vacant,
    Transferred,
    RetainedAtTerminal,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LifetimePath {
    Normal,
    RangeTrap,
    ConfiguredLimit,
    ForcedRhsControl,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct LifetimeExit {
    pub(super) path: LifetimePath,
    pub(super) operation: usize,
    pub(super) kind: LifetimeExitKind,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SlotSite {
    pub(super) operation: usize,
    pub(super) role: SlotRole,
    pub(super) subject: u32,
    pub(super) owner_function: FunctionId,
    pub(super) value_kind: SlotValueKind,
    pub(super) nominal_type: u32,
    pub(super) activation: ActivationSource,
    pub(super) generation: GenerationRule,
    pub(super) color: u16,
    /// Path-specific final state; terminal retention is not a vacancy.
    pub(super) exits: Vec<LifetimeExit>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CutKind {
    Fuel,
    CallDepth,
    ExpressionDepth,
    LogicalStorage,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum EventKind {
    Cut,
    OpReached,
    OpSuspend,
    OpComplete,
    ActivationEnter,
    ActivationLeave,
    SlotWrite,
    SlotTransfer,
    Branch,
    ShortCircuit,
    ReturnDeliver,
    RangeTrap,
    LimitStop,
    Terminal,
}
/// A template is operation-local; neither emitter may infer missing events from
/// an aggregate count. Conditions distinguish normal, stop and trap prefixes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum EventCondition {
    Always,
    OnSuccess,
    OnFailure,
    OnTrap,
    OnBranchTrue,
    OnBranchFalse,
    OnGrowth,
    OnCopy,
    OnMove,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SlotAction {
    Reserve,
    Partial,
    Available,
    Vacate,
    InPlaceMutation,
}
/// Exact FC6 suspension tags; CFG successors are completion targets, not
/// fabricated suspended children.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SuspensionReason {
    Child,
    Call,
    Control,
}
/// Compile-time descriptions of event operands; emitters must lower these to
/// direct operations, never interpret these nodes during native execution.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum EventOperand {
    Constant(u64),
    WorkId,
    ParentWorkId,
    ChildWorkId,
    NextWorkId,
    ContinuationOperation,
    ProducerOperation,
    NextOperation,
    ActivationId,
    ParentActivationId,
    CurrentFuel,
    AttemptedFuel,
    CurrentStorage,
    AttemptedStorage,
    StorageHighWater,
    SelectedEdge,
    SelectedBlock,
    PriorExpressionDepth,
    ExpressionDepth,
    PriorCallDepth,
    CallDepth,
    LoopIteration,
    ComputedLow,
    TrapLow,
    TrapHigh,
    ValueBits { slot: u16, half: u8 },
    SlotGeneration(u16),
    NextSlotGeneration(u16),
    Pack32(Box<EventOperand>, Box<EventOperand>),
    Pack16(Box<EventOperand>, Box<EventOperand>),
    Pack32_16_16(Box<EventOperand>, Box<EventOperand>, Box<EventOperand>),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ExitTarget {
    Continue(usize),
    Return,
    TrapUnwind,
    LimitUnwind,
}
/// FA3's distinct normal successor forms. These are static expectations;
/// an actual fresh work ID, open parent and selected edge require replay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CompletionTarget {
    ResumeParent { parent_operation: u32 },
    Fresh { relationship: ReachRelationship },
    NoSuccessor,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CompletionDisposition {
    Value,
    Control,
    NoValue,
    Terminal,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Completion {
    pub(super) disposition: CompletionDisposition,
    /// The 32-bit event field uses NONE32 when this is absent.
    pub(super) result_slot: Option<u16>,
    pub(super) target: CompletionTarget,
}
/// One selected first-failed cut's terminal suffix. Dynamic meter values,
/// activation IDs and the open ancestry remain actual-state observations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct LimitSuffix {
    pub(super) operation: usize,
    pub(super) cut: CutKind,
    /// Static operation-local cut site, stable even when a preceding optional
    /// OnGrowth cut is not emitted in this occurrence.
    pub(super) cut_template_index: usize,
    pub(super) storage_ordinal: Option<u16>,
    pub(super) primary: u32,
    pub(super) steps: Vec<TemplateStep>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct TemplateStep {
    pub(super) kind: EventKind,
    pub(super) condition: EventCondition,
    pub(super) cut: Option<CutKind>,
    pub(super) child: Option<usize>,
    /// Present only for OP_SUSPEND; the independent validator must match it
    /// against the payload and the exact direct-operand or callee edge.
    pub(super) suspension_reason: Option<SuspensionReason>,
    /// Present only for OP_COMPLETE; independent validation must prove the
    /// exact successor relation and pair it with the emitted payload.
    pub(super) completion: Option<Completion>,
    pub(super) source_slot: Option<u16>,
    pub(super) destination_slot: Option<u16>,
    pub(super) transfer: Option<Transfer>,
    pub(super) slot_action: Option<SlotAction>,
    pub(super) mask_before: u16,
    pub(super) mask_after: u16,
    /// Exact event activation association; entry and leave transitions may
    /// refer to the parent or zero rather than the operation's child frame.
    pub(super) activation: EventOperand,
    pub(super) subject: EventOperand,
    pub(super) payload0: EventOperand,
    pub(super) payload1: EventOperand,
    /// Index within the selected operation-local geometry cut's components;
    /// it does not denote a global cut or event ordinal.
    pub(super) growth_component: Option<u16>,
    pub(super) success_target: ExitTarget,
    pub(super) failure_target: ExitTarget,
    pub(super) detail: u32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Responsibility {
    Generated,
    Primitive(&'static str),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct OperationFacts {
    pub(super) fuel_charge: u8,
    pub(super) structural_depth: u8,
    pub(super) continuation: Option<usize>,
    pub(super) slots: Vec<SlotSite>,
    pub(super) template: Vec<TemplateStep>,
    pub(super) responsibility: Responsibility,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Backend {
    DirectLlvm,
    RestrictedC,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Target {
    X86_64LinuxSysV,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NativeMode {
    Unoptimized,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PlanAssociation {
    pub(super) fixture_sha256: [u8; 32],
    pub(super) contract_sha256: [u8; 32],
    pub(super) target: Target,
    pub(super) backend: Backend,
    pub(super) mode: NativeMode,
    pub(super) schedule: [u64; 8],
}

/// Construct a candidate association from the retained approved executable,
/// the exact frozen fixture, selected backend and sealed schema/schedule. The
/// digest is not authority; plan validation and post-production byte binding
/// remain separate mandatory gates.
pub(super) fn proposed_association(
    plan: &NativePlanV1<'_>,
    backend: Backend,
) -> Result<PlanAssociation, ExecutionError> {
    use super::super::contract::Schema;
    let contract = super::admit::admit(plan.fixture, plan.root)?;
    contract.validate()?;
    if contract.schema() != Schema::V1 || !std::ptr::eq(contract.executable, plan.executable) {
        return Err(ExecutionError::integrity("N1 plan approval association"));
    }
    let schedule = contract.schedule();
    let mut quantities = [0_u64; 8];
    for (index, value) in schedule.quantities().take(8).enumerate() {
        quantities[index] = u64::try_from(value).map_err(|_| relation_error())?;
    }
    if quantities != super::carrier::SCHEDULE {
        return Err(ExecutionError::integrity("N1 plan schedule"));
    }
    let fixture_sha256 = super::sha256::digest(super::fixture::Fixture::frozen_bytes())
        .ok_or_else(relation_error)?;
    let (_, contract_sha256) = super::canonical::approved_contract_record(plan)?;
    Ok(PlanAssociation {
        fixture_sha256,
        contract_sha256,
        target: Target::X86_64LinuxSysV,
        backend,
        mode: NativeMode::Unoptimized,
        schedule: quantities,
    })
}

/// Verify a caller-selected backend against a freshly re-extracted approval;
/// never let a mutable proposed association select its own expected backend.
/// This is one necessary check only, not a plan-validation seal.
pub(super) fn check_selected_association(
    plan: &NativePlanV1<'_>,
    selected: Backend,
) -> Result<(), ExecutionError> {
    let expected = proposed_association(plan, selected)?;
    if plan.association.as_ref() != Some(&expected) {
        return Err(ExecutionError::integrity("N1 selected plan association"));
    }
    Ok(())
}

/// Attach the source-derived wide association and maxima as untrusted
/// proposals, atomically after both have been derived. This does not create a
/// validated plan or permit emission; full independent proof is still needed.
pub(super) fn attach_wide_metadata_proposal(
    plan: &mut NativePlanV1<'_>,
    selected: Backend,
) -> Result<(), ExecutionError> {
    if plan.root.0 != 6 || plan.association.is_some() || plan.maxima.is_some() {
        return Err(ExecutionError::integrity("N1 wide metadata proposal"));
    }
    let association = proposed_association(plan, selected)?;
    let maxima = super::geometry::wide_maxima_proposal(plan).map_err(|_| relation_error())?;
    plan.association = Some(association);
    plan.maxima = Some(maxima);
    Ok(())
}

/// Compose currently available necessary wide checks and serialize their
/// proposed input. This is a source checkpoint only: it returns no seal and
/// the digest is neither approval nor a product identity. In particular,
/// these walks/allocations have not yet been charged to the one shared
/// validation budget, and complete all-path/control/lifecycle, actual native
/// replay and authenticated post-production binding are still absent.
pub(super) fn check_wide_necessary_candidate(
    plan: &NativePlanV1<'_>,
    selected: Backend,
) -> Result<(Vec<u8>, [u8; 32]), ExecutionError> {
    if plan.root.0 != 6 {
        return Err(relation_error());
    }
    check_selected_association(plan, selected)?;
    super::validate::fuel_charge_bindings(plan)?;
    super::validate::wide_operation_fact_bindings(plan)?;
    super::validate::wide_template_encoding(plan)?;
    super::validate::wide_slot_site_records(plan)?;
    super::validate::wide_slot_template_bindings(plan)?;
    super::validate::wide_all_limit_suffixes(plan)?;
    let _depth_sites = proposed_depth_update_sites(plan)?;
    let expected = super::geometry::wide_maxima_proposal(plan).map_err(|_| relation_error())?;
    if plan.maxima != Some(expected) {
        return Err(ExecutionError::integrity("N1 wide maxima proposal"));
    }
    super::canonical::proposal(plan)
}

/// Inspect a wide candidate against the caller's retained original approval
/// and independently selected root before the existing proposal checks. The
/// FC6 static operation inventory is a necessary, closed-root check; it is
/// not an occurrence bound, a sixteen-row fit proof, or an event envelope.
/// Returned bytes describe only an unsealed candidate. In particular, this
/// does not independently prove all-path liveness, overall maxima, producer custody,
/// or charge these validation walks to a complete shared resource budget.
pub(super) fn inspect_wide_retained_candidate(
    plan: &NativePlanV1<'_>,
    retained: &super::super::contract::Contract<'_>,
    expected_root: FunctionId,
    selected: Backend,
) -> Result<(Vec<u8>, [u8; 32]), ExecutionError> {
    if expected_root.0 != 6 {
        return Err(relation_error());
    }
    super::validate::structural_approval(plan, retained, expected_root)?;
    let mut counts = [0_usize; 4];
    for operation in &plan.operations {
        let index = match operation.role {
            PlanRole::Entry => 0,
            PlanRole::Statement => 1,
            PlanRole::Terminator => 2,
            PlanRole::Expression => 3,
        };
        counts[index] = counts[index].checked_add(1).ok_or_else(relation_error)?;
    }
    if counts != [2, 0, 2, 4] {
        return Err(relation_error());
    }
    // Each is a necessary source-derived component. These checks are not a
    // complete plan proof and their repeated work remains unbudgeted.
    super::validate::relationships(plan)?;
    super::validate::edges(plan)?;
    super::validate::fuel_charge_bindings(plan)?;
    let independent_depth = super::validate::depth_update_sites(plan)?;
    if independent_depth != proposed_depth_update_sites(plan)? {
        return Err(relation_error());
    }
    super::geometry::check_wide_nominal_capacity_maxima(plan, retained, expected_root)
        .map_err(|_| relation_error())?;
    super::geometry::check_wide_nominal_candidate_geometry(plan, retained, expected_root)
        .map_err(|_| relation_error())?;
    // Independently check the source-bound wide occupancy intervals against
    // the proposed graph. This remains necessary-only and does not mint plan
    // authority or establish complete budgeted validation.
    let (sites, edges) = super::liveness::wide_interference(plan).map_err(|_| relation_error())?;
    let mut keys = Vec::new();
    keys.try_reserve_exact(sites.len())
        .map_err(|_| relation_error())?;
    keys.extend(sites.iter().map(|site| site.key));
    let colors = super::liveness::color(&keys, &edges).map_err(|_| relation_error())?;
    super::liveness::validate_wide_partial_retained(plan, retained, &sites, &edges, &colors)
        .map_err(|_| relation_error())?;
    check_wide_necessary_candidate(plan, selected)
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PlanOperation {
    pub(super) function: FunctionId,
    pub(super) block: BasicBlockId,
    pub(super) statement: usize,
    pub(super) role: PlanRole,
    /// Original contract-site identity; entries have no contract site.
    pub(super) contract_site: Option<usize>,
    pub(super) origin: crate::lexer::Span,
    /// FC6 static origin identity: block MIR origin for non-entry operations,
    /// FunctionBoundary for every Entry. This is not the dynamic task origin
    /// at a failure; that is independently derived from the occurrence.
    pub(super) origin_kind: crate::mir::OriginKind,
    pub(super) expression: Option<TypedExpr>,
    /// Ordered plan-operation indices for immediate expression children.
    pub(super) children: Vec<usize>,
    /// Absent until derived and independently checked. Never an emission grant.
    pub(super) facts: Option<OperationFacts>,
}
/// Proposed exact static maxima; values cannot confer authority until they
/// have been independently derived and checked against the approved MIR.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct StaticMaxima {
    pub(super) frames: u32,
    pub(super) tasks: u32,
    pub(super) values: u32,
    pub(super) slots: u32,
    pub(super) events: u32,
    pub(super) call_depth: u32,
    pub(super) expression_depth: u32,
    pub(super) loop_iterations: u32,
}
pub(super) struct NativePlanV1<'a> {
    pub(super) fixture: &'a super::fixture::Fixture,
    pub(super) executable: &'a CheckedExecutable,
    pub(super) root: FunctionId,
    pub(super) functions: Vec<PlanFunction>,
    pub(super) edges: Vec<PlanEdge>,
    pub(super) operations: Vec<PlanOperation>,
    /// Proposed static FA3 relationships, including every selected CFG target.
    /// The independent MIR validator and replay must check them before use.
    pub(super) relationships: Vec<ReachRelationship>,
    pub(super) geometry: Vec<GeometryCut>,
    pub(super) limit_suffixes: Vec<LimitSuffix>,
    /// Operation 8 has two source-bound templates and exact visit-specific
    /// generation and first-failure bindings. A static template cannot stand
    /// in for this independently checked selector.
    qualified_next_let: Option<compute_loop_next::QualifiedNextLet>,
    pub(super) maxima: Option<StaticMaxima>,
    /// Association facts are required before independent plan validation.
    pub(super) association: Option<PlanAssociation>,
}

impl NativePlanV1<'_> {
    /// A one-based source operation occurrence. The caller must prove that
    /// ordinary static templates are reached at the requested occurrence.
    pub(super) fn operation_facts_at(
        &self,
        operation: usize,
        occurrence: u32,
    ) -> Option<&OperationFacts> {
        if occurrence == 0 {
            return None;
        }
        if let Some(next) = self
            .qualified_next_let
            .as_ref()
            .filter(|next| next.operation() == operation)
        {
            return next.facts_at(occurrence);
        }
        self.operations.get(operation)?.facts.as_ref()
    }

    pub(super) fn operation_limit_suffix_at(
        &self,
        operation: usize,
        occurrence: u32,
        cut_template_index: usize,
    ) -> Option<&LimitSuffix> {
        if let Some(next) = self
            .qualified_next_let
            .as_ref()
            .filter(|next| next.operation() == operation)
        {
            return next.suffix_at(occurrence, cut_template_index);
        }
        self.operation_facts_at(operation, occurrence)?;
        self.limit_suffixes.iter().find(|suffix| {
            suffix.operation == operation && suffix.cut_template_index == cut_template_index
        })
    }

    pub(super) fn has_operation_facts(&self, operation: usize) -> bool {
        self.operation_facts_at(operation, 1).is_some()
    }

    pub(super) fn next_let_qualification(&self) -> Option<(usize, usize, [usize; 2], usize)> {
        self.qualified_next_let
            .as_ref()
            .map(compute_loop_next::QualifiedNextLet::summary)
    }
}

/// Detached FA8 prefix vocabulary. Optional Drive growth denotes the
/// existing conditional cut; it is not a newly created carrier event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Fa8PrefixStep {
    FuelCut,
    Reached,
    OptionalContinuingDriveGrowth,
    LocalLookupCut,
    PriorNextVacancyAfterSuccessfulLookup,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Fa8OccurrenceCase {
    First,
    Reused,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Fa8PriorGeneration {
    Absent,
    ImmediatelyPreviousAvailable,
}

/// A symbolic, uncolored source proposal. `PriorNextVacancyAfterSuccessfulLookup` applies only
/// after the local lookup succeeds; it is the already-counted EV2 event.
/// This fragment neither selects a carrier row nor supplies the preserved Let
/// suffix, a dynamic work/generation identity, a stop record, or a plan seal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Fa8LetPrefixProposal {
    pub(super) root: FunctionId,
    pub(super) operation: usize,
    pub(super) initializer: usize,
    pub(super) local: crate::hir::LocalId,
    pub(super) case: Fa8OccurrenceCase,
    pub(super) prior: Fa8PriorGeneration,
    pub(super) steps: [Option<Fa8PrefixStep>; 5],
}

/// Propose only the FA8-controlled prefix from the original compute closure.
/// Its first/reuse case must later be derived from independently replayed
/// occurrence and generation history. The incomplete suffix is untouched;
/// the source walks and allocations are not yet charged to a shared budget.
pub(super) fn propose_fa8_let_prefix(
    plan: &NativePlanV1<'_>,
    case: Fa8OccurrenceCase,
) -> Result<Fa8LetPrefixProposal, ExecutionError> {
    use crate::{
        hir::{ExprKind, FunctionId, LocalId},
        mir::Statement,
    };
    super::validate::relationships(plan)?;
    super::validate::edges(plan)?;
    let shape = super::compute_plan::structure(plan).map_err(|_| relation_error())?;
    let op = plan
        .operations
        .get(shape.next_let)
        .ok_or_else(relation_error)?;
    let function = plan.executable.function(plan.root)?;
    let statement = function
        .block(op.block)
        .statements()
        .get(op.statement)
        .ok_or_else(relation_error)?;
    let Statement::Let {
        local, initializer, ..
    } = statement
    else {
        return Err(relation_error());
    };
    if plan.root != FunctionId(2)
        || *local != LocalId(1)
        || shape.step_call >= plan.operations.len()
        || op.children.as_slice() != [shape.step_call]
        || !matches!(&initializer.kind, ExprKind::Call { function, arguments }
            if *function == FunctionId(1) && arguments.len() == 1)
        || plan.operations[shape.step_call].expression.as_ref() != Some(initializer)
    {
        return Err(relation_error());
    }
    use Fa8PrefixStep as S;
    let (prior, last) = match case {
        Fa8OccurrenceCase::First => (Fa8PriorGeneration::Absent, None),
        Fa8OccurrenceCase::Reused => (
            Fa8PriorGeneration::ImmediatelyPreviousAvailable,
            Some(S::PriorNextVacancyAfterSuccessfulLookup),
        ),
    };
    Ok(Fa8LetPrefixProposal {
        root: plan.root,
        operation: shape.next_let,
        initializer: shape.step_call,
        local: *local,
        case,
        prior,
        steps: [
            Some(S::FuelCut),
            Some(S::Reached),
            Some(S::OptionalContinuingDriveGrowth),
            Some(S::LocalLookupCut),
            last,
        ],
    })
}
/// Intentionally has no constructor until the full geometry/event proof exists.
/// Structural correspondence alone must not authorize an emitter.
pub(super) struct ValidatedPlan<'p, 'a> {
    plan: &'p NativePlanV1<'a>,
}
impl<'p, 'a> ValidatedPlan<'p, 'a> {
    pub(super) fn plan(&self) -> &'p NativePlanV1<'a> {
        self.plan
    }

    /// Identify the already validated depth gate to which a generated writer
    /// must attach the FA4 successful-cut update. This lookup supplies no
    /// runtime depth, value, or permission independent of the plan seal.
    pub(super) fn depth_update_site(
        &self,
        operation: usize,
        template_index: usize,
    ) -> Result<DepthUpdateSite, ExecutionError> {
        let site = proposed_depth_update_site(self.plan, operation)?.ok_or_else(relation_error)?;
        if site.template_index != template_index {
            return Err(relation_error());
        }
        Ok(site)
    }
}

/// A static FA4 association, not a semantic event and not a dynamic result.
/// `header_offset` identifies the one existing header field updated after the
/// corresponding actual depth cut succeeds. The emitter must use its actual
/// local prospective depth, not this table or an independent expectation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct DepthUpdateSite {
    pub(super) operation: usize,
    pub(super) template_index: usize,
    pub(super) kind: CutKind,
    pub(super) header_offset: u32,
}

/// Propose the unique FA4 update association for an original-MIR operation.
/// This checks only necessary template shape; independent plan validation must
/// still rederive it from the approved MIR, prove every dynamic occurrence,
/// and verify the generated writer's actual success-branch ordering.
pub(super) fn proposed_depth_update_site(
    plan: &NativePlanV1<'_>,
    operation: usize,
) -> Result<Option<DepthUpdateSite>, ExecutionError> {
    use EventOperand as O;
    let op = plan.operations.get(operation).ok_or_else(relation_error)?;
    let facts = op.facts.as_ref().ok_or_else(relation_error)?;
    let expected = match op.role {
        PlanRole::Entry => Some((CutKind::CallDepth, 84, 2, O::PriorCallDepth, O::CallDepth)),
        PlanRole::Expression => Some((
            CutKind::ExpressionDepth,
            92,
            3,
            O::PriorExpressionDepth,
            O::ExpressionDepth,
        )),
        PlanRole::Statement | PlanRole::Terminator => None,
    };
    let mut found = None;
    for (index, step) in facts.template.iter().enumerate() {
        if !matches!(
            step.cut,
            Some(CutKind::CallDepth | CutKind::ExpressionDepth)
        ) {
            continue;
        }
        let Some((kind, header_offset, subject, ref before, ref attempted)) = expected else {
            return Err(relation_error());
        };
        // FC6/FA3 fix the applicable order: the selected operation's fuel
        // cut, its reached record (also retained after failed fuel), then its
        // call- or expression-depth cut. No depth update exists on the failed
        // fuel path or before this depth gate's successful branch.
        let fuel = facts.template.first().ok_or_else(relation_error)?;
        let reached = facts.template.get(1).ok_or_else(relation_error)?;
        if index != 2
            || fuel.kind != EventKind::Cut
            || fuel.cut != Some(CutKind::Fuel)
            || fuel.condition != EventCondition::Always
            || fuel.subject != O::Constant(1)
            || fuel.payload0 != O::CurrentFuel
            || fuel.payload1 != O::AttemptedFuel
            || fuel.success_target != ExitTarget::Continue(1)
            || fuel.failure_target != ExitTarget::Continue(1)
            || reached.kind != EventKind::OpReached
            || reached.condition != EventCondition::Always
            || reached.success_target != ExitTarget::Continue(2)
            || reached.failure_target != ExitTarget::LimitUnwind
            || found.is_some()
            || step.kind != EventKind::Cut
            || step.cut != Some(kind)
            || step.condition != EventCondition::Always
            || step.subject != O::Constant(subject)
            || &step.payload0 != before
            || &step.payload1 != attempted
            || step.child.is_some()
            || step.suspension_reason.is_some()
            || step.completion.is_some()
            || step.source_slot.is_some()
            || step.destination_slot.is_some()
            || step.transfer.is_some()
            || step.slot_action.is_some()
            || step.growth_component.is_some()
            || step.mask_before != 0
            || step.mask_after != 0
            || step.detail != 0
            || step.failure_target != ExitTarget::LimitUnwind
            || index
                .checked_add(1)
                .filter(|next| *next < facts.template.len())
                .map(ExitTarget::Continue)
                != Some(step.success_target)
        {
            return Err(relation_error());
        }
        found = Some(DepthUpdateSite {
            operation,
            template_index: index,
            kind,
            header_offset,
        });
    }
    if expected.is_some() != found.is_some() {
        return Err(relation_error());
    }
    Ok(found)
}

/// Enumerate every expected update site in bounded canonical operation order.
/// The result is a proposal only and must never substitute for positive plan
/// validation or observations from an actual engine invocation.
pub(super) fn proposed_depth_update_sites(
    plan: &NativePlanV1<'_>,
) -> Result<Vec<DepthUpdateSite>, ExecutionError> {
    super::validate::structural(plan)?;
    // A depth writer is associated with a selected original-MIR occurrence,
    // not just an operation-shaped template in an unrelated graph. These
    // independently rederive both relationship and CFG edge identities.
    super::validate::relationships(plan)?;
    super::validate::edges(plan)?;
    if plan.operations.len() > 64 {
        return Err(relation_error());
    }
    let mut sites = Vec::new();
    sites
        .try_reserve_exact(plan.operations.len())
        .map_err(|_| relation_error())?;
    for operation in 0..plan.operations.len() {
        if let Some(site) = proposed_depth_update_site(plan, operation)? {
            sites.push(site);
        }
    }
    Ok(sites)
}

/// Source-bound nominal reach order for the entire eight-operation wide
/// closure. Relationship identities are proposals, never evidence that work
/// ran or remained open; actual dynamic IDs and stop prefixes require replay.
pub(super) fn wide_reach_proposal(
    plan: &NativePlanV1<'_>,
) -> Result<[ReachRelationship; 8], ExecutionError> {
    super::validate::relationships(plan)?;
    super::validate::edges(plan)?;
    let (book, published) =
        super::geometry::wide_neighbors(plan, 952).map_err(|_| relation_error())?;
    super::validate::wide_neighbors(plan, 952, &book, published)?;
    if !published || plan.root.0 != 6 || plan.operations.len() != 8 {
        return Err(relation_error());
    }
    let mut root_entries = plan
        .operations
        .iter()
        .enumerate()
        .filter(|(_, op)| op.function == plan.root && op.role == PlanRole::Entry);
    let root = root_entries
        .next()
        .map(|(i, _)| i)
        .ok_or_else(relation_error)?;
    if root_entries.next().is_some() {
        return Err(relation_error());
    }
    let mut returns = plan
        .operations
        .iter()
        .enumerate()
        .filter(|(_, op)| op.function == plan.root && op.role == PlanRole::Terminator);
    let ret = returns.next().map(|(i, _)| i).ok_or_else(relation_error)?;
    if returns.next().is_some() {
        return Err(relation_error());
    }
    let binary = *plan.operations[ret]
        .children
        .first()
        .ok_or_else(relation_error)?;
    let [call, rhs] = plan
        .operations
        .get(binary)
        .ok_or_else(relation_error)?
        .children
        .as_slice()
    else {
        return Err(relation_error());
    };
    let seed_entry = entry_operation(plan, FunctionId(5))?;
    let mut seed_returns = plan
        .operations
        .iter()
        .enumerate()
        .filter(|(_, op)| op.function == FunctionId(5) && op.role == PlanRole::Terminator);
    let seed_ret = seed_returns
        .next()
        .map(|(i, _)| i)
        .ok_or_else(relation_error)?;
    if seed_returns.next().is_some() {
        return Err(relation_error());
    }
    let seed_value = *plan.operations[seed_ret]
        .children
        .first()
        .ok_or_else(relation_error)?;
    let rows = [
        root_relationship(plan)?,
        contained_relationship(plan, root, root, ret, None)?,
        operand_relationship(plan, ret, 0)?,
        operand_relationship(plan, binary, 0)?,
        contained_relationship(plan, *call, *call, seed_entry, None)?,
        contained_relationship(plan, seed_entry, seed_entry, seed_ret, None)?,
        operand_relationship(plan, seed_ret, 0)?,
        operand_relationship(plan, binary, 1)?,
    ];
    let expected = [
        root, ret, binary, *call, seed_entry, seed_ret, seed_value, *rhs,
    ];
    for (index, (row, &operation)) in rows.iter().zip(expected.iter()).enumerate() {
        if row.operation as usize != operation
            || !relationship_matches(plan, *row)
            || expected[..index].contains(&operation)
        {
            return Err(relation_error());
        }
    }
    Ok(rows)
}

/// Source-bound proposal for the task context at an actual selected work
/// occurrence. This is distinct from FC6's static operation origin: a
/// statement task (and its expression tasks) uses the statement origin, and
/// an Invoke's callee-entry cuts inherit the caller's task context. No work,
/// active frame, terminal location or engine observation follows from this
/// value alone; replay must establish the actual occurrence and parent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ProposedTaskOrigin {
    pub(super) frame: Option<(FunctionId, BasicBlockId)>,
    pub(super) origin: crate::mir::Origin,
    pub(super) expression: Option<crate::lexer::Span>,
}

pub(super) fn proposed_task_origin(
    plan: &NativePlanV1<'_>,
    operation: usize,
    caller: Option<usize>,
) -> Result<ProposedTaskOrigin, ExecutionError> {
    super::validate::relationships(plan)?;
    let op = plan.operations.get(operation).ok_or_else(relation_error)?;
    if op.role == PlanRole::Entry {
        if op.function == plan.root {
            if caller.is_some() {
                return Err(relation_error());
            }
            return Ok(ProposedTaskOrigin {
                frame: None,
                origin: crate::mir::Origin {
                    span: plan.executable.program.function(plan.root).span(),
                    kind: crate::mir::OriginKind::FunctionBoundary,
                },
                expression: None,
            });
        }
        let caller_index = caller.ok_or_else(relation_error)?;
        let relation = contained_relationship(plan, caller_index, caller_index, operation, None)?;
        if !plan.relationships.contains(&relation) {
            return Err(relation_error());
        }
        return proposed_task_origin(plan, caller_index, None);
    }
    if caller.is_some() {
        return Err(relation_error());
    }
    let function = plan.executable.function(op.function)?;
    let (_, block) = function
        .blocks()
        .find(|(id, _)| *id == op.block)
        .ok_or_else(relation_error)?;
    let origin = if let Some(statement) = block.statements().get(op.statement) {
        let span = match statement {
            Statement::Let { span, .. } | Statement::CopyFieldAssign { span, .. } => *span,
            _ => return Err(relation_error()),
        };
        crate::mir::Origin {
            span,
            kind: crate::mir::OriginKind::Statement,
        }
    } else if op.statement == block.statements().len() {
        plan.executable.origin(op.function, op.block)?
    } else {
        return Err(relation_error());
    };
    Ok(ProposedTaskOrigin {
        frame: Some((op.function, op.block)),
        origin,
        expression: if op.role == PlanRole::Expression {
            Some(op.expression.as_ref().ok_or_else(relation_error)?.span)
        } else {
            None
        },
    })
}

/// A pre-emission, noncircular product descriptor derived only from an opaque
/// validated plan. It intentionally contains no generated-source, object, or
/// executable digest: those bytes depend on the descriptor digest embedded by
/// the emitter. A separate authenticated post-emission record must bind the
/// descriptor digest to the actual source, object and linked executable, their
/// producer commands and inspected identities before native entry is permitted.
/// Merely constructing this descriptor grants no permission to execute.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ProductEntry {
    Normal,
    ShortRhsControl,
}

fn product_descriptor(
    root: FunctionId,
    plan_digest: &[u8; 32],
    selected: &PlanAssociation,
    entry: ProductEntry,
) -> Result<(Vec<u8>, [u8; 32]), ExecutionError> {
    if entry == ProductEntry::ShortRhsControl && root.0 != 4 {
        return Err(relation_error());
    }
    let mut writer = super::canonical::Writer::new();
    writer.bytes(b"BWN1PRD1")?;
    writer.u32(1)?;
    writer.index(root.0)?;
    writer.byte(match entry {
        ProductEntry::Normal => 1,
        ProductEntry::ShortRhsControl => 2,
    })?;
    writer.bytes(plan_digest)?;
    super::canonical::association(&mut writer, selected)?;
    writer.finish()
}

pub(super) struct PlannedProduct<'p, 'a> {
    plan: &'p NativePlanV1<'a>,
    entry: ProductEntry,
    record: Vec<u8>,
    association: super::carrier::N1AssociationV1,
}
impl<'p, 'a> PlannedProduct<'p, 'a> {
    pub(super) fn from_validated(
        validated: &ValidatedPlan<'p, 'a>,
    ) -> Result<Self, ExecutionError> {
        Self::for_selected_entry(validated, ProductEntry::Normal)
    }

    /// The named short-RHS fault control has a separate generated entry in
    /// the same selected backend product. Its descriptor must differ from the
    /// normal entry; neither descriptor authenticates produced bytes by itself.
    pub(super) fn for_selected_entry(
        validated: &ValidatedPlan<'p, 'a>,
        entry: ProductEntry,
    ) -> Result<Self, ExecutionError> {
        let plan = validated.plan();
        if entry == ProductEntry::ShortRhsControl && plan.root.0 != 4 {
            return Err(relation_error());
        }
        let selected = plan.association.as_ref().ok_or_else(relation_error)?;
        // ValidatedPlan must retain the real original approval; the plan's
        // byte associations are checked independently during validation.
        let (_, plan_digest) = super::canonical::proposal(plan)?;
        let (record, product_digest) =
            product_descriptor(plan.root, &plan_digest, selected, entry)?;
        let association = super::carrier::N1AssociationV1 {
            fixture: selected.fixture_sha256,
            plan: plan_digest,
            product: product_digest,
            contract: selected.contract_sha256,
        };
        Ok(Self {
            plan,
            entry,
            record,
            association,
        })
    }

    /// Exact planned bytes and expected carrier fields; this is usable during
    /// emission only, not as a substitute for post-emission authentication.
    pub(super) fn for_plan(
        &self,
        validated: &ValidatedPlan<'p, 'a>,
    ) -> Result<(&[u8], super::carrier::N1AssociationV1), ExecutionError> {
        if !std::ptr::eq(self.plan, validated.plan()) {
            return Err(relation_error());
        }
        Ok((&self.record, self.association))
    }

    /// Called by a named entry's emitter/coordinator to prevent a normal and
    /// control entry from sharing an association under the same plan/backend.
    pub(super) fn require_entry(
        &self,
        validated: &ValidatedPlan<'p, 'a>,
        entry: ProductEntry,
    ) -> Result<(&[u8], super::carrier::N1AssociationV1), ExecutionError> {
        if self.entry != entry {
            return Err(relation_error());
        }
        self.for_plan(validated)
    }
}

/// Decompose the admitted structural closure. This alone does not prove N1
/// readiness: only the future fully validated geometry/event plan may emit.
pub(super) fn lower<'a>(
    fixture: &'a super::fixture::Fixture,
    contract: &super::super::contract::Contract<'a>,
) -> Result<NativePlanV1<'a>, ExecutionError> {
    contract.validate()?;
    let executable = contract.executable;
    if !std::ptr::eq(executable, fixture.executable()) {
        return Err(ExecutionError::integrity("N1 fixture approval association"));
    }
    let admitted = super::admit::admit(fixture, contract.entry())?;
    if !contract.same_approval(&admitted)
        || contract.functions() != admitted.functions()
        || contract.sites() != admitted.sites()
        || contract.schedule() != admitted.schedule()
    {
        return Err(ExecutionError::integrity("N1 plan admission association"));
    }
    let operation_count = contract
        .functions()
        .len()
        .checked_add(contract.sites().len())
        .ok_or_else(|| ExecutionError::integrity("N1 plan operations"))?;
    if operation_count > 64 || contract.functions().len() > 64 {
        return Err(ExecutionError::integrity("N1 plan operations"));
    }
    let mut functions = Vec::new();
    functions
        .try_reserve_exact(contract.functions().len())
        .map_err(|_| ExecutionError::integrity("N1 plan allocation"))?;
    let mut operations = Vec::new();
    operations
        .try_reserve_exact(operation_count)
        .map_err(|_| ExecutionError::integrity("N1 plan allocation"))?;
    for &id in contract.functions() {
        let f = executable.function(id)?;
        if f.blocks().len() > 64 {
            return Err(ExecutionError::integrity("N1 plan blocks"));
        }
        let mut blocks = Vec::new();
        blocks
            .try_reserve_exact(f.blocks().len())
            .map_err(|_| ExecutionError::integrity("N1 plan allocation"))?;
        operations.push(PlanOperation {
            function: id,
            block: f.entry(),
            statement: usize::MAX,
            role: PlanRole::Entry,
            contract_site: None,
            origin: executable.program.function(id).span(),
            origin_kind: crate::mir::OriginKind::FunctionBoundary,
            expression: None,
            children: Vec::new(),
            facts: None,
        });
        for (bid, block) in f.blocks() {
            blocks.push(PlanBlock {
                id: bid,
                origin: executable.origin(id, bid)?,
                statements: block.statements().to_vec(),
                terminator: block.terminator().clone(),
            });
        }
        for site in contract.sites().iter().filter(|site| site.function == id) {
            let role = match site.role {
                super::super::contract::Role::Statement => PlanRole::Statement,
                super::super::contract::Role::Terminator => PlanRole::Terminator,
                super::super::contract::Role::Expression => PlanRole::Expression,
            };
            let expression = if role == PlanRole::Expression {
                let (value, _) = contract
                    .expressions()
                    .iter()
                    .find(|(_, ordinal)| *ordinal == site.ordinal)
                    .ok_or_else(|| ExecutionError::integrity("N1 expression site"))?;
                Some((**value).clone())
            } else {
                None
            };
            operations.push(PlanOperation {
                function: id,
                block: site.block,
                statement: site.statement,
                role,
                contract_site: Some(site.ordinal),
                origin: site.origin,
                origin_kind: executable.origin(id, site.block)?.kind,
                expression,
                children: Vec::new(),
                facts: None,
            });
        }
        functions.push(PlanFunction {
            id,
            entry: f.entry(),
            blocks,
        });
    }
    if operations.len() > 64 {
        return Err(ExecutionError::integrity("N1 plan operations"));
    }
    for index in 0..operations.len() {
        let mut next = index + 1;
        let mut children = Vec::new();
        children
            .try_reserve_exact(2)
            .map_err(|_| ExecutionError::integrity("N1 plan allocation"))?;
        if let Some(expr) = &operations[index].expression {
            for child in direct_children(expr)? {
                let actual = operations
                    .get(next)
                    .ok_or_else(|| ExecutionError::integrity("N1 plan child"))?;
                if actual.expression.as_ref() != Some(child)
                    || actual.function != operations[index].function
                    || actual.block != operations[index].block
                    || actual.statement != operations[index].statement
                {
                    return Err(ExecutionError::integrity("N1 plan child correspondence"));
                }
                children.push(next);
                next = next
                    .checked_add(subtree_nodes(child, 0)?)
                    .ok_or_else(|| ExecutionError::integrity("N1 plan child overflow"))?;
            }
        } else if operations[index].role != PlanRole::Entry {
            if let Some(candidate) = operations.get(next) {
                if candidate.role == PlanRole::Expression
                    && candidate.function == operations[index].function
                    && candidate.block == operations[index].block
                    && candidate.statement == operations[index].statement
                {
                    children.push(next);
                }
            }
        }
        operations[index].children = children;
    }
    let mut plan = NativePlanV1 {
        fixture,
        executable,
        root: contract.entry(),
        functions,
        edges: Vec::new(),
        operations,
        relationships: Vec::new(),
        geometry: Vec::new(),
        limit_suffixes: Vec::new(),
        qualified_next_let: None,
        maxima: None,
        association: None,
    };
    plan.edges = edge_table(&plan)?;
    plan.relationships = relationship_table(&plan)?;
    Ok(plan)
}

/// This diagnostic owner retains the complete constructed prefix only while
/// its original request and attempt are live. It is not a plan, seal, or replay
/// claim. Its buffers die before the temporary storage scope reconciles them.
struct AccountedStaticCandidate<'s, 'a> {
    owner: &'s super::fixture::Attempt<'a>,
    request_id: u64,
    attempt_id: u64,
    root: FunctionId,
    functions: Vec<PlanFunction>,
    operations: Vec<PlanOperation>,
    edges: Vec<PlanEdge>,
    relationships: Vec<ReachRelationship>,
    facts: Vec<super::accounted_facts::ColorFreeFact>,
    census: Option<super::accounted_census::NominalCensus>,
    ordered: Option<super::accounted_occurrences::OrderedNominal>,
    machine: Option<super::accounted_machine_prefix::MachineTaskPrefix>,
    initial_cuts: Option<super::accounted_machine_cuts::InitialCutPartitions>,
    next_machine: Option<super::accounted_machine_next::NextPrefix>,
    next_cuts: Option<super::accounted_machine_next_cuts::NextCutPartitions>,
    follow_machine: Option<super::accounted_machine_follow::FollowPrefix>,
    follow_cuts: Option<super::accounted_machine_follow_cuts::FollowCutPartitions>,
    callee_machine: Option<super::accounted_machine_callee::CalleePrefix>,
    callee_cuts: Option<super::accounted_machine_callee_cuts::CalleeCutPartitions>,
    commit_machine: Vec<super::accounted_machine_commit::CommitRow>,
    loop_entry: Option<super::accounted_machine_loop_entry::LoopEntry>,
    first_next: Option<super::accounted_machine_first_next::FirstNext>,
    post_commit_cuts: Option<super::accounted_machine_post_commit_cuts::PostCommitCuts>,
    step_entry: Option<super::accounted_machine_step_entry::StepEntry>,
    step_entry_cuts: Option<super::accounted_machine_step_entry_cuts::StepEntryCuts>,
    step_body: Option<super::accounted_machine_step_body::StepBody>,
    scalar_commit: Option<super::accounted_machine_scalar_commit::ScalarCommit>,
    backedge: Option<super::accounted_machine_first_backedge::Backedge>,
    reused_next: Option<super::accounted_machine_reused_next::ReusedNext>,
    reuse_cuts: Option<super::accounted_machine_reuse_cuts::ReuseCuts>,
}
impl AccountedStaticCandidate<'_, '_> {
    fn require(
        &self,
        admitted: &super::admit::AdmittedAttempt<'_, '_>,
    ) -> Result<(), ExecutionError> {
        let attempt = admitted.attempt();
        // A wrong candidate is rejected locally, before touching either
        // account. Equal source contents do not establish owner provenance.
        if !std::ptr::eq(self.owner, attempt)
            || self.request_id != attempt.request_identity()
            || self.attempt_id != attempt.identity()
            || self.root != attempt.root()
            || admitted.contract().entry() != self.root
        {
            return Err(ExecutionError::integrity("N1 foreign static candidate"));
        }
        attempt.require_executable(admitted.contract().executable)
    }
}

// A fault probe can mutate only the component that the next checker sees.
// Later probes cannot invalidate an earlier checked dependency.
// Mutation wrappers live in a sibling module. Their owner-bearing fields are
// private there, and callbacks can access only Copy rows or narrow methods.
use super::accounted_fault_view::{CensusFault, CoreFault, FaultRows, OrderedFault};
type ScalarQueue = [Option<super::accounted_machine_next::NextTask>; 6];
type ScalarQueueProbe<'c> = dyn FnMut(&ScalarQueue) -> Result<(), ExecutionError> + 'c;

enum CandidateFault<'c> {
    Core(CoreFault<'c>),
    Edges(FaultRows<'c, PlanEdge>),
    Relationships(FaultRows<'c, ReachRelationship>),
    Facts(FaultRows<'c, super::accounted_facts::ColorFreeFact>),
    Census(CensusFault<'c>),
    Ordered(OrderedFault<'c>),
    Machine(FaultRows<'c, super::accounted_machine_prefix::PrefixRow>),
    InitialCuts(FaultRows<'c, super::accounted_machine_cuts::PrefixCutClass>),
    NextMachine(FaultRows<'c, super::accounted_machine_next::NextRow>),
    NextCuts(FaultRows<'c, super::accounted_machine_next_cuts::NextCutClass>),
    Follow(FaultRows<'c, super::accounted_machine_follow::FollowRow>),
    FollowCuts(FaultRows<'c, super::accounted_machine_follow_cuts::FollowCutClass>),
    ShortCutLedger(FaultRows<'c, super::accounted_short_cut_ledger::ShortCut>),
    CheckedShortCuts(&'c [super::accounted_short_cut_ledger::ShortCut]),
    ComputeCutLedger(FaultRows<'c, super::accounted_compute_cut_ledger::ComputeCut>),
    CheckedComputeCuts(&'c [super::accounted_compute_cut_ledger::ComputeCut]),
    ComputeSeedAssembly(ComputeSeedAssembly),
    ComputeSeedTransferDestination(&'c mut u16),
    ComputeLoopAssembly(ComputeLoopAssembly),
    ComputeLoopGeometryStorage(&'c mut bool),
    ComputeBranchSuccessorOperand(&'c mut u64),
    ComputeAssignmentAssembly(ComputeAssignmentAssembly),
    ComputeAssignmentGeometryStorage(&'c mut bool),
    ComputeAssignmentDestination(&'c mut u32),
    ComputeStepAssembly(ComputeStepAssembly),
    ComputeStepGeometryStorage(&'c mut bool),
    ComputeStepReturnActivation(&'c mut EventOperand),
    ComputeExitAssembly(ComputeExitAssembly),
    ComputeExitGeometryStorage(&'c mut bool),
    ComputeExitDeliveryHalf(&'c mut u8),
    ComputeCallerAssembly(ComputeCallerAssembly),
    ComputeCallerGeometryStorage(&'c mut bool),
    ComputeCallerPriorGeneration(&'c mut u32),
    ComputeScheduleAssembly(ComputeScheduleAssembly),
    ComputeScheduleQualification(&'c mut Option<compute_schedule::QualificationFault>),
    ComputeScheduleReverseInput(&'c mut bool),
    ComputeScheduleGeometryOwner(&'c mut usize),
    ComputeScheduleGeometryOrder(&'c mut [usize]),
    ComputeSchedulePublished(&'c [usize]),
    ComputeEncoding(super::compute_candidate_binding::EncodingProbe<'c>),
    ComputeJoinControl(&'c mut super::compute_joined_evidence::Control),
    ComputeJoinChecked(&'c super::compute_joined_evidence::JoinedBindings),
    ComputeDictionaryCap(&'c mut usize),
    ComputeDictionaryObject(&'c [u8], [u8; 32]),
    ComputeDictionaryControl(&'c mut super::dictionary_plan_validation_controls::Control),
    ComputeDictionaryValidated([u8; 32], [u8; 32]),
    TrapTail(FaultRows<'c, super::accounted_machine_trap::TrapRow>),
    TrapCutLedger(FaultRows<'c, super::accounted_trap_cut_ledger::TrapCut>),
    TrapLiveCuts(FaultRows<'c, super::accounted_trap_live_cuts::TrapLiveCut>),
    TrapInterference(&'c mut [(u16, u16)], &'c mut [u16]),
    CheckedTrapCuts(&'c super::accounted_trap_cut_ledger::TrapCutLedger),
    WideCutLedger(FaultRows<'c, super::accounted_wide_cut_ledger::WideCut>),
    CheckedWideCuts(&'c super::accounted_wide_cut_ledger::WideCutLedger),
    Callee(FaultRows<'c, super::accounted_machine_callee::CalleeRow>),
    CalleeCuts(FaultRows<'c, super::accounted_machine_callee_cuts::CalleeCutClass>),
    CommitQueue(&'c mut [Option<super::accounted_machine_next::NextTask>; 6]),
    CommitRows(FaultRows<'c, super::accounted_machine_commit::CommitRow>),
    LoopEntry(FaultRows<'c, super::accounted_machine_loop_entry::LoopEntryRow>),
    FirstNext(FaultRows<'c, super::accounted_machine_first_next::FirstNextRow>),
    PostCommitCuts(FaultRows<'c, super::accounted_machine_post_commit_cuts::PostCommitCut>),
    StepEntry(FaultRows<'c, super::accounted_machine_step_entry::StepEntryRow>),
    StepEntryCuts(FaultRows<'c, super::accounted_machine_step_entry_cuts::StepEntryCut>),
    StepBody(FaultRows<'c, super::accounted_machine_step_body::StepBodyRow>),
    StepReturnSuffix(&'c mut super::accounted_step_return_suffix::StepReturnSuffix),
    FirstScalarCommitRows(FaultRows<'c, super::accounted_machine_scalar_commit::ScalarCommitRow>),
    FirstScalarCommit(&'c mut super::accounted_first_scalar_commit::FirstScalarCommit),
    FirstScalarCommitChecked(&'c super::accounted_machine_scalar_commit::ScalarCommit),
    FirstCallerDriveRows(FaultRows<'c, super::accounted_machine_first_backedge::BackedgeRow>),
    FirstCallerDriveChecked(&'c [super::accounted_machine_first_backedge::BackedgeRow]),
    FirstTrueAssignmentRows(&'c mut [super::accounted_machine_first_backedge::BackedgeRow]),
    FirstTrueAssignmentChecked(&'c [super::accounted_machine_first_backedge::BackedgeRow]),
    FirstTrueGotoRows(&'c mut [super::accounted_machine_first_backedge::BackedgeRow]),
    FirstTrueGotoChecked(&'c [super::accounted_machine_first_backedge::BackedgeRow]),
    FirstJoinedStatementRows(&'c mut [super::accounted_machine_first_backedge::BackedgeRow]),
    FirstJoinedStatementChecked(&'c [super::accounted_machine_first_backedge::BackedgeRow]),
    FirstJoinedBinaryRows(&'c mut [super::accounted_machine_first_backedge::BackedgeRow]),
    FirstJoinedBinaryChecked(&'c [super::accounted_machine_first_backedge::BackedgeRow]),
    FirstJoinedLeftRows(&'c mut [super::accounted_machine_first_backedge::BackedgeRow]),
    FirstJoinedLeftChecked(&'c [super::accounted_machine_first_backedge::BackedgeRow]),
    FirstJoinedRightRows(&'c mut [super::accounted_machine_first_backedge::BackedgeRow]),
    FirstJoinedRightChecked(&'c [super::accounted_machine_first_backedge::BackedgeRow]),
    FirstJoinedSubtractionRows(&'c mut [super::accounted_machine_first_backedge::BackedgeRow]),
    FirstJoinedSubtractionChecked(&'c [super::accounted_machine_first_backedge::BackedgeRow]),
    FirstJoinedCommitRows(&'c mut [super::accounted_machine_first_backedge::BackedgeRow]),
    FirstJoinedCommitChecked(&'c [super::accounted_machine_first_backedge::BackedgeRow]),
    FirstJoinedGotoRows(&'c mut [super::accounted_machine_first_backedge::BackedgeRow]),
    FirstJoinedGotoChecked(&'c [super::accounted_machine_first_backedge::BackedgeRow]),
    ThirdIterationFalseArmRows(&'c mut [super::accounted_machine_first_backedge::BackedgeRow]),
    ThirdIterationBackedgeChecked(&'c [super::accounted_machine_first_backedge::BackedgeRow]),
    CheckedThirdIterationCuts(&'c [super::accounted_compute_cut_ledger::ComputeCut]),
    ThirdBackedgeFromFullRows(&'c [super::accounted_machine_first_backedge::BackedgeRow]),
    ReusedIterationChecked(
        u8,
        &'c [super::accounted_machine_first_backedge::BackedgeRow],
    ),
    Backedge(FaultRows<'c, super::accounted_machine_first_backedge::BackedgeRow>),
    ReusedNext(FaultRows<'c, super::accounted_machine_reused_next::ReuseRow>),
    ReuseCuts(FaultRows<'c, super::accounted_machine_reuse_cuts::ReuseCut>),
    // Reuse hooks are keyed by the step being completed. The following
    // Let and cut partition describe its transition to the next occurrence.
    ReusedEntryQueue(
        u8,
        super::accounted_machine_step_entry::ReusedEntryPop,
        &'c mut ScalarQueue,
    ),
    ReusedEntry(
        u8,
        FaultRows<'c, super::accounted_machine_step_entry::StepEntryRow>,
    ),
    ReusedBody(
        u8,
        FaultRows<'c, super::accounted_machine_step_body::StepBodyRow>,
    ),
    ReusedCommitQueue(u8, &'c mut ScalarQueue, &'c mut ScalarQueueProbe<'c>),
    ReusedCommit(
        u8,
        FaultRows<'c, super::accounted_machine_scalar_commit::ScalarCommitRow>,
    ),
    ReusedBackedge(
        u8,
        FaultRows<'c, super::accounted_machine_first_backedge::BackedgeRow>,
    ),
    FollowingReuse(
        u8,
        FaultRows<'c, super::accounted_machine_reused_next::ReuseRow>,
    ),
    FollowingCuts(
        u8,
        FaultRows<'c, super::accounted_machine_reuse_cuts::ReuseCut>,
    ),
    ScalarCommitQueue(&'c mut ScalarQueue, &'c mut ScalarQueueProbe<'c>),
}

/// Accounted construction of the original MIR core and its static CFG edges.
/// The edge correspondence check runs while the core is live. Both are
/// destroyed before the attempt closes.
/// `AdmittedAttempt` is the only input; an arbitrary Contract cannot enter.
pub(super) fn lower_accounted(
    admitted: &super::admit::AdmittedAttempt<'_, '_>,
) -> Result<(), ExecutionError> {
    lower_accounted_with(admitted, |_| {})
}

pub(super) fn check_compute_interpreter(controls: bool) -> Result<(), ExecutionError> {
    check_interpreter_cuts(FunctionId(2), controls)
}

#[test]
fn compute_joined_timeline_rejects_corruptions_without_resuming_attempt() {
    use super::{
        admit::admit_accounted,
        compute_joined_evidence::{self, Control},
        fixture::{Fixture, Request},
    };
    for (control, expected, remainder) in [
        (
            Control::ShiftAcrossBoundary,
            ExecutionError::integrity("N1 compute joined slot phase"),
            None,
        ),
        (
            Control::NonzeroVacancy,
            ExecutionError::integrity("N1 compute joined slot payload and generation"),
            None,
        ),
        (
            Control::None,
            ExecutionError::new(ErrorKind::ConfiguredLimit("N1 attempt work"), START),
            Some(20_000),
        ),
    ] {
        let root = FunctionId(2);
        let request =
            Request::new(Fixture::prepare(Fixture::frozen_bytes()).unwrap(), root).unwrap();
        let attempt = request.begin_attempt(5_000_000, 20_000_000).unwrap();
        {
            let admitted = admit_accounted(&attempt).unwrap();
            let original = admitted.contract();
            let base = lower(request.fixture(), original).unwrap();
            let proposal = super::test_gate::checked_compute_plan(base, original).unwrap();
            let mut checked = None;
            let result = lower_accounted_with(&admitted, |view| {
                if let CandidateFault::CheckedComputeCuts(cuts) = view {
                    if let Some(remainder) = remainder {
                        let before = attempt.remaining().0;
                        attempt
                            .work(before.checked_sub(remainder).unwrap())
                            .unwrap();
                    }
                    checked = Some(compute_joined_evidence::check(
                        &admitted, &proposal, cuts, control, false,
                    ));
                    let remaining = attempt.remaining();
                    assert_eq!(
                        compute_joined_evidence::check(
                            &admitted,
                            &proposal,
                            cuts,
                            Control::None,
                            false,
                        ),
                        Err(expected.clone()),
                    );
                    assert_eq!(attempt.remaining(), remaining);
                }
            });
            assert_eq!(checked.expect("checked cut ledger"), Err(expected.clone()));
            assert_eq!(result.and(attempt.work(0)), Err(expected.clone()));
        }
        assert_eq!(attempt.finish_closed(), Err(expected));
        assert_eq!(request.attempt_storage_snapshot().0, 0);
    }
}

#[test]
fn compute_joined_timeline_reconciles_original_payloads_and_all_stops() {
    use super::{
        admit::admit_accounted,
        compute_joined_evidence::{self, Control},
        fixture::{Fixture, Request},
    };
    const WORK: usize = 9_000_000;
    const STORAGE: usize = 20_000_000;
    let request = Request::new(
        Fixture::prepare(Fixture::frozen_bytes()).unwrap(),
        FunctionId(2),
    )
    .unwrap();
    let run = |attempt: &super::fixture::Attempt<'_>| -> Result<_, ExecutionError> {
        let admitted = admit_accounted(attempt)?;
        let original = admitted.contract();
        // The proposal assembly still uses the predecessor path. All work
        // measured below validates or replays that already-built proposal.
        let base = lower(request.fixture(), original)?;
        let proposal = super::test_gate::checked_compute_plan(base, original)?;
        let mut checked = None;
        lower_accounted_with(&admitted, |view| {
            if let CandidateFault::CheckedComputeCuts(cuts) = view {
                checked = Some((|| {
                    let before = attempt.remaining();
                    let joined = compute_joined_evidence::check(
                        &admitted,
                        &proposal,
                        cuts,
                        Control::None,
                        true,
                    )?;
                    let after = attempt.remaining();
                    assert_eq!(before.1, after.1);
                    Ok((joined, before.0 - after.0))
                })());
            }
        })?;
        checked.expect("checked cut ledger")
    };
    let attempt = request.begin_attempt(WORK, STORAGE).unwrap();
    let (joined, joined_work) = run(&attempt).unwrap();
    let used = WORK - attempt.remaining().0;
    let (live, peak, _, disposed) = request.attempt_storage_snapshot();
    assert_eq!(live, 0);
    attempt.finish_closed().unwrap();

    let binding =
        |bytes: [u8; 32]| -> String { bytes.iter().map(|byte| format!("{byte:02x}")).collect() };
    let timeline = binding(joined.timeline);
    let candidate = binding(joined.candidate);
    assert_eq!(
        timeline,
        "9def1c3efafe40a2c150398d799fd4ff9788b919285896ecadb06c417c47689b"
    );
    assert_eq!(
        candidate,
        "76d1c22b5c48ebff225db04fe6599526286e7b0d9295c19357e5d7c5c92caed2"
    );
    eprintln!(
        "compute joined pre-emission timeline binding {timeline}; candidate binding {candidate}; {joined_work} joined work units, {used} measured total work units, {peak} peak bytes, {disposed} disposals",
    );

    let attempt = request.begin_attempt(used, peak).unwrap();
    assert_eq!(run(&attempt), Ok((joined, joined_work)));
    assert_eq!(attempt.remaining(), (0, peak, 1));
    assert_eq!(
        request.attempt_storage_snapshot(),
        (0, peak, peak, disposed)
    );
    attempt.finish_closed().unwrap();

    for (work, storage, limit) in [
        (used - 1, peak, "N1 attempt work"),
        (used, peak - 1, "N1 attempt storage"),
    ] {
        let attempt = request.begin_attempt(work, storage).unwrap();
        let error = run(&attempt).unwrap_err();
        assert_eq!(error.kind, ErrorKind::ConfiguredLimit(limit));
        let (live, failure_peak, _, failure_disposed) = request.attempt_storage_snapshot();
        assert_eq!(live, 0);
        assert!(failure_peak > 0 && failure_disposed > 0);
        let remaining = attempt.remaining();
        assert_eq!(run(&attempt), Err(error.clone()));
        assert_eq!(attempt.remaining(), remaining);
        assert_eq!(attempt.finish_closed(), Err(error));
    }

    // Exercise the existing lower diagnostic allowance directly. The
    // assembled proposal is still supplied on this test route, so this
    // receipt measures only the charged parts of the attempt.
    let attempt = request.begin_attempt(5_000_000, STORAGE).unwrap();
    let error = run(&attempt).unwrap_err();
    assert_eq!(error.kind, ErrorKind::ConfiguredLimit("N1 attempt work"));
    assert_eq!(request.attempt_storage_snapshot().0, 0);
    let remaining = attempt.remaining();
    assert_eq!(run(&attempt), Err(error.clone()));
    assert_eq!(attempt.remaining(), remaining);
    eprintln!(
        "compute joined checkpoint at 5,000,000 work units rejected with {} work remaining",
        remaining.0
    );
    assert_eq!(attempt.finish_closed(), Err(error));
}

#[test]
fn compute_construction_control_facts_share_the_checked_shape_and_cut_budget() {
    use super::{
        admit::admit_accounted,
        fixture::{Fixture, Request},
    };
    use crate::execution::ErrorKind;

    const WORK: usize = 5_000_000;
    const STORAGE: usize = 20_000_000;
    let request = Request::new(
        Fixture::prepare(Fixture::frozen_bytes()).unwrap(),
        FunctionId(2),
    )
    .unwrap();
    let run = |attempt: &super::fixture::Attempt<'_>, cut_count: &mut usize| {
        let admitted = admit_accounted(attempt)?;
        lower_accounted_with_compute_control_facts(
            &admitted,
            ComputeEnd::RootReturn,
            true,
            |view| {
                if let CandidateFault::CheckedComputeCuts(cuts) = view {
                    *cut_count = cuts.len();
                }
            },
        )
    };
    let attempt = request.begin_attempt(WORK, STORAGE).unwrap();
    let mut cut_count = 0;
    run(&attempt, &mut cut_count).unwrap();
    assert_eq!(cut_count, 4_258);
    let used = WORK - attempt.remaining().0;
    let (live, peak, _, disposed) = request.attempt_storage_snapshot();
    assert_eq!(live, 0);
    assert!(peak > 0 && disposed > 0);
    attempt.finish_closed().unwrap();
    eprintln!("compute shared structural and control-fact slice used {used} work units, {peak} peak bytes, {disposed} disposals");

    let attempt = request.begin_attempt(used, peak).unwrap();
    cut_count = 0;
    run(&attempt, &mut cut_count).unwrap();
    assert_eq!(cut_count, 4_258);
    assert_eq!(attempt.remaining(), (0, peak, 1));
    assert_eq!(
        request.attempt_storage_snapshot(),
        (0, peak, peak, disposed)
    );
    attempt.finish_closed().unwrap();

    for (work, storage, limit) in [
        (used - 1, peak, "N1 attempt work"),
        (used, peak - 1, "N1 attempt storage"),
    ] {
        let attempt = request.begin_attempt(work, storage).unwrap();
        cut_count = 0;
        let error = run(&attempt, &mut cut_count).unwrap_err();
        assert_eq!(error.kind, ErrorKind::ConfiguredLimit(limit));
        let (live, failure_peak, _, failure_disposed) = request.attempt_storage_snapshot();
        assert_eq!(live, 0);
        assert!(failure_peak > 0 && failure_disposed > 0);
        let remaining = attempt.remaining();
        cut_count = 0;
        assert_eq!(run(&attempt, &mut cut_count), Err(error.clone()));
        assert_eq!(cut_count, 0);
        assert_eq!(attempt.remaining(), remaining);
        assert_eq!(attempt.finish_closed(), Err(error));
    }
}

#[test]
fn compute_construction_seed_stops_on_exact_debit_and_destroys_partial_owners() {
    use super::{
        admit::admit_accounted,
        fixture::{Fixture, Request},
    };

    const WORK: usize = 5_000_000;
    const STORAGE: usize = 20_000_000;
    let request = Request::new(
        Fixture::prepare(Fixture::frozen_bytes()).unwrap(),
        FunctionId(2),
    )
    .unwrap();
    let run = |attempt: &super::fixture::Attempt<'_>,
               phase: &mut Option<ComputeSeedAssembly>,
               before_let: &mut usize,
               corrupt_transfer: bool,
               transfer_count: &mut usize| {
        let admitted = admit_accounted(attempt)?;
        lower_accounted_with_compute_facts(
            &admitted,
            ComputeEnd::RootReturn,
            Some(ComputeFactsEnd::Seed),
            |view| {
                match view {
                    CandidateFault::ComputeSeedAssembly(stage) => {
                        *phase = Some(stage);
                        if stage == ComputeSeedAssembly::InitialLet {
                            *before_let = attempt.remaining().0;
                        }
                    }
                    CandidateFault::ComputeSeedTransferDestination(slot) => {
                        *transfer_count += 1;
                        if corrupt_transfer {
                            // The original destination is held row 1. Row 2
                            // is a distinct physical row, not a self-move.
                            *slot ^= 3;
                        }
                    }
                    _ => {}
                }
            },
        )
    };

    let attempt = request.begin_attempt(WORK, STORAGE).unwrap();
    let mut phase = None;
    let mut before_let = 0;
    let mut transfers = 0;
    run(&attempt, &mut phase, &mut before_let, false, &mut transfers).unwrap();
    assert_eq!(phase, Some(ComputeSeedAssembly::Complete));
    assert_eq!(transfers, 1);
    let used = WORK - attempt.remaining().0;
    let (live, peak, available, disposed) = request.attempt_storage_snapshot();
    assert_eq!((live, available), (0, STORAGE));
    let setup = WORK - before_let;
    assert!(setup > 0 && setup < used);
    attempt.finish_closed().unwrap();
    eprintln!(
        "accounted seed prefix: {used} work, {peak} peak bytes, {disposed} disposals; initial Let begins after {setup} work",
    );

    let attempt = request.begin_attempt(used, peak).unwrap();
    phase = None;
    before_let = 0;
    transfers = 0;
    run(&attempt, &mut phase, &mut before_let, false, &mut transfers).unwrap();
    assert_eq!(phase, Some(ComputeSeedAssembly::Complete));
    assert_eq!(used - before_let, setup);
    assert_eq!(transfers, 1);
    assert_eq!(attempt.remaining(), (0, peak, 1));
    assert_eq!(
        request.attempt_storage_snapshot(),
        (0, peak, peak, disposed)
    );
    attempt.finish_closed().unwrap();

    for (work, storage, limit, corrupt) in [
        (setup - 1, peak, Some("N1 attempt work"), false),
        (used - 1, peak, Some("N1 attempt work"), false),
        (used, peak - 1, Some("N1 attempt storage"), false),
        (used, peak, None, true),
    ] {
        let attempt = request.begin_attempt(work, storage).unwrap();
        phase = None;
        before_let = 0;
        transfers = 0;
        let error = run(
            &attempt,
            &mut phase,
            &mut before_let,
            corrupt,
            &mut transfers,
        )
        .unwrap_err();
        let denial = attempt.construction_denial();
        match limit {
            Some(limit) => {
                assert_eq!(error.kind, ErrorKind::ConfiguredLimit(limit));
                let denial = denial.expect("configured stop has an exact denied debit");
                assert!(denial.requested > denial.available);
                let expected = if limit == "N1 attempt work" {
                    "work"
                } else {
                    "storage"
                };
                assert_eq!(denial.resource, expected);
                if work == used - 1 {
                    assert_eq!(phase, Some(ComputeSeedAssembly::InstalledEvidence));
                }
            }
            None => {
                assert_eq!(transfers, 1);
                assert_eq!(phase, Some(ComputeSeedAssembly::InstalledEvidence));
                assert!(matches!(error.kind, ErrorKind::Integrity(_)));
                assert!(denial.is_none());
            }
        }
        let (live, partial_peak, available, released) = request.attempt_storage_snapshot();
        assert_eq!((live, available), (0, storage));
        assert!(partial_peak > 0 && released > 0);
        eprintln!(
            "accounted seed rejection: caps {work}/{storage}, stage {phase:?}, {error:?}, denied {denial:?}, peak {partial_peak}, disposals {released}"
        );
        let remaining = attempt.remaining();
        phase = None;
        transfers = 0;
        assert_eq!(
            run(&attempt, &mut phase, &mut before_let, false, &mut transfers),
            Err(error.clone()),
        );
        assert_eq!((phase, transfers), (None, 0));
        assert_eq!(attempt.construction_denial(), denial);
        assert_eq!(attempt.remaining(), remaining);
        assert_eq!(attempt.finish_closed(), Err(error));
    }
}

#[test]
fn compute_construction_loop_branch_shares_limits_and_destroys_partial_owners() {
    use super::{
        admit::admit_accounted,
        fixture::{Fixture, Request},
    };

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Control {
        Nominal,
        NestedGeometry,
        SuccessorOperand,
    }
    const WORK: usize = 5_000_000;
    const STORAGE: usize = 20_000_000;
    let request = Request::new(
        Fixture::prepare(Fixture::frozen_bytes()).unwrap(),
        FunctionId(2),
    )
    .unwrap();
    let run = |attempt: &super::fixture::Attempt<'_>,
               phase: &mut Option<ComputeLoopAssembly>,
               control: Control| {
        let admitted = admit_accounted(attempt)?;
        lower_accounted_with_compute_facts(
            &admitted,
            ComputeEnd::RootReturn,
            Some(ComputeFactsEnd::Branch),
            |view| match view {
                CandidateFault::ComputeLoopAssembly(stage) => *phase = Some(stage),
                CandidateFault::ComputeLoopGeometryStorage(constrain) => {
                    *constrain = control == Control::NestedGeometry;
                }
                CandidateFault::ComputeBranchSuccessorOperand(operation) => {
                    if control == Control::SuccessorOperand {
                        // Keep the independently checked relationship intact.
                        assert_eq!(*operation, 15);
                        *operation = 16;
                    }
                }
                _ => {}
            },
        )
    };

    let attempt = request.begin_attempt(WORK, STORAGE).unwrap();
    let mut phase = None;
    run(&attempt, &mut phase, Control::Nominal).unwrap();
    assert_eq!(phase, Some(ComputeLoopAssembly::Complete));
    let work = WORK - attempt.remaining().0;
    let (live, peak, available, disposed) = request.attempt_storage_snapshot();
    assert_eq!((live, available), (0, STORAGE));
    attempt.finish_closed().unwrap();
    eprintln!("accounted loop Branch prefix: {work} work, {peak} peak bytes, {disposed} disposals");

    let attempt = request.begin_attempt(work, peak).unwrap();
    phase = None;
    run(&attempt, &mut phase, Control::Nominal).unwrap();
    assert_eq!(phase, Some(ComputeLoopAssembly::Complete));
    assert_eq!(attempt.remaining(), (0, peak, 1));
    assert_eq!(
        request.attempt_storage_snapshot(),
        (0, peak, peak, disposed)
    );
    attempt.finish_closed().unwrap();

    for (limit, storage, control, stop) in [
        (
            work - 1,
            peak,
            Control::Nominal,
            Some(ComputeLoopAssembly::InstalledEvidence),
        ),
        (work, peak - 1, Control::Nominal, None),
        (
            work,
            peak,
            Control::NestedGeometry,
            Some(ComputeLoopAssembly::Geometry),
        ),
        (
            work,
            peak,
            Control::SuccessorOperand,
            Some(ComputeLoopAssembly::InstalledEvidence),
        ),
    ] {
        let attempt = request.begin_attempt(limit, storage).unwrap();
        phase = None;
        let error = run(&attempt, &mut phase, control).unwrap_err();
        assert_eq!(phase, stop);
        let denied = attempt.construction_denial();
        if control == Control::SuccessorOperand {
            assert_eq!(
                error.kind,
                ErrorKind::Integrity("N1 compute loop Branch and predicate facts")
            );
            assert!(denied.is_none());
        } else {
            let detail = denied.expect("configured denial recorded");
            if limit < work {
                assert_eq!(error.kind, ErrorKind::ConfiguredLimit("N1 attempt work"));
                assert_eq!(detail.resource, "work");
            } else {
                assert_eq!(error.kind, ErrorKind::ConfiguredLimit("N1 attempt storage"));
                assert_eq!(detail.resource, "storage");
            }
            assert_eq!(detail.requested, detail.available + 1);
            if control == Control::NestedGeometry {
                assert_eq!(detail.requested, std::mem::size_of::<ReserveComponent>());
            }
        }
        let (live, partial_peak, available, released) = request.attempt_storage_snapshot();
        assert_eq!((live, available), (0, storage));
        assert!(released > 0 && partial_peak > 0);
        if control == Control::NestedGeometry {
            assert!(released > 1_202); // predecessor plus newly owned geometry/scratch
        }
        eprintln!("accounted Branch rejection: caps {limit}/{storage}, control {control:?}, phase {phase:?}, {error:?}, denied {denied:?}, peak {partial_peak}, disposals {released}");
        let remaining = attempt.remaining();
        phase = None;
        assert_eq!(
            run(&attempt, &mut phase, Control::Nominal),
            Err(error.clone())
        );
        assert_eq!(phase, None);
        assert_eq!(attempt.remaining(), remaining);
        assert_eq!(attempt.construction_denial(), denied);
        assert_eq!(attempt.finish_closed(), Err(error));
    }
}

#[test]
fn compute_construction_loop_assignments_shares_limits_and_destroys_partial_owners() {
    use super::{
        admit::admit_accounted,
        fixture::{Fixture, Request},
    };

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Control {
        Nominal,
        NestedGeometry,
        DestinationField,
    }

    #[derive(Default)]
    struct Observation {
        phase: Option<ComputeAssignmentAssembly>,
        callbacks: usize,
        branch_complete: bool,
        destinations: usize,
    }

    const WORK: usize = 5_000_000;
    const STORAGE: usize = 20_000_000;
    let request = Request::new(
        Fixture::prepare(Fixture::frozen_bytes()).unwrap(),
        FunctionId(2),
    )
    .unwrap();
    let run =
        |attempt: &super::fixture::Attempt<'_>, observed: &mut Observation, control: Control| {
            let admitted = admit_accounted(attempt)?;
            lower_accounted_with_compute_facts(
                &admitted,
                ComputeEnd::RootReturn,
                Some(ComputeFactsEnd::Assignment),
                |view| {
                    observed.callbacks += 1;
                    match view {
                        CandidateFault::ComputeLoopAssembly(ComputeLoopAssembly::Complete) => {
                            observed.branch_complete = true;
                        }
                        CandidateFault::ComputeAssignmentAssembly(stage) => {
                            assert!(observed.branch_complete);
                            observed.phase = Some(stage);
                        }
                        CandidateFault::ComputeAssignmentGeometryStorage(constrain) => {
                            *constrain = control == Control::NestedGeometry;
                        }
                        CandidateFault::ComputeAssignmentDestination(field) => {
                            observed.destinations += 1;
                            // Preserve the complete template and slot identities.
                            // Only the retained record's destination field is changed.
                            assert_eq!(*field, 1);
                            if control == Control::DestinationField {
                                *field = 0;
                            }
                        }
                        _ => {}
                    }
                },
            )
        };

    let attempt = request.begin_attempt(WORK, STORAGE).unwrap();
    let mut observed = Observation::default();
    run(&attempt, &mut observed, Control::Nominal).unwrap();
    assert_eq!(observed.phase, Some(ComputeAssignmentAssembly::Complete));
    assert_eq!(observed.destinations, 1);
    let work = WORK - attempt.remaining().0;
    let (live, peak, available, disposed) = request.attempt_storage_snapshot();
    assert_eq!((live, available), (0, STORAGE));
    attempt.finish_closed().unwrap();
    eprintln!("accounted assignment prefix: {work} work, {peak} peak bytes, {disposed} disposals, final live {live}; 30 facts, 86 suffixes, 910 geometry rows");

    let attempt = request.begin_attempt(work, peak).unwrap();
    let mut repeated = Observation::default();
    run(&attempt, &mut repeated, Control::Nominal).unwrap();
    assert_eq!(repeated.phase, observed.phase);
    assert_eq!(repeated.destinations, 1);
    assert_eq!(repeated.callbacks, observed.callbacks);
    assert_eq!(attempt.remaining(), (0, peak, 1));
    assert_eq!(
        request.attempt_storage_snapshot(),
        (0, peak, peak, disposed)
    );
    attempt.finish_closed().unwrap();
    eprintln!("accounted assignment exact repetition: caps {work}/{peak}, counts 30/86/910, zero work remaining, final live 0, {disposed} disposals");

    use ComputeAssignmentAssembly::{Geometry, InstalledEvidence};
    for (limit, storage, control, stop, destinations) in [
        (work - 1, peak, Control::Nominal, Some(InstalledEvidence), 1),
        (work, peak - 1, Control::Nominal, None, 0),
        (work, peak, Control::NestedGeometry, Some(Geometry), 0),
        (
            work,
            peak,
            Control::DestinationField,
            Some(InstalledEvidence),
            1,
        ),
    ] {
        let attempt = request.begin_attempt(limit, storage).unwrap();
        let mut observed = Observation::default();
        let error = run(&attempt, &mut observed, control).unwrap_err();
        assert_eq!(
            (observed.phase, observed.destinations),
            (stop, destinations)
        );
        assert_eq!(observed.branch_complete, stop.is_some());
        let denied = attempt.construction_denial();
        if control == Control::DestinationField {
            assert_eq!(
                error.kind,
                ErrorKind::Integrity("N1 compute assignment destination field")
            );
            assert!(denied.is_none());
        } else {
            let detail = denied.expect("one-short construction debit");
            if limit < work {
                assert_eq!(error.kind, ErrorKind::ConfiguredLimit("N1 attempt work"));
                assert_eq!(
                    (detail.resource, detail.requested, detail.available),
                    ("work", 40, 39)
                );
            } else {
                assert_eq!(error.kind, ErrorKind::ConfiguredLimit("N1 attempt storage"));
                assert_eq!(detail.resource, "storage");
                if control == Control::NestedGeometry {
                    assert_eq!(detail.requested, std::mem::size_of::<ReserveComponent>());
                }
            }
            assert_eq!(detail.requested, detail.available + 1);
        }
        let (live, partial_peak, available, released) = request.attempt_storage_snapshot();
        assert_eq!((live, available), (0, storage));
        assert!(released > 0 && partial_peak > 0);
        if control == Control::NestedGeometry {
            assert!(released > 1_883);
        }
        let remaining = attempt.remaining();
        eprintln!("accounted assignment rejection: caps {limit}/{storage}, control {control:?}, phase {:?}, {error:?}, denied {denied:?}, remaining {remaining:?}, peak {partial_peak}, disposals {released}, final live {live}", observed.phase);
        let mut retry = Observation::default();
        assert_eq!(
            run(&attempt, &mut retry, Control::Nominal),
            Err(error.clone())
        );
        assert_eq!(
            (retry.phase, retry.callbacks, retry.destinations),
            (None, 0, 0)
        );
        assert_eq!(attempt.remaining(), remaining);
        assert_eq!(attempt.construction_denial(), denied);
        assert_eq!(
            request.attempt_storage_snapshot(),
            (0, partial_peak, storage, released)
        );
        assert_eq!(attempt.finish_closed(), Err(error));
    }
}

#[test]
fn compute_construction_step_shares_limits_and_destroys_partial_owners() {
    use super::{
        admit::admit_accounted,
        fixture::{Fixture, Request},
    };

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Control {
        Nominal,
        NestedGeometry,
        ReturnActivation,
    }

    #[derive(Default)]
    struct Observation {
        phase: Option<ComputeStepAssembly>,
        callbacks: usize,
        assignment_complete: bool,
        transfers: usize,
    }

    const WORK: usize = 5_000_000;
    const STORAGE: usize = 20_000_000;
    let request = Request::new(
        Fixture::prepare(Fixture::frozen_bytes()).unwrap(),
        FunctionId(2),
    )
    .unwrap();
    let run =
        |attempt: &super::fixture::Attempt<'_>, observed: &mut Observation, control: Control| {
            let admitted = admit_accounted(attempt)?;
            lower_accounted_with_compute_facts(
                &admitted,
                ComputeEnd::RootReturn,
                Some(ComputeFactsEnd::Step),
                |view| {
                    observed.callbacks += 1;
                    match view {
                        CandidateFault::ComputeAssignmentAssembly(
                            ComputeAssignmentAssembly::Complete,
                        ) => {
                            observed.assignment_complete = true;
                        }
                        CandidateFault::ComputeStepAssembly(stage) => {
                            assert!(observed.assignment_complete);
                            observed.phase = Some(stage);
                        }
                        CandidateFault::ComputeStepGeometryStorage(constrain) => {
                            *constrain = control == Control::NestedGeometry;
                        }
                        CandidateFault::ComputeStepReturnActivation(activation) => {
                            observed.transfers += 1;
                            // Keep both slots and the nominal payload intact. Only the
                            // receiver of this Return transfer is redirected.
                            assert_eq!(*activation, EventOperand::ParentActivationId);
                            if control == Control::ReturnActivation {
                                *activation = EventOperand::ActivationId;
                            }
                        }
                        _ => {}
                    }
                },
            )
        };

    let attempt = request.begin_attempt(WORK, STORAGE).unwrap();
    let mut observed = Observation::default();
    run(&attempt, &mut observed, Control::Nominal).unwrap();
    assert_eq!(observed.phase, Some(ComputeStepAssembly::Complete));
    assert_eq!(observed.transfers, 1);
    let work = WORK - attempt.remaining().0;
    let (live, peak, available, disposed) = request.attempt_storage_snapshot();
    assert_eq!((live, available), (0, STORAGE));
    attempt.finish_closed().unwrap();
    eprintln!("accounted step prefix: {work} work, {peak} peak bytes, {disposed} disposals, final live {live}; 35 facts, 100 suffixes, 1230 geometry rows");

    let attempt = request.begin_attempt(work, peak).unwrap();
    let mut repeated = Observation::default();
    run(&attempt, &mut repeated, Control::Nominal).unwrap();
    assert_eq!(repeated.phase, observed.phase);
    assert_eq!(repeated.transfers, 1);
    assert_eq!(repeated.callbacks, observed.callbacks);
    assert_eq!(attempt.remaining(), (0, peak, 1));
    assert_eq!(
        request.attempt_storage_snapshot(),
        (0, peak, peak, disposed)
    );
    attempt.finish_closed().unwrap();
    eprintln!("accounted step exact repetition: caps {work}/{peak}, counts 35/100/1230, zero work remaining, final live 0, {disposed} disposals");

    use ComputeStepAssembly::{Geometry, InstalledEvidence};
    for (limit, storage, control, stop, transfers) in [
        (work - 1, peak, Control::Nominal, Some(InstalledEvidence), 1),
        (work, peak - 1, Control::Nominal, None, 0),
        (work, peak, Control::NestedGeometry, Some(Geometry), 0),
        (
            work,
            peak,
            Control::ReturnActivation,
            Some(InstalledEvidence),
            1,
        ),
    ] {
        let attempt = request.begin_attempt(limit, storage).unwrap();
        let mut observed = Observation::default();
        let error = run(&attempt, &mut observed, control).unwrap_err();
        assert_eq!((observed.phase, observed.transfers), (stop, transfers));
        assert_eq!(observed.assignment_complete, stop.is_some());
        let denied = attempt.construction_denial();
        if control == Control::ReturnActivation {
            assert_eq!(
                error.kind,
                ErrorKind::Integrity("N1 compute step Return destination activation")
            );
            assert!(denied.is_none());
        } else {
            let detail = denied.expect("one-short construction debit");
            if limit < work {
                assert_eq!(error.kind, ErrorKind::ConfiguredLimit("N1 attempt work"));
                assert_eq!(
                    (detail.resource, detail.requested, detail.available),
                    ("work", 40, 39)
                );
            } else {
                assert_eq!(error.kind, ErrorKind::ConfiguredLimit("N1 attempt storage"));
                assert_eq!(detail.resource, "storage");
                if control == Control::NestedGeometry {
                    assert_eq!(
                        detail.requested,
                        2 * std::mem::size_of::<ReserveComponent>()
                    );
                }
            }
            assert_eq!(detail.requested, detail.available + 1);
        }
        let (live, partial_peak, available, released) = request.attempt_storage_snapshot();
        assert_eq!((live, available), (0, storage));
        assert!(released > 0 && partial_peak > 0);
        if control == Control::NestedGeometry {
            assert!(released > 2_589);
        }
        let remaining = attempt.remaining();
        eprintln!("accounted step rejection: caps {limit}/{storage}, control {control:?}, phase {:?}, {error:?}, denied {denied:?}, remaining {remaining:?}, peak {partial_peak}, disposals {released}, final live {live}", observed.phase);
        let mut retry = Observation::default();
        assert_eq!(
            run(&attempt, &mut retry, Control::Nominal),
            Err(error.clone())
        );
        assert_eq!(
            (retry.phase, retry.callbacks, retry.transfers),
            (None, 0, 0)
        );
        assert_eq!(attempt.remaining(), remaining);
        assert_eq!(attempt.construction_denial(), denied);
        assert_eq!(
            request.attempt_storage_snapshot(),
            (0, partial_peak, storage, released)
        );
        assert_eq!(attempt.finish_closed(), Err(error));
    }
}

#[test]
fn compute_construction_exit_shares_limits_and_destroys_partial_owners() {
    use super::{
        admit::admit_accounted,
        fixture::{Fixture, Request},
    };

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Control {
        Nominal,
        NestedGeometry,
        DeliveryHalf,
    }

    #[derive(Default)]
    struct Observation {
        phase: Option<ComputeExitAssembly>,
        callbacks: usize,
        step_complete: bool,
        deliveries: usize,
    }

    const WORK: usize = 5_000_000;
    const STORAGE: usize = 20_000_000;
    let request = Request::new(
        Fixture::prepare(Fixture::frozen_bytes()).unwrap(),
        FunctionId(2),
    )
    .unwrap();
    let run =
        |attempt: &super::fixture::Attempt<'_>, observed: &mut Observation, control: Control| {
            let admitted = admit_accounted(attempt)?;
            lower_accounted_with_compute_facts(
                &admitted,
                ComputeEnd::RootReturn,
                Some(ComputeFactsEnd::Exit),
                |view| {
                    observed.callbacks += 1;
                    match view {
                        CandidateFault::ComputeStepAssembly(ComputeStepAssembly::Complete) => {
                            observed.step_complete = true;
                        }
                        CandidateFault::ComputeExitAssembly(stage) => {
                            assert!(observed.step_complete);
                            observed.phase = Some(stage);
                        }
                        CandidateFault::ComputeExitGeometryStorage(constrain) => {
                            *constrain = control == Control::NestedGeometry;
                        }
                        CandidateFault::ComputeExitDeliveryHalf(half) => {
                            observed.deliveries += 1;
                            // Keep the original delivery slot. Read its wrong field.
                            assert_eq!(*half, 1);
                            if control == Control::DeliveryHalf {
                                *half = 0;
                            }
                        }
                        _ => {}
                    }
                },
            )
        };

    let attempt = request.begin_attempt(WORK, STORAGE).unwrap();
    let mut observed = Observation::default();
    run(&attempt, &mut observed, Control::Nominal).unwrap();
    assert_eq!(observed.phase, Some(ComputeExitAssembly::Complete));
    assert_eq!(observed.deliveries, 1);
    let work = WORK - attempt.remaining().0;
    let (live, peak, available, disposed) = request.attempt_storage_snapshot();
    assert_eq!((live, available), (0, STORAGE));
    attempt.finish_closed().unwrap();
    eprintln!("accounted exit prefix: {work} work, {peak} peak bytes, {disposed} disposals, final live {live}; 37 facts, 106 suffixes, 1233 geometry rows");

    let attempt = request.begin_attempt(work, peak).unwrap();
    let mut repeated = Observation::default();
    run(&attempt, &mut repeated, Control::Nominal).unwrap();
    assert_eq!(repeated.phase, observed.phase);
    assert_eq!(repeated.deliveries, 1);
    assert_eq!(repeated.callbacks, observed.callbacks);
    assert_eq!(attempt.remaining(), (0, peak, 1));
    assert_eq!(
        request.attempt_storage_snapshot(),
        (0, peak, peak, disposed)
    );
    attempt.finish_closed().unwrap();
    eprintln!("accounted exit exact repetition: caps {work}/{peak}, counts 37/106/1233, zero work remaining, final live 0, {disposed} disposals");

    use ComputeExitAssembly::{Geometry, InstalledEvidence};
    for (limit, storage, control, stop, deliveries) in [
        (work - 1, peak, Control::Nominal, Some(InstalledEvidence), 1),
        (work, peak - 1, Control::Nominal, None, 0),
        (work, peak, Control::NestedGeometry, Some(Geometry), 0),
        (
            work,
            peak,
            Control::DeliveryHalf,
            Some(InstalledEvidence),
            1,
        ),
    ] {
        let attempt = request.begin_attempt(limit, storage).unwrap();
        let mut observed = Observation::default();
        let error = run(&attempt, &mut observed, control).unwrap_err();
        assert_eq!((observed.phase, observed.deliveries), (stop, deliveries));
        assert_eq!(observed.step_complete, stop.is_some());
        let denied = attempt.construction_denial();
        if control == Control::DeliveryHalf {
            assert_eq!(
                error.kind,
                ErrorKind::Integrity("N1 compute exit delivery right half")
            );
            assert!(denied.is_none());
        } else {
            let detail = denied.expect("one-short construction debit");
            if limit < work {
                assert_eq!(error.kind, ErrorKind::ConfiguredLimit("N1 attempt work"));
                assert_eq!(
                    (detail.resource, detail.requested, detail.available),
                    ("work", 40, 39)
                );
            } else {
                assert_eq!(error.kind, ErrorKind::ConfiguredLimit("N1 attempt storage"));
                assert_eq!(detail.resource, "storage");
                if control == Control::NestedGeometry {
                    assert_eq!(
                        detail.requested,
                        2 * std::mem::size_of::<ReserveComponent>()
                    );
                }
            }
            assert_eq!(detail.requested, detail.available + 1);
        }
        let (live, partial_peak, available, released) = request.attempt_storage_snapshot();
        assert_eq!((live, available), (0, storage));
        assert!(released > 0 && partial_peak > 0);
        if control == Control::NestedGeometry {
            assert!(released > 3_144);
        }
        let remaining = attempt.remaining();
        eprintln!("accounted exit rejection: caps {limit}/{storage}, control {control:?}, phase {:?}, {error:?}, denied {denied:?}, remaining {remaining:?}, peak {partial_peak}, disposals {released}, final live {live}", observed.phase);
        let mut retry = Observation::default();
        assert_eq!(
            run(&attempt, &mut retry, Control::Nominal),
            Err(error.clone())
        );
        assert_eq!(
            (retry.phase, retry.callbacks, retry.deliveries),
            (None, 0, 0)
        );
        assert_eq!(attempt.remaining(), remaining);
        assert_eq!(attempt.construction_denial(), denied);
        assert_eq!(
            request.attempt_storage_snapshot(),
            (0, partial_peak, storage, released)
        );
        assert_eq!(attempt.finish_closed(), Err(error));
    }
}

#[test]
fn compute_construction_caller_shares_limits_and_destroys_partial_owners() {
    use super::{
        admit::admit_accounted,
        fixture::{Fixture, Request},
    };

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Control {
        Nominal,
        NestedGeometry,
        PriorGeneration,
    }

    #[derive(Default)]
    struct Observation {
        phase: Option<ComputeCallerAssembly>,
        callbacks: usize,
        exit_complete: bool,
        qualifications: usize,
    }

    const WORK: usize = 5_000_000;
    const STORAGE: usize = 20_000_000;
    let request = Request::new(
        Fixture::prepare(Fixture::frozen_bytes()).unwrap(),
        FunctionId(2),
    )
    .unwrap();
    let run =
        |attempt: &super::fixture::Attempt<'_>, observed: &mut Observation, control: Control| {
            let admitted = admit_accounted(attempt)?;
            lower_accounted_with_compute_facts(
                &admitted,
                ComputeEnd::RootReturn,
                Some(ComputeFactsEnd::Caller),
                |view| {
                    observed.callbacks += 1;
                    match view {
                        CandidateFault::ComputeExitAssembly(ComputeExitAssembly::Complete) => {
                            observed.exit_complete = true;
                        }
                        CandidateFault::ComputeCallerAssembly(stage) => {
                            assert!(observed.exit_complete);
                            observed.phase = Some(stage);
                        }
                        CandidateFault::ComputeCallerGeometryStorage(constrain) => {
                            *constrain = control == Control::NestedGeometry;
                        }
                        CandidateFault::ComputeCallerPriorGeneration(prior) => {
                            observed.qualifications += 1;
                            // Keep the original occurrence, signature and values.
                            // Point its reuse to the wrong old LOCAL generation.
                            assert_eq!(*prior, 1);
                            if control == Control::PriorGeneration {
                                *prior = 2;
                            }
                        }
                        _ => {}
                    }
                },
            )
        };

    let attempt = request.begin_attempt(WORK, STORAGE).unwrap();
    let mut observed = Observation::default();
    run(&attempt, &mut observed, Control::Nominal).unwrap();
    assert_eq!(observed.phase, Some(ComputeCallerAssembly::Complete));
    assert_eq!(observed.qualifications, 1);
    let work = WORK - attempt.remaining().0;
    let (live, peak, available, disposed) = request.attempt_storage_snapshot();
    assert_eq!((live, available), (0, STORAGE));
    attempt.finish_closed().unwrap();
    eprintln!("accounted caller prefix: {work} work, {peak} peak bytes, {disposed} disposals, final live {live}; 40 facts, 117 suffixes, 1425 geometry rows");

    eprintln!("accounted caller suffixes: 111 fixed, 6 occurrence-variant; 39 common facts and qualified position 8");

    let attempt = request.begin_attempt(work, peak).unwrap();
    let mut repeated = Observation::default();
    run(&attempt, &mut repeated, Control::Nominal).unwrap();
    assert_eq!(repeated.phase, observed.phase);
    assert_eq!(repeated.qualifications, 1);
    assert_eq!(repeated.callbacks, observed.callbacks);
    assert_eq!(attempt.remaining(), (0, peak, 1));
    assert_eq!(
        request.attempt_storage_snapshot(),
        (0, peak, peak, disposed)
    );
    attempt.finish_closed().unwrap();
    eprintln!("accounted caller exact repetition: caps {work}/{peak}, counts 40/117/1425, zero work remaining, final live 0, {disposed} disposals");

    use ComputeCallerAssembly::{Geometry, InstalledEvidence};
    for (limit, storage, control, stop, qualifications) in [
        (work - 1, peak, Control::Nominal, Some(InstalledEvidence), 1),
        (work, peak - 1, Control::Nominal, None, 0),
        (work, peak, Control::NestedGeometry, Some(Geometry), 0),
        (
            work,
            peak,
            Control::PriorGeneration,
            Some(InstalledEvidence),
            1,
        ),
    ] {
        let attempt = request.begin_attempt(limit, storage).unwrap();
        let mut observed = Observation::default();
        let error = run(&attempt, &mut observed, control).unwrap_err();
        assert_eq!(
            (observed.phase, observed.qualifications),
            (stop, qualifications)
        );
        assert_eq!(observed.exit_complete, stop.is_some());
        let denied = attempt.construction_denial();
        if control == Control::PriorGeneration {
            assert_eq!(
                error.kind,
                ErrorKind::Integrity("N1 compute caller prior generation")
            );
            assert!(denied.is_none());
        } else {
            let detail = denied.expect("one-short construction debit");
            if limit < work {
                assert_eq!(error.kind, ErrorKind::ConfiguredLimit("N1 attempt work"));
                assert_eq!(
                    (detail.resource, detail.requested, detail.available),
                    ("work", 40, 39)
                );
            } else {
                assert_eq!(error.kind, ErrorKind::ConfiguredLimit("N1 attempt storage"));
                assert_eq!(detail.resource, "storage");
                if control == Control::NestedGeometry {
                    assert_eq!(detail.requested, std::mem::size_of::<ReserveComponent>());
                }
            }
            assert_eq!(detail.requested, detail.available + 1);
        }
        let (live, partial_peak, available, released) = request.attempt_storage_snapshot();
        assert_eq!((live, available), (0, storage));
        assert!(released > 0 && partial_peak > 0);
        if control == Control::NestedGeometry {
            assert!(released > 3_231);
        }
        let remaining = attempt.remaining();
        eprintln!("accounted caller rejection: caps {limit}/{storage}, control {control:?}, phase {:?}, {error:?}, denied {denied:?}, remaining {remaining:?}, peak {partial_peak}, disposals {released}, final live {live}", observed.phase);
        let mut retry = Observation::default();
        assert_eq!(
            run(&attempt, &mut retry, Control::Nominal),
            Err(error.clone())
        );
        assert_eq!(
            (retry.phase, retry.callbacks, retry.qualifications),
            (None, 0, 0)
        );
        assert_eq!(attempt.remaining(), remaining);
        assert_eq!(attempt.construction_denial(), denied);
        assert_eq!(
            request.attempt_storage_snapshot(),
            (0, partial_peak, storage, released)
        );
        assert_eq!(attempt.finish_closed(), Err(error));
    }
}

#[test]
fn compute_construction_canonical_schedule_checks_order_and_destroys_rejections() {
    use super::{
        admit::admit_accounted,
        fixture::{Fixture, Request},
    };
    use compute_schedule::QualificationFault;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Control {
        Nominal,
        ReverseInput,
        GeometryOwner,
        SwapOrder,
        Qualification(QualificationFault),
    }

    #[derive(Default)]
    struct Observation {
        caller_complete: bool,
        phase: Option<ComputeScheduleAssembly>,
        publication: Option<(usize, usize, usize)>,
        callbacks: usize,
    }

    const WORK: usize = 5_000_000;
    const STORAGE: usize = 20_000_000;
    let request = Request::new(
        Fixture::prepare(Fixture::frozen_bytes()).unwrap(),
        FunctionId(2),
    )
    .unwrap();
    let run = |attempt: &super::fixture::Attempt<'_>, seen: &mut Observation, control: Control| {
        let admitted = admit_accounted(attempt)?;
        lower_accounted_with_compute_facts(
            &admitted,
            ComputeEnd::RootReturn,
            Some(ComputeFactsEnd::Schedule),
            |view| {
                seen.callbacks += 1;
                match view {
                    CandidateFault::ComputeCallerAssembly(ComputeCallerAssembly::Complete) => {
                        seen.caller_complete = true;
                    }
                    CandidateFault::ComputeScheduleAssembly(phase) => {
                        assert!(seen.caller_complete);
                        seen.phase = Some(phase);
                    }
                    CandidateFault::ComputeScheduleQualification(change) => {
                        if let Control::Qualification(fault) = control {
                            *change = Some(fault);
                        }
                    }
                    CandidateFault::ComputeScheduleReverseInput(reverse) => {
                        *reverse = control == Control::ReverseInput;
                    }
                    CandidateFault::ComputeScheduleGeometryOwner(owner) => {
                        if control == Control::GeometryOwner {
                            assert_eq!(*owner, 0);
                            *owner = 1;
                        }
                    }
                    CandidateFault::ComputeScheduleGeometryOrder(order) => {
                        if control == Control::SwapOrder {
                            order.swap(0, 1);
                        }
                    }
                    CandidateFault::ComputeSchedulePublished(order) => {
                        assert!(seen
                            .publication
                            .replace((order.len(), order[0], order[order.len() - 1]))
                            .is_none());
                    }
                    _ => {}
                }
            },
        )
    };

    let attempt = request.begin_attempt(WORK, STORAGE).unwrap();
    let mut nominal = Observation::default();
    run(&attempt, &mut nominal, Control::Nominal).unwrap();
    assert_eq!(nominal.phase, Some(ComputeScheduleAssembly::Complete));
    let (rows, first, last) = nominal.publication.unwrap();
    assert_eq!((rows, first), (1_425, 0));
    let work = WORK - attempt.remaining().0;
    let (live, peak, available, disposed) = request.attempt_storage_snapshot();
    assert_eq!((live, available), (0, STORAGE));
    attempt.finish_closed().unwrap();
    eprintln!("accounted schedule prefix: {work} work, {peak} peak bytes, {disposed} disposals, final live {live}; 40 positions, 117 suffixes, 1425 geometry rows, 64 qualified visits, 0 encoded bytes");

    let attempt = request.begin_attempt(work, peak).unwrap();
    let mut repeat = Observation::default();
    run(&attempt, &mut repeat, Control::Nominal).unwrap();
    assert_eq!(repeat.phase, nominal.phase);
    assert_eq!(repeat.publication, nominal.publication);
    assert_eq!(repeat.callbacks, nominal.callbacks);
    assert_eq!(attempt.remaining(), (0, peak, 1));
    assert_eq!(
        request.attempt_storage_snapshot(),
        (0, peak, peak, disposed)
    );
    attempt.finish_closed().unwrap();
    eprintln!("accounted schedule exact repetition: caps {work}/{peak}, zero work remaining, final live 0, {disposed} disposals");

    let attempt = request.begin_attempt(WORK, STORAGE).unwrap();
    let mut reversed = Observation::default();
    run(&attempt, &mut reversed, Control::ReverseInput).unwrap();
    assert_eq!(reversed.phase, nominal.phase);
    assert_eq!(
        reversed.publication,
        Some((rows, rows - 1 - first, rows - 1 - last))
    );
    assert_eq!(request.attempt_storage_snapshot().0, 0);
    attempt.finish_closed().unwrap();
    eprintln!("accounted schedule reverse insertion: canonical source endpoints at {first}/{last} or {}/{} after reversal", rows - 1 - first, rows - 1 - last);

    use ComputeScheduleAssembly::{Facts, Geometry, InstalledEvidence};
    use QualificationFault::{
        DualOwnership, DuplicateVariant, OccurrenceLink, OmitVariant, ReuseCutIndex,
    };
    for (cap_work, cap_storage, control, stop) in [
        (work - 1, peak, Control::Nominal, Some(InstalledEvidence)),
        (work, peak - 1, Control::Nominal, None),
        (work, peak, Control::GeometryOwner, Some(Geometry)),
        (work, peak, Control::SwapOrder, Some(InstalledEvidence)),
        (work, peak, Control::Qualification(OmitVariant), Some(Facts)),
        (
            work,
            peak,
            Control::Qualification(DuplicateVariant),
            Some(Facts),
        ),
        (
            work,
            peak,
            Control::Qualification(DualOwnership),
            Some(Facts),
        ),
        (
            work,
            peak,
            Control::Qualification(ReuseCutIndex),
            Some(Facts),
        ),
        (
            work,
            peak,
            Control::Qualification(OccurrenceLink),
            Some(Facts),
        ),
    ] {
        let attempt = request.begin_attempt(cap_work, cap_storage).unwrap();
        let mut seen = Observation::default();
        let first_error = run(&attempt, &mut seen, control).unwrap_err();
        assert_eq!((seen.phase, seen.publication), (stop, None));
        assert_eq!(seen.caller_complete, stop.is_some());
        let denied = attempt.construction_denial();
        if control == Control::Nominal {
            let denied = denied.unwrap();
            if cap_work < work {
                assert_eq!(
                    first_error.kind,
                    ErrorKind::ConfiguredLimit("N1 attempt work")
                );
                assert_eq!(
                    (denied.resource, denied.requested, denied.available),
                    ("work", 40, 39)
                );
            } else {
                assert_eq!(
                    first_error.kind,
                    ErrorKind::ConfiguredLimit("N1 attempt storage")
                );
                assert_eq!(
                    (denied.resource, denied.requested, denied.available),
                    ("storage", 6_720, 6_719)
                );
            }
        } else {
            let detail = match control {
                Control::GeometryOwner | Control::SwapOrder => {
                    "N1 compute canonical geometry order"
                }
                Control::Qualification(OccurrenceLink) => {
                    "N1 compute recurrent next Let, step Call and field argument"
                }
                Control::Qualification(_) => "N1 compute canonical fact/suffix schedule",
                _ => unreachable!(),
            };
            assert_eq!(first_error.kind, ErrorKind::Integrity(detail));
            assert_eq!(denied, None);
        }
        let (live, rejected_peak, available, released) = request.attempt_storage_snapshot();
        assert_eq!((live, available), (0, cap_storage));
        assert!(released > 0);
        let remaining = attempt.remaining();
        eprintln!("accounted schedule rejection: caps {cap_work}/{cap_storage}, control {control:?}, phase {:?}, {first_error:?}, denied {denied:?}, remaining {remaining:?}, peak {rejected_peak}, disposals {released}, final live {live}", seen.phase);
        let mut retry = Observation::default();
        assert_eq!(
            run(&attempt, &mut retry, Control::Nominal),
            Err(first_error.clone())
        );
        assert_eq!(
            (retry.phase, retry.callbacks, retry.publication),
            (None, 0, None)
        );
        assert_eq!(attempt.remaining(), remaining);
        assert_eq!(attempt.construction_denial(), denied);
        assert_eq!(
            request.attempt_storage_snapshot(),
            (0, rejected_peak, cap_storage, released)
        );
        assert_eq!(attempt.finish_closed(), Err(first_error));
    }
}

#[test]
fn compute_construction_canonical_encoding_borrows_only_complete_checked_bytes() {
    use super::{
        admit::admit_accounted,
        compute_candidate_binding::{EncodingProbe, EncodingStage},
        fixture::{Fixture, Request},
    };
    use std::fmt::{Display, Formatter};

    struct Hex<'a>(&'a [u8]);
    impl Display for Hex<'_> {
        fn fmt(&self, writer: &mut Formatter<'_>) -> std::fmt::Result {
            for byte in self.0 {
                write!(writer, "{byte:02x}")?;
            }
            Ok(())
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Control {
        Nominal,
        ReverseInput,
        SwapOrder,
        WrongReuseCut,
        NestedStorage,
        LateStorage,
        ShortLength,
    }

    #[derive(Debug, PartialEq, Eq)]
    struct EncodingWitness {
        lengths: [usize; 4],
        digests: [[u8; 32]; 4],
        record_length: usize,
        digest: [u8; 32],
        offsets: [usize; 7],
    }

    #[derive(Default)]
    struct Observation {
        schedule: Option<ComputeScheduleAssembly>,
        stage: Option<EncodingStage>,
        publication: Option<EncodingWitness>,
        callbacks: usize,
    }

    const WORK: usize = 5_000_000;
    const STORAGE: usize = 20_000_000;
    let request = Request::new(
        Fixture::prepare(Fixture::frozen_bytes()).unwrap(),
        FunctionId(2),
    )
    .unwrap();
    let run = |attempt: &super::fixture::Attempt<'_>, seen: &mut Observation, control, capture| {
        let admitted = admit_accounted(attempt)?;
        lower_accounted_with_compute_facts(
            &admitted,
            ComputeEnd::RootReturn,
            Some(ComputeFactsEnd::Encoding),
            |view| {
                seen.callbacks += 1;
                match view {
                    CandidateFault::ComputeScheduleAssembly(phase) => seen.schedule = Some(phase),
                    CandidateFault::ComputeScheduleReverseInput(reverse) => {
                        *reverse = control == Control::ReverseInput;
                    }
                    CandidateFault::ComputeScheduleGeometryOrder(order) => {
                        if control == Control::SwapOrder {
                            order.swap(0, 1);
                        }
                    }
                    CandidateFault::ComputeScheduleQualification(change) => {
                        if control == Control::WrongReuseCut {
                            *change = Some(compute_schedule::QualificationFault::ReuseCutIndex);
                        }
                    }
                    CandidateFault::ComputeEncoding(probe) => {
                        assert_eq!(seen.schedule, Some(ComputeScheduleAssembly::Complete));
                        match probe {
                            EncodingProbe::Stage(stage) => seen.stage = Some(stage),
                            EncodingProbe::ConstrainFacts(denial) => {
                                *denial = control == Control::NestedStorage;
                            }
                            EncodingProbe::ConstrainRecord(denial) => {
                                *denial = control == Control::LateStorage;
                            }
                            EncodingProbe::DeclaredRecordLength(length) => {
                                if control == Control::ShortLength {
                                    *length -= 1;
                                }
                            }
                            EncodingProbe::Published(output) => {
                                let offsets = output.offsets;
                                let [approval, facts, geometry, suffixes] = output.sections;
                                let witness = EncodingWitness {
                                    lengths: [
                                        approval.len(),
                                        facts.len(),
                                        geometry.len(),
                                        suffixes.len(),
                                    ],
                                    digests: *output.digests,
                                    record_length: output.record.len(),
                                    digest: output.digest,
                                    offsets: [
                                        offsets.operations,
                                        offsets.qualified_operation,
                                        offsets.first_template,
                                        offsets.reuse_template,
                                        offsets.after_qualified,
                                        offsets.binding,
                                        offsets.qualified_suffixes,
                                    ],
                                };
                                if capture {
                                    for (index, section) in
                                        ["approval", "facts", "geometry", "suffixes"]
                                            .into_iter()
                                            .enumerate()
                                    {
                                        eprintln!(
                                            "CP2_SECTION {section} {} {}",
                                            witness.lengths[index],
                                            Hex(&witness.digests[index])
                                        );
                                        eprintln!(
                                            "CP2_SECTION_HEX {section} {}",
                                            Hex(output.sections[index])
                                        );
                                    }
                                    eprintln!("CP2_OUTPUT_SHA256 {}", Hex(&output.digest));
                                    eprintln!("CP2_CANONICAL_RECORD_HEX {}", Hex(output.record));
                                    eprintln!("CP2_QUALIFIED_OFFSETS {:?}", witness.offsets);
                                    eprintln!(
                                        "CP2_QUALIFIED_FIRST_FACTS_HEX {}",
                                        Hex(&facts[offsets.first_template..offsets.reuse_template])
                                    );
                                    eprintln!(
                                        "CP2_QUALIFIED_REUSED_FACTS_HEX {}",
                                        Hex(&facts[offsets.reuse_template..offsets.after_qualified])
                                    );
                                    eprintln!(
                                        "CP2_QUALIFIED_VISITS_HEX {}",
                                        Hex(&facts[offsets.binding..])
                                    );
                                    eprintln!(
                                        "CP2_QUALIFIED_SUFFIX_HEX {}",
                                        Hex(&suffixes[offsets.qualified_suffixes..])
                                    );
                                }
                                assert!(seen.publication.replace(witness).is_none());
                            }
                        }
                    }
                    _ => {}
                }
            },
        )
    };

    let attempt = request.begin_attempt(WORK, STORAGE).unwrap();
    let mut nominal = Observation::default();
    run(&attempt, &mut nominal, Control::Nominal, true).unwrap();
    assert_eq!(nominal.stage, Some(EncodingStage::Publication));
    let witness = nominal.publication.as_ref().unwrap();
    assert_eq!(witness.record_length, 172);
    assert!(witness
        .lengths
        .iter()
        .all(|&size| size > 0 && size <= 65_536));
    let encoded = witness.lengths.into_iter().sum::<usize>() + witness.record_length;
    let work = WORK - attempt.remaining().0;
    let (live, peak, available, disposed) = request.attempt_storage_snapshot();
    assert_eq!((live, available), (0, STORAGE));
    attempt.finish_closed().unwrap();
    eprintln!("accounted encoding prefix: {work} work, {peak} peak bytes, {disposed} disposals, final live {live}; 40 positions, 117 suffixes, 1425 geometry rows, 64 qualified visits, {encoded} encoded bytes");

    let attempt = request.begin_attempt(work, peak).unwrap();
    let mut repeat = Observation::default();
    run(&attempt, &mut repeat, Control::Nominal, false).unwrap();
    assert_eq!(repeat.publication, nominal.publication);
    assert_eq!(repeat.callbacks, nominal.callbacks);
    assert_eq!(attempt.remaining(), (0, peak, 1));
    assert_eq!(
        request.attempt_storage_snapshot(),
        (0, peak, peak, disposed)
    );
    attempt.finish_closed().unwrap();
    eprintln!("accounted encoding exact repetition: caps {work}/{peak}, same component widths, offsets and SHA-256s, zero work remaining, final live 0, {disposed} disposals");

    let attempt = request.begin_attempt(WORK, STORAGE).unwrap();
    let mut reversed = Observation::default();
    run(&attempt, &mut reversed, Control::ReverseInput, false).unwrap();
    assert_eq!(reversed.publication, nominal.publication);
    assert_eq!(request.attempt_storage_snapshot().0, 0);
    attempt.finish_closed().unwrap();
    eprintln!("accounted encoding reverse insertion: same component widths, offsets and SHA-256s");

    for (cap_work, cap_storage, control, stage) in [
        (
            work - 1,
            peak,
            Control::Nominal,
            Some(EncodingStage::Publication),
        ),
        (work, peak - 1, Control::Nominal, None),
        (
            work,
            peak,
            Control::NestedStorage,
            Some(EncodingStage::Facts),
        ),
        (
            work,
            peak,
            Control::LateStorage,
            Some(EncodingStage::Record),
        ),
        (
            work,
            peak,
            Control::ShortLength,
            Some(EncodingStage::Publication),
        ),
        (work, peak, Control::SwapOrder, None),
        (work, peak, Control::WrongReuseCut, None),
    ] {
        let attempt = request.begin_attempt(cap_work, cap_storage).unwrap();
        let mut seen = Observation::default();
        let first_error = run(&attempt, &mut seen, control, false).unwrap_err();
        assert_eq!((seen.stage, seen.publication), (stage, None));
        let denied = attempt.construction_denial();
        match control {
            Control::Nominal if cap_work < work => {
                assert_eq!(
                    first_error.kind,
                    ErrorKind::ConfiguredLimit("N1 attempt work")
                );
                let denied = denied.unwrap();
                assert_eq!(denied.resource, "work");
                assert_eq!(denied.requested, denied.available + 1);
            }
            Control::Nominal | Control::NestedStorage | Control::LateStorage => {
                assert_eq!(
                    first_error.kind,
                    ErrorKind::ConfiguredLimit("N1 attempt storage")
                );
                let denied = denied.unwrap();
                assert_eq!(denied.resource, "storage");
                assert_eq!(denied.requested, denied.available + 1);
                match control {
                    Control::NestedStorage => assert_eq!(denied.requested, witness.lengths[1]),
                    Control::LateStorage => assert_eq!(denied.requested, witness.record_length),
                    Control::Nominal => assert!(seen.schedule.is_none()),
                    _ => unreachable!(),
                }
            }
            _ => {
                let detail = match control {
                    Control::ShortLength => "N1 compute candidate encoding boundary",
                    Control::SwapOrder => "N1 compute canonical geometry order",
                    Control::WrongReuseCut => "N1 compute canonical fact/suffix schedule",
                    _ => unreachable!(),
                };
                assert_eq!(first_error.kind, ErrorKind::Integrity(detail));
                assert_eq!(denied, None);
            }
        }
        let (live, rejected_peak, available, released) = request.attempt_storage_snapshot();
        assert_eq!((live, available), (0, cap_storage));
        assert!(released > 0);
        let remaining = attempt.remaining();
        eprintln!("accounted encoding rejection: caps {cap_work}/{cap_storage}, control {control:?}, schedule {:?}, stage {:?}, {first_error:?}, denied {denied:?}, remaining {remaining:?}, peak {rejected_peak}, disposals {released}, final live {live}", seen.schedule, seen.stage);
        let mut retry = Observation::default();
        assert_eq!(
            run(&attempt, &mut retry, Control::Nominal, false),
            Err(first_error.clone())
        );
        assert_eq!(
            (
                retry.schedule,
                retry.stage,
                retry.callbacks,
                retry.publication
            ),
            (None, None, 0, None)
        );
        assert_eq!(attempt.remaining(), remaining);
        assert_eq!(attempt.construction_denial(), denied);
        assert_eq!(
            request.attempt_storage_snapshot(),
            (0, rejected_peak, cap_storage, released)
        );
        assert_eq!(attempt.finish_closed(), Err(first_error));
    }
}

#[cfg(test)]
include!("joined_characterization_test.rs");
#[cfg(test)]
include!("dictionary_plan_route_test.rs");
#[cfg(test)]
include!("dictionary_plan_p2_test.rs");

#[test]
fn compute_construction_live_join_accounts_and_closes() {
    use super::{
        admit::admit_accounted,
        compute_candidate_binding::EncodingProbe,
        compute_joined_evidence::{Control, JoinedBindings},
        fixture::{Fixture, Request},
    };

    #[derive(Default)]
    struct Observation {
        callbacks: usize,
        reached_join: bool,
        joined: Option<JoinedBindings>,
        encoding_published: bool,
    }

    const WORK: usize = 5_000_000;
    const STORAGE: usize = 20_000_000;
    const OBSERVED_PEAK: usize = 4_996_688;
    let request = Request::new(
        Fixture::prepare(Fixture::frozen_bytes()).unwrap(),
        FunctionId(2),
    )
    .unwrap();
    let run = |attempt: &super::fixture::Attempt<'_>, seen: &mut Observation, injected| {
        let admitted = admit_accounted(attempt)?;
        lower_accounted_with_compute_facts(
            &admitted,
            ComputeEnd::RootReturn,
            Some(ComputeFactsEnd::Joined),
            |view| {
                seen.callbacks += 1;
                match view {
                    CandidateFault::ComputeJoinControl(control) => {
                        seen.reached_join = true;
                        *control = injected;
                    }
                    CandidateFault::ComputeJoinChecked(joined) => {
                        assert!(seen.reached_join);
                        seen.joined = Some(JoinedBindings {
                            timeline: joined.timeline,
                            candidate: joined.candidate,
                        });
                    }
                    CandidateFault::ComputeEncoding(EncodingProbe::Published(_)) => {
                        assert!(seen.joined.is_some());
                        seen.encoding_published = true;
                    }
                    _ => {}
                }
            },
        )
    };

    let work_denial = ErrorKind::ConfiguredLimit("N1 attempt work");
    let storage_denial = ErrorKind::ConfiguredLimit("N1 attempt storage");
    let mut original_failure = None;
    for (label, control, work, storage, expected, reached_join) in [
        (
            "configured",
            Control::None,
            WORK,
            STORAGE,
            work_denial.clone(),
            true,
        ),
        (
            "repeat-at-observed-peak",
            Control::None,
            WORK,
            OBSERVED_PEAK,
            work_denial.clone(),
            true,
        ),
        (
            "one-work-below-configured-cap",
            Control::None,
            WORK - 1,
            OBSERVED_PEAK,
            work_denial,
            true,
        ),
        (
            "one-byte-below-observed-peak",
            Control::None,
            WORK,
            OBSERVED_PEAK - 1,
            storage_denial.clone(),
            false,
        ),
        (
            "nested-replay-allocation",
            Control::DenyReplayAllocation,
            WORK,
            OBSERVED_PEAK,
            storage_denial,
            true,
        ),
        (
            "slot-interleaving",
            Control::ShiftAcrossBoundary,
            WORK,
            OBSERVED_PEAK,
            ErrorKind::Integrity("N1 compute joined slot phase"),
            true,
        ),
        (
            "vacancy-payload",
            Control::NonzeroVacancy,
            WORK,
            OBSERVED_PEAK,
            ErrorKind::Integrity("N1 compute joined slot payload and generation"),
            true,
        ),
    ] {
        let attempt = request.begin_attempt(work, storage).unwrap();
        let mut observation = Observation::default();
        let error = run(&attempt, &mut observation, control).unwrap_err();
        assert_eq!(error.kind, expected, "{label}");
        assert_eq!(observation.reached_join, reached_join, "{label}");
        assert!(observation.joined.is_none() && !observation.encoding_published);

        let balances = attempt.remaining();
        let denial = attempt.construction_denial();
        let (live, measured_peak, available, disposals) = request.attempt_storage_snapshot();
        assert_eq!((live, available), (0, storage));
        assert!(disposals > 0);
        match expected {
            ErrorKind::ConfiguredLimit(_) => {
                let denied = denial.unwrap();
                assert!(denied.requested > denied.available);
                if control == Control::DenyReplayAllocation {
                    assert_eq!(
                        (denied.resource, denied.requested - denied.available),
                        ("storage", 1)
                    );
                }
            }
            _ => assert!(denial.is_none()),
        }
        if label == "configured" {
            let denied = denial.unwrap();
            assert_eq!(
                (denied.resource, denied.requested, denied.available),
                ("work", 1, 0)
            );
            assert!(denied.site.file().ends_with("compute_join_transcript.rs"));
            assert_eq!(balances.0, 0);
            assert_eq!(measured_peak, OBSERVED_PEAK);
            original_failure = Some((error.clone(), denial, disposals));
        }
        if label == "repeat-at-observed-peak" {
            assert_eq!(Some((error.clone(), denial, disposals)), original_failure);
            assert_eq!(measured_peak, OBSERVED_PEAK);
        }
        eprintln!("same-owner joined {label}: caps {work}/{storage}, used {}, peak {measured_peak}, disposals {disposals}, final live {live}, balances {balances:?}, error {error:?}, denial {denial:?}, reached join {reached_join}, published false", work - balances.0);

        let mut retry = Observation::default();
        assert_eq!(run(&attempt, &mut retry, Control::None), Err(error.clone()));
        assert_eq!(retry.callbacks, 0);
        assert_eq!(attempt.remaining(), balances);
        assert_eq!(attempt.construction_denial(), denial);
        assert_eq!(
            request.attempt_storage_snapshot(),
            (0, measured_peak, storage, disposals)
        );
        assert_eq!(attempt.finish_closed(), Err(error));
    }
}

#[test]
fn compute_loop_ordinary_configured_stops_preserve_source_custody() {
    use super::{
        admit::admit_accounted,
        fixture::{Fixture, Request},
        interpreter_ordered_cuts,
    };
    let request = Request::new(
        Fixture::prepare(Fixture::frozen_bytes()).unwrap(),
        FunctionId(2),
    )
    .unwrap();
    let attempt = request.begin_attempt(5_000_000, 20_000_000).unwrap();
    {
        let admitted = admit_accounted(&attempt).unwrap();
        let mut checked = None;
        lower_accounted_with(&admitted, |view| {
            if let CandidateFault::CheckedComputeCuts(rows) = view {
                checked = Some(interpreter_ordered_cuts::check_compute_loop_stops(
                    &admitted, rows,
                ));
            }
        })
        .unwrap();
        checked.expect("checked compute cut ledger").unwrap();
    }
    attempt.finish_closed().unwrap();
}

#[test]
fn compute_all_path_frontier_reconciles_configured_ordinary_stops() {
    use super::{
        admit::admit_accounted,
        fixture::{Fixture, Request},
        interpreter_ordered_cuts,
    };
    let request = Request::new(
        Fixture::prepare(Fixture::frozen_bytes()).unwrap(),
        FunctionId(2),
    )
    .unwrap();
    let attempt = request.begin_attempt(9_000_000, 20_000_000).unwrap();
    {
        let admitted = admit_accounted(&attempt).unwrap();
        let mut checked = None;
        lower_accounted_with(&admitted, |view| {
            if let CandidateFault::CheckedComputeCuts(rows) = view {
                checked = Some(interpreter_ordered_cuts::check_compute_frontier_stops(
                    &admitted, rows,
                ));
            }
        })
        .unwrap();
        checked.expect("checked compute cut ledger").unwrap();
    }
    attempt.finish_closed().unwrap();
}

pub(super) fn check_frozen_nominal_paths() -> Result<(), ExecutionError> {
    accounted_core_tests::check_frozen_nominal_paths()
}

pub(super) fn check_trap_interpreter(controls: bool) -> Result<(), ExecutionError> {
    check_interpreter_cuts(FunctionId(3), controls)
}

fn check_interpreter_cuts(root: FunctionId, controls: bool) -> Result<(), ExecutionError> {
    use super::{
        admit::admit_accounted,
        fixture::{Fixture, Request},
        interpreter_ordered_cuts,
    };
    let request = Request::new(Fixture::prepare(Fixture::frozen_bytes())?, root)?;
    // The independent lifetime projections and overlap reconstruction add
    // work for each complete compute capture. The diagnostic request still
    // meters each step and leaves the execution limits and storage unchanged.
    let work = if root == FunctionId(2) {
        5_000_000
    } else {
        4_000_000
    };
    let attempt = request.begin_attempt(work, 20_000_000)?;
    let result = {
        let admitted = admit_accounted(&attempt)?;
        let mut checked = None;
        lower_accounted_with(&admitted, |view| {
            let result = match view {
                CandidateFault::CheckedComputeCuts(rows) => (|| {
                    let original = admitted.contract();
                    let candidate = lower(request.fixture(), original)?;
                    super::compute_state_lifetime::check_checked_cuts(&candidate, original, rows)?;
                    super::compute_loop_geometry_evidence::check_checked_cuts(
                        &candidate, original, rows, controls,
                    )?;
                    let scoped = super::test_gate::checked_compute_plan(candidate, original)?;
                    super::compute_loop_geometry_evidence::check_template_cuts(&scoped, rows)?;
                    interpreter_ordered_cuts::check_with_controls(&admitted, rows, controls)?;
                    super::compute_limit_frontier::check(&scoped, original, rows, controls)?;
                    super::compute_work_evidence::check(
                        &scoped,
                        original,
                        rows,
                        |operation, occurrence| scoped.operation_facts_at(operation, occurrence),
                        |visit| super::compute_work_evidence::check_limit_suffix(&scoped, visit),
                    )?;
                    #[cfg(test)]
                    if controls {
                        super::compute_work_evidence::controls(&scoped, original, rows)?;
                    }
                    super::compute_loop_colors::check_source_row_history(&scoped, original)?;
                    let (nominal, envelope, slack) =
                        super::compute_event_fit::check(&scoped, rows)?;
                    let association = super::compute_candidate_binding::digest(&scoped, original)?;
                    #[cfg(test)]
                    eprintln!("compute pre-emission candidate fit: {nominal} nominal events, EV2 envelope {envelope}, slack {slack}, diagnostic binding {association:02x?}");
                    Ok(())
                })(),
                CandidateFault::CheckedTrapCuts(ledger) => {
                    interpreter_ordered_cuts::check_trap(&admitted, ledger, controls)
                }
                _ => return,
            };
            checked = Some(result);
        })?;
        checked.ok_or_else(|| ExecutionError::integrity("N1 missing checked cut ledger"))?
    };
    result.map_err(|error| attempt.fail(error))?;
    attempt.finish_closed()
}

// The private fault hook changes only a still-owned diagnostic candidate.
// Normal construction passes a no-op. It neither returns the candidate nor
// grants a test driver plan, replay, or native authority.
fn lower_accounted_with(
    admitted: &super::admit::AdmittedAttempt<'_, '_>,
    fault: impl FnMut(CandidateFault<'_>),
) -> Result<(), ExecutionError> {
    lower_accounted_to(admitted, ComputeEnd::RootReturn, fault)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ComputeEnd {
    RootReturn,
    ThirdBackedge,
    ReviewCompletion,
}

#[cfg(test)]
fn lower_accounted_through_third(
    admitted: &super::admit::AdmittedAttempt<'_, '_>,
    fault: impl FnMut(CandidateFault<'_>),
) -> Result<(), ExecutionError> {
    lower_accounted_compute_to(admitted, ComputeEnd::ThirdBackedge, fault)
}

#[cfg(test)]
fn lower_accounted_compute_completion(
    admitted: &super::admit::AdmittedAttempt<'_, '_>,
    fault: impl FnMut(CandidateFault<'_>),
) -> Result<(), ExecutionError> {
    lower_accounted_compute_to(admitted, ComputeEnd::ReviewCompletion, fault)
}

#[cfg(test)]
fn lower_accounted_compute_to(
    admitted: &super::admit::AdmittedAttempt<'_, '_>,
    end: ComputeEnd,
    fault: impl FnMut(CandidateFault<'_>),
) -> Result<(), ExecutionError> {
    if admitted.attempt().root() != FunctionId(2) {
        return Err(admitted
            .attempt()
            .fail(ExecutionError::integrity("N1 foreign bounded compute root")));
    }
    lower_accounted_to(admitted, end, fault)
}

fn lower_accounted_to(
    admitted: &super::admit::AdmittedAttempt<'_, '_>,
    compute_end: ComputeEnd,
    fault: impl FnMut(CandidateFault<'_>),
) -> Result<(), ExecutionError> {
    lower_accounted_with_compute_control_facts(admitted, compute_end, false, fault)
}

fn lower_accounted_with_compute_control_facts(
    admitted: &super::admit::AdmittedAttempt<'_, '_>,
    compute_end: ComputeEnd,
    check_compute_control_facts: bool,
    fault: impl FnMut(CandidateFault<'_>),
) -> Result<(), ExecutionError> {
    let endpoint = check_compute_control_facts.then_some(ComputeFactsEnd::Control);
    lower_accounted_with_compute_facts(admitted, compute_end, endpoint, fault)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ComputeFactsEnd {
    Control,
    Seed,
    Branch,
    Assignment,
    Step,
    Exit,
    Caller,
    Schedule,
    Encoding,
    Joined,
    Dictionary,
    DictionaryValidated,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ComputeSeedAssembly {
    Control,
    Source,
    Geometry,
    InitialLet,
    SeedFacts,
    Suffixes,
    InstalledEvidence,
    Complete,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ComputeLoopAssembly {
    Source,
    Geometry,
    Facts,
    Install,
    InstalledEvidence,
    Complete,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ComputeAssignmentAssembly {
    Source,
    Geometry,
    Facts,
    Install,
    InstalledEvidence,
    Complete,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ComputeStepAssembly {
    Geometry,
    Facts,
    Install,
    InstalledEvidence,
    Complete,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ComputeExitAssembly {
    Geometry,
    Facts,
    Install,
    InstalledEvidence,
    Complete,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ComputeCallerAssembly {
    Geometry,
    Facts,
    Install,
    InstalledEvidence,
    Complete,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ComputeScheduleAssembly {
    Facts,
    Geometry,
    InstalledEvidence,
    Complete,
}

fn lower_accounted_with_compute_facts(
    admitted: &super::admit::AdmittedAttempt<'_, '_>,
    compute_end: ComputeEnd,
    facts_end: Option<ComputeFactsEnd>,
    fault: impl FnMut(CandidateFault<'_>),
) -> Result<(), ExecutionError> {
    lower_accounted_selected(admitted, compute_end, facts_end, None, fault)
}

type TrapPlanCheck<'callback> = dyn FnMut(
        &NativePlanV1<'_>,
        &super::accounted_trap_cut_ledger::TrapCutLedger,
    ) -> Result<(), ExecutionError>
    + 'callback;

enum TrapLowering<'scope, 'fixture, 'admission, 'attempt> {
    Characterize(&'scope mut TrapPlanCheck<'scope>),
    Custody(&'scope mut super::trap_plan::TrapCustody<'admission, 'fixture, 'attempt>),
}

/// Enter only the root-3 representation route. The candidate remains inside
/// the existing accounted lowering scope. Neither readiness gate calls this.
pub(super) fn lower_accounted_trap_plan(
    admitted: &super::admit::AdmittedAttempt<'_, '_>,
    check: &mut TrapPlanCheck<'_>,
) -> Result<(), ExecutionError> {
    if admitted.attempt().root() != FunctionId(3) {
        return Err(admitted
            .attempt()
            .fail(ExecutionError::integrity("N1 trap plan selected root")));
    }
    lower_accounted_selected(
        admitted,
        ComputeEnd::RootReturn,
        None,
        Some(TrapLowering::Characterize(check)),
        |_| {},
    )
}

/// The T2 continuation receives the same local owned plan as the T1 observer.
/// Its only output is written into the private, lexical test receipt.
pub(super) fn lower_accounted_trap_custody<'fixture, 'attempt>(
    admitted: &super::admit::AdmittedAttempt<'fixture, 'attempt>,
    custody: &mut super::trap_plan::TrapCustody<'_, 'fixture, 'attempt>,
) -> Result<(), ExecutionError> {
    if admitted.attempt().root() != FunctionId(3) {
        return Err(admitted
            .attempt()
            .fail(ExecutionError::integrity("N1 trap custody selected root")));
    }
    lower_accounted_selected(
        admitted,
        ComputeEnd::RootReturn,
        None,
        Some(TrapLowering::Custody(custody)),
        |_| {},
    )
}

fn lower_accounted_selected<'fixture, 'attempt>(
    admitted: &super::admit::AdmittedAttempt<'fixture, 'attempt>,
    compute_end: ComputeEnd,
    facts_end: Option<ComputeFactsEnd>,
    trap_plan: Option<TrapLowering<'_, 'fixture, '_, 'attempt>>,
    mut fault: impl FnMut(CandidateFault<'_>),
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    let contract = admitted.contract();
    let executable = attempt.fixture().executable();
    if !std::ptr::eq(executable, contract.executable) || contract.entry() != attempt.root() {
        return Err(ExecutionError::integrity("N1 accounted plan association"));
    }
    if facts_end.is_some()
        && (attempt.root() != FunctionId(2) || compute_end != ComputeEnd::RootReturn)
    {
        return Err(attempt.fail(ExecutionError::integrity(
            "N1 foreign compute control facts route",
        )));
    }
    // SAFETY: this closure returns only unit. Its functions, operations, edges,
    // and nested Vec/Box owners are local; normal return drops them explicitly,
    // and every `?` exit drops initialized locals before the closure returns.
    // No owner or borrowed view of an allocation escapes to the caller.
    unsafe {
        attempt.with_temporary_scope(|local_cleanup| {
            attempt.work(1)?;
            let count = contract
                .functions()
                .len()
                .checked_add(contract.sites().len())
                .ok_or_else(|| {
                    attempt.fail(ExecutionError::integrity("N1 accounted operation overflow"))
                })?;
            if count > 64 || contract.functions().len() > 64 {
                return Err(attempt.fail(ExecutionError::integrity("N1 accounted operation bound")));
            }
            let mut functions = Vec::new();
            local_cleanup.reserve_allocation(1)?;
            attempt.reserve_vec(&mut functions, contract.functions().len(), local_cleanup)?;
            let mut operations = Vec::new();
            local_cleanup.reserve_allocation(1)?;
            attempt.reserve_vec(&mut operations, count, local_cleanup)?;
            for &id in contract.functions() {
                attempt.work(1)?;
                let f = function_accounted(attempt, executable, id)?;
                if f.blocks().len() > 64 {
                    return Err(attempt.fail(ExecutionError::integrity("N1 accounted block bound")));
                }
                let mut blocks = Vec::new();
                local_cleanup.reserve_allocation(1)?;
                attempt.reserve_vec(&mut blocks, f.blocks().len(), local_cleanup)?;
                local_cleanup.reserve_allocation(1)?; // one owned operation element to destroy
                operations.push(PlanOperation {
                    function: id,
                    block: f.entry(),
                    statement: usize::MAX,
                    role: PlanRole::Entry,
                    contract_site: None,
                    origin: executable.program.function(id).span(),
                    origin_kind: crate::mir::OriginKind::FunctionBoundary,
                    expression: None,
                    children: Vec::new(),
                    facts: None,
                });
                for (bid, block) in f.blocks() {
                    attempt.work(1)?;
                    let mut statements = Vec::new();
                    if !block.statements().is_empty() {
                        local_cleanup.reserve_allocation(1)?;
                    }
                    attempt.reserve_vec(
                        &mut statements,
                        block.statements().len(),
                        local_cleanup,
                    )?;
                    for statement in block.statements() {
                        statements.push(clone_statement_accounted(
                            attempt,
                            local_cleanup,
                            statement,
                        )?);
                    }
                    let terminator =
                        clone_terminator_accounted(attempt, local_cleanup, block.terminator())?;
                    local_cleanup.reserve_allocation(1)?; // one owned block element
                    blocks.push(PlanBlock {
                        id: bid,
                        origin: origin_accounted(attempt, executable, id, bid)?,
                        statements,
                        terminator,
                    });
                }
                for site in contract.sites() {
                    attempt.work(1)?;
                    if site.function != id {
                        continue;
                    }
                    let role = match site.role {
                        super::super::contract::Role::Statement => PlanRole::Statement,
                        super::super::contract::Role::Terminator => PlanRole::Terminator,
                        super::super::contract::Role::Expression => PlanRole::Expression,
                    };
                    let expression = if role == PlanRole::Expression {
                        let mut found = None;
                        for &(value, ordinal) in contract.expressions() {
                            attempt.work(1)?;
                            if ordinal == site.ordinal {
                                found = Some(value);
                                break;
                            }
                        }
                        let value = found.ok_or_else(|| {
                            attempt.fail(ExecutionError::integrity("N1 accounted expression site"))
                        })?;
                        Some(clone_expr_accounted(attempt, local_cleanup, value, 0)?)
                    } else {
                        None
                    };
                    local_cleanup.reserve_allocation(1)?; // one owned operation element
                    operations.push(PlanOperation {
                        function: id,
                        block: site.block,
                        statement: site.statement,
                        role,
                        contract_site: Some(site.ordinal),
                        origin: site.origin,
                        origin_kind: origin_accounted(attempt, executable, id, site.block)?.kind,
                        expression,
                        children: Vec::new(),
                        facts: None,
                    });
                }
                local_cleanup.reserve_allocation(1)?; // one owned function element
                functions.push(PlanFunction {
                    id,
                    entry: f.entry(),
                    blocks,
                });
            }
            if operations.len() > 64 {
                return Err(attempt.fail(ExecutionError::integrity("N1 accounted operation bound")));
            }
            for index in 0..operations.len() {
                attempt.work(1)?;
                let mut next = index.checked_add(1).ok_or_else(|| {
                    attempt.fail(ExecutionError::integrity("N1 accounted child overflow"))
                })?;
                let mut children = Vec::new();
                local_cleanup.reserve_allocation(1)?;
                attempt.reserve_vec(&mut children, 2, local_cleanup)?;
                if let Some(expr) = &operations[index].expression {
                    for child in direct_children_accounted(attempt, expr)?
                        .into_iter()
                        .flatten()
                    {
                        attempt.work(1)?;
                        let actual = operations.get(next).ok_or_else(|| {
                            attempt.fail(ExecutionError::integrity("N1 accounted child"))
                        })?;
                        let same = match actual.expression.as_ref() {
                            Some(expression) => same_expr_accounted(attempt, expression, child, 0)?,
                            None => false,
                        };
                        if !same
                            || actual.function != operations[index].function
                            || actual.block != operations[index].block
                            || actual.statement != operations[index].statement
                        {
                            return Err(attempt.fail(ExecutionError::integrity(
                                "N1 accounted child correspondence",
                            )));
                        }
                        children.push(next);
                        next = next
                            .checked_add(subtree_nodes_accounted(attempt, child, 0)?)
                            .ok_or_else(|| {
                                attempt
                                    .fail(ExecutionError::integrity("N1 accounted child overflow"))
                            })?;
                    }
                } else if operations[index].role != PlanRole::Entry {
                    attempt.work(1)?;
                    if let Some(candidate) = operations.get(next) {
                        if candidate.role == PlanRole::Expression
                            && candidate.function == operations[index].function
                            && candidate.block == operations[index].block
                            && candidate.statement == operations[index].statement
                        {
                            children.push(next);
                        }
                    }
                }
                operations[index].children = children;
            }
            let mut candidate = AccountedStaticCandidate {
                owner: attempt,
                request_id: attempt.request_identity(),
                attempt_id: attempt.identity(),
                root: attempt.root(),
                functions,
                operations,
                edges: Vec::new(),
                relationships: Vec::new(),
                facts: Vec::new(),
                census: None,
                ordered: None,
                machine: None,
                initial_cuts: None,
                next_machine: None,
                next_cuts: None,
                follow_machine: None,
                follow_cuts: None,
                callee_machine: None,
                callee_cuts: None,
                commit_machine: Vec::new(),
                loop_entry: None,
                first_next: None,
                post_commit_cuts: None,
                step_entry: None,
                step_entry_cuts: None,
                step_body: None,
                scalar_commit: None,
                backedge: None,
                reused_next: None,
                reuse_cuts: None,
            };
            let mut visible_operations = candidate.operations.len();
            fault(CandidateFault::Core(CoreFault::new(
                &mut candidate.functions,
                &mut candidate.operations,
                &mut candidate.request_id,
                &mut visible_operations,
            )));
            candidate.require(admitted)?;
            super::accounted_core_check::validate(
                admitted,
                &candidate.functions,
                &candidate.operations[..visible_operations],
            )?;
            candidate.edges = edge_table_accounted(attempt, local_cleanup, &candidate.functions)?;
            fault(CandidateFault::Edges(FaultRows::new(&mut candidate.edges)));
            candidate.require(admitted)?;
            validate_edges_accounted(admitted, &candidate.edges)?;
            candidate.relationships = super::accounted_relations::build(
                admitted,
                &candidate.functions,
                &candidate.operations,
                local_cleanup,
            )?;
            fault(CandidateFault::Relationships(FaultRows::new(
                &mut candidate.relationships,
            )));
            candidate.require(admitted)?;
            super::accounted_relations::validate(
                admitted,
                &candidate.relationships,
                &candidate.operations,
                local_cleanup,
            )?;
            candidate.facts = super::accounted_facts::build(
                admitted,
                &candidate.functions,
                &candidate.operations,
                local_cleanup,
            )?;
            fault(CandidateFault::Facts(FaultRows::new(&mut candidate.facts)));
            candidate.require(admitted)?;
            super::accounted_facts::validate(admitted, &candidate.facts, local_cleanup)?;
            candidate.census = Some(super::accounted_census::build(
                admitted,
                &candidate.functions,
                &candidate.operations,
                &candidate.facts,
                local_cleanup,
            )?);
            if let Some(census) = candidate.census.as_mut() {
                fault(CandidateFault::Census(CensusFault::new(census)));
            }
            candidate.require(admitted)?;
            let census = candidate.census.as_ref().ok_or_else(|| {
                attempt.fail(ExecutionError::integrity("N1 missing nominal census"))
            })?;
            super::accounted_census::validate(admitted, census, local_cleanup)?;
            candidate.ordered = Some(super::accounted_occurrences::build(
                admitted,
                &candidate.facts,
                census,
                local_cleanup,
            )?);
            if let Some(ordered) = candidate.ordered.as_mut() {
                fault(CandidateFault::Ordered(OrderedFault::new(ordered)));
            }
            candidate.require(admitted)?;
            let ordered = candidate.ordered.as_ref().ok_or_else(|| {
                attempt.fail(ExecutionError::integrity(
                    "N1 missing ordered nominal occurrences",
                ))
            })?;
            super::accounted_occurrences::validate(admitted, ordered, census, local_cleanup)?;
            candidate.machine = Some(super::accounted_machine_prefix::build(
                admitted,
                &candidate.functions,
                &candidate.facts,
                ordered,
                local_cleanup,
            )?);
            if let Some(machine) = candidate.machine.as_mut() {
                fault(CandidateFault::Machine(FaultRows::new(&mut machine.rows)));
            }
            candidate.require(admitted)?;
            let machine = candidate.machine.as_ref().ok_or_else(|| {
                attempt.fail(ExecutionError::integrity(
                    "N1 missing initial machine prefix",
                ))
            })?;
            super::accounted_machine_prefix_check::validate(admitted, machine, local_cleanup)?;
            candidate.initial_cuts = Some(super::accounted_machine_cuts::build(
                admitted,
                machine,
                local_cleanup,
            )?);
            if let Some(cuts) = candidate.initial_cuts.as_mut() {
                fault(CandidateFault::InitialCuts(FaultRows::new(&mut cuts.rows)));
            }
            candidate.require(admitted)?;
            let cuts = candidate.initial_cuts.as_ref().ok_or_else(|| {
                attempt.fail(ExecutionError::integrity(
                    "N1 missing initial cut partitions",
                ))
            })?;
            super::accounted_machine_cuts_check::validate(admitted, cuts, local_cleanup)?;
            candidate.next_machine = Some(super::accounted_machine_next::build(
                admitted,
                machine,
                cuts,
                local_cleanup,
            )?);
            if let Some(next) = candidate.next_machine.as_mut() {
                fault(CandidateFault::NextMachine(FaultRows::new(&mut next.rows)));
            }
            candidate.require(admitted)?;
            let next = candidate.next_machine.as_ref().ok_or_else(|| {
                attempt.fail(ExecutionError::integrity("N1 missing next machine segment"))
            })?;
            super::accounted_machine_next_check::validate(admitted, next, local_cleanup)?;
            candidate.next_cuts = Some(super::accounted_machine_next_cuts::build(
                admitted,
                machine,
                next,
                local_cleanup,
            )?);
            if let Some(cuts) = candidate.next_cuts.as_mut() {
                fault(CandidateFault::NextCuts(FaultRows::new(&mut cuts.rows)));
            }
            candidate.require(admitted)?;
            let cuts = candidate.next_cuts.as_ref().ok_or_else(|| {
                attempt.fail(ExecutionError::integrity(
                    "N1 missing next machine cut partitions",
                ))
            })?;
            super::accounted_machine_next_cuts_check::validate(admitted, cuts, local_cleanup)?;
            candidate.follow_machine = Some(super::accounted_machine_follow::build(
                admitted,
                next,
                local_cleanup,
            )?);
            if let Some(follow) = candidate.follow_machine.as_mut() {
                fault(CandidateFault::Follow(FaultRows::new(&mut follow.rows)));
            }
            candidate.require(admitted)?;
            let follow = candidate.follow_machine.as_ref().ok_or_else(|| {
                attempt.fail(ExecutionError::integrity(
                    "N1 missing following machine segment",
                ))
            })?;
            super::accounted_machine_follow_check::validate(admitted, follow, local_cleanup)?;
            let short_ledger = if candidate.root == FunctionId(4) {
                use super::accounted_short_cut_ledger as cut_ledger;
                let mut ledger = cut_ledger::build(admitted, machine, next, follow, local_cleanup)?;
                fault(CandidateFault::ShortCutLedger(FaultRows::new(
                    &mut ledger.rows,
                )));
                cut_ledger::validate(admitted, &ledger)?;
                Some(ledger)
            } else {
                None
            };
            candidate.follow_cuts = Some(super::accounted_machine_follow_cuts::build(
                admitted,
                machine,
                next,
                follow,
                local_cleanup,
            )?);
            if let Some(cuts) = candidate.follow_cuts.as_mut() {
                fault(CandidateFault::FollowCuts(FaultRows::new(&mut cuts.rows)));
            }
            candidate.require(admitted)?;
            let cuts = candidate.follow_cuts.as_ref().ok_or_else(|| {
                attempt.fail(ExecutionError::integrity(
                    "N1 missing following machine cut partition",
                ))
            })?;
            super::accounted_machine_follow_cuts_check::validate(admitted, cuts, local_cleanup)?;
            if let Some(ledger) = short_ledger {
                fault(CandidateFault::CheckedShortCuts(&ledger.rows));
                attempt.work(0)?;
            }
            if matches!(candidate.root.0, 2 | 3 | 6) {
                let commit = if matches!(candidate.root.0, 2 | 3) {
                    Some(super::accounted_machine_commit::propose(
                        admitted,
                        &candidate.functions,
                        &candidate.operations,
                    )?)
                } else {
                    None
                };
                candidate.callee_machine = Some(super::accounted_machine_callee::build(
                    admitted,
                    follow,
                    commit.map(|(destination, _)| destination),
                    local_cleanup,
                )?);
                let callee = candidate.callee_machine.as_mut().ok_or_else(|| {
                    attempt.fail(ExecutionError::integrity(
                        "N1 missing callee machine segment",
                    ))
                })?;
                fault(CandidateFault::Callee(FaultRows::new(&mut callee.rows)));
                super::accounted_machine_callee_check::validate(admitted, callee, local_cleanup)?;
                candidate.callee_cuts = Some(super::accounted_machine_callee_cuts::build(
                    admitted,
                    cuts,
                    callee,
                    local_cleanup,
                )?);
                let callee_cuts = candidate.callee_cuts.as_mut().ok_or_else(|| {
                    attempt.fail(ExecutionError::integrity("N1 missing callee cut partition"))
                })?;
                fault(CandidateFault::CalleeCuts(FaultRows::new(
                    &mut callee_cuts.rows,
                )));
                super::accounted_machine_callee_cuts::validate(
                    admitted,
                    cuts,
                    callee,
                    callee_cuts,
                    local_cleanup,
                )?;
                if candidate.root == FunctionId(6) {
                    use super::accounted_wide_cut_ledger as cut_ledger;
                    let mut ledger =
                        cut_ledger::build(admitted, machine, next, follow, callee, local_cleanup)?;
                    fault(CandidateFault::WideCutLedger(FaultRows::new(
                        &mut ledger.rows,
                    )));
                    cut_ledger::validate(admitted, ordered, &ledger)?;
                    cut_ledger::validate_storage_neighbors(admitted, &ledger, callee, callee_cuts)?;
                    fault(CandidateFault::CheckedWideCuts(&ledger));
                    attempt.work(0)?;
                }
                if let Some((_, drive)) = commit {
                    attempt.work(1)?;
                    let input = callee
                        .rows
                        .last()
                        .ok_or_else(|| {
                            attempt.fail(ExecutionError::integrity("N1 missing callee endpoint"))
                        })?
                        .after;
                    let mut input = input;
                    fault(CandidateFault::CommitQueue(&mut input.queue));
                    candidate.commit_machine = super::accounted_machine_commit::consume(
                        admitted,
                        &input,
                        drive,
                        local_cleanup,
                    )?;
                    fault(CandidateFault::CommitRows(FaultRows::new(
                        &mut candidate.commit_machine,
                    )));
                    super::accounted_machine_commit_check::validate_rows(
                        admitted,
                        &input,
                        &candidate.commit_machine,
                    )?;
                    if candidate.root == FunctionId(2) {
                        attempt.work(1)?;
                        let endpoint = candidate.commit_machine.last().ok_or_else(|| {
                            attempt.fail(ExecutionError::integrity(
                                "N1 missing first Commit endpoint",
                            ))
                        })?;
                        candidate.loop_entry = Some(super::accounted_machine_loop_entry::build(
                            admitted,
                            endpoint,
                            &candidate.functions,
                            &candidate.operations,
                            local_cleanup,
                        )?);
                        let entry = candidate.loop_entry.as_mut().ok_or_else(|| {
                            attempt.fail(ExecutionError::integrity("N1 missing compute loop entry"))
                        })?;
                        fault(CandidateFault::LoopEntry(FaultRows::new(&mut entry.rows)));
                        super::accounted_machine_loop_entry::validate(
                            admitted,
                            entry,
                            local_cleanup,
                        )?;
                        candidate.first_next = Some(super::accounted_machine_first_next::build(
                            admitted,
                            entry,
                            &candidate.functions,
                            &candidate.operations,
                            local_cleanup,
                        )?);
                        let first = candidate.first_next.as_mut().ok_or_else(|| {
                            attempt.fail(ExecutionError::integrity("N1 missing first next Let"))
                        })?;
                        fault(CandidateFault::FirstNext(FaultRows::new(&mut first.rows)));
                        super::accounted_machine_first_next::validate(
                            admitted,
                            entry,
                            first,
                            local_cleanup,
                        )?;
                    }
                    let loop_rows = candidate
                        .loop_entry
                        .as_ref()
                        .map_or(&[][..], |entry| entry.rows.as_slice());
                    let first_next_rows = candidate
                        .first_next
                        .as_ref()
                        .map_or(&[][..], |first| first.rows.as_slice());
                    candidate.post_commit_cuts =
                        Some(super::accounted_machine_post_commit_cuts::build(
                            admitted,
                            callee_cuts,
                            &candidate.commit_machine,
                            loop_rows,
                            first_next_rows,
                            local_cleanup,
                        )?);
                    let post_cuts = candidate.post_commit_cuts.as_mut().ok_or_else(|| {
                        attempt.fail(ExecutionError::integrity(
                            "N1 missing post-Commit cut partition",
                        ))
                    })?;
                    fault(CandidateFault::PostCommitCuts(FaultRows::new(
                        &mut post_cuts.rows,
                    )));
                    super::accounted_machine_post_commit_cuts::validate(
                        admitted,
                        callee_cuts,
                        &candidate.commit_machine,
                        loop_rows,
                        first_next_rows,
                        post_cuts,
                        local_cleanup,
                    )?;
                    if candidate.root == FunctionId(3) {
                        use super::{
                            accounted_machine_trap as trap, accounted_trap_cut_ledger as cuts,
                            accounted_trap_live_cuts as live,
                        };
                        let endpoint = candidate.commit_machine.last().ok_or_else(|| {
                            attempt.fail(ExecutionError::integrity("N1 missing trap entry source"))
                        })?;
                        let mut tail = trap::build(
                            admitted,
                            endpoint,
                            &candidate.functions,
                            &candidate.operations,
                            local_cleanup,
                        )?;
                        fault(CandidateFault::TrapTail(FaultRows::new(&mut tail.rows)));
                        super::accounted_machine_trap_check::validate(admitted, endpoint, &tail)?;
                        let history = cuts::TrapHistory {
                            prefix: machine,
                            next,
                            follow,
                            callee,
                            commit: &candidate.commit_machine,
                            tail: &tail,
                        };
                        let mut ledger = cuts::build(admitted, &history, local_cleanup)?;
                        fault(CandidateFault::TrapCutLedger(FaultRows::new(
                            &mut ledger.rows,
                        )));
                        cuts::validate(admitted, ordered, &ledger)?;
                        let mut occupancy = live::build(
                            admitted,
                            &candidate.facts,
                            ordered,
                            &ledger,
                            local_cleanup,
                        )?;
                        fault(CandidateFault::TrapLiveCuts(FaultRows::new(
                            &mut occupancy.rows,
                        )));
                        live::validate(admitted, &candidate.facts, ordered, &ledger, &occupancy)?;
                        let mut graph = live::build_nominal_interference(
                            admitted, ordered, &ledger, &occupancy,
                        )?;
                        fault(CandidateFault::TrapInterference(
                            &mut graph.edges,
                            &mut graph.colors,
                        ));
                        live::validate_nominal_interference(
                            admitted,
                            &candidate.facts,
                            ordered,
                            &ledger,
                            &occupancy,
                            &graph,
                        )?;
                        fault(CandidateFault::CheckedTrapCuts(&ledger));
                        if let Some(check) = trap_plan {
                            candidate.require(admitted)?;
                            let plan = NativePlanV1 {
                                fixture: attempt.fixture(),
                                executable,
                                root: candidate.root,
                                functions: candidate.functions,
                                edges: candidate.edges,
                                operations: candidate.operations,
                                relationships: candidate.relationships,
                                geometry: Vec::new(),
                                limit_suffixes: Vec::new(),
                                qualified_next_let: None,
                                maxima: None,
                                association: None,
                            };
                            // local_cleanup still owns the accounting for the moved Vecs.
                            // Both continuations destroy their owners before it reconciles.
                            let result = match check {
                                TrapLowering::Characterize(observe) => observe(&plan, &ledger),
                                TrapLowering::Custody(custody) => custody.accept_validated_plan(
                                    admitted,
                                    plan,
                                    &ledger,
                                    local_cleanup,
                                ),
                            };
                            return result.map_err(|error| attempt.fail(error));
                        }
                    }
                    if let Some(first) = candidate.first_next.as_ref() {
                        candidate.step_entry = Some(super::accounted_machine_step_entry::build(
                            admitted,
                            first,
                            &candidate.functions,
                            &candidate.operations,
                            local_cleanup,
                        )?);
                        let step = candidate.step_entry.as_mut().ok_or_else(|| {
                            attempt.fail(ExecutionError::integrity("N1 missing first step entry"))
                        })?;
                        fault(CandidateFault::StepEntry(FaultRows::new(&mut step.rows)));
                        super::accounted_machine_step_entry_check::validate(
                            admitted,
                            first,
                            step,
                            local_cleanup,
                        )?;
                        candidate.step_entry_cuts =
                            Some(super::accounted_machine_step_entry_cuts::build(
                                admitted,
                                post_cuts,
                                step,
                                local_cleanup,
                            )?);
                        let step_cuts = candidate.step_entry_cuts.as_mut().ok_or_else(|| {
                            attempt.fail(ExecutionError::integrity(
                                "N1 missing step entry cut partition",
                            ))
                        })?;
                        fault(CandidateFault::StepEntryCuts(FaultRows::new(
                            &mut step_cuts.rows,
                        )));
                        super::accounted_machine_step_entry_cuts::validate(
                            admitted,
                            post_cuts,
                            step,
                            step_cuts,
                            local_cleanup,
                        )?;

                        candidate.step_body = Some(super::accounted_machine_step_body::build(
                            admitted,
                            step,
                            &candidate.functions,
                            &candidate.operations,
                            local_cleanup,
                        )?);
                        let body = candidate.step_body.as_mut().ok_or_else(|| {
                            attempt.fail(ExecutionError::integrity("N1 missing step return"))
                        })?;
                        fault(CandidateFault::StepBody(FaultRows::new(&mut body.rows)));
                        let checked_return = super::accounted_machine_step_body_check::validate(
                            admitted,
                            step,
                            body,
                            local_cleanup,
                        )?;
                        let mut suffix =
                            super::accounted_step_return_suffix::propose(admitted, step, body)?;
                        fault(CandidateFault::StepReturnSuffix(&mut suffix));
                        super::accounted_step_return_suffix::validate(
                            admitted,
                            &checked_return,
                            &suffix,
                        )?;
                        attempt.work(1)?;
                        let mut queued = body
                            .rows
                            .last()
                            .ok_or_else(|| {
                                attempt
                                    .fail(ExecutionError::integrity("N1 missing return endpoint"))
                            })?
                            .after;
                        let snapshot = queued;
                        let mut probe = |queue: &ScalarQueue| {
                            let mut observed = snapshot;
                            observed.next.machine.machine.queue = *queue;
                            super::accounted_machine_scalar_commit::validate_destination(
                                admitted, body, &observed,
                            )
                        };
                        fault(CandidateFault::ScalarCommitQueue(
                            &mut queued.next.machine.machine.queue,
                            &mut probe,
                        ));
                        candidate.scalar_commit =
                            Some(super::accounted_machine_scalar_commit::consume(
                                admitted,
                                body,
                                &mut queued,
                                local_cleanup,
                            )?);
                        let scalar = candidate.scalar_commit.as_mut().ok_or_else(|| {
                            attempt.fail(ExecutionError::integrity("N1 missing scalar publication"))
                        })?;
                        fault(CandidateFault::FirstScalarCommitRows(FaultRows::new(
                            &mut scalar.rows,
                        )));
                        let checked =
                            super::accounted_machine_scalar_commit::validate_first_publication(
                                admitted,
                                &checked_return,
                                body,
                                scalar,
                                local_cleanup,
                            )?;
                        let mut binding = super::accounted_first_scalar_commit::propose(
                            admitted, step, body, scalar,
                        )?;
                        fault(CandidateFault::FirstScalarCommit(&mut binding));
                        super::accounted_first_scalar_commit::validate(
                            admitted, &checked, &binding,
                        )?;
                        fault(CandidateFault::FirstScalarCommitChecked(scalar));
                        attempt.work(0)?;
                        use super::accounted_machine_first_backedge::CheckedBoundary;
                        let mut branch = None;
                        let mut assignment = None;
                        let mut arm_goto = None;
                        let mut join_dispatch = None;
                        let mut join_binary = None;
                        let mut join_left = None;
                        let mut join_right = None;
                        let mut join_subtraction = None;
                        let mut join_commit = None;
                        candidate.backedge = Some(super::accounted_machine_first_backedge::build(
                            admitted,
                            scalar,
                            &candidate.functions,
                            &candidate.operations,
                            local_cleanup,
                            1,
                            |boundary| {
                                use super::accounted_machine_first_backedge_check as check;
                                match boundary {
                                    CheckedBoundary::Branch(rows) => {
                                        fault(CandidateFault::FirstCallerDriveRows(
                                            FaultRows::new(rows),
                                        ));
                                        branch = Some(check::validate_first_branch(
                                            admitted, scalar, &checked, rows,
                                        )?);
                                        fault(CandidateFault::FirstCallerDriveChecked(rows));
                                    }
                                    CheckedBoundary::Assignment(rows) => {
                                        let branch = branch.take().ok_or_else(|| {
                                            attempt.fail(ExecutionError::integrity(
                                                "N1 missing checked first Branch",
                                            ))
                                        })?;
                                        fault(CandidateFault::FirstTrueAssignmentRows(rows));
                                        assignment = Some(check::validate_first_assignment(
                                            admitted, &branch, rows,
                                        )?);
                                        fault(CandidateFault::FirstTrueAssignmentChecked(rows));
                                    }
                                    CheckedBoundary::ArmGoto(rows) => {
                                        let assignment = assignment.take().ok_or_else(|| {
                                            attempt.fail(ExecutionError::integrity(
                                                "N1 missing checked first true assignment",
                                            ))
                                        })?;
                                        fault(CandidateFault::FirstTrueGotoRows(rows));
                                        arm_goto = Some(check::validate_first_arm_goto(
                                            admitted, assignment, rows,
                                        )?);
                                        fault(CandidateFault::FirstTrueGotoChecked(rows));
                                    }
                                    CheckedBoundary::JoinDispatch(rows) => {
                                        let arm_goto = arm_goto.take().ok_or_else(|| {
                                            attempt.fail(ExecutionError::integrity(
                                                "N1 missing checked first true-arm Goto",
                                            ))
                                        })?;
                                        fault(CandidateFault::FirstJoinedStatementRows(rows));
                                        join_dispatch = Some(check::validate_first_join_dispatch(
                                            admitted, arm_goto, rows,
                                        )?);
                                        fault(CandidateFault::FirstJoinedStatementChecked(rows));
                                    }
                                    CheckedBoundary::BinaryDispatch(rows) => {
                                        let join_dispatch =
                                            join_dispatch.take().ok_or_else(|| {
                                                attempt.fail(ExecutionError::integrity(
                                                    "N1 missing checked first joined statement",
                                                ))
                                            })?;
                                        fault(CandidateFault::FirstJoinedBinaryRows(rows));
                                        join_binary = Some(check::validate_first_join_binary(
                                            admitted,
                                            join_dispatch,
                                            rows,
                                        )?);
                                        fault(CandidateFault::FirstJoinedBinaryChecked(rows));
                                    }
                                    CheckedBoundary::LeftPublished(rows) => {
                                        let checked = join_binary.take().ok_or_else(|| {
                                            attempt.fail(ExecutionError::integrity(
                                                "N1 missing checked first joined Binary dispatch",
                                            ))
                                        })?;
                                        fault(CandidateFault::FirstJoinedLeftRows(rows));
                                        join_left = Some(check::validate_first_join_left(
                                            admitted, checked, rows,
                                        )?);
                                        fault(CandidateFault::FirstJoinedLeftChecked(rows));
                                    }
                                    CheckedBoundary::RightPublished(rows) => {
                                        let checked = join_left.take().ok_or_else(|| {
                                            attempt.fail(ExecutionError::integrity(
                                                "N1 missing checked first joined left publication",
                                            ))
                                        })?;
                                        fault(CandidateFault::FirstJoinedRightRows(rows));
                                        join_right = Some(check::validate_first_join_right(
                                            admitted, checked, rows,
                                        )?);
                                        fault(CandidateFault::FirstJoinedRightChecked(rows));
                                    }
                                    CheckedBoundary::SubtractionPublished(rows) => {
                                        let checked = join_right.take().ok_or_else(|| {
                                            attempt.fail(ExecutionError::integrity(
                                                "N1 missing checked first joined right publication",
                                            ))
                                        })?;
                                        fault(CandidateFault::FirstJoinedSubtractionRows(rows));
                                        join_subtraction =
                                            Some(check::validate_first_join_subtraction(
                                                admitted, checked, rows,
                                            )?);
                                        fault(CandidateFault::FirstJoinedSubtractionChecked(rows));
                                    }
                                    CheckedBoundary::CommitPublished(rows) => {
                                        let checked = join_subtraction.take().ok_or_else(|| {
                                            attempt.fail(ExecutionError::integrity(
                                                "N1 missing checked first joined subtraction",
                                            ))
                                        })?;
                                        fault(CandidateFault::FirstJoinedCommitRows(rows));
                                        join_commit = Some(check::validate_first_join_commit(
                                            admitted, checked, rows,
                                        )?);
                                        fault(CandidateFault::FirstJoinedCommitChecked(rows));
                                    }
                                    CheckedBoundary::JoinedGoto { prefix, start } => {
                                        if compute_end != ComputeEnd::RootReturn {
                                            let rows = &mut prefix[start..];
                                            let checked = join_commit.take().ok_or_else(|| {
                                                attempt.fail(ExecutionError::integrity(
                                                    "N1 missing checked first joined Commit",
                                                ))
                                            })?;
                                            fault(CandidateFault::FirstJoinedGotoRows(rows));
                                            check::validate_first_join_goto(
                                                admitted, checked, rows,
                                            )?;
                                            fault(CandidateFault::FirstJoinedGotoChecked(rows));
                                        }
                                    }
                                }
                                attempt.work(0)
                            },
                        )?);
                        let backedge = candidate.backedge.as_mut().ok_or_else(|| {
                            attempt.fail(ExecutionError::integrity("N1 missing first backedge"))
                        })?;
                        fault(CandidateFault::Backedge(FaultRows::new(&mut backedge.rows)));
                        super::accounted_machine_first_backedge_check::validate(
                            admitted,
                            scalar,
                            backedge,
                            local_cleanup,
                            1,
                        )?;
                        candidate.reused_next = Some(super::accounted_machine_reused_next::build(
                            admitted,
                            backedge,
                            &candidate.functions,
                            &candidate.operations,
                            local_cleanup,
                        )?);
                        let reuse = candidate.reused_next.as_mut().ok_or_else(|| {
                            attempt.fail(ExecutionError::integrity("N1 missing second next Let"))
                        })?;
                        fault(CandidateFault::ReusedNext(FaultRows::new(&mut reuse.rows)));
                        super::accounted_machine_reused_next::validate(
                            admitted,
                            backedge,
                            reuse,
                            local_cleanup,
                        )?;
                        let chronology = super::accounted_machine_reuse_cuts::ReuseChronology {
                            body,
                            commit: scalar,
                            backedge,
                            reuse: Some(reuse),
                        };
                        candidate.reuse_cuts = Some(super::accounted_machine_reuse_cuts::build(
                            admitted,
                            step_cuts,
                            &chronology,
                            local_cleanup,
                        )?);
                        let reuse_cuts = candidate.reuse_cuts.as_mut().ok_or_else(|| {
                            attempt
                                .fail(ExecutionError::integrity("N1 missing reuse cut partition"))
                        })?;
                        fault(CandidateFault::ReuseCuts(FaultRows::new(
                            &mut reuse_cuts.rows,
                        )));
                        super::accounted_machine_reuse_cuts::validate(
                            admitted,
                            step_cuts,
                            &chronology,
                            reuse_cuts,
                            local_cleanup,
                        )?;
                        let mut ledger = super::accounted_compute_cut_ledger::ComputeLedger::new(
                            admitted,
                            ordered,
                            &candidate.facts,
                            local_cleanup,
                        )?;
                        ledger.initial(machine, next, follow, callee, &candidate.commit_machine)?;
                        let loop_entry = candidate.loop_entry.as_ref().ok_or_else(|| {
                            ExecutionError::integrity("N1 missing compute loop entry")
                        })?;
                        ledger.loop_entry(loop_entry, first)?;
                        ledger.iteration(step, &chronology)?;
                        continue_accounted_compute(
                            admitted,
                            &candidate.functions,
                            &candidate.operations,
                            (reuse, step, reuse_cuts),
                            &mut ledger,
                            compute_end,
                            &mut fault,
                        )?;
                        match compute_end {
                            ComputeEnd::RootReturn | ComputeEnd::ReviewCompletion => {
                                fault(CandidateFault::ComputeCutLedger(FaultRows::new(
                                    &mut ledger.rows,
                                )));
                                ledger.validate(admitted)?;
                                fault(CandidateFault::CheckedComputeCuts(&ledger.rows));
                                if let Some(facts_end) = facts_end {
                                    attempt.work(1)?;
                                    // Transfer the checked structure; each owner
                                    // and its eventual cleanup remain in this scope.
                                    let mut shape = NativePlanV1 {
                                        fixture: attempt.fixture(),
                                        executable,
                                        root: candidate.root,
                                        functions: std::mem::take(&mut candidate.functions),
                                        edges: std::mem::take(&mut candidate.edges),
                                        operations: std::mem::take(&mut candidate.operations),
                                        relationships: std::mem::take(&mut candidate.relationships),
                                        geometry: Vec::new(),
                                        limit_suffixes: Vec::new(),
                                        qualified_next_let: None,
                                        maxima: None,
                                        association: None,
                                    };
                                    if facts_end != ComputeFactsEnd::Control {
                                        fault(CandidateFault::ComputeSeedAssembly(
                                            ComputeSeedAssembly::Control,
                                        ));
                                    }
                                    populate_compute_control_accounted(
                                        &mut shape,
                                        contract,
                                        attempt,
                                        local_cleanup,
                                        &ledger.rows,
                                    )?;
                                    if facts_end != ComputeFactsEnd::Control {
                                        construct_compute_seed_accounted(
                                            &mut shape,
                                            admitted,
                                            local_cleanup,
                                            &ledger.rows,
                                            &mut fault,
                                        )?;
                                    }
                                    if matches!(
                                        facts_end,
                                        ComputeFactsEnd::Branch
                                            | ComputeFactsEnd::Assignment
                                            | ComputeFactsEnd::Step
                                            | ComputeFactsEnd::Exit
                                            | ComputeFactsEnd::Caller
                                            | ComputeFactsEnd::Schedule
                                            | ComputeFactsEnd::Encoding
                                            | ComputeFactsEnd::Joined
                                            | ComputeFactsEnd::Dictionary
                                            | ComputeFactsEnd::DictionaryValidated
                                    ) {
                                        construct_compute_loop_accounted(
                                            &mut shape,
                                            admitted,
                                            local_cleanup,
                                            (&ledger.rows, ordered),
                                            facts_end,
                                            &mut fault,
                                        )?;
                                    }
                                }
                                if compute_end == ComputeEnd::ReviewCompletion {
                                    attempt.work(0)?;
                                }
                            }
                            ComputeEnd::ThirdBackedge => {
                                ledger.validate_through_third(admitted)?;
                                fault(CandidateFault::CheckedThirdIterationCuts(&ledger.rows));
                                attempt.work(0)?;
                            }
                        }
                    }
                }
            }
            drop(candidate);
            Ok(())
        })
    }
}

type ComputeContinuation = (
    super::accounted_machine_reused_next::ReusedNext,
    super::accounted_machine_step_entry::StepEntry,
    super::accounted_machine_reuse_cuts::ReuseCuts,
);

// Keep only the preceding checked join and its successor live. Each scope
// releases its accounted storage after destroying its last allocation owner.
fn continue_accounted_compute(
    admitted: &super::admit::AdmittedAttempt<'_, '_>,
    functions: &[PlanFunction],
    operations: &[PlanOperation],
    prior: (
        &super::accounted_machine_reused_next::ReusedNext,
        &super::accounted_machine_step_entry::StepEntry,
        &super::accounted_machine_reuse_cuts::ReuseCuts,
    ),
    ledger: &mut super::accounted_compute_cut_ledger::ComputeLedger<'_, '_>,
    compute_end: ComputeEnd,
    fault: &mut impl FnMut(CandidateFault<'_>),
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    let mut advance = |prior: (&_, &_, &_)| {
        // SAFETY: every stage allocation is local to the transition or
        // belongs to the returned continuation. Failure drops local owners.
        unsafe {
            attempt.retain_temporary(|cleanup| {
                advance_accounted_compute(
                    admitted,
                    functions,
                    operations,
                    prior,
                    cleanup,
                    ledger,
                    compute_end,
                    fault,
                )
            })
        }
    };
    let mut current = advance(prior)?;
    while let Some((reuse, entry, cuts)) = current.get() {
        let next = advance((reuse, entry, cuts))?;
        current = next;
    }
    drop(current);
    attempt.work(0)
}

fn advance_accounted_compute(
    admitted: &super::admit::AdmittedAttempt<'_, '_>,
    functions: &[PlanFunction],
    operations: &[PlanOperation],
    prior: (
        &super::accounted_machine_reused_next::ReusedNext,
        &super::accounted_machine_step_entry::StepEntry,
        &super::accounted_machine_reuse_cuts::ReuseCuts,
    ),
    cleanup: &mut super::fixture::CleanupScope<'_, '_>,
    ledger: &mut super::accounted_compute_cut_ledger::ComputeLedger<'_, '_>,
    compute_end: ComputeEnd,
    fault: &mut impl FnMut(CandidateFault<'_>),
) -> Result<Option<ComputeContinuation>, ExecutionError> {
    use super::accounted_machine_reuse_cuts::ReuseChronology;
    use super::{
        accounted_machine_first_backedge as backedge,
        accounted_machine_first_backedge_check as backedge_check,
        accounted_machine_reuse_cuts as cuts, accounted_machine_reused_next as reused_next,
        accounted_machine_scalar_commit as scalar, accounted_machine_step_body as step_body,
        accounted_machine_step_body_check as step_body_check,
        accounted_machine_step_entry as step_entry,
        accounted_machine_step_entry_check as step_entry_check,
    };

    let attempt = admitted.attempt();
    let (reused, prior_entry, prior_cuts) = prior;
    let last = match compute_end {
        ComputeEnd::RootReturn | ComputeEnd::ReviewCompletion => backedge::COMPUTE_OCCURRENCES,
        ComputeEnd::ThirdBackedge => backedge::THIRD_OCCURRENCE,
    };
    attempt.work(1)?;
    let occurrence = reused
        .predecessor()
        .checked_add(1)
        .filter(|next| (2..=last).contains(next))
        .ok_or_else(|| {
            attempt.fail(ExecutionError::integrity(
                "N1 compute diagnostic occurrence",
            ))
        })?;
    let mut entry = step_entry::build_reused(
        admitted,
        reused,
        prior_entry,
        functions,
        operations,
        cleanup,
        |phase, queue| fault(CandidateFault::ReusedEntryQueue(occurrence, phase, queue)),
    )?;
    fault(CandidateFault::ReusedEntry(
        occurrence,
        FaultRows::new(&mut entry.rows),
    ));
    step_entry_check::validate_reused(admitted, reused, prior_entry, &entry, cleanup)?;

    let mut body = step_body::build_reused(admitted, &entry, functions, operations, cleanup)?;
    fault(CandidateFault::ReusedBody(
        occurrence,
        FaultRows::new(&mut body.rows),
    ));
    step_body_check::validate_reused(admitted, reused, &entry, &body, cleanup)?;
    attempt.work(1)?;
    let mut queued = body
        .rows
        .last()
        .ok_or_else(|| {
            attempt.fail(ExecutionError::integrity(
                "N1 missing reused Return endpoint",
            ))
        })?
        .after;
    let snapshot = queued;
    let mut probe = |queue: &ScalarQueue| {
        let mut observed = snapshot;
        observed.next.machine.machine.queue = *queue;
        scalar::validate_reused_destination(admitted, reused, &body, &observed)
    };
    fault(CandidateFault::ReusedCommitQueue(
        occurrence,
        &mut queued.next.machine.machine.queue,
        &mut probe,
    ));
    let mut commit = scalar::consume_reused(admitted, reused, &body, &mut queued, cleanup)?;
    fault(CandidateFault::ReusedCommit(
        occurrence,
        FaultRows::new(&mut commit.rows),
    ));
    scalar::validate_publication(admitted, reused, &body, &commit, cleanup)?;

    let stop_at_header = compute_end == ComputeEnd::ThirdBackedge && occurrence == last;
    let mut backedge = if stop_at_header {
        backedge::build_to_header(
            admitted,
            &commit,
            functions,
            operations,
            cleanup,
            occurrence,
            |boundary| {
                if let backedge::CheckedBoundary::Assignment(rows) = boundary {
                    fault(CandidateFault::ThirdIterationFalseArmRows(rows));
                }
                attempt.work(0)
            },
        )?
    } else {
        backedge::build(
            admitted,
            &commit,
            functions,
            operations,
            cleanup,
            occurrence,
            |boundary| {
                if compute_end == ComputeEnd::ReviewCompletion
                    && occurrence == backedge::THIRD_OCCURRENCE
                {
                    if let backedge::CheckedBoundary::JoinedGoto { prefix, start } = boundary {
                        backedge_check::validate_third_backedge_prefix(admitted, &commit, prefix)?;
                        fault(CandidateFault::ThirdBackedgeFromFullRows(&prefix[start..]));
                        attempt.work(0)?;
                    }
                }
                Ok(())
            },
        )?
    };
    fault(CandidateFault::ReusedBackedge(
        occurrence,
        FaultRows::new(&mut backedge.rows),
    ));
    if stop_at_header {
        backedge_check::validate_to_header(admitted, &commit, &backedge, cleanup, occurrence)?;
    } else {
        backedge_check::validate(admitted, &commit, &backedge, cleanup, occurrence)?;
    }
    if compute_end == ComputeEnd::ReviewCompletion {
        fault(CandidateFault::ReusedIterationChecked(
            occurrence,
            &backedge.rows,
        ));
        attempt.work(0)?;
    }

    attempt.work(1)?;
    let following = if occurrence < last {
        let mut following = reused_next::build_after(
            admitted, &backedge, functions, operations, occurrence, cleanup,
        )?;
        fault(CandidateFault::FollowingReuse(
            occurrence,
            FaultRows::new(&mut following.rows),
        ));
        reused_next::validate_after(admitted, &backedge, &following, occurrence, cleanup)?;
        Some(following)
    } else {
        None
    };

    let chronology = ReuseChronology {
        body: &body,
        commit: &commit,
        backedge: &backedge,
        reuse: following.as_ref(),
    };
    let mut partition =
        cuts::build_reused(admitted, prior_cuts, reused, &entry, &chronology, cleanup)?;
    fault(CandidateFault::FollowingCuts(
        occurrence,
        FaultRows::new(&mut partition.rows),
    ));
    cuts::validate_reused(
        admitted,
        prior_cuts,
        reused,
        &entry,
        &chronology,
        &partition,
        cleanup,
    )?;
    ledger.iteration(&entry, &chronology)?;
    if stop_at_header {
        fault(CandidateFault::ThirdIterationBackedgeChecked(
            &backedge.rows,
        ));
        attempt.work(0)?;
    }
    Ok(following.map(|following| (following, entry, partition)))
}

/// Reproduce the canonical lookup's complete uniqueness scan, charging each
/// source function actually visited. There is no separately unmetered probe.
fn function_accounted<'a>(
    attempt: &super::fixture::Attempt<'_>,
    executable: &'a CheckedExecutable,
    id: FunctionId,
) -> Result<&'a crate::mir::MirFunction, ExecutionError> {
    let mut found = None;
    for function in executable.mir.functions() {
        attempt.work(1)?;
        if function.function() != id {
            continue;
        }
        if found.is_some() {
            return Err(attempt.fail(ExecutionError::integrity(
                "duplicate canonical MIR function",
            )));
        }
        found = Some(function);
    }
    found.ok_or_else(|| {
        attempt.fail(ExecutionError::integrity(
            "canonical ordinary MIR function is missing",
        ))
    })
}

/// Mirror CheckedExecutable::origin's first-match scans with a charge for
/// every visited function and block, including failed lookups.
fn origin_accounted(
    attempt: &super::fixture::Attempt<'_>,
    executable: &CheckedExecutable,
    id: FunctionId,
    block: BasicBlockId,
) -> Result<Origin, ExecutionError> {
    let mut selected = None;
    for (index, function) in executable.mir.functions().iter().enumerate() {
        attempt.work(1)?;
        if function.function() == id {
            selected = Some((index, function));
            break;
        }
    }
    let (index, function) = selected
        .ok_or_else(|| attempt.fail(ExecutionError::integrity("origin function missing")))?;
    let mut position = None;
    for (n, (candidate, _)) in function.blocks().enumerate() {
        attempt.work(1)?;
        if candidate == block {
            position = Some(n);
            break;
        }
    }
    let position =
        position.ok_or_else(|| attempt.fail(ExecutionError::integrity("origin block missing")))?;
    attempt.work(1)?;
    executable
        .origins
        .get(index)
        .and_then(|origins| origins.get(position))
        .copied()
        .ok_or_else(|| attempt.fail(ExecutionError::integrity("lowering origin missing")))
}

fn same_expr_accounted(
    attempt: &super::fixture::Attempt<'_>,
    left: &TypedExpr,
    right: &TypedExpr,
    depth: usize,
) -> Result<bool, ExecutionError> {
    attempt.work(1)?;
    if depth >= 64 {
        return Err(attempt.fail(ExecutionError::integrity("N1 accounted comparison depth")));
    }
    if left.ty != right.ty || left.span != right.span {
        return Ok(false);
    }
    let same = match (&left.kind, &right.kind) {
        (hir::ExprKind::BoolLiteral(a), hir::ExprKind::BoolLiteral(b)) => a == b,
        (hir::ExprKind::IntegerLiteral(a), hir::ExprKind::IntegerLiteral(b)) => a == b,
        (hir::ExprKind::FormedRangeLiteral(a), hir::ExprKind::FormedRangeLiteral(b)) => a == b,
        (hir::ExprKind::Parameter(a), hir::ExprKind::Parameter(b)) => a == b,
        (hir::ExprKind::Local(a), hir::ExprKind::Local(b)) => a == b,
        (
            hir::ExprKind::CopyFieldRead {
                owner: a,
                record: ar,
                field: af,
            },
            hir::ExprKind::CopyFieldRead {
                owner: b,
                record: br,
                field: bf,
            },
        ) => a == b && ar == br && af == bf,
        (
            hir::ExprKind::RecordConstruct {
                record: ar,
                fields: a,
            },
            hir::ExprKind::RecordConstruct {
                record: br,
                fields: b,
            },
        ) => {
            if ar != br || a.len() != b.len() {
                return Ok(false);
            }
            for (af, bf) in a.iter().zip(b) {
                attempt.work(1)?;
                if af.field != bf.field
                    || af.span != bf.span
                    || !same_expr_accounted(attempt, &af.value, &bf.value, depth + 1)?
                {
                    return Ok(false);
                }
            }
            true
        }
        (
            hir::ExprKind::Call {
                function: af,
                arguments: a,
            },
            hir::ExprKind::Call {
                function: bf,
                arguments: b,
            },
        ) => {
            if af != bf || a.len() != b.len() {
                return Ok(false);
            }
            for (ae, be) in a.iter().zip(b) {
                if !same_expr_accounted(attempt, ae, be, depth + 1)? {
                    return Ok(false);
                }
            }
            true
        }
        (
            hir::ExprKind::Binary {
                op: ao,
                left: al,
                right: ar,
            },
            hir::ExprKind::Binary {
                op: bo,
                left: bl,
                right: br,
            },
        ) => {
            ao == bo
                && same_expr_accounted(attempt, al, bl, depth + 1)?
                && same_expr_accounted(attempt, ar, br, depth + 1)?
        }
        _ => false,
    };
    Ok(same)
}

fn direct_children_accounted<'a>(
    attempt: &super::fixture::Attempt<'_>,
    expr: &'a TypedExpr,
) -> Result<[Option<&'a TypedExpr>; 2], ExecutionError> {
    attempt.work(1)?;
    match &expr.kind {
        hir::ExprKind::RecordConstruct { fields, .. } if fields.len() <= 2 => {
            attempt.work(fields.len())?;
            Ok([
                fields.first().map(|f| &f.value),
                fields.get(1).map(|f| &f.value),
            ])
        }
        hir::ExprKind::Call { arguments, .. } if arguments.len() <= 2 => {
            attempt.work(arguments.len())?;
            Ok([arguments.first(), arguments.get(1)])
        }
        hir::ExprKind::Binary { left, right, .. } => {
            Ok([Some(left.as_ref()), Some(right.as_ref())])
        }
        hir::ExprKind::RecordConstruct { .. } | hir::ExprKind::Call { .. } => {
            Err(attempt.fail(ExecutionError::integrity("N1 accounted child bound")))
        }
        _ => Ok([None, None]),
    }
}

fn subtree_nodes_accounted(
    attempt: &super::fixture::Attempt<'_>,
    expr: &TypedExpr,
    depth: usize,
) -> Result<usize, ExecutionError> {
    attempt.work(1)?;
    if depth >= 64 {
        return Err(attempt.fail(ExecutionError::integrity("N1 accounted child bound")));
    }
    let mut count = 1usize;
    for child in direct_children_accounted(attempt, expr)?
        .into_iter()
        .flatten()
    {
        count = count
            .checked_add(subtree_nodes_accounted(attempt, child, depth + 1)?)
            .ok_or_else(|| {
                attempt.fail(ExecutionError::integrity("N1 accounted child overflow"))
            })?;
        if count > 64 {
            return Err(attempt.fail(ExecutionError::integrity("N1 accounted child bound")));
        }
    }
    Ok(count)
}

fn clone_expr_accounted(
    attempt: &super::fixture::Attempt<'_>,
    cleanup: &mut super::fixture::CleanupScope<'_, '_>,
    expr: &TypedExpr,
    depth: usize,
) -> Result<TypedExpr, ExecutionError> {
    attempt.work(1)?;
    cleanup.reserve_allocation(1)?; // one expression node's destructor
    #[cfg(test)]
    ACCOUNTED_CLONE_VISITS.with(|visits| visits.set(visits.get() + 1));
    if depth >= 64 {
        return Err(attempt.fail(ExecutionError::integrity("N1 accounted clone depth")));
    }
    let kind = match &expr.kind {
        hir::ExprKind::BoolLiteral(value) => hir::ExprKind::BoolLiteral(*value),
        hir::ExprKind::IntegerLiteral(value) => hir::ExprKind::IntegerLiteral(*value),
        hir::ExprKind::FormedRangeLiteral(value) => hir::ExprKind::FormedRangeLiteral(*value),
        hir::ExprKind::Parameter(id) => hir::ExprKind::Parameter(*id),
        hir::ExprKind::Local(id) => hir::ExprKind::Local(*id),
        hir::ExprKind::CopyFieldRead {
            owner,
            record,
            field,
        } => hir::ExprKind::CopyFieldRead {
            owner: *owner,
            record: *record,
            field: *field,
        },
        hir::ExprKind::RecordConstruct { record, fields } if fields.len() <= 2 => {
            let mut cloned = Vec::new();
            if !fields.is_empty() {
                cleanup.reserve_allocation(1)?;
            }
            attempt.reserve_vec(&mut cloned, fields.len(), cleanup)?;
            for field in fields {
                attempt.work(1)?;
                cloned.push(hir::RecordFieldInit {
                    field: field.field,
                    value: clone_expr_accounted(attempt, cleanup, &field.value, depth + 1)?,
                    span: field.span,
                });
            }
            hir::ExprKind::RecordConstruct {
                record: *record,
                fields: cloned,
            }
        }
        hir::ExprKind::Call {
            function,
            arguments,
        } if arguments.len() <= 2 => {
            let mut cloned = Vec::new();
            if !arguments.is_empty() {
                cleanup.reserve_allocation(1)?;
            }
            attempt.reserve_vec(&mut cloned, arguments.len(), cleanup)?;
            for arg in arguments {
                cloned.push(clone_expr_accounted(attempt, cleanup, arg, depth + 1)?);
            }
            hir::ExprKind::Call {
                function: *function,
                arguments: cloned,
            }
        }
        hir::ExprKind::Binary { op, left, right } => {
            let left_value = clone_expr_accounted(attempt, cleanup, left, depth + 1)?;
            cleanup.reserve_allocation(1)?;
            let left = attempt.try_box(left_value, cleanup)?;
            let right_value = clone_expr_accounted(attempt, cleanup, right, depth + 1)?;
            cleanup.reserve_allocation(1)?;
            let right = attempt.try_box(right_value, cleanup)?;
            hir::ExprKind::Binary {
                op: *op,
                left,
                right,
            }
        }
        _ => return Err(attempt.fail(ExecutionError::integrity("N1 accounted clone shape"))),
    };
    Ok(TypedExpr {
        kind,
        ty: expr.ty,
        span: expr.span,
    })
}

#[cfg(test)]
thread_local! {
    static ACCOUNTED_CLONE_VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn clone_statement_accounted(
    attempt: &super::fixture::Attempt<'_>,
    cleanup: &mut super::fixture::CleanupScope<'_, '_>,
    statement: &Statement,
) -> Result<Statement, ExecutionError> {
    attempt.work(1)?;
    cleanup.reserve_allocation(1)?; // one MIR statement element
    match statement {
        Statement::Let {
            local,
            initializer,
            span,
        } => Ok(Statement::Let {
            local: *local,
            initializer: clone_expr_accounted(attempt, cleanup, initializer, 0)?,
            span: *span,
        }),
        Statement::CopyFieldAssign {
            owner,
            record,
            field,
            owner_span,
            field_span,
            value,
            span,
        } => Ok(Statement::CopyFieldAssign {
            owner: *owner,
            record: *record,
            field: *field,
            owner_span: *owner_span,
            field_span: *field_span,
            value: clone_expr_accounted(attempt, cleanup, value, 0)?,
            span: *span,
        }),
        _ => Err(attempt.fail(ExecutionError::integrity("N1 accounted statement shape"))),
    }
}

fn clone_terminator_accounted(
    attempt: &super::fixture::Attempt<'_>,
    cleanup: &mut super::fixture::CleanupScope<'_, '_>,
    term: &Terminator,
) -> Result<Terminator, ExecutionError> {
    attempt.work(1)?;
    cleanup.reserve_allocation(1)?; // one MIR terminator element
    match term {
        Terminator::Goto { target } => Ok(Terminator::Goto { target: *target }),
        Terminator::Branch {
            condition,
            then_target,
            else_target,
        } => Ok(Terminator::Branch {
            condition: clone_expr_accounted(attempt, cleanup, condition, 0)?,
            then_target: *then_target,
            else_target: *else_target,
        }),
        Terminator::Return { value } => Ok(Terminator::Return {
            value: clone_expr_accounted(attempt, cleanup, value, 0)?,
        }),
        _ => Err(attempt.fail(ExecutionError::integrity("N1 accounted terminator shape"))),
    }
}

fn direct_children(expr: &TypedExpr) -> Result<Vec<&TypedExpr>, ExecutionError> {
    let mut children = Vec::new();
    children
        .try_reserve_exact(2)
        .map_err(|_| ExecutionError::integrity("N1 plan allocation"))?;
    match &expr.kind {
        hir::ExprKind::RecordConstruct { fields, .. } => {
            if fields.len() > 2 {
                return Err(ExecutionError::integrity("N1 plan child bound"));
            }
            children.extend(fields.iter().map(|field| &field.value));
        }
        hir::ExprKind::Call { arguments, .. } => {
            if arguments.len() > 2 {
                return Err(ExecutionError::integrity("N1 plan child bound"));
            }
            children.extend(arguments.iter());
        }
        hir::ExprKind::Binary { left, right, .. } => {
            children.push(left.as_ref());
            children.push(right.as_ref());
        }
        _ => (),
    }
    Ok(children)
}
fn subtree_nodes(expr: &TypedExpr, depth: usize) -> Result<usize, ExecutionError> {
    if depth >= 64 {
        return Err(ExecutionError::integrity("N1 plan child bound"));
    }
    let mut count = 1_usize;
    for child in direct_children(expr)? {
        count = count
            .checked_add(subtree_nodes(child, depth + 1)?)
            .ok_or_else(|| ExecutionError::integrity("N1 plan child overflow"))?;
        if count > 64 {
            return Err(ExecutionError::integrity("N1 plan child bound"));
        }
    }
    Ok(count)
}

/// FA3's static half of an `OP_REACHED` relationship. Dynamic work IDs are
/// supplied by the generated execution and independently checked by replay.
/// These records are proposals from the plan, never a validation seal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ReachRelationship {
    pub(super) operation: u32,
    pub(super) parent_operation: u32,
    pub(super) operand_ordinal: u16,
    pub(super) parent_operand_arity: u16,
    pub(super) continuation_operation: u32,
    pub(super) producer_operation: u32,
    /// The CFG target selected by the producer, when this relationship is a
    /// Goto/Branch successor. Dynamic branch selection is independently checked.
    pub(super) selected_target: Option<BasicBlockId>,
}
const NO_OPERATION: u32 = u32::MAX;
const NO_OPERAND: u16 = u16::MAX;

fn relation_error() -> ExecutionError {
    ExecutionError::integrity("N1 plan reach relationship")
}

/// Proposal only: this deterministic order must be independently reconstructed
/// from the original approved MIR before the plan can be sealed.
pub(super) fn edge_table(plan: &NativePlanV1<'_>) -> Result<Vec<PlanEdge>, ExecutionError> {
    let mut edges = Vec::new();
    edges
        .try_reserve_exact(MAX_CFG_EDGES)
        .map_err(|_| relation_error())?;
    fill_cfg_edges(&plan.functions, &mut edges, || Ok(()))?;
    Ok(edges)
}

// Nine admitted terminators, at most two edges each.
const MAX_CFG_EDGES: usize = 18;

fn fill_cfg_edges(
    functions: &[PlanFunction],
    edges: &mut Vec<PlanEdge>,
    mut charge: impl FnMut() -> Result<(), ExecutionError>,
) -> Result<(), ExecutionError> {
    for function in functions {
        charge()?;
        for block in &function.blocks {
            charge()?;
            let mut add = |target: BasicBlockId, kind: EdgeKind| -> Result<(), ExecutionError> {
                charge()?;
                if edges.len() >= MAX_CFG_EDGES || edges.len() >= edges.capacity() {
                    return Err(relation_error());
                }
                let mut found = false;
                for target_block in &function.blocks {
                    charge()?;
                    if target_block.id == target {
                        found = true;
                        break;
                    }
                }
                if !found {
                    return Err(relation_error());
                }
                edges.push(PlanEdge {
                    id: u32::try_from(edges.len()).map_err(|_| relation_error())?,
                    function: function.id,
                    source: block.id,
                    target,
                    kind,
                });
                Ok(())
            };
            match &block.terminator {
                Terminator::Goto { target } => add(*target, EdgeKind::Goto)?,
                Terminator::Branch {
                    then_target,
                    else_target,
                    ..
                } => {
                    add(*then_target, EdgeKind::BranchTrue)?;
                    add(*else_target, EdgeKind::BranchFalse)?;
                }
                Terminator::Return { .. } => (),
                _ => return Err(relation_error()),
            }
        }
    }
    Ok(())
}

fn edge_table_accounted(
    attempt: &super::fixture::Attempt<'_>,
    cleanup: &mut super::fixture::CleanupScope<'_, '_>,
    functions: &[PlanFunction],
) -> Result<Vec<PlanEdge>, ExecutionError> {
    cleanup.require_attempt(attempt)?;
    let mut count = 0usize;
    for function in functions {
        attempt.work(1)?;
        for block in &function.blocks {
            attempt.work(1)?;
            let outgoing = match &block.terminator {
                Terminator::Goto { .. } => 1,
                Terminator::Branch { .. } => 2,
                Terminator::Return { .. } => 0,
                _ => return Err(relation_error()),
            };
            count = count
                .checked_add(outgoing)
                .filter(|&len| len <= MAX_CFG_EDGES)
                .ok_or_else(relation_error)?;
        }
    }

    let mut edges = Vec::new();
    if count != 0 {
        // Copy rows require one release for the entire allocated buffer.
        cleanup.reserve_allocation(1)?;
        attempt.reserve_vec(&mut edges, count, cleanup)?;
    }
    fill_cfg_edges(functions, &mut edges, || attempt.work(1))?;
    Ok(edges)
}

/// Check the proposed rows in original MIR order, using the admitted
/// contract's closure and a cursor that needs no expected-table allocation.
fn validate_edges_accounted(
    admitted: &super::admit::AdmittedAttempt<'_, '_>,
    edges: &[PlanEdge],
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    let mismatch = || {
        attempt.fail(ExecutionError::integrity(
            "N1 accounted CFG edge correspondence",
        ))
    };
    let contract = admitted.contract();
    let mut cursor = 0;
    for &function in contract.functions() {
        attempt.work(1)?;
        let original = function_accounted(attempt, contract.executable, function)?;
        let blocks = original.blocks();
        let block_count = blocks.len();
        for (source, block) in blocks {
            attempt.work(1)?;
            let mut compare =
                |target: BasicBlockId, kind: EdgeKind| -> Result<(), ExecutionError> {
                    attempt.work(1)?;
                    if cursor >= MAX_CFG_EDGES || target.0 >= block_count {
                        return Err(mismatch());
                    }
                    let expected = PlanEdge {
                        id: cursor as u32,
                        function,
                        source,
                        target,
                        kind,
                    };
                    if edges.get(cursor) != Some(&expected) {
                        return Err(mismatch());
                    }
                    cursor += 1;
                    Ok(())
                };
            match block.terminator() {
                Terminator::Goto { target } => compare(*target, EdgeKind::Goto)?,
                Terminator::Branch {
                    then_target,
                    else_target,
                    ..
                } => {
                    compare(*then_target, EdgeKind::BranchTrue)?;
                    compare(*else_target, EdgeKind::BranchFalse)?;
                }
                Terminator::Return { .. } => (),
                _ => return Err(mismatch()),
            }
        }
    }
    attempt.work(1)?;
    if cursor != edges.len() {
        return Err(mismatch());
    }
    Ok(())
}

/// Return the proposed edge for an already observed branch result. This does
/// not validate that the Bool was actually observed or select an edge itself.
pub(super) fn selected_branch_edge(
    plan: &NativePlanV1<'_>,
    function: FunctionId,
    source: BasicBlockId,
    actual: bool,
) -> Result<PlanEdge, ExecutionError> {
    let kind = if actual {
        EdgeKind::BranchTrue
    } else {
        EdgeKind::BranchFalse
    };
    let mut rows = plan
        .edges
        .iter()
        .copied()
        .filter(|edge| edge.function == function && edge.source == source && edge.kind == kind);
    let edge = rows.next().ok_or_else(relation_error)?;
    if rows.next().is_some() {
        return Err(relation_error());
    }
    Ok(edge)
}

pub(super) fn goto_edge(
    plan: &NativePlanV1<'_>,
    function: FunctionId,
    source: BasicBlockId,
) -> Result<PlanEdge, ExecutionError> {
    let mut rows = plan.edges.iter().copied().filter(|edge| {
        edge.function == function && edge.source == source && edge.kind == EdgeKind::Goto
    });
    let edge = rows.next().ok_or_else(relation_error)?;
    if rows.next().is_some() {
        return Err(relation_error());
    }
    Ok(edge)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct BranchBinding {
    pub(super) condition_color: u16,
    pub(super) if_true: PlanEdge,
    pub(super) if_false: PlanEdge,
}
/// Select an original-MIR Branch's exact observed Bool slot and CFG edges.
/// Only an independently validated plan may reach this emitter-facing helper;
/// actual runtime Bool, selected edge, and event bytes remain replay checks.
pub(super) fn branch_event_binding(
    validated: &ValidatedPlan<'_, '_>,
    operation: usize,
    template_index: usize,
) -> Result<BranchBinding, ExecutionError> {
    let plan = validated.plan();
    let op = plan.operations.get(operation).ok_or_else(relation_error)?;
    if op.role != PlanRole::Terminator || op.children.len() != 1 {
        return Err(relation_error());
    }
    let function = plan.executable.function(op.function)?;
    let (_, block) = function
        .blocks()
        .find(|(id, _)| *id == op.block)
        .ok_or_else(relation_error)?;
    let Terminator::Branch {
        condition,
        then_target,
        else_target,
    } = block.terminator()
    else {
        return Err(relation_error());
    };
    let child = *op.children.first().ok_or_else(relation_error)?;
    let child_op = plan.operations.get(child).ok_or_else(relation_error)?;
    if child_op.expression.as_ref() != Some(condition)
        || operand_relationship(plan, operation, 0)?.operation as usize != child
    {
        return Err(relation_error());
    }
    let child_facts = child_op.facts.as_ref().ok_or_else(relation_error)?;
    let mut sites = child_facts.slots.iter().filter(|slot| {
        slot.operation == child
            && slot.role == SlotRole::ControlValue
            && slot.value_kind == SlotValueKind::Bool
            && slot.nominal_type == 0xffff_fffe
            && slot.color < 16
    });
    let condition_color = sites
        .next()
        .map(|slot| slot.color)
        .ok_or_else(relation_error)?;
    if sites.next().is_some() {
        return Err(relation_error());
    }
    let step = op
        .facts
        .as_ref()
        .and_then(|facts| facts.template.get(template_index))
        .ok_or_else(relation_error)?;
    if step.kind != EventKind::Branch
        || step.subject != EventOperand::SelectedEdge
        || step.payload0
            != (EventOperand::ValueBits {
                slot: condition_color,
                half: 0,
            })
        || step.payload1 != EventOperand::SelectedBlock
    {
        return Err(relation_error());
    }
    let if_true = selected_branch_edge(plan, op.function, op.block, true)?;
    let if_false = selected_branch_edge(plan, op.function, op.block, false)?;
    if if_true.target != *then_target
        || if_false.target != *else_target
        || if_true.id == if_false.id
    {
        return Err(relation_error());
    }
    Ok(BranchBinding {
        condition_color,
        if_true,
        if_false,
    })
}
fn operation_id(plan: &NativePlanV1<'_>, index: usize) -> Result<u32, ExecutionError> {
    if plan.operations.len() > 64 || plan.operations.get(index).is_none() {
        return Err(relation_error());
    }
    u32::try_from(index).map_err(|_| relation_error())
}
fn entry_operation(plan: &NativePlanV1<'_>, function: FunctionId) -> Result<usize, ExecutionError> {
    let mut matches = plan
        .operations
        .iter()
        .enumerate()
        .filter(|(_, op)| op.function == function && op.role == PlanRole::Entry);
    let first = matches
        .next()
        .map(|(index, _)| index)
        .ok_or_else(relation_error)?;
    if matches.next().is_some() {
        return Err(relation_error());
    }
    Ok(first)
}
fn block_first(
    plan: &NativePlanV1<'_>,
    function: FunctionId,
    block: BasicBlockId,
) -> Result<usize, ExecutionError> {
    let block = plan
        .functions
        .iter()
        .find(|item| item.id == function)
        .and_then(|item| item.blocks.iter().find(|item| item.id == block))
        .ok_or_else(relation_error)?;
    let role = if block.statements.is_empty() {
        PlanRole::Terminator
    } else {
        PlanRole::Statement
    };
    let mut matches = plan.operations.iter().enumerate().filter(|(_, op)| {
        op.function == function && op.block == block.id && op.statement == 0 && op.role == role
    });
    let first = matches
        .next()
        .map(|(index, _)| index)
        .ok_or_else(relation_error)?;
    if matches.next().is_some() {
        return Err(relation_error());
    }
    Ok(first)
}

pub(super) fn root_relationship(
    plan: &NativePlanV1<'_>,
) -> Result<ReachRelationship, ExecutionError> {
    let operation = operation_id(plan, entry_operation(plan, plan.root)?)?;
    Ok(ReachRelationship {
        operation,
        parent_operation: NO_OPERATION,
        operand_ordinal: NO_OPERAND,
        parent_operand_arity: 0,
        continuation_operation: NO_OPERATION,
        producer_operation: NO_OPERATION,
        selected_target: None,
    })
}

/// A direct operand is indexed in MIR written order, including a skipped
/// operand in the parent's complete arity. No task-stack order is consulted.
pub(super) fn operand_relationship(
    plan: &NativePlanV1<'_>,
    parent: usize,
    ordinal: usize,
) -> Result<ReachRelationship, ExecutionError> {
    let parent_id = operation_id(plan, parent)?;
    let operation = plan.operations.get(parent).ok_or_else(relation_error)?;
    let arity = match operation.role {
        PlanRole::Entry => 0,
        PlanRole::Statement => 1,
        PlanRole::Terminator => {
            let block = plan
                .functions
                .iter()
                .find(|f| f.id == operation.function)
                .and_then(|f| f.blocks.iter().find(|b| b.id == operation.block))
                .ok_or_else(relation_error)?;
            match &block.terminator {
                Terminator::Goto { .. } => 0,
                Terminator::Branch { .. } | Terminator::Return { .. } => 1,
                _ => return Err(relation_error()),
            }
        }
        PlanRole::Expression => {
            let expression = operation.expression.as_ref().ok_or_else(relation_error)?;
            match &expression.kind {
                hir::ExprKind::RecordConstruct { fields, .. } => fields.len(),
                hir::ExprKind::Call { arguments, .. } => arguments.len(),
                hir::ExprKind::Binary { .. } => 2,
                hir::ExprKind::BoolLiteral(_)
                | hir::ExprKind::IntegerLiteral(_)
                | hir::ExprKind::FormedRangeLiteral(_)
                | hir::ExprKind::Parameter(_)
                | hir::ExprKind::Local(_)
                | hir::ExprKind::CopyFieldRead { .. } => 0,
                _ => return Err(relation_error()),
            }
        }
    };
    if arity > 2 || operation.children.len() != arity || ordinal >= arity {
        return Err(relation_error());
    }
    let child = *operation.children.get(ordinal).ok_or_else(relation_error)?;
    let child_id = operation_id(plan, child)?;
    let child_op = plan.operations.get(child).ok_or_else(relation_error)?;
    if child_op.role != PlanRole::Expression
        || child_op.function != operation.function
        || child_op.block != operation.block
        || child_op.statement != operation.statement
    {
        return Err(relation_error());
    }
    Ok(ReachRelationship {
        operation: child_id,
        parent_operation: parent_id,
        operand_ordinal: u16::try_from(ordinal).map_err(|_| relation_error())?,
        parent_operand_arity: u16::try_from(arity).map_err(|_| relation_error())?,
        continuation_operation: parent_id,
        producer_operation: parent_id,
        selected_target: None,
    })
}

/// Derive first-body, sequential, CFG-target, or callee-entry containment.
/// `selected_target` must be the replay-validated actual Branch edge when the
/// producer is a Branch; passing an arbitrary edge here proves nothing about
/// the branch's observed Bool. Original-MIR correspondence and the dynamic
/// selected edge require independent validation before any seal can be made.
pub(super) fn contained_relationship(
    plan: &NativePlanV1<'_>,
    parent: usize,
    producer: usize,
    child: usize,
    selected_target: Option<BasicBlockId>,
) -> Result<ReachRelationship, ExecutionError> {
    let parent_id = operation_id(plan, parent)?;
    let producer_id = operation_id(plan, producer)?;
    let child_id = operation_id(plan, child)?;
    let parent_op = &plan.operations[parent];
    let producer_op = &plan.operations[producer];
    let child_op = &plan.operations[child];
    if parent_op.role == PlanRole::Expression && parent == producer {
        let expression = parent_op.expression.as_ref().ok_or_else(relation_error)?;
        let hir::ExprKind::Call { function, .. } = &expression.kind else {
            return Err(relation_error());
        };
        if selected_target.is_some()
            || child_op.role != PlanRole::Entry
            || child_op.function != *function
            || entry_operation(plan, *function)? != child
        {
            return Err(relation_error());
        }
    } else {
        if parent_op.role != PlanRole::Entry
            || entry_operation(plan, parent_op.function)? != parent
            || producer_op.function != parent_op.function
            || child_op.function != parent_op.function
        {
            return Err(relation_error());
        }
        let expected = match producer_op.role {
            PlanRole::Entry if producer == parent && selected_target.is_none() => {
                let function = plan
                    .functions
                    .iter()
                    .find(|f| f.id == parent_op.function)
                    .ok_or_else(relation_error)?;
                block_first(plan, function.id, function.entry)?
            }
            PlanRole::Statement if selected_target.is_none() => {
                let block = plan
                    .functions
                    .iter()
                    .find(|f| f.id == producer_op.function)
                    .and_then(|f| f.blocks.iter().find(|b| b.id == producer_op.block))
                    .ok_or_else(relation_error)?;
                if producer_op.statement >= block.statements.len() {
                    return Err(relation_error());
                }
                let next = producer_op
                    .statement
                    .checked_add(1)
                    .ok_or_else(relation_error)?;
                let role = if next < block.statements.len() {
                    PlanRole::Statement
                } else {
                    PlanRole::Terminator
                };
                let mut matches = plan.operations.iter().enumerate().filter(|(_, op)| {
                    op.function == producer_op.function
                        && op.block == producer_op.block
                        && op.statement == next
                        && op.role == role
                });
                let first = matches
                    .next()
                    .map(|(index, _)| index)
                    .ok_or_else(relation_error)?;
                if matches.next().is_some() {
                    return Err(relation_error());
                }
                first
            }
            PlanRole::Terminator => {
                let block = plan
                    .functions
                    .iter()
                    .find(|f| f.id == producer_op.function)
                    .and_then(|f| f.blocks.iter().find(|b| b.id == producer_op.block))
                    .ok_or_else(relation_error)?;
                let target = match &block.terminator {
                    Terminator::Goto { target }
                        if selected_target.is_none() || selected_target == Some(*target) =>
                    {
                        *target
                    }
                    Terminator::Branch {
                        then_target,
                        else_target,
                        ..
                    } => {
                        let target = selected_target.ok_or_else(relation_error)?;
                        if target != *then_target && target != *else_target {
                            return Err(relation_error());
                        }
                        target
                    }
                    _ => return Err(relation_error()),
                };
                block_first(plan, producer_op.function, target)?
            }
            _ => return Err(relation_error()),
        };
        if expected != child {
            return Err(relation_error());
        }
    }
    Ok(ReachRelationship {
        operation: child_id,
        parent_operation: parent_id,
        operand_ordinal: NO_OPERAND,
        parent_operand_arity: 0,
        continuation_operation: parent_id,
        producer_operation: producer_id,
        selected_target,
    })
}

/// Enumerate the bounded static relationships of every admitted operation.
/// The upper bound 128 exceeds the admitted maximum of 73: one root, up to
/// 23 expression operands, three first-body edges, five sequential edges,
/// eighteen branch/Goto edges, and 23 call-entry edges. A distinct independently
/// derived table and complete occurrence proof remain mandatory for validation.
pub(super) fn relationship_table(
    plan: &NativePlanV1<'_>,
) -> Result<Vec<ReachRelationship>, ExecutionError> {
    const LIMIT: usize = 128;
    let mut rows = Vec::new();
    rows.try_reserve_exact(LIMIT)
        .map_err(|_| relation_error())?;
    fn add(
        rows: &mut Vec<ReachRelationship>,
        row: ReachRelationship,
    ) -> Result<(), ExecutionError> {
        if rows.len() >= LIMIT || rows.contains(&row) {
            return Err(relation_error());
        }
        rows.push(row);
        Ok(())
    }
    add(&mut rows, root_relationship(plan)?)?;
    for (index, operation) in plan.operations.iter().enumerate() {
        for ordinal in 0..operation.children.len() {
            add(&mut rows, operand_relationship(plan, index, ordinal)?)?;
        }
        match operation.role {
            PlanRole::Entry => {
                let function = plan
                    .functions
                    .iter()
                    .find(|f| f.id == operation.function)
                    .ok_or_else(relation_error)?;
                let first = block_first(plan, function.id, function.entry)?;
                add(
                    &mut rows,
                    contained_relationship(plan, index, index, first, None)?,
                )?;
            }
            PlanRole::Statement => {
                let parent = entry_operation(plan, operation.function)?;
                let block = plan
                    .functions
                    .iter()
                    .find(|f| f.id == operation.function)
                    .and_then(|f| f.blocks.iter().find(|b| b.id == operation.block))
                    .ok_or_else(relation_error)?;
                let next = operation
                    .statement
                    .checked_add(1)
                    .ok_or_else(relation_error)?;
                let role = if next < block.statements.len() {
                    PlanRole::Statement
                } else {
                    PlanRole::Terminator
                };
                let mut matches = plan.operations.iter().enumerate().filter(|(_, op)| {
                    op.function == operation.function
                        && op.block == operation.block
                        && op.statement == next
                        && op.role == role
                });
                let child = matches.next().map(|(n, _)| n).ok_or_else(relation_error)?;
                if matches.next().is_some() {
                    return Err(relation_error());
                }
                add(
                    &mut rows,
                    contained_relationship(plan, parent, index, child, None)?,
                )?;
            }
            PlanRole::Terminator => {
                let parent = entry_operation(plan, operation.function)?;
                let block = plan
                    .functions
                    .iter()
                    .find(|f| f.id == operation.function)
                    .and_then(|f| f.blocks.iter().find(|b| b.id == operation.block))
                    .ok_or_else(relation_error)?;
                let targets: &[BasicBlockId] = match &block.terminator {
                    Terminator::Goto { target } => std::slice::from_ref(target),
                    Terminator::Branch {
                        then_target,
                        else_target,
                        ..
                    } => {
                        for target in [*then_target, *else_target] {
                            let child = block_first(plan, operation.function, target)?;
                            add(
                                &mut rows,
                                contained_relationship(plan, parent, index, child, Some(target))?,
                            )?;
                        }
                        &[]
                    }
                    Terminator::Return { .. } => &[],
                    _ => return Err(relation_error()),
                };
                for &target in targets {
                    let child = block_first(plan, operation.function, target)?;
                    add(
                        &mut rows,
                        contained_relationship(plan, parent, index, child, Some(target))?,
                    )?;
                }
            }
            PlanRole::Expression => {
                if let Some(TypedExpr {
                    kind: hir::ExprKind::Call { function, .. },
                    ..
                }) = &operation.expression
                {
                    let child = entry_operation(plan, *function)?;
                    add(
                        &mut rows,
                        contained_relationship(plan, index, index, child, None)?,
                    )?;
                }
            }
        }
    }
    Ok(rows)
}

/// Re-derive a particular proposed row and require exact membership. This
/// guards lowering against a substituted table row; it does not independently
/// prove original-MIR correspondence, plan sealing, or actual branch choice.
pub(super) fn relationship_matches(plan: &NativePlanV1<'_>, row: ReachRelationship) -> bool {
    if plan
        .relationships
        .iter()
        .filter(|candidate| **candidate == row)
        .count()
        != 1
    {
        return false;
    }
    let proposed = if row.parent_operation == NO_OPERATION {
        root_relationship(plan)
    } else if row.operand_ordinal != NO_OPERAND {
        operand_relationship(
            plan,
            row.parent_operation as usize,
            usize::from(row.operand_ordinal),
        )
    } else {
        contained_relationship(
            plan,
            row.parent_operation as usize,
            row.producer_operation as usize,
            row.operation as usize,
            row.selected_target,
        )
    };
    matches!(proposed, Ok(expected) if expected == row)
}

/// Necessary FA3 static completion check for one previously selected incoming
/// reach relationship. This cannot establish a dynamic parent is still open,
/// a fresh work ID exists, a Bool selected this edge, or the result slot and
/// disposition match the operation's semantic execution; independent replay
/// and the complete plan validator must prove all of those facts.
pub(super) fn completion_matches(
    plan: &NativePlanV1<'_>,
    operation: usize,
    incoming: ReachRelationship,
    completion: Completion,
) -> bool {
    let Ok(operation_id) = operation_id(plan, operation) else {
        return false;
    };
    if incoming.operation != operation_id
        || !relationship_matches(plan, incoming)
        || completion.result_slot.is_some_and(|slot| slot >= 16)
    {
        return false;
    }
    match completion.target {
        CompletionTarget::ResumeParent { parent_operation } => {
            parent_operation != NO_OPERATION && parent_operation == incoming.parent_operation
        }
        CompletionTarget::Fresh { relationship } => {
            relationship_matches(plan, relationship)
                && relationship.producer_operation == operation_id
                && relationship.parent_operation != NO_OPERATION
                && relationship.parent_operation == incoming.parent_operation
                && relationship.operand_ordinal == NO_OPERAND
                && relationship.parent_operand_arity == 0
        }
        CompletionTarget::NoSuccessor => {
            incoming.parent_operation == NO_OPERATION
                && root_relationship(plan).is_ok_and(|root| root == incoming)
        }
    }
}

/// Derive the lawful `short` left-literal template directly from the approved
/// And operand and independently modeled short liveness. This only fills that
/// one operation; all other templates, limits, dynamic histories and the
/// independent complete plan proof remain prerequisites for a seal.
fn template_base(
    kind: EventKind,
    condition: EventCondition,
    subject: EventOperand,
    payload0: EventOperand,
    payload1: EventOperand,
) -> TemplateStep {
    TemplateStep {
        kind,
        condition,
        cut: None,
        child: None,
        suspension_reason: None,
        completion: None,
        source_slot: None,
        destination_slot: None,
        transfer: None,
        slot_action: None,
        mask_before: 0,
        mask_after: 0,
        activation: EventOperand::ActivationId,
        subject,
        payload0,
        payload1,
        growth_component: None,
        success_target: ExitTarget::Return,
        failure_target: ExitTarget::Return,
        detail: 0,
    }
}
fn pack32(left: EventOperand, right: EventOperand) -> EventOperand {
    EventOperand::Pack32(Box::new(left), Box::new(right))
}

/// Allocation and row construction shared by the retained proposal and the
/// scoped compute template builders. An accounted caller owns the returned
/// vectors and nested boxes until the cleanup scope proves their destruction.
pub(super) enum TemplateAssembly<'scope, 'attempt, 'request> {
    Retained,
    Accounted {
        attempt: &'attempt super::Attempt<'request>,
        cleanup: &'scope mut super::CleanupScope<'attempt, 'request>,
    },
}

impl TemplateAssembly<'_, '_, '_> {
    #[track_caller]
    pub(super) fn work(&self, units: usize) -> Result<(), ExecutionError> {
        match self {
            Self::Retained => Ok(()),
            Self::Accounted { attempt, .. } => attempt.work(units),
        }
    }

    fn source_function<'a>(
        &self,
        executable: &'a CheckedExecutable,
        function: FunctionId,
    ) -> Result<&'a crate::mir::MirFunction, ExecutionError> {
        match self {
            Self::Retained => executable.function(function),
            Self::Accounted { attempt, .. } => function_accounted(attempt, executable, function),
        }
    }

    pub(super) fn rows<T>(&mut self, capacity: usize) -> Result<Vec<T>, ExecutionError> {
        let mut rows = Vec::new();
        match self {
            Self::Retained => rows
                .try_reserve_exact(capacity)
                .map_err(|_| relation_error())?,
            Self::Accounted { attempt, cleanup } => {
                cleanup.reserve_allocation(1)?;
                attempt.reserve_vec(&mut rows, capacity, cleanup)?;
            }
        }
        Ok(rows)
    }

    fn boxed(&mut self, operand: EventOperand) -> Result<Box<EventOperand>, ExecutionError> {
        match self {
            Self::Retained => Ok(Box::new(operand)),
            Self::Accounted { attempt, cleanup } => {
                cleanup.reserve_allocation(1)?;
                attempt.try_box(operand, cleanup)
            }
        }
    }

    pub(super) fn pair(
        &mut self,
        a: EventOperand,
        b: EventOperand,
    ) -> Result<EventOperand, ExecutionError> {
        self.work(1)?;
        Ok(EventOperand::Pack32(self.boxed(a)?, self.boxed(b)?))
    }

    fn triple(
        &mut self,
        a: EventOperand,
        b: EventOperand,
        c: EventOperand,
    ) -> Result<EventOperand, ExecutionError> {
        self.work(1)?;
        Ok(EventOperand::Pack32_16_16(
            self.boxed(a)?,
            self.boxed(b)?,
            self.boxed(c)?,
        ))
    }
}

fn finish_template(template: &mut [TemplateStep]) {
    let len = template.len();
    for index in 0..len {
        let next = if index + 1 == len {
            ExitTarget::Return
        } else {
            ExitTarget::Continue(index + 1)
        };
        template[index].success_target = next;
        template[index].failure_target = if template[index].kind == EventKind::Cut {
            ExitTarget::LimitUnwind
        } else {
            next
        };
    }
    // FA3 records selected work even when its preceding fuel cut fails.
    if len >= 2
        && template[0].cut == Some(CutKind::Fuel)
        && template[1].kind == EventKind::OpReached
    {
        template[0].failure_target = ExitTarget::Continue(1);
        template[1].failure_target = ExitTarget::LimitUnwind;
    }
}

pub(super) fn populate_short_left_literal(
    plan: &mut NativePlanV1<'_>,
) -> Result<(), ExecutionError> {
    use crate::{ast::BinaryOp, hir::ExprKind};
    super::validate::structural(plan)?;
    super::validate::relationships(plan)?;
    super::validate::edges(plan)?;
    if plan.root.0 != 4 {
        return Err(relation_error());
    }
    let mut matches = plan.operations.iter().enumerate().filter(|(_, op)| {
        op.function == plan.root
            && matches!(
                op.expression.as_ref().map(|expr| &expr.kind),
                Some(ExprKind::Binary {
                    op: BinaryOp::And,
                    ..
                })
            )
    });
    let and = matches
        .next()
        .map(|(index, _)| index)
        .ok_or_else(relation_error)?;
    if matches.next().is_some() {
        return Err(relation_error());
    }
    let reach = operand_relationship(plan, and, 0)?;
    let literal = usize::try_from(reach.operation).map_err(|_| relation_error())?;
    let operation = plan.operations.get(literal).ok_or_else(relation_error)?;
    if !matches!(
        operation.expression.as_ref().map(|expr| &expr.kind),
        Some(ExprKind::BoolLiteral(false))
    ) || !operation.children.is_empty()
        || reach.parent_operand_arity != 2
        || operation.facts.is_some()
    {
        return Err(relation_error());
    }
    let function = operation.function;
    let color = {
        let proof = super::liveness::validate_short_liveness(plan).map_err(|_| relation_error())?;
        let mut sites = proof
            .sites()
            .iter()
            .zip(proof.colors())
            .filter(|(site, _)| {
                site.key.operation as usize == literal
                    && site.key.within_operation == 0
                    && site.role == super::liveness::SiteRole::ControlValue
            });
        let color = *sites
            .next()
            .map(|(_, color)| color)
            .ok_or_else(relation_error)?;
        if sites.next().is_some() {
            return Err(relation_error());
        }
        color
    };
    let subject = u32::try_from(literal).map_err(|_| relation_error())?;
    let mut exits = Vec::new();
    exits.try_reserve_exact(2).map_err(|_| relation_error())?;
    exits.push(LifetimeExit {
        path: LifetimePath::Normal,
        operation: and,
        kind: LifetimeExitKind::Vacant,
    });
    exits.push(LifetimeExit {
        path: LifetimePath::ForcedRhsControl,
        operation: and,
        kind: LifetimeExitKind::Vacant,
    });
    let mut slots = Vec::new();
    slots.try_reserve_exact(1).map_err(|_| relation_error())?;
    slots.push(SlotSite {
        operation: literal,
        role: SlotRole::ControlValue,
        subject,
        owner_function: function,
        value_kind: SlotValueKind::Bool,
        nominal_type: 0xffff_fffe,
        activation: ActivationSource::Current,
        generation: GenerationRule::FirstForSemanticIdentity,
        color,
        exits,
    });
    let mut template = Vec::new();
    template
        .try_reserve_exact(7)
        .map_err(|_| relation_error())?;
    let mut fuel = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(1),
        EventOperand::CurrentFuel,
        EventOperand::AttemptedFuel,
    );
    fuel.cut = Some(CutKind::Fuel);
    template.push(fuel);
    // Work was selected even if its fuel cut fails. The cut may precede this
    // record, but failure cannot suppress the selected work's FA3 identity.
    template.push(template_base(
        EventKind::OpReached,
        EventCondition::Always,
        EventOperand::WorkId,
        EventOperand::Pack32_16_16(
            Box::new(EventOperand::ParentWorkId),
            Box::new(EventOperand::Constant(0)),
            Box::new(EventOperand::Constant(2)),
        ),
        pack32(
            EventOperand::ContinuationOperation,
            EventOperand::ProducerOperation,
        ),
    ));
    let mut depth = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(3),
        EventOperand::PriorExpressionDepth,
        EventOperand::ExpressionDepth,
    );
    depth.cut = Some(CutKind::ExpressionDepth);
    template.push(depth);
    let mut storage = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(4),
        EventOperand::CurrentStorage,
        EventOperand::AttemptedStorage,
    );
    storage.cut = Some(CutKind::LogicalStorage);
    template.push(storage);
    let mut reserve = template_base(
        EventKind::SlotWrite,
        EventCondition::OnSuccess,
        EventOperand::Constant(u64::from(color) | (1_u64 << 16)),
        EventOperand::Pack32_16_16(
            Box::new(EventOperand::NextSlotGeneration(color)),
            Box::new(EventOperand::Constant(9)),
            Box::new(EventOperand::Constant(1)),
        ),
        pack32(
            EventOperand::Constant(u64::from(subject)),
            EventOperand::Constant(0xffff_fffe),
        ),
    );
    reserve.destination_slot = Some(color);
    reserve.slot_action = Some(SlotAction::Reserve);
    template.push(reserve);
    let mut available = template_base(
        EventKind::SlotWrite,
        EventCondition::OnSuccess,
        EventOperand::Constant(u64::from(color) | (3_u64 << 16)),
        EventOperand::Constant(0),
        EventOperand::Constant(0),
    );
    available.destination_slot = Some(color);
    available.slot_action = Some(SlotAction::Available);
    template.push(available);
    let mut complete = template_base(
        EventKind::OpComplete,
        EventCondition::OnSuccess,
        EventOperand::WorkId,
        pack32(
            EventOperand::Constant(1),
            EventOperand::Constant(u64::from(color)),
        ),
        pack32(
            EventOperand::ParentWorkId,
            EventOperand::Constant(u64::from(reach.parent_operation)),
        ),
    );
    complete.completion = Some(Completion {
        disposition: CompletionDisposition::Value,
        result_slot: Some(color),
        target: CompletionTarget::ResumeParent {
            parent_operation: reach.parent_operation,
        },
    });
    template.push(complete);
    finish_template(&mut template);
    plan.operations[literal].facts = Some(OperationFacts {
        fuel_charge: 1,
        structural_depth: 2,
        continuation: Some(and),
        slots,
        template,
        responsibility: Responsibility::Generated,
    });
    Ok(())
}

/// Derive the normal `short` And operation's eleven-step EV2 template. The
/// deliberate unlawful-RHS control remains a separate fault path, not a
/// justification for authorizing a reached RHS in the normal plan.
pub(super) fn populate_short_and(plan: &mut NativePlanV1<'_>) -> Result<(), ExecutionError> {
    use crate::{ast::BinaryOp, hir::ExprKind};
    super::validate::structural(plan)?;
    super::validate::relationships(plan)?;
    super::validate::edges(plan)?;
    if plan.root.0 != 4 {
        return Err(relation_error());
    }
    let mut matches = plan.operations.iter().enumerate().filter(|(_, op)| {
        op.function == plan.root
            && matches!(
                op.expression.as_ref().map(|expr| &expr.kind),
                Some(ExprKind::Binary {
                    op: BinaryOp::And,
                    ..
                })
            )
    });
    let and = matches
        .next()
        .map(|(index, _)| index)
        .ok_or_else(relation_error)?;
    if matches.next().is_some() {
        return Err(relation_error());
    }
    let operation = &plan.operations[and];
    if operation.facts.is_some() || operation.children.len() != 2 {
        return Err(relation_error());
    }
    let function = operation.function;
    let lhs = operation.children[0];
    let rhs = operation.children[1];
    if !matches!(
        plan.operations
            .get(lhs)
            .and_then(|op| op.expression.as_ref())
            .map(|expr| &expr.kind),
        Some(ExprKind::BoolLiteral(false))
    ) || !matches!(
        plan.operations
            .get(rhs)
            .and_then(|op| op.expression.as_ref())
            .map(|expr| &expr.kind),
        Some(ExprKind::Binary {
            op: BinaryOp::Equal,
            ..
        })
    ) {
        return Err(relation_error());
    }
    let mut parents = plan
        .relationships
        .iter()
        .filter(|row| row.operation as usize == and && row.operand_ordinal != NO_OPERAND);
    let incoming = *parents.next().ok_or_else(relation_error)?;
    if parents.next().is_some()
        || incoming.parent_operand_arity != 1
        || incoming.operand_ordinal != 0
        || !relationship_matches(plan, incoming)
    {
        return Err(relation_error());
    }
    let return_op = incoming.parent_operation as usize;
    if plan.operations.get(return_op).map(|op| op.role) != Some(PlanRole::Terminator) {
        return Err(relation_error());
    }
    let left = operand_relationship(plan, and, 0)?;
    let right = operand_relationship(plan, and, 1)?;
    if left.operation as usize != lhs
        || right.operation as usize != rhs
        || left.parent_operand_arity != 2
    {
        return Err(relation_error());
    }
    let (control_color, result_color) = {
        let proof = super::liveness::validate_short_liveness(plan).map_err(|_| relation_error())?;
        let color =
            |operation: usize, role: super::liveness::SiteRole| -> Result<u16, ExecutionError> {
                let mut rows = proof
                    .sites()
                    .iter()
                    .zip(proof.colors())
                    .filter(|(site, _)| {
                        site.key.operation as usize == operation
                            && site.key.within_operation == 0
                            && site.role == role
                    });
                let value = *rows
                    .next()
                    .map(|(_, color)| color)
                    .ok_or_else(relation_error)?;
                if rows.next().is_some() {
                    return Err(relation_error());
                }
                Ok(value)
            };
        (
            color(lhs, super::liveness::SiteRole::ControlValue)?,
            color(and, super::liveness::SiteRole::Expression)?,
        )
    };
    let geometry_limits = super::geometry::ShortLimits {
        fuel: 4,
        call_depth: 2,
        expression_depth: 2,
        storage: 544,
    };
    let (book, outcome, _) =
        super::geometry::short_trace(plan, geometry_limits).map_err(|_| relation_error())?;
    if outcome != super::geometry::ShortOutcome::ReturnedFalse
        || book
            .rows()
            .iter()
            .filter(|cut| {
                cut.operation == and
                    && cut.publication == Publication::Task
                    && cut.components.len() == 1
                    && cut.components[0].vector == GeometryVector::Tasks
                    && cut.components[0].grows
            })
            .count()
            != 1
        || book
            .rows()
            .iter()
            .filter(|cut| cut.operation == and && cut.publication == Publication::Value)
            .count()
            != 1
    {
        return Err(relation_error());
    }
    let and_id = u32::try_from(and).map_err(|_| relation_error())?;
    let mut exits = Vec::new();
    exits.try_reserve_exact(1).map_err(|_| relation_error())?;
    exits.push(LifetimeExit {
        path: LifetimePath::Normal,
        operation: return_op,
        kind: LifetimeExitKind::Vacant,
    });
    let mut slots = Vec::new();
    slots.try_reserve_exact(1).map_err(|_| relation_error())?;
    slots.push(SlotSite {
        operation: and,
        role: SlotRole::Expression,
        subject: and_id,
        owner_function: function,
        value_kind: SlotValueKind::Bool,
        nominal_type: 0xffff_fffe,
        activation: ActivationSource::Current,
        generation: GenerationRule::FirstForSemanticIdentity,
        color: result_color,
        exits,
    });
    let mut template = Vec::new();
    template
        .try_reserve_exact(11)
        .map_err(|_| relation_error())?;
    let mut fuel = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(1),
        EventOperand::CurrentFuel,
        EventOperand::AttemptedFuel,
    );
    fuel.cut = Some(CutKind::Fuel);
    template.push(fuel);
    template.push(template_base(
        EventKind::OpReached,
        EventCondition::Always,
        EventOperand::WorkId,
        EventOperand::Pack32_16_16(
            Box::new(EventOperand::ParentWorkId),
            Box::new(EventOperand::Constant(0)),
            Box::new(EventOperand::Constant(1)),
        ),
        pack32(
            EventOperand::ContinuationOperation,
            EventOperand::ProducerOperation,
        ),
    ));
    let mut depth = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(3),
        EventOperand::PriorExpressionDepth,
        EventOperand::ExpressionDepth,
    );
    depth.cut = Some(CutKind::ExpressionDepth);
    template.push(depth);
    let mut task = template_base(
        EventKind::Cut,
        EventCondition::OnGrowth,
        EventOperand::Constant(4),
        EventOperand::CurrentStorage,
        EventOperand::AttemptedStorage,
    );
    task.cut = Some(CutKind::LogicalStorage);
    task.growth_component = Some(0);
    template.push(task);
    let mut suspend = template_base(
        EventKind::OpSuspend,
        EventCondition::OnSuccess,
        EventOperand::WorkId,
        pack32(
            EventOperand::ChildWorkId,
            EventOperand::Constant(u64::from(left.operation)),
        ),
        pack32(
            EventOperand::Constant(u64::from(and_id)),
            EventOperand::Constant(3),
        ),
    );
    suspend.child = Some(lhs);
    suspend.suspension_reason = Some(SuspensionReason::Control);
    template.push(suspend);
    let mut vacate = template_base(
        EventKind::SlotWrite,
        EventCondition::OnBranchFalse,
        EventOperand::Constant(u64::from(control_color) | (4_u64 << 16)),
        EventOperand::Constant(0),
        EventOperand::Constant(0),
    );
    vacate.source_slot = Some(control_color);
    vacate.slot_action = Some(SlotAction::Vacate);
    template.push(vacate);
    template.push(template_base(
        EventKind::ShortCircuit,
        EventCondition::OnBranchFalse,
        EventOperand::Constant(u64::from(right.operation)),
        EventOperand::Constant(0),
        EventOperand::Constant(u64::from(incoming.parent_operation)),
    ));
    let mut storage = template_base(
        EventKind::Cut,
        EventCondition::OnBranchFalse,
        EventOperand::Constant(4),
        EventOperand::CurrentStorage,
        EventOperand::AttemptedStorage,
    );
    storage.cut = Some(CutKind::LogicalStorage);
    template.push(storage);
    let mut reserve = template_base(
        EventKind::SlotWrite,
        EventCondition::OnSuccess,
        EventOperand::Constant(u64::from(result_color) | (1_u64 << 16)),
        EventOperand::Pack32_16_16(
            Box::new(EventOperand::NextSlotGeneration(result_color)),
            Box::new(EventOperand::Constant(3)),
            Box::new(EventOperand::Constant(1)),
        ),
        pack32(
            EventOperand::Constant(u64::from(and_id)),
            EventOperand::Constant(0xffff_fffe),
        ),
    );
    reserve.destination_slot = Some(result_color);
    reserve.slot_action = Some(SlotAction::Reserve);
    template.push(reserve);
    let mut available = template_base(
        EventKind::SlotWrite,
        EventCondition::OnSuccess,
        EventOperand::Constant(u64::from(result_color) | (3_u64 << 16)),
        EventOperand::Constant(0),
        EventOperand::Constant(0),
    );
    available.destination_slot = Some(result_color);
    available.slot_action = Some(SlotAction::Available);
    template.push(available);
    let mut complete = template_base(
        EventKind::OpComplete,
        EventCondition::OnSuccess,
        EventOperand::WorkId,
        pack32(
            EventOperand::Constant(1),
            EventOperand::Constant(u64::from(result_color)),
        ),
        pack32(
            EventOperand::ParentWorkId,
            EventOperand::Constant(u64::from(incoming.parent_operation)),
        ),
    );
    complete.completion = Some(Completion {
        disposition: CompletionDisposition::Value,
        result_slot: Some(result_color),
        target: CompletionTarget::ResumeParent {
            parent_operation: incoming.parent_operation,
        },
    });
    template.push(complete);
    finish_template(&mut template);
    plan.operations[and].facts = Some(OperationFacts {
        fuel_charge: 1,
        structural_depth: 1,
        continuation: Some(return_op),
        slots,
        template,
        responsibility: Responsibility::Generated,
    });
    Ok(())
}

/// Describe the structurally admitted And→RHS suspension directly from the
/// approved MIR. The fixed false operand never takes this edge lawfully; this
/// structural descriptor is not a claim that the right child was reached or
/// a normal-plan template entry.
pub(super) fn short_rhs_structural_suspend(
    validated: &ValidatedPlan<'_, '_>,
    and: usize,
) -> Result<TemplateStep, ExecutionError> {
    use crate::{ast::BinaryOp, hir::ExprKind};
    let plan = validated.plan();
    if plan.root.0 != 4 {
        return Err(relation_error());
    }
    let operation = plan.operations.get(and).ok_or_else(relation_error)?;
    let Some(ExprKind::Binary {
        op: BinaryOp::And,
        left,
        right,
    }) = operation.expression.as_ref().map(|e| &e.kind)
    else {
        return Err(relation_error());
    };
    if !matches!(&left.kind, ExprKind::BoolLiteral(false))
        || !matches!(
            &right.kind,
            ExprKind::Binary {
                op: BinaryOp::Equal,
                ..
            }
        )
        || operation.children.len() != 2
    {
        return Err(relation_error());
    }
    let relationship = operand_relationship(plan, and, 1)?;
    if relationship.parent_operand_arity != 2
        || relationship.operand_ordinal != 1
        || !relationship_matches(plan, relationship)
    {
        return Err(relation_error());
    }
    let rhs = usize::try_from(relationship.operation).map_err(|_| relation_error())?;
    if operation.children[1] != rhs {
        return Err(relation_error());
    }
    let mut step = template_base(
        EventKind::OpSuspend,
        EventCondition::OnSuccess,
        EventOperand::WorkId,
        pack32(
            EventOperand::ChildWorkId,
            EventOperand::Constant(u64::from(relationship.operation)),
        ),
        pack32(
            EventOperand::Constant(u64::try_from(and).map_err(|_| relation_error())?),
            EventOperand::Constant(3),
        ),
    );
    step.child = Some(rhs);
    step.suspension_reason = Some(SuspensionReason::Control);
    Ok(step)
}

/// Bind that otherwise skipped edge specifically to the independently named
/// short-RHS negative-control product. The generated control must retain its
/// actual false operand, reached events and terminal trap; local validation
/// must reject the unlawful RHS transition at the short-circuit/work guard.
pub(super) fn short_rhs_fault_suspend<'p, 'a>(
    validated: &ValidatedPlan<'p, 'a>,
    product: &PlannedProduct<'p, 'a>,
    and: usize,
) -> Result<TemplateStep, ExecutionError> {
    product.require_entry(validated, ProductEntry::ShortRhsControl)?;
    let geometry =
        super::geometry::short_forced_rhs(validated.plan()).map_err(|_| relation_error())?;
    super::validate::short_forced_rhs_geometry(validated.plan(), &geometry)?;
    short_rhs_structural_suspend(validated, and)
}

/// Derive the selected `short` root-entry occurrence. Its completion is late:
/// the entry remains open while its contained body runs and only completes
/// after the root return/delivery path. It has no fake suspension for Drive.
pub(super) fn populate_short_root_entry(plan: &mut NativePlanV1<'_>) -> Result<(), ExecutionError> {
    super::validate::structural(plan)?;
    super::validate::relationships(plan)?;
    super::validate::edges(plan)?;
    if plan.root.0 != 4 {
        return Err(relation_error());
    }
    let root = root_relationship(plan)?;
    let entry = root.operation as usize;
    if plan.operations[entry].facts.is_some() || root.parent_operation != NO_OPERATION {
        return Err(relation_error());
    }
    let limits = super::geometry::ShortLimits {
        fuel: 4,
        call_depth: 2,
        expression_depth: 2,
        storage: 544,
    };
    let (book, outcome, _) =
        super::geometry::short_trace(plan, limits).map_err(|_| relation_error())?;
    if outcome != super::geometry::ShortOutcome::ReturnedFalse
        || book
            .rows()
            .iter()
            .filter(|cut| cut.operation == entry && cut.publication == Publication::Frame)
            .count()
            != 1
        || book
            .rows()
            .iter()
            .filter(|cut| {
                cut.operation == entry
                    && cut.publication == Publication::Task
                    && cut.components.len() == 1
                    && cut.components[0].vector == GeometryVector::Tasks
                    && cut.components[0].grows
            })
            .count()
            != 1
    {
        return Err(relation_error());
    }
    let mut template = Vec::new();
    template
        .try_reserve_exact(7)
        .map_err(|_| relation_error())?;
    let mut fuel = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(1),
        EventOperand::CurrentFuel,
        EventOperand::AttemptedFuel,
    );
    fuel.cut = Some(CutKind::Fuel);
    template.push(fuel);
    template.push(template_base(
        EventKind::OpReached,
        EventCondition::Always,
        EventOperand::WorkId,
        EventOperand::Pack32_16_16(
            Box::new(EventOperand::ParentWorkId),
            Box::new(EventOperand::Constant(u64::from(NO_OPERAND))),
            Box::new(EventOperand::Constant(0)),
        ),
        pack32(
            EventOperand::ContinuationOperation,
            EventOperand::ProducerOperation,
        ),
    ));
    let mut depth = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(2),
        EventOperand::PriorCallDepth,
        EventOperand::CallDepth,
    );
    depth.cut = Some(CutKind::CallDepth);
    template.push(depth);
    let mut frame = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(4),
        EventOperand::CurrentStorage,
        EventOperand::AttemptedStorage,
    );
    frame.cut = Some(CutKind::LogicalStorage);
    template.push(frame);
    template.push(template_base(
        EventKind::ActivationEnter,
        EventCondition::OnSuccess,
        EventOperand::ActivationId,
        pack32(
            EventOperand::Constant(plan.root.0 as u64),
            EventOperand::Constant(u64::from(NO_OPERATION)),
        ),
        EventOperand::Pack32_16_16(
            Box::new(EventOperand::Constant(u64::from(NO_OPERATION))),
            Box::new(EventOperand::Constant(0)),
            Box::new(EventOperand::Constant(u64::from(NO_OPERAND))),
        ),
    ));
    let mut drive = template_base(
        EventKind::Cut,
        EventCondition::OnGrowth,
        EventOperand::Constant(4),
        EventOperand::CurrentStorage,
        EventOperand::AttemptedStorage,
    );
    drive.cut = Some(CutKind::LogicalStorage);
    drive.growth_component = Some(0);
    template.push(drive);
    let mut complete = template_base(
        EventKind::OpComplete,
        EventCondition::OnSuccess,
        EventOperand::WorkId,
        pack32(
            EventOperand::Constant(4),
            EventOperand::Constant(u64::from(NO_OPERATION)),
        ),
        pack32(
            EventOperand::Constant(0),
            EventOperand::Constant(u64::from(NO_OPERATION)),
        ),
    );
    complete.completion = Some(Completion {
        disposition: CompletionDisposition::Terminal,
        result_slot: None,
        target: CompletionTarget::NoSuccessor,
    });
    template.push(complete);
    finish_template(&mut template);
    // Before root ACT_ENTER no activation exists; the event itself names the
    // newly entered activation in subject and its parent zero in activation.
    for step in &mut template[..5] {
        step.activation = EventOperand::Constant(0);
    }
    plan.operations[entry].facts = Some(OperationFacts {
        fuel_charge: 1,
        structural_depth: 0,
        continuation: None,
        slots: Vec::new(),
        template,
        responsibility: Responsibility::Generated,
    });
    Ok(())
}

/// Derive the successful root Return template for `short`. Its final TERMINAL
/// is owned by this Return, but the resumed root entry's completion may be
/// interleaved after this operation's OP_COMPLETE and before that terminal.
/// Full dynamic ordering and all failed-cut suffixes remain replay obligations.
pub(super) fn populate_short_root_return(
    plan: &mut NativePlanV1<'_>,
) -> Result<(), ExecutionError> {
    use crate::{ast::BinaryOp, hir::ExprKind};
    super::validate::structural(plan)?;
    super::validate::relationships(plan)?;
    super::validate::edges(plan)?;
    if plan.root.0 != 4 {
        return Err(relation_error());
    }
    let entry = entry_operation(plan, plan.root)?;
    let function = plan
        .functions
        .iter()
        .find(|f| f.id == plan.root)
        .ok_or_else(relation_error)?;
    let ret = block_first(plan, function.id, function.entry)?;
    let operation = &plan.operations[ret];
    if operation.role != PlanRole::Terminator
        || operation.facts.is_some()
        || operation.children.len() != 1
    {
        return Err(relation_error());
    }
    let and = operation.children[0];
    if !matches!(
        plan.operations
            .get(and)
            .and_then(|op| op.expression.as_ref())
            .map(|expr| &expr.kind),
        Some(ExprKind::Binary {
            op: BinaryOp::And,
            ..
        })
    ) {
        return Err(relation_error());
    }
    let incoming = contained_relationship(plan, entry, entry, ret, None)?;
    let operand = operand_relationship(plan, ret, 0)?;
    if !relationship_matches(plan, incoming) || operand.operation as usize != and {
        return Err(relation_error());
    }
    let (source_color, delivery_color) = {
        let proof = super::liveness::validate_short_liveness(plan).map_err(|_| relation_error())?;
        let color =
            |operation: usize, role: super::liveness::SiteRole| -> Result<u16, ExecutionError> {
                let mut rows = proof
                    .sites()
                    .iter()
                    .zip(proof.colors())
                    .filter(|(site, _)| {
                        site.key.operation as usize == operation
                            && site.key.within_operation == 0
                            && site.role == role
                    });
                let value = *rows
                    .next()
                    .map(|(_, color)| color)
                    .ok_or_else(relation_error)?;
                if rows.next().is_some() {
                    return Err(relation_error());
                }
                Ok(value)
            };
        (
            color(and, super::liveness::SiteRole::Expression)?,
            color(ret, super::liveness::SiteRole::ReturnDelivery)?,
        )
    };
    if source_color == delivery_color {
        return Err(relation_error());
    }
    let limits = super::geometry::ShortLimits {
        fuel: 4,
        call_depth: 2,
        expression_depth: 2,
        storage: 544,
    };
    let (book, outcome, _) =
        super::geometry::short_trace(plan, limits).map_err(|_| relation_error())?;
    if outcome != super::geometry::ShortOutcome::ReturnedFalse
        || book
            .rows()
            .iter()
            .filter(|cut| {
                cut.operation == ret
                    && cut.publication == Publication::Task
                    && cut.components.len() == 1
                    && cut.components[0].vector == GeometryVector::Tasks
                    && cut.components[0].grows
            })
            .count()
            != 1
        || book
            .rows()
            .iter()
            .filter(|cut| cut.operation == ret && cut.publication == Publication::Value)
            .count()
            != 1
    {
        return Err(relation_error());
    }
    let ret_id = u32::try_from(ret).map_err(|_| relation_error())?;
    let mut exits = Vec::new();
    exits.try_reserve_exact(1).map_err(|_| relation_error())?;
    exits.push(LifetimeExit {
        path: LifetimePath::Normal,
        operation: ret,
        kind: LifetimeExitKind::RetainedAtTerminal,
    });
    let mut slots = Vec::new();
    slots.try_reserve_exact(1).map_err(|_| relation_error())?;
    slots.push(SlotSite {
        operation: ret,
        role: SlotRole::ReturnDelivery,
        subject: ret_id,
        owner_function: plan.root,
        value_kind: SlotValueKind::Bool,
        nominal_type: 0xffff_fffe,
        activation: ActivationSource::Current,
        generation: GenerationRule::FirstForSemanticIdentity,
        color: delivery_color,
        exits,
    });
    let mut template = Vec::new();
    template
        .try_reserve_exact(12)
        .map_err(|_| relation_error())?;
    let mut fuel = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(1),
        EventOperand::CurrentFuel,
        EventOperand::AttemptedFuel,
    );
    fuel.cut = Some(CutKind::Fuel);
    template.push(fuel);
    template.push(template_base(
        EventKind::OpReached,
        EventCondition::Always,
        EventOperand::WorkId,
        EventOperand::Pack32_16_16(
            Box::new(EventOperand::ParentWorkId),
            Box::new(EventOperand::Constant(u64::from(NO_OPERAND))),
            Box::new(EventOperand::Constant(0)),
        ),
        pack32(
            EventOperand::ContinuationOperation,
            EventOperand::ProducerOperation,
        ),
    ));
    let mut task = template_base(
        EventKind::Cut,
        EventCondition::OnGrowth,
        EventOperand::Constant(4),
        EventOperand::CurrentStorage,
        EventOperand::AttemptedStorage,
    );
    task.cut = Some(CutKind::LogicalStorage);
    task.growth_component = Some(0);
    template.push(task);
    let mut suspend = template_base(
        EventKind::OpSuspend,
        EventCondition::OnSuccess,
        EventOperand::WorkId,
        pack32(
            EventOperand::ChildWorkId,
            EventOperand::Constant(u64::from(operand.operation)),
        ),
        pack32(
            EventOperand::Constant(u64::from(ret_id)),
            EventOperand::Constant(1),
        ),
    );
    suspend.child = Some(and);
    suspend.suspension_reason = Some(SuspensionReason::Child);
    template.push(suspend);
    let mut storage = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(4),
        EventOperand::CurrentStorage,
        EventOperand::AttemptedStorage,
    );
    storage.cut = Some(CutKind::LogicalStorage);
    template.push(storage);
    let mut reserve = template_base(
        EventKind::SlotWrite,
        EventCondition::OnSuccess,
        EventOperand::Constant(u64::from(delivery_color) | (1_u64 << 16)),
        EventOperand::Pack32_16_16(
            Box::new(EventOperand::NextSlotGeneration(delivery_color)),
            Box::new(EventOperand::Constant(7)),
            Box::new(EventOperand::Constant(1)),
        ),
        pack32(
            EventOperand::Constant(u64::from(ret_id)),
            EventOperand::Constant(0xffff_fffe),
        ),
    );
    reserve.destination_slot = Some(delivery_color);
    reserve.slot_action = Some(SlotAction::Reserve);
    template.push(reserve);
    let mut transfer = template_base(
        EventKind::SlotTransfer,
        EventCondition::OnCopy,
        EventOperand::Constant(u64::from(source_color) | (u64::from(delivery_color) << 16)),
        pack32(
            EventOperand::SlotGeneration(source_color),
            EventOperand::SlotGeneration(delivery_color),
        ),
        pack32(EventOperand::ActivationId, EventOperand::Constant(1)),
    );
    transfer.source_slot = Some(source_color);
    transfer.destination_slot = Some(delivery_color);
    transfer.transfer = Some(Transfer::Copy);
    template.push(transfer);
    let mut vacate = template_base(
        EventKind::SlotWrite,
        EventCondition::OnCopy,
        EventOperand::Constant(u64::from(source_color) | (4_u64 << 16)),
        EventOperand::Constant(0),
        EventOperand::Constant(0),
    );
    vacate.source_slot = Some(source_color);
    vacate.slot_action = Some(SlotAction::Vacate);
    template.push(vacate);
    template.push(template_base(
        EventKind::ActivationLeave,
        EventCondition::OnSuccess,
        EventOperand::ActivationId,
        pack32(
            EventOperand::Constant(u64::from(ret_id)),
            EventOperand::Constant(u64::from(NO_OPERATION)),
        ),
        pack32(
            EventOperand::Constant(u64::from(delivery_color)),
            EventOperand::Constant(1),
        ),
    ));
    template.push(template_base(
        EventKind::ReturnDeliver,
        EventCondition::OnSuccess,
        EventOperand::Constant(u64::from(delivery_color)),
        EventOperand::Constant(0),
        EventOperand::Constant(0),
    ));
    let mut complete = template_base(
        EventKind::OpComplete,
        EventCondition::OnSuccess,
        EventOperand::WorkId,
        pack32(
            EventOperand::Constant(1),
            EventOperand::Constant(u64::from(delivery_color)),
        ),
        pack32(
            EventOperand::ParentWorkId,
            EventOperand::Constant(u64::from(incoming.parent_operation)),
        ),
    );
    complete.completion = Some(Completion {
        disposition: CompletionDisposition::Value,
        result_slot: Some(delivery_color),
        target: CompletionTarget::ResumeParent {
            parent_operation: incoming.parent_operation,
        },
    });
    template.push(complete);
    template.push(template_base(
        EventKind::Terminal,
        EventCondition::OnSuccess,
        EventOperand::Constant(2),
        EventOperand::CurrentFuel,
        EventOperand::StorageHighWater,
    ));
    finish_template(&mut template);
    template[8].activation = EventOperand::Constant(0); // root LEAVE names its parent
    plan.operations[ret].facts = Some(OperationFacts {
        fuel_charge: 1,
        structural_depth: 0,
        continuation: Some(entry),
        slots,
        template,
        responsibility: Responsibility::Generated,
    });
    Ok(())
}

fn short_color_at(
    plan: &NativePlanV1<'_>,
    operation: usize,
    within: u16,
    role: super::liveness::SiteRole,
) -> Result<u16, ExecutionError> {
    let proof = super::liveness::validate_short_liveness(plan).map_err(|_| relation_error())?;
    let mut sites = proof
        .sites()
        .iter()
        .zip(proof.colors())
        .filter(|(site, _)| {
            site.key.operation as usize == operation
                && site.key.within_operation == within
                && site.role == role
        });
    let color = *sites
        .next()
        .map(|(_, color)| color)
        .ok_or_else(relation_error)?;
    if sites.next().is_some() {
        return Err(relation_error());
    }
    Ok(color)
}
fn short_color(
    plan: &NativePlanV1<'_>,
    operation: usize,
    role: super::liveness::SiteRole,
) -> Result<u16, ExecutionError> {
    short_color_at(plan, operation, 0, role)
}

/// Build one already-MIR-identified scalar leaf. The caller independently
/// selects whether the result is a literal or an actual parameter-slot copy.
fn scalar_leaf_template(
    plan: &NativePlanV1<'_>,
    operation: usize,
    role: SlotRole,
    color: u16,
    nominal: u32,
    depth: u8,
    parent: usize,
    exit: usize,
    path: LifetimePath,
    value: Option<i64>,
    source_color: Option<u16>,
) -> Result<OperationFacts, ExecutionError> {
    let op = plan.operations.get(operation).ok_or_else(relation_error)?;
    let incoming = plan
        .relationships
        .iter()
        .copied()
        .find(|row| {
            row.operation as usize == operation
                && row.parent_operation as usize == parent
                && row.operand_ordinal != NO_OPERAND
        })
        .ok_or_else(relation_error)?;
    if !relationship_matches(plan, incoming) {
        return Err(relation_error());
    }
    scalar_leaf_rows(
        op.function,
        incoming,
        role,
        color,
        nominal,
        depth,
        exit,
        path,
        value,
        source_color,
        None,
        &mut TemplateAssembly::Retained,
    )
}

/// Encode a scalar leaf from an already checked original operand association.
/// The caller supplies the retained owner and any additional configured exit.
fn scalar_leaf_rows(
    function: FunctionId,
    incoming: ReachRelationship,
    role: SlotRole,
    color: u16,
    nominal: u32,
    depth: u8,
    exit: usize,
    path: LifetimePath,
    value: Option<i64>,
    source_color: Option<u16>,
    retained_at: Option<usize>,
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<OperationFacts, ExecutionError> {
    use EventOperand as O;
    assembly.work(1)?;
    if color >= 16
        || source_color.is_some_and(|source| source >= 16 || source == color)
        || value.is_some() == source_color.is_some()
        || incoming.operand_ordinal == NO_OPERAND
    {
        return Err(relation_error());
    }
    let operation = incoming.operation as usize;
    let parent = incoming.parent_operation as usize;
    let mut exits = assembly.rows(1 + usize::from(retained_at.is_some()))?;
    assembly.work(1)?;
    exits.push(LifetimeExit {
        path,
        operation: exit,
        kind: LifetimeExitKind::Vacant,
    });
    if let Some(operation) = retained_at {
        assembly.work(1)?;
        exits.push(LifetimeExit {
            path: LifetimePath::ConfiguredLimit,
            operation,
            kind: LifetimeExitKind::RetainedAtTerminal,
        });
    }
    let mut slots = assembly.rows(1)?;
    assembly.work(1)?;
    slots.push(SlotSite {
        operation,
        role,
        subject: incoming.operation,
        owner_function: function,
        value_kind: SlotValueKind::Range,
        nominal_type: nominal,
        activation: ActivationSource::Current,
        generation: GenerationRule::FirstForSemanticIdentity,
        color,
        exits,
    });
    let mut template = assembly.rows(7)?;
    assembly.work(7)?;
    let mut fuel = template_base(
        EventKind::Cut,
        EventCondition::Always,
        O::Constant(1),
        O::CurrentFuel,
        O::AttemptedFuel,
    );
    fuel.cut = Some(CutKind::Fuel);
    template.push(fuel);
    template.push(template_base(
        EventKind::OpReached,
        EventCondition::Always,
        O::WorkId,
        assembly.triple(
            O::ParentWorkId,
            O::Constant(u64::from(incoming.operand_ordinal)),
            O::Constant(u64::from(incoming.parent_operand_arity)),
        )?,
        assembly.pair(O::ContinuationOperation, O::ProducerOperation)?,
    ));
    let mut depth_cut = template_base(
        EventKind::Cut,
        EventCondition::Always,
        O::Constant(3),
        O::PriorExpressionDepth,
        O::ExpressionDepth,
    );
    depth_cut.cut = Some(CutKind::ExpressionDepth);
    template.push(depth_cut);
    let mut storage = template_base(
        EventKind::Cut,
        EventCondition::Always,
        O::Constant(4),
        O::CurrentStorage,
        O::AttemptedStorage,
    );
    storage.cut = Some(CutKind::LogicalStorage);
    template.push(storage);
    let role_tag = match role {
        SlotRole::Expression => 3,
        SlotRole::CallArgument => 5,
        _ => return Err(relation_error()),
    };
    let mut reserve = template_base(
        EventKind::SlotWrite,
        EventCondition::OnSuccess,
        O::Constant(u64::from(color) | (1_u64 << 16)),
        assembly.triple(
            O::NextSlotGeneration(color),
            O::Constant(role_tag),
            O::Constant(1),
        )?,
        assembly.pair(
            O::Constant(u64::from(incoming.operation)),
            O::Constant(u64::from(nominal)),
        )?,
    );
    reserve.destination_slot = Some(color);
    reserve.slot_action = Some(SlotAction::Reserve);
    template.push(reserve);
    if let Some(literal) = value {
        let mut available = template_base(
            EventKind::SlotWrite,
            EventCondition::OnSuccess,
            O::Constant(u64::from(color) | (3_u64 << 16)),
            O::Constant(literal as u64),
            O::Constant(0),
        );
        available.destination_slot = Some(color);
        available.slot_action = Some(SlotAction::Available);
        template.push(available);
    } else if let Some(source) = source_color {
        let mut transfer = template_base(
            EventKind::SlotTransfer,
            EventCondition::OnCopy,
            O::Constant(u64::from(source) | (u64::from(color) << 16)),
            assembly.pair(O::SlotGeneration(source), O::SlotGeneration(color))?,
            assembly.pair(O::ActivationId, O::Constant(1))?,
        );
        transfer.source_slot = Some(source);
        transfer.destination_slot = Some(color);
        transfer.transfer = Some(Transfer::Copy);
        template.push(transfer);
    } else {
        return Err(relation_error());
    }
    let mut complete = template_base(
        EventKind::OpComplete,
        EventCondition::OnSuccess,
        O::WorkId,
        assembly.pair(O::Constant(1), O::Constant(u64::from(color)))?,
        assembly.pair(
            O::ParentWorkId,
            O::Constant(u64::from(incoming.parent_operation)),
        )?,
    );
    complete.completion = Some(Completion {
        disposition: CompletionDisposition::Value,
        result_slot: Some(color),
        target: CompletionTarget::ResumeParent {
            parent_operation: incoming.parent_operation,
        },
    });
    template.push(complete);
    assembly.work(template.len() + 2)?;
    finish_template(&mut template);
    Ok(OperationFacts {
        fuel_charge: 1,
        structural_depth: depth,
        continuation: Some(parent),
        slots,
        template,
        responsibility: Responsibility::Generated,
    })
}

/// Derive argument, parameter-read, and raw-subtraction-operand templates for
/// the deliberately forced RHS. Merely constructing these does not legalize
/// reaching the skipped equality or permit a semantic comparison.
pub(super) fn populate_short_forced_leaves(
    plan: &mut NativePlanV1<'_>,
) -> Result<(), ExecutionError> {
    use crate::{
        ast::BinaryOp,
        hir::{ExprKind, ExprType},
    };
    super::validate::structural(plan)?;
    super::validate::relationships(plan)?;
    let forced_geometry = super::geometry::short_forced_rhs(plan).map_err(|_| relation_error())?;
    super::validate::short_forced_rhs_geometry(plan, &forced_geometry)?;
    let mut ands = plan.operations.iter().enumerate().filter(|(_, op)| {
        op.function.0 == 4
            && matches!(
                op.expression.as_ref().map(|e| &e.kind),
                Some(ExprKind::Binary {
                    op: BinaryOp::And,
                    ..
                })
            )
    });
    let and = ands.next().map(|(i, _)| i).ok_or_else(relation_error)?;
    if ands.next().is_some() {
        return Err(relation_error());
    }
    let equality = *plan.operations[and]
        .children
        .get(1)
        .ok_or_else(relation_error)?;
    let call = *plan.operations[equality]
        .children
        .first()
        .ok_or_else(relation_error)?;
    let argument = *plan.operations[call]
        .children
        .first()
        .ok_or_else(relation_error)?;
    if !matches!(plan.operations[argument].expression.as_ref(), Some(expr)
        if expr.ty == ExprType::Range(crate::hir::RangeTypeId(0)) && matches!(&expr.kind, ExprKind::FormedRangeLiteral(999)))
    {
        return Err(relation_error());
    }
    let step_entry = entry_operation(plan, crate::hir::FunctionId(1))?;
    let mut step_returns = plan
        .operations
        .iter()
        .enumerate()
        .filter(|(_, op)| op.function.0 == 1 && op.role == PlanRole::Terminator);
    let step_return = step_returns
        .next()
        .map(|(i, _)| i)
        .ok_or_else(relation_error)?;
    if step_returns.next().is_some() {
        return Err(relation_error());
    }
    let binary = *plan.operations[step_return]
        .children
        .first()
        .ok_or_else(relation_error)?;
    let step_binary = plan.operations.get(binary).ok_or_else(relation_error)?;
    if !matches!(
        step_binary.expression.as_ref().map(|e| &e.kind),
        Some(ExprKind::Binary {
            op: BinaryOp::Subtract,
            ..
        })
    ) || step_binary.children.len() != 2
    {
        return Err(relation_error());
    }
    let parameter = step_binary.children[0];
    let raw = step_binary.children[1];
    if !matches!(plan.operations[parameter].expression.as_ref(), Some(expr)
        if expr.ty == ExprType::Range(crate::hir::RangeTypeId(0)) && matches!(&expr.kind, ExprKind::Parameter(id) if id.0 == 0))
        || !matches!(plan.operations[raw].expression.as_ref(), Some(expr)
            if expr.ty == ExprType::IntegerLiteral && matches!(&expr.kind, ExprKind::IntegerLiteral(-3)))
        || [argument, parameter, raw]
            .iter()
            .any(|index| plan.operations[*index].facts.is_some())
    {
        return Err(relation_error());
    }
    let argument_color = short_color(plan, argument, super::liveness::SiteRole::CallArgument)?;
    let parameter_color = short_color(plan, step_entry, super::liveness::SiteRole::Parameter)?;
    let read_color = short_color(plan, parameter, super::liveness::SiteRole::Expression)?;
    let raw_color = short_color(plan, raw, super::liveness::SiteRole::Expression)?;
    let argument_facts = scalar_leaf_template(
        plan,
        argument,
        SlotRole::CallArgument,
        argument_color,
        0,
        4,
        call,
        step_entry,
        LifetimePath::ForcedRhsControl,
        Some(999),
        None,
    )?;
    let parameter_facts = scalar_leaf_template(
        plan,
        parameter,
        SlotRole::Expression,
        read_color,
        0,
        2,
        binary,
        binary,
        LifetimePath::ForcedRhsControl,
        None,
        Some(parameter_color),
    )?;
    let raw_facts = scalar_leaf_template(
        plan,
        raw,
        SlotRole::Expression,
        raw_color,
        0xffff_fffd,
        2,
        binary,
        binary,
        LifetimePath::ForcedRhsControl,
        Some(-3),
        None,
    )?;
    plan.operations[argument].facts = Some(argument_facts);
    plan.operations[parameter].facts = Some(parameter_facts);
    plan.operations[raw].facts = Some(raw_facts);
    Ok(())
}

/// Proposed one-argument Call template for the deliberately started short RHS.
/// Its call-result color is designated for the callee, but no carrier result
/// generation exists unless the callee's successful Return reserves it.
pub(super) fn populate_short_forced_call(
    plan: &mut NativePlanV1<'_>,
) -> Result<(), ExecutionError> {
    use crate::{
        ast::BinaryOp,
        hir::{ExprKind, ExprType},
    };
    super::validate::structural(plan)?;
    super::validate::relationships(plan)?;
    let geometry = super::geometry::short_forced_rhs(plan).map_err(|_| relation_error())?;
    super::validate::short_forced_rhs_geometry(plan, &geometry)?;
    let mut ands = plan.operations.iter().enumerate().filter(|(_, op)| {
        op.function.0 == 4
            && matches!(
                op.expression.as_ref().map(|e| &e.kind),
                Some(ExprKind::Binary {
                    op: BinaryOp::And,
                    ..
                })
            )
    });
    let and = ands.next().map(|(i, _)| i).ok_or_else(relation_error)?;
    if ands.next().is_some() {
        return Err(relation_error());
    }
    let equality = *plan.operations[and]
        .children
        .get(1)
        .ok_or_else(relation_error)?;
    let call = *plan.operations[equality]
        .children
        .first()
        .ok_or_else(relation_error)?;
    let op = plan.operations.get(call).ok_or_else(relation_error)?;
    if op.facts.is_some()
        || op.children.len() != 1
        || !matches!(op.expression.as_ref(), Some(expr)
        if expr.ty == ExprType::Range(crate::hir::RangeTypeId(0)) &&
            matches!(&expr.kind, ExprKind::Call { function, arguments } if function.0 == 1 && arguments.len() == 1))
    {
        return Err(relation_error());
    }
    let argument = op.children[0];
    let step_entry = entry_operation(plan, crate::hir::FunctionId(1))?;
    let incoming = operand_relationship(plan, equality, 0)?;
    let argument_rel = operand_relationship(plan, call, 0)?;
    let callee = contained_relationship(plan, call, call, step_entry, None)?;
    if incoming.operation as usize != call
        || argument_rel.operation as usize != argument
        || !relationship_matches(plan, callee)
    {
        return Err(relation_error());
    }
    let color = short_color(plan, call, super::liveness::SiteRole::CallResult)?;
    let call_id = u32::try_from(call).map_err(|_| relation_error())?;
    let mut slots = Vec::new();
    slots.try_reserve_exact(1).map_err(|_| relation_error())?;
    slots.push(SlotSite {
        operation: call,
        role: SlotRole::CallResult,
        subject: call_id,
        owner_function: op.function,
        value_kind: SlotValueKind::Range,
        nominal_type: 0,
        activation: ActivationSource::Current,
        generation: GenerationRule::FirstForSemanticIdentity,
        color,
        exits: Vec::new(),
    });
    let mut template = Vec::new();
    template
        .try_reserve_exact(7)
        .map_err(|_| relation_error())?;
    let mut fuel = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(1),
        EventOperand::CurrentFuel,
        EventOperand::AttemptedFuel,
    );
    fuel.cut = Some(CutKind::Fuel);
    template.push(fuel);
    template.push(template_base(
        EventKind::OpReached,
        EventCondition::Always,
        EventOperand::WorkId,
        EventOperand::Pack32_16_16(
            Box::new(EventOperand::ParentWorkId),
            Box::new(EventOperand::Constant(u64::from(incoming.operand_ordinal))),
            Box::new(EventOperand::Constant(u64::from(
                incoming.parent_operand_arity,
            ))),
        ),
        pack32(
            EventOperand::ContinuationOperation,
            EventOperand::ProducerOperation,
        ),
    ));
    let mut depth = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(3),
        EventOperand::PriorExpressionDepth,
        EventOperand::ExpressionDepth,
    );
    depth.cut = Some(CutKind::ExpressionDepth);
    template.push(depth);
    let mut task = template_base(
        EventKind::Cut,
        EventCondition::OnGrowth,
        EventOperand::Constant(4),
        EventOperand::CurrentStorage,
        EventOperand::AttemptedStorage,
    );
    task.cut = Some(CutKind::LogicalStorage);
    task.growth_component = Some(0);
    template.push(task);
    let mut arg_suspend = template_base(
        EventKind::OpSuspend,
        EventCondition::OnSuccess,
        EventOperand::WorkId,
        pack32(
            EventOperand::ChildWorkId,
            EventOperand::Constant(u64::from(argument_rel.operation)),
        ),
        pack32(
            EventOperand::Constant(u64::from(call_id)),
            EventOperand::Constant(1),
        ),
    );
    arg_suspend.child = Some(argument);
    arg_suspend.suspension_reason = Some(SuspensionReason::Child);
    template.push(arg_suspend);
    let mut call_suspend = template_base(
        EventKind::OpSuspend,
        EventCondition::OnSuccess,
        EventOperand::WorkId,
        pack32(
            EventOperand::ChildWorkId,
            EventOperand::Constant(u64::from(callee.operation)),
        ),
        pack32(
            EventOperand::Constant(u64::from(call_id)),
            EventOperand::Constant(2),
        ),
    );
    call_suspend.child = Some(step_entry);
    call_suspend.suspension_reason = Some(SuspensionReason::Call);
    template.push(call_suspend);
    let mut complete = template_base(
        EventKind::OpComplete,
        EventCondition::OnSuccess,
        EventOperand::WorkId,
        pack32(
            EventOperand::Constant(1),
            EventOperand::Constant(u64::from(color)),
        ),
        pack32(
            EventOperand::ParentWorkId,
            EventOperand::Constant(u64::from(incoming.parent_operation)),
        ),
    );
    complete.completion = Some(Completion {
        disposition: CompletionDisposition::Value,
        result_slot: Some(color),
        target: CompletionTarget::ResumeParent {
            parent_operation: incoming.parent_operation,
        },
    });
    template.push(complete);
    finish_template(&mut template);
    plan.operations[call].facts = Some(OperationFacts {
        fuel_charge: 1,
        structural_depth: 3,
        continuation: Some(equality),
        slots,
        template,
        responsibility: Responsibility::Generated,
    });
    Ok(())
}

/// Proposed one-parameter Step entry for the unlawful short-RHS control.
/// The call-result index is designated here; the carrier result generation is
/// reserved only by a successful Return, which this fault case never reaches.
pub(super) fn populate_short_forced_step_entry(
    plan: &mut NativePlanV1<'_>,
) -> Result<(), ExecutionError> {
    use crate::{ast::BinaryOp, hir::ExprKind};
    super::validate::structural(plan)?;
    super::validate::relationships(plan)?;
    let geometry = super::geometry::short_forced_rhs(plan).map_err(|_| relation_error())?;
    super::validate::short_forced_rhs_geometry(plan, &geometry)?;
    let mut ands = plan.operations.iter().enumerate().filter(|(_, op)| {
        op.function.0 == 4
            && matches!(
                op.expression.as_ref().map(|e| &e.kind),
                Some(ExprKind::Binary {
                    op: BinaryOp::And,
                    ..
                })
            )
    });
    let and = ands.next().map(|(i, _)| i).ok_or_else(relation_error)?;
    if ands.next().is_some() {
        return Err(relation_error());
    }
    let equality = *plan.operations[and]
        .children
        .get(1)
        .ok_or_else(relation_error)?;
    let call = *plan.operations[equality]
        .children
        .first()
        .ok_or_else(relation_error)?;
    let argument = *plan.operations[call]
        .children
        .first()
        .ok_or_else(relation_error)?;
    let entry = entry_operation(plan, crate::hir::FunctionId(1))?;
    if plan.operations[entry].facts.is_some() {
        return Err(relation_error());
    }
    let incoming = contained_relationship(plan, call, call, entry, None)?;
    if !relationship_matches(plan, incoming) {
        return Err(relation_error());
    }
    let mut returns = plan
        .operations
        .iter()
        .enumerate()
        .filter(|(_, op)| op.function.0 == 1 && op.role == PlanRole::Terminator);
    let step_return = returns.next().map(|(i, _)| i).ok_or_else(relation_error)?;
    if returns.next().is_some() {
        return Err(relation_error());
    }
    let binary = *plan.operations[step_return]
        .children
        .first()
        .ok_or_else(relation_error)?;
    let result_color = short_color(plan, call, super::liveness::SiteRole::CallResult)?;
    let arg_color = short_color(plan, argument, super::liveness::SiteRole::CallArgument)?;
    let param_color = short_color(plan, entry, super::liveness::SiteRole::Parameter)?;
    if arg_color == param_color || result_color == param_color {
        return Err(relation_error());
    }
    let mut exits = Vec::new();
    exits.try_reserve_exact(2).map_err(|_| relation_error())?;
    exits.push(LifetimeExit {
        path: LifetimePath::Normal,
        operation: step_return,
        kind: LifetimeExitKind::Vacant,
    });
    exits.push(LifetimeExit {
        path: LifetimePath::ForcedRhsControl,
        operation: binary,
        kind: LifetimeExitKind::RetainedAtTerminal,
    });
    let mut slots = Vec::new();
    slots.try_reserve_exact(1).map_err(|_| relation_error())?;
    slots.push(SlotSite {
        operation: entry,
        role: SlotRole::Parameter,
        subject: 0,
        owner_function: crate::hir::FunctionId(1),
        value_kind: SlotValueKind::Range,
        nominal_type: 0,
        activation: ActivationSource::Current,
        generation: GenerationRule::FirstForSemanticIdentity,
        color: param_color,
        exits,
    });
    let call_id = u32::try_from(call).map_err(|_| relation_error())?;
    let mut template = Vec::new();
    template
        .try_reserve_exact(9)
        .map_err(|_| relation_error())?;
    let mut fuel = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(1),
        EventOperand::CurrentFuel,
        EventOperand::AttemptedFuel,
    );
    fuel.cut = Some(CutKind::Fuel);
    template.push(fuel);
    template.push(template_base(
        EventKind::OpReached,
        EventCondition::Always,
        EventOperand::WorkId,
        EventOperand::Pack32_16_16(
            Box::new(EventOperand::ParentWorkId),
            Box::new(EventOperand::Constant(u64::from(NO_OPERAND))),
            Box::new(EventOperand::Constant(0)),
        ),
        pack32(
            EventOperand::ContinuationOperation,
            EventOperand::ProducerOperation,
        ),
    ));
    let mut depth = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(2),
        EventOperand::PriorCallDepth,
        EventOperand::CallDepth,
    );
    depth.cut = Some(CutKind::CallDepth);
    template.push(depth);
    let mut storage = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(4),
        EventOperand::CurrentStorage,
        EventOperand::AttemptedStorage,
    );
    storage.cut = Some(CutKind::LogicalStorage);
    template.push(storage);
    template.push(template_base(
        EventKind::ActivationEnter,
        EventCondition::OnSuccess,
        EventOperand::ActivationId,
        pack32(
            EventOperand::Constant(1),
            EventOperand::Constant(u64::from(call_id)),
        ),
        EventOperand::Pack32_16_16(
            Box::new(EventOperand::Constant(u64::from(call_id))),
            Box::new(EventOperand::Constant(1)),
            Box::new(EventOperand::Constant(u64::from(result_color))),
        ),
    ));
    let mut reserve = template_base(
        EventKind::SlotWrite,
        EventCondition::OnSuccess,
        EventOperand::Constant(u64::from(param_color) | (1_u64 << 16)),
        EventOperand::Pack32_16_16(
            Box::new(EventOperand::NextSlotGeneration(param_color)),
            Box::new(EventOperand::Constant(1)),
            Box::new(EventOperand::Constant(1)),
        ),
        pack32(EventOperand::Constant(0), EventOperand::Constant(0)),
    );
    reserve.destination_slot = Some(param_color);
    reserve.slot_action = Some(SlotAction::Reserve);
    template.push(reserve);
    let mut transfer = template_base(
        EventKind::SlotTransfer,
        EventCondition::OnCopy,
        EventOperand::Constant(u64::from(arg_color) | (u64::from(param_color) << 16)),
        pack32(
            EventOperand::SlotGeneration(arg_color),
            EventOperand::SlotGeneration(param_color),
        ),
        pack32(EventOperand::ActivationId, EventOperand::Constant(1)),
    );
    transfer.source_slot = Some(arg_color);
    transfer.destination_slot = Some(param_color);
    transfer.transfer = Some(Transfer::Copy);
    template.push(transfer);
    let mut vacate = template_base(
        EventKind::SlotWrite,
        EventCondition::OnCopy,
        EventOperand::Constant(u64::from(arg_color) | (4_u64 << 16)),
        EventOperand::Constant(0),
        EventOperand::Constant(0),
    );
    vacate.source_slot = Some(arg_color);
    vacate.slot_action = Some(SlotAction::Vacate);
    template.push(vacate);
    let mut complete = template_base(
        EventKind::OpComplete,
        EventCondition::OnSuccess,
        EventOperand::WorkId,
        pack32(
            EventOperand::Constant(1),
            EventOperand::Constant(u64::from(result_color)),
        ),
        pack32(
            EventOperand::ParentWorkId,
            EventOperand::Constant(u64::from(call_id)),
        ),
    );
    complete.completion = Some(Completion {
        disposition: CompletionDisposition::Value,
        result_slot: Some(result_color),
        target: CompletionTarget::ResumeParent {
            parent_operation: call_id,
        },
    });
    template.push(complete);
    finish_template(&mut template);
    for step in &mut template[..5] {
        step.activation = EventOperand::ParentActivationId;
    }
    template[7].activation = EventOperand::ParentActivationId; // caller argument vacancy
    plan.operations[entry].facts = Some(OperationFacts {
        fuel_charge: 1,
        structural_depth: 0,
        continuation: Some(call),
        slots,
        template,
        responsibility: Responsibility::Generated,
    });
    Ok(())
}

/// Proposed Step subtraction template for the forced short-RHS control.
/// Both normal and trap branches are represented, but the exact control's
/// approved operands produce the trap. The wide operand comes from actual
/// generated i128 arithmetic, not the ledger or a peer engine.
pub(super) fn populate_short_forced_step_binary(
    plan: &mut NativePlanV1<'_>,
) -> Result<(), ExecutionError> {
    use crate::{
        ast::BinaryOp,
        hir::{ExprKind, ExprType},
    };
    super::validate::structural(plan)?;
    super::validate::relationships(plan)?;
    let geometry = super::geometry::short_forced_rhs(plan).map_err(|_| relation_error())?;
    super::validate::short_forced_rhs_geometry(plan, &geometry)?;
    let mut ands = plan.operations.iter().enumerate().filter(|(_, op)| {
        op.function.0 == 4
            && matches!(
                op.expression.as_ref().map(|e| &e.kind),
                Some(ExprKind::Binary {
                    op: BinaryOp::And,
                    ..
                })
            )
    });
    let and = ands.next().map(|(i, _)| i).ok_or_else(relation_error)?;
    if ands.next().is_some() {
        return Err(relation_error());
    }
    let equality = *plan.operations[and]
        .children
        .get(1)
        .ok_or_else(relation_error)?;
    let call = *plan.operations[equality]
        .children
        .first()
        .ok_or_else(relation_error)?;
    let mut returns = plan
        .operations
        .iter()
        .enumerate()
        .filter(|(_, op)| op.function.0 == 1 && op.role == PlanRole::Terminator);
    let step_return = returns.next().map(|(i, _)| i).ok_or_else(relation_error)?;
    if returns.next().is_some() {
        return Err(relation_error());
    }
    let binary = *plan.operations[step_return]
        .children
        .first()
        .ok_or_else(relation_error)?;
    let op = plan.operations.get(binary).ok_or_else(relation_error)?;
    if op.facts.is_some()
        || op.children.len() != 2
        || !matches!(op.expression.as_ref(), Some(expr)
        if expr.ty == ExprType::Range(crate::hir::RangeTypeId(0)) && matches!(&expr.kind,
            ExprKind::Binary { op: BinaryOp::Subtract, .. }))
    {
        return Err(relation_error());
    }
    let left = op.children[0];
    let right = op.children[1];
    let incoming = operand_relationship(plan, step_return, 0)?;
    let left_rel = operand_relationship(plan, binary, 0)?;
    let right_rel = operand_relationship(plan, binary, 1)?;
    if incoming.operation as usize != binary
        || left_rel.operation as usize != left
        || right_rel.operation as usize != right
    {
        return Err(relation_error());
    }
    let left_color = short_color(plan, left, super::liveness::SiteRole::Expression)?;
    let right_color = short_color(plan, right, super::liveness::SiteRole::Expression)?;
    let result_color = short_color(plan, binary, super::liveness::SiteRole::Expression)?;
    let trap_color = short_color_at(plan, binary, 1, super::liveness::SiteRole::TrapOperand)?;
    if left_color == right_color || trap_color == left_color || trap_color == right_color {
        return Err(relation_error());
    }
    let binary_id = u32::try_from(binary).map_err(|_| relation_error())?;
    let mut result_exits = Vec::new();
    result_exits
        .try_reserve_exact(1)
        .map_err(|_| relation_error())?;
    result_exits.push(LifetimeExit {
        path: LifetimePath::Normal,
        operation: step_return,
        kind: LifetimeExitKind::Vacant,
    });
    let mut trap_exits = Vec::new();
    trap_exits
        .try_reserve_exact(1)
        .map_err(|_| relation_error())?;
    trap_exits.push(LifetimeExit {
        path: LifetimePath::ForcedRhsControl,
        operation: binary,
        kind: LifetimeExitKind::RetainedAtTerminal,
    });
    let mut slots = Vec::new();
    slots.try_reserve_exact(2).map_err(|_| relation_error())?;
    slots.push(SlotSite {
        operation: binary,
        role: SlotRole::Expression,
        subject: binary_id,
        owner_function: op.function,
        value_kind: SlotValueKind::Range,
        nominal_type: 0,
        activation: ActivationSource::Current,
        generation: GenerationRule::FirstForSemanticIdentity,
        color: result_color,
        exits: result_exits,
    });
    slots.push(SlotSite {
        operation: binary,
        role: SlotRole::TrapOperand,
        subject: binary_id,
        owner_function: op.function,
        value_kind: SlotValueKind::WideSigned,
        nominal_type: 0,
        activation: ActivationSource::Current,
        generation: GenerationRule::FirstForSemanticIdentity,
        color: trap_color,
        exits: trap_exits,
    });
    let mut template = Vec::new();
    template
        .try_reserve_exact(21)
        .map_err(|_| relation_error())?;
    let mut fuel = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(1),
        EventOperand::CurrentFuel,
        EventOperand::AttemptedFuel,
    );
    fuel.cut = Some(CutKind::Fuel);
    template.push(fuel);
    template.push(template_base(
        EventKind::OpReached,
        EventCondition::Always,
        EventOperand::WorkId,
        EventOperand::Pack32_16_16(
            Box::new(EventOperand::ParentWorkId),
            Box::new(EventOperand::Constant(u64::from(incoming.operand_ordinal))),
            Box::new(EventOperand::Constant(u64::from(
                incoming.parent_operand_arity,
            ))),
        ),
        pack32(
            EventOperand::ContinuationOperation,
            EventOperand::ProducerOperation,
        ),
    ));
    let mut depth = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(3),
        EventOperand::PriorExpressionDepth,
        EventOperand::ExpressionDepth,
    );
    depth.cut = Some(CutKind::ExpressionDepth);
    template.push(depth);
    for _ in 0..2 {
        let mut task = template_base(
            EventKind::Cut,
            EventCondition::OnGrowth,
            EventOperand::Constant(4),
            EventOperand::CurrentStorage,
            EventOperand::AttemptedStorage,
        );
        task.cut = Some(CutKind::LogicalStorage);
        task.growth_component = Some(0);
        template.push(task);
    }
    for (child, relation) in [(left, left_rel), (right, right_rel)] {
        let mut suspend = template_base(
            EventKind::OpSuspend,
            EventCondition::OnSuccess,
            EventOperand::WorkId,
            pack32(
                EventOperand::ChildWorkId,
                EventOperand::Constant(u64::from(relation.operation)),
            ),
            pack32(
                EventOperand::Constant(u64::from(binary_id)),
                EventOperand::Constant(1),
            ),
        );
        suspend.child = Some(child);
        suspend.suspension_reason = Some(SuspensionReason::Child);
        template.push(suspend);
    }
    let mut trap_reserve = template_base(
        EventKind::SlotWrite,
        EventCondition::OnTrap,
        EventOperand::Constant(u64::from(trap_color) | (1_u64 << 16)),
        EventOperand::Pack32_16_16(
            Box::new(EventOperand::NextSlotGeneration(trap_color)),
            Box::new(EventOperand::Constant(8)),
            Box::new(EventOperand::Constant(1)),
        ),
        pack32(
            EventOperand::Constant(u64::from(binary_id)),
            EventOperand::Constant(0),
        ),
    );
    trap_reserve.destination_slot = Some(trap_color);
    trap_reserve.slot_action = Some(SlotAction::Reserve);
    template.push(trap_reserve);
    let mut trap_available = template_base(
        EventKind::SlotWrite,
        EventCondition::OnTrap,
        EventOperand::Constant(u64::from(trap_color) | (3_u64 << 16)),
        EventOperand::TrapLow,
        EventOperand::TrapHigh,
    );
    trap_available.destination_slot = Some(trap_color);
    trap_available.slot_action = Some(SlotAction::Available);
    template.push(trap_available);
    // Machine binary consumption pops right before left; EV2 preserves both
    // distinct vacancies in that order on the trap path.
    for color in [right_color, left_color] {
        let mut vacate = template_base(
            EventKind::SlotWrite,
            EventCondition::OnTrap,
            EventOperand::Constant(u64::from(color) | (4_u64 << 16)),
            EventOperand::Constant(0),
            EventOperand::Constant(0),
        );
        vacate.source_slot = Some(color);
        vacate.slot_action = Some(SlotAction::Vacate);
        template.push(vacate);
    }
    let mut trap = template_base(
        EventKind::RangeTrap,
        EventCondition::OnTrap,
        EventOperand::Constant(u64::from(trap_color)),
        EventOperand::TrapLow,
        EventOperand::TrapHigh,
    );
    trap.source_slot = Some(trap_color);
    template.push(trap);
    for (activation, ancestor) in [
        (EventOperand::ActivationId, step_return),
        (EventOperand::ParentActivationId, call),
    ] {
        template.push(template_base(
            EventKind::ActivationLeave,
            EventCondition::OnTrap,
            activation,
            pack32(
                EventOperand::Constant(u64::from(binary_id)),
                EventOperand::Constant(ancestor as u64),
            ),
            pack32(
                EventOperand::Constant(u64::from(NO_OPERATION)),
                EventOperand::Constant(2),
            ),
        ));
    }
    template.push(template_base(
        EventKind::Terminal,
        EventCondition::OnTrap,
        EventOperand::Constant(3),
        EventOperand::CurrentFuel,
        EventOperand::StorageHighWater,
    ));
    let trap_terminal = template.len() - 1;
    for color in [right_color, left_color] {
        let mut vacate = template_base(
            EventKind::SlotWrite,
            EventCondition::OnSuccess,
            EventOperand::Constant(u64::from(color) | (4_u64 << 16)),
            EventOperand::Constant(0),
            EventOperand::Constant(0),
        );
        vacate.source_slot = Some(color);
        vacate.slot_action = Some(SlotAction::Vacate);
        template.push(vacate);
    }
    let mut result_cut = template_base(
        EventKind::Cut,
        EventCondition::OnSuccess,
        EventOperand::Constant(4),
        EventOperand::CurrentStorage,
        EventOperand::AttemptedStorage,
    );
    result_cut.cut = Some(CutKind::LogicalStorage);
    template.push(result_cut);
    let mut result_reserve = template_base(
        EventKind::SlotWrite,
        EventCondition::OnSuccess,
        EventOperand::Constant(u64::from(result_color) | (1_u64 << 16)),
        EventOperand::Pack32_16_16(
            Box::new(EventOperand::NextSlotGeneration(result_color)),
            Box::new(EventOperand::Constant(3)),
            Box::new(EventOperand::Constant(1)),
        ),
        pack32(
            EventOperand::Constant(u64::from(binary_id)),
            EventOperand::Constant(0),
        ),
    );
    result_reserve.destination_slot = Some(result_color);
    result_reserve.slot_action = Some(SlotAction::Reserve);
    template.push(result_reserve);
    let mut result_available = template_base(
        EventKind::SlotWrite,
        EventCondition::OnSuccess,
        EventOperand::Constant(u64::from(result_color) | (3_u64 << 16)),
        EventOperand::ComputedLow,
        EventOperand::Constant(0),
    );
    result_available.destination_slot = Some(result_color);
    result_available.slot_action = Some(SlotAction::Available);
    template.push(result_available);
    let mut complete = template_base(
        EventKind::OpComplete,
        EventCondition::OnSuccess,
        EventOperand::WorkId,
        pack32(
            EventOperand::Constant(1),
            EventOperand::Constant(u64::from(result_color)),
        ),
        pack32(
            EventOperand::ParentWorkId,
            EventOperand::Constant(u64::from(incoming.parent_operation)),
        ),
    );
    complete.completion = Some(Completion {
        disposition: CompletionDisposition::Value,
        result_slot: Some(result_color),
        target: CompletionTarget::ResumeParent {
            parent_operation: incoming.parent_operation,
        },
    });
    template.push(complete);
    finish_template(&mut template);
    template[trap_terminal].success_target = ExitTarget::TrapUnwind;
    template[trap_terminal].failure_target = ExitTarget::TrapUnwind;
    template[12].activation = EventOperand::ParentActivationId; // Step leave's parent
    template[13].activation = EventOperand::Constant(0); // root leave's parent
    plan.operations[binary].facts = Some(OperationFacts {
        fuel_charge: 1,
        structural_depth: 1,
        continuation: Some(step_return),
        slots,
        template,
        responsibility: Responsibility::Generated,
    });
    Ok(())
}

/// Proposed Step Return template. In the designated forced-RHS row the
/// subtraction traps, so this work remains suspended and emits no completion;
/// the successful branch is retained to lower the original MIR faithfully.
pub(super) fn populate_short_forced_step_return(
    plan: &mut NativePlanV1<'_>,
) -> Result<(), ExecutionError> {
    use crate::{ast::BinaryOp, hir::ExprKind};
    super::validate::structural(plan)?;
    super::validate::relationships(plan)?;
    let geometry = super::geometry::short_forced_rhs(plan).map_err(|_| relation_error())?;
    super::validate::short_forced_rhs_geometry(plan, &geometry)?;
    let mut ands = plan.operations.iter().enumerate().filter(|(_, op)| {
        op.function.0 == 4
            && matches!(
                op.expression.as_ref().map(|e| &e.kind),
                Some(ExprKind::Binary {
                    op: BinaryOp::And,
                    ..
                })
            )
    });
    let and = ands.next().map(|(i, _)| i).ok_or_else(relation_error)?;
    if ands.next().is_some() {
        return Err(relation_error());
    }
    let equality = *plan.operations[and]
        .children
        .get(1)
        .ok_or_else(relation_error)?;
    let call = *plan.operations[equality]
        .children
        .first()
        .ok_or_else(relation_error)?;
    let step_entry = entry_operation(plan, crate::hir::FunctionId(1))?;
    let function = plan
        .functions
        .iter()
        .find(|f| f.id.0 == 1)
        .ok_or_else(relation_error)?;
    let ret = block_first(plan, function.id, function.entry)?;
    if plan.operations[ret].role != PlanRole::Terminator
        || plan.operations[ret].facts.is_some()
        || plan.operations[ret].children.len() != 1
    {
        return Err(relation_error());
    }
    let binary = plan.operations[ret].children[0];
    let incoming = contained_relationship(plan, step_entry, step_entry, ret, None)?;
    let operand = operand_relationship(plan, ret, 0)?;
    if !relationship_matches(plan, incoming) || operand.operation as usize != binary {
        return Err(relation_error());
    }
    let source_color = short_color(plan, binary, super::liveness::SiteRole::Expression)?;
    let result_color = short_color(plan, call, super::liveness::SiteRole::CallResult)?;
    let parameter_color = short_color(plan, step_entry, super::liveness::SiteRole::Parameter)?;
    if source_color == result_color || parameter_color == result_color {
        return Err(relation_error());
    }
    let ret_id = u32::try_from(ret).map_err(|_| relation_error())?;
    let call_id = u32::try_from(call).map_err(|_| relation_error())?;
    let mut template = Vec::new();
    template
        .try_reserve_exact(11)
        .map_err(|_| relation_error())?;
    let mut fuel = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(1),
        EventOperand::CurrentFuel,
        EventOperand::AttemptedFuel,
    );
    fuel.cut = Some(CutKind::Fuel);
    template.push(fuel);
    template.push(template_base(
        EventKind::OpReached,
        EventCondition::Always,
        EventOperand::WorkId,
        EventOperand::Pack32_16_16(
            Box::new(EventOperand::ParentWorkId),
            Box::new(EventOperand::Constant(u64::from(NO_OPERAND))),
            Box::new(EventOperand::Constant(0)),
        ),
        pack32(
            EventOperand::ContinuationOperation,
            EventOperand::ProducerOperation,
        ),
    ));
    let mut task = template_base(
        EventKind::Cut,
        EventCondition::OnGrowth,
        EventOperand::Constant(4),
        EventOperand::CurrentStorage,
        EventOperand::AttemptedStorage,
    );
    task.cut = Some(CutKind::LogicalStorage);
    task.growth_component = Some(0);
    template.push(task);
    let mut suspend = template_base(
        EventKind::OpSuspend,
        EventCondition::OnSuccess,
        EventOperand::WorkId,
        pack32(
            EventOperand::ChildWorkId,
            EventOperand::Constant(u64::from(operand.operation)),
        ),
        pack32(
            EventOperand::Constant(u64::from(ret_id)),
            EventOperand::Constant(1),
        ),
    );
    suspend.child = Some(binary);
    suspend.suspension_reason = Some(SuspensionReason::Child);
    template.push(suspend);
    let mut storage = template_base(
        EventKind::Cut,
        EventCondition::OnSuccess,
        EventOperand::Constant(4),
        EventOperand::CurrentStorage,
        EventOperand::AttemptedStorage,
    );
    storage.cut = Some(CutKind::LogicalStorage);
    template.push(storage);
    let mut reserve = template_base(
        EventKind::SlotWrite,
        EventCondition::OnSuccess,
        EventOperand::Constant(u64::from(result_color) | (1_u64 << 16)),
        EventOperand::Pack32_16_16(
            Box::new(EventOperand::NextSlotGeneration(result_color)),
            Box::new(EventOperand::Constant(6)),
            Box::new(EventOperand::Constant(1)),
        ),
        pack32(
            EventOperand::Constant(u64::from(call_id)),
            EventOperand::Constant(0),
        ),
    );
    reserve.destination_slot = Some(result_color);
    reserve.slot_action = Some(SlotAction::Reserve);
    template.push(reserve);
    let mut transfer = template_base(
        EventKind::SlotTransfer,
        EventCondition::OnCopy,
        EventOperand::Constant(u64::from(source_color) | (u64::from(result_color) << 16)),
        pack32(
            EventOperand::SlotGeneration(source_color),
            EventOperand::SlotGeneration(result_color),
        ),
        pack32(EventOperand::ParentActivationId, EventOperand::Constant(1)),
    );
    transfer.source_slot = Some(source_color);
    transfer.destination_slot = Some(result_color);
    transfer.transfer = Some(Transfer::Copy);
    template.push(transfer);
    for color in [source_color, parameter_color] {
        let mut vacate = template_base(
            EventKind::SlotWrite,
            EventCondition::OnSuccess,
            EventOperand::Constant(u64::from(color) | (4_u64 << 16)),
            EventOperand::Constant(0),
            EventOperand::Constant(0),
        );
        vacate.source_slot = Some(color);
        vacate.slot_action = Some(SlotAction::Vacate);
        template.push(vacate);
    }
    template.push(template_base(
        EventKind::ActivationLeave,
        EventCondition::OnSuccess,
        EventOperand::ActivationId,
        pack32(
            EventOperand::Constant(u64::from(ret_id)),
            EventOperand::Constant(u64::from(call_id)),
        ),
        pack32(
            EventOperand::Constant(u64::from(result_color)),
            EventOperand::Constant(1),
        ),
    ));
    let mut complete = template_base(
        EventKind::OpComplete,
        EventCondition::OnSuccess,
        EventOperand::WorkId,
        pack32(
            EventOperand::Constant(1),
            EventOperand::Constant(u64::from(result_color)),
        ),
        pack32(
            EventOperand::ParentWorkId,
            EventOperand::Constant(u64::from(incoming.parent_operation)),
        ),
    );
    complete.completion = Some(Completion {
        disposition: CompletionDisposition::Value,
        result_slot: Some(result_color),
        target: CompletionTarget::ResumeParent {
            parent_operation: incoming.parent_operation,
        },
    });
    template.push(complete);
    finish_template(&mut template);
    template[5].activation = EventOperand::ParentActivationId; // caller's result generation
    template[9].activation = EventOperand::ParentActivationId; // Step leave's parent
    plan.operations[ret].facts = Some(OperationFacts {
        fuel_charge: 1,
        structural_depth: 0,
        continuation: Some(step_entry),
        slots: Vec::new(),
        template,
        responsibility: Responsibility::Generated,
    });
    Ok(())
}

/// Proposed structural templates for the direct RHS equality and its nested
/// zero. The required fault control reaches the equality but its Step call
/// traps before zero is reached; normal `short` reaches neither operation.
pub(super) fn populate_short_forced_equality(
    plan: &mut NativePlanV1<'_>,
) -> Result<(), ExecutionError> {
    use crate::{
        ast::BinaryOp,
        hir::{ExprKind, ExprType},
    };
    super::validate::structural(plan)?;
    super::validate::relationships(plan)?;
    let geometry = super::geometry::short_forced_rhs(plan).map_err(|_| relation_error())?;
    super::validate::short_forced_rhs_geometry(plan, &geometry)?;
    let mut ands = plan.operations.iter().enumerate().filter(|(_, op)| {
        op.function.0 == 4
            && matches!(
                op.expression.as_ref().map(|e| &e.kind),
                Some(ExprKind::Binary {
                    op: BinaryOp::And,
                    ..
                })
            )
    });
    let and = ands.next().map(|(i, _)| i).ok_or_else(relation_error)?;
    if ands.next().is_some() {
        return Err(relation_error());
    }
    let equality = *plan.operations[and]
        .children
        .get(1)
        .ok_or_else(relation_error)?;
    let op = plan.operations.get(equality).ok_or_else(relation_error)?;
    if op.facts.is_some()
        || op.children.len() != 2
        || !matches!(op.expression.as_ref(), Some(expr)
        if expr.ty == ExprType::Bool && matches!(&expr.kind, ExprKind::Binary { op: BinaryOp::Equal, .. }))
    {
        return Err(relation_error());
    }
    let call = op.children[0];
    let zero = op.children[1];
    if plan.operations[zero].facts.is_some()
        || !matches!(plan.operations[zero].expression.as_ref(), Some(expr)
        if expr.ty == ExprType::IntegerLiteral && matches!(&expr.kind, ExprKind::IntegerLiteral(0)))
    {
        return Err(relation_error());
    }
    let incoming = operand_relationship(plan, and, 1)?;
    let left = operand_relationship(plan, equality, 0)?;
    let right = operand_relationship(plan, equality, 1)?;
    if incoming.operation as usize != equality
        || left.operation as usize != call
        || right.operation as usize != zero
    {
        return Err(relation_error());
    }
    let left_color = short_color(plan, call, super::liveness::SiteRole::CallResult)?;
    let right_color = short_color(plan, zero, super::liveness::SiteRole::Expression)?;
    let result_color = short_color(plan, equality, super::liveness::SiteRole::Expression)?;
    if left_color == right_color {
        return Err(relation_error());
    }
    let zero_facts = scalar_leaf_template(
        plan,
        zero,
        SlotRole::Expression,
        right_color,
        0xffff_fffd,
        3,
        equality,
        equality,
        LifetimePath::ForcedRhsControl,
        Some(0),
        None,
    )?;
    let eq_id = u32::try_from(equality).map_err(|_| relation_error())?;
    let mut exits = Vec::new();
    exits.try_reserve_exact(1).map_err(|_| relation_error())?;
    exits.push(LifetimeExit {
        path: LifetimePath::ForcedRhsControl,
        operation: and,
        kind: LifetimeExitKind::Vacant,
    });
    let mut slots = Vec::new();
    slots.try_reserve_exact(1).map_err(|_| relation_error())?;
    slots.push(SlotSite {
        operation: equality,
        role: SlotRole::Expression,
        subject: eq_id,
        owner_function: op.function,
        value_kind: SlotValueKind::Bool,
        nominal_type: 0xffff_fffe,
        activation: ActivationSource::Current,
        generation: GenerationRule::FirstForSemanticIdentity,
        color: result_color,
        exits,
    });
    let mut template = Vec::new();
    template
        .try_reserve_exact(13)
        .map_err(|_| relation_error())?;
    let mut fuel = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(1),
        EventOperand::CurrentFuel,
        EventOperand::AttemptedFuel,
    );
    fuel.cut = Some(CutKind::Fuel);
    template.push(fuel);
    template.push(template_base(
        EventKind::OpReached,
        EventCondition::Always,
        EventOperand::WorkId,
        EventOperand::Pack32_16_16(
            Box::new(EventOperand::ParentWorkId),
            Box::new(EventOperand::Constant(u64::from(incoming.operand_ordinal))),
            Box::new(EventOperand::Constant(u64::from(
                incoming.parent_operand_arity,
            ))),
        ),
        pack32(
            EventOperand::ContinuationOperation,
            EventOperand::ProducerOperation,
        ),
    ));
    let mut depth = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(3),
        EventOperand::PriorExpressionDepth,
        EventOperand::ExpressionDepth,
    );
    depth.cut = Some(CutKind::ExpressionDepth);
    template.push(depth);
    for _ in 0..2 {
        let mut task = template_base(
            EventKind::Cut,
            EventCondition::OnGrowth,
            EventOperand::Constant(4),
            EventOperand::CurrentStorage,
            EventOperand::AttemptedStorage,
        );
        task.cut = Some(CutKind::LogicalStorage);
        task.growth_component = Some(0);
        template.push(task);
    }
    for (child, relation) in [(call, left), (zero, right)] {
        let mut suspend = template_base(
            EventKind::OpSuspend,
            EventCondition::OnSuccess,
            EventOperand::WorkId,
            pack32(
                EventOperand::ChildWorkId,
                EventOperand::Constant(u64::from(relation.operation)),
            ),
            pack32(
                EventOperand::Constant(u64::from(eq_id)),
                EventOperand::Constant(1),
            ),
        );
        suspend.child = Some(child);
        suspend.suspension_reason = Some(SuspensionReason::Child);
        template.push(suspend);
    }
    for color in [right_color, left_color] {
        let mut vacate = template_base(
            EventKind::SlotWrite,
            EventCondition::OnSuccess,
            EventOperand::Constant(u64::from(color) | (4_u64 << 16)),
            EventOperand::Constant(0),
            EventOperand::Constant(0),
        );
        vacate.source_slot = Some(color);
        vacate.slot_action = Some(SlotAction::Vacate);
        template.push(vacate);
    }
    let mut storage = template_base(
        EventKind::Cut,
        EventCondition::OnSuccess,
        EventOperand::Constant(4),
        EventOperand::CurrentStorage,
        EventOperand::AttemptedStorage,
    );
    storage.cut = Some(CutKind::LogicalStorage);
    template.push(storage);
    let mut reserve = template_base(
        EventKind::SlotWrite,
        EventCondition::OnSuccess,
        EventOperand::Constant(u64::from(result_color) | (1_u64 << 16)),
        EventOperand::Pack32_16_16(
            Box::new(EventOperand::NextSlotGeneration(result_color)),
            Box::new(EventOperand::Constant(3)),
            Box::new(EventOperand::Constant(1)),
        ),
        pack32(
            EventOperand::Constant(u64::from(eq_id)),
            EventOperand::Constant(0xffff_fffe),
        ),
    );
    reserve.destination_slot = Some(result_color);
    reserve.slot_action = Some(SlotAction::Reserve);
    template.push(reserve);
    let mut available = template_base(
        EventKind::SlotWrite,
        EventCondition::OnSuccess,
        EventOperand::Constant(u64::from(result_color) | (3_u64 << 16)),
        EventOperand::ComputedLow,
        EventOperand::Constant(0),
    );
    available.destination_slot = Some(result_color);
    available.slot_action = Some(SlotAction::Available);
    template.push(available);
    let mut complete = template_base(
        EventKind::OpComplete,
        EventCondition::OnSuccess,
        EventOperand::WorkId,
        pack32(
            EventOperand::Constant(1),
            EventOperand::Constant(u64::from(result_color)),
        ),
        pack32(
            EventOperand::ParentWorkId,
            EventOperand::Constant(u64::from(incoming.parent_operation)),
        ),
    );
    complete.completion = Some(Completion {
        disposition: CompletionDisposition::Value,
        result_slot: Some(result_color),
        target: CompletionTarget::ResumeParent {
            parent_operation: incoming.parent_operation,
        },
    });
    template.push(complete);
    finish_template(&mut template);
    let facts = OperationFacts {
        fuel_charge: 1,
        structural_depth: 2,
        continuation: Some(and),
        slots,
        template,
        responsibility: Responsibility::Generated,
    };
    plan.operations[zero].facts = Some(zero_facts);
    plan.operations[equality].facts = Some(facts);
    Ok(())
}

/// Propose the three required short-lhs first-failure suffixes. Each retains
/// the actual meter operands and one live root activation; planned suffixes
/// neither alter semantic execution nor authorize incomplete operation paths.
pub(super) fn populate_short_neighbor_suffixes(
    plan: &mut NativePlanV1<'_>,
) -> Result<(), ExecutionError> {
    use crate::{ast::BinaryOp, hir::ExprKind};
    if !plan.limit_suffixes.is_empty() {
        return Err(relation_error());
    }
    super::validate::short_template_linkage(plan)?;
    let scenarios = super::geometry::short_scenarios(plan).map_err(|_| relation_error())?;
    super::validate::short_scenarios(plan, &scenarios)?;
    let nominal = scenarios
        .iter()
        .find(|row| row.case == super::geometry::ShortCase::Nominal)
        .ok_or_else(relation_error)?;
    if plan.geometry != nominal.cuts {
        return Err(relation_error());
    }
    let mut ands = plan.operations.iter().enumerate().filter(|(_, op)| {
        op.function == plan.root
            && matches!(
                op.expression.as_ref().map(|e| &e.kind),
                Some(ExprKind::Binary {
                    op: BinaryOp::And,
                    ..
                })
            )
    });
    let and = ands.next().map(|(i, _)| i).ok_or_else(relation_error)?;
    if ands.next().is_some() {
        return Err(relation_error());
    }
    let lhs = *plan.operations[and]
        .children
        .first()
        .ok_or_else(relation_error)?;
    let lhs_id = u32::try_from(lhs).map_err(|_| relation_error())?;
    let and_id = u32::try_from(and).map_err(|_| relation_error())?;
    let input = [
        (
            CutKind::Fuel,
            None,
            4_u32,
            EventOperand::CurrentFuel,
            EventOperand::AttemptedFuel,
        ),
        (
            CutKind::ExpressionDepth,
            None,
            6_u32,
            EventOperand::PriorExpressionDepth,
            EventOperand::ExpressionDepth,
        ),
        (
            CutKind::LogicalStorage,
            Some(0_u16),
            7_u32,
            EventOperand::CurrentStorage,
            EventOperand::AttemptedStorage,
        ),
    ];
    let mut suffixes = Vec::new();
    suffixes
        .try_reserve_exact(input.len())
        .map_err(|_| relation_error())?;
    for (cut, storage_ordinal, primary, before, after) in input {
        let cut_tag = match cut {
            CutKind::Fuel => 1,
            CutKind::CallDepth => 2,
            CutKind::ExpressionDepth => 3,
            CutKind::LogicalStorage => 4,
        };
        let mut steps = Vec::new();
        steps.try_reserve_exact(3).map_err(|_| relation_error())?;
        let mut stopped = template_base(
            EventKind::LimitStop,
            EventCondition::OnFailure,
            EventOperand::Constant(cut_tag),
            before,
            after,
        );
        stopped.cut = Some(cut);
        steps.push(stopped);
        steps.push(template_base(
            EventKind::ActivationLeave,
            EventCondition::OnFailure,
            EventOperand::ActivationId,
            pack32(
                EventOperand::Constant(u64::from(lhs_id)),
                EventOperand::Constant(u64::from(and_id)),
            ),
            pack32(
                EventOperand::Constant(u64::from(NO_OPERATION)),
                EventOperand::Constant(3),
            ),
        ));
        steps.push(template_base(
            EventKind::Terminal,
            EventCondition::OnFailure,
            EventOperand::Constant(u64::from(primary)),
            EventOperand::CurrentFuel,
            EventOperand::StorageHighWater,
        ));
        steps[1].activation = EventOperand::Constant(0); // root LEAVE's parent
        steps[0].success_target = ExitTarget::Continue(1);
        steps[1].success_target = ExitTarget::Continue(2);
        steps[2].success_target = ExitTarget::LimitUnwind;
        for step in &mut steps {
            step.failure_target = ExitTarget::LimitUnwind;
        }
        let template = &plan.operations[lhs]
            .facts
            .as_ref()
            .ok_or_else(relation_error)?
            .template;
        let mut sites = template
            .iter()
            .enumerate()
            .filter(|(_, step)| step.kind == EventKind::Cut && step.cut == Some(cut));
        let cut_template_index = sites
            .next()
            .map(|(index, _)| index)
            .ok_or_else(relation_error)?;
        if sites.next().is_some() {
            return Err(relation_error());
        }
        suffixes.push(LimitSuffix {
            operation: lhs,
            cut,
            cut_template_index,
            storage_ordinal,
            primary,
            steps,
        });
    }
    plan.limit_suffixes = suffixes;
    Ok(())
}

/// Expand every short-closure cut into its bounded first-failure suffix. The
/// activation leaves are derived from static FA3 ancestry and whether the cut
/// precedes activation entry; actual failed cuts and dynamic work/activation
/// IDs must still be independently validated from each invocation's history.
pub(super) fn populate_short_all_suffixes(
    plan: &mut NativePlanV1<'_>,
) -> Result<(), ExecutionError> {
    super::validate::short_limit_suffixes(plan)?;
    if plan.root.0 != 4 {
        return Err(relation_error());
    }
    populate_two_frame_suffixes(plan, crate::hir::FunctionId(1))
}

/// Shared bounded derivation for a proven two-function, nonrecursive root.
/// Callers must first validate the particular original-MIR closure and all
/// event templates; this helper does not prove those prerequisites itself.
fn populate_two_frame_suffixes(
    plan: &mut NativePlanV1<'_>,
    callee: FunctionId,
) -> Result<(), ExecutionError> {
    super::validate::relationships(plan)?;
    if plan.functions.len() != 2 || plan.operations.len() > 64 || callee == plan.root {
        return Err(relation_error());
    }
    let root_entry = entry_operation(plan, plan.root)?;
    let step_entry = entry_operation(plan, callee)?;
    let mut count = 0usize;
    for operation in &plan.operations {
        let facts = operation.facts.as_ref().ok_or_else(relation_error)?;
        count = count
            .checked_add(
                facts
                    .template
                    .iter()
                    .filter(|step| step.kind == EventKind::Cut)
                    .count(),
            )
            .ok_or_else(relation_error)?;
    }
    if count == 0 || count > 16_384 {
        return Err(relation_error());
    }
    let mut result = Vec::new();
    result
        .try_reserve_exact(count)
        .map_err(|_| relation_error())?;
    for (operation, op) in plan.operations.iter().enumerate() {
        let facts = op.facts.as_ref().ok_or_else(relation_error)?;
        let enter_index = if op.role == PlanRole::Entry {
            let mut positions = facts
                .template
                .iter()
                .enumerate()
                .filter(|(_, step)| step.kind == EventKind::ActivationEnter);
            let first = positions
                .next()
                .map(|(index, _)| index)
                .ok_or_else(relation_error)?;
            if positions.next().is_some() {
                return Err(relation_error());
            }
            Some(first)
        } else {
            None
        };
        let mut ancestors = [usize::MAX; 64];
        let mut ancestor_count = 0usize;
        let mut cursor = operation;
        loop {
            let mut rows = plan
                .relationships
                .iter()
                .filter(|row| row.operation as usize == cursor);
            let first = *rows.next().ok_or_else(relation_error)?;
            if rows.any(|row| row.parent_operation != first.parent_operation) {
                return Err(relation_error());
            }
            if first.parent_operation == NO_OPERATION {
                break;
            }
            let parent = first.parent_operation as usize;
            if ancestor_count >= ancestors.len() || ancestors[..ancestor_count].contains(&parent) {
                return Err(relation_error());
            }
            ancestors[ancestor_count] = parent;
            ancestor_count += 1;
            cursor = parent;
        }
        if cursor != root_entry {
            return Err(relation_error());
        }
        for (site, cut_step) in facts
            .template
            .iter()
            .enumerate()
            .filter(|(_, step)| step.kind == EventKind::Cut)
        {
            let cut = cut_step.cut.ok_or_else(relation_error)?;
            let (tag, primary, before, after) = match cut {
                CutKind::Fuel => (
                    1_u64,
                    4_u32,
                    EventOperand::CurrentFuel,
                    EventOperand::AttemptedFuel,
                ),
                CutKind::CallDepth => (2, 5, EventOperand::PriorCallDepth, EventOperand::CallDepth),
                CutKind::ExpressionDepth => (
                    3,
                    6,
                    EventOperand::PriorExpressionDepth,
                    EventOperand::ExpressionDepth,
                ),
                CutKind::LogicalStorage => (
                    4,
                    7,
                    EventOperand::CurrentStorage,
                    EventOperand::AttemptedStorage,
                ),
            };
            let before_enter = enter_index.is_some_and(|position| site < position);
            let in_root = op.function == plan.root;
            let in_step = op.function == callee;
            if !in_root && !in_step {
                return Err(relation_error());
            }
            let root_live = !(operation == root_entry && before_enter);
            let step_live = in_step && !(operation == step_entry && before_enter);
            let mut steps = Vec::new();
            steps.try_reserve_exact(4).map_err(|_| relation_error())?;
            let mut stop = template_base(
                EventKind::LimitStop,
                EventCondition::OnFailure,
                EventOperand::Constant(tag),
                before,
                after,
            );
            if operation == root_entry && before_enter {
                stop.activation = EventOperand::Constant(0);
            }
            if operation == step_entry && before_enter {
                stop.activation = EventOperand::ParentActivationId;
            }
            stop.cut = Some(cut);
            steps.push(stop);
            if step_live {
                let ancestor = ancestors[..ancestor_count]
                    .iter()
                    .copied()
                    .find(|index| plan.operations[*index].function == op.function)
                    .map(|index| u32::try_from(index).map_err(|_| relation_error()))
                    .transpose()?
                    .unwrap_or(NO_OPERATION);
                let mut leave = template_base(
                    EventKind::ActivationLeave,
                    EventCondition::OnFailure,
                    EventOperand::ActivationId,
                    pack32(
                        EventOperand::Constant(operation as u64),
                        EventOperand::Constant(u64::from(ancestor)),
                    ),
                    pack32(
                        EventOperand::Constant(u64::from(NO_OPERATION)),
                        EventOperand::Constant(3),
                    ),
                );
                leave.activation = EventOperand::ParentActivationId;
                steps.push(leave);
            }
            if root_live {
                let ancestor = ancestors[..ancestor_count]
                    .iter()
                    .copied()
                    .find(|index| plan.operations[*index].function == plan.root)
                    .map(|index| u32::try_from(index).map_err(|_| relation_error()))
                    .transpose()?
                    .unwrap_or(NO_OPERATION);
                let leaving = if in_step {
                    EventOperand::ParentActivationId
                } else {
                    EventOperand::ActivationId
                };
                let mut leave = template_base(
                    EventKind::ActivationLeave,
                    EventCondition::OnFailure,
                    leaving,
                    pack32(
                        EventOperand::Constant(operation as u64),
                        EventOperand::Constant(u64::from(ancestor)),
                    ),
                    pack32(
                        EventOperand::Constant(u64::from(NO_OPERATION)),
                        EventOperand::Constant(3),
                    ),
                );
                leave.activation = EventOperand::Constant(0);
                steps.push(leave);
            }
            let mut terminal = template_base(
                EventKind::Terminal,
                EventCondition::OnFailure,
                EventOperand::Constant(u64::from(primary)),
                EventOperand::CurrentFuel,
                EventOperand::StorageHighWater,
            );
            if operation == root_entry && before_enter {
                terminal.activation = EventOperand::Constant(0);
            }
            if operation == step_entry && before_enter {
                terminal.activation = EventOperand::ParentActivationId;
            }
            steps.push(terminal);
            let length = steps.len();
            for (index, step) in steps.iter_mut().enumerate() {
                step.success_target = if index + 1 < length {
                    ExitTarget::Continue(index + 1)
                } else {
                    ExitTarget::LimitUnwind
                };
                step.failure_target = ExitTarget::LimitUnwind;
            }
            let storage_ordinal = if cut == CutKind::LogicalStorage {
                let mut previous = 0usize;
                let mut optional = false;
                for step in &facts.template[..site] {
                    if step.kind == EventKind::Cut && step.cut == Some(CutKind::LogicalStorage) {
                        previous = previous.checked_add(1).ok_or_else(relation_error)?;
                        optional |= step.condition == EventCondition::OnGrowth;
                    }
                }
                if optional {
                    None
                } else {
                    Some(u16::try_from(previous).map_err(|_| relation_error())?)
                }
            } else {
                None
            };
            result.push(LimitSuffix {
                operation,
                cut,
                cut_template_index: site,
                storage_ordinal,
                primary,
                steps,
            });
        }
    }
    if result.len() != count {
        return Err(relation_error());
    }
    plan.limit_suffixes = result;
    Ok(())
}

/// Populate the currently modeled normal and forced-RHS `short` operation
/// templates and fixed neighbor cuts. This is a proposal builder only: the
/// remaining whole-plan occurrence, liveness, full configured-limit suffix,
/// generated-responsibility, association and seal proofs must all succeed
/// independently before any emitter may consume a ValidatedPlan.
pub(super) fn populate_short_proposal(plan: &mut NativePlanV1<'_>) -> Result<(), ExecutionError> {
    if plan.root.0 != 4
        || plan.operations.iter().any(|op| op.facts.is_some())
        || !plan.geometry.is_empty()
        || !plan.limit_suffixes.is_empty()
    {
        return Err(relation_error());
    }
    populate_short_root_entry(plan)?;
    populate_short_root_return(plan)?;
    populate_short_and(plan)?;
    populate_short_left_literal(plan)?;
    populate_short_forced_leaves(plan)?;
    populate_short_forced_call(plan)?;
    populate_short_forced_step_entry(plan)?;
    populate_short_forced_step_binary(plan)?;
    populate_short_forced_step_return(plan)?;
    populate_short_forced_equality(plan)?;
    super::geometry::populate_short_geometry(plan).map_err(|_| relation_error())?;
    populate_short_neighbor_suffixes(plan)?;
    super::validate::template_linkage(plan)?;
    super::validate::geometry_arithmetic(plan)?;
    super::validate::scalar_pairings(plan)?;
    super::validate::short_limit_suffixes(plan)?;
    populate_short_all_suffixes(plan)?;
    super::validate::short_all_limit_suffixes(plan)?;
    Ok(())
}

fn wide_color_at(
    plan: &NativePlanV1<'_>,
    operation: usize,
    within: u16,
    role: super::liveness::SiteRole,
) -> Result<u16, ExecutionError> {
    let proof = super::liveness::validate_wide_liveness(plan).map_err(|_| relation_error())?;
    let mut sites = proof
        .sites()
        .iter()
        .zip(proof.colors())
        .filter(|(site, _)| {
            site.key.operation as usize == operation
                && site.key.within_operation == within
                && site.role == role
        });
    let color = *sites
        .next()
        .map(|(_, color)| color)
        .ok_or_else(relation_error)?;
    if sites.next().is_some() {
        return Err(relation_error());
    }
    Ok(color)
}

/// The wide root entry emits the same ABI transitions as short's root entry,
/// with independently derived wide geometry and original-MIR identities.
pub(super) fn populate_wide_root_entry(plan: &mut NativePlanV1<'_>) -> Result<(), ExecutionError> {
    super::validate::structural(plan)?;
    super::validate::relationships(plan)?;
    super::validate::edges(plan)?;
    if plan.root.0 != 6 {
        return Err(relation_error());
    }
    let root = root_relationship(plan)?;
    let entry = root.operation as usize;
    if plan.operations[entry].facts.is_some() {
        return Err(relation_error());
    }
    let (book, published) =
        super::geometry::wide_neighbors(plan, 952).map_err(|_| relation_error())?;
    super::validate::wide_neighbors(plan, 952, &book, published)?;
    if !published
        || book
            .rows()
            .iter()
            .filter(|cut| cut.operation == entry && cut.publication == Publication::Frame)
            .count()
            != 1
        || book
            .rows()
            .iter()
            .filter(|cut| {
                cut.operation == entry
                    && cut.publication == Publication::Task
                    && cut.components.len() == 1
                    && cut.components[0].vector == GeometryVector::Tasks
                    && cut.components[0].grows
            })
            .count()
            != 1
    {
        return Err(relation_error());
    }
    let mut template = Vec::new();
    template
        .try_reserve_exact(7)
        .map_err(|_| relation_error())?;
    let mut fuel = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(1),
        EventOperand::CurrentFuel,
        EventOperand::AttemptedFuel,
    );
    fuel.cut = Some(CutKind::Fuel);
    template.push(fuel);
    template.push(template_base(
        EventKind::OpReached,
        EventCondition::Always,
        EventOperand::WorkId,
        EventOperand::Pack32_16_16(
            Box::new(EventOperand::ParentWorkId),
            Box::new(EventOperand::Constant(u64::from(NO_OPERAND))),
            Box::new(EventOperand::Constant(0)),
        ),
        pack32(
            EventOperand::ContinuationOperation,
            EventOperand::ProducerOperation,
        ),
    ));
    let mut depth = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(2),
        EventOperand::PriorCallDepth,
        EventOperand::CallDepth,
    );
    depth.cut = Some(CutKind::CallDepth);
    template.push(depth);
    let mut frame = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(4),
        EventOperand::CurrentStorage,
        EventOperand::AttemptedStorage,
    );
    frame.cut = Some(CutKind::LogicalStorage);
    template.push(frame);
    template.push(template_base(
        EventKind::ActivationEnter,
        EventCondition::OnSuccess,
        EventOperand::ActivationId,
        pack32(
            EventOperand::Constant(plan.root.0 as u64),
            EventOperand::Constant(u64::from(NO_OPERATION)),
        ),
        EventOperand::Pack32_16_16(
            Box::new(EventOperand::Constant(u64::from(NO_OPERATION))),
            Box::new(EventOperand::Constant(0)),
            Box::new(EventOperand::Constant(u64::from(NO_OPERAND))),
        ),
    ));
    let mut drive = template_base(
        EventKind::Cut,
        EventCondition::OnGrowth,
        EventOperand::Constant(4),
        EventOperand::CurrentStorage,
        EventOperand::AttemptedStorage,
    );
    drive.cut = Some(CutKind::LogicalStorage);
    drive.growth_component = Some(0);
    template.push(drive);
    let mut complete = template_base(
        EventKind::OpComplete,
        EventCondition::OnSuccess,
        EventOperand::WorkId,
        pack32(
            EventOperand::Constant(4),
            EventOperand::Constant(u64::from(NO_OPERATION)),
        ),
        pack32(
            EventOperand::Constant(0),
            EventOperand::Constant(u64::from(NO_OPERATION)),
        ),
    );
    complete.completion = Some(Completion {
        disposition: CompletionDisposition::Terminal,
        result_slot: None,
        target: CompletionTarget::NoSuccessor,
    });
    template.push(complete);
    finish_template(&mut template);
    for step in &mut template[..5] {
        step.activation = EventOperand::Constant(0);
    }
    plan.operations[entry].facts = Some(OperationFacts {
        fuel_charge: 1,
        structural_depth: 0,
        continuation: None,
        slots: Vec::new(),
        template,
        responsibility: Responsibility::Generated,
    });
    Ok(())
}

/// Derive the seed's formed MIN literal and the root Binary's raw 1 literal.
/// The latter's publication cut distinguishes the fixed 951/952 neighbors.
pub(super) fn populate_wide_literals(plan: &mut NativePlanV1<'_>) -> Result<(), ExecutionError> {
    use crate::{
        ast::BinaryOp,
        hir::{ExprKind, ExprType},
    };
    super::validate::structural(plan)?;
    super::validate::relationships(plan)?;
    if plan.root.0 != 6 {
        return Err(relation_error());
    }
    let (lower, lower_published) =
        super::geometry::wide_neighbors(plan, 951).map_err(|_| relation_error())?;
    let (upper, upper_published) =
        super::geometry::wide_neighbors(plan, 952).map_err(|_| relation_error())?;
    super::validate::wide_neighbors(plan, 951, &lower, lower_published)?;
    super::validate::wide_neighbors(plan, 952, &upper, upper_published)?;
    if lower_published || !upper_published || lower.current() != 904 || upper.current() != 952 {
        return Err(relation_error());
    }
    let mut returns = plan
        .operations
        .iter()
        .enumerate()
        .filter(|(_, op)| op.function.0 == 6 && op.role == PlanRole::Terminator);
    let root_return = returns.next().map(|(i, _)| i).ok_or_else(relation_error)?;
    if returns.next().is_some() {
        return Err(relation_error());
    }
    let binary = *plan.operations[root_return]
        .children
        .first()
        .ok_or_else(relation_error)?;
    let binary_op = plan.operations.get(binary).ok_or_else(relation_error)?;
    if binary_op.children.len() != 2
        || !matches!(
            binary_op.expression.as_ref().map(|e| &e.kind),
            Some(ExprKind::Binary {
                op: BinaryOp::Subtract,
                ..
            })
        )
    {
        return Err(relation_error());
    }
    let raw = binary_op.children[1];
    let mut seeds = plan
        .operations
        .iter()
        .enumerate()
        .filter(|(_, op)| op.function.0 == 5 && op.role == PlanRole::Terminator);
    let seed_return = seeds.next().map(|(i, _)| i).ok_or_else(relation_error)?;
    if seeds.next().is_some() {
        return Err(relation_error());
    }
    let formed = *plan.operations[seed_return]
        .children
        .first()
        .ok_or_else(relation_error)?;
    if plan.operations[raw].facts.is_some()
        || plan.operations[formed].facts.is_some()
        || !matches!(plan.operations[raw].expression.as_ref(), Some(expr)
            if expr.ty == ExprType::IntegerLiteral && matches!(&expr.kind, ExprKind::IntegerLiteral(1)))
        || !matches!(plan.operations[formed].expression.as_ref(), Some(expr)
            if expr.ty == ExprType::Range(crate::hir::RangeTypeId(2)) &&
                matches!(&expr.kind, ExprKind::FormedRangeLiteral(value) if *value == i64::MIN))
    {
        return Err(relation_error());
    }
    let raw_color = wide_color_at(plan, raw, 0, super::liveness::SiteRole::Expression)?;
    let formed_color = wide_color_at(plan, formed, 0, super::liveness::SiteRole::Expression)?;
    let raw_facts = scalar_leaf_template(
        plan,
        raw,
        SlotRole::Expression,
        raw_color,
        0xffff_fffd,
        2,
        binary,
        binary,
        LifetimePath::RangeTrap,
        Some(1),
        None,
    )?;
    let formed_facts = scalar_leaf_template(
        plan,
        formed,
        SlotRole::Expression,
        formed_color,
        2,
        1,
        seed_return,
        seed_return,
        LifetimePath::RangeTrap,
        Some(i64::MIN),
        None,
    )?;
    plan.operations[raw].facts = Some(raw_facts);
    plan.operations[formed].facts = Some(formed_facts);
    Ok(())
}

/// Derive the zero-argument wide_seed Call. Its result color is designated
/// while the callee runs; the Return owns the actual result reservation.
pub(super) fn populate_wide_call(plan: &mut NativePlanV1<'_>) -> Result<(), ExecutionError> {
    use crate::{
        ast::BinaryOp,
        hir::{ExprKind, ExprType},
    };
    super::validate::structural(plan)?;
    super::validate::relationships(plan)?;
    let (book, published) =
        super::geometry::wide_neighbors(plan, 952).map_err(|_| relation_error())?;
    super::validate::wide_neighbors(plan, 952, &book, published)?;
    if plan.root.0 != 6 || !published {
        return Err(relation_error());
    }
    let mut returns = plan
        .operations
        .iter()
        .enumerate()
        .filter(|(_, op)| op.function.0 == 6 && op.role == PlanRole::Terminator);
    let ret = returns.next().map(|(i, _)| i).ok_or_else(relation_error)?;
    if returns.next().is_some() {
        return Err(relation_error());
    }
    let binary = *plan.operations[ret]
        .children
        .first()
        .ok_or_else(relation_error)?;
    let binary_op = plan.operations.get(binary).ok_or_else(relation_error)?;
    if binary_op.children.len() != 2
        || !matches!(
            binary_op.expression.as_ref().map(|e| &e.kind),
            Some(ExprKind::Binary {
                op: BinaryOp::Subtract,
                ..
            })
        )
    {
        return Err(relation_error());
    }
    let call = binary_op.children[0];
    let op = plan.operations.get(call).ok_or_else(relation_error)?;
    if op.facts.is_some()
        || !op.children.is_empty()
        || !matches!(op.expression.as_ref(), Some(expr)
        if expr.ty == ExprType::Range(crate::hir::RangeTypeId(2)) &&
            matches!(&expr.kind, ExprKind::Call { function, arguments } if function.0 == 5 && arguments.is_empty()))
    {
        return Err(relation_error());
    }
    let entry = entry_operation(plan, crate::hir::FunctionId(5))?;
    let incoming = operand_relationship(plan, binary, 0)?;
    let callee = contained_relationship(plan, call, call, entry, None)?;
    if incoming.operation as usize != call || !relationship_matches(plan, callee) {
        return Err(relation_error());
    }
    let color = wide_color_at(plan, call, 0, super::liveness::SiteRole::CallResult)?;
    let call_id = u32::try_from(call).map_err(|_| relation_error())?;
    let mut exits = Vec::new();
    exits.try_reserve_exact(1).map_err(|_| relation_error())?;
    exits.push(LifetimeExit {
        path: LifetimePath::RangeTrap,
        operation: binary,
        kind: LifetimeExitKind::Vacant,
    });
    let mut slots = Vec::new();
    slots.try_reserve_exact(1).map_err(|_| relation_error())?;
    slots.push(SlotSite {
        operation: call,
        role: SlotRole::CallResult,
        subject: call_id,
        owner_function: op.function,
        value_kind: SlotValueKind::Range,
        nominal_type: 2,
        activation: ActivationSource::Current,
        generation: GenerationRule::FirstForSemanticIdentity,
        color,
        exits,
    });
    let mut template = Vec::new();
    template
        .try_reserve_exact(5)
        .map_err(|_| relation_error())?;
    let mut fuel = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(1),
        EventOperand::CurrentFuel,
        EventOperand::AttemptedFuel,
    );
    fuel.cut = Some(CutKind::Fuel);
    template.push(fuel);
    template.push(template_base(
        EventKind::OpReached,
        EventCondition::Always,
        EventOperand::WorkId,
        EventOperand::Pack32_16_16(
            Box::new(EventOperand::ParentWorkId),
            Box::new(EventOperand::Constant(u64::from(incoming.operand_ordinal))),
            Box::new(EventOperand::Constant(u64::from(
                incoming.parent_operand_arity,
            ))),
        ),
        pack32(
            EventOperand::ContinuationOperation,
            EventOperand::ProducerOperation,
        ),
    ));
    let mut depth = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(3),
        EventOperand::PriorExpressionDepth,
        EventOperand::ExpressionDepth,
    );
    depth.cut = Some(CutKind::ExpressionDepth);
    template.push(depth);
    let mut suspend = template_base(
        EventKind::OpSuspend,
        EventCondition::OnSuccess,
        EventOperand::WorkId,
        pack32(
            EventOperand::ChildWorkId,
            EventOperand::Constant(u64::from(callee.operation)),
        ),
        pack32(
            EventOperand::Constant(u64::from(call_id)),
            EventOperand::Constant(2),
        ),
    );
    suspend.child = Some(entry);
    suspend.suspension_reason = Some(SuspensionReason::Call);
    template.push(suspend);
    let mut complete = template_base(
        EventKind::OpComplete,
        EventCondition::OnSuccess,
        EventOperand::WorkId,
        pack32(
            EventOperand::Constant(1),
            EventOperand::Constant(u64::from(color)),
        ),
        pack32(
            EventOperand::ParentWorkId,
            EventOperand::Constant(u64::from(incoming.parent_operation)),
        ),
    );
    complete.completion = Some(Completion {
        disposition: CompletionDisposition::Value,
        result_slot: Some(color),
        target: CompletionTarget::ResumeParent {
            parent_operation: incoming.parent_operation,
        },
    });
    template.push(complete);
    finish_template(&mut template);
    plan.operations[call].facts = Some(OperationFacts {
        fuel_charge: 1,
        structural_depth: 2,
        continuation: Some(binary),
        slots,
        template,
        responsibility: Responsibility::Generated,
    });
    Ok(())
}

/// Zero-parameter wide_seed entry. Its first Drive does not grow Task storage
/// in the approved wide trace; no callee frame exists until ACT_ENTER.
pub(super) fn populate_wide_seed_entry(plan: &mut NativePlanV1<'_>) -> Result<(), ExecutionError> {
    use crate::{ast::BinaryOp, hir::ExprKind};
    super::validate::structural(plan)?;
    super::validate::relationships(plan)?;
    let (book, published) =
        super::geometry::wide_neighbors(plan, 952).map_err(|_| relation_error())?;
    super::validate::wide_neighbors(plan, 952, &book, published)?;
    if plan.root.0 != 6 || !published {
        return Err(relation_error());
    }
    let mut binaries = plan.operations.iter().enumerate().filter(|(_, op)| {
        op.function.0 == 6
            && matches!(
                op.expression.as_ref().map(|e| &e.kind),
                Some(ExprKind::Binary {
                    op: BinaryOp::Subtract,
                    ..
                })
            )
    });
    let binary = binaries.next().map(|(i, _)| i).ok_or_else(relation_error)?;
    if binaries.next().is_some() {
        return Err(relation_error());
    }
    let call = *plan.operations[binary]
        .children
        .first()
        .ok_or_else(relation_error)?;
    let entry = entry_operation(plan, crate::hir::FunctionId(5))?;
    if plan.operations[entry].facts.is_some() {
        return Err(relation_error());
    }
    let incoming = contained_relationship(plan, call, call, entry, None)?;
    if !relationship_matches(plan, incoming)
        || book.rows().iter().any(|cut| {
            cut.operation == entry
                && cut.publication == Publication::Task
                && cut.components.iter().any(|part| part.grows)
        })
    {
        return Err(relation_error());
    }
    let result_color = wide_color_at(plan, call, 0, super::liveness::SiteRole::CallResult)?;
    let call_id = u32::try_from(call).map_err(|_| relation_error())?;
    let mut template = Vec::new();
    template
        .try_reserve_exact(6)
        .map_err(|_| relation_error())?;
    let mut fuel = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(1),
        EventOperand::CurrentFuel,
        EventOperand::AttemptedFuel,
    );
    fuel.cut = Some(CutKind::Fuel);
    template.push(fuel);
    template.push(template_base(
        EventKind::OpReached,
        EventCondition::Always,
        EventOperand::WorkId,
        EventOperand::Pack32_16_16(
            Box::new(EventOperand::ParentWorkId),
            Box::new(EventOperand::Constant(u64::from(NO_OPERAND))),
            Box::new(EventOperand::Constant(0)),
        ),
        pack32(
            EventOperand::ContinuationOperation,
            EventOperand::ProducerOperation,
        ),
    ));
    let mut depth = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(2),
        EventOperand::PriorCallDepth,
        EventOperand::CallDepth,
    );
    depth.cut = Some(CutKind::CallDepth);
    template.push(depth);
    let mut storage = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(4),
        EventOperand::CurrentStorage,
        EventOperand::AttemptedStorage,
    );
    storage.cut = Some(CutKind::LogicalStorage);
    template.push(storage);
    template.push(template_base(
        EventKind::ActivationEnter,
        EventCondition::OnSuccess,
        EventOperand::ActivationId,
        pack32(
            EventOperand::Constant(5),
            EventOperand::Constant(u64::from(call_id)),
        ),
        EventOperand::Pack32_16_16(
            Box::new(EventOperand::Constant(u64::from(call_id))),
            Box::new(EventOperand::Constant(0)),
            Box::new(EventOperand::Constant(u64::from(result_color))),
        ),
    ));
    let mut complete = template_base(
        EventKind::OpComplete,
        EventCondition::OnSuccess,
        EventOperand::WorkId,
        pack32(
            EventOperand::Constant(1),
            EventOperand::Constant(u64::from(result_color)),
        ),
        pack32(
            EventOperand::ParentWorkId,
            EventOperand::Constant(u64::from(call_id)),
        ),
    );
    complete.completion = Some(Completion {
        disposition: CompletionDisposition::Value,
        result_slot: Some(result_color),
        target: CompletionTarget::ResumeParent {
            parent_operation: call_id,
        },
    });
    template.push(complete);
    finish_template(&mut template);
    for step in &mut template[..5] {
        step.activation = EventOperand::ParentActivationId;
    }
    plan.operations[entry].facts = Some(OperationFacts {
        fuel_charge: 1,
        structural_depth: 0,
        continuation: Some(call),
        slots: Vec::new(),
        template,
        responsibility: Responsibility::Generated,
    });
    Ok(())
}

/// Successful wide_seed Return: copy its actual MIN value into the caller's
/// designated CallResult generation before retiring the callee activation.
pub(super) fn populate_wide_seed_return(plan: &mut NativePlanV1<'_>) -> Result<(), ExecutionError> {
    use crate::{ast::BinaryOp, hir::ExprKind};
    super::validate::structural(plan)?;
    super::validate::relationships(plan)?;
    let (book, published) =
        super::geometry::wide_neighbors(plan, 952).map_err(|_| relation_error())?;
    super::validate::wide_neighbors(plan, 952, &book, published)?;
    if plan.root.0 != 6 || !published {
        return Err(relation_error());
    }
    let mut binaries = plan.operations.iter().enumerate().filter(|(_, op)| {
        op.function.0 == 6
            && matches!(
                op.expression.as_ref().map(|e| &e.kind),
                Some(ExprKind::Binary {
                    op: BinaryOp::Subtract,
                    ..
                })
            )
    });
    let binary = binaries.next().map(|(i, _)| i).ok_or_else(relation_error)?;
    if binaries.next().is_some() {
        return Err(relation_error());
    }
    let call = *plan.operations[binary]
        .children
        .first()
        .ok_or_else(relation_error)?;
    let entry = entry_operation(plan, crate::hir::FunctionId(5))?;
    let function = plan
        .functions
        .iter()
        .find(|f| f.id.0 == 5)
        .ok_or_else(relation_error)?;
    let ret = block_first(plan, function.id, function.entry)?;
    if plan.operations[ret].role != PlanRole::Terminator
        || plan.operations[ret].facts.is_some()
        || plan.operations[ret].children.len() != 1
    {
        return Err(relation_error());
    }
    let formed = plan.operations[ret].children[0];
    let incoming = contained_relationship(plan, entry, entry, ret, None)?;
    let operand = operand_relationship(plan, ret, 0)?;
    if !relationship_matches(plan, incoming) || operand.operation as usize != formed {
        return Err(relation_error());
    }
    let source_color = wide_color_at(plan, formed, 0, super::liveness::SiteRole::Expression)?;
    let result_color = wide_color_at(plan, call, 0, super::liveness::SiteRole::CallResult)?;
    if source_color == result_color {
        return Err(relation_error());
    }
    let ret_id = u32::try_from(ret).map_err(|_| relation_error())?;
    let call_id = u32::try_from(call).map_err(|_| relation_error())?;
    let mut template = Vec::new();
    template
        .try_reserve_exact(10)
        .map_err(|_| relation_error())?;
    let mut fuel = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(1),
        EventOperand::CurrentFuel,
        EventOperand::AttemptedFuel,
    );
    fuel.cut = Some(CutKind::Fuel);
    template.push(fuel);
    template.push(template_base(
        EventKind::OpReached,
        EventCondition::Always,
        EventOperand::WorkId,
        EventOperand::Pack32_16_16(
            Box::new(EventOperand::ParentWorkId),
            Box::new(EventOperand::Constant(u64::from(NO_OPERAND))),
            Box::new(EventOperand::Constant(0)),
        ),
        pack32(
            EventOperand::ContinuationOperation,
            EventOperand::ProducerOperation,
        ),
    ));
    let mut task = template_base(
        EventKind::Cut,
        EventCondition::OnGrowth,
        EventOperand::Constant(4),
        EventOperand::CurrentStorage,
        EventOperand::AttemptedStorage,
    );
    task.cut = Some(CutKind::LogicalStorage);
    task.growth_component = Some(0);
    template.push(task);
    let mut suspend = template_base(
        EventKind::OpSuspend,
        EventCondition::OnSuccess,
        EventOperand::WorkId,
        pack32(
            EventOperand::ChildWorkId,
            EventOperand::Constant(u64::from(operand.operation)),
        ),
        pack32(
            EventOperand::Constant(u64::from(ret_id)),
            EventOperand::Constant(1),
        ),
    );
    suspend.child = Some(formed);
    suspend.suspension_reason = Some(SuspensionReason::Child);
    template.push(suspend);
    let mut storage = template_base(
        EventKind::Cut,
        EventCondition::OnSuccess,
        EventOperand::Constant(4),
        EventOperand::CurrentStorage,
        EventOperand::AttemptedStorage,
    );
    storage.cut = Some(CutKind::LogicalStorage);
    template.push(storage);
    let mut reserve = template_base(
        EventKind::SlotWrite,
        EventCondition::OnSuccess,
        EventOperand::Constant(u64::from(result_color) | (1_u64 << 16)),
        EventOperand::Pack32_16_16(
            Box::new(EventOperand::NextSlotGeneration(result_color)),
            Box::new(EventOperand::Constant(6)),
            Box::new(EventOperand::Constant(1)),
        ),
        pack32(
            EventOperand::Constant(u64::from(call_id)),
            EventOperand::Constant(2),
        ),
    );
    reserve.activation = EventOperand::ParentActivationId;
    reserve.destination_slot = Some(result_color);
    reserve.slot_action = Some(SlotAction::Reserve);
    template.push(reserve);
    let mut transfer = template_base(
        EventKind::SlotTransfer,
        EventCondition::OnCopy,
        EventOperand::Constant(u64::from(source_color) | (u64::from(result_color) << 16)),
        pack32(
            EventOperand::SlotGeneration(source_color),
            EventOperand::SlotGeneration(result_color),
        ),
        pack32(EventOperand::ParentActivationId, EventOperand::Constant(1)),
    );
    transfer.source_slot = Some(source_color);
    transfer.destination_slot = Some(result_color);
    transfer.transfer = Some(Transfer::Copy);
    template.push(transfer);
    let mut vacate = template_base(
        EventKind::SlotWrite,
        EventCondition::OnCopy,
        EventOperand::Constant(u64::from(source_color) | (4_u64 << 16)),
        EventOperand::Constant(0),
        EventOperand::Constant(0),
    );
    vacate.source_slot = Some(source_color);
    vacate.slot_action = Some(SlotAction::Vacate);
    template.push(vacate);
    let mut leave = template_base(
        EventKind::ActivationLeave,
        EventCondition::OnSuccess,
        EventOperand::ActivationId,
        pack32(
            EventOperand::Constant(u64::from(ret_id)),
            EventOperand::Constant(u64::from(call_id)),
        ),
        pack32(
            EventOperand::Constant(u64::from(result_color)),
            EventOperand::Constant(1),
        ),
    );
    leave.activation = EventOperand::ParentActivationId;
    template.push(leave);
    let mut complete = template_base(
        EventKind::OpComplete,
        EventCondition::OnSuccess,
        EventOperand::WorkId,
        pack32(
            EventOperand::Constant(1),
            EventOperand::Constant(u64::from(result_color)),
        ),
        pack32(
            EventOperand::ParentWorkId,
            EventOperand::Constant(u64::from(incoming.parent_operation)),
        ),
    );
    complete.completion = Some(Completion {
        disposition: CompletionDisposition::Value,
        result_slot: Some(result_color),
        target: CompletionTarget::ResumeParent {
            parent_operation: incoming.parent_operation,
        },
    });
    template.push(complete);
    finish_template(&mut template);
    plan.operations[ret].facts = Some(OperationFacts {
        fuel_charge: 1,
        structural_depth: 0,
        continuation: Some(entry),
        slots: Vec::new(),
        template,
        responsibility: Responsibility::Generated,
    });
    Ok(())
}

/// Root Return retains the actual Range result only on the successful path;
/// the approved MIN-1 path leaves this operation suspended and delivers none.
pub(super) fn populate_wide_root_return(plan: &mut NativePlanV1<'_>) -> Result<(), ExecutionError> {
    use crate::{ast::BinaryOp, hir::ExprKind};
    super::validate::structural(plan)?;
    super::validate::relationships(plan)?;
    let (book, published) =
        super::geometry::wide_neighbors(plan, 952).map_err(|_| relation_error())?;
    super::validate::wide_neighbors(plan, 952, &book, published)?;
    if plan.root.0 != 6 || !published {
        return Err(relation_error());
    }
    let entry = entry_operation(plan, plan.root)?;
    let function = plan
        .functions
        .iter()
        .find(|f| f.id == plan.root)
        .ok_or_else(relation_error)?;
    let ret = block_first(plan, function.id, function.entry)?;
    if plan.operations[ret].role != PlanRole::Terminator
        || plan.operations[ret].facts.is_some()
        || plan.operations[ret].children.len() != 1
    {
        return Err(relation_error());
    }
    let binary = plan.operations[ret].children[0];
    if !matches!(
        plan.operations
            .get(binary)
            .and_then(|op| op.expression.as_ref())
            .map(|e| &e.kind),
        Some(ExprKind::Binary {
            op: BinaryOp::Subtract,
            ..
        })
    ) {
        return Err(relation_error());
    }
    let incoming = contained_relationship(plan, entry, entry, ret, None)?;
    let operand = operand_relationship(plan, ret, 0)?;
    if !relationship_matches(plan, incoming) || operand.operation as usize != binary {
        return Err(relation_error());
    }
    let source_color = wide_color_at(plan, binary, 0, super::liveness::SiteRole::Expression)?;
    let delivery_color = wide_color_at(plan, ret, 0, super::liveness::SiteRole::ReturnDelivery)?;
    if source_color == delivery_color {
        return Err(relation_error());
    }
    let ret_id = u32::try_from(ret).map_err(|_| relation_error())?;
    let mut exits = Vec::new();
    exits.try_reserve_exact(1).map_err(|_| relation_error())?;
    exits.push(LifetimeExit {
        path: LifetimePath::Normal,
        operation: ret,
        kind: LifetimeExitKind::RetainedAtTerminal,
    });
    let mut slots = Vec::new();
    slots.try_reserve_exact(1).map_err(|_| relation_error())?;
    slots.push(SlotSite {
        operation: ret,
        role: SlotRole::ReturnDelivery,
        subject: ret_id,
        owner_function: plan.root,
        value_kind: SlotValueKind::Range,
        nominal_type: 2,
        activation: ActivationSource::Current,
        generation: GenerationRule::FirstForSemanticIdentity,
        color: delivery_color,
        exits,
    });
    let mut template = Vec::new();
    template
        .try_reserve_exact(12)
        .map_err(|_| relation_error())?;
    let mut fuel = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(1),
        EventOperand::CurrentFuel,
        EventOperand::AttemptedFuel,
    );
    fuel.cut = Some(CutKind::Fuel);
    template.push(fuel);
    template.push(template_base(
        EventKind::OpReached,
        EventCondition::Always,
        EventOperand::WorkId,
        EventOperand::Pack32_16_16(
            Box::new(EventOperand::ParentWorkId),
            Box::new(EventOperand::Constant(u64::from(NO_OPERAND))),
            Box::new(EventOperand::Constant(0)),
        ),
        pack32(
            EventOperand::ContinuationOperation,
            EventOperand::ProducerOperation,
        ),
    ));
    let mut task = template_base(
        EventKind::Cut,
        EventCondition::OnGrowth,
        EventOperand::Constant(4),
        EventOperand::CurrentStorage,
        EventOperand::AttemptedStorage,
    );
    task.cut = Some(CutKind::LogicalStorage);
    task.growth_component = Some(0);
    template.push(task);
    let mut suspend = template_base(
        EventKind::OpSuspend,
        EventCondition::OnSuccess,
        EventOperand::WorkId,
        pack32(
            EventOperand::ChildWorkId,
            EventOperand::Constant(u64::from(operand.operation)),
        ),
        pack32(
            EventOperand::Constant(u64::from(ret_id)),
            EventOperand::Constant(1),
        ),
    );
    suspend.child = Some(binary);
    suspend.suspension_reason = Some(SuspensionReason::Child);
    template.push(suspend);
    let mut storage = template_base(
        EventKind::Cut,
        EventCondition::OnSuccess,
        EventOperand::Constant(4),
        EventOperand::CurrentStorage,
        EventOperand::AttemptedStorage,
    );
    storage.cut = Some(CutKind::LogicalStorage);
    template.push(storage);
    let mut reserve = template_base(
        EventKind::SlotWrite,
        EventCondition::OnSuccess,
        EventOperand::Constant(u64::from(delivery_color) | (1_u64 << 16)),
        EventOperand::Pack32_16_16(
            Box::new(EventOperand::NextSlotGeneration(delivery_color)),
            Box::new(EventOperand::Constant(7)),
            Box::new(EventOperand::Constant(1)),
        ),
        pack32(
            EventOperand::Constant(u64::from(ret_id)),
            EventOperand::Constant(2),
        ),
    );
    reserve.destination_slot = Some(delivery_color);
    reserve.slot_action = Some(SlotAction::Reserve);
    template.push(reserve);
    let mut transfer = template_base(
        EventKind::SlotTransfer,
        EventCondition::OnCopy,
        EventOperand::Constant(u64::from(source_color) | (u64::from(delivery_color) << 16)),
        pack32(
            EventOperand::SlotGeneration(source_color),
            EventOperand::SlotGeneration(delivery_color),
        ),
        pack32(EventOperand::ActivationId, EventOperand::Constant(1)),
    );
    transfer.source_slot = Some(source_color);
    transfer.destination_slot = Some(delivery_color);
    transfer.transfer = Some(Transfer::Copy);
    template.push(transfer);
    let mut vacate = template_base(
        EventKind::SlotWrite,
        EventCondition::OnCopy,
        EventOperand::Constant(u64::from(source_color) | (4_u64 << 16)),
        EventOperand::Constant(0),
        EventOperand::Constant(0),
    );
    vacate.source_slot = Some(source_color);
    vacate.slot_action = Some(SlotAction::Vacate);
    template.push(vacate);
    let mut leave = template_base(
        EventKind::ActivationLeave,
        EventCondition::OnSuccess,
        EventOperand::ActivationId,
        pack32(
            EventOperand::Constant(u64::from(ret_id)),
            EventOperand::Constant(u64::from(NO_OPERATION)),
        ),
        pack32(
            EventOperand::Constant(u64::from(delivery_color)),
            EventOperand::Constant(1),
        ),
    );
    leave.activation = EventOperand::Constant(0);
    template.push(leave);
    template.push(template_base(
        EventKind::ReturnDeliver,
        EventCondition::OnSuccess,
        EventOperand::Constant(u64::from(delivery_color)),
        EventOperand::ValueBits {
            slot: delivery_color,
            half: 0,
        },
        EventOperand::Constant(0),
    ));
    let mut complete = template_base(
        EventKind::OpComplete,
        EventCondition::OnSuccess,
        EventOperand::WorkId,
        pack32(
            EventOperand::Constant(1),
            EventOperand::Constant(u64::from(delivery_color)),
        ),
        pack32(
            EventOperand::ParentWorkId,
            EventOperand::Constant(u64::from(incoming.parent_operation)),
        ),
    );
    complete.completion = Some(Completion {
        disposition: CompletionDisposition::Value,
        result_slot: Some(delivery_color),
        target: CompletionTarget::ResumeParent {
            parent_operation: incoming.parent_operation,
        },
    });
    template.push(complete);
    template.push(template_base(
        EventKind::Terminal,
        EventCondition::OnSuccess,
        EventOperand::Constant(2),
        EventOperand::CurrentFuel,
        EventOperand::StorageHighWater,
    ));
    finish_template(&mut template);
    plan.operations[ret].facts = Some(OperationFacts {
        fuel_charge: 1,
        structural_depth: 0,
        continuation: Some(entry),
        slots,
        template,
        responsibility: Responsibility::Generated,
    });
    Ok(())
}

/// Derive the wide subtraction's trapping and successful alternatives. Its
/// 951 prefix suspends after both child relations and never emits completion;
/// the 952 path resumes and emits exactly the one-activation trap suffix.
pub(super) fn populate_wide_binary(plan: &mut NativePlanV1<'_>) -> Result<(), ExecutionError> {
    use crate::{
        ast::BinaryOp,
        hir::{ExprKind, ExprType},
    };
    super::validate::structural(plan)?;
    super::validate::relationships(plan)?;
    let (lower, lower_published) =
        super::geometry::wide_neighbors(plan, 951).map_err(|_| relation_error())?;
    let (upper, upper_published) =
        super::geometry::wide_neighbors(plan, 952).map_err(|_| relation_error())?;
    super::validate::wide_neighbors(plan, 951, &lower, lower_published)?;
    super::validate::wide_neighbors(plan, 952, &upper, upper_published)?;
    if plan.root.0 != 6
        || lower_published
        || !upper_published
        || lower.current() != 904
        || upper.current() != 952
    {
        return Err(relation_error());
    }
    let mut returns = plan
        .operations
        .iter()
        .enumerate()
        .filter(|(_, op)| op.function.0 == 6 && op.role == PlanRole::Terminator);
    let ret = returns.next().map(|(i, _)| i).ok_or_else(relation_error)?;
    if returns.next().is_some() {
        return Err(relation_error());
    }
    let binary = *plan.operations[ret]
        .children
        .first()
        .ok_or_else(relation_error)?;
    let op = plan.operations.get(binary).ok_or_else(relation_error)?;
    if op.facts.is_some()
        || op.children.len() != 2
        || !matches!(op.expression.as_ref(), Some(expr)
        if expr.ty == ExprType::Range(crate::hir::RangeTypeId(2)) && matches!(&expr.kind,
            ExprKind::Binary { op: BinaryOp::Subtract, .. }))
    {
        return Err(relation_error());
    }
    let left = op.children[0];
    let right = op.children[1];
    let incoming = operand_relationship(plan, ret, 0)?;
    let left_rel = operand_relationship(plan, binary, 0)?;
    let right_rel = operand_relationship(plan, binary, 1)?;
    if incoming.operation as usize != binary
        || left_rel.operation as usize != left
        || right_rel.operation as usize != right
    {
        return Err(relation_error());
    }
    let left_color = wide_color_at(plan, left, 0, super::liveness::SiteRole::CallResult)?;
    let right_color = wide_color_at(plan, right, 0, super::liveness::SiteRole::Expression)?;
    let result_color = wide_color_at(plan, binary, 0, super::liveness::SiteRole::Expression)?;
    let trap_color = wide_color_at(plan, binary, 1, super::liveness::SiteRole::TrapOperand)?;
    if left_color == right_color || trap_color == left_color || trap_color == right_color {
        return Err(relation_error());
    }
    let binary_id = u32::try_from(binary).map_err(|_| relation_error())?;
    let mut result_exits = Vec::new();
    result_exits
        .try_reserve_exact(1)
        .map_err(|_| relation_error())?;
    result_exits.push(LifetimeExit {
        path: LifetimePath::Normal,
        operation: ret,
        kind: LifetimeExitKind::Vacant,
    });
    let mut trap_exits = Vec::new();
    trap_exits
        .try_reserve_exact(1)
        .map_err(|_| relation_error())?;
    trap_exits.push(LifetimeExit {
        path: LifetimePath::RangeTrap,
        operation: binary,
        kind: LifetimeExitKind::RetainedAtTerminal,
    });
    let mut slots = Vec::new();
    slots.try_reserve_exact(2).map_err(|_| relation_error())?;
    slots.push(SlotSite {
        operation: binary,
        role: SlotRole::Expression,
        subject: binary_id,
        owner_function: op.function,
        value_kind: SlotValueKind::Range,
        nominal_type: 2,
        activation: ActivationSource::Current,
        generation: GenerationRule::FirstForSemanticIdentity,
        color: result_color,
        exits: result_exits,
    });
    slots.push(SlotSite {
        operation: binary,
        role: SlotRole::TrapOperand,
        subject: binary_id,
        owner_function: op.function,
        value_kind: SlotValueKind::WideSigned,
        nominal_type: 2,
        activation: ActivationSource::Current,
        generation: GenerationRule::FirstForSemanticIdentity,
        color: trap_color,
        exits: trap_exits,
    });
    let mut template = Vec::new();
    template
        .try_reserve_exact(20)
        .map_err(|_| relation_error())?;
    let mut fuel = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(1),
        EventOperand::CurrentFuel,
        EventOperand::AttemptedFuel,
    );
    fuel.cut = Some(CutKind::Fuel);
    template.push(fuel);
    template.push(template_base(
        EventKind::OpReached,
        EventCondition::Always,
        EventOperand::WorkId,
        EventOperand::Pack32_16_16(
            Box::new(EventOperand::ParentWorkId),
            Box::new(EventOperand::Constant(u64::from(incoming.operand_ordinal))),
            Box::new(EventOperand::Constant(u64::from(
                incoming.parent_operand_arity,
            ))),
        ),
        pack32(
            EventOperand::ContinuationOperation,
            EventOperand::ProducerOperation,
        ),
    ));
    let mut depth = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(3),
        EventOperand::PriorExpressionDepth,
        EventOperand::ExpressionDepth,
    );
    depth.cut = Some(CutKind::ExpressionDepth);
    template.push(depth);
    for _ in 0..2 {
        let mut task = template_base(
            EventKind::Cut,
            EventCondition::OnGrowth,
            EventOperand::Constant(4),
            EventOperand::CurrentStorage,
            EventOperand::AttemptedStorage,
        );
        task.cut = Some(CutKind::LogicalStorage);
        task.growth_component = Some(0);
        template.push(task);
    }
    for (child, relation) in [(left, left_rel), (right, right_rel)] {
        let mut suspend = template_base(
            EventKind::OpSuspend,
            EventCondition::OnSuccess,
            EventOperand::WorkId,
            pack32(
                EventOperand::ChildWorkId,
                EventOperand::Constant(u64::from(relation.operation)),
            ),
            pack32(
                EventOperand::Constant(u64::from(binary_id)),
                EventOperand::Constant(1),
            ),
        );
        suspend.child = Some(child);
        suspend.suspension_reason = Some(SuspensionReason::Child);
        template.push(suspend);
    }
    let mut reserve_trap = template_base(
        EventKind::SlotWrite,
        EventCondition::OnTrap,
        EventOperand::Constant(u64::from(trap_color) | (1_u64 << 16)),
        EventOperand::Pack32_16_16(
            Box::new(EventOperand::NextSlotGeneration(trap_color)),
            Box::new(EventOperand::Constant(8)),
            Box::new(EventOperand::Constant(1)),
        ),
        pack32(
            EventOperand::Constant(u64::from(binary_id)),
            EventOperand::Constant(2),
        ),
    );
    reserve_trap.destination_slot = Some(trap_color);
    reserve_trap.slot_action = Some(SlotAction::Reserve);
    template.push(reserve_trap);
    let mut trap_value = template_base(
        EventKind::SlotWrite,
        EventCondition::OnTrap,
        EventOperand::Constant(u64::from(trap_color) | (3_u64 << 16)),
        EventOperand::TrapLow,
        EventOperand::TrapHigh,
    );
    trap_value.destination_slot = Some(trap_color);
    trap_value.slot_action = Some(SlotAction::Available);
    template.push(trap_value);
    for color in [right_color, left_color] {
        let mut vacate = template_base(
            EventKind::SlotWrite,
            EventCondition::OnTrap,
            EventOperand::Constant(u64::from(color) | (4_u64 << 16)),
            EventOperand::Constant(0),
            EventOperand::Constant(0),
        );
        vacate.source_slot = Some(color);
        vacate.slot_action = Some(SlotAction::Vacate);
        template.push(vacate);
    }
    let mut trap = template_base(
        EventKind::RangeTrap,
        EventCondition::OnTrap,
        EventOperand::Constant(u64::from(trap_color)),
        EventOperand::TrapLow,
        EventOperand::TrapHigh,
    );
    trap.source_slot = Some(trap_color);
    template.push(trap);
    template.push(template_base(
        EventKind::ActivationLeave,
        EventCondition::OnTrap,
        EventOperand::ActivationId,
        pack32(
            EventOperand::Constant(u64::from(binary_id)),
            EventOperand::Constant(ret as u64),
        ),
        pack32(
            EventOperand::Constant(u64::from(NO_OPERATION)),
            EventOperand::Constant(2),
        ),
    ));
    template.push(template_base(
        EventKind::Terminal,
        EventCondition::OnTrap,
        EventOperand::Constant(3),
        EventOperand::CurrentFuel,
        EventOperand::StorageHighWater,
    ));
    let trap_terminal = template.len() - 1;
    for color in [right_color, left_color] {
        let mut vacate = template_base(
            EventKind::SlotWrite,
            EventCondition::OnSuccess,
            EventOperand::Constant(u64::from(color) | (4_u64 << 16)),
            EventOperand::Constant(0),
            EventOperand::Constant(0),
        );
        vacate.source_slot = Some(color);
        vacate.slot_action = Some(SlotAction::Vacate);
        template.push(vacate);
    }
    let mut storage = template_base(
        EventKind::Cut,
        EventCondition::OnSuccess,
        EventOperand::Constant(4),
        EventOperand::CurrentStorage,
        EventOperand::AttemptedStorage,
    );
    storage.cut = Some(CutKind::LogicalStorage);
    template.push(storage);
    let mut reserve_result = template_base(
        EventKind::SlotWrite,
        EventCondition::OnSuccess,
        EventOperand::Constant(u64::from(result_color) | (1_u64 << 16)),
        EventOperand::Pack32_16_16(
            Box::new(EventOperand::NextSlotGeneration(result_color)),
            Box::new(EventOperand::Constant(3)),
            Box::new(EventOperand::Constant(1)),
        ),
        pack32(
            EventOperand::Constant(u64::from(binary_id)),
            EventOperand::Constant(2),
        ),
    );
    reserve_result.destination_slot = Some(result_color);
    reserve_result.slot_action = Some(SlotAction::Reserve);
    template.push(reserve_result);
    let mut available = template_base(
        EventKind::SlotWrite,
        EventCondition::OnSuccess,
        EventOperand::Constant(u64::from(result_color) | (3_u64 << 16)),
        EventOperand::ComputedLow,
        EventOperand::Constant(0),
    );
    available.destination_slot = Some(result_color);
    available.slot_action = Some(SlotAction::Available);
    template.push(available);
    let mut complete = template_base(
        EventKind::OpComplete,
        EventCondition::OnSuccess,
        EventOperand::WorkId,
        pack32(
            EventOperand::Constant(1),
            EventOperand::Constant(u64::from(result_color)),
        ),
        pack32(
            EventOperand::ParentWorkId,
            EventOperand::Constant(u64::from(incoming.parent_operation)),
        ),
    );
    complete.completion = Some(Completion {
        disposition: CompletionDisposition::Value,
        result_slot: Some(result_color),
        target: CompletionTarget::ResumeParent {
            parent_operation: incoming.parent_operation,
        },
    });
    template.push(complete);
    finish_template(&mut template);
    template[trap_terminal].success_target = ExitTarget::TrapUnwind;
    template[trap_terminal].failure_target = ExitTarget::TrapUnwind;
    template[12].activation = EventOperand::Constant(0); // root LEAVE's parent
    plan.operations[binary].facts = Some(OperationFacts {
        fuel_charge: 1,
        structural_depth: 1,
        continuation: Some(ret),
        slots,
        template,
        responsibility: Responsibility::Generated,
    });
    Ok(())
}

/// Build the full structural wide closure's proposed templates and the fixed
/// 951/952 geometry. This remains non-authorizing until complete independently
/// validated occurrence, slot, suffix and association proofs exist.
pub(super) fn populate_wide_proposal(plan: &mut NativePlanV1<'_>) -> Result<(), ExecutionError> {
    if plan.root.0 != 6
        || plan.operations.iter().any(|op| op.facts.is_some())
        || !plan.geometry.is_empty()
        || !plan.limit_suffixes.is_empty()
    {
        return Err(relation_error());
    }
    populate_wide_root_entry(plan)?;
    populate_wide_root_return(plan)?;
    populate_wide_binary(plan)?;
    populate_wide_call(plan)?;
    populate_wide_seed_entry(plan)?;
    populate_wide_seed_return(plan)?;
    populate_wide_literals(plan)?;
    super::geometry::populate_wide_geometry(plan).map_err(|_| relation_error())?;
    super::validate::wide_binary_shape(plan)?;
    super::validate::template_linkage(plan)?;
    super::validate::geometry_arithmetic(plan)?;
    super::validate::scalar_pairings(plan)?;
    populate_two_frame_suffixes(plan, crate::hir::FunctionId(5))?;
    super::validate::wide_all_limit_suffixes(plan)?;
    Ok(())
}

/// Source-bound inventory of the `trap` closure. This is a structural
/// proposal only: no color, occurrence, cut, dynamic activation, or plan
/// authority follows from it. Those require independent complete validation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct TrapStructure {
    pub(super) root_entry: usize,
    pub(super) seed_entry: usize,
    pub(super) step_entry: usize,
    pub(super) initial_let: usize,
    pub(super) seed_call: usize,
    pub(super) assignment: usize,
    pub(super) assigned_value: usize,
    pub(super) root_return: usize,
    pub(super) step_call: usize,
    pub(super) call_argument: usize,
    pub(super) seed_return: usize,
    pub(super) seed_record: usize,
    pub(super) step_return: usize,
    pub(super) step_binary: usize,
}

/// Propose only `compute`'s root entry from its approved MIR and source-bound
/// seed prefix. This is not a validated plan: the remaining operations,
/// configured-limit paths, occurrences, liveness and independent full-plan
/// proof must be completed before emission may be authorized.
pub(super) fn populate_compute_root_entry(
    plan: &mut NativePlanV1<'_>,
) -> Result<(), ExecutionError> {
    let shape = super::compute_plan::structure(plan).map_err(|_| relation_error())?;
    super::validate::relationships(plan)?;
    super::validate::edges(plan)?;
    let root = root_relationship(plan)?;
    let entry = root.operation as usize;
    if entry != shape.root_entry
        || root.parent_operation != NO_OPERATION
        || plan.operations[entry].facts.is_some()
    {
        return Err(relation_error());
    }
    let book = super::compute_plan::seed_prefix_geometry(plan).map_err(|_| relation_error())?;
    if book
        .rows()
        .iter()
        .filter(|cut| cut.operation == entry && cut.publication == Publication::Frame)
        .count()
        != 1
        || book
            .rows()
            .iter()
            .filter(|cut| {
                cut.operation == entry
                    && cut.publication == Publication::Task
                    && cut.components.len() == 1
                    && cut.components[0].vector == GeometryVector::Tasks
                    && cut.components[0].grows
            })
            .count()
            != 1
    {
        return Err(relation_error());
    }
    plan.operations[entry].facts = Some(compute_root_entry_facts(
        plan.root,
        &mut TemplateAssembly::Retained,
    )?);
    Ok(())
}

fn compute_root_entry_facts(
    root: FunctionId,
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<OperationFacts, ExecutionError> {
    let mut template = assembly.rows(7)?;
    assembly.work(1)?;
    let mut fuel = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(1),
        EventOperand::CurrentFuel,
        EventOperand::AttemptedFuel,
    );
    fuel.cut = Some(CutKind::Fuel);
    template.push(fuel);
    assembly.work(1)?;
    template.push(template_base(
        EventKind::OpReached,
        EventCondition::Always,
        EventOperand::WorkId,
        assembly.triple(
            EventOperand::ParentWorkId,
            EventOperand::Constant(u64::from(NO_OPERAND)),
            EventOperand::Constant(0),
        )?,
        assembly.pair(
            EventOperand::ContinuationOperation,
            EventOperand::ProducerOperation,
        )?,
    ));
    assembly.work(1)?;
    let mut depth = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(2),
        EventOperand::PriorCallDepth,
        EventOperand::CallDepth,
    );
    depth.cut = Some(CutKind::CallDepth);
    template.push(depth);
    assembly.work(1)?;
    let mut frame = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(4),
        EventOperand::CurrentStorage,
        EventOperand::AttemptedStorage,
    );
    frame.cut = Some(CutKind::LogicalStorage);
    template.push(frame);
    assembly.work(1)?;
    template.push(template_base(
        EventKind::ActivationEnter,
        EventCondition::OnSuccess,
        EventOperand::ActivationId,
        assembly.pair(
            EventOperand::Constant(root.0 as u64),
            EventOperand::Constant(u64::from(NO_OPERATION)),
        )?,
        assembly.triple(
            EventOperand::Constant(u64::from(NO_OPERATION)),
            EventOperand::Constant(0),
            EventOperand::Constant(u64::from(NO_OPERAND)),
        )?,
    ));
    assembly.work(1)?;
    let mut drive = template_base(
        EventKind::Cut,
        EventCondition::OnGrowth,
        EventOperand::Constant(4),
        EventOperand::CurrentStorage,
        EventOperand::AttemptedStorage,
    );
    drive.cut = Some(CutKind::LogicalStorage);
    drive.growth_component = Some(0);
    template.push(drive);
    assembly.work(1)?;
    let mut complete = template_base(
        EventKind::OpComplete,
        EventCondition::OnSuccess,
        EventOperand::WorkId,
        assembly.pair(
            EventOperand::Constant(4),
            EventOperand::Constant(u64::from(NO_OPERATION)),
        )?,
        assembly.pair(
            EventOperand::Constant(0),
            EventOperand::Constant(u64::from(NO_OPERATION)),
        )?,
    );
    complete.completion = Some(Completion {
        disposition: CompletionDisposition::Terminal,
        result_slot: None,
        target: CompletionTarget::NoSuccessor,
    });
    template.push(complete);
    assembly.work(template.len() + 1)?;
    finish_template(&mut template);
    assembly.work(5)?;
    for step in &mut template[..5] {
        step.activation = EventOperand::Constant(0);
    }
    assembly.work(1)?;
    Ok(OperationFacts {
        fuel_charge: 1,
        structural_depth: 0,
        continuation: None,
        slots: Vec::new(),
        template,
        responsibility: Responsibility::Generated,
    })
}

/// Construct only compute's root Entry and four Gotos on the already checked
/// structural candidate. The same attempt owns both retained plan storage
/// and the nested rows and operands here. The enclosing cleanup scope must
/// outlive the candidate; this routine installs no facts until all five pass.
pub(super) fn populate_compute_control_accounted<'a, 's>(
    plan: &mut NativePlanV1<'_>,
    original: &contract::Contract<'_>,
    attempt: &'s super::Attempt<'a>,
    cleanup: &mut super::CleanupScope<'s, 'a>,
    cuts: &[super::accounted_compute_cut_ledger::ComputeCut],
) -> Result<(), ExecutionError> {
    use super::{accounted_compute_cut_ledger::CutSite, accounted_machine_next::NextGate};

    const ROOT: FunctionId = FunctionId(2);
    attempt.require_executable(original.executable)?;
    cleanup.require_attempt(attempt)?;
    attempt.work(1)?;
    if plan.root != ROOT
        || original.entry() != ROOT
        || attempt.root() != ROOT
        || !std::ptr::eq(plan.executable, original.executable)
        || !std::ptr::eq(plan.fixture, attempt.fixture())
        || !plan.geometry.is_empty()
        || plan.limit_suffixes.capacity() != 0
        || plan.qualified_next_let.is_some()
    {
        return Err(relation_error());
    }

    let mut assembly = TemplateAssembly::Accounted { attempt, cleanup };
    let source = assembly.source_function(original.executable, ROOT)?;
    assembly.work(2)?;
    let function_span = original.executable.program.function(ROOT).span();
    let first = plan.operations.first().ok_or_else(relation_error)?;
    if (
        first.function,
        first.block,
        first.role,
        first.statement,
        first.origin,
    ) != (
        ROOT,
        source.entry(),
        PlanRole::Entry,
        usize::MAX,
        function_span,
    ) {
        return Err(relation_error());
    }
    for (index, row) in plan.operations.iter().enumerate() {
        assembly.work(1)?;
        if row.facts.is_some()
            || (index != 0 && row.role == PlanRole::Entry && row.function == ROOT)
        {
            return Err(relation_error());
        }
    }

    assembly.work(1)?;
    let [frame, task, ..] = original.schedule().machine;
    let frame = u64::try_from(frame).map_err(|_| relation_error())?;
    let task = u64::try_from(task).map_err(|_| relation_error())?;
    let queued = frame.checked_add(task).ok_or_else(relation_error)?;
    if frame == 0 || task == 0 {
        return Err(relation_error());
    }
    let expected = [
        (
            NextGate::Fuel,
            CutSite::Charge,
            0,
            original.schema().fuel_unit(),
        ),
        (NextGate::CallDepth, CutSite::Depth, 0, 1),
        (NextGate::Storage, CutSite::Frame, 0, frame),
        (NextGate::Storage, CutSite::Queue, frame, queued),
    ];
    let origin = Origin {
        kind: crate::mir::OriginKind::FunctionBoundary,
        span: function_span,
    };
    for (index, (kind, site, before, prospective)) in expected.into_iter().enumerate() {
        assembly.work(1)?;
        let cut = cuts.get(index).ok_or_else(relation_error)?;
        if (
            cut.operation,
            cut.occurrence,
            cut.kind,
            cut.site,
            cut.before,
            cut.prospective,
            cut.origin,
            cut.expression,
        ) != (0, 0, kind, site, before, prospective, origin, None)
        {
            return Err(relation_error());
        }
    }

    let root = compute_root_entry_facts(ROOT, &mut assembly)?;
    super::validate::root_entry_facts(ROOT, &root, |work| assembly.work(work))?;
    let (gotos, suffixes) = compute_operation_facts::construct(plan, original, &mut assembly)?;
    compute_operation_facts::check_accounted_cuts(
        plan,
        original,
        &gotos,
        &cuts[expected.len()..],
        &assembly,
    )?;
    assembly.work(6)?;
    plan.operations[0].facts = Some(root);
    for (operation, facts) in gotos {
        plan.operations[operation].facts = Some(facts);
    }
    plan.limit_suffixes = suffixes;
    Ok(())
}

/// Complete the initial Let and its seed closure while the independently
/// checked original plan structure and cut ledger are still owned by the
/// admission's attempt. This prefix has no plan-validation capability.
fn construct_compute_seed_accounted<'a, 's>(
    plan: &mut NativePlanV1<'_>,
    admitted: &super::admit::AdmittedAttempt<'a, 's>,
    cleanup: &mut super::CleanupScope<'s, 'a>,
    cuts: &[super::accounted_compute_cut_ledger::ComputeCut],
    fault: &mut impl FnMut(CandidateFault<'_>),
) -> Result<(), ExecutionError> {
    use super::events::compute_seed_hold;
    use super::{compute_join_budget::with_budget, compute_limit_frontier, compute_plan};

    let attempt = admitted.attempt();
    let original = admitted.contract();
    cleanup.require_attempt(attempt)?;
    // SAFETY: the scratch allocated by this budget, including partial replay,
    // dies inside this closure. The proposed rows are separately registered
    // with the enclosing cleanup owner that also owns the checked plan.
    unsafe {
        with_budget(attempt, |budget| {
            fault(CandidateFault::ComputeSeedAssembly(
                ComputeSeedAssembly::Source,
            ));
            let work = |units| budget.work(units);
            let shape = compute_plan::structure_from_source(plan, &work)?;
            let seed_source = compute_seed_hold::prepare_accounted(plan, original, budget)?;

            fault(CandidateFault::ComputeSeedAssembly(
                ComputeSeedAssembly::Geometry,
            ));
            let geometry =
                compute_plan::construct_seed_geometry_accounted(plan, &shape, attempt, cleanup)?;
            let mut proposed_storage = geometry.iter();
            for cut in cuts {
                budget.work(1)?;
                if cut.kind != super::accounted_machine_next::NextGate::Storage {
                    continue;
                }
                let Some(row) = proposed_storage.next() else {
                    break;
                };
                let operation = plan
                    .operations
                    .get(row.operation)
                    .ok_or_else(relation_error)?;
                let site = compute_limit_frontier::geometry_site(
                    row.publication,
                    operation.role,
                    row.cut_ordinal,
                );
                if cut.operation as usize != row.operation
                    || cut.site != site
                    || (cut.before, cut.prospective) != (row.current_bytes, row.prospective_bytes)
                    || row.occurrence != 1
                    || !row.succeeded
                    || row.retained != (row.publication != Publication::PublicField)
                {
                    return Err(ExecutionError::integrity("N1 accounted seed geometry cut"));
                }
            }
            if proposed_storage.next().is_some() {
                return Err(ExecutionError::integrity(
                    "N1 incomplete seed geometry cuts",
                ));
            }
            let mut assembly = TemplateAssembly::Accounted { attempt, cleanup };
            fault(CandidateFault::ComputeSeedAssembly(
                ComputeSeedAssembly::InitialLet,
            ));
            let initial = compute_initial_let::construct_accounted(
                plan,
                original,
                &shape,
                &geometry,
                cuts,
                &mut assembly,
            )?;
            fault(CandidateFault::ComputeSeedAssembly(
                ComputeSeedAssembly::SeedFacts,
            ));
            budget.work(5)?;
            let seed = compute_seed_operations::propose_accounted(
                plan,
                original,
                &mut assembly,
                seed_source.colors(),
                &geometry,
            )?;
            fault(CandidateFault::ComputeSeedAssembly(
                ComputeSeedAssembly::Suffixes,
            ));
            let root = compute_limit_frontier::construct_root_suffixes_accounted(
                plan,
                &shape,
                &mut assembly,
            )?;
            let capacity = root.len()
                + plan.limit_suffixes.len()
                + initial.suffixes.len()
                + seed.suffixes.len();
            let mut suffixes = assembly.rows(capacity)?;
            for suffix in std::mem::take(&mut plan.limit_suffixes)
                .into_iter()
                .chain(root)
                .chain(initial.suffixes)
                .chain(seed.suffixes)
            {
                assembly.work(1)?;
                suffixes.push(suffix);
            }
            let key = |row: &LimitSuffix| (row.operation, row.cut_template_index);
            budget.sort_by(&mut suffixes, |a, b| key(a).cmp(&key(b)))?;
            for pair in suffixes.windows(2) {
                assembly.work(1)?;
                if key(&pair[0]) >= key(&pair[1]) {
                    return Err(relation_error());
                }
            }
            for (operation, facts) in initial.facts.into_iter().chain(seed.facts) {
                assembly.work(1)?;
                let row = plan
                    .operations
                    .get_mut(operation)
                    .ok_or_else(relation_error)?;
                if row.facts.is_some() {
                    return Err(relation_error());
                }
                row.facts = Some(facts);
            }
            for suffix in &suffixes {
                assembly.work(1)?;
                let cut = plan
                    .operations
                    .get(suffix.operation)
                    .and_then(|op| op.facts.as_ref())
                    .and_then(|facts| facts.template.get(suffix.cut_template_index))
                    .and_then(|step| step.cut);
                if cut != Some(suffix.cut) {
                    return Err(relation_error());
                }
            }
            assembly.work(2)?;
            plan.limit_suffixes = suffixes;
            plan.geometry = geometry;
            fault(CandidateFault::ComputeSeedAssembly(
                ComputeSeedAssembly::InstalledEvidence,
            ));
            let returned = super::validate::unique_source_operation(plan, &work, |operation| {
                work(operation.children.len())?;
                Ok(
                    operation.function == plan.operations[shape.seed_entry].function
                        && operation.role == PlanRole::Terminator
                        && operation.children.as_slice() == [shape.record_build],
                )
            })?;
            let return_rows = &mut plan.operations[returned]
                .facts
                .as_mut()
                .ok_or_else(relation_error)?
                .template;
            for row in return_rows {
                budget.work(1)?;
                if row.kind == EventKind::SlotTransfer {
                    let slot = row.destination_slot.as_mut().ok_or_else(relation_error)?;
                    fault(CandidateFault::ComputeSeedTransferDestination(slot));
                }
            }
            compute_seed_hold::check_accounted(
                &seed_source,
                plan,
                &plan.geometry,
                budget,
                attempt,
            )?;
            fault(CandidateFault::ComputeSeedAssembly(
                ComputeSeedAssembly::Complete,
            ));
            Ok(())
        })
    }
}

/// Extend the disposable seed plan with original loop facts. The checked
/// recurrence and colors stay live through the selected installation boundary.
fn construct_compute_loop_accounted<'a, 's>(
    plan: &mut NativePlanV1<'_>,
    admitted: &super::admit::AdmittedAttempt<'a, 's>,
    cleanup: &mut super::CleanupScope<'s, 'a>,
    evidence: (
        &[super::accounted_compute_cut_ledger::ComputeCut],
        &super::accounted_occurrences::OrderedNominal,
    ),
    end: ComputeFactsEnd,
    fault: &mut impl FnMut(CandidateFault<'_>),
) -> Result<(), ExecutionError> {
    use super::{compute_join_budget::with_budget, compute_loop_colors, compute_plan};

    let attempt = admitted.attempt();
    let original = admitted.contract();
    let (cuts, _) = evidence;
    cleanup.require_attempt(attempt)?;
    // SAFETY: the source table and control scratch die in this scope. The
    // local plan owns geometry, facts and suffixes until the enclosing
    // accounted structural scope destroys them, including on rejection.
    unsafe {
        with_budget(attempt, |budget| {
            fault(CandidateFault::ComputeLoopAssembly(
                ComputeLoopAssembly::Source,
            ));
            let source = budget.boxed(compute_loop_colors::prepare_accounted(
                plan, original, budget,
            )?)?;
            let comparisons = compute_loop_branches::source_accounted(
                plan,
                original,
                &source.shape,
                &TemplateAssembly::Accounted { attempt, cleanup },
            )?;
            fault(CandidateFault::ComputeLoopAssembly(
                ComputeLoopAssembly::Geometry,
            ));
            let mut constrain_geometry = false;
            fault(CandidateFault::ComputeLoopGeometryStorage(
                &mut constrain_geometry,
            ));
            let geometry = {
                let _reservation = if constrain_geometry {
                    // The control leaves the loop history and cursor funded
                    // and denies the first nested component by one byte.
                    use std::mem::size_of;
                    let room = compute_plan::LOOP_BRANCH_GEOMETRY_ROWS * size_of::<GeometryCut>()
                        + size_of::<super::geometry::GeometryCursor>()
                        + size_of::<ReserveComponent>()
                        - 1;
                    let spare = attempt
                        .remaining()
                        .1
                        .checked_sub(room)
                        .ok_or_else(relation_error)?;
                    Some(budget.buffer::<u8>(spare)?)
                } else {
                    None
                };
                compute_plan::construct_loop_geometry_accounted(
                    plan,
                    &source.shape,
                    &source.iterations,
                    attempt,
                    cleanup,
                )?
            };

            let mut assembly = TemplateAssembly::Accounted { attempt, cleanup };
            compute_loop_branches::check_geometry_accounted(
                plan,
                &comparisons,
                &source.iterations,
                &geometry,
                cuts,
                &assembly,
            )?;

            fault(CandidateFault::ComputeLoopAssembly(
                ComputeLoopAssembly::Facts,
            ));
            let branch = compute_loop_branches::propose_accounted(
                plan,
                comparisons,
                &source.colors,
                &mut assembly,
            )?;
            fault(CandidateFault::ComputeLoopAssembly(
                ComputeLoopAssembly::Install,
            ));
            install_compute_loop_facts(
                plan,
                branch.facts,
                branch.suffixes,
                geometry,
                budget,
                &mut assembly,
            )?;

            fault(CandidateFault::ComputeLoopAssembly(
                ComputeLoopAssembly::InstalledEvidence,
            ));
            budget.work(1)?;
            let header = source.shape.branches[0];
            let false_completion = plan
                .operations
                .get_mut(header)
                .and_then(|operation| operation.facts.as_mut())
                .and_then(|facts| facts.template.get_mut(7))
                .ok_or_else(relation_error)?;
            let EventOperand::Pack32(_, successor) = &mut false_completion.payload1 else {
                return Err(relation_error());
            };
            let EventOperand::Constant(successor) = successor.as_mut() else {
                return Err(relation_error());
            };
            fault(CandidateFault::ComputeBranchSuccessorOperand(successor));
            compute_loop_branches::check_installed_accounted(
                plan,
                &comparisons,
                &source.colors,
                &assembly,
            )?;
            source.check_installed_colors(plan, budget)?;
            budget.work(plan.operations.len())?;
            if plan
                .operations
                .iter()
                .filter(|operation| operation.facts.is_some())
                .count()
                != 20
                || plan.limit_suffixes.len() != 59
                || plan.geometry.len() != 15 + compute_plan::LOOP_BRANCH_GEOMETRY_ROWS
            {
                return Err(relation_error());
            }
            fault(CandidateFault::ComputeLoopAssembly(
                ComputeLoopAssembly::Complete,
            ));
            if matches!(
                end,
                ComputeFactsEnd::Assignment
                    | ComputeFactsEnd::Step
                    | ComputeFactsEnd::Exit
                    | ComputeFactsEnd::Caller
                    | ComputeFactsEnd::Schedule
                    | ComputeFactsEnd::Encoding
                    | ComputeFactsEnd::Joined
                    | ComputeFactsEnd::Dictionary
                    | ComputeFactsEnd::DictionaryValidated
            ) {
                let assignments = construct_compute_assignments_accounted(
                    plan, admitted, cleanup, cuts, &source, budget, fault,
                )?;
                if matches!(
                    end,
                    ComputeFactsEnd::Step
                        | ComputeFactsEnd::Exit
                        | ComputeFactsEnd::Caller
                        | ComputeFactsEnd::Schedule
                        | ComputeFactsEnd::Encoding
                        | ComputeFactsEnd::Joined
                        | ComputeFactsEnd::Dictionary
                        | ComputeFactsEnd::DictionaryValidated
                ) {
                    construct_compute_step_accounted(
                        plan,
                        admitted,
                        cleanup,
                        evidence,
                        &source,
                        &assignments,
                        budget,
                        fault,
                    )?;
                }
                if matches!(
                    end,
                    ComputeFactsEnd::Exit
                        | ComputeFactsEnd::Caller
                        | ComputeFactsEnd::Schedule
                        | ComputeFactsEnd::Encoding
                        | ComputeFactsEnd::Joined
                        | ComputeFactsEnd::Dictionary
                        | ComputeFactsEnd::DictionaryValidated
                ) {
                    construct_compute_exit_accounted(
                        plan,
                        admitted,
                        cleanup,
                        evidence,
                        &source,
                        &assignments,
                        budget,
                        fault,
                    )?;
                }
                if matches!(
                    end,
                    ComputeFactsEnd::Caller
                        | ComputeFactsEnd::Schedule
                        | ComputeFactsEnd::Encoding
                        | ComputeFactsEnd::Joined
                        | ComputeFactsEnd::Dictionary
                        | ComputeFactsEnd::DictionaryValidated
                ) {
                    construct_compute_caller_accounted(
                        plan,
                        admitted,
                        cleanup,
                        evidence,
                        &source,
                        &assignments,
                        budget,
                        fault,
                    )?;
                }
                if matches!(
                    end,
                    ComputeFactsEnd::Schedule
                        | ComputeFactsEnd::Encoding
                        | ComputeFactsEnd::Joined
                        | ComputeFactsEnd::Dictionary
                        | ComputeFactsEnd::DictionaryValidated
                ) {
                    construct_compute_schedule_accounted(
                        plan,
                        admitted,
                        cleanup,
                        (&source, evidence),
                        budget,
                        end,
                        fault,
                    )?;
                }
            }
            Ok(())
        })
    }
}

fn construct_compute_assignments_accounted<'a, 's>(
    plan: &mut NativePlanV1<'_>,
    admitted: &super::admit::AdmittedAttempt<'a, 's>,
    cleanup: &mut super::CleanupScope<'s, 'a>,
    cuts: &[super::accounted_compute_cut_ledger::ComputeCut],
    source: &super::compute_loop_colors::LoopSource,
    budget: &super::compute_join_budget::Budget<'_, '_, '_>,
    fault: &mut impl FnMut(CandidateFault<'_>),
) -> Result<[usize; 10], ExecutionError> {
    use super::{compute_plan, geometry::GeometryCursor};
    use std::mem::size_of;

    let attempt = admitted.attempt();
    let original = admitted.contract();
    budget.require_attempt(attempt)?;
    cleanup.require_attempt(attempt)?;
    fault(CandidateFault::ComputeAssignmentAssembly(
        ComputeAssignmentAssembly::Source,
    ));
    let assignments = budget.boxed(compute_loop_assignments::derive_source_accounted(
        plan,
        original,
        source,
        &TemplateAssembly::Accounted { attempt, cleanup },
    )?)?;
    budget.work(10)?;
    let ids = assignments.operations();

    fault(CandidateFault::ComputeAssignmentAssembly(
        ComputeAssignmentAssembly::Geometry,
    ));
    let mut constrain = false;
    fault(CandidateFault::ComputeAssignmentGeometryStorage(
        &mut constrain,
    ));
    let geometry = {
        let _reservation = if constrain {
            // Leave the assignment row owner and its cursor funded, with one
            // byte missing for the first nested component.
            let room = compute_plan::LOOP_ASSIGNMENT_GEOMETRY_ROWS * size_of::<GeometryCut>()
                + size_of::<GeometryCursor>()
                + size_of::<ReserveComponent>()
                - 1;
            let spare = attempt
                .remaining()
                .1
                .checked_sub(room)
                .ok_or_else(relation_error)?;
            Some(budget.buffer::<u8>(spare)?)
        } else {
            None
        };
        compute_plan::construct_assignment_geometry_accounted(
            plan,
            &source.shape,
            &source.iterations,
            &ids,
            attempt,
            cleanup,
        )?
    };

    fault(CandidateFault::ComputeAssignmentAssembly(
        ComputeAssignmentAssembly::Facts,
    ));
    let mut assembly = TemplateAssembly::Accounted { attempt, cleanup };
    let proposed = compute_loop_assignments::propose_accounted(
        plan,
        &assignments,
        &source.colors,
        &mut assembly,
    )?;

    fault(CandidateFault::ComputeAssignmentAssembly(
        ComputeAssignmentAssembly::Install,
    ));
    install_compute_loop_facts(
        plan,
        proposed.facts,
        proposed.suffixes,
        geometry,
        budget,
        &mut assembly,
    )?;

    fault(CandidateFault::ComputeAssignmentAssembly(
        ComputeAssignmentAssembly::InstalledEvidence,
    ));
    budget.work(1)?;
    let left_field = plan
        .operations
        .get_mut(assignments.families[2].operation)
        .and_then(|operation| operation.facts.as_mut())
        .and_then(|facts| facts.template.get_mut(4))
        .ok_or_else(relation_error)?;
    fault(CandidateFault::ComputeAssignmentDestination(
        &mut left_field.detail,
    ));
    compute_loop_assignments::check_installed_accounted(plan, original, source, budget)?;
    compute_plan::check_assignment_geometry_accounted(
        plan,
        &source.iterations,
        &ids,
        cuts,
        &assembly,
    )?;
    source.check_installed_colors(plan, budget)?;
    budget.work(plan.operations.len())?;
    if plan
        .operations
        .iter()
        .filter(|operation| operation.facts.is_some())
        .count()
        != 30
        || plan.limit_suffixes.len() != 86
        || plan.geometry.len()
            != 15
                + compute_plan::LOOP_BRANCH_GEOMETRY_ROWS
                + compute_plan::LOOP_ASSIGNMENT_GEOMETRY_ROWS
    {
        return Err(relation_error());
    }
    fault(CandidateFault::ComputeAssignmentAssembly(
        ComputeAssignmentAssembly::Complete,
    ));
    Ok(ids)
}

fn construct_compute_step_accounted<'a, 's>(
    plan: &mut NativePlanV1<'_>,
    admitted: &super::admit::AdmittedAttempt<'a, 's>,
    cleanup: &mut super::CleanupScope<'s, 'a>,
    (cuts, ordered): (
        &[super::accounted_compute_cut_ledger::ComputeCut],
        &super::accounted_occurrences::OrderedNominal,
    ),
    source: &super::compute_loop_colors::LoopSource,
    assignments: &[usize; 10],
    budget: &super::compute_join_budget::Budget<'_, '_, '_>,
    fault: &mut impl FnMut(CandidateFault<'_>),
) -> Result<(), ExecutionError> {
    use super::{compute_plan, geometry::GeometryCursor};
    use std::mem::size_of;

    let attempt = admitted.attempt();
    let original = admitted.contract();
    budget.require_attempt(attempt)?;
    cleanup.require_attempt(attempt)?;

    fault(CandidateFault::ComputeStepAssembly(
        ComputeStepAssembly::Geometry,
    ));
    let mut constrain = false;
    fault(CandidateFault::ComputeStepGeometryStorage(&mut constrain));
    let geometry = {
        let _reservation = if constrain {
            // Fund the outer row vector and cursor, leaving one byte too little
            // for the first step Entry row's two components.
            let room = compute_plan::STEP_GEOMETRY_ROWS * size_of::<GeometryCut>()
                + size_of::<GeometryCursor>()
                + 2 * size_of::<ReserveComponent>()
                - 1;
            let spare = attempt
                .remaining()
                .1
                .checked_sub(room)
                .ok_or_else(relation_error)?;
            Some(budget.buffer::<u8>(spare)?)
        } else {
            None
        };
        compute_plan::construct_step_geometry_accounted(
            plan,
            &source.shape,
            &source.iterations,
            assignments,
            attempt,
            cleanup,
        )?
    };

    fault(CandidateFault::ComputeStepAssembly(
        ComputeStepAssembly::Facts,
    ));
    let mut assembly = TemplateAssembly::Accounted { attempt, cleanup };
    let proposed =
        compute_step_operations::propose_accounted(plan, original, source, &mut assembly)?;
    budget.work(1)?;
    let returned = proposed.facts[1].0;

    fault(CandidateFault::ComputeStepAssembly(
        ComputeStepAssembly::Install,
    ));
    install_compute_loop_facts(
        plan,
        proposed.facts,
        proposed.suffixes,
        geometry,
        budget,
        &mut assembly,
    )?;

    fault(CandidateFault::ComputeStepAssembly(
        ComputeStepAssembly::InstalledEvidence,
    ));
    budget.work(1)?;
    let transfer = plan
        .operations
        .get_mut(returned)
        .and_then(|operation| operation.facts.as_mut())
        .and_then(|facts| facts.template.get_mut(5))
        .ok_or_else(relation_error)?;
    let EventOperand::Pack32(activation, _) = &mut transfer.payload1 else {
        return Err(relation_error());
    };
    fault(CandidateFault::ComputeStepReturnActivation(activation));
    compute_step_operations::check_accounted(plan, admitted, source, ordered, budget)?;
    compute_plan::check_step_geometry_accounted(plan, original, source, cuts, &assembly)?;
    source.check_installed_colors(plan, budget)?;
    budget.work(plan.operations.len())?;
    if plan
        .operations
        .iter()
        .filter(|operation| operation.facts.is_some())
        .count()
        != 35
        || plan.limit_suffixes.len() != 100
        || plan.geometry.len()
            != 15
                + compute_plan::LOOP_BRANCH_GEOMETRY_ROWS
                + compute_plan::LOOP_ASSIGNMENT_GEOMETRY_ROWS
                + compute_plan::STEP_GEOMETRY_ROWS
    {
        return Err(relation_error());
    }
    fault(CandidateFault::ComputeStepAssembly(
        ComputeStepAssembly::Complete,
    ));
    Ok(())
}

fn construct_compute_exit_accounted<'a, 's>(
    plan: &mut NativePlanV1<'_>,
    admitted: &super::admit::AdmittedAttempt<'a, 's>,
    cleanup: &mut super::CleanupScope<'s, 'a>,
    (cuts, ordered): (
        &[super::accounted_compute_cut_ledger::ComputeCut],
        &super::accounted_occurrences::OrderedNominal,
    ),
    source: &super::compute_loop_colors::LoopSource,
    assignments: &[usize; 10],
    budget: &super::compute_join_budget::Budget<'_, '_, '_>,
    fault: &mut impl FnMut(CandidateFault<'_>),
) -> Result<(), ExecutionError> {
    use super::{compute_plan, geometry::GeometryCursor};
    use std::mem::size_of;

    let attempt = admitted.attempt();
    let original = admitted.contract();
    budget.require_attempt(attempt)?;
    cleanup.require_attempt(attempt)?;

    fault(CandidateFault::ComputeExitAssembly(
        ComputeExitAssembly::Geometry,
    ));
    let mut constrain = false;
    fault(CandidateFault::ComputeExitGeometryStorage(&mut constrain));
    let geometry = {
        let _reservation = if constrain {
            // Fund the outer row vector and cursor, leaving one byte too little
            // for the owned operand publication's two components.
            let room = compute_plan::EXIT_GEOMETRY_ROWS * size_of::<GeometryCut>()
                + size_of::<GeometryCursor>()
                + 2 * size_of::<ReserveComponent>()
                - 1;
            let spare = attempt
                .remaining()
                .1
                .checked_sub(room)
                .ok_or_else(relation_error)?;
            Some(budget.buffer::<u8>(spare)?)
        } else {
            None
        };
        compute_plan::construct_exit_geometry_accounted(
            plan,
            original,
            source,
            assignments,
            attempt,
            cleanup,
        )?
    };

    fault(CandidateFault::ComputeExitAssembly(
        ComputeExitAssembly::Facts,
    ));
    let mut assembly = TemplateAssembly::Accounted { attempt, cleanup };
    let proposed =
        compute_exit_operations::propose_accounted(plan, original, source, &mut assembly)?;
    budget.work(1)?;
    let returned = proposed.facts[0].0;

    fault(CandidateFault::ComputeExitAssembly(
        ComputeExitAssembly::Install,
    ));
    install_compute_loop_facts(
        plan,
        proposed.facts,
        proposed.suffixes,
        geometry,
        budget,
        &mut assembly,
    )?;

    fault(CandidateFault::ComputeExitAssembly(
        ComputeExitAssembly::InstalledEvidence,
    ));
    budget.work(1)?;
    let delivery = plan
        .operations
        .get_mut(returned)
        .and_then(|operation| operation.facts.as_mut())
        .and_then(|facts| facts.template.get_mut(8))
        .ok_or_else(relation_error)?;
    let EventOperand::ValueBits { half, .. } = &mut delivery.payload1 else {
        return Err(relation_error());
    };
    fault(CandidateFault::ComputeExitDeliveryHalf(half));
    compute_exit_operations::check_accounted(plan, admitted, source, ordered, budget)?;
    compute_plan::check_exit_geometry_accounted(plan, original, source, cuts, &assembly)?;
    source.check_installed_colors(plan, budget)?;
    budget.work(plan.operations.len())?;
    if plan
        .operations
        .iter()
        .enumerate()
        .any(|(id, operation)| operation.facts.is_some() == matches!(id, 8..=10))
        || plan.operations.len() != 40
        || plan.qualified_next_let.is_some()
        || plan.limit_suffixes.len() != 106
        || plan.geometry.len()
            != 15
                + compute_plan::LOOP_BRANCH_GEOMETRY_ROWS
                + compute_plan::LOOP_ASSIGNMENT_GEOMETRY_ROWS
                + compute_plan::STEP_GEOMETRY_ROWS
                + compute_plan::EXIT_GEOMETRY_ROWS
    {
        return Err(relation_error());
    }
    fault(CandidateFault::ComputeExitAssembly(
        ComputeExitAssembly::Complete,
    ));
    Ok(())
}

fn construct_compute_caller_accounted<'a, 's>(
    plan: &mut NativePlanV1<'_>,
    admitted: &super::admit::AdmittedAttempt<'a, 's>,
    cleanup: &mut super::CleanupScope<'s, 'a>,
    (cuts, ordered): (
        &[super::accounted_compute_cut_ledger::ComputeCut],
        &super::accounted_occurrences::OrderedNominal,
    ),
    source: &super::compute_loop_colors::LoopSource,
    assignments: &[usize; 10],
    budget: &super::compute_join_budget::Budget<'_, '_, '_>,
    fault: &mut impl FnMut(CandidateFault<'_>),
) -> Result<(), ExecutionError> {
    use super::{compute_plan, geometry::GeometryCursor};
    use std::mem::size_of;

    let attempt = admitted.attempt();
    let original = admitted.contract();
    budget.require_attempt(attempt)?;
    cleanup.require_attempt(attempt)?;

    fault(CandidateFault::ComputeCallerAssembly(
        ComputeCallerAssembly::Geometry,
    ));
    let mut constrain = false;
    fault(CandidateFault::ComputeCallerGeometryStorage(&mut constrain));
    let geometry = {
        let _reservation = if constrain {
            // Fund the outer row vector and cursor, leaving one byte too little
            // for the first caller lookup component.
            let room = compute_plan::BINDING_GEOMETRY_ROWS * size_of::<GeometryCut>()
                + size_of::<GeometryCursor>()
                + size_of::<ReserveComponent>()
                - 1;
            let spare = attempt
                .remaining()
                .1
                .checked_sub(room)
                .ok_or_else(relation_error)?;
            Some(budget.buffer::<u8>(spare)?)
        } else {
            None
        };
        compute_plan::construct_binding_geometry_accounted(
            plan,
            original,
            source,
            assignments,
            attempt,
            cleanup,
        )?
    };

    fault(CandidateFault::ComputeCallerAssembly(
        ComputeCallerAssembly::Facts,
    ));
    let mut assembly = TemplateAssembly::Accounted { attempt, cleanup };
    let compute_loop_next::NextOperations {
        binding,
        common,
        common_limits,
    } = compute_loop_next::propose_accounted(plan, original, source, &mut assembly)?;

    fault(CandidateFault::ComputeCallerAssembly(
        ComputeCallerAssembly::Install,
    ));
    install_compute_loop_facts(plan, common, common_limits, geometry, budget, &mut assembly)?;
    compute_loop_next::install_accounted_qualification(plan, source, binding, &mut assembly)?;

    fault(CandidateFault::ComputeCallerAssembly(
        ComputeCallerAssembly::InstalledEvidence,
    ));
    budget.work(1)?;
    let prior = compute_loop_next::second_prior_generation_mut(plan)?;
    fault(CandidateFault::ComputeCallerPriorGeneration(prior));
    compute_loop_next::check_accounted_facts(plan, admitted, source, budget)?;
    compute_loop_next::check_accounted_qualification(plan, admitted, source, ordered, budget)?;
    compute_plan::check_binding_geometry_accounted(plan, original, source, cuts, &assembly)?;
    source.check_installed_colors(plan, budget)?;
    budget.work(plan.operations.len())?;
    if plan.operations.len() != 40
        || !(0..plan.operations.len()).all(|operation| plan.has_operation_facts(operation))
        || plan.operations[8].facts.is_some()
        || plan.next_let_qualification() != Some((8, 64, [9, 10], 6))
        || plan.limit_suffixes.len() != 111
        || plan.geometry.len()
            != 15
                + compute_plan::LOOP_BRANCH_GEOMETRY_ROWS
                + compute_plan::LOOP_ASSIGNMENT_GEOMETRY_ROWS
                + compute_plan::STEP_GEOMETRY_ROWS
                + compute_plan::EXIT_GEOMETRY_ROWS
                + compute_plan::BINDING_GEOMETRY_ROWS
    {
        return Err(relation_error());
    }
    fault(CandidateFault::ComputeCallerAssembly(
        ComputeCallerAssembly::Complete,
    ));
    Ok(())
}

/// Derive the ordered canonical input while the original local owner and
/// its construction attempt remain live. The callback borrows the checked
/// order and cannot take ownership of an allocation.
fn construct_compute_schedule_accounted<'a, 's>(
    plan: &mut NativePlanV1<'_>,
    admitted: &super::admit::AdmittedAttempt<'a, 's>,
    cleanup: &mut super::CleanupScope<'s, 'a>,
    (source, (cuts, ordered)): (
        &super::compute_loop_colors::LoopSource,
        (
            &[super::accounted_compute_cut_ledger::ComputeCut],
            &super::accounted_occurrences::OrderedNominal,
        ),
    ),
    budget: &super::compute_join_budget::Budget<'_, '_, '_>,
    end: ComputeFactsEnd,
    fault: &mut impl FnMut(CandidateFault<'_>),
) -> Result<(), ExecutionError> {
    use super::compute_plan;

    let attempt = admitted.attempt();
    budget.require_attempt(attempt)?;
    cleanup.require_attempt(attempt)?;

    fault(CandidateFault::ComputeScheduleAssembly(
        ComputeScheduleAssembly::Facts,
    ));
    let mut qualification = None;
    fault(CandidateFault::ComputeScheduleQualification(
        &mut qualification,
    ));
    if let Some(change) = qualification {
        compute_schedule::corrupt_qualification(plan, change, budget)?;
    }
    let mut reverse_input = false;
    fault(CandidateFault::ComputeScheduleReverseInput(
        &mut reverse_input,
    ));
    if reverse_input {
        budget.work(plan.geometry.len())?;
        plan.geometry.reverse();
    }
    budget.work(1)?;
    let first_owner = &mut plan
        .geometry
        .first_mut()
        .ok_or_else(relation_error)?
        .operation;
    fault(CandidateFault::ComputeScheduleGeometryOwner(first_owner));
    let facts =
        compute_schedule::check_facts_and_suffixes(plan, admitted, source, ordered, budget)?;

    fault(CandidateFault::ComputeScheduleAssembly(
        ComputeScheduleAssembly::Geometry,
    ));
    let mut geometry_order = budget.buffer::<usize>(plan.geometry.len())?;
    for _ in 0..plan.geometry.len() {
        geometry_order.push(usize::MAX)?;
    }
    compute_plan::derive_canonical_geometry_order(
        facts.plan(),
        source,
        budget,
        geometry_order.as_mut_slice(),
    )?;
    fault(CandidateFault::ComputeScheduleGeometryOrder(
        geometry_order.as_mut_slice(),
    ));

    fault(CandidateFault::ComputeScheduleAssembly(
        ComputeScheduleAssembly::InstalledEvidence,
    ));
    compute_plan::check_canonical_geometry_order(
        facts.plan(),
        source,
        budget,
        geometry_order.as_slice(),
    )?;
    budget.work(facts.operations().len())?;
    if facts.census() != (40, 39, 2, 64, 117)
        || !(0..facts.operations().len())
            .all(|operation| facts.plan().has_operation_facts(operation))
        || facts.qualified() != 8
        || facts.variants() != [1, 2]
        || facts.fixed_suffixes().len() != 111
        || facts.plan().next_let_qualification() != Some((8, 64, [9, 10], 6))
        || geometry_order.len() != 1_425
    {
        return Err(ExecutionError::integrity(
            "N1 compute canonical schedule census",
        ));
    }
    fault(CandidateFault::ComputeSchedulePublished(
        geometry_order.as_slice(),
    ));
    fault(CandidateFault::ComputeScheduleAssembly(
        ComputeScheduleAssembly::Complete,
    ));
    if matches!(
        end,
        ComputeFactsEnd::Dictionary | ComputeFactsEnd::DictionaryValidated
    ) {
        use super::{
            dictionary_plan_decode, dictionary_plan_encode, dictionary_plan_maxima,
            dictionary_plan_validate::Original,
            dictionary_plan_validation_controls::{self as validation_controls, Control},
            joined_characterization::phase,
        };

        let integrated = end == ComputeFactsEnd::DictionaryValidated;
        let mut control = Control::Nominal;
        let origin = integrated.then(|| Original::retain(admitted));
        if integrated {
            fault(CandidateFault::ComputeDictionaryControl(&mut control));
            phase("p2/maxima-proposal", attempt);
        }
        let mut cap = dictionary_plan_encode::CAP;
        fault(CandidateFault::ComputeDictionaryCap(&mut cap));
        let maxima = dictionary_plan_maxima::derive(admitted, facts.plan(), source, cuts, budget)?;
        if integrated {
            phase("p2/serialize", attempt);
        }
        let encoded = dictionary_plan_encode::encode(
            admitted,
            facts.plan(),
            geometry_order.as_slice(),
            maxima,
            dictionary_plan_encode::Profile::RESTRICTED_COMPUTE,
            cap,
            budget,
        )?;
        if let Some(origin) = origin {
            let changed = validation_controls::altered(control, encoded.bytes(), budget)?;
            let bytes = changed
                .as_ref()
                .map_or(encoded.bytes(), |bytes| bytes.as_slice());

            phase("p2/parse", attempt);
            let _parser_constraint = (control == Control::ParserAllocation)
                .then(|| budget.buffer::<u8>(attempt.remaining().1))
                .transpose()?;
            let decoded = dictionary_plan_decode::decode(bytes, cap, budget)?;

            let _validator_constraint = (control == Control::ValidatorAllocation)
                .then(|| budget.buffer::<u8>(attempt.remaining().1))
                .transpose()?;
            let timeline = validation_controls::check(
                control,
                origin,
                admitted,
                &decoded,
                facts.plan(),
                (cuts, ordered, geometry_order.as_slice()),
                budget,
            )?;
            phase("p2/release", attempt);
            fault(CandidateFault::ComputeDictionaryValidated(
                encoded.digest(),
                timeline,
            ));
            return Ok(());
        }
        let decoded = dictionary_plan_decode::decode(encoded.bytes(), cap, budget)?;
        // The structural view is local to this isolated investigator. The
        // observer cannot retain any accounted bytes or confer admission.
        if decoded.geometry().len() != geometry_order.len() {
            return Err(relation_error());
        }
        fault(CandidateFault::ComputeDictionaryObject(
            encoded.bytes(),
            encoded.digest(),
        ));
        return Ok(());
    }
    if matches!(end, ComputeFactsEnd::Encoding | ComputeFactsEnd::Joined) {
        super::compute_candidate_binding::encode_scheduled_accounted(
            facts.plan(),
            admitted,
            geometry_order.as_slice(),
            budget,
            &mut |probe| {
                use super::{
                    compute_candidate_binding::EncodingProbe,
                    compute_joined_evidence::{self, Control},
                };

                if let (ComputeFactsEnd::Joined, EncodingProbe::Published(encoded)) = (end, &probe)
                {
                    let mut control = Control::None;
                    fault(CandidateFault::ComputeJoinControl(&mut control));
                    let joined = compute_joined_evidence::check_live(
                        admitted,
                        facts.plan(),
                        cuts,
                        source,
                        (geometry_order.as_slice(), encoded),
                        budget,
                        (control, false),
                    )?;
                    fault(CandidateFault::ComputeJoinChecked(&joined));
                }
                fault(CandidateFault::ComputeEncoding(probe));
                Ok(())
            },
        )?;
    }
    Ok(())
}

/// Move one checked loop family's partial owners into the disposable plan.
fn install_compute_loop_facts<const N: usize>(
    plan: &mut NativePlanV1<'_>,
    new_facts: [(usize, OperationFacts); N],
    new_suffixes: Vec<LimitSuffix>,
    geometry: Vec<GeometryCut>,
    budget: &super::compute_join_budget::Budget<'_, '_, '_>,
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<(), ExecutionError> {
    let mut suffixes = assembly.rows(plan.limit_suffixes.len() + new_suffixes.len())?;
    for suffix in std::mem::take(&mut plan.limit_suffixes)
        .into_iter()
        .chain(new_suffixes)
    {
        assembly.work(1)?;
        suffixes.push(suffix);
    }
    let key = |row: &LimitSuffix| (row.operation, row.cut_template_index);
    budget.sort_by(&mut suffixes, |left, right| key(left).cmp(&key(right)))?;
    for pair in suffixes.windows(2) {
        assembly.work(1)?;
        if key(&pair[0]) >= key(&pair[1]) {
            return Err(relation_error());
        }
    }
    let mut rows = assembly.rows(plan.geometry.len() + geometry.len())?;
    for row in std::mem::take(&mut plan.geometry)
        .into_iter()
        .chain(geometry)
    {
        assembly.work(1)?;
        rows.push(row);
    }
    for (operation, facts) in new_facts {
        assembly.work(1)?;
        let slot = &mut plan
            .operations
            .get_mut(operation)
            .ok_or_else(relation_error)?
            .facts;
        if slot.is_some() {
            return Err(relation_error());
        }
        *slot = Some(facts);
    }
    assembly.work(2)?;
    plan.limit_suffixes = suffixes;
    plan.geometry = rows;
    Ok(())
}

/// Propose only the root Entry occurrence for `trap`. This does not validate
/// the remaining 17 operations, establish lifetimes, or create a plan seal.
pub(super) fn populate_trap_root_entry(plan: &mut NativePlanV1<'_>) -> Result<(), ExecutionError> {
    let shape = trap_structure(plan)?;
    super::validate::relationships(plan)?;
    super::validate::edges(plan)?;
    let root = root_relationship(plan)?;
    let entry = root.operation as usize;
    if entry != shape.root_entry || plan.operations[entry].facts.is_some() {
        return Err(relation_error());
    }
    let (lower, lower_completed) =
        super::geometry::trap_neighbors(plan, 1_263).map_err(|_| relation_error())?;
    super::validate::trap_neighbors(plan, 1_263, &lower, lower_completed)?;
    let (book, reached_trap) =
        super::geometry::trap_neighbors(plan, 1_264).map_err(|_| relation_error())?;
    super::validate::trap_neighbors(plan, 1_264, &book, reached_trap)?;
    if !reached_trap
        || book
            .rows()
            .iter()
            .filter(|cut| cut.operation == entry && cut.publication == Publication::Frame)
            .count()
            != 1
        || book
            .rows()
            .iter()
            .filter(|cut| {
                cut.operation == entry
                    && cut.publication == Publication::Task
                    && cut.components.len() == 1
                    && cut.components[0].vector == GeometryVector::Tasks
                    && cut.components[0].grows
            })
            .count()
            != 1
    {
        return Err(relation_error());
    }
    let mut template = Vec::new();
    template
        .try_reserve_exact(7)
        .map_err(|_| relation_error())?;
    let mut fuel = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(1),
        EventOperand::CurrentFuel,
        EventOperand::AttemptedFuel,
    );
    fuel.cut = Some(CutKind::Fuel);
    template.push(fuel);
    template.push(template_base(
        EventKind::OpReached,
        EventCondition::Always,
        EventOperand::WorkId,
        EventOperand::Pack32_16_16(
            Box::new(EventOperand::ParentWorkId),
            Box::new(EventOperand::Constant(u64::from(NO_OPERAND))),
            Box::new(EventOperand::Constant(0)),
        ),
        pack32(
            EventOperand::ContinuationOperation,
            EventOperand::ProducerOperation,
        ),
    ));
    let mut depth = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(2),
        EventOperand::PriorCallDepth,
        EventOperand::CallDepth,
    );
    depth.cut = Some(CutKind::CallDepth);
    template.push(depth);
    let mut frame = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(4),
        EventOperand::CurrentStorage,
        EventOperand::AttemptedStorage,
    );
    frame.cut = Some(CutKind::LogicalStorage);
    template.push(frame);
    template.push(template_base(
        EventKind::ActivationEnter,
        EventCondition::OnSuccess,
        EventOperand::ActivationId,
        pack32(
            EventOperand::Constant(plan.root.0 as u64),
            EventOperand::Constant(u64::from(NO_OPERATION)),
        ),
        EventOperand::Pack32_16_16(
            Box::new(EventOperand::Constant(u64::from(NO_OPERATION))),
            Box::new(EventOperand::Constant(0)),
            Box::new(EventOperand::Constant(u64::from(NO_OPERAND))),
        ),
    ));
    let mut drive = template_base(
        EventKind::Cut,
        EventCondition::OnGrowth,
        EventOperand::Constant(4),
        EventOperand::CurrentStorage,
        EventOperand::AttemptedStorage,
    );
    drive.cut = Some(CutKind::LogicalStorage);
    drive.growth_component = Some(0);
    template.push(drive);
    let mut complete = template_base(
        EventKind::OpComplete,
        EventCondition::OnSuccess,
        EventOperand::WorkId,
        pack32(
            EventOperand::Constant(4),
            EventOperand::Constant(u64::from(NO_OPERATION)),
        ),
        pack32(
            EventOperand::Constant(0),
            EventOperand::Constant(u64::from(NO_OPERATION)),
        ),
    );
    complete.completion = Some(Completion {
        disposition: CompletionDisposition::Terminal,
        result_slot: None,
        target: CompletionTarget::NoSuccessor,
    });
    template.push(complete);
    finish_template(&mut template);
    for step in &mut template[..5] {
        step.activation = EventOperand::Constant(0);
    }
    plan.operations[entry].facts = Some(OperationFacts {
        fuel_charge: 1,
        structural_depth: 0,
        continuation: None,
        slots: Vec::new(),
        template,
        responsibility: Responsibility::Generated,
    });
    Ok(())
}

/// Nominal trap field assignment and its literal RHS, without an all-path
/// plan seal. The field write consumes the still-live RHS bits directly.
pub(super) fn populate_trap_assignment(plan: &mut NativePlanV1<'_>) -> Result<(), ExecutionError> {
    use crate::{
        hir::{ExprKind, ExprType, RangeTypeId},
        mir::Statement,
    };
    let shape = trap_structure(plan)?;
    super::validate::relationships(plan)?;
    super::validate::edges(plan)?;
    let op = plan
        .operations
        .get(shape.assignment)
        .ok_or_else(relation_error)?;
    let rhs = plan
        .operations
        .get(shape.assigned_value)
        .ok_or_else(relation_error)?;
    if op.facts.is_some()
        || rhs.facts.is_some()
        || !rhs.children.is_empty()
        || !matches!(rhs.expression.as_ref(), Some(expr)
        if expr.ty == ExprType::Range(RangeTypeId(0)) && matches!(&expr.kind, ExprKind::FormedRangeLiteral(11)))
    {
        return Err(relation_error());
    }
    let block = plan.executable.function(op.function)?.block(op.block);
    let Statement::CopyFieldAssign {
        owner,
        record,
        field,
        value,
        ..
    } = block
        .statements()
        .get(op.statement)
        .ok_or_else(relation_error)?
    else {
        return Err(relation_error());
    };
    let Statement::Let { local, .. } = block.statements().first().ok_or_else(relation_error)?
    else {
        return Err(relation_error());
    };
    if owner != local || record.0 != 0 || field.0 != 0 || rhs.expression.as_ref() != Some(value) {
        return Err(relation_error());
    }
    let incoming = contained_relationship(
        plan,
        shape.root_entry,
        shape.initial_let,
        shape.assignment,
        None,
    )?;
    let next = contained_relationship(
        plan,
        shape.root_entry,
        shape.assignment,
        shape.root_return,
        None,
    )?;
    let child = operand_relationship(plan, shape.assignment, 0)?;
    if child.operation as usize != shape.assigned_value
        || [incoming, next, child]
            .iter()
            .any(|row| !relationship_matches(plan, *row))
    {
        return Err(relation_error());
    }
    let (book, terminal) =
        super::geometry::trap_neighbors(plan, 1264).map_err(|_| relation_error())?;
    super::validate::trap_neighbors(plan, 1264, &book, terminal)?;
    if !terminal
        || book
            .rows()
            .iter()
            .any(|cut| cut.operation == shape.assignment && cut.publication == Publication::Task)
        || book
            .rows()
            .iter()
            .filter(|cut| {
                cut.operation == shape.assignment && cut.publication == Publication::LookupOnly
            })
            .count()
            != 1
        || book
            .rows()
            .iter()
            .filter(|cut| {
                cut.operation == shape.assigned_value && cut.publication == Publication::Value
            })
            .count()
            != 1
    {
        return Err(relation_error());
    }
    let (sites, edges) = super::liveness::trap_structural_success_interference(plan)
        .map_err(|_| relation_error())?;
    let mut keys = Vec::new();
    keys.try_reserve_exact(sites.len())
        .map_err(|_| relation_error())?;
    keys.extend(sites.iter().map(|site| site.key));
    let colors = super::liveness::color(&keys, &edges).map_err(|_| relation_error())?;
    super::liveness::validate_trap_structural_colors(plan, &sites, &edges, &colors)
        .map_err(|_| relation_error())?;
    let color = |operation, role| -> Result<u16, ExecutionError> {
        let mut rows = sites.iter().zip(&colors).filter(|(site, _)| {
            site.key.operation as usize == operation
                && site.key.within_operation == 0
                && site.role == role
        });
        let color = *rows
            .next()
            .map(|(_, color)| color)
            .ok_or_else(relation_error)?;
        if rows.next().is_some() {
            return Err(relation_error());
        }
        Ok(color)
    };
    let owner_color = color(shape.initial_let, super::liveness::SiteRole::Local)?;
    let rhs_color = color(shape.assigned_value, super::liveness::SiteRole::Expression)?;
    if owner_color == rhs_color {
        return Err(relation_error());
    }
    let rhs_facts = scalar_leaf_template(
        plan,
        shape.assigned_value,
        SlotRole::Expression,
        rhs_color,
        0,
        1,
        shape.assignment,
        shape.assignment,
        LifetimePath::RangeTrap,
        Some(11),
        None,
    )?;
    let number = u32::try_from(shape.assignment).map_err(|_| relation_error())?;
    let mut template = Vec::new();
    template
        .try_reserve_exact(7)
        .map_err(|_| relation_error())?;
    let mut fuel = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(1),
        EventOperand::CurrentFuel,
        EventOperand::AttemptedFuel,
    );
    fuel.cut = Some(CutKind::Fuel);
    template.push(fuel);
    template.push(template_base(
        EventKind::OpReached,
        EventCondition::Always,
        EventOperand::WorkId,
        EventOperand::Pack32_16_16(
            Box::new(EventOperand::ParentWorkId),
            Box::new(EventOperand::Constant(u64::from(NO_OPERAND))),
            Box::new(EventOperand::Constant(0)),
        ),
        pack32(
            EventOperand::ContinuationOperation,
            EventOperand::ProducerOperation,
        ),
    ));
    let mut suspend = template_base(
        EventKind::OpSuspend,
        EventCondition::OnSuccess,
        EventOperand::WorkId,
        pack32(
            EventOperand::ChildWorkId,
            EventOperand::Constant(u64::from(child.operation)),
        ),
        pack32(
            EventOperand::Constant(u64::from(number)),
            EventOperand::Constant(1),
        ),
    );
    suspend.child = Some(shape.assigned_value);
    suspend.suspension_reason = Some(SuspensionReason::Child);
    template.push(suspend);
    let mut lookup = template_base(
        EventKind::Cut,
        EventCondition::OnSuccess,
        EventOperand::Constant(4),
        EventOperand::CurrentStorage,
        EventOperand::AttemptedStorage,
    );
    lookup.cut = Some(CutKind::LogicalStorage);
    template.push(lookup);
    let mut write = template_base(
        EventKind::SlotWrite,
        EventCondition::OnSuccess,
        EventOperand::Constant(u64::from(owner_color) | (3u64 << 16)),
        EventOperand::ValueBits {
            slot: rhs_color,
            half: 0,
        },
        EventOperand::ValueBits {
            slot: owner_color,
            half: 1,
        },
    );
    write.source_slot = Some(rhs_color);
    write.destination_slot = Some(owner_color);
    write.slot_action = Some(SlotAction::InPlaceMutation);
    write.mask_before = 3;
    write.mask_after = 3;
    write.detail = 0;
    template.push(write);
    let mut vacate = template_base(
        EventKind::SlotWrite,
        EventCondition::OnSuccess,
        EventOperand::Constant(u64::from(rhs_color) | (4u64 << 16)),
        EventOperand::Constant(0),
        EventOperand::Constant(0),
    );
    vacate.source_slot = Some(rhs_color);
    vacate.slot_action = Some(SlotAction::Vacate);
    template.push(vacate);
    let mut complete = template_base(
        EventKind::OpComplete,
        EventCondition::OnSuccess,
        EventOperand::WorkId,
        pack32(
            EventOperand::Constant(3),
            EventOperand::Constant(u64::from(NO_OPERATION)),
        ),
        pack32(
            EventOperand::NextWorkId,
            EventOperand::Constant(u64::from(next.operation)),
        ),
    );
    complete.completion = Some(Completion {
        disposition: CompletionDisposition::NoValue,
        result_slot: None,
        target: CompletionTarget::Fresh { relationship: next },
    });
    template.push(complete);
    finish_template(&mut template);
    plan.operations[shape.assigned_value].facts = Some(rhs_facts);
    plan.operations[shape.assignment].facts = Some(OperationFacts {
        fuel_charge: 1,
        structural_depth: 0,
        continuation: Some(shape.root_entry),
        slots: Vec::new(),
        template,
        responsibility: Responsibility::Generated,
    });
    Ok(())
}

/// Propose the three scalar leaves reached after the root's assignment in
/// the nominal `trap` trace. This is not an all-path lifetime proof, an
/// independent template validator, or permission to emit native code.
pub(super) fn populate_trap_nominal_leaves(
    plan: &mut NativePlanV1<'_>,
) -> Result<(), ExecutionError> {
    use crate::{
        ast::BinaryOp,
        hir::{ExprKind, ExprType, RangeTypeId},
    };
    let shape = trap_structure(plan)?;
    super::validate::relationships(plan)?;
    super::validate::edges(plan)?;
    let argument = shape.call_argument;
    let binary = plan
        .operations
        .get(shape.step_binary)
        .ok_or_else(relation_error)?;
    let [parameter, raw] = binary.children.as_slice() else {
        return Err(relation_error());
    };
    let (parameter, raw) = (*parameter, *raw);
    if !matches!(
        binary.expression.as_ref().map(|expr| &expr.kind),
        Some(ExprKind::Binary {
            op: BinaryOp::Subtract,
            ..
        })
    ) || !matches!(plan.operations.get(argument).and_then(|op| op.expression.as_ref()), Some(expr)
            if expr.ty == ExprType::Range(RangeTypeId(0)) && matches!(&expr.kind, ExprKind::FormedRangeLiteral(999)))
        || !matches!(plan.operations.get(parameter).and_then(|op| op.expression.as_ref()), Some(expr)
            if expr.ty == ExprType::Range(RangeTypeId(0)) && matches!(&expr.kind, ExprKind::Parameter(id) if id.0 == 0))
        || !matches!(plan.operations.get(raw).and_then(|op| op.expression.as_ref()), Some(expr)
            if expr.ty == ExprType::IntegerLiteral && matches!(&expr.kind, ExprKind::IntegerLiteral(-3)))
        || [argument, parameter, raw].iter().any(|&index| {
            plan.operations
                .get(index)
                .map_or(true, |op| op.facts.is_some() || !op.children.is_empty())
        })
    {
        return Err(relation_error());
    }
    let argument_rel = operand_relationship(plan, shape.step_call, 0)?;
    let left_rel = operand_relationship(plan, shape.step_binary, 0)?;
    let right_rel = operand_relationship(plan, shape.step_binary, 1)?;
    if argument_rel.operation as usize != argument
        || left_rel.operation as usize != parameter
        || right_rel.operation as usize != raw
        || [argument_rel, left_rel, right_rel]
            .iter()
            .any(|row| !relationship_matches(plan, *row))
    {
        return Err(relation_error());
    }
    let (book, reaches_trap) =
        super::geometry::trap_neighbors(plan, 1264).map_err(|_| relation_error())?;
    super::validate::trap_neighbors(plan, 1264, &book, reaches_trap)?;
    if !reaches_trap
        || [argument, parameter, raw].iter().any(|&operation| {
            book.rows()
                .iter()
                .filter(|cut| cut.operation == operation && cut.publication == Publication::Value)
                .count()
                != 1
        })
    {
        return Err(relation_error());
    }
    let (sites, edges) = super::liveness::trap_structural_success_interference(plan)
        .map_err(|_| relation_error())?;
    let mut keys = Vec::new();
    keys.try_reserve_exact(sites.len())
        .map_err(|_| relation_error())?;
    keys.extend(sites.iter().map(|site| site.key));
    let colors = super::liveness::color(&keys, &edges).map_err(|_| relation_error())?;
    super::liveness::validate_trap_structural_colors(plan, &sites, &edges, &colors)
        .map_err(|_| relation_error())?;
    let color = |operation, role| -> Result<u16, ExecutionError> {
        let mut found = sites.iter().zip(&colors).filter(|(site, _)| {
            site.key.operation as usize == operation
                && site.key.within_operation == 0
                && site.role == role
        });
        let selected = *found
            .next()
            .map(|(_, color)| color)
            .ok_or_else(relation_error)?;
        if found.next().is_some() {
            return Err(relation_error());
        }
        Ok(selected)
    };
    let argument_color = color(argument, super::liveness::SiteRole::CallArgument)?;
    let parameter_color = color(shape.step_entry, super::liveness::SiteRole::Parameter)?;
    let read_color = color(parameter, super::liveness::SiteRole::Expression)?;
    let raw_color = color(raw, super::liveness::SiteRole::Expression)?;
    if argument_color == parameter_color || parameter_color == read_color || read_color == raw_color
    {
        return Err(relation_error());
    }
    // The literal, the actual parameter Copy and the raw signed operand are
    // each published once. The parameter itself remains live at the trap.
    let arg_facts = scalar_leaf_template(
        plan,
        argument,
        SlotRole::CallArgument,
        argument_color,
        0,
        2,
        shape.step_call,
        shape.step_entry,
        LifetimePath::RangeTrap,
        Some(999),
        None,
    )?;
    let read_facts = scalar_leaf_template(
        plan,
        parameter,
        SlotRole::Expression,
        read_color,
        0,
        2,
        shape.step_binary,
        shape.step_binary,
        LifetimePath::RangeTrap,
        None,
        Some(parameter_color),
    )?;
    let raw_facts = scalar_leaf_template(
        plan,
        raw,
        SlotRole::Expression,
        raw_color,
        0xffff_fffd,
        2,
        shape.step_binary,
        shape.step_binary,
        LifetimePath::RangeTrap,
        Some(-3),
        None,
    )?;
    plan.operations[argument].facts = Some(arg_facts);
    plan.operations[parameter].facts = Some(read_facts);
    plan.operations[raw].facts = Some(raw_facts);
    Ok(())
}

/// Propose the nominal trap's one-argument step call and callee entry.
/// The successful-return completion templates are conditional: in the
/// nominal trap these operations remain on the abandoned terminal chain.
/// This source-derived fragment is not an all-path proof or a plan seal.
pub(super) fn populate_trap_step_call_and_entry(
    plan: &mut NativePlanV1<'_>,
) -> Result<(), ExecutionError> {
    use crate::hir::{ExprKind, ExprType, ParameterType, RangeTypeId, ValueType};
    let shape = trap_structure(plan)?;
    super::validate::relationships(plan)?;
    super::validate::edges(plan)?;
    let call = plan
        .operations
        .get(shape.step_call)
        .ok_or_else(relation_error)?;
    let entry = plan
        .operations
        .get(shape.step_entry)
        .ok_or_else(relation_error)?;
    if call.facts.is_some()
        || entry.facts.is_some()
        || call.children.as_slice() != [shape.call_argument]
        || !matches!(call.expression.as_ref(), Some(expr) if expr.ty == ExprType::Range(RangeTypeId(0))
            && matches!(&expr.kind, ExprKind::Call { function, arguments } if function.0 == 1 && arguments.len() == 1
                && plan.operations.get(shape.call_argument).and_then(|op| op.expression.as_ref()) == arguments.first()))
        || entry.function.0 != 1
        || entry.role != PlanRole::Entry
    {
        return Err(relation_error());
    }
    let parameter = plan
        .executable
        .program
        .parameters()
        .first()
        .ok_or_else(relation_error)?;
    if parameter.id.0 != 0
        || parameter.function != entry.function
        || parameter.ty != ParameterType::Value(ValueType::Range(RangeTypeId(0)))
    {
        return Err(relation_error());
    }
    let incoming = operand_relationship(plan, shape.root_return, 0)?;
    let argument = operand_relationship(plan, shape.step_call, 0)?;
    let callee = contained_relationship(
        plan,
        shape.step_call,
        shape.step_call,
        shape.step_entry,
        None,
    )?;
    if incoming.operation as usize != shape.step_call
        || argument.operation as usize != shape.call_argument
        || [incoming, argument, callee]
            .iter()
            .any(|row| !relationship_matches(plan, *row))
    {
        return Err(relation_error());
    }
    let (book, terminal) =
        super::geometry::trap_neighbors(plan, 1264).map_err(|_| relation_error())?;
    super::validate::trap_neighbors(plan, 1264, &book, terminal)?;
    if !terminal
        || book.rows().iter().any(|cut| {
            (cut.operation == shape.step_call || cut.operation == shape.step_entry)
                && cut.publication == Publication::Task
        })
        || book
            .rows()
            .iter()
            .filter(|cut| {
                cut.operation == shape.step_entry && cut.publication == Publication::Frame
            })
            .count()
            != 1
    {
        return Err(relation_error());
    }
    let (sites, edges) = super::liveness::trap_structural_success_interference(plan)
        .map_err(|_| relation_error())?;
    let mut keys = Vec::new();
    keys.try_reserve_exact(sites.len())
        .map_err(|_| relation_error())?;
    keys.extend(sites.iter().map(|site| site.key));
    let colors = super::liveness::color(&keys, &edges).map_err(|_| relation_error())?;
    super::liveness::validate_trap_structural_colors(plan, &sites, &edges, &colors)
        .map_err(|_| relation_error())?;
    let color = |operation, role| -> Result<u16, ExecutionError> {
        let mut found = sites.iter().zip(&colors).filter(|(site, _)| {
            site.key.operation as usize == operation
                && site.key.within_operation == 0
                && site.role == role
        });
        let selected = *found
            .next()
            .map(|(_, color)| color)
            .ok_or_else(relation_error)?;
        if found.next().is_some() {
            return Err(relation_error());
        }
        Ok(selected)
    };
    let result = color(shape.step_call, super::liveness::SiteRole::CallResult)?;
    let arg = color(shape.call_argument, super::liveness::SiteRole::CallArgument)?;
    let param = color(shape.step_entry, super::liveness::SiteRole::Parameter)?;
    if arg == param || result == param || result == arg {
        return Err(relation_error());
    }
    let call_id = u32::try_from(shape.step_call).map_err(|_| relation_error())?;
    let mut call_slots = Vec::new();
    call_slots
        .try_reserve_exact(1)
        .map_err(|_| relation_error())?;
    call_slots.push(SlotSite {
        operation: shape.step_call,
        role: SlotRole::CallResult,
        subject: call_id,
        owner_function: call.function,
        value_kind: SlotValueKind::Range,
        nominal_type: 0,
        activation: ActivationSource::Current,
        generation: GenerationRule::FirstForSemanticIdentity,
        color: result,
        exits: Vec::new(),
    });
    let mut call_steps = Vec::new();
    call_steps
        .try_reserve_exact(6)
        .map_err(|_| relation_error())?;
    let mut fuel = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(1),
        EventOperand::CurrentFuel,
        EventOperand::AttemptedFuel,
    );
    fuel.cut = Some(CutKind::Fuel);
    call_steps.push(fuel);
    call_steps.push(template_base(
        EventKind::OpReached,
        EventCondition::Always,
        EventOperand::WorkId,
        EventOperand::Pack32_16_16(
            Box::new(EventOperand::ParentWorkId),
            Box::new(EventOperand::Constant(u64::from(incoming.operand_ordinal))),
            Box::new(EventOperand::Constant(u64::from(
                incoming.parent_operand_arity,
            ))),
        ),
        pack32(
            EventOperand::ContinuationOperation,
            EventOperand::ProducerOperation,
        ),
    ));
    let mut depth = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(3),
        EventOperand::PriorExpressionDepth,
        EventOperand::ExpressionDepth,
    );
    depth.cut = Some(CutKind::ExpressionDepth);
    call_steps.push(depth);
    for (child, relation, reason, tag) in [
        (shape.call_argument, argument, SuspensionReason::Child, 1),
        (shape.step_entry, callee, SuspensionReason::Call, 2),
    ] {
        let mut suspend = template_base(
            EventKind::OpSuspend,
            EventCondition::OnSuccess,
            EventOperand::WorkId,
            pack32(
                EventOperand::ChildWorkId,
                EventOperand::Constant(u64::from(relation.operation)),
            ),
            pack32(
                EventOperand::Constant(u64::from(call_id)),
                EventOperand::Constant(tag),
            ),
        );
        suspend.child = Some(child);
        suspend.suspension_reason = Some(reason);
        call_steps.push(suspend);
    }
    let mut complete = template_base(
        EventKind::OpComplete,
        EventCondition::OnSuccess,
        EventOperand::WorkId,
        pack32(
            EventOperand::Constant(1),
            EventOperand::Constant(u64::from(result)),
        ),
        pack32(
            EventOperand::ParentWorkId,
            EventOperand::Constant(u64::from(incoming.parent_operation)),
        ),
    );
    complete.completion = Some(Completion {
        disposition: CompletionDisposition::Value,
        result_slot: Some(result),
        target: CompletionTarget::ResumeParent {
            parent_operation: incoming.parent_operation,
        },
    });
    call_steps.push(complete);
    finish_template(&mut call_steps);
    let mut exits = Vec::new();
    exits.try_reserve_exact(1).map_err(|_| relation_error())?;
    exits.push(LifetimeExit {
        path: LifetimePath::RangeTrap,
        operation: shape.step_binary,
        kind: LifetimeExitKind::RetainedAtTerminal,
    });
    let mut param_slots = Vec::new();
    param_slots
        .try_reserve_exact(1)
        .map_err(|_| relation_error())?;
    param_slots.push(SlotSite {
        operation: shape.step_entry,
        role: SlotRole::Parameter,
        subject: 0,
        owner_function: entry.function,
        value_kind: SlotValueKind::Range,
        nominal_type: 0,
        activation: ActivationSource::Current,
        generation: GenerationRule::FirstForSemanticIdentity,
        color: param,
        exits,
    });
    let mut steps = Vec::new();
    steps.try_reserve_exact(9).map_err(|_| relation_error())?;
    let mut fuel = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(1),
        EventOperand::CurrentFuel,
        EventOperand::AttemptedFuel,
    );
    fuel.cut = Some(CutKind::Fuel);
    steps.push(fuel);
    steps.push(template_base(
        EventKind::OpReached,
        EventCondition::Always,
        EventOperand::WorkId,
        EventOperand::Pack32_16_16(
            Box::new(EventOperand::ParentWorkId),
            Box::new(EventOperand::Constant(u64::from(NO_OPERAND))),
            Box::new(EventOperand::Constant(0)),
        ),
        pack32(
            EventOperand::ContinuationOperation,
            EventOperand::ProducerOperation,
        ),
    ));
    let mut depth = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(2),
        EventOperand::PriorCallDepth,
        EventOperand::CallDepth,
    );
    depth.cut = Some(CutKind::CallDepth);
    steps.push(depth);
    let mut storage = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(4),
        EventOperand::CurrentStorage,
        EventOperand::AttemptedStorage,
    );
    storage.cut = Some(CutKind::LogicalStorage);
    steps.push(storage);
    steps.push(template_base(
        EventKind::ActivationEnter,
        EventCondition::OnSuccess,
        EventOperand::ActivationId,
        pack32(
            EventOperand::Constant(1),
            EventOperand::Constant(u64::from(call_id)),
        ),
        EventOperand::Pack32_16_16(
            Box::new(EventOperand::Constant(u64::from(call_id))),
            Box::new(EventOperand::Constant(1)),
            Box::new(EventOperand::Constant(u64::from(result))),
        ),
    ));
    let mut reserve = template_base(
        EventKind::SlotWrite,
        EventCondition::OnSuccess,
        EventOperand::Constant(u64::from(param) | (1u64 << 16)),
        EventOperand::Pack32_16_16(
            Box::new(EventOperand::NextSlotGeneration(param)),
            Box::new(EventOperand::Constant(1)),
            Box::new(EventOperand::Constant(1)),
        ),
        pack32(EventOperand::Constant(0), EventOperand::Constant(0)),
    );
    reserve.destination_slot = Some(param);
    reserve.slot_action = Some(SlotAction::Reserve);
    steps.push(reserve);
    let mut transfer = template_base(
        EventKind::SlotTransfer,
        EventCondition::OnCopy,
        EventOperand::Constant(u64::from(arg) | (u64::from(param) << 16)),
        pack32(
            EventOperand::SlotGeneration(arg),
            EventOperand::SlotGeneration(param),
        ),
        pack32(EventOperand::ActivationId, EventOperand::Constant(1)),
    );
    transfer.source_slot = Some(arg);
    transfer.destination_slot = Some(param);
    transfer.transfer = Some(Transfer::Copy);
    steps.push(transfer);
    let mut vacancy = template_base(
        EventKind::SlotWrite,
        EventCondition::OnCopy,
        EventOperand::Constant(u64::from(arg) | (4u64 << 16)),
        EventOperand::Constant(0),
        EventOperand::Constant(0),
    );
    vacancy.source_slot = Some(arg);
    vacancy.slot_action = Some(SlotAction::Vacate);
    steps.push(vacancy);
    let mut complete = template_base(
        EventKind::OpComplete,
        EventCondition::OnSuccess,
        EventOperand::WorkId,
        pack32(
            EventOperand::Constant(1),
            EventOperand::Constant(u64::from(result)),
        ),
        pack32(
            EventOperand::ParentWorkId,
            EventOperand::Constant(u64::from(call_id)),
        ),
    );
    complete.completion = Some(Completion {
        disposition: CompletionDisposition::Value,
        result_slot: Some(result),
        target: CompletionTarget::ResumeParent {
            parent_operation: call_id,
        },
    });
    steps.push(complete);
    finish_template(&mut steps);
    for step in &mut steps[..5] {
        step.activation = EventOperand::ParentActivationId;
    }
    steps[7].activation = EventOperand::ParentActivationId;
    plan.operations[shape.step_call].facts = Some(OperationFacts {
        fuel_charge: 1,
        structural_depth: 1,
        continuation: Some(shape.root_return),
        slots: call_slots,
        template: call_steps,
        responsibility: Responsibility::Generated,
    });
    plan.operations[shape.step_entry].facts = Some(OperationFacts {
        fuel_charge: 1,
        structural_depth: 0,
        continuation: Some(shape.step_call),
        slots: param_slots,
        template: steps,
        responsibility: Responsibility::Generated,
    });
    Ok(())
}

/// Propose the first nominal trap Let. Its retained-local exit is nominal;
/// colors use the partial structural held-color graph, which does not prove
/// all paths or authorize a plan seal.
pub(super) fn populate_trap_initial_let(plan: &mut NativePlanV1<'_>) -> Result<(), ExecutionError> {
    use crate::mir::Statement;
    let shape = trap_structure(plan)?;
    super::validate::relationships(plan)?;
    super::validate::edges(plan)?;
    let op = plan
        .operations
        .get(shape.initial_let)
        .ok_or_else(relation_error)?;
    if op.facts.is_some() {
        return Err(relation_error());
    }
    let block = plan.executable.function(op.function)?.block(op.block);
    let Statement::Let { local, .. } = block
        .statements()
        .get(op.statement)
        .ok_or_else(relation_error)?
    else {
        return Err(relation_error());
    };
    let subject = u32::try_from(local.0).map_err(|_| relation_error())?;
    let number = u32::try_from(shape.initial_let).map_err(|_| relation_error())?;
    let child = operand_relationship(plan, shape.initial_let, 0)?;
    let incoming = contained_relationship(
        plan,
        shape.root_entry,
        shape.root_entry,
        shape.initial_let,
        None,
    )?;
    let next = contained_relationship(
        plan,
        shape.root_entry,
        shape.initial_let,
        shape.assignment,
        None,
    )?;
    if child.operation as usize != shape.seed_call
        || !relationship_matches(plan, child)
        || !relationship_matches(plan, incoming)
        || !relationship_matches(plan, next)
    {
        return Err(relation_error());
    }
    let (book, terminal) =
        super::geometry::trap_neighbors(plan, 1264).map_err(|_| relation_error())?;
    super::validate::trap_neighbors(plan, 1264, &book, terminal)?;
    if !terminal
        || book
            .rows()
            .iter()
            .filter(|cut| {
                cut.operation == shape.initial_let && cut.publication == Publication::Task
            })
            .count()
            != 2
        || book
            .rows()
            .iter()
            .filter(|cut| {
                cut.operation == shape.initial_let && cut.publication == Publication::FrameSlot
            })
            .count()
            != 2
    {
        return Err(relation_error());
    }
    let (sites, edges) = super::liveness::trap_structural_success_interference(plan)
        .map_err(|_| relation_error())?;
    let mut keys = Vec::new();
    keys.try_reserve_exact(sites.len())
        .map_err(|_| relation_error())?;
    keys.extend(sites.iter().map(|site| site.key));
    let colors = super::liveness::color(&keys, &edges).map_err(|_| relation_error())?;
    super::liveness::validate_trap_structural_colors(plan, &sites, &edges, &colors)
        .map_err(|_| relation_error())?;
    let color = |operation, role| -> Result<u16, ExecutionError> {
        let mut rows = sites.iter().zip(&colors).filter(|(site, _)| {
            site.key.operation as usize == operation
                && site.key.within_operation == 0
                && site.role == role
        });
        let color = *rows
            .next()
            .map(|(_, color)| color)
            .ok_or_else(relation_error)?;
        if rows.next().is_some() {
            return Err(relation_error());
        }
        Ok(color)
    };
    let source = color(shape.seed_call, super::liveness::SiteRole::CallResult)?;
    let destination = color(shape.initial_let, super::liveness::SiteRole::Local)?;
    if source == destination {
        return Err(relation_error());
    }
    let mut exits = Vec::new();
    exits.try_reserve_exact(1).map_err(|_| relation_error())?;
    exits.push(LifetimeExit {
        path: LifetimePath::RangeTrap,
        operation: shape.step_binary,
        kind: LifetimeExitKind::RetainedAtTerminal,
    });
    let mut slots = Vec::new();
    slots.try_reserve_exact(1).map_err(|_| relation_error())?;
    slots.push(SlotSite {
        operation: shape.initial_let,
        role: SlotRole::Local,
        subject,
        owner_function: op.function,
        value_kind: SlotValueKind::State,
        nominal_type: 0x8000_0000,
        activation: ActivationSource::Current,
        generation: GenerationRule::FirstForSemanticIdentity,
        color: destination,
        exits,
    });
    let mut template = Vec::new();
    template
        .try_reserve_exact(10)
        .map_err(|_| relation_error())?;
    let mut fuel = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(1),
        EventOperand::CurrentFuel,
        EventOperand::AttemptedFuel,
    );
    fuel.cut = Some(CutKind::Fuel);
    template.push(fuel);
    template.push(template_base(
        EventKind::OpReached,
        EventCondition::Always,
        EventOperand::WorkId,
        EventOperand::Pack32_16_16(
            Box::new(EventOperand::ParentWorkId),
            Box::new(EventOperand::Constant(u64::from(NO_OPERAND))),
            Box::new(EventOperand::Constant(0)),
        ),
        pack32(
            EventOperand::ContinuationOperation,
            EventOperand::ProducerOperation,
        ),
    ));
    let mut lookup = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(4),
        EventOperand::CurrentStorage,
        EventOperand::AttemptedStorage,
    );
    lookup.cut = Some(CutKind::LogicalStorage);
    template.push(lookup);
    for _ in 0..2 {
        let mut task = template_base(
            EventKind::Cut,
            EventCondition::OnGrowth,
            EventOperand::Constant(4),
            EventOperand::CurrentStorage,
            EventOperand::AttemptedStorage,
        );
        task.cut = Some(CutKind::LogicalStorage);
        task.growth_component = Some(0);
        template.push(task);
    }
    let mut suspend = template_base(
        EventKind::OpSuspend,
        EventCondition::OnSuccess,
        EventOperand::WorkId,
        pack32(
            EventOperand::ChildWorkId,
            EventOperand::Constant(u64::from(child.operation)),
        ),
        pack32(
            EventOperand::Constant(u64::from(number)),
            EventOperand::Constant(1),
        ),
    );
    suspend.child = Some(shape.seed_call);
    suspend.suspension_reason = Some(SuspensionReason::Child);
    template.push(suspend);
    // FA10: a denied binding-publication cut leaves the LOCAL generation absent.
    let mut publish = template_base(
        EventKind::Cut,
        EventCondition::OnSuccess,
        EventOperand::Constant(4),
        EventOperand::CurrentStorage,
        EventOperand::AttemptedStorage,
    );
    publish.cut = Some(CutKind::LogicalStorage);
    template.push(publish);
    let mut reserve = template_base(
        EventKind::SlotWrite,
        EventCondition::OnSuccess,
        EventOperand::Constant(u64::from(destination) | (1u64 << 16)),
        EventOperand::Pack32_16_16(
            Box::new(EventOperand::NextSlotGeneration(destination)),
            Box::new(EventOperand::Constant(2)),
            Box::new(EventOperand::Constant(1)),
        ),
        pack32(
            EventOperand::Constant(u64::from(subject)),
            EventOperand::Constant(0x8000_0000),
        ),
    );
    reserve.destination_slot = Some(destination);
    reserve.slot_action = Some(SlotAction::Reserve);
    template.push(reserve);
    let mut transfer = template_base(
        EventKind::SlotTransfer,
        EventCondition::OnMove,
        EventOperand::Constant(u64::from(source) | (u64::from(destination) << 16)),
        pack32(
            EventOperand::SlotGeneration(source),
            EventOperand::SlotGeneration(destination),
        ),
        pack32(EventOperand::ActivationId, EventOperand::Constant(2)),
    );
    transfer.source_slot = Some(source);
    transfer.destination_slot = Some(destination);
    transfer.transfer = Some(Transfer::Move);
    template.push(transfer);
    let mut complete = template_base(
        EventKind::OpComplete,
        EventCondition::OnSuccess,
        EventOperand::WorkId,
        pack32(
            EventOperand::Constant(3),
            EventOperand::Constant(u64::from(NO_OPERATION)),
        ),
        pack32(
            EventOperand::NextWorkId,
            EventOperand::Constant(u64::from(next.operation)),
        ),
    );
    complete.completion = Some(Completion {
        disposition: CompletionDisposition::NoValue,
        result_slot: None,
        target: CompletionTarget::Fresh { relationship: next },
    });
    template.push(complete);
    finish_template(&mut template);
    plan.operations[shape.initial_let].facts = Some(OperationFacts {
        fuel_charge: 1,
        structural_depth: 0,
        continuation: Some(shape.root_entry),
        slots,
        template,
        responsibility: Responsibility::Generated,
    });
    Ok(())
}

/// Propose only the nominal trap path's zero-argument seed Call. The exclusive
/// index hold is not a carrier RESERVE or a completed all-path proof.
pub(super) fn populate_trap_seed_call(plan: &mut NativePlanV1<'_>) -> Result<(), ExecutionError> {
    use crate::hir::{ExprKind, ExprType};
    let shape = trap_structure(plan)?;
    super::validate::relationships(plan)?;
    super::validate::edges(plan)?;
    let op = plan
        .operations
        .get(shape.seed_call)
        .ok_or_else(relation_error)?;
    if op.facts.is_some()
        || !op.children.is_empty()
        || !matches!(op.expression.as_ref(), Some(expr)
        if expr.ty == ExprType::Record(crate::hir::RecordId(0)) && matches!(&expr.kind,
            ExprKind::Call { function, arguments } if function.0 == 0 && arguments.is_empty()))
    {
        return Err(relation_error());
    }
    let incoming = operand_relationship(plan, shape.initial_let, 0)?;
    let callee = contained_relationship(
        plan,
        shape.seed_call,
        shape.seed_call,
        shape.seed_entry,
        None,
    )?;
    if incoming.operation as usize != shape.seed_call
        || !relationship_matches(plan, incoming)
        || !relationship_matches(plan, callee)
    {
        return Err(relation_error());
    }
    let (book, terminal) =
        super::geometry::trap_neighbors(plan, 1264).map_err(|_| relation_error())?;
    super::validate::trap_neighbors(plan, 1264, &book, terminal)?;
    if !terminal
        || book
            .rows()
            .iter()
            .any(|cut| cut.operation == shape.seed_call && cut.publication == Publication::Task)
    {
        return Err(relation_error());
    }
    let (sites, edges) = super::liveness::trap_structural_success_interference(plan)
        .map_err(|_| relation_error())?;
    let mut keys = Vec::new();
    keys.try_reserve_exact(sites.len())
        .map_err(|_| relation_error())?;
    keys.extend(sites.iter().map(|site| site.key));
    let colors = super::liveness::color(&keys, &edges).map_err(|_| relation_error())?;
    super::liveness::validate_trap_structural_colors(plan, &sites, &edges, &colors)
        .map_err(|_| relation_error())?;
    let mut found = sites.iter().zip(&colors).filter(|(site, _)| {
        site.key.operation as usize == shape.seed_call
            && site.key.within_operation == 0
            && site.role == super::liveness::SiteRole::CallResult
    });
    let color = *found
        .next()
        .map(|(_, color)| color)
        .ok_or_else(relation_error)?;
    if found.next().is_some() {
        return Err(relation_error());
    }
    let call = u32::try_from(shape.seed_call).map_err(|_| relation_error())?;
    let mut exits = Vec::new();
    exits.try_reserve_exact(1).map_err(|_| relation_error())?;
    exits.push(LifetimeExit {
        path: LifetimePath::RangeTrap,
        operation: shape.initial_let,
        kind: LifetimeExitKind::Transferred,
    });
    let mut slots = Vec::new();
    slots.try_reserve_exact(1).map_err(|_| relation_error())?;
    slots.push(SlotSite {
        operation: shape.seed_call,
        role: SlotRole::CallResult,
        subject: call,
        owner_function: op.function,
        value_kind: SlotValueKind::State,
        nominal_type: 0x8000_0000,
        activation: ActivationSource::Current,
        generation: GenerationRule::FirstForSemanticIdentity,
        color,
        exits,
    });
    let mut template = Vec::new();
    template
        .try_reserve_exact(5)
        .map_err(|_| relation_error())?;
    let mut fuel = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(1),
        EventOperand::CurrentFuel,
        EventOperand::AttemptedFuel,
    );
    fuel.cut = Some(CutKind::Fuel);
    template.push(fuel);
    template.push(template_base(
        EventKind::OpReached,
        EventCondition::Always,
        EventOperand::WorkId,
        EventOperand::Pack32_16_16(
            Box::new(EventOperand::ParentWorkId),
            Box::new(EventOperand::Constant(u64::from(incoming.operand_ordinal))),
            Box::new(EventOperand::Constant(u64::from(
                incoming.parent_operand_arity,
            ))),
        ),
        pack32(
            EventOperand::ContinuationOperation,
            EventOperand::ProducerOperation,
        ),
    ));
    let mut depth = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(3),
        EventOperand::PriorExpressionDepth,
        EventOperand::ExpressionDepth,
    );
    depth.cut = Some(CutKind::ExpressionDepth);
    template.push(depth);
    let mut suspend = template_base(
        EventKind::OpSuspend,
        EventCondition::OnSuccess,
        EventOperand::WorkId,
        pack32(
            EventOperand::ChildWorkId,
            EventOperand::Constant(u64::from(callee.operation)),
        ),
        pack32(
            EventOperand::Constant(u64::from(call)),
            EventOperand::Constant(2),
        ),
    );
    suspend.child = Some(shape.seed_entry);
    suspend.suspension_reason = Some(SuspensionReason::Call);
    template.push(suspend);
    let mut complete = template_base(
        EventKind::OpComplete,
        EventCondition::OnSuccess,
        EventOperand::WorkId,
        pack32(
            EventOperand::Constant(1),
            EventOperand::Constant(u64::from(color)),
        ),
        pack32(
            EventOperand::ParentWorkId,
            EventOperand::Constant(u64::from(incoming.parent_operation)),
        ),
    );
    complete.completion = Some(Completion {
        disposition: CompletionDisposition::Value,
        result_slot: Some(color),
        target: CompletionTarget::ResumeParent {
            parent_operation: incoming.parent_operation,
        },
    });
    template.push(complete);
    finish_template(&mut template);
    plan.operations[shape.seed_call].facts = Some(OperationFacts {
        fuel_charge: 1,
        structural_depth: 1,
        continuation: Some(shape.initial_let),
        slots,
        template,
        responsibility: Responsibility::Generated,
    });
    Ok(())
}

/// Propose only the nominal trap path's zero-parameter seed Entry template.
/// Its color comes from the partial structural held-color graph, not a
/// complete all-path liveness proof; no emission or seal follows.
pub(super) fn populate_trap_seed_entry(plan: &mut NativePlanV1<'_>) -> Result<(), ExecutionError> {
    let shape = trap_structure(plan)?;
    super::validate::relationships(plan)?;
    super::validate::edges(plan)?;
    let (book, reached_trap) =
        super::geometry::trap_neighbors(plan, 1264).map_err(|_| relation_error())?;
    super::validate::trap_neighbors(plan, 1264, &book, reached_trap)?;
    if !reached_trap || plan.operations[shape.seed_entry].facts.is_some() {
        return Err(relation_error());
    }
    let incoming = contained_relationship(
        plan,
        shape.seed_call,
        shape.seed_call,
        shape.seed_entry,
        None,
    )?;
    if !relationship_matches(plan, incoming)
        || book
            .rows()
            .iter()
            .filter(|cut| {
                cut.operation == shape.seed_entry && cut.publication == Publication::Frame
            })
            .count()
            != 1
        || book
            .rows()
            .iter()
            .any(|cut| cut.operation == shape.seed_entry && cut.publication == Publication::Task)
    {
        return Err(relation_error());
    }
    let (sites, edges) = super::liveness::trap_structural_success_interference(plan)
        .map_err(|_| relation_error())?;
    let mut keys = Vec::new();
    keys.try_reserve_exact(sites.len())
        .map_err(|_| relation_error())?;
    keys.extend(sites.iter().map(|site| site.key));
    let colors = super::liveness::color(&keys, &edges).map_err(|_| relation_error())?;
    super::liveness::validate_trap_structural_colors(plan, &sites, &edges, &colors)
        .map_err(|_| relation_error())?;
    let mut found = sites.iter().zip(&colors).filter(|(site, _)| {
        site.key.operation as usize == shape.seed_call
            && site.role == super::liveness::SiteRole::CallResult
    });
    let color = *found
        .next()
        .map(|(_, color)| color)
        .ok_or_else(relation_error)?;
    if found.next().is_some() {
        return Err(relation_error());
    }
    let call_id = u32::try_from(shape.seed_call).map_err(|_| relation_error())?;
    let mut template = Vec::new();
    template
        .try_reserve_exact(6)
        .map_err(|_| relation_error())?;
    let mut fuel = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(1),
        EventOperand::CurrentFuel,
        EventOperand::AttemptedFuel,
    );
    fuel.cut = Some(CutKind::Fuel);
    template.push(fuel);
    template.push(template_base(
        EventKind::OpReached,
        EventCondition::Always,
        EventOperand::WorkId,
        EventOperand::Pack32_16_16(
            Box::new(EventOperand::ParentWorkId),
            Box::new(EventOperand::Constant(u64::from(NO_OPERAND))),
            Box::new(EventOperand::Constant(0)),
        ),
        pack32(
            EventOperand::ContinuationOperation,
            EventOperand::ProducerOperation,
        ),
    ));
    let mut depth = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(2),
        EventOperand::PriorCallDepth,
        EventOperand::CallDepth,
    );
    depth.cut = Some(CutKind::CallDepth);
    template.push(depth);
    let mut frame = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(4),
        EventOperand::CurrentStorage,
        EventOperand::AttemptedStorage,
    );
    frame.cut = Some(CutKind::LogicalStorage);
    template.push(frame);
    template.push(template_base(
        EventKind::ActivationEnter,
        EventCondition::OnSuccess,
        EventOperand::ActivationId,
        pack32(
            EventOperand::Constant(0),
            EventOperand::Constant(u64::from(call_id)),
        ),
        EventOperand::Pack32_16_16(
            Box::new(EventOperand::Constant(u64::from(call_id))),
            Box::new(EventOperand::Constant(0)),
            Box::new(EventOperand::Constant(u64::from(color))),
        ),
    ));
    let mut complete = template_base(
        EventKind::OpComplete,
        EventCondition::OnSuccess,
        EventOperand::WorkId,
        pack32(
            EventOperand::Constant(1),
            EventOperand::Constant(u64::from(color)),
        ),
        pack32(
            EventOperand::ParentWorkId,
            EventOperand::Constant(u64::from(call_id)),
        ),
    );
    complete.completion = Some(Completion {
        disposition: CompletionDisposition::Value,
        result_slot: Some(color),
        target: CompletionTarget::ResumeParent {
            parent_operation: call_id,
        },
    });
    template.push(complete);
    finish_template(&mut template);
    for step in &mut template[..5] {
        step.activation = EventOperand::ParentActivationId;
    }
    plan.operations[shape.seed_entry].facts = Some(OperationFacts {
        fuel_charge: 1,
        structural_depth: 0,
        continuation: Some(shape.seed_call),
        slots: Vec::new(),
        template,
        responsibility: Responsibility::Generated,
    });
    Ok(())
}

/// Propose the nominal trap path's seed Return only. The State result moves
/// from its record-build generation into the caller's CallResult generation;
/// colors use the partial structural held-color graph, not an all-path proof
/// or plan seal. The lifecycle exits remain nominal-path proposals.
pub(super) fn populate_trap_seed_return(plan: &mut NativePlanV1<'_>) -> Result<(), ExecutionError> {
    let shape = trap_structure(plan)?;
    super::validate::relationships(plan)?;
    super::validate::edges(plan)?;
    let (book, terminal) =
        super::geometry::trap_neighbors(plan, 1264).map_err(|_| relation_error())?;
    super::validate::trap_neighbors(plan, 1264, &book, terminal)?;
    if !terminal || plan.operations[shape.seed_return].facts.is_some() {
        return Err(relation_error());
    }
    let incoming = contained_relationship(
        plan,
        shape.seed_entry,
        shape.seed_entry,
        shape.seed_return,
        None,
    )?;
    let child = operand_relationship(plan, shape.seed_return, 0)?;
    if !relationship_matches(plan, incoming)
        || !relationship_matches(plan, child)
        || child.operation as usize != shape.seed_record
        || book
            .rows()
            .iter()
            .filter(|cut| {
                cut.operation == shape.seed_return && cut.publication == Publication::Task
            })
            .count()
            != 1
        || book
            .rows()
            .iter()
            .filter(|cut| {
                cut.operation == shape.seed_return && cut.publication == Publication::Value
            })
            .count()
            != 1
    {
        return Err(relation_error());
    }
    let (sites, edges) = super::liveness::trap_structural_success_interference(plan)
        .map_err(|_| relation_error())?;
    let mut keys = Vec::new();
    keys.try_reserve_exact(sites.len())
        .map_err(|_| relation_error())?;
    keys.extend(sites.iter().map(|site| site.key));
    let colors = super::liveness::color(&keys, &edges).map_err(|_| relation_error())?;
    super::liveness::validate_trap_structural_colors(plan, &sites, &edges, &colors)
        .map_err(|_| relation_error())?;
    let color = |operation, role| -> Result<u16, ExecutionError> {
        let mut rows = sites
            .iter()
            .zip(&colors)
            .filter(|(site, _)| site.key.operation as usize == operation && site.role == role);
        let found = *rows
            .next()
            .map(|(_, color)| color)
            .ok_or_else(relation_error)?;
        if rows.next().is_some() {
            return Err(relation_error());
        }
        Ok(found)
    };
    let source = color(shape.seed_record, super::liveness::SiteRole::RecordBuild)?;
    let result = color(shape.seed_call, super::liveness::SiteRole::CallResult)?;
    if source == result {
        return Err(relation_error());
    }
    let ret = u32::try_from(shape.seed_return).map_err(|_| relation_error())?;
    let call = u32::try_from(shape.seed_call).map_err(|_| relation_error())?;
    let mut template = Vec::new();
    template
        .try_reserve_exact(9)
        .map_err(|_| relation_error())?;
    let mut fuel = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(1),
        EventOperand::CurrentFuel,
        EventOperand::AttemptedFuel,
    );
    fuel.cut = Some(CutKind::Fuel);
    template.push(fuel);
    template.push(template_base(
        EventKind::OpReached,
        EventCondition::Always,
        EventOperand::WorkId,
        EventOperand::Pack32_16_16(
            Box::new(EventOperand::ParentWorkId),
            Box::new(EventOperand::Constant(u64::from(NO_OPERAND))),
            Box::new(EventOperand::Constant(0)),
        ),
        pack32(
            EventOperand::ContinuationOperation,
            EventOperand::ProducerOperation,
        ),
    ));
    let mut task = template_base(
        EventKind::Cut,
        EventCondition::OnGrowth,
        EventOperand::Constant(4),
        EventOperand::CurrentStorage,
        EventOperand::AttemptedStorage,
    );
    task.cut = Some(CutKind::LogicalStorage);
    task.growth_component = Some(0);
    template.push(task);
    let mut suspend = template_base(
        EventKind::OpSuspend,
        EventCondition::OnSuccess,
        EventOperand::WorkId,
        pack32(
            EventOperand::ChildWorkId,
            EventOperand::Constant(u64::from(child.operation)),
        ),
        pack32(
            EventOperand::Constant(u64::from(ret)),
            EventOperand::Constant(1),
        ),
    );
    suspend.child = Some(shape.seed_record);
    suspend.suspension_reason = Some(SuspensionReason::Child);
    template.push(suspend);
    let mut storage = template_base(
        EventKind::Cut,
        EventCondition::OnSuccess,
        EventOperand::Constant(4),
        EventOperand::CurrentStorage,
        EventOperand::AttemptedStorage,
    );
    storage.cut = Some(CutKind::LogicalStorage);
    template.push(storage);
    let mut reserve = template_base(
        EventKind::SlotWrite,
        EventCondition::OnSuccess,
        EventOperand::Constant(u64::from(result) | (1_u64 << 16)),
        EventOperand::Pack32_16_16(
            Box::new(EventOperand::NextSlotGeneration(result)),
            Box::new(EventOperand::Constant(6)),
            Box::new(EventOperand::Constant(1)),
        ),
        pack32(
            EventOperand::Constant(u64::from(call)),
            EventOperand::Constant(0x8000_0000),
        ),
    );
    reserve.activation = EventOperand::ParentActivationId;
    reserve.destination_slot = Some(result);
    reserve.slot_action = Some(SlotAction::Reserve);
    template.push(reserve);
    let mut transfer = template_base(
        EventKind::SlotTransfer,
        EventCondition::OnMove,
        EventOperand::Constant(u64::from(source) | (u64::from(result) << 16)),
        pack32(
            EventOperand::SlotGeneration(source),
            EventOperand::SlotGeneration(result),
        ),
        pack32(EventOperand::ParentActivationId, EventOperand::Constant(2)),
    );
    transfer.source_slot = Some(source);
    transfer.destination_slot = Some(result);
    transfer.transfer = Some(Transfer::Move);
    template.push(transfer);
    let mut leave = template_base(
        EventKind::ActivationLeave,
        EventCondition::OnSuccess,
        EventOperand::ActivationId,
        pack32(
            EventOperand::Constant(u64::from(ret)),
            EventOperand::Constant(u64::from(call)),
        ),
        pack32(
            EventOperand::Constant(u64::from(result)),
            EventOperand::Constant(1),
        ),
    );
    leave.activation = EventOperand::ParentActivationId;
    template.push(leave);
    let mut complete = template_base(
        EventKind::OpComplete,
        EventCondition::OnSuccess,
        EventOperand::WorkId,
        pack32(
            EventOperand::Constant(1),
            EventOperand::Constant(u64::from(result)),
        ),
        pack32(
            EventOperand::ParentWorkId,
            EventOperand::Constant(u64::from(incoming.parent_operation)),
        ),
    );
    complete.completion = Some(Completion {
        disposition: CompletionDisposition::Value,
        result_slot: Some(result),
        target: CompletionTarget::ResumeParent {
            parent_operation: incoming.parent_operation,
        },
    });
    template.push(complete);
    finish_template(&mut template);
    plan.operations[shape.seed_return].facts = Some(OperationFacts {
        fuel_charge: 1,
        structural_depth: 0,
        continuation: Some(shape.seed_entry),
        slots: Vec::new(),
        template,
        responsibility: Responsibility::Generated,
    });
    Ok(())
}

/// Nominal `trap` proposal for the seed constructor. The colors use the
/// partial structural held-color graph; the full validator must prove all
/// configured-stop/control paths before this template can be sealed.
/// Each partial observes a Copy from its still-available source and is
/// immediately followed by the vacancy of that exact source (FA6).
/// Construct only the two nominal trap seed literals. This is a provisional
/// fragment; nominal liveness is not the required complete all-path seal.
pub(super) fn populate_trap_seed_literals_fa6(
    plan: &mut NativePlanV1<'_>,
) -> Result<(), ExecutionError> {
    use crate::hir::{ExprKind, ExprType, RangeTypeId};
    let shape = trap_structure(plan)?;
    super::validate::relationships(plan)?;
    super::validate::edges(plan)?;
    let record = plan
        .operations
        .get(shape.seed_record)
        .ok_or_else(relation_error)?;
    let [left, right] = record.children.as_slice() else {
        return Err(relation_error());
    };
    let children = [*left, *right];
    let ExprKind::RecordConstruct { fields, .. } =
        &record.expression.as_ref().ok_or_else(relation_error)?.kind
    else {
        return Err(relation_error());
    };
    if fields.len() != 2 || fields[0].field.0 != 1 || fields[1].field.0 != 0 {
        return Err(relation_error());
    }
    let (book, terminal) =
        super::geometry::trap_neighbors(plan, 1264).map_err(|_| relation_error())?;
    super::validate::trap_neighbors(plan, 1264, &book, terminal)?;
    if !terminal {
        return Err(relation_error());
    }
    let (sites, edges) = super::liveness::trap_structural_success_interference(plan)
        .map_err(|_| relation_error())?;
    let mut keys = Vec::new();
    keys.try_reserve_exact(sites.len())
        .map_err(|_| relation_error())?;
    keys.extend(sites.iter().map(|site| site.key));
    let colors = super::liveness::color(&keys, &edges).map_err(|_| relation_error())?;
    super::liveness::validate_trap_structural_colors(plan, &sites, &edges, &colors)
        .map_err(|_| relation_error())?;
    let mut results = Vec::new();
    results.try_reserve_exact(2).map_err(|_| relation_error())?;
    for (ordinal, (index, nominal, literal)) in [(children[0], 1u32, 64i64), (children[1], 0, 10)]
        .into_iter()
        .enumerate()
    {
        let op = plan.operations.get(index).ok_or_else(relation_error)?;
        let range_id = usize::try_from(nominal).map_err(|_| relation_error())?;
        if op.facts.is_some()
            || !op.children.is_empty()
            || op.expression.as_ref() != Some(&fields[ordinal].value)
            || !matches!(op.expression.as_ref(), Some(expr) if expr.ty == ExprType::Range(RangeTypeId(range_id))
                && matches!(&expr.kind, ExprKind::FormedRangeLiteral(value) if *value == literal))
            || book
                .rows()
                .iter()
                .filter(|cut| cut.operation == index && cut.publication == Publication::Value)
                .count()
                != 1
        {
            return Err(relation_error());
        }
        let relation = operand_relationship(plan, shape.seed_record, ordinal)?;
        if relation.operation as usize != index || !relationship_matches(plan, relation) {
            return Err(relation_error());
        }
        let mut found = sites.iter().zip(&colors).filter(|(site, _)| {
            site.key.operation as usize == index
                && site.key.within_operation == 0
                && site.role == super::liveness::SiteRole::Expression
        });
        let color = *found
            .next()
            .map(|(_, color)| color)
            .ok_or_else(relation_error)?;
        if found.next().is_some() {
            return Err(relation_error());
        }
        results.push((
            index,
            scalar_leaf_template(
                plan,
                index,
                SlotRole::Expression,
                color,
                nominal,
                2,
                shape.seed_record,
                shape.seed_record,
                LifetimePath::RangeTrap,
                Some(literal),
                None,
            )?,
        ));
    }
    for (index, facts) in results {
        plan.operations[index].facts = Some(facts);
    }
    Ok(())
}

pub(super) fn populate_trap_seed_record(plan: &mut NativePlanV1<'_>) -> Result<(), ExecutionError> {
    use crate::hir::{ExprKind, ExprType};
    let shape = trap_structure(plan)?;
    super::validate::relationships(plan)?;
    super::validate::edges(plan)?;
    let record = plan
        .operations
        .get(shape.seed_record)
        .ok_or_else(relation_error)?;
    if record.facts.is_some() {
        return Err(relation_error());
    }
    let [left, x] = record.children.as_slice() else {
        return Err(relation_error());
    };
    let (left, x) = (*left, *x);
    let expression = record.expression.as_ref().ok_or_else(relation_error)?;
    let ExprKind::RecordConstruct {
        record: record_id,
        fields,
    } = &expression.kind
    else {
        return Err(relation_error());
    };
    if record_id.0 != 0
        || fields.len() != 2
        || fields[0].field.0 != 1
        || fields[1].field.0 != 0
        || fields[0].value.ty != ExprType::Range(crate::hir::RangeTypeId(1))
        || fields[1].value.ty != ExprType::Range(crate::hir::RangeTypeId(0))
        || plan
            .operations
            .get(left)
            .and_then(|op| op.expression.as_ref())
            != Some(&fields[0].value)
        || plan.operations.get(x).and_then(|op| op.expression.as_ref()) != Some(&fields[1].value)
    {
        return Err(relation_error());
    }
    let incoming = operand_relationship(plan, shape.seed_return, 0)?;
    let left_relation = operand_relationship(plan, shape.seed_record, 0)?;
    let x_relation = operand_relationship(plan, shape.seed_record, 1)?;
    if incoming.operation as usize != shape.seed_record
        || left_relation.operation as usize != left
        || x_relation.operation as usize != x
        || !relationship_matches(plan, incoming)
        || !relationship_matches(plan, left_relation)
        || !relationship_matches(plan, x_relation)
    {
        return Err(relation_error());
    }
    let (book, terminal) =
        super::geometry::trap_neighbors(plan, 1264).map_err(|_| relation_error())?;
    super::validate::trap_neighbors(plan, 1264, &book, terminal)?;
    if !terminal
        || book
            .rows()
            .iter()
            .filter(|cut| {
                cut.operation == shape.seed_record && cut.publication == Publication::Task
            })
            .count()
            != 2
        || book
            .rows()
            .iter()
            .filter(|cut| {
                cut.operation == shape.seed_record && cut.publication == Publication::PublicField
            })
            .count()
            != 1
        || book
            .rows()
            .iter()
            .filter(|cut| {
                cut.operation == shape.seed_record && cut.publication == Publication::Value
            })
            .count()
            != 1
    {
        return Err(relation_error());
    }
    let (sites, edges) = super::liveness::trap_structural_success_interference(plan)
        .map_err(|_| relation_error())?;
    let mut keys = Vec::new();
    keys.try_reserve_exact(sites.len())
        .map_err(|_| relation_error())?;
    keys.extend(sites.iter().map(|site| site.key));
    let colors = super::liveness::color(&keys, &edges).map_err(|_| relation_error())?;
    super::liveness::validate_trap_structural_colors(plan, &sites, &edges, &colors)
        .map_err(|_| relation_error())?;
    let color = |operation, role| -> Result<u16, ExecutionError> {
        let mut found = sites
            .iter()
            .zip(&colors)
            .filter(|(site, _)| site.key.operation as usize == operation && site.role == role);
        let selected = *found
            .next()
            .map(|(_, color)| color)
            .ok_or_else(relation_error)?;
        if found.next().is_some() {
            return Err(relation_error());
        }
        Ok(selected)
    };
    let builder = color(shape.seed_record, super::liveness::SiteRole::RecordBuild)?;
    let left_color = color(left, super::liveness::SiteRole::Expression)?;
    let x_color = color(x, super::liveness::SiteRole::Expression)?;
    if builder == left_color || builder == x_color || left_color == x_color {
        return Err(relation_error());
    }
    let operation = u32::try_from(shape.seed_record).map_err(|_| relation_error())?;
    let parent = u32::try_from(shape.seed_return).map_err(|_| relation_error())?;
    let mut exits = Vec::new();
    exits.try_reserve_exact(1).map_err(|_| relation_error())?;
    exits.push(LifetimeExit {
        path: LifetimePath::RangeTrap,
        operation: shape.seed_return,
        kind: LifetimeExitKind::Transferred,
    });
    let mut slots = Vec::new();
    slots.try_reserve_exact(1).map_err(|_| relation_error())?;
    slots.push(SlotSite {
        operation: shape.seed_record,
        role: SlotRole::RecordBuild,
        subject: operation,
        owner_function: record.function,
        value_kind: SlotValueKind::State,
        nominal_type: 0x8000_0000,
        activation: ActivationSource::Current,
        generation: GenerationRule::FirstForSemanticIdentity,
        color: builder,
        exits,
    });
    let mut steps = Vec::new();
    steps.try_reserve_exact(16).map_err(|_| relation_error())?;
    let mut fuel = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(1),
        EventOperand::CurrentFuel,
        EventOperand::AttemptedFuel,
    );
    fuel.cut = Some(CutKind::Fuel);
    steps.push(fuel);
    steps.push(template_base(
        EventKind::OpReached,
        EventCondition::Always,
        EventOperand::WorkId,
        EventOperand::Pack32_16_16(
            Box::new(EventOperand::ParentWorkId),
            Box::new(EventOperand::Constant(0)),
            Box::new(EventOperand::Constant(1)),
        ),
        pack32(
            EventOperand::ContinuationOperation,
            EventOperand::ProducerOperation,
        ),
    ));
    let mut depth = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(3),
        EventOperand::PriorExpressionDepth,
        EventOperand::ExpressionDepth,
    );
    depth.cut = Some(CutKind::ExpressionDepth);
    steps.push(depth);
    for _ in 0..2 {
        let mut cut = template_base(
            EventKind::Cut,
            EventCondition::OnGrowth,
            EventOperand::Constant(4),
            EventOperand::CurrentStorage,
            EventOperand::AttemptedStorage,
        );
        cut.cut = Some(CutKind::LogicalStorage);
        cut.growth_component = Some(0);
        steps.push(cut);
    }
    for (child, relation) in [(left, left_relation), (x, x_relation)] {
        let mut suspend = template_base(
            EventKind::OpSuspend,
            EventCondition::OnSuccess,
            EventOperand::WorkId,
            pack32(
                EventOperand::ChildWorkId,
                EventOperand::Constant(u64::from(relation.operation)),
            ),
            pack32(
                EventOperand::Constant(u64::from(operation)),
                EventOperand::Constant(1),
            ),
        );
        suspend.child = Some(child);
        suspend.suspension_reason = Some(SuspensionReason::Child);
        steps.push(suspend);
    }
    let mut field_reserve = template_base(
        EventKind::Cut,
        EventCondition::OnSuccess,
        EventOperand::Constant(4),
        EventOperand::CurrentStorage,
        EventOperand::AttemptedStorage,
    );
    field_reserve.cut = Some(CutKind::LogicalStorage);
    steps.push(field_reserve);
    let mut reserve = template_base(
        EventKind::SlotWrite,
        EventCondition::OnSuccess,
        EventOperand::Constant(u64::from(builder) | (1u64 << 16)),
        EventOperand::Pack32_16_16(
            Box::new(EventOperand::NextSlotGeneration(builder)),
            Box::new(EventOperand::Constant(4)),
            Box::new(EventOperand::Constant(1)),
        ),
        pack32(
            EventOperand::Constant(u64::from(operation)),
            EventOperand::Constant(0x8000_0000),
        ),
    );
    reserve.destination_slot = Some(builder);
    reserve.slot_action = Some(SlotAction::Reserve);
    steps.push(reserve);
    for (field, source, before, after) in
        [(1u32, left_color, 0u16, 2u16), (0u32, x_color, 2u16, 3u16)]
    {
        let mut partial = template_base(
            EventKind::SlotWrite,
            EventCondition::OnSuccess,
            EventOperand::Constant(u64::from(builder) | (2u64 << 16)),
            if field == 1 {
                EventOperand::Constant(0)
            } else {
                EventOperand::ValueBits {
                    slot: source,
                    half: 0,
                }
            },
            if field == 1 {
                EventOperand::ValueBits {
                    slot: source,
                    half: 0,
                }
            } else {
                EventOperand::ValueBits {
                    slot: builder,
                    half: 1,
                }
            },
        );
        partial.source_slot = Some(source);
        partial.destination_slot = Some(builder);
        partial.slot_action = Some(SlotAction::Partial);
        partial.mask_before = before;
        partial.mask_after = after;
        partial.detail = field;
        steps.push(partial);
        let mut vacate = template_base(
            EventKind::SlotWrite,
            EventCondition::OnSuccess,
            EventOperand::Constant(u64::from(source) | (4u64 << 16)),
            EventOperand::Constant(0),
            EventOperand::Constant(0),
        );
        vacate.source_slot = Some(source);
        vacate.slot_action = Some(SlotAction::Vacate);
        steps.push(vacate);
    }
    let mut publish = template_base(
        EventKind::Cut,
        EventCondition::OnSuccess,
        EventOperand::Constant(4),
        EventOperand::CurrentStorage,
        EventOperand::AttemptedStorage,
    );
    publish.cut = Some(CutKind::LogicalStorage);
    steps.push(publish);
    let mut available = template_base(
        EventKind::SlotWrite,
        EventCondition::OnSuccess,
        EventOperand::Constant(u64::from(builder) | (3u64 << 16)),
        EventOperand::ValueBits {
            slot: builder,
            half: 0,
        },
        EventOperand::ValueBits {
            slot: builder,
            half: 1,
        },
    );
    available.destination_slot = Some(builder);
    available.slot_action = Some(SlotAction::Available);
    available.mask_before = 3;
    available.mask_after = 3;
    steps.push(available);
    let mut complete = template_base(
        EventKind::OpComplete,
        EventCondition::OnSuccess,
        EventOperand::WorkId,
        pack32(
            EventOperand::Constant(1),
            EventOperand::Constant(u64::from(builder)),
        ),
        pack32(
            EventOperand::ParentWorkId,
            EventOperand::Constant(u64::from(parent)),
        ),
    );
    complete.completion = Some(Completion {
        disposition: CompletionDisposition::Value,
        result_slot: Some(builder),
        target: CompletionTarget::ResumeParent {
            parent_operation: parent,
        },
    });
    steps.push(complete);
    if steps.len() != 16 {
        return Err(relation_error());
    }
    finish_template(&mut steps);
    plan.operations[shape.seed_record].facts = Some(OperationFacts {
        fuel_charge: 1,
        structural_depth: 1,
        continuation: Some(shape.seed_return),
        slots,
        template: steps,
        responsibility: Responsibility::Generated,
    });
    Ok(())
}

/// Recheck the independently validated nominal trap fragments assembled
/// below. This does not inspect the missing operation templates, all-path
/// liveness, complete replay, association, or any executable product; it
/// cannot construct a `ValidatedPlan` or authorize native execution.
pub(super) fn check_trap_nominal_fragments(plan: &NativePlanV1<'_>) -> Result<(), ExecutionError> {
    super::validate::trap_root_entry_shape(plan)?;
    super::validate::trap_assignment_pair_bindings(plan)?;
    super::validate::trap_nominal_leaves(plan)?;
    super::validate::trap_step_call_and_entry(plan)?;
    super::validate::trap_seed_literals_fa6(plan)?;
    super::validate::trap_seed_record_fa6(plan)?;
    super::validate::trap_seed_entry_and_return(plan)?;
    Ok(())
}

/// Assemble only the nominal trap fragments for which independent necessary
/// checks exist. The step return, root return, step binary, configured stops,
/// all-path liveness, replay, and the plan seal remain
/// separate unfinished obligations. On failure restore the initially empty
/// fact slots so a rejected partial proposal is not mistaken for success.
pub(super) fn populate_trap_nominal_fragments(
    plan: &mut NativePlanV1<'_>,
) -> Result<(), ExecutionError> {
    trap_structure(plan)?;
    if plan
        .operations
        .iter()
        .any(|operation| operation.facts.is_some())
    {
        return Err(relation_error());
    }
    let result = (|| {
        populate_trap_root_entry(plan)?;
        populate_trap_seed_call(plan)?;
        populate_trap_initial_let(plan)?;
        super::validate::trap_seed_call_and_let(plan)?;
        populate_trap_assignment(plan)?;
        populate_trap_nominal_leaves(plan)?;
        populate_trap_step_call_and_entry(plan)?;
        populate_trap_seed_literals_fa6(plan)?;
        populate_trap_seed_record(plan)?;
        populate_trap_seed_entry(plan)?;
        populate_trap_seed_return(plan)?;
        check_trap_nominal_fragments(plan)
    })();
    if result.is_err() {
        for operation in &mut plan.operations {
            operation.facts = None;
        }
    }
    result
}

/// A Return stops here while it waits for its direct operand. The fourth row
/// links to a suffix only on a lawful child return.
fn propose_return_suspension_prefix(
    plan: &NativePlanV1<'_>,
    operation: usize,
) -> Result<[TemplateStep; 4], ExecutionError> {
    let return_id = u32::try_from(operation).map_err(|_| relation_error())?;
    let child = operand_relationship(plan, operation, 0)?;
    let mut fuel = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(1),
        EventOperand::CurrentFuel,
        EventOperand::AttemptedFuel,
    );
    fuel.cut = Some(CutKind::Fuel);
    let reached = template_base(
        EventKind::OpReached,
        EventCondition::Always,
        EventOperand::WorkId,
        EventOperand::Pack32_16_16(
            Box::new(EventOperand::ParentWorkId),
            Box::new(EventOperand::Constant(u64::from(NO_OPERAND))),
            Box::new(EventOperand::Constant(0)),
        ),
        pack32(
            EventOperand::ContinuationOperation,
            EventOperand::ProducerOperation,
        ),
    );
    let mut growth = template_base(
        EventKind::Cut,
        EventCondition::OnGrowth,
        EventOperand::Constant(4),
        EventOperand::CurrentStorage,
        EventOperand::AttemptedStorage,
    );
    growth.cut = Some(CutKind::LogicalStorage);
    growth.growth_component = Some(0);
    let mut suspend = template_base(
        EventKind::OpSuspend,
        EventCondition::OnSuccess,
        EventOperand::WorkId,
        pack32(
            EventOperand::ChildWorkId,
            EventOperand::Constant(u64::from(child.operation)),
        ),
        pack32(
            EventOperand::Constant(u64::from(return_id)),
            EventOperand::Constant(1),
        ),
    );
    suspend.child = Some(child.operation as usize);
    suspend.suspension_reason = Some(SuspensionReason::Child);
    let mut prefix = [fuel, reached, growth, suspend];
    finish_template(&mut prefix);
    prefix[3].success_target = ExitTarget::Continue(4);
    prefix[3].failure_target = ExitTarget::Continue(4);
    Ok(prefix)
}

fn propose_trap_root_return_prefix(
    plan: &NativePlanV1<'_>,
    operation: usize,
) -> Result<[TemplateStep; 4], ExecutionError> {
    propose_return_suspension_prefix(plan, operation)
}

/// Suspend the nominal callee Return for its direct subtraction operand.
/// This proposal owns no slot and does not construct any child work rows.
fn propose_trap_step_return_prefix(
    plan: &NativePlanV1<'_>,
    operation: usize,
) -> Result<[TemplateStep; 4], ExecutionError> {
    let shape = trap_structure(plan)?;
    if operation != shape.step_return {
        return Err(relation_error());
    }
    propose_return_suspension_prefix(plan, operation)
}

/// Independently checked static suspension only. The open child exit requires
/// a separate suffix proof, including operand custody and Return delivery.
pub(super) struct ComputeRootReturnPrefix {
    operation: usize,
    operand: usize,
    producer: usize,
    steps: [TemplateStep; 4],
}

impl ComputeRootReturnPrefix {
    pub(super) fn operation(&self) -> usize {
        self.operation
    }

    pub(super) fn operand(&self) -> usize {
        self.operand
    }

    pub(super) fn producer(&self) -> usize {
        self.producer
    }

    pub(super) fn steps(&self) -> &[TemplateStep; 4] {
        &self.steps
    }
}

pub(super) fn propose_compute_root_return_prefix(
    plan: &NativePlanV1<'_>,
    retained: &super::super::contract::Contract<'_>,
) -> Result<ComputeRootReturnPrefix, ExecutionError> {
    let operation = super::compute_plan::structure(plan)
        .map_err(|_| relation_error())?
        .root_return;
    let child = operand_relationship(plan, operation, 0)?;
    let mut incoming = plan
        .relationships
        .iter()
        .filter(|row| row.operation as usize == operation);
    let edge = incoming.next().ok_or_else(relation_error)?;
    if incoming.next().is_some() {
        return Err(relation_error());
    }
    let prefix = ComputeRootReturnPrefix {
        operation,
        operand: child.operation as usize,
        producer: edge.producer_operation as usize,
        steps: propose_return_suspension_prefix(plan, operation)?,
    };
    super::validate::compute_root_return_prefix(
        plan,
        retained,
        prefix.operation(),
        prefix.operand(),
        prefix.producer(),
        prefix.steps(),
    )?;
    Ok(prefix)
}

/// Detached description of the fixed `trap` Binary's terminal path.
pub(super) struct TrapBinaryTerminal {
    pub(super) operation: usize,
    pub(super) range: crate::hir::RangeTypeId,
    pub(super) mathematical: i128,
    pub(super) slot: SlotSite,
    pub(super) rows: [TemplateStep; 15],
}

fn propose_trap_step_binary_terminal(
    plan: &NativePlanV1<'_>,
    shape: &TrapStructure,
    lhs: u16,
    rhs: u16,
    trap_slot: u16,
) -> Result<TrapBinaryTerminal, ExecutionError> {
    use crate::{
        ast::BinaryOp,
        hir::{ExprKind, ExprType},
    };

    let binary = &plan.operations[shape.step_binary];
    let expression = binary.expression.as_ref().ok_or_else(relation_error)?;
    let (
        ExprType::Range(range),
        ExprKind::Binary {
            op: BinaryOp::Subtract,
            right: source_right,
            ..
        },
    ) = (expression.ty, &expression.kind)
    else {
        return Err(relation_error());
    };
    let argument = plan.operations[shape.call_argument]
        .expression
        .as_ref()
        .ok_or_else(relation_error)?;
    let (ExprKind::FormedRangeLiteral(input), ExprKind::IntegerLiteral(subtrahend)) =
        (&argument.kind, &source_right.kind)
    else {
        return Err(relation_error());
    };
    let bounds = plan
        .executable
        .program
        .ranges()
        .get(range.0)
        .ok_or_else(relation_error)?;
    let mathematical = i128::from(*input)
        .checked_sub(i128::from(*subtrahend))
        .ok_or_else(relation_error)?;
    if argument.ty != expression.ty
        || bounds.id != range
        || (i128::from(bounds.min)..=i128::from(bounds.max)).contains(&mathematical)
    {
        return Err(relation_error());
    }

    let bid = u32::try_from(shape.step_binary).map_err(|_| relation_error())?;
    let sid = u32::try_from(shape.step_return).map_err(|_| relation_error())?;
    let cid = u32::try_from(shape.step_call).map_err(|_| relation_error())?;
    let nominal_type = u32::try_from(range.0).map_err(|_| relation_error())?;
    let step_child = operand_relationship(plan, shape.step_return, 0)?;
    let left_rel = operand_relationship(plan, shape.step_binary, 0)?;
    let right_rel = operand_relationship(plan, shape.step_binary, 1)?;
    let (left, right) = (left_rel.operation as usize, right_rel.operation as usize);
    let mut exits = Vec::new();
    exits.try_reserve_exact(1).map_err(|_| relation_error())?;
    exits.push(LifetimeExit {
        path: LifetimePath::RangeTrap,
        operation: shape.step_binary,
        kind: LifetimeExitKind::RetainedAtTerminal,
    });
    let slot = SlotSite {
        operation: shape.step_binary,
        role: SlotRole::TrapOperand,
        subject: bid,
        owner_function: binary.function,
        value_kind: SlotValueKind::WideSigned,
        nominal_type,
        activation: ActivationSource::Current,
        generation: GenerationRule::FirstForSemanticIdentity,
        color: trap_slot,
        exits,
    };
    let mut b = Vec::new();
    b.try_reserve_exact(15).map_err(|_| relation_error())?;
    let mut fuel = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(1),
        EventOperand::CurrentFuel,
        EventOperand::AttemptedFuel,
    );
    fuel.cut = Some(CutKind::Fuel);
    b.push(fuel);
    b.push(template_base(
        EventKind::OpReached,
        EventCondition::Always,
        EventOperand::WorkId,
        EventOperand::Pack32_16_16(
            Box::new(EventOperand::ParentWorkId),
            Box::new(EventOperand::Constant(u64::from(
                step_child.operand_ordinal,
            ))),
            Box::new(EventOperand::Constant(u64::from(
                step_child.parent_operand_arity,
            ))),
        ),
        pack32(
            EventOperand::ContinuationOperation,
            EventOperand::ProducerOperation,
        ),
    ));
    let mut depth = template_base(
        EventKind::Cut,
        EventCondition::Always,
        EventOperand::Constant(3),
        EventOperand::PriorExpressionDepth,
        EventOperand::ExpressionDepth,
    );
    depth.cut = Some(CutKind::ExpressionDepth);
    b.push(depth);
    for _ in 0..2 {
        let mut cut = template_base(
            EventKind::Cut,
            EventCondition::OnGrowth,
            EventOperand::Constant(4),
            EventOperand::CurrentStorage,
            EventOperand::AttemptedStorage,
        );
        cut.cut = Some(CutKind::LogicalStorage);
        cut.growth_component = Some(0);
        b.push(cut);
    }
    for (child, relation) in [(left, left_rel), (right, right_rel)] {
        let mut suspend = template_base(
            EventKind::OpSuspend,
            EventCondition::OnSuccess,
            EventOperand::WorkId,
            pack32(
                EventOperand::ChildWorkId,
                EventOperand::Constant(u64::from(relation.operation)),
            ),
            pack32(
                EventOperand::Constant(u64::from(bid)),
                EventOperand::Constant(1),
            ),
        );
        suspend.child = Some(child);
        suspend.suspension_reason = Some(SuspensionReason::Child);
        b.push(suspend);
    }
    let mut reserve = template_base(
        EventKind::SlotWrite,
        EventCondition::OnTrap,
        EventOperand::Constant(u64::from(trap_slot) | (1u64 << 16)),
        EventOperand::Pack32_16_16(
            Box::new(EventOperand::NextSlotGeneration(trap_slot)),
            Box::new(EventOperand::Constant(8)),
            Box::new(EventOperand::Constant(1)),
        ),
        pack32(
            EventOperand::Constant(u64::from(bid)),
            EventOperand::Constant(u64::from(nominal_type)),
        ),
    );
    reserve.destination_slot = Some(trap_slot);
    reserve.slot_action = Some(SlotAction::Reserve);
    b.push(reserve);
    let mut available = template_base(
        EventKind::SlotWrite,
        EventCondition::OnTrap,
        EventOperand::Constant(u64::from(trap_slot) | (3u64 << 16)),
        EventOperand::TrapLow,
        EventOperand::TrapHigh,
    );
    available.destination_slot = Some(trap_slot);
    available.slot_action = Some(SlotAction::Available);
    b.push(available);
    for color in [rhs, lhs] {
        let mut vacancy = template_base(
            EventKind::SlotWrite,
            EventCondition::OnTrap,
            EventOperand::Constant(u64::from(color) | (4u64 << 16)),
            EventOperand::Constant(0),
            EventOperand::Constant(0),
        );
        vacancy.source_slot = Some(color);
        vacancy.slot_action = Some(SlotAction::Vacate);
        b.push(vacancy);
    }
    let mut trap = template_base(
        EventKind::RangeTrap,
        EventCondition::OnTrap,
        EventOperand::Constant(u64::from(trap_slot)),
        EventOperand::TrapLow,
        EventOperand::TrapHigh,
    );
    trap.source_slot = Some(trap_slot);
    b.push(trap);
    let mut leave_step = template_base(
        EventKind::ActivationLeave,
        EventCondition::OnTrap,
        EventOperand::ActivationId,
        pack32(
            EventOperand::Constant(u64::from(bid)),
            EventOperand::Constant(u64::from(sid)),
        ),
        pack32(
            EventOperand::Constant(u64::from(NO_OPERATION)),
            EventOperand::Constant(2),
        ),
    );
    leave_step.activation = EventOperand::ParentActivationId;
    b.push(leave_step);
    let mut leave_root = template_base(
        EventKind::ActivationLeave,
        EventCondition::OnTrap,
        EventOperand::ParentActivationId,
        pack32(
            EventOperand::Constant(u64::from(bid)),
            EventOperand::Constant(u64::from(cid)),
        ),
        pack32(
            EventOperand::Constant(u64::from(NO_OPERATION)),
            EventOperand::Constant(2),
        ),
    );
    leave_root.activation = EventOperand::Constant(0);
    b.push(leave_root);
    b.push(template_base(
        EventKind::Terminal,
        EventCondition::OnTrap,
        EventOperand::Constant(3),
        EventOperand::CurrentFuel,
        EventOperand::StorageHighWater,
    ));
    let mut rows: [TemplateStep; 15] = b.try_into().map_err(|_| relation_error())?;
    finish_template(&mut rows);
    rows[14].success_target = ExitTarget::TrapUnwind;
    rows[14].failure_target = ExitTarget::TrapUnwind;
    Ok(TrapBinaryTerminal {
        operation: shape.step_binary,
        range,
        mathematical,
        slot,
        rows,
    })
}

/// Source-bound structural proposal for the three remaining trap operations.
/// This owns proposed facts separately from `NativePlanV1`: it cannot populate
/// a plan or create an emission grant. Its coloring input has passed only the
/// *necessary* structural checks below, not the outstanding all-path proof.
pub(super) struct TrapTailProposal {
    pub(super) root_return: (usize, OperationFacts),
    pub(super) step_return: (usize, OperationFacts),
    pub(super) binary: (usize, OperationFacts),
}

/// Derive the structural success and range-trap alternatives directly from
/// the original MIR, the independently checked nominal geometry, and a
/// separately supplied, necessary-only graph/color proposal. No observed
/// event, peer output, or fixed trapping value supplies an event. The caller
/// must not install these facts until the complete graph, first-failure
/// suffixes, existing 15 operations, and dynamic replay are independently
/// checked together; in particular the present nominal 26-edge colors are
/// not accepted by this structural-color guard.
pub(super) fn propose_trap_tail(
    plan: &NativePlanV1<'_>,
    sites: &[super::liveness::Site],
    edges: &[(u16, u16)],
    colors: &[u16],
) -> Result<TrapTailProposal, ExecutionError> {
    use super::liveness::SiteRole;
    use crate::{
        ast::BinaryOp,
        hir::{ExprKind, ExprType, RangeTypeId},
    };
    super::validate::structural(plan)?;
    super::validate::relationships(plan)?;
    super::validate::edges(plan)?;
    let shape = trap_structure(plan)?;
    let root_prefix = propose_trap_root_return_prefix(plan, shape.root_return)?;
    let original = super::admit::admit(plan.fixture, plan.root)?;
    super::validate::trap_root_return_prefix(plan, &original, shape.root_return, &root_prefix)?;
    let step_prefix = propose_trap_step_return_prefix(plan, shape.step_return)?;
    super::validate::trap_step_return_prefix(plan, &original, shape.step_return, &step_prefix)?;
    super::liveness::validate_trap_structural_colors(plan, sites, edges, colors)
        .map_err(|_| relation_error())?;
    let binary = plan
        .operations
        .get(shape.step_binary)
        .ok_or_else(relation_error)?;
    let [left, right] = binary.children.as_slice() else {
        return Err(relation_error());
    };
    let (left, right) = (*left, *right);
    if !matches!(binary.expression.as_ref(), Some(expr) if expr.ty == ExprType::Range(RangeTypeId(0))
        && matches!(&expr.kind, ExprKind::Binary { op: BinaryOp::Subtract, .. }))
        || plan
            .operations
            .get(shape.step_return)
            .map(|op| op.children.as_slice())
            != Some(&[shape.step_binary][..])
        || plan
            .operations
            .get(shape.root_return)
            .map(|op| op.children.as_slice())
            != Some(&[shape.step_call][..])
    {
        return Err(relation_error());
    }
    let root_in = contained_relationship(
        plan,
        shape.root_entry,
        shape.assignment,
        shape.root_return,
        None,
    )?;
    let root_child = operand_relationship(plan, shape.root_return, 0)?;
    let step_in = contained_relationship(
        plan,
        shape.step_entry,
        shape.step_entry,
        shape.step_return,
        None,
    )?;
    let step_child = operand_relationship(plan, shape.step_return, 0)?;
    let left_rel = operand_relationship(plan, shape.step_binary, 0)?;
    let right_rel = operand_relationship(plan, shape.step_binary, 1)?;
    if root_child.operation as usize != shape.step_call
        || step_child.operation as usize != shape.step_binary
        || left_rel.operation as usize != left
        || right_rel.operation as usize != right
        || [
            root_in, root_child, step_in, step_child, left_rel, right_rel,
        ]
        .iter()
        .any(|row| !relationship_matches(plan, *row))
    {
        return Err(relation_error());
    }
    let pick = |operation: usize, role: SiteRole, within: u16| -> Result<u16, ExecutionError> {
        let mut found = sites.iter().zip(colors).filter(|(site, _)| {
            site.key.operation as usize == operation
                && site.key.within_operation == within
                && site.role == role
        });
        let value = *found
            .next()
            .map(|(_, color)| color)
            .ok_or_else(relation_error)?;
        if found.next().is_some() || value >= 16 {
            return Err(relation_error());
        }
        Ok(value)
    };
    let local = pick(shape.initial_let, SiteRole::Local, 0)?;
    let call_result = pick(shape.step_call, SiteRole::CallResult, 0)?;
    let parameter = pick(shape.step_entry, SiteRole::Parameter, 0)?;
    let lhs = pick(left, SiteRole::Expression, 0)?;
    let rhs = pick(right, SiteRole::Expression, 0)?;
    let result = pick(shape.step_binary, SiteRole::Expression, 0)?;
    let trap_slot = pick(shape.step_binary, SiteRole::TrapOperand, 1)?;
    let delivery = pick(shape.root_return, SiteRole::ReturnDelivery, 0)?;
    if lhs == rhs
        || trap_slot == lhs
        || trap_slot == rhs
        || result == call_result
        || parameter == call_result
        || delivery == call_result
        || delivery == local
    {
        return Err(relation_error());
    }
    let rid = u32::try_from(shape.root_return).map_err(|_| relation_error())?;
    let sid = u32::try_from(shape.step_return).map_err(|_| relation_error())?;
    let bid = u32::try_from(shape.step_binary).map_err(|_| relation_error())?;
    let cid = u32::try_from(shape.step_call).map_err(|_| relation_error())?;
    let mut result_exits = Vec::new();
    result_exits
        .try_reserve_exact(1)
        .map_err(|_| relation_error())?;
    result_exits.push(LifetimeExit {
        path: LifetimePath::Normal,
        operation: shape.step_return,
        kind: LifetimeExitKind::Vacant,
    });
    let mut binary_slots = Vec::new();
    binary_slots
        .try_reserve_exact(2)
        .map_err(|_| relation_error())?;
    binary_slots.push(SlotSite {
        operation: shape.step_binary,
        role: SlotRole::Expression,
        subject: bid,
        owner_function: binary.function,
        value_kind: SlotValueKind::Range,
        nominal_type: 0,
        activation: ActivationSource::Current,
        generation: GenerationRule::FirstForSemanticIdentity,
        color: result,
        exits: result_exits,
    });
    let terminal = propose_trap_step_binary_terminal(plan, &shape, lhs, rhs, trap_slot)?;
    super::validate::trap_step_binary_terminal(plan, &original, &terminal, sites, edges, colors)?;
    binary_slots.push(terminal.slot);
    let mut b = Vec::new();
    b.try_reserve_exact(21).map_err(|_| relation_error())?;
    b.extend(terminal.rows);
    let trap_terminal = b.len() - 1;
    for color in [rhs, lhs] {
        let mut vacancy = template_base(
            EventKind::SlotWrite,
            EventCondition::OnSuccess,
            EventOperand::Constant(u64::from(color) | (4u64 << 16)),
            EventOperand::Constant(0),
            EventOperand::Constant(0),
        );
        vacancy.source_slot = Some(color);
        vacancy.slot_action = Some(SlotAction::Vacate);
        b.push(vacancy);
    }
    let mut result_cut = template_base(
        EventKind::Cut,
        EventCondition::OnSuccess,
        EventOperand::Constant(4),
        EventOperand::CurrentStorage,
        EventOperand::AttemptedStorage,
    );
    result_cut.cut = Some(CutKind::LogicalStorage);
    b.push(result_cut);
    let mut result_reserve = template_base(
        EventKind::SlotWrite,
        EventCondition::OnSuccess,
        EventOperand::Constant(u64::from(result) | (1u64 << 16)),
        EventOperand::Pack32_16_16(
            Box::new(EventOperand::NextSlotGeneration(result)),
            Box::new(EventOperand::Constant(3)),
            Box::new(EventOperand::Constant(1)),
        ),
        pack32(
            EventOperand::Constant(u64::from(bid)),
            EventOperand::Constant(0),
        ),
    );
    result_reserve.destination_slot = Some(result);
    result_reserve.slot_action = Some(SlotAction::Reserve);
    b.push(result_reserve);
    let mut result_available = template_base(
        EventKind::SlotWrite,
        EventCondition::OnSuccess,
        EventOperand::Constant(u64::from(result) | (3u64 << 16)),
        EventOperand::ComputedLow,
        EventOperand::Constant(0),
    );
    result_available.destination_slot = Some(result);
    result_available.slot_action = Some(SlotAction::Available);
    b.push(result_available);
    let mut binary_complete = template_base(
        EventKind::OpComplete,
        EventCondition::OnSuccess,
        EventOperand::WorkId,
        pack32(
            EventOperand::Constant(1),
            EventOperand::Constant(u64::from(result)),
        ),
        pack32(
            EventOperand::ParentWorkId,
            EventOperand::Constant(u64::from(sid)),
        ),
    );
    binary_complete.completion = Some(Completion {
        disposition: CompletionDisposition::Value,
        result_slot: Some(result),
        target: CompletionTarget::ResumeParent {
            parent_operation: sid,
        },
    });
    b.push(binary_complete);
    if b.len() != 21 {
        return Err(relation_error());
    }
    finish_template(&mut b);
    b[trap_terminal].success_target = ExitTarget::TrapUnwind;
    b[trap_terminal].failure_target = ExitTarget::TrapUnwind;
    let binary_facts = OperationFacts {
        fuel_charge: 1,
        structural_depth: 1,
        continuation: Some(shape.step_return),
        slots: binary_slots,
        template: b,
        responsibility: Responsibility::Generated,
    };

    let mut s = Vec::new();
    s.try_reserve_exact(11).map_err(|_| relation_error())?;
    s.extend(step_prefix);
    let mut cut = template_base(
        EventKind::Cut,
        EventCondition::OnSuccess,
        EventOperand::Constant(4),
        EventOperand::CurrentStorage,
        EventOperand::AttemptedStorage,
    );
    cut.cut = Some(CutKind::LogicalStorage);
    s.push(cut);
    let mut reserve = template_base(
        EventKind::SlotWrite,
        EventCondition::OnSuccess,
        EventOperand::Constant(u64::from(call_result) | (1u64 << 16)),
        EventOperand::Pack32_16_16(
            Box::new(EventOperand::NextSlotGeneration(call_result)),
            Box::new(EventOperand::Constant(6)),
            Box::new(EventOperand::Constant(1)),
        ),
        pack32(
            EventOperand::Constant(u64::from(cid)),
            EventOperand::Constant(0),
        ),
    );
    reserve.destination_slot = Some(call_result);
    reserve.slot_action = Some(SlotAction::Reserve);
    reserve.activation = EventOperand::ParentActivationId;
    s.push(reserve);
    let mut transfer = template_base(
        EventKind::SlotTransfer,
        EventCondition::OnCopy,
        EventOperand::Constant(u64::from(result) | (u64::from(call_result) << 16)),
        pack32(
            EventOperand::SlotGeneration(result),
            EventOperand::SlotGeneration(call_result),
        ),
        pack32(EventOperand::ParentActivationId, EventOperand::Constant(1)),
    );
    transfer.source_slot = Some(result);
    transfer.destination_slot = Some(call_result);
    transfer.transfer = Some(Transfer::Copy);
    s.push(transfer);
    for color in [result, parameter] {
        let mut vacancy = template_base(
            EventKind::SlotWrite,
            EventCondition::OnSuccess,
            EventOperand::Constant(u64::from(color) | (4u64 << 16)),
            EventOperand::Constant(0),
            EventOperand::Constant(0),
        );
        vacancy.source_slot = Some(color);
        vacancy.slot_action = Some(SlotAction::Vacate);
        s.push(vacancy);
    }
    let mut leave = template_base(
        EventKind::ActivationLeave,
        EventCondition::OnSuccess,
        EventOperand::ActivationId,
        pack32(
            EventOperand::Constant(u64::from(sid)),
            EventOperand::Constant(u64::from(cid)),
        ),
        pack32(
            EventOperand::Constant(u64::from(call_result)),
            EventOperand::Constant(1),
        ),
    );
    leave.activation = EventOperand::ParentActivationId;
    s.push(leave);
    let mut complete = template_base(
        EventKind::OpComplete,
        EventCondition::OnSuccess,
        EventOperand::WorkId,
        pack32(
            EventOperand::Constant(1),
            EventOperand::Constant(u64::from(call_result)),
        ),
        pack32(
            EventOperand::ParentWorkId,
            EventOperand::Constant(u64::from(step_in.parent_operation)),
        ),
    );
    complete.completion = Some(Completion {
        disposition: CompletionDisposition::Value,
        result_slot: Some(call_result),
        target: CompletionTarget::ResumeParent {
            parent_operation: step_in.parent_operation,
        },
    });
    s.push(complete);
    if s.len() != 11 {
        return Err(relation_error());
    }
    finish_template(&mut s);
    let step_facts = OperationFacts {
        fuel_charge: 1,
        structural_depth: 0,
        continuation: Some(shape.step_entry),
        slots: Vec::new(),
        template: s,
        responsibility: Responsibility::Generated,
    };

    let mut delivery_exits = Vec::new();
    delivery_exits
        .try_reserve_exact(1)
        .map_err(|_| relation_error())?;
    delivery_exits.push(LifetimeExit {
        path: LifetimePath::Normal,
        operation: shape.root_return,
        kind: LifetimeExitKind::RetainedAtTerminal,
    });
    let mut delivery_slots = Vec::new();
    delivery_slots
        .try_reserve_exact(1)
        .map_err(|_| relation_error())?;
    delivery_slots.push(SlotSite {
        operation: shape.root_return,
        role: SlotRole::ReturnDelivery,
        subject: rid,
        owner_function: plan.root,
        value_kind: SlotValueKind::Range,
        nominal_type: 0,
        activation: ActivationSource::Current,
        generation: GenerationRule::FirstForSemanticIdentity,
        color: delivery,
        exits: delivery_exits,
    });
    let mut r = Vec::new();
    r.try_reserve_exact(13).map_err(|_| relation_error())?;
    r.extend(root_prefix);
    let mut cut = template_base(
        EventKind::Cut,
        EventCondition::OnSuccess,
        EventOperand::Constant(4),
        EventOperand::CurrentStorage,
        EventOperand::AttemptedStorage,
    );
    cut.cut = Some(CutKind::LogicalStorage);
    r.push(cut);
    let mut reserve = template_base(
        EventKind::SlotWrite,
        EventCondition::OnSuccess,
        EventOperand::Constant(u64::from(delivery) | (1u64 << 16)),
        EventOperand::Pack32_16_16(
            Box::new(EventOperand::NextSlotGeneration(delivery)),
            Box::new(EventOperand::Constant(7)),
            Box::new(EventOperand::Constant(1)),
        ),
        pack32(
            EventOperand::Constant(u64::from(rid)),
            EventOperand::Constant(0),
        ),
    );
    reserve.destination_slot = Some(delivery);
    reserve.slot_action = Some(SlotAction::Reserve);
    r.push(reserve);
    let mut transfer = template_base(
        EventKind::SlotTransfer,
        EventCondition::OnCopy,
        EventOperand::Constant(u64::from(call_result) | (u64::from(delivery) << 16)),
        pack32(
            EventOperand::SlotGeneration(call_result),
            EventOperand::SlotGeneration(delivery),
        ),
        pack32(EventOperand::ActivationId, EventOperand::Constant(1)),
    );
    transfer.source_slot = Some(call_result);
    transfer.destination_slot = Some(delivery);
    transfer.transfer = Some(Transfer::Copy);
    r.push(transfer);
    for (color, condition) in [
        (call_result, EventCondition::OnCopy),
        (local, EventCondition::OnSuccess),
    ] {
        let mut vacancy = template_base(
            EventKind::SlotWrite,
            condition,
            EventOperand::Constant(u64::from(color) | (4u64 << 16)),
            EventOperand::Constant(0),
            EventOperand::Constant(0),
        );
        vacancy.source_slot = Some(color);
        vacancy.slot_action = Some(SlotAction::Vacate);
        r.push(vacancy);
    }
    let mut leave = template_base(
        EventKind::ActivationLeave,
        EventCondition::OnSuccess,
        EventOperand::ActivationId,
        pack32(
            EventOperand::Constant(u64::from(rid)),
            EventOperand::Constant(u64::from(NO_OPERATION)),
        ),
        pack32(
            EventOperand::Constant(u64::from(delivery)),
            EventOperand::Constant(1),
        ),
    );
    leave.activation = EventOperand::Constant(0);
    r.push(leave);
    r.push(template_base(
        EventKind::ReturnDeliver,
        EventCondition::OnSuccess,
        EventOperand::Constant(u64::from(delivery)),
        EventOperand::ValueBits {
            slot: delivery,
            half: 0,
        },
        EventOperand::Constant(0),
    ));
    let mut complete = template_base(
        EventKind::OpComplete,
        EventCondition::OnSuccess,
        EventOperand::WorkId,
        pack32(
            EventOperand::Constant(1),
            EventOperand::Constant(u64::from(delivery)),
        ),
        pack32(
            EventOperand::ParentWorkId,
            EventOperand::Constant(u64::from(root_in.parent_operation)),
        ),
    );
    complete.completion = Some(Completion {
        disposition: CompletionDisposition::Value,
        result_slot: Some(delivery),
        target: CompletionTarget::ResumeParent {
            parent_operation: root_in.parent_operation,
        },
    });
    r.push(complete);
    r.push(template_base(
        EventKind::Terminal,
        EventCondition::OnSuccess,
        EventOperand::Constant(2),
        EventOperand::CurrentFuel,
        EventOperand::StorageHighWater,
    ));
    if r.len() != 13 {
        return Err(relation_error());
    }
    finish_template(&mut r);
    let root_facts = OperationFacts {
        fuel_charge: 1,
        structural_depth: 0,
        continuation: Some(shape.root_entry),
        slots: delivery_slots,
        template: r,
        responsibility: Responsibility::Generated,
    };
    Ok(TrapTailProposal {
        root_return: (shape.root_return, root_facts),
        step_return: (shape.step_return, step_facts),
        binary: (shape.step_binary, binary_facts),
    })
}

pub(super) fn trap_structure(plan: &NativePlanV1<'_>) -> Result<TrapStructure, ExecutionError> {
    use crate::{ast::BinaryOp, hir::ExprKind};
    super::validate::structural(plan)?;
    if plan.root != FunctionId(3)
        || plan.functions.len() != 3
        || plan.operations.len() != 18
        || ![0, 1, 3].iter().all(|&id| {
            plan.functions
                .iter()
                .filter(|f| f.id == FunctionId(id))
                .count()
                == 1
        })
    {
        return Err(relation_error());
    }
    let unique = |function: FunctionId,
                  block: BasicBlockId,
                  statement: usize,
                  role: PlanRole|
     -> Result<usize, ExecutionError> {
        let mut found = plan.operations.iter().enumerate().filter(|(_, op)| {
            op.function == function
                && op.block == block
                && op.statement == statement
                && op.role == role
        });
        let first = found
            .next()
            .map(|(index, _)| index)
            .ok_or_else(relation_error)?;
        if found.next().is_some() {
            return Err(relation_error());
        }
        Ok(first)
    };
    let one_block =
        |function: FunctionId| -> Result<(BasicBlockId, &crate::mir::BasicBlock), ExecutionError> {
            let function = plan
                .executable
                .function(function)
                .map_err(|_| relation_error())?;
            let mut blocks = function.blocks();
            let first = blocks.next().ok_or_else(relation_error)?;
            if blocks.next().is_some() {
                return Err(relation_error());
            }
            Ok(first)
        };
    let (root_block, root) = one_block(FunctionId(3))?;
    let [Statement::Let {
        local, initializer, ..
    }, Statement::CopyFieldAssign { owner, value, .. }] = root.statements()
    else {
        return Err(relation_error());
    };
    if local != owner
        || !matches!(&initializer.kind, ExprKind::Call { function, arguments }
        if *function == FunctionId(0) && arguments.is_empty())
        || !matches!(&value.kind, ExprKind::FormedRangeLiteral(11))
    {
        return Err(relation_error());
    }
    let Terminator::Return { value: returned } = root.terminator() else {
        return Err(relation_error());
    };
    if !matches!(&returned.kind, ExprKind::Call { function, arguments } if *function == FunctionId(1) &&
        arguments.len() == 1 && matches!(&arguments[0].kind, ExprKind::FormedRangeLiteral(999)))
    {
        return Err(relation_error());
    }
    let initial_let = unique(FunctionId(3), root_block, 0, PlanRole::Statement)?;
    let assignment = unique(FunctionId(3), root_block, 1, PlanRole::Statement)?;
    let root_return = unique(FunctionId(3), root_block, 2, PlanRole::Terminator)?;
    let child =
        |parent: usize, expected: &crate::hir::TypedExpr| -> Result<usize, ExecutionError> {
            let node = plan.operations.get(parent).ok_or_else(relation_error)?;
            let [index] = node.children.as_slice() else {
                return Err(relation_error());
            };
            if plan
                .operations
                .get(*index)
                .and_then(|op| op.expression.as_ref())
                != Some(expected)
            {
                return Err(relation_error());
            }
            Ok(*index)
        };
    let seed_call = child(initial_let, initializer)?;
    let assigned_value = child(assignment, value)?;
    let step_call = child(root_return, returned)?;
    let ExprKind::Call { arguments, .. } = &returned.kind else {
        return Err(relation_error());
    };
    let call_argument = child(step_call, &arguments[0])?;
    let (seed_block, seed) = one_block(FunctionId(0))?;
    let Terminator::Return { value: seed_value } = seed.terminator() else {
        return Err(relation_error());
    };
    if !seed.statements().is_empty()
        || !matches!(&seed_value.kind, ExprKind::RecordConstruct { fields, .. }
        if fields.len() == 2 && matches!(&fields[0].value.kind, ExprKind::FormedRangeLiteral(64)) &&
        matches!(&fields[1].value.kind, ExprKind::FormedRangeLiteral(10)))
    {
        return Err(relation_error());
    }
    let seed_return = unique(FunctionId(0), seed_block, 0, PlanRole::Terminator)?;
    let seed_record = child(seed_return, seed_value)?;
    let (step_block, step) = one_block(FunctionId(1))?;
    let Terminator::Return { value: step_value } = step.terminator() else {
        return Err(relation_error());
    };
    if !step.statements().is_empty()
        || !matches!(&step_value.kind, ExprKind::Binary { op: BinaryOp::Subtract, left, right }
        if matches!(&left.kind, ExprKind::Parameter(id) if id.0 == 0) && matches!(&right.kind, ExprKind::IntegerLiteral(-3)))
    {
        return Err(relation_error());
    }
    let step_return = unique(FunctionId(1), step_block, 0, PlanRole::Terminator)?;
    let step_binary = child(step_return, step_value)?;
    Ok(TrapStructure {
        root_entry: entry_operation(plan, FunctionId(3))?,
        seed_entry: entry_operation(plan, FunctionId(0))?,
        step_entry: entry_operation(plan, FunctionId(1))?,
        initial_let,
        seed_call,
        assignment,
        assigned_value,
        root_return,
        step_call,
        call_argument,
        seed_return,
        seed_record,
        step_return,
        step_binary,
    })
}

#[cfg(test)]
mod descriptor_tests {
    use super::super::{admit, fixture::Fixture};
    use super::*;

    #[test]
    fn fa8_symbolic_prefix_is_source_bound_and_does_not_construct_suffix() {
        use super::super::validate;
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("compute").unwrap();
        let retained = admit::admit(&fixture, root).unwrap();
        let plan = lower(&fixture, &retained).unwrap();
        let first = propose_fa8_let_prefix(&plan, Fa8OccurrenceCase::First).unwrap();
        let reused = propose_fa8_let_prefix(&plan, Fa8OccurrenceCase::Reused).unwrap();
        assert!(
            validate::fa8_let_prefix(&plan, &retained, root, Fa8OccurrenceCase::First, &first)
                .is_ok()
        );
        assert!(validate::fa8_let_prefix(
            &plan,
            &retained,
            root,
            Fa8OccurrenceCase::Reused,
            &reused
        )
        .is_ok());
        assert!(plan
            .operations
            .iter()
            .all(|operation| operation.facts.is_none()));
        assert!(first.steps[4].is_none());
        assert_eq!(
            reused.steps[4],
            Some(Fa8PrefixStep::PriorNextVacancyAfterSuccessfulLookup)
        );
        assert!(validate::fa8_let_prefix(
            &plan,
            &retained,
            root,
            Fa8OccurrenceCase::First,
            &reused
        )
        .is_err());
        assert!(validate::fa8_let_prefix(
            &plan,
            &retained,
            root,
            Fa8OccurrenceCase::Reused,
            &first
        )
        .is_err());
        for mutation in 0..8 {
            let mut changed = reused;
            match mutation {
                0 => changed.steps.swap(3, 4), // vacancy before lookup
                1 => changed.steps[4] = None,  // missing prior vacancy
                2 => changed.steps[2] = Some(Fa8PrefixStep::PriorNextVacancyAfterSuccessfulLookup), // duplicate
                3 => changed.prior = Fa8PriorGeneration::Absent,
                4 => changed.operation = changed.initializer,
                5 => changed.initializer = changed.operation,
                6 => changed.local = crate::hir::LocalId(0),
                _ => changed.root = FunctionId(3),
            }
            assert!(validate::fa8_let_prefix(
                &plan,
                &retained,
                root,
                Fa8OccurrenceCase::Reused,
                &changed
            )
            .is_err());
            assert!(validate::fa8_let_prefix(
                &plan,
                &retained,
                root,
                Fa8OccurrenceCase::Reused,
                &reused
            )
            .is_ok());
        }
        let other = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let other_approval = admit::admit(&other, root).unwrap();
        assert!(validate::fa8_let_prefix(
            &plan,
            &other_approval,
            root,
            Fa8OccurrenceCase::Reused,
            &reused
        )
        .is_err());
        assert!(plan
            .operations
            .iter()
            .all(|operation| operation.facts.is_none()));
    }

    #[test]
    fn retained_wide_candidate_rejects_crossed_approval_root_and_structure() {
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("wide_trap").unwrap();
        let retained = admit::admit(&fixture, root).unwrap();
        let mut plan = lower(&fixture, &retained).unwrap();
        populate_wide_proposal(&mut plan).unwrap();
        attach_wide_metadata_proposal(&mut plan, Backend::DirectLlvm).unwrap();
        let baseline =
            inspect_wide_retained_candidate(&plan, &retained, root, Backend::DirectLlvm).unwrap();
        assert_eq!(
            baseline,
            check_wide_necessary_candidate(&plan, Backend::DirectLlvm).unwrap()
        );
        assert!(
            inspect_wide_retained_candidate(&plan, &retained, root, Backend::RestrictedC).is_err()
        );
        let other_root = fixture.executable().entry("short").unwrap();
        let other_contract = admit::admit(&fixture, other_root).unwrap();
        assert!(
            inspect_wide_retained_candidate(&plan, &retained, other_root, Backend::DirectLlvm)
                .is_err()
        );
        assert!(
            inspect_wide_retained_candidate(&plan, &other_contract, root, Backend::DirectLlvm)
                .is_err()
        );
        // Byte-identical source from another checked executable does not carry
        // the original retained approval capability for this candidate.
        let other_fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let other_approval = admit::admit(&other_fixture, root).unwrap();
        assert!(
            inspect_wide_retained_candidate(&plan, &other_approval, root, Backend::DirectLlvm)
                .is_err()
        );
        let original_role = plan.operations[0].role;
        plan.operations[0].role = PlanRole::Statement;
        assert!(
            inspect_wide_retained_candidate(&plan, &retained, root, Backend::DirectLlvm).is_err()
        );
        plan.operations[0].role = original_role;
        assert_eq!(
            inspect_wide_retained_candidate(&plan, &retained, root, Backend::DirectLlvm).unwrap(),
            baseline
        );
    }

    #[test]
    fn retained_wide_candidate_rejects_named_relationship_edge_fuel_and_depth_mutations() {
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("wide_trap").unwrap();
        let retained = admit::admit(&fixture, root).unwrap();
        let mut plan = lower(&fixture, &retained).unwrap();
        populate_wide_proposal(&mut plan).unwrap();
        attach_wide_metadata_proposal(&mut plan, Backend::DirectLlvm).unwrap();
        let baseline =
            inspect_wide_retained_candidate(&plan, &retained, root, Backend::DirectLlvm).unwrap();
        let selected = Backend::DirectLlvm;

        // Change a relation only; original MIR/approval remains unchanged.
        let original_relation = plan.relationships[0];
        plan.relationships[0].operand_ordinal ^= 1;
        assert!(super::super::validate::structural_approval(&plan, &retained, root).is_ok());
        assert!(super::super::validate::relationships(&plan).is_err());
        assert!(inspect_wide_retained_candidate(&plan, &retained, root, selected).is_err());
        plan.relationships[0] = original_relation;
        assert_eq!(
            inspect_wide_retained_candidate(&plan, &retained, root, selected).unwrap(),
            baseline
        );

        // The approved wide closure has no CFG edges; a fabricated Goto
        // cannot be hidden by a structurally intact source or relation table.
        let function = plan.functions[0].id;
        let block = plan.functions[0].entry;
        plan.edges.push(PlanEdge {
            id: 0,
            function,
            source: block,
            target: block,
            kind: EdgeKind::Goto,
        });
        assert!(super::super::validate::structural_approval(&plan, &retained, root).is_ok());
        assert!(super::super::validate::relationships(&plan).is_ok());
        assert!(super::super::validate::edges(&plan).is_err());
        assert!(inspect_wide_retained_candidate(&plan, &retained, root, selected).is_err());
        plan.edges.pop();
        assert_eq!(
            inspect_wide_retained_candidate(&plan, &retained, root, selected).unwrap(),
            baseline
        );

        let entry = plan
            .operations
            .iter()
            .position(|operation| operation.role == PlanRole::Entry)
            .unwrap();
        let original_charge = plan.operations[entry].facts.as_ref().unwrap().fuel_charge;
        plan.operations[entry].facts.as_mut().unwrap().fuel_charge = 2;
        assert!(super::super::validate::relationships(&plan).is_ok());
        assert!(super::super::validate::edges(&plan).is_ok());
        assert!(super::super::validate::fuel_charge_bindings(&plan).is_err());
        assert!(inspect_wide_retained_candidate(&plan, &retained, root, selected).is_err());
        plan.operations[entry].facts.as_mut().unwrap().fuel_charge = original_charge;
        assert_eq!(
            inspect_wide_retained_candidate(&plan, &retained, root, selected).unwrap(),
            baseline
        );

        let original_operand = plan.operations[entry].facts.as_ref().unwrap().template[2]
            .payload0
            .clone();
        plan.operations[entry].facts.as_mut().unwrap().template[2].payload0 =
            EventOperand::CurrentFuel;
        assert!(super::super::validate::fuel_charge_bindings(&plan).is_ok());
        assert!(super::super::validate::depth_update_sites(&plan).is_err());
        assert!(inspect_wide_retained_candidate(&plan, &retained, root, selected).is_err());
        plan.operations[entry].facts.as_mut().unwrap().template[2].payload0 = original_operand;
        assert_eq!(
            inspect_wide_retained_candidate(&plan, &retained, root, selected).unwrap(),
            baseline
        );

        // Alter only the proposed retained-capacity maximum after the source,
        // relation, edge, fuel and depth checks remain independently valid.
        let original_maxima = plan.maxima.unwrap();
        let mut wrong_maxima = original_maxima;
        wrong_maxima.values += 1;
        plan.maxima = Some(wrong_maxima);
        assert!(super::super::validate::depth_update_sites(&plan).is_ok());
        assert!(
            super::super::geometry::check_wide_nominal_capacity_maxima(&plan, &retained, root)
                .is_err()
        );
        assert!(inspect_wide_retained_candidate(&plan, &retained, root, selected).is_err());
        plan.maxima = Some(original_maxima);
        assert_eq!(
            inspect_wide_retained_candidate(&plan, &retained, root, selected).unwrap(),
            baseline
        );

        // Corrupt only the stored nominal table; the separate source-derived
        // capacity check must pass before the exact-table guard rejects it.
        let original_cut = plan.geometry[0].clone();
        plan.geometry[0].occurrence += 1;
        assert!(
            super::super::geometry::check_wide_nominal_capacity_maxima(&plan, &retained, root)
                .is_ok()
        );
        assert!(
            super::super::geometry::check_wide_nominal_candidate_geometry(&plan, &retained, root)
                .is_err()
        );
        assert!(inspect_wide_retained_candidate(&plan, &retained, root, selected).is_err());
        plan.geometry[0] = original_cut;
        assert_eq!(
            inspect_wide_retained_candidate(&plan, &retained, root, selected).unwrap(),
            baseline
        );
    }

    #[test]
    fn evidence_integration_compute_return_rejects_wrong_producer_and_custody() {
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("compute").unwrap();
        let retained = admit::admit(&fixture, root).unwrap();
        let plan = lower(&fixture, &retained).unwrap();
        let prefix = propose_compute_root_return_prefix(&plan, &retained).unwrap();
        assert_eq!(
            (prefix.producer(), prefix.operation(), prefix.operand()),
            (4, 15, 16)
        );
        let check = |producer, steps: &[TemplateStep]| {
            super::super::validate::compute_root_return_prefix(
                &plan,
                &retained,
                prefix.operation(),
                prefix.operand(),
                producer,
                steps,
            )
        };
        check(prefix.producer(), prefix.steps()).unwrap();
        let other_branch = super::super::compute_plan::structure(&plan)
            .unwrap()
            .branches
            .into_iter()
            .find(|&branch| branch != prefix.producer())
            .unwrap();
        let expected = ExecutionError::integrity("N1 compute root Return suspension prefix");
        assert_eq!(check(other_branch, prefix.steps()).unwrap_err(), expected);

        let mut wrong_work = prefix.steps().clone();
        wrong_work[3].payload0 = pack32(
            EventOperand::WorkId,
            EventOperand::Constant(prefix.operand() as u64),
        );
        assert_eq!(check(prefix.producer(), &wrong_work).unwrap_err(), expected);
        assert_eq!(prefix.steps()[3].success_target, ExitTarget::Continue(4));
        assert!(plan.operations[prefix.operation()].facts.is_none());
    }

    #[test]
    fn ev2_trap_root_return_prefix_checks_suspension_before_coloring() {
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("trap").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let mut plan = lower(&fixture, &contract).unwrap();
        let shape = trap_structure(&plan).unwrap();
        let check = |plan: &NativePlanV1<'_>, prefix: &[TemplateStep]| {
            super::super::validate::trap_root_return_prefix(
                plan,
                &contract,
                shape.root_return,
                prefix,
            )
        };
        let prefix = propose_trap_root_return_prefix(&plan, shape.root_return).unwrap();
        check(&plan, &prefix).unwrap();
        assert_eq!(prefix[0].failure_target, ExitTarget::Continue(1));
        assert_eq!(prefix[1].failure_target, ExitTarget::LimitUnwind);
        assert_eq!(prefix[2].condition, EventCondition::OnGrowth);
        assert_eq!(prefix[2].failure_target, ExitTarget::LimitUnwind);
        assert_eq!(prefix[3].child, Some(shape.step_call));
        // Nominal geometry selects no growth here. The root owns only its
        // fuel, reach and suspension before the descendant range trap.
        assert_eq!(
            prefix
                .iter()
                .filter(|step| step.condition != EventCondition::OnGrowth)
                .map(|step| step.kind)
                .collect::<Vec<_>>(),
            [EventKind::Cut, EventKind::OpReached, EventKind::OpSuspend],
        );
        assert!(prefix.iter().all(|step| step.completion.is_none()
            && step.source_slot.is_none()
            && step.destination_slot.is_none()));
        assert!(plan.operations[shape.root_return].facts.is_none());

        let error = ExecutionError::integrity("N1 trap root Return prefix");
        assert_eq!(check(&plan, &prefix[..3]), Err(error.clone()));
        let mut extra = prefix.to_vec();
        extra.push(prefix[3].clone());
        assert_eq!(check(&plan, &extra), Err(error.clone()));

        type Edit = fn(&mut [TemplateStep; 4], &TrapStructure);
        let edits: &[(&str, Edit)] = &[
            ("skip reached on fuel denial", |rows, _| {
                rows[0].failure_target = ExitTarget::LimitUnwind;
            }),
            ("schedule child after growth denial", |rows, _| {
                rows[2].failure_target = ExitTarget::Continue(3);
            }),
            ("unexpected growth", |rows, _| {
                rows[2].condition = EventCondition::Always
            }),
            ("wrong growth component", |rows, _| {
                rows[2].growth_component = Some(1)
            }),
            ("storage with slot effect", |rows, _| {
                rows[2].slot_action = Some(SlotAction::Reserve)
            }),
            ("wrong storage amount operand", |rows, _| {
                rows[2].payload1 = EventOperand::CurrentStorage
            }),
            ("swap open parent and completed producer", |rows, _| {
                rows[1].payload1 = pack32(
                    EventOperand::ProducerOperation,
                    EventOperand::ContinuationOperation,
                );
            }),
            ("caller substituted for current activation", |rows, _| {
                rows[3].activation = EventOperand::ParentActivationId;
            }),
            ("resume without operand", |rows, _| {
                rows[3].success_target = ExitTarget::Return
            }),
            (
                "wrong child field with exact packed payload",
                |rows, shape| {
                    rows[3].child = Some(shape.seed_call);
                },
            ),
            (
                "wrong packed child with exact child field",
                |rows, shape| {
                    rows[3].payload0 = pack32(
                        EventOperand::ChildWorkId,
                        EventOperand::Constant(shape.seed_call as u64),
                    );
                },
            ),
            (
                "call suspension substituted for operand suspension",
                |rows, _| {
                    rows[3].suspension_reason = Some(SuspensionReason::Call);
                },
            ),
            ("reuse parent work for child", |rows, shape| {
                rows[3].payload0 = pack32(
                    EventOperand::ParentWorkId,
                    EventOperand::Constant(shape.step_call as u64),
                );
            }),
            ("early generation", |rows, _| {
                rows[3].destination_slot = Some(0);
                rows[3].slot_action = Some(SlotAction::Reserve);
            }),
            ("terminally suspended work completes", |rows, _| {
                rows[3].kind = EventKind::OpComplete;
            }),
            ("suspension before growth with coherent links", |rows, _| {
                rows.swap(2, 3);
                rows[2].success_target = ExitTarget::Continue(3);
                rows[2].failure_target = ExitTarget::Continue(3);
                rows[3].success_target = ExitTarget::Continue(4);
                rows[3].failure_target = ExitTarget::LimitUnwind;
            }),
        ];
        for (label, edit) in edits {
            let mut malformed = prefix.clone();
            edit(&mut malformed, &shape);
            assert_eq!(check(&plan, &malformed), Err(error.clone()), "{label}");
        }

        let parent = plan
            .relationships
            .iter_mut()
            .find(|row| row.operation as usize == shape.root_return)
            .unwrap();
        let original = *parent;
        parent.producer_operation = original.parent_operation;
        assert_eq!(check(&plan, &prefix), Err(error.clone()));
        *plan
            .relationships
            .iter_mut()
            .find(|row| row.operation == original.operation)
            .unwrap() = original;
        check(&plan, &prefix).unwrap();

        let other = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let foreign = admit::admit(&other, root).unwrap();
        assert!(super::super::validate::trap_root_return_prefix(
            &plan,
            &foreign,
            shape.root_return,
            &prefix,
        )
        .is_err());
        assert!(plan.operations[shape.root_return].facts.is_none());
    }

    #[test]
    fn ev2_trap_step_return_prefix_rejects_changed_rows_and_source_links() {
        use CutKind as K;
        use EventCondition as C;
        use EventKind as E;
        use EventOperand as O;
        use ExitTarget as X;

        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("trap").unwrap();
        let retained = admit::admit(&fixture, root).unwrap();
        let mut plan = lower(&fixture, &retained).unwrap();
        let shape = trap_structure(&plan).unwrap();
        let check = |plan: &NativePlanV1<'_>, prefix: &[TemplateStep]| {
            super::super::validate::trap_step_return_prefix(
                plan,
                &retained,
                shape.step_return,
                prefix,
            )
        };
        let prefix = propose_trap_step_return_prefix(&plan, shape.step_return).unwrap();
        check(&plan, &prefix).unwrap();
        assert_eq!(
            prefix
                .each_ref()
                .map(|row| (row.kind, row.condition, row.failure_target)),
            [
                (E::Cut, C::Always, X::Continue(1)),
                (E::OpReached, C::Always, X::LimitUnwind),
                (E::Cut, C::OnGrowth, X::LimitUnwind),
                (E::OpSuspend, C::OnSuccess, X::Continue(4)),
            ],
        );
        assert_eq!(prefix[3].child, Some(shape.step_binary));
        assert!(prefix.iter().all(|row| row.completion.is_none()
            && row.source_slot.is_none()
            && row.destination_slot.is_none()
            && row.slot_action.is_none()));
        assert!(plan.operations[shape.step_return].facts.is_none());
        assert!(plan.operations[shape.step_binary].facts.is_none());

        let expected = ExecutionError::integrity("N1 trap step Return prefix");
        for index in 0..4 {
            let mut omitted = prefix.to_vec();
            omitted.remove(index);
            assert_eq!(
                check(&plan, &omitted),
                Err(expected.clone()),
                "omit {index}"
            );
        }
        let mut extra = prefix.to_vec();
        extra.push(prefix[3].clone());
        assert_eq!(check(&plan, &extra), Err(expected.clone()));

        type Edit = fn(&mut [TemplateStep; 4], &TrapStructure);
        let edits: &[(&str, Edit)] = &[
            ("duplicate reach instead of growth", |rows, _| {
                rows[2] = rows[1].clone();
            }),
            ("merge fuel and selected-work reach", |rows, _| {
                rows[1].cut = Some(K::Fuel);
            }),
            (
                "relocate suspension ahead of growth with rewired targets",
                |rows, _| {
                    rows.swap(2, 3);
                    rows[2].success_target = X::Continue(3);
                    rows[2].failure_target = X::Continue(3);
                    rows[3].success_target = X::Continue(4);
                    rows[3].failure_target = X::LimitUnwind;
                },
            ),
            ("skip selected work after fuel denial", |rows, _| {
                rows[0].failure_target = X::LimitUnwind;
            }),
            ("start task scheduling after denied reach", |rows, _| {
                rows[1].failure_target = X::Continue(2);
            }),
            ("suspend after denied growth", |rows, _| {
                rows[2].failure_target = X::Continue(3);
            }),
            ("unconditionally claim storage growth", |rows, _| {
                rows[2].condition = C::Always;
            }),
            ("wrong Task growth component", |rows, _| {
                rows[2].growth_component = Some(1);
            }),
            ("wrong storage cut operand", |rows, _| {
                rows[2].payload1 = O::CurrentStorage;
            }),
            (
                "retarget the packed continuation to the call",
                |rows, shape| {
                    rows[1].payload1 =
                        pack32(O::Constant(shape.step_call as u64), O::ProducerOperation);
                },
            ),
            ("reach owned by caller activation", |rows, _| {
                rows[1].activation = O::ParentActivationId;
            }),
            (
                "wrong structured child with exact packed payload",
                |rows, shape| {
                    rows[3].child = Some(shape.step_call);
                },
            ),
            (
                "wrong packed child with exact structured child",
                |rows, shape| {
                    rows[3].payload0 = pack32(O::ChildWorkId, O::Constant(shape.step_call as u64));
                },
            ),
            (
                "reuse the parent's work identity for the operand",
                |rows, shape| {
                    rows[3].payload0 =
                        pack32(O::ParentWorkId, O::Constant(shape.step_binary as u64));
                },
            ),
            ("wrong suspension reason", |rows, _| {
                rows[3].suspension_reason = Some(SuspensionReason::Call);
            }),
            (
                "publish a result generation before the operand exists",
                |rows, _| {
                    rows[3].slot_action = Some(SlotAction::Reserve);
                    rows[3].destination_slot = Some(0);
                },
            ),
            ("resume without the operand", |rows, _| {
                rows[3].success_target = X::Return;
            }),
            ("complete abandoned Return", |rows, _| {
                rows[3].kind = E::OpComplete;
            }),
            ("deliver a result before completion", |rows, _| {
                rows[3].kind = E::ReturnDeliver;
            }),
            ("retire the suspended callee", |rows, _| {
                rows[3].kind = E::ActivationLeave;
            }),
        ];
        for (label, edit) in edits {
            let mut malformed = prefix.clone();
            edit(&mut malformed, &shape);
            assert_eq!(check(&plan, &malformed), Err(expected.clone()), "{label}");
        }

        for (owner, field, replacement) in [
            (shape.step_entry, 0, shape.root_entry),
            (shape.step_return, 0, shape.step_call),
            (shape.step_return, 1, shape.step_call),
            (shape.step_return, 2, shape.step_call),
            (shape.step_binary, 0, shape.step_entry),
        ] {
            let at = plan
                .relationships
                .iter()
                .position(|row| row.operation as usize == owner)
                .unwrap();
            let original = plan.relationships[at];
            let relationship = &mut plan.relationships[at];
            match field {
                0 => relationship.parent_operation = replacement as u32,
                1 => relationship.continuation_operation = replacement as u32,
                2 => relationship.producer_operation = replacement as u32,
                _ => unreachable!(),
            }
            assert_eq!(
                check(&plan, &prefix),
                Err(expected.clone()),
                "operation {owner}, field {field}"
            );
            plan.relationships[at] = original;
        }
        assert_eq!(
            super::super::validate::trap_step_return_prefix(
                &plan,
                &retained,
                shape.root_return,
                &prefix
            ),
            Err(expected),
        );
        let foreign_fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let foreign = admit::admit(&foreign_fixture, root).unwrap();
        assert!(super::super::validate::trap_step_return_prefix(
            &plan,
            &foreign,
            shape.step_return,
            &prefix,
        )
        .is_err());
        check(&plan, &prefix).unwrap();
    }

    #[test]
    fn ev2_trap_step_binary_detached_checks_source_and_terminal_fields() {
        use super::super::{liveness, validate};
        use crate::hir::{ExprKind, ExprType, ParameterId, RangeTypeId};
        use EventCondition as C;
        use EventKind as E;
        use EventOperand as O;
        use ExitTarget as X;

        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("trap").unwrap();
        let original = admit::admit(&fixture, root).unwrap();
        let mut plan = lower(&fixture, &original).unwrap();
        let shape = trap_structure(&plan).unwrap();
        let [left, right] = plan.operations[shape.step_binary].children.as_slice() else {
            panic!("two original subtraction operands");
        };
        let (left, right) = (*left, *right);
        let (sites, edges) = liveness::trap_structural_success_interference(&plan).unwrap();
        let keys: Vec<_> = sites.iter().map(|site| site.key).collect();
        let colors = liveness::color(&keys, &edges).unwrap();
        let color = |operation, role| {
            sites
                .iter()
                .zip(&colors)
                .find(|(site, _)| site.key.operation as usize == operation && site.role == role)
                .map(|(_, color)| *color)
                .unwrap()
        };
        let lhs = color(left, liveness::SiteRole::Expression);
        let rhs = color(right, liveness::SiteRole::Expression);
        let trap = color(shape.step_binary, liveness::SiteRole::TrapOperand);
        let make = |plan: &NativePlanV1<'_>| {
            propose_trap_step_binary_terminal(plan, &shape, lhs, rhs, trap).unwrap()
        };
        let check = |plan: &NativePlanV1<'_>, proposal: &TrapBinaryTerminal| {
            validate::trap_step_binary_terminal(plan, &original, proposal, &sites, &edges, &colors)
        };
        let nominal = make(&plan);
        check(&plan, &nominal).unwrap();
        assert_eq!(nominal.mathematical, 1002);
        assert_eq!(
            nominal
                .rows
                .iter()
                .filter(|row| row.condition != C::OnGrowth)
                .count(),
            13
        );
        assert_eq!(nominal.rows[14].success_target, X::TrapUnwind);
        assert!(plan
            .operations
            .iter()
            .all(|operation| operation.facts.is_none()));

        type Edit = fn(&mut TrapBinaryTerminal, &TrapStructure, usize, u16);
        let cases: &[(&str, Edit)] = &[
            ("wrong selected operation", |p, s, _, _| {
                p.operation = s.step_call
            }),
            ("wrong admitted range", |p, _, _, _| {
                p.range = RangeTypeId(1)
            }),
            ("clamp to upper bound", |p, _, _, _| p.mathematical = 1000),
            ("wrap into admitted range", |p, _, _, _| p.mathematical = 1),
            ("truncate widened result", |p, _, _, _| p.mathematical = 234),
            ("mistype the trap value", |p, _, _, _| {
                p.slot.value_kind = SlotValueKind::Range
            }),
            ("wrong trap nominal type", |p, _, _, _| {
                p.slot.nominal_type = 1
            }),
            ("wrong trap lifetime", |p, _, _, _| p.slot.exits.clear()),
            ("alias the live left operand", |p, _, _, lhs| {
                p.slot.color = lhs
            }),
            ("skip selected work on fuel denial", |p, _, _, _| {
                p.rows[0].failure_target = X::LimitUnwind
            }),
            ("use current fuel as prospective", |p, _, _, _| {
                p.rows[0].payload1 = O::CurrentFuel
            }),
            ("work from caller activation", |p, _, _, _| {
                p.rows[1].activation = O::ParentActivationId
            }),
            ("wrong operand arity", |p, _, _, _| {
                p.rows[1].payload0 = O::Pack32_16_16(
                    Box::new(O::ParentWorkId),
                    Box::new(O::Constant(0)),
                    Box::new(O::Constant(2)),
                );
            }),
            ("wrong operand ordinal", |p, _, _, _| {
                p.rows[1].payload0 = O::Pack32_16_16(
                    Box::new(O::ParentWorkId),
                    Box::new(O::Constant(1)),
                    Box::new(O::Constant(1)),
                );
            }),
            ("merge fuel and reach", |p, _, _, _| {
                p.rows[1].cut = Some(CutKind::Fuel)
            }),
            ("relocate depth ahead of reach", |p, _, _, _| {
                p.rows.swap(1, 2);
                p.rows[1].success_target = X::Continue(2);
                p.rows[2].success_target = X::Continue(3);
            }),
            ("growth over depth (composite)", |p, _, _, _| {
                p.rows[2] = p.rows[3].clone()
            }),
            ("wrong prospective depth", |p, _, _, _| {
                p.rows[2].payload1 = O::PriorExpressionDepth
            }),
            ("fabricate unconditional growth", |p, _, _, _| {
                p.rows[3].condition = C::Always
            }),
            ("wrong growth component", |p, _, _, _| {
                p.rows[4].growth_component = Some(1)
            }),
            ("ignore growth denial", |p, _, _, _| {
                p.rows[4].failure_target = X::Continue(5)
            }),
            ("wrong prospective storage", |p, _, _, _| {
                p.rows[4].payload1 = O::CurrentStorage
            }),
            ("omit structured left child", |p, _, _, _| {
                p.rows[5].child = None
            }),
            ("omit structured right child", |p, _, _, _| {
                p.rows[6].child = None
            }),
            ("substitute only structured left child", |p, _, right, _| {
                p.rows[5].child = Some(right)
            }),
            ("substitute only packed left child", |p, _, right, _| {
                p.rows[5].payload0 = pack32(O::ChildWorkId, O::Constant(right as u64));
            }),
            ("duplicate left suspension", |p, _, _, _| {
                p.rows[6] = p.rows[5].clone();
                p.rows[6].success_target = X::Continue(7);
                p.rows[6].failure_target = X::Continue(7);
            }),
            ("take operand work ID from caller", |p, _, right, _| {
                p.rows[6].payload0 = pack32(O::ParentWorkId, O::Constant(right as u64));
            }),
            ("fabricate successful result reserve", |p, _, _, _| {
                p.rows[7].condition = C::OnSuccess
            }),
            ("substitute numerically equal high half", |p, _, _, _| {
                p.rows[8].payload1 = O::Constant(0)
            }),
            ("vacate the left operand first", |p, _, _, _| {
                p.rows.swap(9, 10);
                p.rows[9].success_target = X::Continue(10);
                p.rows[9].failure_target = X::Continue(10);
                p.rows[10].success_target = X::Continue(11);
                p.rows[10].failure_target = X::Continue(11);
            }),
            ("omit range validation outcome", |p, _, _, _| {
                p.rows[11].kind = E::SlotWrite
            }),
            ("materialize a successful completion", |p, _, _, _| {
                p.rows[11].kind = E::OpComplete
            }),
            ("wrong callee abandonment ancestor", |p, s, _, _| {
                p.rows[12].payload0 = pack32(
                    O::Constant(s.step_binary as u64),
                    O::Constant(s.step_entry as u64),
                );
            }),
            ("treat trap leave as normal retirement", |p, _, _, _| {
                p.rows[12].payload1 = pack32(O::Constant(u64::from(NO_OPERATION)), O::Constant(1));
            }),
            ("wrong caller abandonment ancestor", |p, s, _, _| {
                p.rows[13].payload0 = pack32(
                    O::Constant(s.step_binary as u64),
                    O::Constant(s.root_return as u64),
                );
            }),
            ("fabricate delivery", |p, _, _, _| {
                p.rows[13].kind = E::ReturnDeliver
            }),
            ("resume after terminal trap", |p, _, _, _| {
                p.rows[14].success_target = X::Continue(15)
            }),
        ];
        for (label, edit) in cases {
            let mut proposal = make(&plan);
            edit(&mut proposal, &shape, right, lhs);
            assert_eq!(
                check(&plan, &proposal),
                Err(ExecutionError::integrity("N1 trap step Binary terminal")),
                "{label}"
            );
        }

        // The structural guard owns source identity and rejects these before
        // comparing event rows. Restore the original expression for each edit.
        type EditSource = fn(&mut crate::hir::TypedExpr);
        let source_cases: &[(usize, EditSource)] = &[
            (shape.step_binary, |expr| {
                let ExprKind::Binary { op, .. } = &mut expr.kind else {
                    unreachable!()
                };
                *op = crate::ast::BinaryOp::Equal;
            }),
            (shape.step_binary, |expr| {
                let ExprKind::Binary { left, right, .. } = &mut expr.kind else {
                    unreachable!()
                };
                std::mem::swap(left, right);
            }),
            (shape.step_binary, |expr| {
                expr.ty = ExprType::Range(RangeTypeId(1))
            }),
            (left, |expr| expr.kind = ExprKind::Parameter(ParameterId(1))),
            (right, |expr| expr.kind = ExprKind::IntegerLiteral(3)),
            (right, |expr| expr.kind = ExprKind::IntegerLiteral(-2)),
        ];
        for (operation, edit) in source_cases {
            let prior = plan.operations[*operation].expression.clone();
            edit(plan.operations[*operation].expression.as_mut().unwrap());
            assert_eq!(
                check(&plan, &nominal),
                Err(ExecutionError::integrity("N1 plan correspondence"))
            );
            plan.operations[*operation].expression = prior;
        }
        for field in 0..3 {
            let at = plan
                .relationships
                .iter()
                .position(|row| row.operation as usize == shape.step_binary)
                .unwrap();
            let prior = plan.relationships[at];
            let wrong = shape.root_return as u32;
            match field {
                0 => plan.relationships[at].parent_operation = wrong,
                1 => plan.relationships[at].continuation_operation = wrong,
                _ => plan.relationships[at].producer_operation = wrong,
            }
            assert_eq!(
                check(&plan, &nominal),
                Err(ExecutionError::integrity("N1 plan correspondence"))
            );
            plan.relationships[at] = prior;
        }
        let wide_root = fixture.executable().entry("wide_trap").unwrap();
        let wide_contract = admit::admit(&fixture, wide_root).unwrap();
        let wide_plan = lower(&fixture, &wide_contract).unwrap();
        let wide_binary = wide_plan
            .operations
            .iter()
            .position(|op| {
                matches!(
                    op.expression.as_ref().map(|expr| &expr.kind),
                    Some(ExprKind::Binary { .. })
                )
            })
            .unwrap();
        let mut substituted = make(&plan);
        substituted.operation = wide_binary;
        assert_eq!(
            check(&plan, &substituted),
            Err(ExecutionError::integrity("N1 trap step Binary terminal")),
        );
        let foreign = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let foreign = admit::admit(&foreign, root).unwrap();
        assert_eq!(
            validate::trap_step_binary_terminal(&plan, &foreign, &nominal, &sites, &edges, &colors),
            Err(ExecutionError::integrity("N1 plan correspondence")),
        );
        check(&plan, &nominal).unwrap();
    }

    #[test]
    fn ev2_trap_step_binary_stb_repair_depth_cut_kind() {
        use super::super::{liveness, validate};

        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("trap").unwrap();
        let original = admit::admit(&fixture, root).unwrap();
        let plan = lower(&fixture, &original).unwrap();
        let shape = trap_structure(&plan).unwrap();
        let [left, right] = plan.operations[shape.step_binary].children.as_slice() else {
            panic!("two original subtraction operands");
        };
        let (sites, edges) = liveness::trap_structural_success_interference(&plan).unwrap();
        let keys: Vec<_> = sites.iter().map(|site| site.key).collect();
        let colors = liveness::color(&keys, &edges).unwrap();
        let color = |operation, role| {
            sites
                .iter()
                .zip(&colors)
                .find(|(site, _)| site.key.operation as usize == operation && site.role == role)
                .map(|(_, color)| *color)
                .unwrap()
        };
        let mut proposal = propose_trap_step_binary_terminal(
            &plan,
            &shape,
            color(*left, liveness::SiteRole::Expression),
            color(*right, liveness::SiteRole::Expression),
            color(shape.step_binary, liveness::SiteRole::TrapOperand),
        )
        .unwrap();
        let check = |proposal: &TrapBinaryTerminal| {
            validate::trap_step_binary_terminal(&plan, &original, proposal, &sites, &edges, &colors)
        };
        check(&proposal).unwrap();
        let prior = proposal.rows[2].clone();
        assert_eq!(prior.cut, Some(CutKind::ExpressionDepth));
        assert_eq!(prior.success_target, ExitTarget::Continue(3));
        assert_eq!(prior.failure_target, ExitTarget::LimitUnwind);
        proposal.rows[2].cut = Some(CutKind::LogicalStorage);
        let mut restored = proposal.rows[2].clone();
        restored.cut = prior.cut;
        assert_eq!(restored, prior);
        assert_eq!(
            check(&proposal),
            Err(ExecutionError::integrity("N1 trap step Binary terminal")),
            "STB-01 isolated cut-kind mutant was admitted",
        );
    }

    #[test]
    fn trap_tail_is_source_bound_and_cannot_mutate_plan_or_accept_nominal_colors() {
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("trap").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let plan = lower(&fixture, &contract).unwrap();
        let shape = trap_structure(&plan).unwrap();
        let (sites, edges) =
            super::super::liveness::trap_structural_success_interference(&plan).unwrap();
        let keys: Vec<_> = sites.iter().map(|site| site.key).collect();
        let colors = super::super::liveness::color(&keys, &edges).unwrap();
        let tail = propose_trap_tail(&plan, &sites, &edges, &colors).unwrap();
        assert_eq!(
            (tail.root_return.0, tail.step_return.0, tail.binary.0),
            (shape.root_return, shape.step_return, shape.step_binary)
        );
        assert!(plan.operations.iter().all(|op| op.facts.is_none()));
        for facts in [&tail.root_return.1, &tail.step_return.1, &tail.binary.1] {
            assert!(facts
                .template
                .iter()
                .filter(|step| step.kind == EventKind::OpComplete)
                .all(|step| step.condition == EventCondition::OnSuccess));
        }
        let binary = &tail.binary.1.template;
        assert_eq!(
            binary
                .iter()
                .filter(|step| step.kind == EventKind::ActivationLeave
                    && step.condition == EventCondition::OnTrap)
                .count(),
            2
        );
        assert_eq!(
            binary
                .iter()
                .filter(|step| step.kind == EventKind::RangeTrap
                    && step.condition == EventCondition::OnTrap)
                .count(),
            1
        );
        let root = &tail.root_return.1.template;
        assert_eq!(
            root.iter()
                .filter(|step| step.slot_action == Some(SlotAction::Vacate))
                .count(),
            2
        );
        assert!(root.iter().any(|step| step.kind == EventKind::ReturnDeliver
            && step.condition == EventCondition::OnSuccess));
        let mut missing = edges.clone();
        missing.pop();
        assert!(propose_trap_tail(&plan, &sites, &missing, &colors).is_err());
        let mut wrong = colors.clone();
        wrong[0] = 1;
        assert!(propose_trap_tail(&plan, &sites, &edges, &wrong).is_err());
        let (nominal_sites, nominal_edges) =
            super::super::liveness::trap_nominal_lifetime_graph(&plan).unwrap();
        let nominal_keys: Vec<_> = nominal_sites.iter().map(|site| site.key).collect();
        let nominal_colors = super::super::liveness::color(&nominal_keys, &nominal_edges).unwrap();
        assert!(propose_trap_tail(&plan, &nominal_sites, &nominal_edges, &nominal_colors).is_err());
    }

    #[test]
    fn partial_trap_fragments_and_detached_tail_share_held_color_proposal() {
        use super::super::liveness::{self, SiteRole};
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("trap").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let mut plan = lower(&fixture, &contract).unwrap();
        let shape = trap_structure(&plan).unwrap();
        populate_trap_nominal_fragments(&mut plan).unwrap();
        let (sites, edges) = liveness::trap_structural_success_interference(&plan).unwrap();
        let keys: Vec<_> = sites.iter().map(|site| site.key).collect();
        let colors = liveness::color(&keys, &edges).unwrap();
        assert!(liveness::trap_fragment_colors_match(&plan, &sites, &colors).unwrap() > 0);
        let tail = propose_trap_tail(&plan, &sites, &edges, &colors).unwrap();
        let step_color = plan.operations[shape.step_call]
            .facts
            .as_ref()
            .unwrap()
            .slots[0]
            .color;
        let return_transfer = tail
            .step_return
            .1
            .template
            .iter()
            .find(|step| step.kind == EventKind::SlotTransfer)
            .unwrap();
        assert_eq!(return_transfer.destination_slot, Some(step_color));
        assert!(plan.operations[shape.root_return].facts.is_none());
        assert!(plan.operations[shape.step_return].facts.is_none());
        assert!(plan.operations[shape.step_binary].facts.is_none());

        // A producer cannot assign a constructor child the seed call's held
        // index, even though that future call-result generation is not yet
        // reserved. The independent fragment guard must reject the mutation.
        let [first, _] = plan.operations[shape.seed_record].children.as_slice() else {
            panic!("constructor children")
        };
        let first = *first;
        let seed_color = plan.operations[shape.seed_call]
            .facts
            .as_ref()
            .unwrap()
            .slots[0]
            .color;
        let child = plan.operations[first].facts.as_mut().unwrap();
        assert_ne!(child.slots[0].color, seed_color);
        child.slots[0].color = seed_color;
        assert!(check_trap_nominal_fragments(&plan).is_err());
        assert!(liveness::trap_fragment_colors_match(&plan, &sites, &colors).is_err());

        // The index on entry is a hold only; the seed generation is reserved
        // at the successful Return publication rather than on entry.
        let entry = &plan.operations[shape.seed_entry]
            .facts
            .as_ref()
            .unwrap()
            .template;
        assert!(!entry
            .iter()
            .any(|step| step.slot_action == Some(SlotAction::Reserve)));
        let ret = &plan.operations[shape.seed_return]
            .facts
            .as_ref()
            .unwrap()
            .template;
        assert!(ret
            .iter()
            .any(|step| step.slot_action == Some(SlotAction::Reserve)
                && step.destination_slot == Some(seed_color)));
        assert!(sites
            .iter()
            .any(|site| site.key.operation as usize == first && site.role == SiteRole::Expression));
    }

    #[test]
    fn assembled_nominal_trap_fragments_remain_partial_and_reject_mutation() {
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("trap").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let mut plan = lower(&fixture, &contract).unwrap();
        let shape = trap_structure(&plan).unwrap();
        populate_trap_nominal_fragments(&mut plan).unwrap();
        assert_eq!(
            plan.operations
                .iter()
                .filter(|operation| operation.facts.is_some())
                .count(),
            15
        );
        for missing in [shape.root_return, shape.step_return, shape.step_binary] {
            assert!(plan.operations[missing].facts.is_none());
        }
        assert!(check_trap_nominal_fragments(&plan).is_ok());
        // A repeated assembly is rejected without erasing existing proposals.
        assert!(populate_trap_nominal_fragments(&mut plan).is_err());
        assert!(check_trap_nominal_fragments(&plan).is_ok());
        let original = plan.operations[shape.assignment].facts.clone().unwrap();
        plan.operations[shape.assignment]
            .facts
            .as_mut()
            .unwrap()
            .template[5]
            .source_slot = None;
        assert!(check_trap_nominal_fragments(&plan).is_err());
        plan.operations[shape.assignment].facts = Some(original);
        let original = plan.operations[shape.seed_record].facts.clone().unwrap();
        let record = plan.operations[shape.seed_record].facts.as_mut().unwrap();
        let partial = record
            .template
            .iter_mut()
            .find(|step| step.slot_action == Some(SlotAction::Partial))
            .unwrap();
        partial.mask_after = 1;
        assert!(check_trap_nominal_fragments(&plan).is_err());
        plan.operations[shape.seed_record].facts = Some(original);
        assert!(check_trap_nominal_fragments(&plan).is_ok());
        let original = plan.operations[shape.root_entry].facts.clone().unwrap();
        plan.operations[shape.root_entry]
            .facts
            .as_mut()
            .unwrap()
            .template[2]
            .subject = EventOperand::Constant(3);
        assert!(check_trap_nominal_fragments(&plan).is_err());
        plan.operations[shape.root_entry].facts = Some(original);
        let original = plan.operations[shape.seed_return].facts.clone().unwrap();
        plan.operations[shape.seed_return]
            .facts
            .as_mut()
            .unwrap()
            .template[6]
            .transfer = Some(Transfer::Copy);
        assert!(check_trap_nominal_fragments(&plan).is_err());
        plan.operations[shape.seed_return].facts = Some(original);
        assert!(check_trap_nominal_fragments(&plan).is_ok());
        // These templates describe the success alternative only. A nominal
        // trap abandons both ancestors; complete replay must enforce FA5.
        for operation in [shape.step_call, shape.step_entry] {
            let facts = plan.operations[operation].facts.as_ref().unwrap();
            let complete = facts.template.last().unwrap();
            assert_eq!(
                (complete.kind, complete.condition),
                (EventKind::OpComplete, EventCondition::OnSuccess)
            );
        }
        let original = plan.operations[shape.step_call].facts.clone().unwrap();
        plan.operations[shape.step_call]
            .facts
            .as_mut()
            .unwrap()
            .template
            .last_mut()
            .unwrap()
            .condition = EventCondition::Always;
        assert!(check_trap_nominal_fragments(&plan).is_err());
        plan.operations[shape.step_call].facts = Some(original);
        assert!(check_trap_nominal_fragments(&plan).is_ok());
    }

    #[test]
    fn trap_nominal_step_proposal_preserves_call_and_parameter_copy() {
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("trap").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let mut plan = lower(&fixture, &contract).unwrap();
        let shape = trap_structure(&plan).unwrap();
        populate_trap_step_call_and_entry(&mut plan).unwrap();
        let call = plan.operations[shape.step_call].facts.as_ref().unwrap();
        let entry = plan.operations[shape.step_entry].facts.as_ref().unwrap();
        assert_eq!((call.template.len(), entry.template.len()), (6, 9));
        assert_eq!(
            (call.template[3].child, call.template[4].child),
            (Some(shape.call_argument), Some(shape.step_entry))
        );
        assert_eq!(
            (
                call.template[3].suspension_reason,
                call.template[4].suspension_reason
            ),
            (Some(SuspensionReason::Child), Some(SuspensionReason::Call))
        );
        assert_eq!(entry.template[6].transfer, Some(Transfer::Copy));
        assert_ne!(
            entry.template[6].source_slot,
            entry.template[6].destination_slot
        );
        assert_eq!(entry.template[6].source_slot, entry.template[7].source_slot);
        assert_eq!(
            entry.template[7].activation,
            EventOperand::ParentActivationId
        );
        assert_eq!(
            entry.slots[0].exits,
            [LifetimeExit {
                path: LifetimePath::RangeTrap,
                operation: shape.step_binary,
                kind: LifetimeExitKind::RetainedAtTerminal
            }]
        );
        assert!(populate_trap_step_call_and_entry(&mut plan).is_err());
    }

    #[test]
    fn trap_nominal_leaf_proposals_preserve_original_producer_links() {
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("trap").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let mut plan = lower(&fixture, &contract).unwrap();
        let shape = trap_structure(&plan).unwrap();
        let binary_children = plan.operations[shape.step_binary].children.clone();
        let [parameter, raw] = binary_children.as_slice() else {
            panic!("wrong binary arity");
        };
        populate_trap_nominal_leaves(&mut plan).unwrap();
        let argument = plan.operations[shape.call_argument].facts.as_ref().unwrap();
        let read = plan.operations[*parameter].facts.as_ref().unwrap();
        let literal = plan.operations[*raw].facts.as_ref().unwrap();
        assert_eq!(argument.continuation, Some(shape.step_call));
        assert_eq!(read.continuation, Some(shape.step_binary));
        assert_eq!(literal.continuation, Some(shape.step_binary));
        assert_eq!(
            (
                argument.structural_depth,
                read.structural_depth,
                literal.structural_depth
            ),
            (2, 2, 2)
        );
        assert_eq!(argument.slots[0].role, SlotRole::CallArgument);
        assert_eq!(read.slots[0].role, SlotRole::Expression);
        assert_eq!(literal.slots[0].nominal_type, 0xffff_fffd);
        assert_eq!(read.template[5].kind, EventKind::SlotTransfer);
        assert_eq!(read.template[5].transfer, Some(Transfer::Copy));
        assert_ne!(
            read.template[5].source_slot,
            read.template[5].destination_slot
        );
        assert_eq!(argument.template[5].payload0, EventOperand::Constant(999));
        assert_eq!(
            literal.template[5].payload0,
            EventOperand::Constant((-3_i64) as u64)
        );
        assert!(populate_trap_nominal_leaves(&mut plan).is_err());
    }

    #[test]
    fn distinct_named_entries_have_distinct_non_authorizing_descriptors() {
        let association = PlanAssociation {
            fixture_sha256: [1; 32],
            contract_sha256: [2; 32],
            target: Target::X86_64LinuxSysV,
            backend: Backend::RestrictedC,
            mode: NativeMode::Unoptimized,
            schedule: super::super::carrier::SCHEDULE,
        };
        let (normal, normal_hash) =
            product_descriptor(FunctionId(4), &[3; 32], &association, ProductEntry::Normal)
                .unwrap();
        let (control, control_hash) = product_descriptor(
            FunctionId(4),
            &[3; 32],
            &association,
            ProductEntry::ShortRhsControl,
        )
        .unwrap();
        assert_ne!(normal, control);
        assert_ne!(normal_hash, control_hash);
        assert!(product_descriptor(
            FunctionId(6),
            &[3; 32],
            &association,
            ProductEntry::ShortRhsControl
        )
        .is_err());
    }
}
