use super::{
    first_joined_binary_controls::{original_binary, JoinedBinary},
    lower_accounted_with, request, CandidateFault, ExecutionError, FunctionId, STORAGE, WORK,
};
use crate::execution::native::{
    accounted_machine_callee::{CalleeGate, CalleeState, CalleeValue},
    accounted_machine_first_backedge::{
        BackedgePhase, BackedgeRow, BackedgeState, RootReturnState,
    },
    accounted_machine_first_next::FirstNextSlot,
    accounted_machine_next::{NextGate, NextPayload, NextTaskKind},
    admit::admit_accounted,
};

fn machine(state: &mut BackedgeState) -> &mut CalleeState {
    &mut state.commit.machine.next.machine.machine
}

fn original_left_value(original: &JoinedBinary) -> CalleeValue {
    // The shared original-source check already tied the left CopyFieldRead to
    // the exact owner, record and field in the joined statement's Commit.
    let [_, commit, _] = original.before_dispatch;
    let NextPayload::CommitField { record, field, .. } = commit.payload else {
        panic!("missing original field destination");
    };
    let CalleeValue::Record(retained_record, fields) = original.retained_record else {
        panic!("missing original State shape");
    };
    assert_eq!(retained_record, record);
    let (_, ty, number) = fields
        .into_iter()
        .find(|(id, _, _)| *id == field)
        .expect("missing original left field");
    assert_eq!(number, 64);
    CalleeValue::Range(ty, number)
}

fn assert_left_publication(
    original: &JoinedBinary,
    mut expected: BackedgeState,
    fuel_unit: u64,
    rows: &[BackedgeRow],
) {
    let [drive, commit, _] = original.before_dispatch;
    let [binary, right, left] = original.pushes;
    let left_span = left.expression.expect("missing original left expression");
    assert_eq!(
        (left.kind, left.operation, left.depth),
        (NextTaskKind::Eval, 27, 2)
    );
    assert_eq!((left_span.start, left_span.end), (611, 621));
    let value = original_left_value(original);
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
    assert_eq!((initial.steps, initial.storage), (30, 1264));
    assert_eq!((initial.queue_len, initial.queue_capacity), (5, 6));
    assert_eq!(
        initial.queue,
        [
            Some(drive),
            Some(commit),
            Some(binary),
            Some(right),
            Some(left),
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
    assert_eq!(
        (initial.values_len, initial.values_capacity, initial.values),
        (0, 2, [None; 2])
    );
    assert_eq!((initial.held, initial.left_operand), (None, None));

    use BackedgePhase::{CopyValue, Depth, Fuel, PopTask, PublishValue};
    assert_eq!(rows.len(), 5);
    for (row, phase) in rows
        .iter()
        .zip([PopTask, Fuel, Depth, CopyValue, PublishValue])
    {
        let before = expected;
        let state = machine(&mut expected);
        let gate = match phase {
            PopTask => {
                state.queue[4] = None;
                state.queue_len = 4;
                None
            }
            Fuel => {
                state.steps += fuel_unit;
                assert_eq!(state.steps, 31);
                Some(CalleeGate {
                    kind: NextGate::Fuel,
                    prospective: state.steps,
                })
            }
            Depth => Some(CalleeGate {
                kind: NextGate::ExpressionDepth,
                prospective: 2,
            }),
            CopyValue => {
                state.held = Some(value);
                None
            }
            PublishValue => {
                state.values[0] = state.held.take();
                state.values_len = 1;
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
                task: left,
                origin: original.origin,
                before,
                after: expected,
                gate
            }
        );
    }
}

#[test]
fn first_joined_left_checks_copy_and_publication_at_exact_work_cutoff() {
    fn check(work: usize, exact: bool) -> usize {
        let retained = request(FunctionId(2));
        let attempt = retained.begin_attempt(work, STORAGE).unwrap();
        let admitted = admit_accounted(&attempt).unwrap();
        let original = original_binary(&admitted);
        let fuel_unit = admitted.contract().schema().fuel_unit();
        let cutoff = ExecutionError::integrity("N1 first joined left test cutoff");
        let mut checked_binary = None;
        let mut checked_work = None;
        let result = lower_accounted_with(&admitted, |fault| match fault {
            CandidateFault::FirstJoinedBinaryChecked(rows) => {
                assert!(checked_binary.replace(rows.last().unwrap().after).is_none());
            }
            CandidateFault::FirstJoinedLeftChecked(rows) => {
                assert_left_publication(
                    &original,
                    checked_binary.expect("Binary enqueue was not checked first"),
                    fuel_unit,
                    rows,
                );
                assert!(checked_work.replace(attempt.remaining().0).is_none());
                attempt.fail(cutoff.clone());
            }
            CandidateFault::Backedge(_) => panic!("joined left publication crossed into E28"),
            _ => (),
        });
        assert_eq!(result, Err(cutoff.clone()));
        let remaining = checked_work.expect("joined left publication was not reached");
        assert_eq!(attempt.remaining().0, remaining);
        if exact {
            assert_eq!(remaining, 0);
        }
        let budget = attempt.remaining();
        assert_eq!(
            lower_accounted_with(&admitted, |_| panic!("joined left publication resumed")),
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
fn first_joined_left_rejects_binary_custody_before_value_publication() {
    let retained = request(FunctionId(2));
    let attempt = retained.begin_attempt(WORK, STORAGE).unwrap();
    let admitted = admit_accounted(&attempt).unwrap();
    let original = original_binary(&admitted);
    let value = original_left_value(&original);
    let failure = ExecutionError::integrity("N1 original compute first backedge");
    let mut mutated = false;
    let result = lower_accounted_with(&admitted, |fault| match fault {
        CandidateFault::FirstJoinedLeftRows(rows) => {
            assert_eq!(rows.len(), 5);
            assert!(!std::mem::replace(&mut mutated, true));
            let copy = &mut rows[3];
            assert_eq!(copy.phase, BackedgePhase::CopyValue);
            assert_eq!(copy.task, original.pushes[2]);
            let state = machine(&mut copy.after);
            assert_eq!((state.held, state.left_operand), (Some(value), None));
            // Keep the typed scalar and owner record. Change who holds the
            // value before the E27 publication has been admitted.
            state.left_operand = state.held.take();
        }
        CandidateFault::FirstJoinedLeftChecked(_) => {
            panic!("joined left checker accepted early Binary custody")
        }
        CandidateFault::Backedge(_) => panic!("corrupted joined left publication crossed into E28"),
        _ => (),
    });
    assert!(mutated);
    assert_eq!(result, Err(failure.clone()));
    let budget = attempt.remaining();
    assert_eq!(
        lower_accounted_with(&admitted, |_| panic!(
            "rejected joined left publication resumed"
        )),
        Err(failure.clone())
    );
    assert_eq!(attempt.remaining(), budget);
    drop(admitted);
    assert_eq!(attempt.finish_closed(), Err(failure));
    assert_eq!(retained.attempt_storage_snapshot().0, 0);
}
