use super::{
    check_root_return_storage_cuts, first_joined_binary_controls::original_binary,
    lower_accounted_compute_completion, request, CandidateFault, FunctionId, STORAGE, WORK,
};
use crate::{
    ast::BinaryOp,
    execution::{
        contract::{Contract, Role},
        native::{
            accounted_compute_cut_ledger::{ComputeCut, CutSite},
            accounted_machine_callee::{CalleeGate, CalleeValue},
            accounted_machine_first_backedge::{BackedgePhase, BackedgeRow, RootReturnState},
            accounted_machine_first_next::FirstNextSlot,
            accounted_machine_next::{NextGate, NextPayload, NextTask, NextTaskKind},
            accounted_machine_reused_next::ReusePhase,
            accounted_machine_scalar_commit::{LocalPublication, ScalarCommitPhase},
            accounted_machine_step_body::StepBodyPhase,
            accounted_machine_step_entry::StepEntryPhase,
            admit::{admit_accounted, AdmittedAttempt},
        },
        ErrorKind,
    },
    hir::{ExprKind, ExprType, FieldId, ParameterId, Place, RangeTypeId, RecordId, TypedExpr},
    lexer::Span,
    mir::{BasicBlockId, Origin, OriginKind, Statement, Terminator},
};
use std::fmt::Write;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct State {
    x: i64,
    left: i64,
}

struct Iteration {
    before: State,
    next: i64,
    arm: BasicBlockId,
    after: State,
}

struct OriginalCompute {
    record: RecordId,
    fields: [(FieldId, RangeTypeId); 2],
    x: FieldId,
    word: RangeTypeId,
    steps: RangeTypeId,
    step: FunctionId,
    step_parameter: ParameterId,
    step_return: NextTask,
    publication: LocalPublication,
    inner_select: NextTask,
    header_select: NextTask,
    header_block: BasicBlockId,
    body: BasicBlockId,
    exit: BasicBlockId,
    header_drive: NextTask,
    arm_commits: [NextTask; 2],
    joined_commit: NextTask,
    root_return: NextTask,
    iterations: Vec<Iteration>,
}

fn operation(
    contract: &Contract<'_>,
    function: FunctionId,
    block: BasicBlockId,
    statement: usize,
    role: Role,
    span: Span,
) -> u32 {
    let mut matching = contract.sites().iter().filter(|site| {
        (
            site.function,
            site.block,
            site.statement,
            site.role,
            site.origin,
        ) == (function, block, statement, role, span)
    });
    let ordinal = matching.next().expect("original Contract site").ordinal;
    assert!(matching.next().is_none());
    let closure_position = contract
        .functions()
        .iter()
        .position(|id| *id == function)
        .unwrap();
    u32::try_from(ordinal + closure_position + 1).unwrap()
}

fn binary(expr: &TypedExpr, operator: BinaryOp) -> (&TypedExpr, &TypedExpr) {
    let ExprKind::Binary { op, left, right } = &expr.kind else {
        panic!("missing original Binary")
    };
    assert_eq!(*op, operator);
    (left, right)
}

fn raw(expr: &TypedExpr) -> i64 {
    let ExprKind::IntegerLiteral(value) = expr.kind else {
        panic!("missing original raw literal")
    };
    assert_eq!(expr.ty, ExprType::IntegerLiteral);
    value
}

fn owned_field(expr: &TypedExpr, at: Place, record: RecordId, field: FieldId, ty: RangeTypeId) {
    assert!(
        matches!(expr.kind, ExprKind::CopyFieldRead { owner, record: r, field: f }
        if (owner, r, f) == (at, record, field))
    );
    assert_eq!(expr.ty, ExprType::Range(ty));
}

