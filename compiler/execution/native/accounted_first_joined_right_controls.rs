use super::{
    first_joined_binary_controls::{original_binary, JoinedBinary},
    lower_accounted_with, request, CandidateFault, ExecutionError, FunctionId, STORAGE, WORK,
};
use crate::{
    execution::native::{
        accounted_machine_callee::{CalleeGate, CalleeState, CalleeValue},
        accounted_machine_first_backedge::{
            BackedgePhase, BackedgeRow, BackedgeState, RootReturnState,
        },
        accounted_machine_first_next::FirstNextSlot,
        accounted_machine_next::{NextGate, NextPayload, NextTaskKind},
        admit::admit_accounted,
    },
    hir::{ExprType, RangeTypeId},
};

fn machine(state: &mut BackedgeState) -> &mut CalleeState {
    &mut state.commit.machine.next.machine.machine
}

fn original_steps_type(original: &JoinedBinary) -> RangeTypeId {
    // The shared MIR/Contract oracle ties the Binary and its left read to the
    // original field's nominal type and checks the right child as IntegerLiteral(1).
    let NextPayload::Binary {
        ty: ExprType::Range(steps),
        ..
    } = original.pushes[0].payload
    else {
        panic!("missing original Binary result type");
    };
    steps
}

fn assert_right_publication(
    original: &JoinedBinary,
    mut expected: BackedgeState,
    fuel_unit: u64,
    rows: &[BackedgeRow],
) {
    let [drive, commit, _] = original.before_dispatch;
    let [binary, right, _] = original.pushes;
    let span = right.expression.expect("missing original right expression");
    assert_eq!(
        (right.kind, right.operation, right.depth, right.payload),
        (NextTaskKind::Eval, 28, 2, NextPayload::None)
    );
    assert_eq!((span.start, span.end), (624, 625));

    let context = expected.commit.machine.next.machine;
    let initial = context.machine;
    assert_eq!(
        (context.block, initial.statement_cursor),
        (original.block, 1)
    );
    let (CalleeValue::Record(actual_record, actual_fields), CalleeValue::Record(record, fields)) =
        (context.slot_value, original.retained_record)
    else {
        panic!("missing retained State record");
    };
    assert_eq!(actual_record, record);
    assert!(fields.iter().all(|field| actual_fields.contains(field)));
    assert_eq!((context.predicate, context.pending_predicate), (None, None));
    assert_eq!(expected.commit.publication, Some(original.publication));
    assert_eq!(
        (
            expected.commit.machine.next.local,
            expected.commit.machine.next.local_state
        ),
        (
            original.publication.local,
            FirstNextSlot::Available(original.publication.value)
        )
    );
    assert_eq!(
        (
            expected.commit.machine.frame,
            expected.commit.machine.argument_completion
        ),
        (None, false)
    );
    assert_eq!(expected.root_return, RootReturnState::Live);
    assert_eq!((initial.steps, initial.storage), (31, 1264));
    assert_eq!((initial.queue_len, initial.queue_capacity), (4, 6));
    assert_eq!(
        initial.queue,
        [
            Some(drive),
            Some(commit),
            Some(binary),
            Some(right),
            None,
            None
        ]
    );
    assert_eq!(
        (
            initial.frame_count,
            initial.frame_capacity,
            initial.slot_count,
            initial.slot_capacity
        ),
        (1, 2, 2, 2)
    );
    let left = CalleeValue::Range(original_steps_type(original), 64);
    assert_eq!(
        (initial.values_len, initial.values_capacity, initial.values),
        (1, 2, [Some(left), None])
    );
    assert_eq!((initial.held, initial.left_operand), (None, None));

    use BackedgePhase::{Depth, Fuel, PopTask, PublishValue};
    assert_eq!(rows.len(), 4);
    for (row, phase) in rows.iter().zip([PopTask, Fuel, Depth, PublishValue]) {
        let before = expected;
        let state = machine(&mut expected);
        let gate = match phase {
            PopTask => {
                state.queue[3] = None;
                state.queue_len = 3;
                None
            }
            Fuel => {
                state.steps += fuel_unit;
                assert_eq!(state.steps, 32);
                Some(CalleeGate {
                    kind: NextGate::Fuel,
                    prospective: state.steps,
                })
            }
            Depth => Some(CalleeGate {
                kind: NextGate::ExpressionDepth,
                prospective: 2,
            }),
            PublishValue => {
                state.values[1] = Some(CalleeValue::Raw(1));
                state.values_len = 2;
                Some(CalleeGate {
                    kind: NextGate::Storage,
                    prospective: state.storage,
                })
            }
            _ => unreachable!(),
        };
        assert_eq!(
            *row,
            BackedgeRow {
                phase,
                task: right,
                origin: original.origin,
                before,
                after: expected,
                gate
            }
        );
    }
}

