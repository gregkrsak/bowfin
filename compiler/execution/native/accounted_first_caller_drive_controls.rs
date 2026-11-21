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
    ast::BinaryOp,
    hir::{ExprKind, ExprType, RangeTypeId},
    mir::{OriginKind, Statement, Terminator},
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

#[test]
fn first_caller_drive_checks_original_branch_through_successor_enqueue() {
    let retained = request(FunctionId(2));
    let attempt = retained.begin_attempt(WORK, STORAGE).unwrap();
    let admitted = admit_accounted(&attempt).unwrap();
    let executable = admitted.contract().executable;
    let original = executable.function(attempt.root()).unwrap();
    let Terminator::Goto { target: header } = original.block(original.entry()).terminator() else {
        panic!("missing original loop header");
    };
    let Terminator::Branch {
        then_target: body, ..
    } = original.block(*header).terminator()
    else {
        panic!("missing original loop branch");
    };
    let body_block = original.block(*body);
    let [Statement::Let { local, span, .. }] = body_block.statements() else {
        panic!("missing original local publication");
    };
    let Terminator::Branch {
        condition,
        then_target,
        else_target,
    } = body_block.terminator()
    else {
        panic!("missing original inner branch");
    };
    let ExprKind::Binary {
        op: BinaryOp::LessEqual,
        left,
        right,
    } = &condition.kind
    else {
        panic!("missing original condition");
    };
    assert!(matches!(left.kind, ExprKind::Local(id) if id == *local));
    assert!(matches!(right.kind, ExprKind::IntegerLiteral(16)));
    let ExprType::Range(range) = left.ty else {
        panic!("missing original local type")
    };
    let expected_local = CalleeValue::Range(range, 13);
    let branch_origin = executable.origin(attempt.root(), *body).unwrap();
    let stop = ExecutionError::integrity("N1 first caller Drive test cutoff");
    let mut checked = false;
    let result = lower_accounted_with(&admitted, |fault| match fault {
        CandidateFault::FirstCallerDriveChecked(rows) => {
            assert!(!std::mem::replace(&mut checked, true));
            assert_eq!(rows.len(), 28);
            assert_eq!(
                rows.iter().map(|row| row.phase).collect::<Vec<_>>(),
                [
                    Phase::PopTask,
                    Phase::Fuel,
                    Phase::QueueTask,
                    Phase::QueueTask,
                    Phase::PopTask,
                    Phase::Fuel,
                    Phase::Depth,
                    Phase::QueueTask,
                    Phase::QueueTask,
                    Phase::QueueTask,
                    Phase::PopTask,
                    Phase::Fuel,
                    Phase::Depth,
                    Phase::CopyValue,
                    Phase::PublishValue,
                    Phase::PopTask,
                    Phase::Fuel,
                    Phase::Depth,
                    Phase::PublishValue,
                    Phase::PopTask,
                    Phase::TakeRight,
                    Phase::TakeLeft,
                    Phase::Compare,
                    Phase::PublishPredicate,
                    Phase::PopTask,
                    Phase::TakePredicate,
                    Phase::SelectBlock,
                    Phase::QueueSelectedDrive,
                ]
            );
            let initial = &rows[0].before;
            let initial_context = context(initial);
            let publication = initial.commit.publication.unwrap();
            let previous = rows[0].task;
            assert_eq!(publication.local, *local);
            assert_eq!(publication.value, expected_local);
            assert_eq!(publication.occurrence, 1);
            assert_eq!(publication.origin.span, *span);
            assert_eq!(publication.block, *body);
            assert_eq!(previous.operation as usize, publication.operation);
            assert_eq!(previous.kind, NextTaskKind::Drive);
            assert_eq!(previous.origin, *span);
            assert_eq!(initial_context.block, *body);
            assert_eq!(initial_context.machine.statement_cursor, 1);
            assert_eq!(initial_context.machine.queue[0], Some(previous));
            assert_eq!(initial_context.machine.queue_len, 1);
            assert_eq!(rows[1].origin, branch_origin);
            assert_eq!(rows[1].task, previous);
            assert_ne!(
                rows[2].after.commit.machine.next.machine.machine.queue[0]
                    .unwrap()
                    .operation,
                previous.operation
            );
            assert_eq!(rows[4].task.expression, Some(condition.span));
            assert_eq!(rows[10].task.expression, Some(left.span));
            assert_eq!(rows[15].task.expression, Some(right.span));
            for (index, before) in [(1, 21), (5, 22), (11, 23), (16, 24)] {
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
            for (index, prospective) in [(6, 1), (12, 2), (17, 2)] {
                assert_eq!(
                    rows[index].gate,
                    Some(CalleeGate {
                        kind: NextGate::ExpressionDepth,
                        prospective
                    })
                );
            }
            for index in [14, 18, 23] {
                assert_eq!(
                    rows[index].gate,
                    Some(CalleeGate {
                        kind: NextGate::Storage,
                        prospective: 1264
                    })
                );
            }
            assert_eq!(context(&rows[13].after).machine.held, Some(expected_local));
            assert_eq!(
                context(&rows[14].after).machine.values,
                [Some(expected_local), None]
            );
            assert_eq!(
                context(&rows[18].after).machine.values,
                [Some(expected_local), Some(CalleeValue::Raw(16))]
            );
            assert_eq!(
                context(&rows[20].after).machine.held,
                Some(CalleeValue::Raw(16))
            );
            assert_eq!(
                context(&rows[21].after).machine.left_operand,
                Some(expected_local)
            );
            assert_eq!(context(&rows[22].after).pending_predicate, Some(true));
            assert_eq!(context(&rows[23].after).predicate, Some(true));
            assert_eq!(context(&rows[25].after).predicate, None);
            assert_eq!(context(&rows[25].after).pending_predicate, Some(true));
            assert_eq!(
                rows[26].task.payload,
                NextPayload::Select {
                    then_target: *then_target,
                    else_target: *else_target
                }
            );
            assert_eq!(context(&rows[26].before).block, *body);
            let selected = &rows[27];
            let endpoint = context(&selected.after);
            let machine = &endpoint.machine;
            let successor = machine.queue[0].unwrap();
            assert_eq!(successor.kind, NextTaskKind::Drive);
            assert_eq!(successor.operation, selected.task.operation);
            assert_eq!(successor.payload, NextPayload::None);
            assert_eq!(
                (
                    successor.request_id,
                    successor.attempt_id,
                    successor.root,
                    successor.frame
                ),
                (
                    attempt.request_identity(),
                    attempt.identity(),
                    attempt.root(),
                    0
                )
            );
            assert_eq!(endpoint.block, *then_target);
            assert_eq!(machine.statement_cursor, 0);
            assert_eq!((machine.steps, machine.storage), (25, 1264));
            assert_eq!((machine.queue_len, machine.values_len), (1, 0));
            assert_eq!(machine.queue[1..], [None; 5]);
            assert_eq!(machine.values, [None; 2]);
            assert_eq!((machine.held, machine.left_operand), (None, None));
            assert_eq!(
                (endpoint.predicate, endpoint.pending_predicate),
                (None, None)
            );
            for row in rows {
                for state in [&row.before, &row.after] {
                    assert_eq!(state.commit.publication, Some(publication));
                    assert_eq!(
                        state.commit.machine.next.local_state,
                        FirstNextSlot::Available(expected_local)
                    );
                    assert_eq!(state.commit.machine.frame, None);
                    assert!(!state.commit.machine.argument_completion);
                    assert_eq!(state.root_return, RootReturnState::Live);
                    assert_eq!(context(state).slot_value, initial_context.slot_value);
                }
            }
            attempt.fail(stop.clone());
        }
        CandidateFault::Backedge(_) => {
            panic!("first caller Drive test crossed into a field assignment")
        }
        _ => (),
    });
    assert!(checked);
    assert_eq!(result, Err(stop.clone()));
    drop(admitted);
    assert_eq!(attempt.finish_closed(), Err(stop));
    assert_eq!(retained.attempt_storage_snapshot().0, 0);
}

#[test]
fn first_caller_drive_rejects_exact_row_corruptions() {
    type Edit = fn(&mut BackedgeRow);
    let cases: &[(&str, usize, &str, Edit)] = &[
        ("skip queued Drive", 0, "phase", |row| {
            row.phase = Phase::Fuel
        }),
        ("wrong queued task kind", 0, "task", |row| {
            row.task.kind = NextTaskKind::Commit
        }),
        ("wrong queued frame", 0, "task", |row| row.task.frame = 2),
        ("wrong queued operation", 0, "task", |row| {
            row.task.operation ^= 1
        }),
        ("wrong queued origin", 0, "task", |row| {
            row.task.origin.start ^= 1
        }),
        ("wrong queued attempt", 0, "task", |row| {
            row.task.attempt_id ^= 1
        }),
        ("wrong queued request", 0, "task", |row| {
            row.task.request_id ^= 1
        }),
        ("wrong queued root", 0, "task", |row| {
            row.task.root = FunctionId(3)
        }),
        ("wrong queued occurrence", 0, "task", |row| {
            row.task.nominal_ordinal = Some(2)
        }),
        ("wrong queued continuation", 0, "task", |row| {
            row.task.payload = NextPayload::Select {
                then_target: context(&row.before).block,
                else_target: context(&row.before).block,
            }
        }),
        ("wrong incoming block", 0, "before.control", |row| {
            context_mut(&mut row.before).block.0 ^= 1
        }),
        ("wrong incoming cursor", 0, "before.cursor", |row| {
            machine(&mut row.before).statement_cursor = 0
        }),
        (
            "wrong task still in retained queue",
            0,
            "before.queue[0]",
            |row| {
                machine(&mut row.before).queue[0]
                    .as_mut()
                    .unwrap()
                    .attempt_id ^= 1
            },
        ),
        ("preserve popped Drive", 0, "after.queue[0]", |row| {
            machine(&mut row.after).queue[0] = Some(row.task)
        }),
        ("duplicate selected Drive", 1, "phase", |row| {
            row.phase = Phase::PopTask
        }),
        ("fuel changes body cursor", 1, "after.cursor", |row| {
            machine(&mut row.after).statement_cursor += 1
        }),
        ("wrong fuel cost", 1, "gate", |row| {
            row.gate.as_mut().unwrap().prospective += 1
        }),
        ("statement instead of terminator", 1, "origin", |row| {
            row.origin.kind = OriginKind::Statement
        }),
        ("delay Drive selection", 2, "phase", |row| {
            row.phase = Phase::PopTask
        }),
        (
            "branch queues unrelated continuation",
            2,
            "after.queue[0]",
            |row| machine(&mut row.after).queue[0].as_mut().unwrap().kind = NextTaskKind::Commit,
        ),
        ("condition relocation", 3, "after.queue[1]", |row| {
            machine(&mut row.after).queue[1]
                .as_mut()
                .unwrap()
                .origin
                .start ^= 1
        }),
        ("wrong condition expression id", 4, "task", |row| {
            row.task.operation ^= 1
        }),
        ("wrong condition expression span", 4, "task", |row| {
            row.task.expression.as_mut().unwrap().start ^= 1
        }),
        ("claim premature branch Drive", 7, "phase", |row| {
            row.phase = Phase::QueueSelectedDrive
        }),
        ("wrong operand producer order", 8, "after.queue[2]", |row| {
            machine(&mut row.after).queue[2].as_mut().unwrap().operation ^= 1
        }),
        ("operand wrong depth", 12, "gate", |row| {
            row.gate.as_mut().unwrap().prospective = 1
        }),
        (
            "equal-valued wrong LOCAL source",
            13,
            "after.publication",
            |row| row.after.commit.publication.as_mut().unwrap().local.0 ^= 1,
        ),
        (
            "wrong LOCAL publication operation",
            13,
            "after.publication",
            |row| row.after.commit.publication.as_mut().unwrap().operation ^= 1,
        ),
        (
            "wrong LOCAL generation occurrence",
            13,
            "after.publication",
            |row| row.after.commit.publication.as_mut().unwrap().occurrence = 2,
        ),
        ("wrong LOCAL type", 13, "after.held", |row| {
            machine(&mut row.after).held = Some(CalleeValue::Range(RangeTypeId(1), 13))
        }),
        ("wrong LOCAL bits", 13, "after.held", |row| {
            machine(&mut row.after).held = Some(CalleeValue::Range(RangeTypeId(0), 12))
        }),
        ("consume original LOCAL", 13, "after.local_state", |row| {
            row.after.commit.machine.next.local_state = FirstNextSlot::Absent
        }),
        ("omit LOCAL Copy", 13, "phase", |row| {
            row.phase = Phase::PublishValue
        }),
        ("omit LOCAL publication", 14, "after.values[0]", |row| {
            machine(&mut row.after).values[0] = None
        }),
        (
            "publication leaks detached LOCAL",
            14,
            "after.held",
            |row| machine(&mut row.after).held = machine(&mut row.before).held,
        ),
        ("duplicate LOCAL publication", 15, "phase", |row| {
            row.phase = Phase::PublishValue
        }),
        ("literal expression span", 15, "task", |row| {
            row.task.expression.as_mut().unwrap().start ^= 1
        }),
        ("wrong literal bits", 18, "after.values[1]", |row| {
            machine(&mut row.after).values[1] = Some(CalleeValue::Raw(15))
        }),
        ("wrong literal type", 18, "after.values[1]", |row| {
            machine(&mut row.after).values[1] = Some(CalleeValue::Range(RangeTypeId(0), 16))
        }),
        ("Binary before both operands", 18, "phase", |row| {
            row.phase = Phase::TakeRight
        }),
        ("wrong comparison operation", 19, "task", |row| {
            row.task.payload = NextPayload::Binary {
                op: BinaryOp::Subtract,
                ty: ExprType::Bool,
            }
        }),
        ("non-Bool comparison result type", 19, "task", |row| {
            row.task.payload = NextPayload::Binary {
                op: BinaryOp::LessEqual,
                ty: ExprType::Range(RangeTypeId(0)),
            }
        }),
        ("swap operand consumption", 20, "phase", |row| {
            row.phase = Phase::TakeLeft
        }),
        ("wrong detached right operand", 20, "after.held", |row| {
            machine(&mut row.after).held = Some(CalleeValue::Range(RangeTypeId(0), 13))
        }),
        ("wrong detached left operand", 21, "after.held", |row| {
            machine(&mut row.after).left_operand = Some(CalleeValue::Raw(16))
        }),
        ("early Select", 22, "phase", |row| {
            row.phase = Phase::TakePredicate
        }),
        ("wrong computed Bool", 22, "after.control", |row| {
            context_mut(&mut row.after).pending_predicate = Some(false)
        }),
        ("stale available Bool", 23, "after.control", |row| {
            context_mut(&mut row.after).predicate = Some(false)
        }),
        (
            "scalar bits in Bool value cell",
            23,
            "after.values[0]",
            |row| machine(&mut row.after).values[0] = Some(CalleeValue::Raw(1)),
        ),
        (
            "omit Bool publication",
            23,
            "after.value_inventory",
            |row| machine(&mut row.after).values_len = 0,
        ),
        ("duplicate Bool publication", 24, "phase", |row| {
            row.phase = Phase::PublishPredicate
        }),
        ("omit Select consumption", 25, "phase", |row| {
            row.phase = Phase::SelectBlock
        }),
        ("retain consumed Bool", 25, "after.control", |row| {
            context_mut(&mut row.after).predicate = Some(true)
        }),
        ("replay Select consumption", 26, "phase", |row| {
            row.phase = Phase::TakePredicate
        }),
        (
            "false target on true predicate",
            26,
            "after.control",
            |row| {
                let NextPayload::Select { else_target, .. } = row.task.payload else {
                    unreachable!()
                };
                context_mut(&mut row.after).block = else_target;
            },
        ),
        ("invent selected block", 26, "after.control", |row| {
            context_mut(&mut row.after).block.0 += 10
        }),
        ("wrong selected cursor", 26, "after.cursor", |row| {
            machine(&mut row.after).statement_cursor = 1
        }),
        ("unsupported early assignment", 27, "phase", |row| {
            row.phase = Phase::PublishField
        }),
        ("wrong successor", 27, "after.queue[0]", |row| {
            machine(&mut row.after).queue[0].as_mut().unwrap().operation ^= 1
        }),
        ("omit successor", 27, "after.queue[0]", |row| {
            machine(&mut row.after).queue[0] = None
        }),
        ("duplicate successor", 27, "after.queue[1]", |row| {
            let queue = &mut machine(&mut row.after).queue;
            queue[1] = queue[0];
        }),
        ("invent queue growth", 27, "after.queue_inventory", |row| {
            machine(&mut row.after).queue_capacity += 1
        }),
        ("unrelated retained task", 27, "after.queue[1]", |row| {
            machine(&mut row.after).queue[1] = Some(row.task)
        }),
        (
            "premature record field change",
            27,
            "after.slot_value",
            |row| {
                let CalleeValue::Record(_, fields) = &mut context_mut(&mut row.after).slot_value
                else {
                    unreachable!()
                };
                fields[0].2 -= 1;
            },
        ),
        ("premature LOCAL change", 27, "after.local_state", |row| {
            row.after.commit.machine.next.local_state =
                FirstNextSlot::Available(CalleeValue::Range(RangeTypeId(0), 14))
        }),
        ("stale operand", 27, "after.values[0]", |row| {
            machine(&mut row.after).values[0] = Some(CalleeValue::Raw(16))
        }),
        ("stale held operand", 27, "after.held", |row| {
            machine(&mut row.after).held = Some(CalleeValue::Raw(16))
        }),
        (
            "stale argument completion",
            27,
            "after.argument_completion",
            |row| row.after.commit.machine.argument_completion = true,
        ),
        (
            "premature caller frame cleanup",
            27,
            "after.frame_inventory",
            |row| machine(&mut row.after).frame_count = 0,
        ),
        (
            "premature caller slot cleanup",
            27,
            "after.slot_inventory",
            |row| machine(&mut row.after).slot_count = 1,
        ),
        (
            "transition beyond this prefix",
            27,
            "after.local_state",
            |row| row.after.root_return = RootReturnState::Retired,
        ),
    ];
    for (label, index, selector, edit) in cases {
        let retained = request(FunctionId(2));
        let attempt = retained.begin_attempt(WORK, STORAGE).unwrap();
        let admitted = admit_accounted(&attempt).unwrap();
        let mut mutated = false;
        let result = lower_accounted_with(&admitted, |fault| match fault {
            CandidateFault::FirstCallerDriveRows(mut rows) => {
                assert_eq!(rows.len(), 28);
                assert!(!std::mem::replace(&mut mutated, true));
                let original = rows[*index];
                edit(&mut rows[*index]);
                assert_ne!(rows[*index], original, "{label}");
            }
            CandidateFault::FirstCallerDriveChecked(_) => {
                panic!("first caller Drive admitted {label} at row {index} comparison {selector}");
            }
            CandidateFault::Backedge(_) => {
                panic!("corrupted caller Drive crossed into a field assignment")
            }
            _ => (),
        });
        assert!(mutated, "{label}");
        let failure = ExecutionError::integrity("N1 original compute first backedge");
        assert_eq!(result, Err(failure.clone()), "{label}");
        let remaining = attempt.remaining();
        let retry = lower_accounted_with(&admitted, |_| panic!("rejected caller Drive resumed"));
        assert_eq!(retry, Err(failure.clone()), "{label}");
        assert_eq!(attempt.remaining(), remaining, "{label}");
        drop(admitted);
        assert_eq!(attempt.finish_closed(), Err(failure), "{label}");
        assert_eq!(retained.attempt_storage_snapshot().0, 0, "{label}");
    }
}
