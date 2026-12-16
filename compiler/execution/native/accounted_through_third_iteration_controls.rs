use super::{
    first_joined_binary_controls::{original_binary, JoinedBinary},
    lower_accounted_through_third, request, CandidateFault, ExecutionError, FunctionId, STORAGE,
    WORK,
};
use crate::{
    ast::BinaryOp,
    execution::{
        contract::Role,
        native::{
            accounted_compute_cut_ledger::CutSite,
            accounted_machine_callee::{CalleeGate, CalleeValue},
            accounted_machine_first_backedge::{
                BackedgePhase, BackedgeRow, BackedgeState, RootReturnState,
            },
            accounted_machine_first_next::FirstNextSlot,
            accounted_machine_next::{NextGate, NextPayload, NextTask, NextTaskKind},
            accounted_machine_reused_next::{ReusePhase, ReuseRow},
            accounted_machine_scalar_commit::{LocalPublication, ScalarCommitPhase},
            accounted_machine_step_body::StepBodyPhase,
            admit::{admit_accounted, AdmittedAttempt},
        },
    },
    hir::{ExprKind, ExprType, FieldId, Place, RangeTypeId},
    mir::{BasicBlockId, Origin, OriginKind, Statement, Terminator},
};
use std::fmt::Write;

struct OriginalLoop {
    joined: JoinedBinary,
    goto_origin: Origin,
    header: BasicBlockId,
    header_drive: NextTask,
    select: NextTask,
    then_arm: BasicBlockId,
    else_arm: BasicBlockId,
    false_binary: NextTask,
    false_commit: NextTask,
    step: FunctionId,
    word: RangeTypeId,
    written_fields: [FieldId; 2],
}