impl OriginalCompute {
    fn derive(admitted: &AdmittedAttempt<'_, '_>) -> Self {
        let joined = original_binary(admitted);
        let [incoming, joined_commit, _] = joined.before_dispatch;
        let contract = admitted.contract();
        let executable = contract.executable;
        let root = admitted.attempt().root();
        let compute = executable.function(root).unwrap();
        let entry = compute.block(compute.entry());
        let [Statement::Let {
            local: owner,
            initializer: initial,
            ..
        }] = entry.statements()
        else {
            panic!("missing original state Let")
        };
        let Terminator::Goto { target: header } = entry.terminator() else {
            panic!("missing initial Goto")
        };
        let ExprKind::Call {
            function: seed,
            arguments,
        } = &initial.kind
        else {
            panic!("missing original seed Call")
        };
        assert!(arguments.is_empty());
        let seed = executable.function(*seed).unwrap();
        let Terminator::Return { value: constructor } = seed.block(seed.entry()).terminator()
        else {
            panic!("missing seed Return")
        };
        let ExprKind::RecordConstruct {
            record,
            fields: written,
        } = &constructor.kind
        else {
            panic!("missing seed constructor")
        };
        let CalleeValue::Record(declared, [(x, word, _), (left, steps, _)]) =
            joined.retained_record
        else {
            panic!("missing original State, Word and Steps")
        };
        assert_eq!(*record, declared);
        let [first, second] = written.as_slice() else {
            panic!("both original fields must be written")
        };
        let mut initial_state = State { x: 0, left: 0 };
        let fields = [first, second].map(|init| {
            let ExprKind::FormedRangeLiteral(value) = init.value.kind else {
                panic!("seed field must be a formed nominal literal")
            };
            let range = if init.field == x {
                initial_state.x = value;
                word
            } else {
                assert_eq!(init.field, left);
                initial_state.left = value;
                steps
            };
            assert_eq!(init.value.ty, ExprType::Range(range));
            (init.field, range)
        });
        assert_ne!(fields[0], fields[1]);
        let original_header = compute.block(*header);
        let Terminator::Branch {
            condition,
            then_target: body,
            else_target: exit,
        } = original_header.terminator()
        else {
            panic!("missing original header Branch")
        };
        let (threshold, test_left) = binary(condition, BinaryOp::LessEqual);
        owned_field(test_left, Place::Local(*owner), *record, left, steps);
        let minimum = raw(threshold);

        let body_block = compute.block(*body);
        let [Statement::Let {
            local: next,
            initializer,
            ..
        }] = body_block.statements()
        else {
            panic!("missing original next Let")
        };
        assert_eq!(joined.publication.local, *next);
        let ExprKind::Call {
            function: step,
            arguments,
        } = &initializer.kind
        else {
            panic!("missing original step Call")
        };
        let [argument] = arguments.as_slice() else {
            panic!("step has one argument")
        };
        owned_field(argument, Place::Local(*owner), *record, x, word);
        let step_body = executable.function(*step).unwrap();
        let step_block = step_body.block(step_body.entry());
        let Terminator::Return { value: step_result } = step_block.terminator() else {
            panic!("missing original step Return")
        };
        let (parameter, subtrahend) = binary(step_result, BinaryOp::Subtract);
        assert_eq!(
            (step_result.ty, parameter.ty),
            (ExprType::Range(word), ExprType::Range(word))
        );
        let ExprKind::Parameter(step_parameter) = parameter.kind else {
            panic!("missing step parameter")
        };
        let step_shift = raw(subtrahend);
        let step_origin = executable.origin(*step, step_body.entry()).unwrap();
        let step_return = NextTask {
            kind: NextTaskKind::Return,
            operation: operation(
                contract,
                *step,
                step_body.entry(),
                step_block.statements().len(),
                Role::Terminator,
                step_origin.span,
            ),
            origin: step_origin.span,
            ..incoming
        };

        let Terminator::Branch {
            condition,
            then_target: yes,
            else_target: no,
        } = body_block.terminator()
        else {
            panic!("missing original inner Branch")
        };
        let (tested_next, limit) = binary(condition, BinaryOp::LessEqual);
        assert!(matches!(tested_next.kind, ExprKind::Local(local) if local == *next));
        assert_eq!(tested_next.ty, ExprType::Range(word));
        let limit = raw(limit);
        let arm = |block| {
            let original = compute.block(block);
            let [Statement::CopyFieldAssign {
                owner: local,
                record: dest_record,
                field,
                value,
                span,
                ..
            }] = original.statements()
            else {
                panic!("missing original arm assignment")
            };
            assert_eq!((*local, *dest_record, *field), (*owner, *record, x));
            assert_eq!(value.ty, ExprType::Range(word));
            assert!(
                matches!(original.terminator(), Terminator::Goto { target } if *target == joined.block)
            );
            let task = NextTask {
                kind: NextTaskKind::Commit,
                operation: operation(contract, root, block, 0, Role::Statement, *span),
                origin: *span,
                payload: NextPayload::CommitField {
                    frame: 0,
                    local: *owner,
                    record: *record,
                    field: x,
                    block,
                    statement: 0,
                },
                ..incoming
            };
            (task, value)
        };
        let (then_commit, then_value) = arm(*yes);
        assert!(matches!(then_value.kind, ExprKind::Local(local) if local == *next));
        let (else_commit, else_value) = arm(*no);
        let (false_next, reduction) = binary(else_value, BinaryOp::Subtract);
        assert!(matches!(false_next.kind, ExprKind::Local(local) if local == *next));
        assert_eq!(false_next.ty, ExprType::Range(word));
        let reduction = raw(reduction);
        let join = compute.block(joined.block);
        let [Statement::CopyFieldAssign {
            value: decrement, ..
        }] = join.statements()
        else {
            panic!("missing original joined decrement")
        };
        let (joined_left, decrement_by) = binary(decrement, BinaryOp::Subtract);
        owned_field(joined_left, Place::Local(*owner), *record, left, steps);
        let decrement_by = raw(decrement_by);
        assert!(decrement_by > 0);
        assert!(matches!(join.terminator(), Terminator::Goto { target } if target == header));

        let returning = compute.block(*exit);
        let Terminator::Return { value: returned } = returning.terminator() else {
            panic!("missing original compute Return")
        };
        assert!(matches!(returned.kind, ExprKind::Local(local) if local == *owner));
        assert_eq!(returned.ty, ExprType::Record(*record));
        let terminator_task = |block, kind, payload| {
            let pos = compute.block(block).statements().len();
            let origin = executable.origin(root, block).unwrap();
            NextTask {
                kind,
                operation: operation(contract, root, block, pos, Role::Terminator, origin.span),
                origin: origin.span,
                payload,
                ..incoming
            }
        };

        // Walk the source recurrence from its constructor, using the branch
        // and operator inputs derived above. This is an expected-value oracle,
        // separate from both the runtime and the proposed diagnostic rows.
        let checked_subtract = |value, operand, ty| {
            let bounds = executable.program.range(ty);
            let result = i128::from(value) - i128::from(operand);
            assert!((i128::from(bounds.min)..=i128::from(bounds.max)).contains(&result));
            i64::try_from(result).unwrap()
        };
        let mut iterations = Vec::new();
        let mut before = initial_state;
        for _ in 0..=initial_state.left {
            if minimum > before.left {
                break;
            }
            let next = checked_subtract(before.x, step_shift, word);
            let (arm, x) = if next <= limit {
                (*yes, next)
            } else {
                (*no, checked_subtract(next, reduction, word))
            };
            let after = State {
                x,
                left: checked_subtract(before.left, decrement_by, steps),
            };
            iterations.push(Iteration {
                before,
                next,
                arm,
                after,
            });
            before = after;
        }
        assert!(
            minimum > before.left,
            "source recurrence must reach the false header"
        );
        assert_eq!((iterations.len(), before), (64, State { x: 140, left: 0 }));

        Self {
            record: *record,
            fields,
            x,
            word,
            steps,
            step: *step,
            step_parameter,
            step_return,
            publication: joined.publication,
            inner_select: terminator_task(
                *body,
                NextTaskKind::Select,
                NextPayload::Select {
                    then_target: *yes,
                    else_target: *no,
                },
            ),
            header_select: terminator_task(
                *header,
                NextTaskKind::Select,
                NextPayload::Select {
                    then_target: *body,
                    else_target: *exit,
                },
            ),
            header_block: *header,
            body: *body,
            exit: *exit,
            header_drive: terminator_task(joined.block, NextTaskKind::Drive, NextPayload::None),
            arm_commits: [then_commit, else_commit],
            joined_commit,
            root_return: terminator_task(*exit, NextTaskKind::Return, NextPayload::None),
            iterations,
        }
    }

