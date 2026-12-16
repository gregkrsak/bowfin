use super::super::super::{
    accounted_machine_callee::{CalleeGate, CalleeValue},
    accounted_machine_commit_check::CommitDestination,
    accounted_machine_first_next::FirstNextSlot,
    accounted_machine_next::{NextGate, NextPayload, NextTask, NextTaskKind},
    accounted_machine_scalar_commit::{LocalPublication, ScalarCommitPhase, ScalarCommitRow},
    admit::AdmittedAttempt,
};
use super::super::{lower_accounted_with, CandidateFault};
use super::{request, STORAGE, WORK};
use crate::ast::BinaryOp;
use crate::execution::{contract::Role, ExecutionError};
use crate::hir::{ExprKind, ExprType, FunctionId, Place, ValueType};
use crate::mir::{Origin, OriginKind, Statement, Terminator};

fn original_first_receiver(
    admitted: &AdmittedAttempt<'_, '_>,
) -> (NextTask, NextTask, CalleeValue) {
    let contract = admitted.contract();
    let executable = contract.executable;
    let root = contract.entry();
    let caller = executable.function(root).unwrap();
    let entry = caller.block(caller.entry());
    let [Statement::Let {
        local: state,
        initializer: seed,
        ..
    }] = entry.statements()
    else {
        panic!("missing original state initializer")
    };
    let Terminator::Goto { target: header } = entry.terminator() else {
        panic!("missing original loop entry")
    };
    let Terminator::Branch {
        then_target: body, ..
    } = caller.block(*header).terminator()
    else {
        panic!("missing original loop body")
    };
    let [Statement::Let {
        local,
        initializer: call,
        span,
    }] = caller.block(*body).statements()
    else {
        panic!("missing original next binding")
    };
    let ExprType::Range(word) = call.ty else {
        panic!("expected the nominal scalar result")
    };
    let definition = &executable.program.locals()[local.0];
    assert_eq!(definition.name, "next");
    assert_eq!(
        (definition.id, definition.function, definition.ty),
        (*local, root, ValueType::Range(word))
    );
    let ExprKind::Call {
        function: callee,
        arguments,
    } = &call.kind
    else {
        panic!("missing original step Call")
    };
    let [argument] = arguments.as_slice() else {
        panic!("missing original step argument")
    };
    let ExprKind::CopyFieldRead { owner, field, .. } = argument.kind else {
        panic!("missing original field argument")
    };
    assert_eq!(owner, Place::Local(*state));
    assert_eq!(executable.program.fields()[field.0].name, "x");
    let ExprKind::Call { function: seed, .. } = seed.kind else {
        panic!("missing original seed Call")
    };
    let seed = executable.function(seed).unwrap();
    let Terminator::Return { value } = seed.block(seed.entry()).terminator() else {
        panic!("missing original seed Return")
    };
    let ExprKind::RecordConstruct { fields, .. } = &value.kind else {
        panic!("missing original seed constructor")
    };
    let field = fields.iter().find(|init| init.field == field).unwrap();
    let ExprKind::FormedRangeLiteral(input) = field.value.kind else {
        panic!("missing original scalar seed literal")
    };
    let step = executable.function(*callee).unwrap();
    let Terminator::Return { value } = step.block(step.entry()).terminator() else {
        panic!("missing original step Return")
    };
    let ExprKind::Binary {
        op: BinaryOp::Subtract,
        right,
        ..
    } = &value.kind
    else {
        panic!("missing original step subtraction")
    };
    let ExprKind::IntegerLiteral(delta) = right.kind else {
        panic!("missing original step offset")
    };
    let output = input.checked_sub(delta).unwrap();
    assert_eq!((field.value.ty, value.ty), (call.ty, call.ty));
    assert_eq!((input, output), (10, 13));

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
            ) == (root, *body, 0, Role::Statement, *span)
        })
        .unwrap();
    let function_index = contract
        .functions()
        .iter()
        .position(|id| *id == root)
        .unwrap();
    let operation = u32::try_from(site.ordinal + function_index + 1).unwrap();
    let origin = Origin {
        span: *span,
        kind: OriginKind::Statement,
    };
    let drive = NextTask {
        root,
        request_id: admitted.attempt().request_identity(),
        attempt_id: admitted.attempt().identity(),
        kind: NextTaskKind::Drive,
        operation,
        frame: 0,
        origin: *span,
        nominal_ordinal: None,
        expression: None,
        depth: 0,
        payload: NextPayload::None,
    };
    let commit = NextTask {
        kind: NextTaskKind::Commit,
        payload: NextPayload::Commit(CommitDestination {
            function: root,
            block: *body,
            statement: 0,
            origin,
            frame: 0,
            local: *local,
            continuation_block: *body,
            continuation_statement: 1,
        }),
        ..drive
    };
    (drive, commit, CalleeValue::Range(word, output))
}

