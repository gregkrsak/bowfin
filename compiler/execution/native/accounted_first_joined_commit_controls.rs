use super::{
    first_joined_binary_controls::{original_binary, JoinedBinary},
    lower_accounted_with, request, CandidateFault, ExecutionError, FunctionId, STORAGE, WORK,
};
use crate::execution::native::{
    accounted_machine_callee::{CalleeGate, CalleeValue},
    accounted_machine_first_backedge::{
        BackedgePhase, BackedgeRow, BackedgeState, RootReturnState,
    },
    accounted_machine_first_next::FirstNextSlot,
    accounted_machine_next::{NextGate, NextPayload, NextTaskKind},
    admit::admit_accounted,
};

fn assert_commit(original: &JoinedBinary, mut expected: BackedgeState, rows: &[BackedgeRow]) {
    let [drive, commit, _] = original.before_dispatch;
    let NextPayload::CommitField {
        frame,
        record,
        field,
        block,
        statement,
        ..
    } = commit.payload
    else {
        panic!("missing original joined field destination");
    };
    assert_eq!((frame, block, statement), (0, original.block, 0));
    assert_eq!((commit.kind, commit.operation), (NextTaskKind::Commit, 25));
    assert_eq!((commit.expression, commit.depth), (None, 0));
    assert_eq!((commit.origin.start, commit.origin.end), (598, 626));

    let context = expected.commit.machine.next.machine;
    let initial = context.machine;
    assert_eq!((context.block, initial.statement_cursor), (block, 1));
    let (CalleeValue::Record(actual_record, mut actual_fields), CalleeValue::Record(id, fields)) =
        (context.slot_value, original.retained_record)
    else {
        panic!("missing retained State record");
    };
    assert_eq!((actual_record, id), (record, record));
    assert!(fields.iter().all(|entry| actual_fields.contains(entry)));
    let destination = actual_fields
        .iter_mut()
        .find(|entry| entry.0 == field)
        .unwrap();
    assert_eq!(destination.2, 64);
    let result = CalleeValue::Range(destination.1, 63);
    destination.2 = 63;
    let updated_record = CalleeValue::Record(record, actual_fields);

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
    assert_eq!((initial.queue_len, initial.queue_capacity), (2, 6));
    assert_eq!(
        initial.queue,
        [Some(drive), Some(commit), None, None, None, None]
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
        (1, 2, [Some(result), None])
    );
    assert_eq!((initial.held, initial.left_operand), (None, None));

    use BackedgePhase::{PopTask, PublishField, ReserveCommit, TakeCommit};
    assert_eq!(rows.len(), 4);
    for (row, phase) in rows
        .iter()
        .zip([PopTask, TakeCommit, ReserveCommit, PublishField])
    {
        let before = expected;
        let context = &mut expected.commit.machine.next.machine;
        let machine = &mut context.machine;
        let gate = match phase {
            PopTask => {
                machine.queue[1] = None;
                machine.queue_len = 1;
                None
            }
            TakeCommit => {
                machine.values[0] = None;
                machine.values_len = 0;
                machine.held = Some(result);
                None
            }
            ReserveCommit => Some(CalleeGate {
                kind: NextGate::Storage,
                prospective: machine.storage,
            }),
            PublishField => {
                context.slot_value = updated_record;
                machine.held = None;
                None
            }
            _ => unreachable!(),
        };
        assert_eq!(
            *row,
            BackedgeRow {
                phase,
                task: commit,
                origin: original.origin,
                before,
                after: expected,
                gate
            }
        );
    }
}

#[test]
fn first_joined_commit_checks_field_publication_at_exact_work_cutoff() {
    fn check(work: usize, exact: bool) -> usize {
        let retained = request(FunctionId(2));
        let attempt = retained.begin_attempt(work, STORAGE).unwrap();
        let admitted = admit_accounted(&attempt).unwrap();
        let original = original_binary(&admitted);
        let cutoff = ExecutionError::integrity("N1 first joined Commit test cutoff");
        let mut checked_subtraction = None;
        let mut checked_work = None;
        let result = lower_accounted_with(&admitted, |fault| match fault {
            CandidateFault::FirstJoinedSubtractionChecked(rows) => {
                assert!(checked_subtraction
                    .replace(rows.last().unwrap().after)
                    .is_none());
            }
            CandidateFault::FirstJoinedCommitChecked(rows) => {
                assert_commit(
                    &original,
                    checked_subtraction
                        .take()
                        .expect("subtraction publication was not checked first"),
                    rows,
                );
                assert!(checked_work.replace(attempt.remaining().0).is_none());
                attempt.fail(cutoff.clone());
            }
            CandidateFault::Backedge(_) => panic!("joined field Commit crossed into D25"),
            _ => (),
        });
        assert_eq!(result, Err(cutoff.clone()));
        let remaining = checked_work.expect("joined field publication was not reached");
        assert_eq!(attempt.remaining().0, remaining);
        if exact {
            assert_eq!(remaining, 0);
        }
        let budget = attempt.remaining();
        assert_eq!(
            lower_accounted_with(&admitted, |_| panic!("joined field Commit resumed")),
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
fn first_joined_commit_rejects_field_write_at_the_reservation_cut() {
    let retained = request(FunctionId(2));
    let attempt = retained.begin_attempt(WORK, STORAGE).unwrap();
    let admitted = admit_accounted(&attempt).unwrap();
    let original = original_binary(&admitted);
    let commit = original.before_dispatch[1];
    let failure = ExecutionError::integrity("N1 original compute first backedge");
    let mut mutated = false;
    let result = lower_accounted_with(&admitted, |fault| match fault {
        CandidateFault::FirstJoinedCommitRows(rows) => {
            assert!(!std::mem::replace(&mut mutated, true));
            let [_, _, reserve, publish] = rows else {
                panic!("unexpected joined field Commit rows");
            };
            assert_eq!(
                (reserve.phase, reserve.task),
                (BackedgePhase::ReserveCommit, commit)
            );
            assert_eq!(
                (publish.phase, publish.task),
                (BackedgePhase::PublishField, commit)
            );
            let after_reserve = &mut reserve.after.commit.machine.next.machine;
            let after_publish = publish.after.commit.machine.next.machine;
            assert_eq!(*after_reserve, reserve.before.commit.machine.next.machine);
            assert_ne!(after_reserve.slot_value, after_publish.slot_value);
            // Move only the already-typed record update to the reservation after-image.
            after_reserve.slot_value = after_publish.slot_value;
        }
        CandidateFault::FirstJoinedCommitChecked(_) => {
            panic!("joined field Commit checker accepted a write at the reservation cut")
        }
        CandidateFault::Backedge(_) => panic!("corrupted field Commit crossed into D25"),
        _ => (),
    });
    assert!(mutated);
    assert_eq!(result, Err(failure.clone()));
    let budget = attempt.remaining();
    assert_eq!(
        lower_accounted_with(&admitted, |_| panic!(
            "rejected joined field Commit resumed"
        )),
        Err(failure.clone())
    );
    assert_eq!(attempt.remaining(), budget);
    drop(admitted);
    assert_eq!(attempt.finish_closed(), Err(failure));
    assert_eq!(retained.attempt_storage_snapshot().0, 0);
}