    fn at(&self, occurrence: u8) -> &Iteration {
        &self.iterations[usize::from(occurrence - 1)]
    }

    fn generation(&self, occurrence: u8) -> LocalPublication {
        LocalPublication {
            occurrence,
            value: CalleeValue::Range(self.word, self.at(occurrence).next),
            ..self.publication
        }
    }

    fn value(&self, state: State) -> CalleeValue {
        CalleeValue::Record(
            self.record,
            self.fields.map(|(id, ty)| {
                let value = if id == self.x { state.x } else { state.left };
                (id, ty, value)
            }),
        )
    }

    fn assert_goto(&self, goto: &[BackedgeRow], occurrence: u8) {
        let [pop, fuel, follow, row] = goto else {
            panic!("four original joined Goto rows")
        };
        use BackedgePhase::{FollowGoto, Fuel, PopTask, QueueTask};
        assert_eq!(
            [pop.phase, fuel.phase, follow.phase, row.phase],
            [PopTask, Fuel, FollowGoto, QueueTask]
        );
        let incoming = NextTask {
            kind: NextTaskKind::Drive,
            payload: NextPayload::None,
            ..self.joined_commit
        };
        assert!(
            goto.iter().all(|row| row.task == incoming),
            "occurrence {occurrence}"
        );
        assert_eq!(
            pop.origin,
            Origin {
                span: incoming.origin,
                kind: OriginKind::Statement
            }
        );
        assert!(goto[1..].iter().all(|row| row.origin
            == Origin {
                span: self.header_drive.origin,
                kind: OriginKind::While
            }));
        let before_fuel = fuel.before.commit.machine.next.machine.machine.steps;
        assert_eq!(
            fuel.after.commit.machine.next.machine.machine.steps,
            before_fuel + 1
        );
        assert_eq!(
            [pop.gate, fuel.gate, follow.gate, row.gate],
            [
                None,
                Some(CalleeGate {
                    kind: NextGate::Fuel,
                    prospective: before_fuel + 1
                }),
                None,
                None
            ]
        );
        assert_eq!(
            pop.before.commit.machine.next.machine.machine.queue,
            [Some(incoming), None, None, None, None, None]
        );
        assert_eq!(
            pop.after.commit.machine.next.machine.machine.queue,
            [None; 6]
        );
        assert_eq!(
            (pop.after, fuel.after, follow.after),
            (fuel.before, follow.before, row.before)
        );
        let state = row.after.commit.machine.next;
        assert_eq!(row.after.root_return, RootReturnState::Live);
        assert_eq!(
            row.after.commit.publication,
            Some(self.generation(occurrence))
        );
        assert_eq!(
            state.local_state,
            FirstNextSlot::Available(self.generation(occurrence).value)
        );
        assert_eq!(
            state.machine.slot_value,
            self.value(self.at(occurrence).after)
        );
        assert_eq!(
            (state.machine.block, state.machine.machine.statement_cursor),
            (self.header_block, 0)
        );
        assert_eq!(
            state.machine.machine.queue,
            [Some(self.header_drive), None, None, None, None, None]
        );
        assert_eq!(state.machine.machine.values, [None; 2]);
        assert_eq!(
            (
                state.machine.machine.held,
                state.machine.machine.left_operand
            ),
            (None, None)
        );
        assert_eq!(
            (state.machine.predicate, state.machine.pending_predicate),
            (None, None)
        );
        assert_eq!(
            (
                state.machine.machine.queue_len,
                state.machine.machine.frame_count,
                state.machine.machine.storage
            ),
            (1, 1, 1264)
        );
    }

