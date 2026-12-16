use super::{
    lower_accounted_with, request, CandidateFault, ExecutionError, FunctionId, STORAGE, WORK,
};
use crate::{
    execution::{
        contract::Role,
        native::{
            accounted_machine_callee::{CalleeGate, CalleeValue},
            accounted_machine_first_backedge::{
                BackedgePhase as Phase, BackedgeRow, BackedgeState, RootReturnState,
            },
            accounted_machine_first_next::FirstNextSlot,
            accounted_machine_loop_entry::LoopEntryState,
            accounted_machine_next::{NextGate, NextPayload, NextTask, NextTaskKind},
            admit::admit_accounted,
        },
    },
    hir::ExprKind,
    mir::{BasicBlockId, Origin, OriginKind, Statement, Terminator},
};

fn context(state: &BackedgeState) -> &LoopEntryState {
    &state.commit.machine.next.machine
}

fn context_mut(state: &mut BackedgeState) -> &mut LoopEntryState {
    &mut state.commit.machine.next.machine
}

#[test]
fn first_true_goto_checks_original_successor_with_zero_work_cutoff() {
    fn check(work: usize, require_zero_work: bool) -> usize {
        let retained = request(FunctionId(2));
        let attempt = retained.begin_attempt(work, STORAGE).unwrap();
        let admitted = admit_accounted(&attempt).unwrap();
        let contract = admitted.contract();
        let executable = contract.executable;
        let root = attempt.root();
        let original = executable.function(root).unwrap();
        let entry = original.block(original.entry());
        let Terminator::Goto { target: header } = entry.terminator() else {
            panic!("missing original loop header");
        };
        let Terminator::Branch {
            then_target: body, ..
        } = original.block(*header).terminator()
        else {
            panic!("missing original loop body");
        };
        let body_block = original.block(*body);
        let [Statement::Let {
            local: next,
            span: next_span,
            ..
        }] = body_block.statements()
        else {
            panic!("missing original next binding");
        };
        let Terminator::Branch {
            then_target: arm,
            else_target,
            ..
        } = body_block.terminator()
        else {
            panic!("missing original inner Branch");
        };
        let arm_block = original.block(*arm);
        let [Statement::CopyFieldAssign {
            record,
            field,
            span,
            value,
            ..
        }] = arm_block.statements()
        else {
            panic!("missing original true assignment");
        };
        assert_eq!(value.kind, ExprKind::Local(*next));
        let Terminator::Goto { target: join } = arm_block.terminator() else {
            panic!("missing original true-arm Goto");
        };
        assert_eq!(
            original.block(*else_target).terminator(),
            &Terminator::Goto { target: *join },
        );
        assert_eq!((*arm, *join), (BasicBlockId(4), BasicBlockId(6)));
        let assignment = Origin {
            span: *span,
            kind: OriginKind::Statement,
        };
        let goto = executable.origin(root, *arm).unwrap();
        assert_eq!(goto.kind, OriginKind::If);
        assert_eq!(goto, executable.origin(root, *body).unwrap());
        let assignment_count = arm_block.statements().len();
        let cursor = u8::try_from(assignment_count).unwrap();

        let operation = |block, statement, role, origin| {
            let mut sites = contract.sites().iter().filter(|site| {
                (
                    site.function,
                    site.block,
                    site.statement,
                    site.role,
                    site.origin,
                ) == (root, block, statement, role, origin)
            });
            let ordinal = sites
                .next()
                .expect("missing original Contract site")
                .ordinal;
            assert!(sites.next().is_none(), "ambiguous original Contract site");
            ordinal + 1
        };
        let drive = |operation, origin| NextTask {
            request_id: attempt.request_identity(),
            attempt_id: attempt.identity(),
            root,
            kind: NextTaskKind::Drive,
            frame: 0,
            operation: u32::try_from(operation).unwrap(),
            nominal_ordinal: None,
            origin,
            expression: None,
            depth: 0,
            payload: NextPayload::None,
        };
        let incoming = drive(operation(*arm, 0, Role::Statement, *span), *span);
        let outgoing = drive(
            operation(*arm, assignment_count, Role::Terminator, goto.span),
            goto.span,
        );
        assert_eq!((incoming.operation, outgoing.operation), (17, 19));
        let fields = &executable.program.fields();
        let range = fields[field.0].range_type().unwrap();
        let next_value = CalleeValue::Range(range, 13);
        let cutoff = ExecutionError::integrity("N1 first true Goto test cutoff");
        let mut checked_assignment = None;
        let mut checked_work = None;

        let result = lower_accounted_with(&admitted, |fault| match fault {
            CandidateFault::FirstTrueAssignmentChecked(rows) => {
                assert!(checked_assignment
                    .replace(rows.last().unwrap().after)
                    .is_none());
            }
            CandidateFault::FirstTrueGotoChecked(rows) => {
                let initial = checked_assignment.expect("assignment checkpoint not reached");
                let original_context = context(&initial);
                let machine = &original_context.machine;
                let publication = initial.commit.publication.unwrap();
                assert_eq!(
                    (
                        publication.request_id,
                        publication.attempt_id,
                        publication.root,
                        publication.frame
                    ),
                    (incoming.request_id, incoming.attempt_id, root, 0),
                );
                assert_eq!(
                    (
                        publication.local,
                        publication.block,
                        publication.operation,
                        publication.occurrence
                    ),
                    (
                        *next,
                        *body,
                        operation(*body, 0, Role::Statement, *next_span),
                        1
                    ),
                );
                assert_eq!(
                    publication.origin,
                    Origin {
                        span: *next_span,
                        kind: OriginKind::Statement
                    },
                );
                assert_eq!(publication.value, next_value);
                assert_eq!(initial.commit.machine.next.local, *next);
                assert_eq!(
                    initial.commit.machine.next.local_state,
                    FirstNextSlot::Available(next_value)
                );
                assert_eq!(initial.commit.machine.frame, None);
                assert!(!initial.commit.machine.argument_completion);
                assert_eq!(initial.root_return, RootReturnState::Live);
                assert_eq!(original_context.block, *arm);
                assert_eq!(
                    (
                        original_context.predicate,
                        original_context.pending_predicate
                    ),
                    (None, None)
                );
                assert_eq!(
                    (machine.statement_cursor, machine.steps, machine.storage),
                    (cursor, 27, 1264)
                );
                assert_eq!((machine.frame_count, machine.slot_count), (1, 2));
                assert_eq!(
                    (
                        machine.frame_capacity,
                        machine.slot_capacity,
                        machine.queue_capacity,
                        machine.values_capacity
                    ),
                    (2, 2, 6, 2),
                );
                assert_eq!(machine.queue_len, 1);
                assert_eq!(
                    machine.queue,
                    [Some(incoming), None, None, None, None, None]
                );
                assert_eq!(
                    (
                        machine.values_len,
                        machine.values,
                        machine.held,
                        machine.left_operand
                    ),
                    (0, [None; 2], None, None),
                );
                let CalleeValue::Record(record_id, record_fields) = original_context.slot_value
                else {
                    panic!("missing retained state");
                };
                assert_eq!(record_id, *record);
                let [x, left] = executable.program.records()[record.0].fields.as_slice() else {
                    panic!("unexpected State fields");
                };
                assert_eq!(
                    (*x, fields[x.0].name.as_str(), fields[left.0].name.as_str()),
                    (*field, "x", "left")
                );
                assert!(record_fields.contains(&(*x, range, 13)));
                assert!(record_fields.contains(&(*left, fields[left.0].range_type().unwrap(), 64)));

                let mut popped = initial;
                let queue = &mut context_mut(&mut popped).machine;
                queue.queue = [None; 6];
                queue.queue_len = 0;
                let mut charged = popped;
                let steps = machine.steps + contract.schema().fuel_unit();
                assert_eq!(steps, 28);
                context_mut(&mut charged).machine.steps = steps;
                let mut joined = charged;
                let join_context = context_mut(&mut joined);
                join_context.block = *join;
                join_context.machine.statement_cursor = 0;
                let mut queued = joined;
                let queue = &mut context_mut(&mut queued).machine;
                queue.queue[0] = Some(outgoing);
                queue.queue_len = 1;

                let fuel = Some(CalleeGate {
                    kind: NextGate::Fuel,
                    prospective: steps,
                });
                let expected = [
                    (Phase::PopTask, assignment, initial, popped, None),
                    (Phase::Fuel, goto, popped, charged, fuel),
                    (Phase::FollowGoto, goto, charged, joined, None),
                    (Phase::QueueTask, goto, joined, queued, None),
                ];
                assert_eq!(rows.len(), expected.len());
                for (row, (phase, origin, before, after, gate)) in rows.iter().zip(expected) {
                    assert_eq!(
                        (row.phase, row.task, row.origin, row.before, row.after, row.gate),
                        (phase, incoming, origin, before, after, gate),
                    );
                }
                assert!(checked_work.replace(attempt.remaining().0).is_none());
                attempt.fail(cutoff.clone());
            }
            CandidateFault::Backedge(_) => panic!("Goto-only control crossed into joined work"),
            _ => (),
        });
        assert_eq!(result, Err(cutoff.clone()));
        let remaining = checked_work.expect("Goto enqueue not reached");
        assert_eq!(attempt.remaining().0, remaining);
        if require_zero_work {
            assert_eq!(remaining, 0);
        }
        let budget = attempt.remaining();
        let retry = lower_accounted_with(&admitted, |_| panic!("checked Goto resumed"));
        assert_eq!(retry, Err(cutoff.clone()));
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
fn first_true_goto_rejects_exact_row_corruptions() {
    type Edit = fn(&mut BackedgeRow);
    let cases: &[(&str, usize, Edit)] = &[
        ("select Commit in place of Drive", 0, |row| {
            row.task.kind = NextTaskKind::Commit
        }),
        ("use another operation as incoming owner", 0, |row| {
            row.task.operation ^= 1
        }),
        ("use another attempt's incoming task", 0, |row| {
            row.task.attempt_id ^= 1
        }),
        ("claim the wrong incoming origin", 0, |row| {
            row.origin.span.start ^= 1
        }),
        ("retain the selected Drive", 0, |row| row.after = row.before),
        ("charge the incoming origin instead of the Goto", 1, |row| {
            row.origin = Origin {
                span: row.task.origin,
                kind: OriginKind::Statement,
            };
        }),
        ("claim a storage cut", 1, |row| {
            row.gate.as_mut().unwrap().kind = NextGate::Storage
        }),
        ("charge another fuel amount", 1, |row| {
            row.gate.as_mut().unwrap().prospective += 1
        }),
        ("jump before charging fuel", 1, |row| {
            context_mut(&mut row.after).block = BasicBlockId(6)
        }),
        ("select a different Goto target", 2, |row| {
            context_mut(&mut row.after).block.0 ^= 1
        }),
        ("keep the incoming cursor at the join", 2, |row| {
            context_mut(&mut row.after).machine.statement_cursor = 1;
        }),
        ("claim a task-capacity increase", 2, |row| {
            context_mut(&mut row.after).machine.queue_capacity += 1
        }),
        ("lose the retained record", 2, |row| {
            context_mut(&mut row.after).slot_value = CalleeValue::Raw(0)
        }),
        ("consume the retained LOCAL", 2, |row| {
            row.after.commit.machine.next.local_state = FirstNextSlot::Absent
        }),
        (
            "replace LOCAL publication with a later generation",
            2,
            |row| {
                row.after.commit.publication.as_mut().unwrap().occurrence += 1;
            },
        ),
        ("skip the Goto-owned enqueue", 3, |row| {
            row.after = row.before
        }),
        ("queue the incoming Drive", 3, |row| {
            context_mut(&mut row.after).machine.queue[0] = Some(row.task)
        }),
        ("queue a different Goto origin", 3, |row| {
            context_mut(&mut row.after).machine.queue[0]
                .as_mut()
                .unwrap()
                .origin
                .start ^= 1;
        }),
        ("queue a second Drive", 3, |row| {
            let machine = &mut context_mut(&mut row.after).machine;
            machine.queue[1] = machine.queue[0];
            machine.queue_len += 1;
        }),
        ("retain a predicate", 3, |row| {
            context_mut(&mut row.after).pending_predicate = Some(true)
        }),
        ("charge joined work", 3, |row| {
            context_mut(&mut row.after).machine.steps += 1
        }),
        ("advance into joined work", 3, |row| {
            context_mut(&mut row.after).machine.statement_cursor += 1
        }),
    ];
    for (label, index, edit) in cases {
        let retained = request(FunctionId(2));
        let attempt = retained.begin_attempt(WORK, STORAGE).unwrap();
        let admitted = admit_accounted(&attempt).unwrap();
        let mut mutated = false;
        let result = lower_accounted_with(&admitted, |fault| match fault {
            CandidateFault::FirstTrueGotoRows(rows) => {
                assert_eq!(rows.len(), 4);
                assert!(!std::mem::replace(&mut mutated, true));
                let original = rows[*index];
                edit(&mut rows[*index]);
                assert_ne!(rows[*index], original, "{label}");
            }
            CandidateFault::FirstTrueGotoChecked(_) => panic!("Goto checker admitted {label}"),
            CandidateFault::Backedge(_) => panic!("corrupted Goto crossed into joined work"),
            _ => (),
        });
        assert!(mutated, "{label}");
        let failure = ExecutionError::integrity("N1 original compute first backedge");
        assert_eq!(result, Err(failure.clone()), "{label}");
        let remaining = attempt.remaining();
        let retry = lower_accounted_with(&admitted, |_| panic!("rejected Goto resumed"));
        assert_eq!(retry, Err(failure.clone()), "{label}");
        assert_eq!(attempt.remaining(), remaining, "{label}");
        drop(admitted);
        assert_eq!(attempt.finish_closed(), Err(failure), "{label}");
        assert_eq!(retained.attempt_storage_snapshot().0, 0, "{label}");
    }
}