#[test]
fn first_scalar_commit_machine_custody_stops_with_drive_pending() {
    use ScalarCommitPhase::*;

    let retained = request(FunctionId(2));
    let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
    let admitted = super::super::super::admit::admit_accounted(&owner).unwrap();
    let (drive, commit, value) = original_first_receiver(&admitted);
    let NextPayload::Commit(destination) = commit.payload else {
        unreachable!()
    };
    let schedule = admitted.contract().schedule().machine;
    let storage = u64::try_from(
        2 * schedule[0] + 6 * schedule[1] + 2 * schedule[2] + 2 * schedule[3] + 2 * schedule[5],
    )
    .unwrap();
    let high_water = storage + u64::try_from(schedule[3]).unwrap();
    let fuel = 21 * admitted.contract().schema().fuel_unit();
    assert_eq!((storage, high_water), (1264, 1328));
    let publication = LocalPublication {
        request_id: owner.request_identity(),
        attempt_id: owner.identity(),
        root: commit.root,
        frame: destination.frame,
        local: destination.local,
        block: destination.block,
        operation: usize::try_from(commit.operation).unwrap(),
        origin: destination.origin,
        occurrence: 1,
        value,
    };
    let cutoff = ExecutionError::integrity("N1 test stopped at first scalar Commit custody");
    let mut retired = None;
    let mut validated = false;
    let mut completed = false;
    let result = lower_accounted_with(&admitted, |hook| match hook {
        CandidateFault::StepBody(rows) => {
            retired = Some(rows.last().unwrap().after);
        }
        CandidateFault::ScalarCommitQueue(queue, probe) => {
            assert_eq!(*queue, [Some(drive), Some(commit), None, None, None, None]);
            let owned = retained.attempt_storage_snapshot().0;
            probe(queue).unwrap();
            assert_eq!(retained.attempt_storage_snapshot().0, owned);
            assert_eq!(*queue, [Some(drive), Some(commit), None, None, None, None]);
            validated = true;
        }
        CandidateFault::FirstScalarCommitChecked(checked) => {
            assert!(validated);
            let [pop, take, cut, publish] = checked.rows.as_slice() else {
                panic!("missing the four bounded Commit Machine projections")
            };
            let start = pop.before;
            assert_eq!(Some(start.machine), retired);
            assert_eq!(start.publication, None);
            assert_eq!(start.machine.frame, None);
            assert_eq!(start.machine.next.local, destination.local);
            assert_eq!(start.machine.next.local_state, FirstNextSlot::Uninitialized);
            let pre = start.machine.next.machine.machine;
            assert_eq!((pre.frame_count, pre.frame_capacity), (1, 2));
            assert_eq!((pre.slot_count, pre.slot_capacity), (2, 2));
            assert_eq!((pre.queue_len, pre.queue_capacity), (2, 6));
            assert_eq!((pre.values_len, pre.values_capacity), (1, 2));
            assert_eq!(
                (pre.statement_cursor, pre.steps, pre.storage),
                (1, fuel, storage)
            );
            assert_eq!(
                pre.queue,
                [Some(drive), Some(commit), None, None, None, None]
            );
            assert_eq!(
                (pre.values, pre.held, pre.left_operand),
                ([Some(value), None], None, None)
            );

            let mut popped = start;
            popped.machine.next.machine.machine.queue[1] = None;
            popped.machine.next.machine.machine.queue_len = 1;
            let mut detached = popped;
            detached.machine.next.machine.machine.values = [None; 2];
            detached.machine.next.machine.machine.values_len = 0;
            detached.machine.next.machine.machine.held = Some(value);
            let mut endpoint = detached;
            endpoint.machine.next.machine.machine.held = None;
            endpoint.machine.next.local_state = FirstNextSlot::Available(value);
            endpoint.publication = Some(publication);
            let gate = Some(CalleeGate {
                kind: NextGate::Storage,
                prospective: storage,
            });
            for (actual, phase, before, after, expected_gate) in [
                (pop, PopCommit, start, popped, None),
                (take, TakeValue, popped, detached, None),
                (cut, ReservePublication, detached, detached, gate),
                (publish, PublishLocal, detached, endpoint, None),
            ] {
                assert_eq!(actual.task, commit);
                assert_eq!(actual.origin, destination.origin);
                assert_eq!((actual.phase, actual.gate), (phase, expected_gate));
                assert_eq!((actual.before, actual.after), (before, after));
            }
            completed = true;
            owner.fail(cutoff.clone());
        }
        CandidateFault::Backedge(_) => panic!("caller Drive resumed in the bounded Commit proof"),
        _ => (),
    });
    assert!(completed);
    assert_eq!(result, Err(cutoff.clone()));
    drop(admitted);
    assert_eq!(owner.finish_closed(), Err(cutoff));
    assert_eq!(retained.attempt_storage_snapshot().0, 0);
}