    fn assert_iteration(&self, rows: &[BackedgeRow], occurrence: u8) -> u64 {
        let current = self.at(occurrence);
        let next = Some(self.generation(occurrence));
        let last = occurrence as usize == self.iterations.len();
        let mut branches = rows
            .iter()
            .filter(|row| row.phase == BackedgePhase::SelectBlock);
        for (task, block) in [
            (self.inner_select, current.arm),
            (self.header_select, if last { self.exit } else { self.body }),
        ] {
            let row = branches.next().expect("original branch selection");
            let NextPayload::Select { then_target, .. } = task.payload else {
                unreachable!()
            };
            assert_eq!(row.task, task);
            assert_eq!(
                row.before.commit.machine.next.machine.pending_predicate,
                Some(block == then_target)
            );
            assert_eq!(row.after.commit.machine.next.machine.block, block);
        }
        assert!(branches.next().is_none());

        let mut writes = rows
            .iter()
            .filter(|row| row.phase == BackedgePhase::PublishField);
        let first = writes.next().unwrap();
        let joined = writes.next().unwrap();
        assert!(writes.next().is_none());
        let arm_task = self.arm_commits.into_iter().find(|task| {
            matches!(task.payload, NextPayload::CommitField { block, .. } if block == current.arm)
        }).unwrap();
        let after_arm = State {
            x: current.after.x,
            left: current.before.left,
        };
        for (row, task, before, after) in [
            (first, arm_task, current.before, after_arm),
            (joined, self.joined_commit, after_arm, current.after),
        ] {
            assert_eq!(row.task, task);
            assert_eq!(
                (row.before.commit.publication, row.after.commit.publication),
                (next, next)
            );
            assert_eq!(
                row.before.commit.machine.next.machine.slot_value,
                self.value(before)
            );
            assert_eq!(
                row.after.commit.machine.next.machine.slot_value,
                self.value(after)
            );
        }
        let jump = rows
            .iter()
            .rposition(|row| row.phase == BackedgePhase::FollowGoto)
            .unwrap();
        let goto = &rows[jump - 2..=jump + 1];
        self.assert_goto(goto, occurrence);
        goto.last()
            .unwrap()
            .after
            .commit
            .machine
            .next
            .machine
            .machine
            .steps
    }

