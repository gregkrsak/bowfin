use super::{
    lower_accounted_with, request, CandidateFault, ExecutionError, FunctionId, STORAGE, WORK,
};
use crate::{
    ast::BinaryOp,
    execution::{
        contract::Role,
        native::{
            accounted_machine_callee::{CalleeGate, CalleeState, CalleeValue},
            accounted_machine_first_backedge::{
                BackedgePhase, BackedgeRow, BackedgeState, RootReturnState,
            },
            accounted_machine_first_next::FirstNextSlot,
            accounted_machine_next::{NextGate, NextPayload, NextTask, NextTaskKind},
            accounted_machine_scalar_commit::LocalPublication,
            admit::{admit_accounted, AdmittedAttempt},
        },
    },
    hir::{ExprKind, ExprType, Place, TypedExpr},
    mir::{BasicBlockId, Origin, OriginKind, Statement, Terminator},
};

pub(super) struct JoinedBinary {
    pub(super) block: BasicBlockId,
    pub(super) origin: Origin,
    pub(super) before_dispatch: [NextTask; 3],
    pub(super) pushes: [NextTask; 3],
    pub(super) retained_record: CalleeValue,
    pub(super) publication: LocalPublication,
}

pub(super) fn original_binary(admitted: &AdmittedAttempt<'_, '_>) -> JoinedBinary {
    let attempt = admitted.attempt();
    let contract = admitted.contract();
    let executable = contract.executable;
    let root = attempt.root();
    let original = executable.function(root).unwrap();
    let entry = original.block(original.entry());
    let [Statement::Let { local: state, .. }] = entry.statements() else {
        panic!("missing original state binding");
    };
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
        then_target: arm, ..
    } = body_block.terminator()
    else {
        panic!("missing original inner branch");
    };
    let Terminator::Goto { target: join } = original.block(*arm).terminator() else {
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
        panic!("missing original joined assignment");
    };

    let program = &executable.program;
    let [x, steps] = program.records()[record.0].fields.as_slice() else {
        panic!("unexpected State shape");
    };
    let word = &program.fields()[x.0];
    let left_field = &program.fields()[steps.0];
    assert_eq!(owner, state);
    assert_eq!(field, steps);
    assert_eq!(
        (word.name.as_str(), left_field.name.as_str()),
        ("x", "left")
    );
    let word_type = word.range_type().unwrap();
    let steps_type = left_field.range_type().unwrap();
    let ExprKind::Binary {
        op: BinaryOp::Subtract,
        left,
        right,
    } = &value.kind
    else {
        panic!("missing original joined Binary");
    };
    assert_eq!(value.ty, ExprType::Range(steps_type));
    assert_eq!(left.ty, value.ty);
    assert_eq!(right.ty, ExprType::IntegerLiteral);
    assert!(
        matches!(left.kind, ExprKind::CopyFieldRead { owner, record: r, field: f }
        if (owner, r, f) == (Place::Local(*state), *record, *field))
    );
    assert!(matches!(right.kind, ExprKind::IntegerLiteral(1)));

    let statement_site = |block, expected_span| {
        let mut sites = contract.sites().iter().filter(|site| {
            (
                site.function,
                site.block,
                site.statement,
                site.role,
                site.origin,
            ) == (root, block, 0, Role::Statement, expected_span)
        });
        let ordinal = sites
            .next()
            .expect("missing original statement site")
            .ordinal;
        assert!(sites.next().is_none());
        ordinal + 1
    };
    let expression_site = |expr: &TypedExpr| {
        let mut entries = contract
            .expressions()
            .iter()
            .filter(|(original, _)| std::ptr::eq(*original, expr));
        let (_, ordinal) = *entries
            .next()
            .expect("missing original expression reference");
        assert!(entries.next().is_none());
        let site = &contract.sites()[ordinal];
        assert_eq!(
            (
                site.function,
                site.block,
                site.statement,
                site.role,
                site.origin,
                site.ordinal
            ),
            (root, *join, 0, Role::Expression, expr.span, ordinal)
        );
        u32::try_from(ordinal + 1).unwrap()
    };
    let origin = Origin {
        span: *span,
        kind: OriginKind::Statement,
    };
    let drive = NextTask {
        request_id: attempt.request_identity(),
        attempt_id: attempt.identity(),
        root,
        kind: NextTaskKind::Drive,
        frame: 0,
        operation: u32::try_from(statement_site(*join, *span)).unwrap(),
        nominal_ordinal: None,
        origin: *span,
        expression: None,
        depth: 0,
        payload: NextPayload::None,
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
        ..drive
    };
    let eval = |expression: &TypedExpr, depth| NextTask {
        kind: NextTaskKind::Eval,
        operation: expression_site(expression),
        expression: Some(expression.span),
        depth,
        ..drive
    };
    let rhs = eval(value, 1);
    let binary = NextTask {
        kind: NextTaskKind::Binary,
        depth: 0,
        payload: NextPayload::Binary {
            op: BinaryOp::Subtract,
            ty: value.ty,
        },
        ..rhs
    };
    let right_eval = eval(right, 2);
    let left_eval = eval(left, 2);
    let next_operation = statement_site(*body, *next_span);
    assert_eq!(*join, BasicBlockId(6));
    assert_eq!(
        (
            next_operation,
            drive.operation,
            rhs.operation,
            left_eval.operation,
            right_eval.operation
        ),
        (8, 25, 26, 27, 28)
    );

    JoinedBinary {
        block: *join,
        origin,
        before_dispatch: [drive, commit, rhs],
        pushes: [binary, right_eval, left_eval],
        retained_record: CalleeValue::Record(
            *record,
            [(*x, word_type, 13), (*steps, steps_type, 64)],
        ),
        publication: LocalPublication {
            request_id: drive.request_id,
            attempt_id: drive.attempt_id,
            root,
            frame: 0,
            local: *next,
            block: *body,
            operation: next_operation,
            origin: Origin {
                span: *next_span,
                kind: OriginKind::Statement,
            },
            occurrence: 1,
            value: CalleeValue::Range(word_type, 13),
        },
    }
}