impl OriginalLoop {
    fn derive(admitted: &AdmittedAttempt<'_, '_>) -> Self {
        let joined = original_binary(admitted);
        let [drive, _, _] = joined.before_dispatch;
        let contract = admitted.contract();
        let executable = contract.executable;
        let root = drive.root;
        let compute = executable.function(root).unwrap();
        let [Statement::Let { initializer, .. }] = compute.block(compute.entry()).statements()
        else {
            panic!("missing original state Let");
        };
        let ExprKind::Call {
            function: seed,
            arguments,
        } = &initializer.kind
        else {
            panic!("original state is supplied by seed");
        };
        assert!(arguments.is_empty());
        let seed = executable.function(*seed).unwrap();
        let Terminator::Return { value } = seed.block(seed.entry()).terminator() else {
            panic!("seed returns the original state record");
        };
        let ExprKind::RecordConstruct {
            record: seed_record,
            fields,
        } = &value.kind
        else {
            panic!("seed constructs the original state record");
        };
        let [first, second] = fields.as_slice() else {
            panic!("seed writes both original record fields");
        };
        let written_fields = [first.field, second.field];
        let join = compute.block(joined.block);
        let Terminator::Goto { target: header } = join.terminator() else {
            panic!("original joined block ends in a backedge");
        };
        let goto_origin = executable.origin(root, joined.block).unwrap();
        let site = |block, statement, role, span| {
            let mut sites = contract.sites().iter().filter(|site| {
                (
                    site.function,
                    site.block,
                    site.statement,
                    site.role,
                    site.origin,
                ) == (root, block, statement, role, span)
            });
            let ordinal = sites.next().unwrap().ordinal;
            assert!(sites.next().is_none());
            u32::try_from(ordinal + 1).unwrap()
        };
        let header_drive = NextTask {
            operation: site(
                joined.block,
                join.statements().len(),
                Role::Terminator,
                goto_origin.span,
            ),
            origin: goto_origin.span,
            ..drive
        };
        let Terminator::Branch {
            then_target: body, ..
        } = compute.block(*header).terminator()
        else {
            panic!("the backedge targets the loop header");
        };
        let body_block = compute.block(*body);
        let Terminator::Branch {
            condition,
            then_target,
            else_target,
        } = body_block.terminator()
        else {
            panic!("the original loop body selects an inner arm");
        };
        let ExprKind::Binary {
            op: BinaryOp::LessEqual,
            left,
            right,
        } = &condition.kind
        else {
            panic!("the inner condition compares next with the threshold");
        };
        assert!(matches!(left.kind, ExprKind::Local(local) if local == joined.publication.local));
        assert!(matches!(right.kind, ExprKind::IntegerLiteral(16)));
        let branch_origin = executable.origin(root, *body).unwrap();
        let select = NextTask {
            kind: NextTaskKind::Select,
            operation: site(
                *body,
                body_block.statements().len(),
                Role::Terminator,
                branch_origin.span,
            ),
            origin: branch_origin.span,
            payload: NextPayload::Select {
                then_target: *then_target,
                else_target: *else_target,
            },
            ..drive
        };

        let [Statement::Let { initializer, .. }] = body_block.statements() else {
            panic!("missing original next Let");
        };
        let ExprKind::Call {
            function: step,
            arguments: args,
        } = &initializer.kind
        else {
            panic!("next is the result of the original step call");
        };
        assert_eq!(args.len(), 1);
        let CalleeValue::Record(record, [(x, word, _), _]) = joined.retained_record else {
            panic!("the original owned record has x and left");
        };
        assert_eq!(*seed_record, record);
        let [Statement::CopyFieldAssign {
            owner,
            record: field_record,
            field,
            value,
            span,
            ..
        }] = compute.block(*else_target).statements()
        else {
            panic!("missing original false-arm assignment");
        };
        assert_eq!((*field_record, *field), (record, x));
        assert!(matches!(args[0].kind, ExprKind::CopyFieldRead {
            owner: Place::Local(local), record: read_record, field: read_field,
        } if (local, read_record, read_field) == (*owner, record, x)));
        assert_eq!(value.ty, ExprType::Range(word));
        let ExprKind::Binary {
            op: BinaryOp::Subtract,
            left,
            right,
        } = &value.kind
        else {
            panic!("false arm must subtract from next");
        };
        assert!(matches!(left.kind, ExprKind::Local(local) if local == joined.publication.local));
        assert!(matches!(right.kind, ExprKind::IntegerLiteral(1)));
        assert_eq!(right.ty, ExprType::IntegerLiteral);
        let false_binary = NextTask {
            kind: NextTaskKind::Binary,
            operation: site(*else_target, 0, Role::Expression, value.span),
            origin: *span,
            expression: Some(value.span),
            payload: NextPayload::Binary {
                op: BinaryOp::Subtract,
                ty: value.ty,
            },
            ..drive
        };
        let false_commit = NextTask {
            kind: NextTaskKind::Commit,
            operation: site(*else_target, 0, Role::Statement, *span),
            origin: *span,
            payload: NextPayload::CommitField {
                frame: 0,
                local: *owner,
                record,
                field: x,
                block: *else_target,
                statement: 0,
            },
            ..drive
        };
        Self {
            joined,
            goto_origin,
            header: *header,
            header_drive,
            select,
            then_arm: *then_target,
            else_arm: *else_target,
            false_binary,
            false_commit,
            step: *step,
            word,
            written_fields,
        }
    }

    fn publication(&self, occurrence: u8) -> LocalPublication {
        let value = match occurrence {
            1 => 13,
            2 => 16,
            3 => 19,
            _ => unreachable!(),
        };
        LocalPublication {
            occurrence,
            value: CalleeValue::Range(self.word, value),
            ..self.joined.publication
        }
    }

    fn record(&self, x: i64, left: i64) -> CalleeValue {
        let CalleeValue::Record(record, [(x_id, word, _), (left_id, steps, _)]) =
            self.joined.retained_record
        else {
            unreachable!();
        };
        let fields = self.written_fields.map(|field| {
            if field == x_id {
                (x_id, word, x)
            } else {
                assert_eq!(field, left_id);
                (left_id, steps, left)
            }
        });
        CalleeValue::Record(record, fields)
    }