    fn assert_delivery(
        &self,
        rows: &[BackedgeRow],
        occurrence: u8,
        admitted: &AdmittedAttempt<'_, '_>,
    ) {
        check_root_return_storage_cuts(rows, admitted);
        let tail = &rows[rows.len() - 15..];
        let end = tail.last().unwrap();
        assert_eq!(end.task, self.root_return);
        assert_eq!(
            (end.before.root_return, end.after.root_return),
            (RootReturnState::Retired, RootReturnState::Delivered)
        );
        assert_eq!(end.phase, BackedgePhase::DeliverRootReturn);
        assert_eq!(
            end.after.commit.publication,
            Some(self.generation(occurrence))
        );
        assert_eq!(
            end.after.commit.machine.next.local_state,
            FirstNextSlot::Absent
        );
        let retired = end.after.commit.machine;
        let state = retired.next.machine.machine;
        assert_eq!((retired.frame, retired.argument_completion), (None, false));
        assert_eq!(
            (
                state.steps,
                state.storage,
                state.frame_count,
                state.slot_count,
                state.slot_capacity,
                state.queue_len,
                state.values_len
            ),
            (1675, 1088, 0, 0, 0, 0, 0)
        );
        assert_eq!(
            (state.queue, state.values, state.left_operand),
            ([None; 6], [None; 2], None)
        );
        assert_eq!(state.held, Some(self.value(self.at(occurrence).after)));

        let exit = rows
            .iter()
            .rev()
            .find(|row| row.phase == BackedgePhase::SelectBlock)
            .unwrap();
        assert!(std::ptr::eq(rows.get(rows.len() - 17).unwrap(), exit));
        let comparison = rows
            .iter()
            .rev()
            .find(|row| row.phase == BackedgePhase::Compare)
            .unwrap();
        let before = comparison.before.commit.machine.next.machine.machine;
        assert_eq!(
            (before.held, before.left_operand),
            (
                Some(CalleeValue::Range(self.steps, 0)),
                Some(CalleeValue::Raw(1))
            )
        );
        assert_eq!(
            exit.before.commit.machine.next.machine.pending_predicate,
            Some(false)
        );
        assert_eq!(exit.after.commit.machine.next.machine.block, self.exit);
    }
}