#[test]
fn first_scalar_commit_machine_corruptions_fail_in_the_intended_phase() {
    type Edit = fn(&mut ScalarCommitRow);
    let cases: &[(usize, &str, Edit)] = &[
        (0, "Commit task frame", |row| row.task.frame ^= 1),
        (0, "Commit origin", |row| row.origin.span.start += 1),
        (0, "early value consumption", |row| {
            let machine = &mut row.after.machine.next.machine.machine;
            machine.values[0] = None;
            machine.values_len = 0;
        }),
        (0, "early Drive execution", |row| {
            let machine = &mut row.after.machine.next.machine.machine;
            machine.queue[0] = None;
            machine.queue_len = 0;
        }),
        (1, "another attempt takes the source", |row| {
            row.task.attempt_id ^= 1
        }),
        (1, "source lost at physical value pop", |row| {
            row.after.machine.next.machine.machine.held = None;
        }),
        (2, "missing publication cut", |row| row.gate = None),
        (2, "false publication growth", |row| {
            row.gate.as_mut().unwrap().prospective += 64
        }),
        (2, "availability at the storage cut", |row| {
            row.after.machine.next.local_state =
                FirstNextSlot::Available(row.before.machine.next.machine.machine.held.unwrap());
        }),
        (3, "incorrect publication occurrence", |row| {
            row.after.publication.as_mut().unwrap().occurrence += 1;
        }),
        (3, "equal value with wrong publication type", |row| {
            let publication = row.after.publication.as_mut().unwrap();
            let CalleeValue::Range(mut ty, value) = publication.value else {
                unreachable!();
            };
            ty.0 ^= 1;
            publication.value = CalleeValue::Range(ty, value);
        }),
        (3, "unpublished local at completion", |row| {
            row.after.machine.next.local_state = FirstNextSlot::Uninitialized;
        }),
        (3, "detached source survives completion", |row| {
            row.after.machine.next.machine.machine.held =
                row.before.machine.next.machine.machine.held;
        }),
    ];
    let run = |index, label, edit: Edit| {
        let retained = request(FunctionId(2));
        let owner = retained.begin_attempt(WORK, STORAGE).unwrap();
        let admitted = super::super::super::admit::admit_accounted(&owner).unwrap();
        let mut before = None;
        let expected = ExecutionError::integrity("N1 independent scalar Commit destination");
        let result = lower_accounted_with(&admitted, |hook| match hook {
            CandidateFault::FirstScalarCommitRows(mut rows) => {
                assert_eq!(rows.len(), 4);
                before = Some(owner.remaining().0);
                edit(&mut rows[index]);
            }
            CandidateFault::FirstScalarCommitChecked(_) => {
                panic!("corrupted Commit reached the checked custody endpoint: {label}");
            }
            CandidateFault::Backedge(_) => panic!("corrupted Commit reached Drive: {label}"),
            _ => (),
        });
        assert_eq!(result, Err(expected.clone()), "{label}");
        let after = owner.remaining();
        let consumed = before.unwrap() - after.0;
        let retry = lower_accounted_with(&admitted, |_| panic!("rejected Commit resumed: {label}"));
        assert_eq!(retry, Err(expected.clone()), "{label}");
        assert_eq!(owner.remaining(), after, "{label}");
        drop(admitted);
        assert_eq!(owner.finish_closed(), Err(expected), "{label}");
        assert_eq!(retained.attempt_storage_snapshot().0, 0, "{label}");
        consumed
    };
    let sentinels = [0, 1, 2, 3].map(|index| {
        run(index, "phase-only sentinel", |row| {
            row.phase = match row.phase {
                ScalarCommitPhase::PopCommit => ScalarCommitPhase::TakeValue,
                _ => ScalarCommitPhase::PopCommit,
            }
        })
    });
    assert!(sentinels.windows(2).all(|pair| pair[0] < pair[1]));
    for &(phase, label, edit) in cases {
        let cost = run(phase, label, edit);
        assert!(sentinels[phase] <= cost, "rejected before phase: {label}");
        if let Some(next_phase) = sentinels.get(phase + 1) {
            assert!(cost < *next_phase, "rejected after phase: {label}");
        }
    }
}
