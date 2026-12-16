use super::*;

const JOINED_STORAGE: usize = 1264;
const CALLEE_STORAGE: usize = 1328;

struct OrdinaryInterval<'a, 's> {
    session: &'s mut Session<'a>,
    fuel: u64,
    selections: usize,
}

impl<'a> OrdinaryInterval<'a, '_> {
    fn step(
        &mut self,
        frame: u64,
        queued_origin: Origin,
        reached_origin: Origin,
        expression: Option<Span>,
        expected: Action<'a>,
        gates: &[Cut],
    ) -> usize {
        let start = self.session.record_count();
        let machine = self.session.machine_mut();
        let task = machine.tasks.last().unwrap();
        assert_eq!(
            (task.frame, task.origin, task.expression),
            (frame, queued_origin, expression)
        );
        assert!(match (&expected, &task.action) {
            (Action::Drive, Action::Drive) | (Action::Return, Action::Return) => true,
            (Action::Eval(a, ad), Action::Eval(b, bd)) => std::ptr::eq(*a, *b) && ad == bd,
            (Action::Binary(a, at), Action::Binary(b, bt)) => (a, at) == (b, bt),
            (Action::Select(ay, an), Action::Select(by, bn)) => (ay, an) == (by, bn),
            (Action::Invoke(a, n), Action::Invoke(b, m)) => (a, n) == (b, m),
            (Action::Commit(Destination::Slot(a)), Action::Commit(Destination::Slot(b))) => a == b,
            (
                Action::Commit(Destination::Field(a, ar, af)),
                Action::Commit(Destination::Field(b, br, bf)),
            ) => (a, ar, af) == (b, br, bf),
            _ => false,
        });

        let frames_before = machine.frames.len();
        let limits = machine.limits;
        let [frame_bytes, task_bytes, value_bytes, _, _, field_bytes, ..] =
            machine.executable.approval.schedule.machine;
        let payload = 2 * field_bytes;
        let retiring_root = matches!(expected, Action::Return) && frames_before == 1;
        let after_move = retiring_root
            || matches!(expected, Action::Eval(expr, _) if matches!(expr.ty, ExprType::Record(_)));
        assert_eq!(machine.steps, self.fuel);
        let task = machine.tasks.pop().unwrap();
        machine.step(task).unwrap();
        self.selections += 1;

        let frames_after = match expected {
            Action::Invoke(..) => frames_before + 1,
            Action::Return => frames_before - 1,
            _ => frames_before,
        };
        assert_eq!(machine.frames.len(), frames_after);
        assert!(!machine.terminal && machine.staged_return.is_none());
        assert_eq!(
            (machine.origin, machine.expression),
            (reached_origin, expression)
        );
        assert_eq!(
            (
                machine.frames.capacity(),
                machine.tasks.capacity(),
                machine.values.capacity()
            ),
            (2, 6, 2)
        );
        assert_eq!(
            machine.frames.first().map(|f| f.slots.capacity()),
            (!retiring_root).then_some(2)
        );
        let after_storage = if retiring_root {
            2 * frame_bytes + 6 * task_bytes + 2 * value_bytes + payload
        } else {
            storage(frames_after)
        };
        assert_eq!(machine.max_storage.get(), CALLEE_STORAGE);
        assert_eq!(machine.storage(), Some(after_storage));

        let capture = self.session.capture();
        assert_eq!(capture.incomplete, None);
        let rows = &capture.records[start..];
        assert_eq!(
            rows.iter().filter(|row| **row == Record::Executing).count(),
            1
        );
        let mut cuts = rows.iter().filter(|row| matches!(row, Record::Cut(..)));
        let mut accounting = rows
            .iter()
            .filter(|row| matches!(row, Record::Accounting(..)));
        for &cut in gates.iter().chain(std::iter::once(&Cut::Transition)) {
            let frames = if cut == Cut::Transition {
                frames_after
            } else {
                frames_before
            };
            assert_eq!(
                cuts.next(),
                Some(&Record::Cut(
                    cut,
                    self.fuel,
                    frames,
                    reached_origin.span,
                    expression,
                    false
                ))
            );
            let cut_storage = if cut == Cut::Transition {
                after_storage
            } else if after_move && cut == Cut::Storage(payload) {
                storage(frames_before) - payload
            } else {
                storage(frames_before)
            };
            assert_eq!(
                accounting.next(),
                Some(&Record::Accounting(limits, Some(cut_storage)))
            );
            if cut == Cut::Fuel {
                self.fuel += self.session.contract.schema().fuel_unit();
            }
        }
        assert_eq!(cuts.next(), None);
        assert_eq!(accounting.next(), None);
        start
    }

    fn drive(
        &mut self,
        frame: u64,
        site: (FunctionId, BasicBlockId, usize),
        queued: Origin,
        gates: &[Cut],
    ) -> (Origin, usize) {
        let contract = self.session.contract;
        let (function, block, statement) = site;
        let machine = self.session.machine();
        let actual = &machine.frames[machine.frame_index(frame).unwrap()];
        assert_eq!((actual.function, actual.block, actual.statement), site);
        let executable = contract.executable;
        let definition = executable.function(function).unwrap();
        let block_source = definition.block(block);
        let (role, origin) = match block_source.statements().get(statement) {
            Some(Statement::Let { span, .. } | Statement::CopyFieldAssign { span, .. }) => (
                contract::Role::Statement,
                Origin {
                    span: *span,
                    kind: OriginKind::Statement,
                },
            ),
            None if statement == block_source.statements().len() => (
                contract::Role::Terminator,
                executable.origin(function, block).unwrap(),
            ),
            _ => panic!("unexpected original Drive site"),
        };
        assert_eq!(
            contract
                .sites()
                .iter()
                .filter(|site| {
                    (
                        site.function,
                        site.block,
                        site.statement,
                        site.role,
                        site.origin,
                    ) == (function, block, statement, role, origin.span)
                })
                .count(),
            1
        );
        (
            origin,
            self.step(frame, queued, origin, None, Action::Drive, gates),
        )
    }

    fn task(
        &mut self,
        frame: u64,
        origin: Origin,
        expression: Option<Span>,
        expected: Action<'a>,
        gates: &[Cut],
    ) -> usize {
        self.step(frame, origin, origin, expression, expected, gates)
    }

    fn eval(
        &mut self,
        frame: u64,
        origin: Origin,
        expr: &'a TypedExpr,
        depth: usize,
        publishes: bool,
    ) {
        let gates = [Cut::Fuel, Cut::ExpressionDepth(depth), Cut::Storage(0)];
        self.eval_with_cuts(
            frame,
            origin,
            expr,
            depth,
            &gates[..2 + usize::from(publishes)],
        );
    }

    fn eval_with_cuts(
        &mut self,
        frame: u64,
        origin: Origin,
        expr: &'a TypedExpr,
        depth: usize,
        gates: &[Cut],
    ) -> usize {
        let contract = self.session.contract;
        let ordinal = contract
            .expressions()
            .iter()
            .find_map(|(source, ordinal)| std::ptr::eq(*source, expr).then_some(*ordinal))
            .unwrap();
        let machine = self.session.machine();
        let active = &machine.frames[machine.frame_index(frame).unwrap()];
        assert!(contract.sites().iter().any(|site| {
            (
                site.ordinal,
                site.function,
                site.block,
                site.role,
                site.origin,
            ) == (
                ordinal,
                active.function,
                active.block,
                contract::Role::Expression,
                expr.span,
            )
        }));
        self.task(
            frame,
            origin,
            Some(expr.span),
            Action::Eval(expr, depth),
            gates,
        )
    }

    fn binary(
        &mut self,
        frame: u64,
        origin: Origin,
        expr: &'a TypedExpr,
        operands: [Value; 2],
        result: Value,
    ) {
        let ExprKind::Binary { op, left, right } = &expr.kind else {
            panic!("expected original eager Binary");
        };
        self.eval(frame, origin, expr, 1, false);
        self.eval(frame, origin, left, 2, true);
        assert_eq!(self.session.machine().values, operands[..1]);
        self.eval(frame, origin, right, 2, true);
        assert_eq!(self.session.machine().values, operands);
        self.task(
            frame,
            origin,
            Some(expr.span),
            Action::Binary(*op, expr.ty),
            &[Cut::Storage(0)],
        );
        assert_eq!(self.session.machine().values, [result]);
    }

    fn local(&self, at: Location, expected: &Value) {
        assert_eq!(self.session.machine().slot(at).unwrap(), expected);
    }

    fn caller_state(
        &self,
        at: Location,
        record: hir::RecordId,
        x: (hir::FieldId, RangeValue),
        left: (hir::FieldId, RangeValue),
    ) {
        let Value::Public(RuntimeValue::Record {
            record: owner,
            fields,
        }) = self.session.machine().slot(at).unwrap()
        else {
            panic!("caller no longer owns original record");
        };
        assert_eq!((*owner, fields.len()), (record, 2));
        assert!(fields.contains(&x));
        assert!(fields.contains(&left));
    }

    fn expect_drive(&self, block: BasicBlockId, statement: usize, origin: Origin) {
        let machine = self.session.machine();
        let [caller] = machine.frames.as_slice() else {
            panic!("callee still live after delivery");
        };
        assert_eq!(
            (caller.id, caller.function, caller.block, caller.statement),
            (0, self.session.entry, block, statement)
        );
        let [task] = machine.tasks.as_slice() else {
            panic!("expected exactly one unselected Drive");
        };
        assert_eq!(
            (task.frame, task.origin, task.expression),
            (0, origin, None)
        );
        assert!(matches!(task.action, Action::Drive));
        assert!(machine.values.is_empty());
    }
}