fn interval_cuts(original: &OriginalCompute, rows: &[ComputeCut]) -> String {
    assert_eq!(rows.len(), 4258);
    let begin = rows
        .iter()
        .position(|cut| cut.kind == NextGate::Fuel && cut.before == 83)
        .unwrap();
    assert_eq!(begin, 216, "third backedge cut count");
    let cuts = &rows[begin..];
    assert_eq!(cuts.len(), 4042);
    assert_eq!(
        (cuts[0].operation, cuts[0].site, cuts[0].prospective),
        (original.header_select.operation, CutSite::Charge, 84)
    );
    assert!(cuts
        .iter()
        .filter(|cut| cut.kind == NextGate::Fuel)
        .map(|cut| (cut.before, cut.prospective))
        .eq((83..1675).map(|before| (before, before + 1))));
    for (kind, count) in [
        (NextGate::Fuel, 1592),
        (NextGate::CallDepth, 61),
        (NextGate::ExpressionDepth, 1041),
        (NextGate::Storage, 1348),
    ] {
        assert_eq!(cuts.iter().filter(|cut| cut.kind == kind).count(), count);
    }
    let mut receipt = String::from(
        "checked completion cuts begin\nordinal\toperation\tkind\tsite\tbefore\tprospective\torigin\texpression\n",
    );
    for cut in rows {
        writeln!(
            receipt,
            "{}\t{}\t{:?}\t{:?}\t{}\t{}\t{:?}\t{:?}",
            cut.occurrence,
            cut.operation,
            cut.kind,
            cut.site,
            cut.before,
            cut.prospective,
            cut.origin,
            cut.expression
        )
        .unwrap();
    }
    receipt.push_str("checked completion cuts end\n");
    receipt
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Vacancy,
    Entry,
    Return,
    Commit,
    Backedge,
}