    fn assert_goto(&self, rows: &[BackedgeRow], mut expected: BackedgeState, fuel: u64) {
        let drive = self.joined.before_dispatch[0];
        use BackedgePhase::{FollowGoto, Fuel, PopTask, QueueTask};
        assert_eq!(rows.len(), 4);
        let context = expected.commit.machine.next.machine;
        assert_eq!(context.block, self.joined.block);
        assert_eq!(context.machine.statement_cursor, 1);
        assert_eq!(
            (context.machine.steps, context.machine.storage),
            (fuel - 1, 1264)
        );
        assert_eq!(context.machine.queue_len, 1);
        assert_eq!(
            context.machine.queue,
            [Some(drive), None, None, None, None, None]
        );
        for (row, phase) in rows.iter().zip([PopTask, Fuel, FollowGoto, QueueTask]) {
            let before = expected;
            let context = &mut expected.commit.machine.next.machine;
            let state = &mut context.machine;
            let mut origin = self.goto_origin;
            let gate = match phase {
                PopTask => {
                    origin = self.joined.origin;
                    state.queue[0] = None;
                    state.queue_len = 0;
                    None
                }
                Fuel => {
                    state.steps = fuel;
                    Some(CalleeGate {
                        kind: NextGate::Fuel,
                        prospective: fuel,
                    })
                }
                FollowGoto => {
                    context.block = self.header;
                    state.statement_cursor = 0;
                    None
                }
                QueueTask => {
                    state.queue[0] = Some(self.header_drive);
                    state.queue_len = 1;
                    None
                }
                _ => unreachable!(),
            };
            assert_eq!(
                *row,
                BackedgeRow {
                    phase,
                    task: drive,
                    origin,
                    before,
                    after: expected,
                    gate
                }
            );
        }
    }

    fn assert_header(&self, endpoint: BackedgeState, occurrence: u8, fuel: u64, x: i64, left: i64) {
        let publication = self.publication(occurrence);
        let context = endpoint.commit.machine.next.machine;
        let state = context.machine;
        assert_eq!(
            (endpoint.root_return, endpoint.commit.machine.frame),
            (RootReturnState::Live, None)
        );
        assert!(!endpoint.commit.machine.argument_completion);
        assert_eq!(endpoint.commit.publication, Some(publication));
        assert_eq!(
            endpoint.commit.machine.next.local_state,
            FirstNextSlot::Available(publication.value)
        );
        assert_eq!(context.slot_value, self.record(x, left));
        assert_eq!((context.predicate, context.pending_predicate), (None, None));
        assert_eq!(
            (context.block, state.statement_cursor, state.steps),
            (self.header, 0, fuel)
        );
        assert_eq!(
            (state.storage, state.queue_len, state.queue_capacity),
            (1264, 1, 6)
        );
        assert_eq!(
            state.queue,
            [Some(self.header_drive), None, None, None, None, None]
        );
        assert_eq!(
            (state.values_len, state.values_capacity, state.values),
            (0, 2, [None; 2])
        );
        assert_eq!((state.held, state.left_operand), (None, None));
        assert_eq!(
            (
                state.frame_count,
                state.frame_capacity,
                state.slot_count,
                state.slot_capacity
            ),
            (1, 2, 2, 2)
        );
    }
}

fn assert_old_vacated(rows: &[ReuseRow], old: LocalPublication) {
    let cut = rows
        .iter()
        .position(|row| row.phase == ReusePhase::ReusedLocalCut)
        .unwrap();
    assert_eq!(rows[cut].before, rows[cut].after);
    assert_eq!(
        rows[cut].gate,
        Some(CalleeGate {
            kind: NextGate::Storage,
            prospective: 1264
        })
    );
    assert!(rows[..=cut].iter().all(|row| row.after.vacancy.is_none()));
    let vacancy = &rows[cut + 1];
    assert_eq!(vacancy.phase, ReusePhase::VacateOld);
    assert_eq!(
        vacancy.before.backedge.commit.machine.next.local_state,
        FirstNextSlot::Available(old.value)
    );
    assert_eq!(vacancy.after.vacancy, Some(old));
    assert_eq!(
        vacancy.after.backedge.commit.machine.next.local_state,
        FirstNextSlot::Uninitialized
    );
    assert!(rows[cut + 1..]
        .iter()
        .all(|row| row.after.vacancy == Some(old)));
}