fn storage(frames: usize) -> usize {
    match frames {
        1 => JOINED_STORAGE,
        2 => CALLEE_STORAGE,
        _ => panic!("unexpected ordinary frame census"),
    }
}

fn range(ty: hir::RangeTypeId, value: i64) -> Value {
    Value::Public(RuntimeValue::Range(RangeValue { ty, value }))
}

fn bool_value(value: bool) -> Value {
    Value::Public(RuntimeValue::Bool(value))
}

fn field_value(id: hir::FieldId, ty: hir::RangeTypeId, value: i64) -> (hir::FieldId, RangeValue) {
    (id, RangeValue { ty, value })
}

fn slot_snapshots(rows: &[Record], place: Place, ty: hir::RangeTypeId) -> Vec<(Cut, Option<i64>)> {
    let mut result = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        let Record::Cut(cut, ..) = *row else { continue };
        let next = &rows[index + 1..];
        let end = next
            .iter()
            .position(|row| matches!(row, Record::Cut(..)))
            .unwrap_or(next.len());
        let slot = next[..end]
            .windows(2)
            .find(|rows| matches!(rows[0], Record::Slot(found, _) if found == place))
            .unwrap();
        let value = match slot {
            [Record::Slot(_, 1), Record::Range(actual, value)] => {
                assert_eq!(*actual, ty);
                Some(*value)
            }
            [Record::Slot(_, 0), Record::End] => None,
            _ => panic!("unexpected scalar slot image"),
        };
        result.push((cut, value));
    }
    result
}