#[test]
fn compute_completion_checks_recurrence_and_ordered_cuts() {
    let retained = request(FunctionId(2));
    let attempt = retained.begin_attempt(WORK, STORAGE).unwrap();
    let admitted = admit_accounted(&attempt).unwrap();
    let original = OriginalCompute::derive(&admitted);
    let mut boundary = false;
    let mut stage = (4, Stage::Vacancy);
    let mut cut_receipt = None;
    let mut receipt = String::from("checked completion occurrences begin\noccurrence\tinput_x\tinput_left\tnext_word\tarm\tx\tleft\tbackedge_fuel\n");

    lower_accounted_compute_completion(&admitted, |view| match view {
        CandidateFault::ThirdBackedgeFromFullRows(rows) => {
            assert!(!boundary);
            original.assert_goto(rows, 3);
            assert_eq!(
                rows.last()
                    .unwrap()
                    .after
                    .commit
                    .machine
                    .next
                    .machine
                    .machine
                    .steps,
                83
            );
            boundary = true;
        }
        CandidateFault::FollowingReuse(previous @ 3..=63, rows) => {
            assert!(boundary);
            assert_eq!(stage, (previous + 1, Stage::Vacancy));
            let source = original.generation(previous);
            let cut = rows
                .iter()
                .position(|row| row.phase == ReusePhase::ReusedLocalCut)
                .unwrap();
            let reserve = rows[cut];
            assert_eq!(reserve.before, reserve.after);
            assert_eq!(
                reserve.gate,
                Some(CalleeGate {
                    kind: NextGate::Storage,
                    prospective: 1264
                })
            );
            assert_eq!(
                reserve.after.backedge.commit.machine.next.local_state,
                FirstNextSlot::Available(source.value)
            );
            assert!(rows[..=cut].iter().all(|row| row.after.vacancy.is_none()));
            let vacancy = rows[cut + 1];
            assert_eq!(vacancy.phase, ReusePhase::VacateOld);
            assert_eq!(
                vacancy.after.backedge.commit.machine.next.local_state,
                FirstNextSlot::Uninitialized
            );
            assert!(rows[cut + 1..]
                .iter()
                .all(|row| row.after.vacancy == Some(source)));
            stage.1 = Stage::Entry;
        }
        CandidateFault::ReusedEntry(current @ 4..=64, rows) => {
            assert_eq!(stage, (current, Stage::Entry));
            let state = rows.last().unwrap().after;
            let frame = state.frame.unwrap();
            assert_eq!(
                (frame.frame, frame.function, frame.parameter),
                (
                    u32::from(current) + 1,
                    original.step,
                    original.step_parameter
                )
            );
            assert_eq!(
                frame.parameter_value,
                Some(CalleeValue::Range(
                    original.word,
                    original.at(current).before.x
                ))
            );
            assert_eq!(
                state.next.machine.slot_value,
                original.value(original.at(current).before)
            );
            assert_eq!(
                (state.next.local_state, state.argument_completion),
                (FirstNextSlot::Uninitialized, false)
            );
            assert_eq!(
                (
                    state.next.machine.machine.frame_count,
                    state.next.machine.machine.storage
                ),
                (2, 1328)
            );
            let reserve = rows
                .iter()
                .find(|r| r.phase == StepEntryPhase::ReserveParameter)
                .unwrap();
            assert_eq!(
                reserve.gate,
                Some(CalleeGate {
                    kind: NextGate::Storage,
                    prospective: 1328
                })
            );
            stage.1 = Stage::Return;
        }
        CandidateFault::ReusedBody(current @ 4..=64, rows) => {
            assert_eq!(stage, (current, Stage::Return));
            let end = rows.last().unwrap();
            assert_eq!(end.phase, StepBodyPhase::RetireFrame);
            assert_eq!(
                end.task,
                NextTask {
                    frame: u32::from(current) + 1,
                    ..original.step_return
                }
            );
            assert!(end.before.frame.is_some() && end.after.frame.is_none());
            assert_eq!(end.after.next.local_state, FirstNextSlot::Uninitialized);
            let state = end.after.next.machine.machine;
            assert_eq!(
                (state.frame_count, state.storage, state.queue_len),
                (1, 1264, 2)
            );
            assert_eq!(
                state.values,
                [Some(original.generation(current).value), None]
            );
            stage.1 = Stage::Commit;
        }
        CandidateFault::ReusedCommit(current @ 4..=64, rows) => {
            assert_eq!(stage, (current, Stage::Commit));
            let [pop, take, reserve, publish] = &*rows else {
                panic!("four original caller Commit rows")
            };
            assert_eq!(
                [pop.phase, take.phase, reserve.phase, publish.phase],
                [
                    ScalarCommitPhase::PopCommit,
                    ScalarCommitPhase::TakeValue,
                    ScalarCommitPhase::ReservePublication,
                    ScalarCommitPhase::PublishLocal
                ]
            );
            let next = original.generation(current);
            assert_eq!(
                reserve.gate,
                Some(CalleeGate {
                    kind: NextGate::Storage,
                    prospective: 1264
                })
            );
            assert_eq!(reserve.before, reserve.after);
            assert_eq!(reserve.after.publication, None);
            assert_eq!(
                reserve.after.machine.next.local_state,
                FirstNextSlot::Uninitialized
            );
            assert_eq!(
                reserve.after.machine.next.machine.machine.held,
                Some(next.value)
            );
            assert_eq!(publish.after.publication, Some(next));
            assert_eq!(
                publish.after.machine.next.local_state,
                FirstNextSlot::Available(next.value)
            );
            assert_eq!(
                publish.after.machine.next.machine.slot_value,
                original.value(original.at(current).before)
            );
            assert_eq!(publish.after.machine.next.machine.machine.held, None);
            stage.1 = Stage::Backedge;
        }
        CandidateFault::ReusedIterationChecked(current @ 4..=64, rows) => {
            assert_eq!(stage, (current, Stage::Backedge));
            let fuel = original.assert_iteration(rows, current);
            let step = original.at(current);
            writeln!(
                receipt,
                "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                current,
                step.before.x,
                step.before.left,
                step.next,
                step.arm.0,
                step.after.x,
                step.after.left,
                fuel
            )
            .unwrap();
            if current == 64 {
                original.assert_delivery(rows, current, &admitted);
            }
            stage = (current + 1, Stage::Vacancy);
        }
        CandidateFault::CheckedComputeCuts(rows) => {
            assert_eq!(stage, (65, Stage::Vacancy));
            assert!(cut_receipt
                .replace(interval_cuts(&original, rows))
                .is_none());
        }
        _ => {}
    })
    .unwrap();
    assert!(boundary);
    assert_eq!(stage, (65, Stage::Vacancy));
    let cuts = cut_receipt.expect("independent complete cut check");
    drop(admitted);
    attempt.finish_closed().unwrap();
    assert_eq!(retained.attempt_storage_snapshot().0, 0);
    receipt.push_str("checked completion occurrences end\n");
    eprint!("{receipt}{cuts}");
}