#[test]
fn through_third_iteration_checks_backedges_recurrence_and_false_arm() {
    let retained = request(FunctionId(2));
    let attempt = retained.begin_attempt(WORK, STORAGE).unwrap();
    let admitted = admit_accounted(&attempt).unwrap();
    let original = OriginalLoop::derive(&admitted);
    let mut checked_commit = None;
    let mut stages = Vec::new();
    lower_accounted_through_third(&admitted, |fault| match fault {
        CandidateFault::FirstJoinedCommitChecked(rows) => {
            checked_commit = Some(rows.last().unwrap().after);
        }
        CandidateFault::FirstJoinedGotoChecked(rows) => {
            original.assert_goto(rows, checked_commit.take().unwrap(), 33);
            original.assert_header(rows.last().unwrap().after, 1, 33, 13, 63);
            eprintln!(
                "checked diagnostic backedge 1 fuel 33 frame 0 {:?}:0 pending {:?} {:?} next {:?} storage 1264",
                original.header,
                original.header_drive,
                original.record(13, 63),
                original.publication(1).value,
            );
            stages.push((1, "Goto"));
        }
        CandidateFault::ReusedNext(rows) => {
            assert_old_vacated(&rows, original.publication(1));
            stages.push((2, "vacancy"));
        }
        CandidateFault::FollowingReuse(2, rows) => {
            assert_old_vacated(&rows, original.publication(2));
            stages.push((3, "vacancy"));
        }
        CandidateFault::ReusedEntry(occurrence @ (2 | 3), rows) => {
            let end = rows.last().unwrap().after;
            let frame = end.frame.unwrap();
            assert_eq!(frame.frame, u32::from(occurrence) + 1);
            assert_eq!(frame.function, original.step);
            assert_eq!(
                frame.parameter_value,
                Some(original.publication(occurrence - 1).value)
            );
            assert!(!end.argument_completion);
            stages.push((occurrence, "entry"));
        }
        CandidateFault::ReusedBody(occurrence @ (2 | 3), rows) => {
            let end = rows.last().unwrap();
            assert_eq!(end.phase, StepBodyPhase::RetireFrame);
            assert!(end.after.frame.is_none());
            let state = end.after.next.machine.machine;
            assert_eq!(
                (state.steps, state.storage, state.queue_len),
                (if occurrence == 2 { 45 } else { 69 }, 1264, 2)
            );
            assert_eq!(
                state.values,
                [Some(original.publication(occurrence).value), None]
            );
            stages.push((occurrence, "Return"));
        }
        CandidateFault::ReusedCommit(occurrence @ (2 | 3), rows) => {
            let end = rows.last().unwrap();
            let publication = original.publication(occurrence);
            assert_eq!(end.phase, ScalarCommitPhase::PublishLocal);
            assert_eq!(end.after.publication, Some(publication));
            assert_eq!(
                end.after.machine.next.local_state,
                FirstNextSlot::Available(publication.value)
            );
            stages.push((occurrence, "publication"));
        }
        CandidateFault::ReusedBackedge(occurrence @ (2 | 3), rows) => {
            let branch = rows
                .iter()
                .find(|row| row.phase == BackedgePhase::SelectBlock)
                .unwrap();
            assert_eq!(branch.task, original.select);
            assert_eq!(
                branch.before.commit.machine.next.machine.pending_predicate,
                Some(occurrence == 2)
            );
            assert_eq!(
                branch.after.commit.machine.next.machine.block,
                if occurrence == 2 {
                    original.then_arm
                } else {
                    original.else_arm
                }
            );
            let mut writes = rows
                .iter()
                .filter(|row| row.phase == BackedgePhase::PublishField);
            let arm = writes.next().unwrap();
            let joined = writes.next().unwrap();
            assert!(writes.next().is_none());
            let (x, before, after) = if occurrence == 2 {
                (16, 63, 62)
            } else {
                (18, 62, 61)
            };
            assert_eq!(
                arm.after.commit.machine.next.machine.slot_value,
                original.record(x, before)
            );
            assert_eq!(
                joined.after.commit.machine.next.machine.slot_value,
                original.record(x, after)
            );
            assert_eq!(joined.task, original.joined.before_dispatch[1]);
            let jump = rows
                .iter()
                .rposition(|row| row.phase == BackedgePhase::FollowGoto)
                .unwrap();
            let goto = &rows[jump - 2..=jump + 1];
            let fuel = if occurrence == 2 { 57 } else { 83 };
            original.assert_goto(goto, joined.after, fuel);
            original.assert_header(goto.last().unwrap().after, occurrence, fuel, x, after);
            stages.push((occurrence, "branch and writes"));
        }
        CandidateFault::ThirdIterationFalseArmRows(rows) => {
            let calculation = rows
                .iter()
                .find(|row| row.phase == BackedgePhase::Subtract)
                .unwrap();
            assert_eq!(calculation.task, original.false_binary);
            let before = calculation.before.commit.machine.next.machine.machine;
            assert_eq!(
                (before.held, before.left_operand),
                (
                    Some(CalleeValue::Raw(1)),
                    Some(CalleeValue::Range(original.word, 19))
                )
            );
            assert_eq!(
                calculation.after.commit.machine.next.machine.machine.held,
                Some(CalleeValue::Range(original.word, 18))
            );
            let write = rows.last().unwrap();
            assert_eq!(write.phase, BackedgePhase::PublishField);
            assert_eq!(write.task, original.false_commit);
            assert_eq!(
                write.origin,
                Origin {
                    span: original.false_commit.origin,
                    kind: OriginKind::Statement
                }
            );
            assert_eq!(
                write.before.commit.machine.next.machine.slot_value,
                original.record(16, 62)
            );
            assert_eq!(
                write.after.commit.machine.next.machine.slot_value,
                original.record(18, 62)
            );
            stages.push((3, "false-arm arithmetic"));
        }
        CandidateFault::ThirdIterationBackedgeChecked(rows) => {
            let endpoint = rows.last().unwrap();
            assert_eq!(
                (endpoint.phase, endpoint.task),
                (BackedgePhase::QueueTask, original.joined.before_dispatch[0])
            );
            original.assert_header(endpoint.after, 3, 83, 18, 61);
            eprintln!(
                "checked diagnostic backedge 3 fuel 83 frame 0 {:?}:0 pending {:?} {:?} next {:?} storage 1264",
                original.header,
                original.header_drive,
                original.record(18, 61),
                original.publication(3).value,
            );
            stages.push((3, "checked Goto"));
        }
        CandidateFault::CheckedThirdIterationCuts(rows) => {
            let first = rows
                .iter()
                .position(|row| row.kind == NextGate::Fuel && row.prospective == 33)
                .unwrap();
            let interval = &rows[first..];
            // 51 original charges, 32 expression-depth checks, two callee
            // depth checks and 42 storage cuts.
            assert_eq!(interval.len(), 127);
            for (kind, expected) in [
                (NextGate::Fuel, 51),
                (NextGate::ExpressionDepth, 32),
                (NextGate::CallDepth, 2),
                (NextGate::Storage, 42),
            ] {
                assert_eq!(
                    interval.iter().filter(|row| row.kind == kind).count(),
                    expected
                );
            }
            let fuel = interval.iter().filter(|row| row.kind == NextGate::Fuel);
            assert!(fuel
                .map(|row| (row.before, row.prospective))
                .eq((32..83).map(|before| (before, before + 1))));
            for (index, occurrence) in [(0, 32), (interval.len() - 1, 82)] {
                let row = &interval[index];
                assert_eq!((row.kind, row.site), (NextGate::Fuel, CutSite::Charge));
                assert_eq!(
                    (row.operation, row.occurrence),
                    (original.header_drive.operation, occurrence)
                );
                assert_eq!((row.origin, row.expression), (original.goto_origin, None));
            }
            let mut receipt = String::from(
                "checked diagnostic cuts begin\nordinal\toperation\tkind\tsite\tbefore\tprospective\torigin\texpression\n",
            );
            for row in interval {
                writeln!(
                    receipt,
                    "{}\t{}\t{:?}\t{:?}\t{}\t{}\t{:?}\t{:?}",
                    row.occurrence,
                    row.operation,
                    row.kind,
                    row.site,
                    row.before,
                    row.prospective,
                    row.origin,
                    row.expression,
                )
                .unwrap();
            }
            receipt.push_str("checked diagnostic cuts end\n");
            eprint!("{receipt}");
            stages.push((3, "checked ledger"));
        }
        CandidateFault::FollowingReuse(3.., _)
        | CandidateFault::ReusedEntry(4.., _)
        | CandidateFault::ReusedBackedge(4.., _) => panic!("fourth loop condition was crossed"),
        _ => {}
    })
    .unwrap();
    assert_eq!(
        stages,
        [
            (1, "Goto"),
            (2, "vacancy"),
            (2, "entry"),
            (2, "Return"),
            (2, "publication"),
            (2, "branch and writes"),
            (3, "vacancy"),
            (3, "entry"),
            (3, "Return"),
            (3, "publication"),
            (3, "false-arm arithmetic"),
            (3, "branch and writes"),
            (3, "checked Goto"),
            (3, "checked ledger"),
        ],
    );
    drop(admitted);
    attempt.finish_closed().unwrap();
    assert_eq!(retained.attempt_storage_snapshot().0, 0);
}