fn machine(state: &mut BackedgeState) -> &mut CalleeState {
    &mut state.commit.machine.next.machine.machine
}

fn assert_dispatch(
    original: &JoinedBinary,
    mut expected: BackedgeState,
    fuel_unit: u64,
    rows: &[BackedgeRow],
) {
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
    assert_eq!((initial.steps, initial.storage), (29, 1264));
    assert_eq!((initial.queue_len, initial.queue_capacity), (3, 6));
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
    let [drive, commit, rhs] = original.before_dispatch;
    assert_eq!(
        initial.queue,
        [Some(drive), Some(commit), Some(rhs), None, None, None]
    );

    use BackedgePhase::{Depth, Fuel, PopTask, QueueTask};
    assert_eq!(rows.len(), 6);
    for (index, (row, phase)) in rows
        .iter()
        .zip([PopTask, Fuel, Depth, QueueTask, QueueTask, QueueTask])
        .enumerate()
    {
        let before = expected;
        let machine = machine(&mut expected);
        let gate = match phase {
            PopTask => {
                machine.queue[2] = None;
                machine.queue_len = 2;
                None
            }
            Fuel => {
                machine.steps += fuel_unit;
                assert_eq!(machine.steps, 30);
                Some(CalleeGate {
                    kind: NextGate::Fuel,
                    prospective: machine.steps,
                })
            }
            Depth => Some(CalleeGate {
                kind: NextGate::ExpressionDepth,
                prospective: 1,
            }),
            QueueTask => {
                let slot = usize::from(machine.queue_len);
                machine.queue[slot] = Some(original.pushes[index - 3]);
                machine.queue_len += 1;
                None
            }
            _ => unreachable!(),
        };
        assert_eq!(
            *row,
            BackedgeRow {
                phase,
                task: rhs,
                origin: original.origin,
                before,
                after: expected,
                gate
            }
        );
    }
}

#[test]
fn first_joined_binary_checks_dispatch_at_exact_work_cutoff() {
    fn check(work: usize, exact: bool) -> usize {
        let retained = request(FunctionId(2));
        let attempt = retained.begin_attempt(work, STORAGE).unwrap();
        let admitted = admit_accounted(&attempt).unwrap();
        let original = original_binary(&admitted);
        let fuel_unit = admitted.contract().schema().fuel_unit();
        let cutoff = ExecutionError::integrity("N1 first joined Binary test cutoff");
        let mut checked_statement = None;
        let mut checked_work = None;
        let result = lower_accounted_with(&admitted, |fault| match fault {
            CandidateFault::FirstJoinedStatementChecked(rows) => {
                assert!(checked_statement
                    .replace(rows.last().unwrap().after)
                    .is_none());
            }
            CandidateFault::FirstJoinedBinaryChecked(rows) => {
                assert_dispatch(
                    &original,
                    checked_statement.expect("statement enqueue was not checked first"),
                    fuel_unit,
                    rows,
                );
                assert!(checked_work.replace(attempt.remaining().0).is_none());
                attempt.fail(cutoff.clone());
            }
            CandidateFault::Backedge(_) => {
                panic!("joined Binary dispatch crossed into operand selection")
            }
            _ => (),
        });
        assert_eq!(result, Err(cutoff.clone()));
        let remaining = checked_work.expect("joined Binary enqueue not reached");
        assert_eq!(attempt.remaining().0, remaining);
        if exact {
            assert_eq!(remaining, 0);
        }
        let budget = attempt.remaining();
        assert_eq!(
            lower_accounted_with(&admitted, |_| panic!("joined Binary dispatch resumed")),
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
fn first_joined_binary_rejects_swapped_operand_stack_cells() {
    let retained = request(FunctionId(2));
    let attempt = retained.begin_attempt(WORK, STORAGE).unwrap();
    let admitted = admit_accounted(&attempt).unwrap();
    let original = original_binary(&admitted);
    let mut mutated = false;
    let failure = ExecutionError::integrity("N1 original compute first backedge");
    let result = lower_accounted_with(&admitted, |fault| match fault {
        CandidateFault::FirstJoinedBinaryRows(rows) => {
            assert_eq!(rows.len(), 6);
            assert!(!std::mem::replace(&mut mutated, true));
            let queue = &mut machine(&mut rows[5].after).queue;
            let [binary, right, left] = original.pushes;
            let [drive, commit, _] = original.before_dispatch;
            assert_eq!(
                *queue,
                [
                    Some(drive),
                    Some(commit),
                    Some(binary),
                    Some(right),
                    Some(left),
                    None
                ]
            );
            queue.swap(3, 4);
        }
        CandidateFault::FirstJoinedBinaryChecked(_) => {
            panic!("joined Binary checker accepted reversed operand stack order")
        }
        CandidateFault::Backedge(_) => {
            panic!("corrupted joined Binary dispatch crossed into operand selection")
        }
        _ => (),
    });
    assert!(mutated);
    assert_eq!(result, Err(failure.clone()));
    let budget = attempt.remaining();
    assert_eq!(
        lower_accounted_with(&admitted, |_| panic!(
            "rejected joined Binary dispatch resumed"
        )),
        Err(failure.clone())
    );
    assert_eq!(attempt.remaining(), budget);
    drop(admitted);
    assert_eq!(attempt.finish_closed(), Err(failure));
    assert_eq!(retained.attempt_storage_snapshot().0, 0);
}