#[test]
fn first_joined_right_checks_raw_publication_at_exact_work_cutoff() {
    fn check(work: usize, exact: bool) -> usize {
        let retained = request(FunctionId(2));
        let attempt = retained.begin_attempt(work, STORAGE).unwrap();
        let admitted = admit_accounted(&attempt).unwrap();
        let original = original_binary(&admitted);
        let fuel_unit = admitted.contract().schema().fuel_unit();
        let cutoff = ExecutionError::integrity("N1 first joined right test cutoff");
        let mut checked_left = None;
        let mut checked_work = None;
        let result = lower_accounted_with(&admitted, |fault| match fault {
            CandidateFault::FirstJoinedLeftChecked(rows) => {
                assert!(checked_left.replace(rows.last().unwrap().after).is_none());
            }
            CandidateFault::FirstJoinedRightChecked(rows) => {
                assert_right_publication(
                    &original,
                    checked_left.expect("left publication was not checked first"),
                    fuel_unit,
                    rows,
                );
                assert!(checked_work.replace(attempt.remaining().0).is_none());
                attempt.fail(cutoff.clone());
            }
            CandidateFault::Backedge(_) => panic!("joined right publication crossed into B26"),
            _ => (),
        });
        assert_eq!(result, Err(cutoff.clone()));
        let remaining = checked_work.expect("joined right publication was not reached");
        assert_eq!(attempt.remaining().0, remaining);
        if exact {
            assert_eq!(remaining, 0);
        }
        let budget = attempt.remaining();
        assert_eq!(
            lower_accounted_with(&admitted, |_| panic!("joined right publication resumed")),
            Err(cutoff.clone())
        );
        assert_eq!(attempt.remaining(), budget);
        drop(admitted);
        assert_eq!(attempt.finish_closed(), Err(cutoff));
        assert_eq!(retained.attempt_storage_snapshot().0, 0);
        work - remaining
    }

    let exact = check(WORK, false);
    check(exact, true);
}

#[test]
fn first_joined_right_rejects_premature_nominal_literal_formation() {
    let retained = request(FunctionId(2));
    let attempt = retained.begin_attempt(WORK, STORAGE).unwrap();
    let admitted = admit_accounted(&attempt).unwrap();
    let original = original_binary(&admitted);
    let steps = original_steps_type(&original);
    let left = CalleeValue::Range(steps, 64);
    let failure = ExecutionError::integrity("N1 original compute first backedge");
    let mut mutated = false;
    let result = lower_accounted_with(&admitted, |fault| match fault {
        CandidateFault::FirstJoinedRightRows(rows) => {
            assert_eq!(rows.len(), 4);
            assert!(!std::mem::replace(&mut mutated, true));
            let publication = &mut rows[3];
            assert_eq!(publication.phase, BackedgePhase::PublishValue);
            assert_eq!(publication.task, original.pushes[1]);
            assert_eq!(
                publication.gate,
                Some(CalleeGate {
                    kind: NextGate::Storage,
                    prospective: 1264,
                })
            );
            assert_eq!(machine(&mut publication.before).values, [Some(left), None]);
            let state = machine(&mut publication.after);
            assert_eq!(state.values, [Some(left), Some(CalleeValue::Raw(1))]);
            // Preserve the numeric operand, position, custody and cut. Change
            // only the published representation before any Binary work.
            state.values[1] = Some(CalleeValue::Range(steps, 1));
        }
        CandidateFault::FirstJoinedRightChecked(_) => {
            panic!("joined right checker accepted premature nominal formation")
        }
        CandidateFault::Backedge(_) => {
            panic!("corrupted joined right publication crossed into B26")
        }
        _ => (),
    });
    assert!(mutated);
    assert_eq!(result, Err(failure.clone()));
    let budget = attempt.remaining();
    assert_eq!(
        lower_accounted_with(&admitted, |_| panic!(
            "rejected joined right publication resumed"
        )),
        Err(failure.clone())
    );
    assert_eq!(attempt.remaining(), budget);
    drop(admitted);
    assert_eq!(attempt.finish_closed(), Err(failure));
    assert_eq!(retained.attempt_storage_snapshot().0, 0);
}