#[test]
fn through_third_iteration_rejects_statement_owned_header_drive() {
    let retained = request(FunctionId(2));
    let attempt = retained.begin_attempt(WORK, STORAGE).unwrap();
    let admitted = admit_accounted(&attempt).unwrap();
    let original = OriginalLoop::derive(&admitted);
    let mut injected = false;
    let result = lower_accounted_through_third(&admitted, |fault| {
        assert!(!injected, "corrupted successor reached a later stage");
        if let CandidateFault::FirstJoinedGotoRows(rows) = fault {
            let enqueue = rows.last_mut().unwrap();
            assert_eq!(enqueue.phase, BackedgePhase::QueueTask);
            let state = &mut enqueue.after.commit.machine.next.machine.machine;
            assert_eq!(state.queue[0], Some(original.header_drive));
            // Preserve the target, timing and queue geometry, but substitute
            // the just-consumed statement-owned Drive for its Goto successor.
            state.queue[0] = Some(original.joined.before_dispatch[0]);
            injected = true;
        }
    });
    assert!(injected);
    assert_eq!(
        result,
        Err(ExecutionError::integrity(
            "N1 original compute first backedge"
        ))
    );
    let failure = result.unwrap_err();
    let balance = attempt.remaining();
    assert_eq!(
        lower_accounted_through_third(&admitted, |_| panic!("failed Goto resumed")),
        Err(failure.clone())
    );
    assert_eq!(attempt.remaining(), balance);
    drop(admitted);
    assert_eq!(attempt.finish_closed(), Err(failure));
    assert_eq!(retained.attempt_storage_snapshot().0, 0);
}

