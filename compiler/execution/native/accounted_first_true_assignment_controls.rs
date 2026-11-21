use super::{
    lower_accounted_with, request, CandidateFault, ExecutionError, FunctionId, STORAGE, WORK,
};
use crate::execution::native::{
    accounted_machine_callee::{CalleeGate, CalleeState, CalleeValue},
    accounted_machine_first_backedge::{
        BackedgePhase as Phase, BackedgeRow, BackedgeState, RootReturnState,
    },
    accounted_machine_first_next::FirstNextSlot,
    accounted_machine_loop_entry::LoopEntryState,
    accounted_machine_next::{NextGate, NextPayload, NextTaskKind},
    admit::admit_accounted,
};
use crate::{
    hir::{ExprKind, ExprType, FieldId, RangeTypeId, ValueType},
    mir::{Origin, OriginKind, Statement, Terminator},
};

fn context(state: &BackedgeState) -> &LoopEntryState {
    &state.commit.machine.next.machine
}

fn context_mut(state: &mut BackedgeState) -> &mut LoopEntryState {
    &mut state.commit.machine.next.machine
}

fn machine(state: &mut BackedgeState) -> &mut CalleeState {
    &mut context_mut(state).machine
}

fn set_field(state: &mut BackedgeState, field: FieldId, value: i64) {
    let CalleeValue::Record(_, fields) = &mut context_mut(state).slot_value else {
        unreachable!()
    };
    fields.iter_mut().find(|entry| entry.0 == field).unwrap().2 = value;
}

