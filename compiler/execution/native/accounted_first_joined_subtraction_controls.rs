use super::{
    first_joined_binary_controls::{original_binary, JoinedBinary},
    lower_accounted_with, request, CandidateFault, ExecutionError, FunctionId, STORAGE, WORK,
};
use crate::{
    ast::BinaryOp,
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
    let NextPayload::Binary {
        op: BinaryOp::Subtract,
        ty: ExprType::Range(steps),
    } = original.pushes[0].payload
    else {
        panic!("missing original nominal subtraction");
    };
    steps
}

fn assert_subtraction(original: &JoinedBinary, mut expected: BackedgeState, rows: &[BackedgeRow]) {
    let [drive, commit, _] = original.before_dispatch;
    let [binary, _, _] = original.pushes;
    let span = binary
        .expression
        .expect("missing original Binary expression");
    assert_eq!(
        (binary.kind, binary.operation, binary.depth),
        (NextTaskKind::Binary, 26, 0)
    );
    assert_eq!((span.start, span.end), (611, 625));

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
    assert_eq!((initial.steps, initial.storage), (32, 1264));
    assert_eq!((initial.queue_len, initial.queue_capacity), (3, 6));
    assert_eq!(
        initial.queue,
        [Some(drive), Some(commit), Some(binary), None, None, None]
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
    let steps = original_steps_type(original);
    let left = CalleeValue::Range(steps, 64);
    let right = CalleeValue::Raw(1);
    let result = CalleeValue::Range(steps, 63);
    assert_eq!(
        (initial.values_len, initial.values_capacity, initial.values),
        (2, 2, [Some(left), Some(right)])
    );
    assert_eq!((initial.held, initial.left_operand), (None, None));

    use BackedgePhase::{PopTask, PublishValue, Subtract, TakeLeft, TakeRight};
    assert_eq!(rows.len(), 5);
    for (row, phase) in rows
        .iter()
        .zip([PopTask, TakeRight, TakeLeft, Subtract, PublishValue])
    {
        let before = expected;
        let state = machine(&mut expected);
        let gate = match phase {
            PopTask => {
                state.queue[2] = None;
                state.queue_len = 2;
                None
            }
            TakeRight => {
                state.values[1] = None;
                state.values_len = 1;
                state.held = Some(right);
                None
            }
            TakeLeft => {
                state.values[0] = None;
                state.values_len = 0;
                state.left_operand = Some(left);
                None
            }
            Subtract => {
                state.held = Some(result);
                state.left_operand = None;
                None
            }
            PublishValue => {
                state.values[0] = Some(result);
                state.values_len = 1;
                state.held = None;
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
                task: binary,
                origin: original.origin,
                before,
                after: expected,
                gate
            }
        );
    }
}

#[test]
fn first_joined_subtraction_checks_nominal_publication_at_exact_work_cutoff() {
    fn check(work: usize, exact: bool) -> usize {
        let retained = request(FunctionId(2));
        let attempt = retained.begin_attempt(work, STORAGE).unwrap();
        let admitted = admit_accounted(&attempt).unwrap();
        let original = original_binary(&admitted);
        let cutoff = ExecutionError::integrity("N1 first joined subtraction test cutoff");
        let mut checked_right = None;
        let mut checked_work = None;
        let result = lower_accounted_with(&admitted, |fault| match fault {
            CandidateFault::FirstJoinedRightChecked(rows) => {
                assert!(checked_right.replace(rows.last().unwrap().after).is_none());
            }
            CandidateFault::FirstJoinedSubtractionChecked(rows) => {
                assert_subtraction(
                    &original,
                    checked_right.expect("right publication was not checked first"),
                    rows,
                );
                assert!(checked_work.replace(attempt.remaining().0).is_none());
                attempt.fail(cutoff.clone());
            }
            CandidateFault::Backedge(_) => panic!("joined subtraction crossed into C25"),
            _ => (),
        });
        assert_eq!(result, Err(cutoff.clone()));
        let remaining = checked_work.expect("joined subtraction was not reached");
        assert_eq!(attempt.remaining().0, remaining);
        if exact {
            assert_eq!(remaining, 0);
        }
        let budget = attempt.remaining();
        assert_eq!(
            lower_accounted_with(&admitted, |_| panic!("joined subtraction resumed")),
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
fn first_joined_subtraction_rejects_swapped_operand_custody() {
    let retained = request(FunctionId(2));
    let attempt = retained.begin_attempt(WORK, STORAGE).unwrap();
    let admitted = admit_accounted(&attempt).unwrap();
    let original = original_binary(&admitted);
    let steps = original_steps_type(&original);
    let left = CalleeValue::Range(steps, 64);
    let right = CalleeValue::Raw(1);
    let failure = ExecutionError::integrity("N1 original compute first backedge");
    let mut mutated = false;
    let result = lower_accounted_with(&admitted, |fault| match fault {
        CandidateFault::FirstJoinedSubtractionRows(rows) => {
            assert_eq!(rows.len(), 5);
            assert!(!std::mem::replace(&mut mutated, true));
            let take_left = &mut rows[2];
            assert_eq!(take_left.phase, BackedgePhase::TakeLeft);
            assert_eq!(take_left.task, original.pushes[0]);
            let state = machine(&mut take_left.after);
            assert_eq!((state.held, state.left_operand), (Some(right), Some(left)));
            // Keep the tagged values and all accounting. Swap only their custody.
            std::mem::swap(&mut state.held, &mut state.left_operand);
        }
        CandidateFault::FirstJoinedSubtractionChecked(_) => {
            panic!("joined subtraction checker accepted swapped operand custody")
        }
        CandidateFault::Backedge(_) => panic!("corrupted joined subtraction crossed into C25"),
        _ => (),
    });
    assert!(mutated);
    assert_eq!(result, Err(failure.clone()));
    let budget = attempt.remaining();
    assert_eq!(
        lower_accounted_with(&admitted, |_| panic!("rejected joined subtraction resumed")),
        Err(failure.clone())
    );
    assert_eq!(attempt.remaining(), budget);
    drop(admitted);
    assert_eq!(attempt.finish_closed(), Err(failure));
    assert_eq!(retained.attempt_storage_snapshot().0, 0);
}
