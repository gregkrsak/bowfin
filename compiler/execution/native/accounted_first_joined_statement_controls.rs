use super::{
    lower_accounted_with, request, CandidateFault, ExecutionError, FunctionId, STORAGE, WORK,
};
use crate::{
    ast::BinaryOp,
    execution::{
        contract::Role,
        native::{
            accounted_machine_callee::{CalleeGate, CalleeState, CalleeValue},
            accounted_machine_first_backedge::{BackedgePhase, BackedgeState, RootReturnState},
            accounted_machine_first_next::FirstNextSlot,
            accounted_machine_next::{NextGate, NextPayload, NextTask, NextTaskKind},
            admit::{admit_accounted, AdmittedAttempt},
        },
    },
    hir::ExprKind,
    mir::{BasicBlockId, Origin, OriginKind, Statement, Terminator},
};

struct JoinedDispatch {
    block: BasicBlockId,
    goto_origin: Origin,
    statement_origin: Origin,
    incoming: NextTask,
    queued: [NextTask; 3],
    left_operand_operation: u32,
}

fn original_dispatch(admitted: &AdmittedAttempt<'_, '_>) -> JoinedDispatch {
    let attempt = admitted.attempt();
    let contract = admitted.contract();
    let executable = contract.executable;
    let root = attempt.root();
    let original = executable.function(root).unwrap();
    let Terminator::Goto { target: header } = original.block(original.entry()).terminator() else {
        panic!("missing original loop header");
    };
    let Terminator::Branch {
        then_target: body, ..
    } = original.block(*header).terminator()
    else {
        panic!("missing original loop body");
    };
    let Terminator::Branch {
        then_target: arm, ..
    } = original.block(*body).terminator()
    else {
        panic!("missing original inner branch");
    };
    let arm_block = original.block(*arm);
    let Terminator::Goto { target: join } = arm_block.terminator() else {
        panic!("missing original true-arm Goto");
    };
    let [Statement::CopyFieldAssign {
        owner,
        record,
        field,
        value,
        span,
        ..
    }] = original.block(*join).statements()
    else {
        panic!("missing original joined field assignment");
    };
    let definition = &executable.program.fields()[field.0];
    assert_eq!(
        (definition.record, definition.name.as_str()),
        (*record, "left")
    );
    let ExprKind::Binary {
        op: BinaryOp::Subtract,
        left,
        ..
    } = &value.kind
    else {
        panic!("missing original joined subtraction expression");
    };
    let operation = |block, cursor, role, span| -> u32 {
        let mut sites = contract.sites().iter().filter(|site| {
            (
                site.function,
                site.block,
                site.statement,
                site.role,
                site.origin,
            ) == (root, block, cursor, role, span)
        });
        let ordinal = sites
            .next()
            .expect("missing original Contract site")
            .ordinal;
        assert!(sites.next().is_none(), "ambiguous original Contract site");
        u32::try_from(ordinal + 1).unwrap()
    };
    let goto_origin = executable.origin(root, *arm).unwrap();
    let statement_origin = Origin {
        span: *span,
        kind: OriginKind::Statement,
    };
    let incoming = NextTask {
        request_id: attempt.request_identity(),
        attempt_id: attempt.identity(),
        root,
        kind: NextTaskKind::Drive,
        frame: 0,
        operation: operation(
            *arm,
            arm_block.statements().len(),
            Role::Terminator,
            goto_origin.span,
        ),
        nominal_ordinal: None,
        origin: goto_origin.span,
        expression: None,
        depth: 0,
        payload: NextPayload::None,
    };
    let continuing = NextTask {
        operation: operation(*join, 0, Role::Statement, *span),
        origin: *span,
        ..incoming
    };
    let commit = NextTask {
        kind: NextTaskKind::Commit,
        payload: NextPayload::CommitField {
            frame: 0,
            local: *owner,
            record: *record,
            field: *field,
            block: *join,
            statement: 0,
        },
        ..continuing
    };
    let rhs = NextTask {
        kind: NextTaskKind::Eval,
        operation: operation(*join, 0, Role::Expression, value.span),
        expression: Some(value.span),
        depth: 1,
        ..continuing
    };
    let left_operand_operation = operation(*join, 0, Role::Expression, left.span);
    assert_eq!((*arm, *join), (BasicBlockId(4), BasicBlockId(6)));
    assert_eq!(
        (
            incoming.operation,
            continuing.operation,
            rhs.operation,
            left_operand_operation
        ),
        (19, 25, 26, 27)
    );
    JoinedDispatch {
        block: *join,
        goto_origin,
        statement_origin,
        incoming,
        queued: [continuing, commit, rhs],
        left_operand_operation,
    }
}

fn machine(state: &mut BackedgeState) -> &mut CalleeState {
    &mut state.commit.machine.next.machine.machine
}