#[allow(clippy::needless_lifetimes)]
pub(super) fn finish<'a>(session: &mut Session<'a>, complete: bool) {
    let contract = session.contract;
    let executable = contract.executable;
    let root = contract.entry();
    let caller = executable.function(root).unwrap();
    let entry = caller.block(caller.entry());
    let [Statement::Let {
        local: state,
        initializer: seed_call,
        ..
    }] = entry.statements()
    else {
        panic!("missing original state Let");
    };
    let Terminator::Goto { target: header } = entry.terminator() else {
        panic!("missing original loop entry");
    };
    let Terminator::Branch {
        condition: header_condition,
        then_target: body,
        else_target: exit,
    } = caller.block(*header).terminator()
    else {
        panic!("missing original header Branch");
    };
    let body_block = caller.block(*body);
    let [Statement::Let {
        local: next,
        initializer,
        ..
    }] = body_block.statements()
    else {
        panic!("missing original reused Let");
    };
    let ExprKind::Call {
        function: step,
        arguments,
    } = &initializer.kind
    else {
        panic!("expected next initializer to call step");
    };
    let [argument] = arguments.as_slice() else {
        panic!("expected one step argument");
    };
    let Terminator::Branch {
        condition: inner_condition,
        then_target: yes,
        else_target: no,
    } = body_block.terminator()
    else {
        panic!("missing original inner Branch")
    };
    let Terminator::Goto { target: join } = caller.block(*yes).terminator() else {
        panic!("missing original arm Goto");
    };
    assert!(
        matches!(caller.block(*no).terminator(), Terminator::Goto { target } if target == join)
    );
    assert!(
        matches!(caller.block(*join).terminator(), Terminator::Goto { target } if target == header)
    );
    assert_eq!((header.0, body.0, yes.0, no.0, join.0), (1, 2, 4, 5, 6));
    let [Statement::CopyFieldAssign {
        owner,
        record,
        field: left,
        value: decrement,
        span: decrement_span,
        ..
    }] = caller.block(*join).statements()
    else {
        panic!("missing original joined field assignment")
    };
    assert_eq!(owner, state);
    let ExprType::Range(steps) = decrement.ty else {
        panic!("expected nominal joined result")
    };
    let ExprType::Range(word) = initializer.ty else {
        panic!("expected nominal next result")
    };
    assert_eq!(executable.program.field(*left).range_type(), Some(steps));

    let callee = executable.function(*step).unwrap();
    let callee_entry = callee.entry();
    let definition = executable.program.function(*step).as_ordinary().unwrap();
    assert_eq!(definition.name, "step");
    let [parameter] = definition.parameters.as_slice() else {
        panic!("expected one step parameter")
    };
    let Terminator::Return { value: returned } = callee.block(callee_entry).terminator() else {
        panic!("missing original step Return");
    };
    let ExprKind::Binary {
        op: BinaryOp::Subtract,
        left: callee_parameter,
        right: signed_constant,
    } = &returned.kind
    else {
        panic!("expected original step subtraction");
    };
    assert!(matches!(callee_parameter.kind, ExprKind::Parameter(id) if id == *parameter));
    let ExprKind::IntegerLiteral(signed_constant) = signed_constant.kind else {
        panic!("missing original step subtrahend");
    };

    let state_at = Location {
        frame: 0,
        place: Place::Local(*state),
    };
    let next_at = Location {
        frame: 0,
        place: Place::Local(*next),
    };
    let [Statement::CopyFieldAssign {
        owner,
        record: arm_record,
        field: x,
        ..
    }] = caller.block(*yes).statements()
    else {
        panic!("missing original true field assignment")
    };
    assert_eq!((owner, arm_record), (state, record));
    assert_eq!(executable.program.field(*x).range_type(), Some(word));
    assert!(
        matches!(argument.kind, ExprKind::CopyFieldRead { owner, record: r, field }
        if (owner, r, field) == (state_at.place, *record, *x))
    );
    let ExprKind::Binary {
        op: BinaryOp::LessEqual,
        left: loop_minimum,
        right: loop_counter,
    } = &header_condition.kind
    else {
        panic!("missing original loop test");
    };
    assert!(
        matches!(loop_counter.kind, ExprKind::CopyFieldRead { owner, record: id, field }
        if (owner, id, field) == (state_at.place, *record, *left))
    );
    let ExprKind::IntegerLiteral(loop_minimum) = loop_minimum.kind else {
        panic!("missing original loop lower bound");
    };
    let ExprKind::Binary {
        op: BinaryOp::LessEqual,
        left: branch_next,
        right: threshold,
    } = &inner_condition.kind
    else {
        panic!("missing original inner test");
    };
    assert!(matches!(branch_next.kind, ExprKind::Local(local) if local == *next));
    let ExprKind::IntegerLiteral(threshold) = threshold.kind else {
        panic!("missing original branch threshold");
    };
    let ExprKind::Binary {
        op: BinaryOp::Subtract,
        left: prior_counter,
        right: decrement_by,
    } = &decrement.kind
    else {
        panic!("missing original joined subtraction");
    };
    assert!(
        matches!(prior_counter.kind, ExprKind::CopyFieldRead { owner, record: id, field }
        if (owner, id, field) == (state_at.place, *record, *left))
    );
    let ExprKind::IntegerLiteral(decrement_by) = decrement_by.kind else {
        panic!("missing original decrement literal");
    };
    assert_eq!(
        (loop_minimum, threshold, signed_constant, decrement_by),
        (1, 16, -3, 1)
    );

    let mut proof = OrdinaryInterval {
        session,
        fuel: 32,
        selections: 0,
    };
    proof.expect_drive(
        *join,
        1,
        Origin {
            span: *decrement_span,
            kind: OriginKind::Statement,
        },
    );
    let (backedge, _) = proof.drive(
        0,
        (root, *join, 1),
        Origin {
            span: *decrement_span,
            kind: OriginKind::Statement,
        },
        &[Cut::Fuel],
    );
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
            ) == (root, *join, 1, contract::Role::Terminator, backedge.span)
        })
        .unwrap();
    assert_eq!(site.ordinal, 28);
    proof.expect_drive(*header, 0, backedge);
    assert_eq!(proof.fuel, 33);

    let caller_fields = |proof: &OrdinaryInterval<'_, '_>, x_value, left_value| {
        proof.caller_state(
            state_at,
            *record,
            field_value(*x, word, x_value),
            field_value(*left, steps, left_value),
        );
    };
    let mut prior_next = 13;
    let mut prior_x = 13_i64;
    let mut prior_left = 63_i64;
    let mut expected_fuel = 33;
    let mut occurrence = 1;
    while loop_minimum <= prior_left && (complete || occurrence < 3) {
        occurrence += 1;
        let frame = occurrence + 1;
        let next_value = prior_x.checked_sub(signed_constant).unwrap();
        let take_true_arm = next_value <= threshold;
        let arm = if take_true_arm { *yes } else { *no };
        let updated_left = prior_left.checked_sub(decrement_by).unwrap();
        expected_fuel += if take_true_arm { 24 } else { 26 };
        caller_fields(&proof, prior_x, prior_left);
        proof.local(next_at, &range(word, prior_next));

        let (header_origin, _) = proof.drive(0, (root, *header, 0), backedge, &[Cut::Fuel]);
        proof.binary(
            0,
            header_origin,
            header_condition,
            [Value::Raw(loop_minimum), range(steps, prior_left)],
            bool_value(loop_minimum <= prior_left),
        );
        proof.task(0, header_origin, None, Action::Select(*body, *exit), &[]);
        proof.expect_drive(*body, 0, header_origin);

        let (let_origin, start) = proof.drive(
            0,
            (root, *body, 0),
            header_origin,
            &[Cut::Fuel, Cut::Storage(0)],
        );
        {
            let capture = proof.session.capture();
            assert_eq!(
                slot_snapshots(&capture.records[start..], next_at.place, word),
                [
                    (Cut::Fuel, Some(prior_next)),
                    (Cut::Storage(0), Some(prior_next)),
                    (Cut::Transition, None)
                ]
            );
        }
        proof.eval(0, let_origin, initializer, 1, false);
        proof.eval(0, let_origin, argument, 2, true);
        assert_eq!(proof.session.machine().values, [range(word, prior_x)]);
        proof.task(
            0,
            let_origin,
            Some(initializer.span),
            Action::Invoke(*step, 1),
            &[
                Cut::Fuel,
                Cut::Depth,
                Cut::Storage(CALLEE_STORAGE - JOINED_STORAGE),
            ],
        );
        let param_at = Location {
            frame,
            place: Place::Parameter(*parameter),
        };
        proof.local(param_at, &range(word, prior_x));
        let machine = proof.session.machine();
        assert_eq!(
            (
                machine.frames[1].id,
                machine.frames[1].function,
                machine.frames[1].call_site
            ),
            (frame, *step, initializer.span)
        );
        assert_eq!(
            (
                machine.frames[1].slots.len(),
                machine.frames[1].slots.capacity()
            ),
            (1, 1)
        );
        assert!(machine.values.is_empty() && machine.slot(next_at).is_err());

        let (return_origin, _) =
            proof.drive(frame, (*step, callee_entry, 0), let_origin, &[Cut::Fuel]);
        proof.binary(
            frame,
            return_origin,
            returned,
            [range(word, prior_x), Value::Raw(signed_constant)],
            range(word, next_value),
        );
        proof.task(
            frame,
            return_origin,
            None,
            Action::Return,
            &[Cut::Storage(0)],
        );
        assert_eq!(proof.session.machine().values, [range(word, next_value)]);
        assert!(proof.session.machine().slot(param_at).is_err());
        let start = proof.task(
            0,
            let_origin,
            None,
            Action::Commit(Destination::Slot(next_at)),
            &[Cut::Storage(0)],
        );
        {
            let capture = proof.session.capture();
            assert_eq!(
                slot_snapshots(&capture.records[start..], next_at.place, word),
                [(Cut::Storage(0), None), (Cut::Transition, Some(next_value))]
            );
        }
        proof.local(next_at, &range(word, next_value));
        proof.expect_drive(*body, 1, let_origin);
        caller_fields(&proof, prior_x, prior_left);

        let (inner_origin, _) = proof.drive(0, (root, *body, 1), let_origin, &[Cut::Fuel]);
        proof.binary(
            0,
            inner_origin,
            inner_condition,
            [range(word, next_value), Value::Raw(threshold)],
            bool_value(take_true_arm),
        );
        proof.task(0, inner_origin, None, Action::Select(*yes, *no), &[]);
        proof.expect_drive(arm, 0, inner_origin);
        let [Statement::CopyFieldAssign {
            owner,
            record: arm_record,
            field,
            value,
            ..
        }] = caller.block(arm).statements()
        else {
            panic!("missing original arm assignment")
        };
        assert_eq!((owner, arm_record, field), (state, record, x));
        let (arm_origin, _) = proof.drive(0, (root, arm, 0), inner_origin, &[Cut::Fuel]);
        let updated_x = if take_true_arm {
            assert!(matches!(value.kind, ExprKind::Local(local) if local == *next));
            proof.eval(0, arm_origin, value, 1, true);
            assert_eq!(proof.session.machine().values, [range(word, next_value)]);
            next_value
        } else {
            let ExprKind::Binary {
                op: BinaryOp::Subtract,
                left: false_next,
                right: subtrahend,
            } = &value.kind
            else {
                panic!("missing original false-arm subtraction");
            };
            assert!(matches!(false_next.kind, ExprKind::Local(local) if local == *next));
            let ExprKind::IntegerLiteral(subtrahend) = subtrahend.kind else {
                panic!("missing original false-arm subtrahend");
            };
            assert_eq!(subtrahend, 1);
            let adjusted = next_value.checked_sub(subtrahend).unwrap();
            proof.binary(
                0,
                arm_origin,
                value,
                [range(word, next_value), Value::Raw(subtrahend)],
                range(word, adjusted),
            );
            adjusted
        };
        proof.task(
            0,
            arm_origin,
            None,
            Action::Commit(Destination::Field(state_at, *record, *x)),
            &[Cut::Storage(0)],
        );
        caller_fields(&proof, updated_x, prior_left);
        proof.local(next_at, &range(word, next_value));
        proof.expect_drive(arm, 1, arm_origin);
        let (arm_goto, _) = proof.drive(0, (root, arm, 1), arm_origin, &[Cut::Fuel]);
        proof.expect_drive(*join, 0, arm_goto);

        let (join_origin, _) = proof.drive(0, (root, *join, 0), arm_goto, &[Cut::Fuel]);
        proof.binary(
            0,
            join_origin,
            decrement,
            [range(steps, prior_left), Value::Raw(decrement_by)],
            range(steps, updated_left),
        );
        proof.task(
            0,
            join_origin,
            None,
            Action::Commit(Destination::Field(state_at, *record, *left)),
            &[Cut::Storage(0)],
        );
        caller_fields(&proof, updated_x, updated_left);
        proof.expect_drive(*join, 1, join_origin);
        let (goto, _) = proof.drive(0, (root, *join, 1), join_origin, &[Cut::Fuel]);
        assert_eq!(goto, backedge);
        proof.expect_drive(*header, 0, goto);
        proof.local(next_at, &range(word, next_value));
        caller_fields(&proof, updated_x, updated_left);
        assert_eq!(
            (proof.fuel, proof.session.machine().next_frame),
            (expected_fuel, frame + 1)
        );
        if occurrence == 3 {
            assert_eq!((proof.selections, proof.fuel), (72, 83));
            assert_eq!(
                (next_value, updated_x, updated_left, arm),
                (19, 18, 61, *no)
            );
            assert_eq!(proof.session.primary(), None);
        }
        if !complete || occurrence >= 3 {
            eprintln!(
                "ordinary backedge: occurrence {occurrence}, fuel {}, next {}, state.x {}, state.left {}, storage {}",
                proof.fuel,
                next_value,
                updated_x,
                updated_left,
                proof.session.machine().storage().unwrap()
            );
        }

        prior_x = updated_x;
        prior_left = updated_left;
        prior_next = next_value;
    }
    if !complete {
        assert_eq!((occurrence, proof.selections, proof.fuel), (3, 72, 83));
        assert_eq!(proof.session.primary(), None);
        return;
    }
    assert_eq!(
        (occurrence, proof.fuel, prior_next, prior_x, prior_left),
        (64, 1669, 141, 140, 0)
    );
    caller_fields(&proof, prior_x, prior_left);
    proof.local(next_at, &range(word, prior_next));
    let (header_origin, _) = proof.drive(0, (root, *header, 0), backedge, &[Cut::Fuel]);
    proof.binary(
        0,
        header_origin,
        header_condition,
        [Value::Raw(loop_minimum), range(steps, prior_left)],
        bool_value(false),
    );
    proof.task(0, header_origin, None, Action::Select(*body, *exit), &[]);
    proof.expect_drive(*exit, 0, header_origin);
    assert_eq!((exit.0, proof.fuel), (3, 1673));

    let ExprKind::Call {
        function: seed,
        arguments,
    } = &seed_call.kind
    else {
        panic!("missing original seed call");
    };
    assert!(arguments.is_empty());
    let seed = executable.function(*seed).unwrap();
    let Terminator::Return { value: seed_record } = seed.block(seed.entry()).terminator() else {
        panic!("missing original seed Return");
    };
    let ExprKind::RecordConstruct {
        record: seed_id,
        fields: written,
    } = &seed_record.kind
    else {
        panic!("missing original State constructor");
    };
    assert_eq!((*seed_id, written.len()), (*record, 2));
    let fields: Vec<_> = written
        .iter()
        .map(|field| {
            if field.field == *x {
                field_value(*x, word, prior_x)
            } else {
                assert_eq!(field.field, *left);
                field_value(*left, steps, prior_left)
            }
        })
        .collect();
    let value = RuntimeValue::Record {
        record: *record,
        fields,
    };
    proof.local(state_at, &Value::Public(value.clone()));

    let Terminator::Return { value: operand } = caller.block(*exit).terminator() else {
        panic!("missing original root Return");
    };
    assert!(matches!(operand.kind, ExprKind::Local(local) if local == *state));
    assert_eq!(operand.ty, ExprType::Record(*record));
    let (origin, _) = proof.drive(0, (root, *exit, 0), header_origin, &[Cut::Fuel]);
    assert_eq!(proof.fuel, 1674);
    let payload = contract.schedule().machine[5] * written.len();
    let start = proof.eval_with_cuts(
        0,
        origin,
        operand,
        1,
        &[
            Cut::Fuel,
            Cut::ExpressionDepth(1),
            Cut::Storage(0),
            Cut::Storage(payload),
        ],
    );
    let machine = proof.session.machine();
    assert!(matches!(
        machine.frames[0]
            .slots
            .iter()
            .find(|slot| slot.0 == state_at.place),
        Some((_, Slot::Vacant))
    ));
    assert_eq!(machine.values, [Value::Public(value.clone())]);
    proof.local(next_at, &range(word, prior_next));
    {
        let capture = proof.session.capture();
        let state_slots = capture.records[start..].iter().filter_map(|row| match row {
            Record::Slot(place, state) if *place == state_at.place => Some(*state),
            _ => None,
        });
        assert!(state_slots.eq([1, 1, 1, 2, 2]));
    }
    proof.task(0, origin, None, Action::Return, &[Cut::Storage(payload)]);
    assert_eq!((proof.selections, proof.fuel), (2338, 1675));
    let start = proof.session.record_count();
    let Engine::Ordinary { machine, outcome } = &mut proof.session.engine else {
        panic!("compute uses the ordinary machine");
    };
    assert!(outcome.is_none() && machine.frames.is_empty() && machine.tasks.is_empty());
    assert_eq!(machine.values, [Value::Public(value.clone())]);
    assert_eq!(machine.next_frame, 66);
    *outcome = Some(machine.resume());
    assert_eq!(
        outcome.as_ref().unwrap().as_ref().unwrap(),
        &ExecutionResult::Value(value)
    );
    assert!(machine.frames.is_empty() && machine.tasks.is_empty() && machine.values.is_empty());
    assert!(!machine.terminal && machine.staged_return.is_none());
    assert_eq!((machine.steps, machine.storage()), (1675, Some(1088)));
    machine.observe(Cut::Final);
    machine
        .observation
        .borrow_mut()
        .as_mut()
        .unwrap()
        .outcome(outcome.as_ref().unwrap().as_ref());
    assert_eq!(proof.session.completeness(), Ok(()));
    let capture = proof.session.capture();
    assert_eq!(
        capture.records[start..]
            .iter()
            .filter(|row| matches!(row, Record::Executing))
            .count(),
        0
    );
    assert_eq!(
        capture.records[start..]
            .iter()
            .filter(|row| matches!(row, Record::Delivered))
            .count(),
        1
    );
    assert!(capture.records[start..].contains(&Record::Cut(
        Cut::Final,
        1675,
        0,
        origin.span,
        None,
        false
    )));
    eprintln!(
        "ordinary completion: {occurrence} loop iterations, {} post-third task selections, fuel {}, next retired after Word({prior_next}), delivered State x=Word({prior_x}) left=Steps({prior_left}), storage 1088",
        proof.selections - 72,
        proof.fuel,
    );
}