#[test]
fn compute_slice_return_matches_diagnostic_tail_and_ordinary_delivery() {
    use crate::execution::native::{
        admit::admit, compute_return_evidence, interpreter_ordered_cuts, plan,
    };

    let root = FunctionId(2);
    let retained = request(root);
    let original = admit(retained.fixture(), root).unwrap();
    let candidate = plan::lower(retained.fixture(), &original).unwrap();
    let source = compute_return_evidence::NominalReturn::derive(&candidate, &original).unwrap();
    let attempt = retained.begin_attempt(5_000_000, STORAGE).unwrap();
    let admitted = admit_accounted(&attempt).unwrap();
    let mut witnessed = false;
    lower_accounted_compute_completion(&admitted, |view| {
        let CandidateFault::CheckedComputeCuts(cuts) = view else {
            return;
        };
        assert!(!witnessed);
        let ordinary = interpreter_ordered_cuts::check_fixture_nominal_compute(&admitted, cuts)
            .expect("locally validated original compute capture");
        compute_return_evidence::check_diagnostic_tail(&source, cuts, &ordinary)
            .expect("source-owned final cuts and typed delivery");
        assert_eq!(cuts.len(), 4258);
        assert_eq!(ordinary.selected_tasks, 2382);
        eprintln!(
            "compute Return matched six checked diagnostic cuts and checked ordinary delivery: selected {}, cuts {}, fuel {}, storage {}, peak {}",
            ordinary.selected_tasks,
            cuts.len(),
            ordinary.fuel,
            ordinary.storage,
            ordinary.peak_storage
        );
        witnessed = true;
    })
    .unwrap();
    assert!(witnessed);
    drop(admitted);
    attempt.finish_closed().unwrap();
    assert_eq!(retained.attempt_storage_snapshot().0, 0);
}

fn reject_completion_corruption(target: &'static str, inject: impl Fn(CandidateFault<'_>) -> bool) {
    let retained = request(FunctionId(2));
    let attempt = retained.begin_attempt(WORK, STORAGE).unwrap();
    let admitted = admit_accounted(&attempt).unwrap();
    let mut injected = false;
    let error = lower_accounted_compute_completion(&admitted, |view| {
        assert!(!injected, "corruption in {target} reached another stage");
        injected = inject(view);
    })
    .unwrap_err();
    assert!(injected, "control must reach {target}");
    assert!(
        matches!(error.kind, ErrorKind::Integrity(_)),
        "{target}: {error:?}"
    );
    let balance = attempt.remaining();
    let retry =
        lower_accounted_compute_completion(&admitted, |_| panic!("rejected completion resumed"));
    assert_eq!(retry, Err(error.clone()));
    assert_eq!(attempt.remaining(), balance);
    drop(admitted);
    assert_eq!(attempt.finish_closed(), Err(error));
    assert_eq!(retained.attempt_storage_snapshot().0, 0);
}

#[test]
fn compute_completion_rejects_reused_publication_with_stale_occurrence() {
    reject_completion_corruption("fourth next publication", |view| {
        let CandidateFault::ReusedCommit(4, mut rows) = view else {
            return false;
        };
        let publish = rows.last_mut().unwrap();
        assert_eq!(publish.phase, ScalarCommitPhase::PublishLocal);
        let publication = publish.after.publication.as_mut().unwrap();
        assert_eq!(publication.occurrence, 4);
        // Retain nominal Word(21), local, request and attempt. Only the
        // dynamic publication occurrence is stale.
        publication.occurrence = 3;
        true
    });
}

#[test]
fn compute_completion_rejects_forged_exit_predicate_and_missing_delivery() {
    reject_completion_corruption("false header Select", |view| {
        let CandidateFault::ReusedBackedge(64, mut rows) = view else {
            return false;
        };
        let exit = rows
            .iter_mut()
            .rev()
            .find(|row| row.phase == BackedgePhase::SelectBlock)
            .unwrap();
        let predicate = &mut exit.before.commit.machine.next.machine.pending_predicate;
        assert_eq!(*predicate, Some(false));
        *predicate = Some(true);
        true
    });
    reject_completion_corruption("terminal root delivery", |view| {
        let CandidateFault::ReusedBackedge(64, mut rows) = view else {
            return false;
        };
        let end = rows.last_mut().unwrap();
        assert_eq!(end.phase, BackedgePhase::DeliverRootReturn);
        let delivered = &mut end.after.commit.machine.next.machine.machine.held;
        assert!(matches!(delivered, Some(CalleeValue::Record(_, _))));
        *delivered = None;
        true
    });
}