#[test]
fn first_joined_statement_checks_original_dispatch_at_exact_work_cutoff() {
    fn check(work: usize, exact: bool) -> usize {
        let retained = request(FunctionId(2));
        let attempt = retained.begin_attempt(work, STORAGE).unwrap();
        let admitted = admit_accounted(&attempt).unwrap();
        let dispatch = original_dispatch(&admitted);
        let cutoff = ExecutionError::integrity("N1 first joined statement test cutoff");
        let mut checked_goto = None;
        let mut checked_work = None;
        let result = lower_accounted_with(&admitted, |fault| match fault {
            CandidateFault::FirstTrueGotoChecked(rows) => {
                assert!(checked_goto.replace(rows.last().unwrap().after).is_none());
            }
            CandidateFault::FirstJoinedStatementChecked(rows) => {
                let initial = checked_goto.expect("Goto enqueue was not checked first");
                let context = initial.commit.machine.next.machine;
                assert_eq!(context.block, dispatch.block);
                assert_eq!((context.predicate, context.pending_predicate), (None, None));
                let initial_machine = context.machine;
                assert_eq!(
                    (
                        initial_machine.steps,
                        initial_machine.statement_cursor,
                        initial_machine.storage
                    ),
                    (28, 0, 1264)
                );
                assert_eq!(
                    (initial_machine.queue_len, initial_machine.queue_capacity),
                    (1, 6)
                );
                assert_eq!(
                    initial_machine.queue,
                    [Some(dispatch.incoming), None, None, None, None, None]
                );
                assert_eq!(
                    (
                        initial_machine.values_len,
                        initial_machine.values,
                        initial_machine.held,
                        initial_machine.left_operand
                    ),
                    (0, [None; 2], None, None)
                );
                let publication = initial.commit.publication.unwrap();
                assert_eq!(publication.occurrence, 1);
                assert!(matches!(publication.value, CalleeValue::Range(_, 13)));
                assert_eq!(
                    initial.commit.machine.next.local_state,
                    FirstNextSlot::Available(publication.value)
                );
                assert_eq!(initial.root_return, RootReturnState::Live);

                use BackedgePhase::{AdvanceCursor, Fuel, PopTask, QueueTask};
                assert_eq!(rows.len(), 6);
                let mut expected = initial;
                for (index, (row, phase)) in rows
                    .iter()
                    .zip([
                        PopTask,
                        Fuel,
                        AdvanceCursor,
                        QueueTask,
                        QueueTask,
                        QueueTask,
                    ])
                    .enumerate()
                {
                    let before = expected;
                    let origin = if index == 0 {
                        dispatch.goto_origin
                    } else {
                        dispatch.statement_origin
                    };
                    let machine = machine(&mut expected);
                    let gate = match phase {
                        PopTask => {
                            machine.queue[0] = None;
                            machine.queue_len = 0;
                            None
                        }
                        Fuel => {
                            machine.steps += admitted.contract().schema().fuel_unit();
                            assert_eq!(machine.steps, 29);
                            Some(CalleeGate {
                                kind: NextGate::Fuel,
                                prospective: 29,
                            })
                        }
                        AdvanceCursor => {
                            machine.statement_cursor = 1;
                            None
                        }
                        QueueTask => {
                            let slot = index - 3;
                            machine.queue[slot] = Some(dispatch.queued[slot]);
                            machine.queue_len += 1;
                            None
                        }
                        _ => unreachable!(),
                    };
                    assert_eq!(
                        (row.phase, row.task, row.origin, row.gate, row.before, row.after),
                        (phase, dispatch.incoming, origin, gate, before, expected)
                    );
                }
                assert!(checked_work.replace(attempt.remaining().0).is_none());
                attempt.fail(cutoff.clone());
            }
            CandidateFault::Backedge(_) => panic!("joined dispatch crossed into the RHS"),
            _ => (),
        });
        assert_eq!(result, Err(cutoff.clone()));
        let remaining = checked_work.expect("joined RHS enqueue not reached");
        assert_eq!(attempt.remaining().0, remaining);
        if exact {
            assert_eq!(remaining, 0);
        }
        let budget = attempt.remaining();
        let retry = lower_accounted_with(&admitted, |_| panic!("joined dispatch resumed"));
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
fn first_joined_statement_rejects_operand_identity_in_rhs_queue_cell() {
    let retained = request(FunctionId(2));
    let attempt = retained.begin_attempt(WORK, STORAGE).unwrap();
    let admitted = admit_accounted(&attempt).unwrap();
    let dispatch = original_dispatch(&admitted);
    let mut mutated = false;
    let failure = ExecutionError::integrity("N1 original compute first backedge");
    let result = lower_accounted_with(&admitted, |fault| match fault {
        CandidateFault::FirstJoinedStatementRows(rows) => {
            assert_eq!(rows.len(), 6);
            assert!(!std::mem::replace(&mut mutated, true));
            let rhs = machine(&mut rows[5].after).queue[2].as_mut().unwrap();
            assert_eq!(*rhs, dispatch.queued[2]);
            rhs.operation = dispatch.left_operand_operation;
        }
        CandidateFault::FirstJoinedStatementChecked(_) => {
            panic!("joined checker accepted the operand operation in the whole-RHS queue cell");
        }
        CandidateFault::Backedge(_) => panic!("corrupted joined dispatch crossed into the RHS"),
        _ => (),
    });
    assert!(mutated);
    assert_eq!(result, Err(failure.clone()));
    let budget = attempt.remaining();
    assert_eq!(
        lower_accounted_with(&admitted, |_| panic!("rejected joined dispatch resumed")),
        Err(failure.clone())
    );
    assert_eq!(attempt.remaining(), budget);
    drop(admitted);
    assert_eq!(attempt.finish_closed(), Err(failure));
    assert_eq!(retained.attempt_storage_snapshot().0, 0);
}