#[test]
fn first_true_assignment_checks_commit_with_zero_work_cutoff() {
    fn check(work: usize, require_zero_work: bool) -> usize {
        let retained = request(FunctionId(2));
        let attempt = retained.begin_attempt(work, STORAGE).unwrap();
        let admitted = admit_accounted(&attempt).unwrap();
        let executable = admitted.contract().executable;
        let original = executable.function(attempt.root()).unwrap();
        let entry = original.block(original.entry());
        let [Statement::Let {
            local: state_local, ..
        }] = entry.statements()
        else {
            panic!("missing original record binding");
        };
        let Terminator::Goto { target: header } = entry.terminator() else {
            panic!("missing original loop header");
        };
        let Terminator::Branch {
            then_target: body, ..
        } = original.block(*header).terminator()
        else {
            panic!("missing original loop branch");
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
        let Terminator::Branch { then_target, .. } = body_block.terminator() else {
            panic!("missing original inner branch");
        };
        let [Statement::CopyFieldAssign {
            owner,
            record,
            field,
            value,
            span,
            ..
        }] = original.block(*then_target).statements()
        else {
            panic!("missing original true assignment");
        };
        assert_eq!(owner, state_local);
        let definition = &executable.program.locals()[owner.0];
        assert!(definition.mutable);
        assert_eq!(definition.ty, ValueType::Record(*record));
        let ExprKind::Local(source) = value.kind else {
            panic!("missing original RHS LOCAL")
        };
        assert_eq!(source, *next);
        let destination = &executable.program.fields()[field.0];
        assert_eq!(
            (destination.record, destination.name.as_str()),
            (*record, "x")
        );
        let range = destination.range_type().unwrap();
        assert_eq!(value.ty, ExprType::Range(range));
        let other = executable.program.records()[record.0]
            .fields
            .iter()
            .find(|id| **id != *field)
            .unwrap();
        let other_definition = &executable.program.fields()[other.0];
        assert_eq!(other_definition.name, "left");
        let other_range = other_definition.range_type().unwrap();
        let next_value = CalleeValue::Range(range, 13);
        let branch_origin = executable.origin(attempt.root(), *body).unwrap();
        let assignment_origin = Origin {
            span: *span,
            kind: OriginKind::Statement,
        };
        let cutoff = ExecutionError::integrity("N1 first true assignment test cutoff");
        let mut checked_work = None;

        let result = lower_accounted_with(&admitted, |fault| match fault {
            CandidateFault::FirstTrueAssignmentChecked(rows) => {
                assert_eq!(
                    rows.iter().map(|row| row.phase).collect::<Vec<_>>(),
                    [
                        Phase::PopTask,
                        Phase::Fuel,
                        Phase::AdvanceCursor,
                        Phase::QueueTask,
                        Phase::QueueTask,
                        Phase::QueueTask,
                        Phase::PopTask,
                        Phase::Fuel,
                        Phase::Depth,
                        Phase::CopyValue,
                        Phase::PublishValue,
                        Phase::PopTask,
                        Phase::TakeCommit,
                        Phase::ReserveCommit,
                        Phase::PublishField,
                    ]
                );
                let initial = &rows[0].before;
                let initial_context = context(initial);
                let publication = initial.commit.publication.unwrap();
                assert_eq!(publication.local, *next);
                assert_eq!(publication.occurrence, 1);
                assert_eq!(publication.origin.span, *next_span);
                assert_eq!(publication.block, *body);
                assert_eq!(publication.value, next_value);
                let incoming = rows[0].task;
                assert_eq!(incoming.kind, NextTaskKind::Drive);
                assert_eq!(incoming.origin, branch_origin.span);
                assert_eq!(rows[0].origin, branch_origin);
                assert_eq!(initial_context.block, *then_target);
                assert_eq!(initial_context.machine.statement_cursor, 0);
                assert_eq!(
                    initial_context.machine.queue,
                    [Some(incoming), None, None, None, None, None]
                );
                assert_eq!(context(&rows[0].after).machine.queue, [None; 6]);
                assert_eq!(rows[1].task, incoming);
                assert_eq!(rows[1].origin, assignment_origin);
                assert_eq!(context(&rows[1].after).machine.statement_cursor, 0);
                assert_eq!(context(&rows[2].after).machine.statement_cursor, 1);

                let continuing = context(&rows[3].after).machine.queue[0].unwrap();
                let commit = context(&rows[4].after).machine.queue[1].unwrap();
                let rhs = context(&rows[5].after).machine.queue[2].unwrap();
                assert_eq!(continuing.kind, NextTaskKind::Drive);
                assert_eq!(continuing.payload, NextPayload::None);
                assert_ne!(continuing.operation, incoming.operation);
                assert_eq!(continuing.origin, *span);
                assert_eq!(commit.operation, continuing.operation);
                assert_eq!(commit.kind, NextTaskKind::Commit);
                assert_eq!(
                    commit.payload,
                    NextPayload::CommitField {
                        frame: 0,
                        local: *owner,
                        record: *record,
                        field: *field,
                        block: *then_target,
                        statement: 0,
                    }
                );
                assert_eq!(
                    (rhs.kind, rhs.expression, rhs.depth),
                    (NextTaskKind::Eval, Some(value.span), 1)
                );
                assert_eq!(rows[6].task, rhs);
                for row in &rows[11..] {
                    assert_eq!(row.task, commit);
                }
                for task in [incoming, continuing, commit, rhs] {
                    assert_eq!(
                        (task.request_id, task.attempt_id, task.root, task.frame),
                        (
                            attempt.request_identity(),
                            attempt.identity(),
                            attempt.root(),
                            0
                        )
                    );
                }

                for (index, before) in [(1, 25), (7, 26)] {
                    let row = &rows[index];
                    assert_eq!(context(&row.before).machine.steps, before);
                    assert_eq!(context(&row.after).machine.steps, before + 1);
                    assert_eq!(
                        row.gate,
                        Some(CalleeGate {
                            kind: NextGate::Fuel,
                            prospective: before + 1
                        })
                    );
                }
                assert_eq!(
                    rows[8].gate,
                    Some(CalleeGate {
                        kind: NextGate::ExpressionDepth,
                        prospective: 1
                    })
                );
                for index in [10, 13] {
                    assert_eq!(
                        rows[index].gate,
                        Some(CalleeGate {
                            kind: NextGate::Storage,
                            prospective: 1264
                        })
                    );
                }
                assert_eq!(context(&rows[9].after).machine.held, Some(next_value));
                assert_eq!(
                    context(&rows[10].after).machine.values,
                    [Some(next_value), None]
                );
                assert_eq!(context(&rows[10].after).machine.held, None);
                assert_eq!(context(&rows[12].after).machine.values, [None; 2]);
                assert_eq!(context(&rows[12].after).machine.held, Some(next_value));
                assert_eq!(rows[13].before, rows[13].after);
                assert_eq!(
                    context(&rows[13].after).slot_value,
                    initial_context.slot_value
                );
                assert_eq!(
                    context(&rows[14].before).slot_value,
                    initial_context.slot_value
                );

                let endpoint = context(&rows[14].after);
                let (CalleeValue::Record(old, old_fields), CalleeValue::Record(new, new_fields)) =
                    (initial_context.slot_value, endpoint.slot_value)
                else {
                    panic!("caller record was consumed")
                };
                assert_eq!((old, new), (*record, *record));
                for ((old_field, old_type, old_value), (new_field, new_type, new_value)) in
                    old_fields.into_iter().zip(new_fields)
                {
                    assert_eq!((new_field, new_type), (old_field, old_type));
                    if old_field == *field {
                        assert_eq!((old_type, old_value, new_value), (range, 10, 13));
                    } else {
                        assert_eq!(
                            (old_field, old_type, old_value, new_value),
                            (*other, other_range, 64, 64)
                        );
                    }
                }
                let final_machine = &endpoint.machine;
                assert_eq!(endpoint.block, *then_target);
                assert_eq!(final_machine.statement_cursor, 1);
                assert_eq!((final_machine.steps, final_machine.storage), (27, 1264));
                assert_eq!((final_machine.queue_len, final_machine.values_len), (1, 0));
                assert_eq!(
                    final_machine.queue,
                    [Some(continuing), None, None, None, None, None]
                );
                assert_eq!(final_machine.values, [None; 2]);
                assert_eq!(
                    (final_machine.held, final_machine.left_operand),
                    (None, None)
                );
                for row in rows {
                    for state in [&row.before, &row.after] {
                        assert_eq!(state.commit.publication, Some(publication));
                        assert_eq!(
                            state.commit.machine.next.local_state,
                            FirstNextSlot::Available(next_value)
                        );
                        assert_eq!(state.commit.machine.frame, None);
                        assert!(!state.commit.machine.argument_completion);
                        assert_eq!(state.root_return, RootReturnState::Live);
                        let state = context(state);
                        assert_eq!((state.predicate, state.pending_predicate), (None, None));
                        assert_eq!(state.machine.frame_count, 1);
                    }
                }
                assert!(checked_work.replace(attempt.remaining().0).is_none());
                attempt.fail(cutoff.clone());
            }
            CandidateFault::Backedge(_) => {
                panic!("assignment-only control crossed into inherited Goto")
            }
            _ => (),
        });
        assert_eq!(result, Err(cutoff.clone()));
        let remaining = checked_work.unwrap();
        assert_eq!(attempt.remaining().0, remaining);
        if require_zero_work {
            assert_eq!(remaining, 0);
        }
        let budget = attempt.remaining();
        let retry = lower_accounted_with(&admitted, |_| panic!("committed assignment resumed"));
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
fn first_true_assignment_rejects_exact_row_corruptions() {
    type Edit = fn(&mut BackedgeRow);
    let cases: &[(&str, usize, &str, Edit)] = &[
        ("wrong incoming Drive kind", 0, "task", |row| {
            row.task.kind = NextTaskKind::Eval
        }),
        ("wrong incoming Drive operation", 0, "task", |row| {
            row.task.operation ^= 1
        }),
        ("wrong incoming Drive origin", 0, "task", |row| {
            row.task.origin.start ^= 1
        }),
        ("wrong incoming Drive frame", 0, "task", |row| {
            row.task.frame = 2
        }),
        ("wrong incoming Drive attempt", 0, "task", |row| {
            row.task.attempt_id ^= 1
        }),
        ("wrong incoming Drive request", 0, "task", |row| {
            row.task.request_id ^= 1
        }),
        ("wrong incoming Drive root", 0, "task", |row| {
            row.task.root = FunctionId(3)
        }),
        ("wrong retained Drive", 0, "before.queue[0]", |row| {
            machine(&mut row.before).queue[0]
                .as_mut()
                .unwrap()
                .operation ^= 1
        }),
        ("wrong incoming block", 0, "before.control", |row| {
            context_mut(&mut row.before).block.0 ^= 1
        }),
        ("wrong incoming cursor", 0, "before.cursor", |row| {
            machine(&mut row.before).statement_cursor = 1
        }),
        ("omit assignment selection", 0, "phase", |row| {
            row.phase = Phase::AdvanceCursor
        }),
        ("wrong assignment origin", 1, "origin", |row| {
            row.origin.span.start ^= 1
        }),
        ("wrong assignment fuel cut", 1, "gate", |row| {
            row.gate.as_mut().unwrap().prospective += 1
        }),
        (
            "advance cursor during denied fuel",
            1,
            "after.cursor",
            |row| machine(&mut row.after).statement_cursor = 1,
        ),
        ("leave cursor at assignment", 2, "after.cursor", |row| {
            machine(&mut row.after).statement_cursor = 0
        }),
        (
            "wrong assignment statement operation",
            3,
            "after.queue[0]",
            |row| machine(&mut row.after).queue[0].as_mut().unwrap().operation ^= 1,
        ),
        ("wrong destination LOCAL", 4, "after.queue[1]", |row| {
            let source = row.after.commit.publication.unwrap().local;
            let NextPayload::CommitField { local, .. } =
                &mut machine(&mut row.after).queue[1].as_mut().unwrap().payload
            else {
                unreachable!()
            };
            *local = source;
        }),
        (
            "substitute state.left destination",
            4,
            "after.queue[1]",
            |row| {
                let NextPayload::CommitField { field, .. } =
                    &mut machine(&mut row.after).queue[1].as_mut().unwrap().payload
                else {
                    unreachable!()
                };
                *field = FieldId(1);
            },
        ),
        ("wrong destination record", 4, "after.queue[1]", |row| {
            let NextPayload::CommitField { record, .. } =
                &mut machine(&mut row.after).queue[1].as_mut().unwrap().payload
            else {
                unreachable!()
            };
            record.0 ^= 1;
        }),
        ("schedule Commit as the RHS", 5, "after.queue[2]", |row| {
            let queue = &mut machine(&mut row.after).queue;
            queue[2] = queue[1];
        }),
        (
            "wrong source LOCAL evaluation operation",
            6,
            "task",
            |row| row.task.operation ^= 1,
        ),
        ("wrong source LOCAL evaluation span", 6, "task", |row| {
            row.task.expression.as_mut().unwrap().start ^= 1
        }),
        ("wrong RHS fuel cut", 7, "gate", |row| {
            row.gate.as_mut().unwrap().prospective += 1
        }),
        ("wrong RHS expression depth", 8, "gate", |row| {
            row.gate.as_mut().unwrap().prospective = 2
        }),
        (
            "wrong source LOCAL with equal value",
            9,
            "after.publication",
            |row| row.after.commit.publication.as_mut().unwrap().local.0 ^= 1,
        ),
        (
            "stale source generation from wrong Let",
            9,
            "after.publication",
            |row| row.after.commit.publication.as_mut().unwrap().operation ^= 1,
        ),
        (
            "crossed source generation from wrong attempt",
            9,
            "after.publication",
            |row| row.after.commit.publication.as_mut().unwrap().attempt_id ^= 1,
        ),
        ("wrong source occurrence", 9, "after.publication", |row| {
            row.after.commit.publication.as_mut().unwrap().occurrence = 2
        }),
        ("wrong copied nominal type", 9, "after.held", |row| {
            machine(&mut row.after).held = Some(CalleeValue::Range(RangeTypeId(1), 13))
        }),
        ("wrong copied runtime type", 9, "after.held", |row| {
            machine(&mut row.after).held = Some(CalleeValue::Raw(13))
        }),
        ("wrong copied source bits", 9, "after.held", |row| {
            machine(&mut row.after).held = Some(CalleeValue::Range(RangeTypeId(0), 12))
        }),
        ("Move substituted for LOCAL Copy", 9, "phase", |row| {
            row.phase = Phase::MoveRootRecord
        }),
        (
            "premature source vacancy after read",
            9,
            "after.local_state",
            |row| row.after.commit.machine.next.local_state = FirstNextSlot::Absent,
        ),
        ("omit source read", 9, "phase", |row| {
            row.phase = Phase::PublishValue
        }),
        ("duplicate source read", 10, "phase", |row| {
            row.phase = Phase::CopyValue
        }),
        ("omit RHS publication", 10, "after.values[0]", |row| {
            machine(&mut row.after).values[0] = None
        }),
        ("duplicate RHS publication", 11, "phase", |row| {
            row.phase = Phase::PublishValue
        }),
        (
            "merge distinct zero-growth storage boundaries",
            10,
            "phase",
            |row| row.phase = Phase::ReserveCommit,
        ),
        ("wrong RHS publication storage cut", 10, "gate", |row| {
            row.gate.as_mut().unwrap().prospective += 1
        }),
        (
            "mutation before Commit selection",
            10,
            "after.slot_value",
            |row| set_field(&mut row.after, FieldId(0), 13),
        ),
        ("omit Commit selection", 11, "phase", |row| {
            row.phase = Phase::TakeCommit
        }),
        ("duplicate Commit selection", 12, "phase", |row| {
            row.phase = Phase::PopTask
        }),
        ("delay Commit selection", 11, "phase", |row| {
            row.phase = Phase::QueueSelectedDrive
        }),
        (
            "select following Drive instead of Commit",
            11,
            "task",
            |row| row.task.kind = NextTaskKind::Drive,
        ),
        ("Commit takes unrelated value", 12, "after.held", |row| {
            machine(&mut row.after).held = Some(CalleeValue::Range(RangeTypeId(0), 10))
        }),
        (
            "Commit still has a second operand copy",
            12,
            "after.values[0]",
            |row| machine(&mut row.after).values[0] = machine(&mut row.after).held,
        ),
        ("omit destination lookup cut", 13, "gate", |row| {
            row.gate = None
        }),
        ("wrong destination lookup cost", 13, "gate", |row| {
            row.gate.as_mut().unwrap().prospective += 1
        }),
        (
            "record mutation at denied destination cut",
            13,
            "after.slot_value",
            |row| set_field(&mut row.after, FieldId(0), 13),
        ),
        (
            "reorder destination mutation before lookup",
            13,
            "phase",
            |row| row.phase = Phase::PublishField,
        ),
        (
            "wrong record state before Commit publication",
            14,
            "before.slot_value",
            |row| set_field(&mut row.before, FieldId(0), 11),
        ),
        ("missing field mutation", 14, "after.slot_value", |row| {
            set_field(&mut row.after, FieldId(0), 10)
        }),
        ("wrong field mutation bits", 14, "after.slot_value", |row| {
            set_field(&mut row.after, FieldId(0), 12)
        }),
        ("mutate state.left", 14, "after.slot_value", |row| {
            set_field(&mut row.after, FieldId(1), 63)
        }),
        (
            "fail to preserve next after Commit",
            14,
            "after.local_state",
            |row| row.after.commit.machine.next.local_state = FirstNextSlot::Absent,
        ),
        ("retain temporary RHS value", 14, "after.values[0]", |row| {
            machine(&mut row.after).values[0] = machine(&mut row.before).held
        }),
        ("retain held RHS value", 14, "after.held", |row| {
            machine(&mut row.after).held = machine(&mut row.before).held
        }),
        ("retain detached operand", 14, "after.held", |row| {
            machine(&mut row.after).left_operand = machine(&mut row.before).held
        }),
        (
            "retain consumed Branch predicate",
            14,
            "after.control",
            |row| context_mut(&mut row.after).pending_predicate = Some(true),
        ),
        (
            "retain callee argument temporary",
            14,
            "after.argument_completion",
            |row| row.after.commit.machine.argument_completion = true,
        ),
        ("wrong post-Commit cursor", 14, "after.cursor", |row| {
            machine(&mut row.after).statement_cursor = 0
        }),
        (
            "wrong post-Commit continuation",
            14,
            "after.queue[0]",
            |row| machine(&mut row.after).queue[0].as_mut().unwrap().operation ^= 1,
        ),
        ("premature continuation pop", 14, "after.queue[0]", |row| {
            machine(&mut row.after).queue[0] = None
        }),
        (
            "duplicate pending continuation",
            14,
            "after.queue[1]",
            |row| {
                let queue = &mut machine(&mut row.after).queue;
                queue[1] = queue[0];
            },
        ),
        ("follow later Goto", 14, "phase", |row| {
            row.phase = Phase::FollowGoto
        }),
        ("charge following work early", 14, "after.meters", |row| {
            machine(&mut row.after).steps += 1
        }),
        ("transition to another block", 14, "after.control", |row| {
            context_mut(&mut row.after).block.0 ^= 1
        }),
    ];
    for (label, index, selector, edit) in cases {
        let retained = request(FunctionId(2));
        let attempt = retained.begin_attempt(WORK, STORAGE).unwrap();
        let admitted = admit_accounted(&attempt).unwrap();
        let mut mutated = false;
        let result = lower_accounted_with(&admitted, |fault| match fault {
            CandidateFault::FirstTrueAssignmentRows(rows) => {
                assert_eq!(rows.len(), 15);
                assert!(!std::mem::replace(&mut mutated, true));
                let original = rows[*index];
                edit(&mut rows[*index]);
                assert_ne!(rows[*index], original, "{label}");
            }
            CandidateFault::FirstTrueAssignmentChecked(_) => {
                panic!(
                    "first true assignment admitted {label} at row {index} comparison {selector}"
                );
            }
            CandidateFault::Backedge(_) => {
                panic!("corrupted assignment crossed into inherited Goto")
            }
            _ => (),
        });
        assert!(mutated, "{label}");
        let failure = ExecutionError::integrity("N1 original compute first backedge");
        assert_eq!(result, Err(failure.clone()), "{label}");
        let remaining = attempt.remaining();
        let retry = lower_accounted_with(&admitted, |_| panic!("rejected assignment resumed"));
        assert_eq!(retry, Err(failure.clone()), "{label}");
        assert_eq!(attempt.remaining(), remaining, "{label}");
        drop(admitted);
        assert_eq!(attempt.finish_closed(), Err(failure), "{label}");
        assert_eq!(retained.attempt_storage_snapshot().0, 0, "{label}");
    }
}