#[test]
fn through_third_iteration_rejects_raw_next_in_false_arm_custody() {
    let retained = request(FunctionId(2));
    let attempt = retained.begin_attempt(WORK, STORAGE).unwrap();
    let admitted = admit_accounted(&attempt).unwrap();
    let original = OriginalLoop::derive(&admitted);
    let mut injected = false;
    let result = lower_accounted_through_third(&admitted, |fault| {
        if injected {
            assert!(
                matches!(fault, CandidateFault::ReusedBackedge(3, _)),
                "corrupted false arm reached a later stage"
            );
            return;
        }
        if let CandidateFault::ThirdIterationFalseArmRows(rows) = fault {
            let take = rows
                .iter_mut()
                .find(|row| row.phase == BackedgePhase::TakeLeft)
                .unwrap();
            assert_eq!(take.task, original.false_binary);
            let state = &mut take.after.commit.machine.next.machine.machine;
            assert_eq!(
                (state.held, state.left_operand),
                (
                    Some(CalleeValue::Raw(1)),
                    Some(CalleeValue::Range(original.word, 19))
                )
            );
            // The same number in the same detached role no longer carries
            // the original named Word range identity.
            state.left_operand = Some(CalleeValue::Raw(19));
            injected = true;
        }
    });
    assert!(injected);
    assert_eq!(
        result,
        Err(ExecutionError::integrity(
            "N1 original compute first backedge"
        ))
    );
    let failure = result.unwrap_err();
    let balance = attempt.remaining();
    assert_eq!(
        lower_accounted_through_third(&admitted, |_| panic!("failed false arm resumed")),
        Err(failure.clone())
    );
    assert_eq!(attempt.remaining(), balance);
    drop(admitted);
    assert_eq!(attempt.finish_closed(), Err(failure));
    assert_eq!(retained.attempt_storage_snapshot().0, 0);
}
