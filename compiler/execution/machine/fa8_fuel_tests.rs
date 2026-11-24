//! FA8-O01 predecessor-machine controls only. They do not run a native
//! product, observe a carrier event, or prove a sealed replay/view.

use super::*;
use crate::hir::LocalId;

#[test]
fn seed_custody_explicit_ordinary_return_and_binding() {
    let source = include_str!("../../tests/bed_038_n1_data/computational.bow");
    let executable = prepare_execution(source, AdmissionLimits::default()).unwrap();
    let root = executable.entry("compute").unwrap();
    let compute = executable.function(root).unwrap();
    let entry = compute.block(compute.entry());
    let [Statement::Let {
        local,
        initializer,
        span,
    }] = entry.statements()
    else {
        panic!("original compute Let");
    };
    let ExprKind::Call {
        function: seed,
        arguments,
    } = &initializer.kind
    else {
        panic!("original seed call");
    };
    assert!(arguments.is_empty());
    assert_eq!(*seed, executable.entry("seed").unwrap());
    let seed_body = executable.function(*seed).unwrap();
    let seed_block = seed_body.block(seed_body.entry());
    assert!(seed_block.statements().is_empty());
    let Terminator::Return { value: constructor } = seed_block.terminator() else {
        panic!("original seed Return");
    };
    let ExprKind::RecordConstruct { record, fields } = &constructor.kind else {
        panic!("original seed constructor");
    };
    let [first, second] = fields.as_slice() else {
        panic!("original seed field order");
    };
    let expected_fields = [first, second].map(|field| {
        let ExprKind::FormedRangeLiteral(value) = field.value.kind else {
            panic!("original formed range literal");
        };
        let ExprType::Range(ty) = field.value.ty else {
            panic!("original nominal field type");
        };
        (field.field, RangeValue { ty, value })
    });
    assert_eq!(
        expected_fields
            .each_ref()
            .map(|(field, v)| (field.0, v.ty.0, v.value)),
        [(1, 1, 64), (0, 0, 10)]
    );
    let expected_record = Value::Public(RuntimeValue::Record {
        record: *record,
        fields: expected_fields.to_vec(),
    });
    let mut machine = Machine::new(
        &executable,
        ExecutionLimits {
            call_depth: 2,
            expression_depth: 2,
            working_storage: 1328,
            ..ExecutionLimits::default()
        },
    );
    machine.start(root).unwrap();
    let mut selected = 0;
    let mut step = |machine: &mut Machine<'_>, matches: &dyn Fn(&Task<'_>) -> bool| {
        let task = machine.tasks.pop().unwrap();
        selected += 1;
        assert!(matches(&task), "unexpected original selection {selected}");
        machine.step(task).unwrap();
    };
    let destination = Location {
        frame: 0,
        place: Place::Local(*local),
    };
    let pending = |machine: &Machine<'_>| {
        assert!(matches!(
            machine.frames[0].slots.as_slice(),
            [(place, Slot::Uninitialized)] if *place == destination.place
        ));
        assert!(matches!(machine.tasks[0].action, Action::Drive));
        assert!(matches!(
            machine.tasks[1].action,
            Action::Commit(Destination::Slot(at)) if at == destination
        ));
    };
    assert_eq!((machine.steps, machine.storage()), (1, Some(224)));
    step(&mut machine, &|task| {
        task.frame == 0 && matches!(task.action, Action::Drive)
    });
    pending(&machine);
    assert_eq!(
        (machine.steps, machine.tasks.len(), machine.storage()),
        (2, 3, Some(560))
    );
    step(&mut machine, &|task| {
        task.frame == 0
            && task.origin.span == *span
            && matches!(task.action, Action::Eval(expr, 1) if std::ptr::eq(expr, initializer))
    });
    step(&mut machine, &|task| {
        task.frame == 0
            && task.expression == Some(initializer.span)
            && matches!(task.action, Action::Invoke(function, 0) if function == *seed)
    });
    pending(&machine);
    assert!(machine.values.is_empty());
    assert_eq!(
        (machine.steps, machine.frames.len(), machine.storage()),
        (4, 2, Some(648))
    );
    assert_eq!(
        (machine.frames[1].function, machine.frames[1].call_site),
        (*seed, initializer.span)
    );
    let seed_frame = machine.frames[1].id;
    step(&mut machine, &|task| {
        task.frame == seed_frame && matches!(task.action, Action::Drive)
    });
    step(&mut machine, &|task| {
        task.frame == seed_frame
            && matches!(task.action, Action::Eval(expr, 1) if std::ptr::eq(expr, constructor))
    });
    assert_eq!(
        (machine.steps, machine.tasks.len(), machine.storage()),
        (6, 6, Some(1056))
    );
    for (index, field) in [first, second].into_iter().enumerate() {
        step(&mut machine, &|task| {
            task.frame == seed_frame
                && matches!(task.action, Action::Eval(expr, 2) if std::ptr::eq(expr, &field.value))
        });
        assert_eq!(machine.values.len(), index + 1);
        assert_eq!(
            machine.values[index],
            Value::Public(RuntimeValue::Range(expected_fields[index].1.clone()))
        );
    }
    assert_eq!((machine.steps, machine.storage()), (8, Some(1152)));
    step(&mut machine, &|task| {
        task.frame == seed_frame
            && matches!(task.action, Action::Record(r, items)
                if r == *record && std::ptr::eq(items, fields.as_slice()))
    });
    assert_eq!(
        machine.values.as_slice(),
        std::slice::from_ref(&expected_record)
    );
    assert_eq!((machine.frames.len(), machine.storage()), (2, Some(1200)));
    step(&mut machine, &|task| {
        task.frame == seed_frame && matches!(task.action, Action::Return)
    });
    pending(&machine);
    assert_eq!(
        machine.values.as_slice(),
        std::slice::from_ref(&expected_record)
    );
    assert_eq!(
        (machine.frames.len(), machine.tasks.len(), machine.storage()),
        (1, 2, Some(1200))
    );
    step(&mut machine, &|task| {
        task.frame == 0
            && task.origin.span == *span
            && matches!(task.action, Action::Commit(Destination::Slot(at)) if at == destination)
    });
    assert!(machine.values.is_empty());
    assert_eq!(machine.slot(destination).unwrap(), &expected_record);
    assert_eq!(
        (machine.frames[0].block, machine.frames[0].statement),
        (compute.entry(), 1)
    );
    assert_eq!(
        (
            selected,
            machine.steps,
            machine.tasks.len(),
            machine.storage()
        ),
        (10, 8, 1, Some(1200))
    );
    assert!(matches!(machine.tasks[0].action, Action::Drive));
    eprintln!("seed ordinary seam: 10 selected, fuel 8, storage 1200, root LOCAL owns left=64 and x=10, Goto Drive unselected");
}

#[test]
fn compute_reused_next_predecessor_fuel_neighbors() {
    // Use the exact retained N1 fixture, through the normal execution
    // preparation path. The machine below is the predecessor interpreter.
    let source = include_str!("../../tests/bed_038_n1_data/computational.bow");
    let executable = prepare_execution(source, AdmissionLimits::default()).unwrap();
    let root = executable.entry("compute").unwrap();
    let function = executable.function(root).unwrap();
    let Terminator::Goto { target: header } = function.block(function.entry()).terminator() else {
        panic!("compute entry Goto");
    };
    let Terminator::Branch {
        then_target: body, ..
    } = function.block(*header).terminator()
    else {
        panic!("compute header Branch");
    };
    let [Statement::Let {
        local: LocalId(1),
        initializer,
        span,
    }] = function.block(*body).statements()
    else {
        panic!("compute body next Let");
    };
    let statement_span = *span;
    assert!(matches!(&initializer.kind, ExprKind::Call { function, .. }
        if executable.program.function(*function).name() == "step"));

    for fuel in [37, 38] {
        let limits = ExecutionLimits {
            steps: fuel,
            call_depth: 2,
            expression_depth: 2,
            working_storage: 1328,
            ..ExecutionLimits::default()
        };
        let mut machine = Machine::new(&executable, limits);
        machine.start(root).unwrap();
        let error = machine.resume().unwrap_err();
        assert!(matches!(error.kind, ErrorKind::ConfiguredLimit("steps")));
        assert_eq!(machine.steps, fuel);
        assert_eq!(error.origin, statement_span);
        assert_eq!(
            error.expression,
            if fuel == 37 {
                None
            } else {
                Some(initializer.span)
            }
        );
        assert_eq!(machine.frames.len(), 1);
        assert_eq!(machine.frames[0].function, root);
        let frame = &machine.frames[0];
        assert_eq!(frame.block, *body);
        assert_eq!(frame.statement, if fuel == 37 { 0 } else { 1 });
        assert_eq!(machine.storage(), Some(1264));
        assert_eq!(machine.max_storage.get(), 1328);
        assert!(machine.values.is_empty());
        let state = frame
            .slots
            .iter()
            .find(|(place, _)| *place == Place::Local(LocalId(0)))
            .unwrap();
        let Slot::Available(Value::Public(RuntimeValue::Record { fields, .. })) = &state.1 else {
            panic!("compute state record remains live");
        };
        assert_eq!(fields.len(), 2);
        for (id, expected) in [(hir::FieldId(0), 13), (hir::FieldId(1), 63)] {
            assert!(fields
                .iter()
                .any(|(field, value)| *field == id && value.value == expected));
        }
        let next = &machine.frames[0]
            .slots
            .iter()
            .find(|(place, _)| *place == Place::Local(LocalId(1)))
            .unwrap()
            .1;
        if fuel == 37 {
            assert!(matches!(
                next,
                Slot::Available(Value::Public(RuntimeValue::Range(RangeValue {
                    value: 13,
                    ..
                })))
            ));
        } else {
            assert!(matches!(next, Slot::Uninitialized));
        }
        if fuel == 37 {
            assert!(machine.tasks.is_empty());
        } else {
            assert_eq!(machine.tasks.len(), 2);
            assert!(matches!(machine.tasks[0].action, Action::Drive));
            assert!(matches!(
                machine.tasks[1].action,
                Action::Commit(Destination::Slot(Location {
                    frame: 0,
                    place: Place::Local(LocalId(1))
                }))
            ));
        }
        assert_eq!(
            machine.resume().unwrap_err().kind,
            ErrorKind::Integrity("execution is terminal")
        );
        assert_eq!(machine.steps, fuel);
    }
}

#[test]
fn compute_second_initializer_and_next_reuse_machine_cuts() {
    let source = include_str!("../../tests/bed_038_n1_data/computational.bow");
    let executable = prepare_execution(source, AdmissionLimits::default()).unwrap();
    let root = executable.entry("compute").unwrap();
    let mir = executable.function(root).unwrap();
    let Terminator::Goto { target: header } = mir.block(mir.entry()).terminator() else {
        panic!("compute entry Goto");
    };
    let Terminator::Branch {
        then_target: body, ..
    } = mir.block(*header).terminator()
    else {
        panic!("compute header Branch");
    };
    let [Statement::Let {
        local,
        initializer,
        span,
    }] = mir.block(*body).statements()
    else {
        panic!("next Let");
    };
    let ExprKind::Call {
        function: step,
        arguments,
    } = &initializer.kind
    else {
        panic!("next initializer Call");
    };
    let [argument] = arguments.as_slice() else {
        panic!("step argument");
    };
    let callee = executable.function(*step).unwrap();
    let callee_origin = executable.origin(*step, callee.entry()).unwrap().span;
    let Terminator::Return { value: subtraction } = callee.block(callee.entry()).terminator()
    else {
        panic!("step Return");
    };
    let ExprKind::Binary { left, right, .. } = &subtraction.kind else {
        panic!("step subtraction");
    };
    let body_origin = executable.origin(root, *body).unwrap().span;
    for (steps, origin, expr, q, entered, argument_value, publication, cursor) in [
        (39, *span, Some(argument.span), 3, false, None, None, 1),
        (
            40,
            *span,
            Some(initializer.span),
            2,
            false,
            Some(13),
            None,
            1,
        ),
        (41, callee_origin, None, 2, true, None, None, 1),
        (
            42,
            callee_origin,
            Some(subtraction.span),
            3,
            true,
            None,
            None,
            1,
        ),
        (43, callee_origin, Some(left.span), 5, true, None, None, 1),
        (
            44,
            callee_origin,
            Some(right.span),
            4,
            true,
            Some(13),
            None,
            1,
        ),
        (45, body_origin, None, 0, false, None, Some(16), 1),
        (61, *span, None, 0, false, None, Some(16), 0),
        (62, *span, Some(initializer.span), 2, false, None, None, 1),
        (63, *span, Some(argument.span), 3, false, None, None, 1),
    ] {
        let mut machine = Machine::new(
            &executable,
            ExecutionLimits {
                steps,
                call_depth: 2,
                expression_depth: 2,
                working_storage: 1328,
                ..ExecutionLimits::default()
            },
        );
        machine.start(root).unwrap();
        let failure = machine.resume().unwrap_err();
        assert_eq!(
            failure.kind,
            ErrorKind::ConfiguredLimit("steps"),
            "fuel {steps}"
        );
        assert_eq!(
            (failure.origin, failure.expression),
            (origin, expr),
            "fuel {steps}"
        );
        assert_eq!(
            (machine.steps, machine.tasks.len()),
            (steps, q),
            "fuel {steps}"
        );
        assert_eq!(machine.frames.len(), if entered { 2 } else { 1 });
        assert_eq!(machine.storage(), Some(if entered { 1328 } else { 1264 }));
        assert_eq!(machine.max_storage.get(), 1328);
        let caller = &machine.frames[0];
        assert_eq!(
            (caller.id, caller.block, caller.statement),
            (0, *body, cursor)
        );
        let next = &caller
            .slots
            .iter()
            .find(|(place, _)| *place == Place::Local(*local))
            .unwrap()
            .1;
        if let Some(expected) = publication {
            assert!(
                matches!(next, Slot::Available(Value::Public(RuntimeValue::Range(value))) if value.value == expected)
            );
        } else {
            assert!(matches!(next, Slot::Uninitialized));
        }
        if let Some(expected) = argument_value {
            assert!(
                matches!(machine.values.as_slice(), [Value::Public(RuntimeValue::Range(value))]
                if value.value == expected)
            );
        } else {
            assert!(machine.values.is_empty());
        }
        if entered {
            let frame = &machine.frames[1];
            let ordinary = executable.program.function(*step).as_ordinary().unwrap();
            assert_eq!(
                (frame.id, frame.function, frame.call_site),
                (3, *step, initializer.span)
            );
            assert_eq!(ordinary.parameters.len(), 1);
            assert!(
                matches!(frame.slots.as_slice(), [(Place::Parameter(id), Slot::Available(Value::Public(RuntimeValue::Range(value))))]
                if ordinary.parameters.first() == Some(id) && value.value == 13)
            );
        }
        if q >= 2 {
            assert!(matches!(machine.tasks[0].action, Action::Drive));
            assert!(
                matches!(machine.tasks[1].action, Action::Commit(Destination::Slot(Location { frame: 0, place: Place::Local(id) })) if id == *local)
            );
        }
        assert_eq!(
            machine.resume().unwrap_err().kind,
            ErrorKind::Integrity("execution is terminal")
        );
        assert_eq!((machine.steps, machine.tasks.len()), (steps, q));
    }
}

#[test]
fn compute_third_false_arm_and_fourth_reuse_machine_cuts() {
    let source = include_str!("../../tests/bed_038_n1_data/computational.bow");
    let executable = prepare_execution(source, AdmissionLimits::default()).unwrap();
    let root = executable.entry("compute").unwrap();
    let mir = executable.function(root).unwrap();
    let Terminator::Goto { target: header } = mir.block(mir.entry()).terminator() else {
        panic!("compute entry Goto");
    };
    let Terminator::Branch {
        then_target: body, ..
    } = mir.block(*header).terminator()
    else {
        panic!("compute header Branch");
    };
    let body_block = mir.block(*body);
    let [Statement::Let {
        local,
        initializer,
        span,
    }] = body_block.statements()
    else {
        panic!("compute body next Let");
    };
    let Terminator::Branch {
        else_target: otherwise,
        ..
    } = body_block.terminator()
    else {
        panic!("inner Branch");
    };
    let [Statement::CopyFieldAssign {
        value,
        span: assign,
        ..
    }] = mir.block(*otherwise).statements()
    else {
        panic!("false-arm x assignment");
    };
    let ExprKind::Binary { right, .. } = &value.kind else {
        panic!("false-arm subtraction");
    };
    let ExprKind::Call { arguments, .. } = &initializer.kind else {
        panic!("next initializer Call");
    };
    let [argument] = arguments.as_slice() else {
        panic!("step argument");
    };
    let otherwise_origin = executable.origin(root, *otherwise).unwrap().span;
    for (steps, block, cursor, origin, expression, x, left, available) in [
        (76, *otherwise, 1, *assign, Some(right.span), 16, 62, true),
        (77, *otherwise, 1, otherwise_origin, None, 18, 62, true),
        (87, *body, 0, *span, None, 18, 61, true),
        (88, *body, 1, *span, Some(initializer.span), 18, 61, false),
        (89, *body, 1, *span, Some(argument.span), 18, 61, false),
    ] {
        let mut machine = Machine::new(
            &executable,
            ExecutionLimits {
                steps,
                call_depth: 2,
                expression_depth: 2,
                working_storage: 1328,
                ..ExecutionLimits::default()
            },
        );
        machine.start(root).unwrap();
        let error = machine.resume().unwrap_err();
        assert_eq!(
            error.kind,
            ErrorKind::ConfiguredLimit("steps"),
            "fuel {steps}"
        );
        assert_eq!(
            (error.origin, error.expression),
            (origin, expression),
            "fuel {steps}"
        );
        assert_eq!(machine.steps, steps);
        assert_eq!(machine.storage(), Some(1264));
        assert_eq!(machine.max_storage.get(), 1328);
        let [caller] = machine.frames.as_slice() else {
            panic!("only the root frame is live");
        };
        assert_eq!(
            (caller.id, caller.block, caller.statement),
            (0, block, cursor)
        );
        let get = |local| {
            &caller
                .slots
                .iter()
                .find(|(p, _)| *p == Place::Local(local))
                .unwrap()
                .1
        };
        let Slot::Available(Value::Public(RuntimeValue::Record { fields, .. })) = get(LocalId(0))
        else {
            panic!("caller state record is live");
        };
        for (field, number) in [(hir::FieldId(0), x), (hir::FieldId(1), left)] {
            assert!(fields
                .iter()
                .any(|(id, value)| *id == field && value.value == number));
        }
        let next = get(*local);
        if available {
            assert!(matches!(
                next,
                Slot::Available(Value::Public(RuntimeValue::Range(RangeValue {
                    value: 19,
                    ..
                })))
            ));
        } else {
            assert!(matches!(next, Slot::Uninitialized));
        }
        assert_eq!(
            machine.resume().unwrap_err().kind,
            ErrorKind::Integrity("execution is terminal")
        );
    }
}

#[test]
fn compute_fourth_initializer_entry_and_return_machine_cuts() {
    let source = include_str!("../../tests/bed_038_n1_data/computational.bow");
    let executable = prepare_execution(source, AdmissionLimits::default()).unwrap();
    let root = executable.entry("compute").unwrap();
    let mir = executable.function(root).unwrap();
    let Terminator::Goto { target: header } = mir.block(mir.entry()).terminator() else {
        panic!("compute entry Goto");
    };
    let Terminator::Branch {
        then_target: body, ..
    } = mir.block(*header).terminator()
    else {
        panic!("compute header Branch");
    };
    let [Statement::Let {
        local,
        initializer,
        span,
    }] = mir.block(*body).statements()
    else {
        panic!("compute body next Let");
    };
    let ExprKind::Call {
        function,
        arguments,
    } = &initializer.kind
    else {
        panic!("next initializer Call");
    };
    let [argument] = arguments.as_slice() else {
        panic!("step argument");
    };
    let ExprType::Range(word) = argument.ty else {
        panic!("step Word argument");
    };
    let step = executable
        .program
        .function(*function)
        .as_ordinary()
        .unwrap();
    let [parameter] = step.parameters.as_slice() else {
        panic!("step parameter");
    };
    let callee = executable.function(*function).unwrap();
    let Terminator::Return { value } = callee.block(callee.entry()).terminator() else {
        panic!("step Return");
    };
    let ExprKind::Binary { right, .. } = &value.kind else {
        panic!("step subtraction");
    };
    let body_origin = executable.origin(root, *body).unwrap().span;
    let callee_origin = executable.origin(*function, callee.entry()).unwrap().span;
    let argument = Value::Public(RuntimeValue::Range(RangeValue {
        ty: word,
        value: 18,
    }));

    for (steps, origin, expression, queued, entered) in [
        (90, *span, Some(initializer.span), 2, false),
        (91, callee_origin, None, 2, true),
        (94, callee_origin, Some(right.span), 4, true),
        (95, body_origin, None, 0, false),
    ] {
        let mut machine = Machine::new(
            &executable,
            ExecutionLimits {
                steps,
                call_depth: 2,
                expression_depth: 2,
                working_storage: 1328,
                ..ExecutionLimits::default()
            },
        );
        machine.start(root).unwrap();
        let error = machine.resume().unwrap_err();
        assert_eq!(error.kind, ErrorKind::ConfiguredLimit("steps"));
        assert_eq!((error.origin, error.expression), (origin, expression));
        assert_eq!((machine.steps, machine.tasks.len()), (steps, queued));
        assert_eq!(machine.frames.len(), if entered { 2 } else { 1 });
        assert_eq!(machine.next_frame, if steps == 90 { 5 } else { 6 });
        assert_eq!(machine.storage(), Some(if entered { 1328 } else { 1264 }));
        assert_eq!(machine.max_storage.get(), 1328);

        let caller = &machine.frames[0];
        assert_eq!(
            (caller.id, caller.function, caller.block, caller.statement),
            (0, root, *body, 1)
        );
        let next = &caller
            .slots
            .iter()
            .find(|(place, _)| *place == Place::Local(*local))
            .unwrap()
            .1;
        if steps == 95 {
            assert!(matches!(
                next,
                Slot::Available(Value::Public(RuntimeValue::Range(RangeValue { ty, value: 21 })))
                    if *ty == word
            ));
        } else {
            assert!(matches!(next, Slot::Uninitialized));
            assert!(matches!(machine.tasks[0].action, Action::Drive));
            assert!(matches!(
                machine.tasks[1].action,
                Action::Commit(Destination::Slot(Location { frame: 0, place: Place::Local(id) }))
                    if id == *local
            ));
        }
        if entered {
            let frame = &machine.frames[1];
            assert_eq!(
                (
                    frame.id,
                    frame.function,
                    frame.block,
                    frame.statement,
                    frame.call_site
                ),
                (5, *function, callee.entry(), 0, initializer.span)
            );
            assert!(matches!(
                frame.slots.as_slice(),
                [(Place::Parameter(id), Slot::Available(value))]
                    if id == parameter && value == &argument
            ));
        }
        if matches!(steps, 90 | 94) {
            assert_eq!(machine.values.as_slice(), std::slice::from_ref(&argument));
        } else {
            assert!(machine.values.is_empty());
        }
        assert_eq!(
            machine.resume().unwrap_err().kind,
            ErrorKind::Integrity("execution is terminal")
        );
    }
}

#[test]
fn compute_root_return_makes_one_record_move_at_exact_fuel() {
    let source = include_str!("../../tests/bed_038_n1_data/computational.bow");
    let executable = prepare_execution(source, AdmissionLimits::default()).unwrap();
    let root = executable.entry("compute").unwrap();
    let mir = executable.function(root).unwrap();
    let Terminator::Goto { target: header } = mir.block(mir.entry()).terminator() else {
        panic!("compute entry Goto");
    };
    let Terminator::Branch {
        else_target: exit, ..
    } = mir.block(*header).terminator()
    else {
        panic!("compute header Branch");
    };
    let Terminator::Return { value } = mir.block(*exit).terminator() else {
        panic!("compute root Return");
    };
    assert!(matches!(value.kind, ExprKind::Local(LocalId(0))));
    let ExprType::Record(state) = value.ty else {
        panic!("compute State result");
    };
    let record = executable.program.record(state);
    let [x, left] = record.fields.as_slice() else {
        panic!("State fields");
    };
    assert_eq!(record.name, "State");
    assert_eq!(executable.program.field(*x).name, "x");
    assert_eq!(executable.program.field(*left).name, "left");
    let word = executable.program.field(*x).range_type().unwrap();
    let origin = executable.origin(root, *exit).unwrap().span;
    let assert_state = |actual: &RuntimeValue| {
        let RuntimeValue::Record { record, fields } = actual else {
            panic!("returned State record");
        };
        assert_eq!(*record, state);
        assert_eq!(fields.len(), 2);
        for (field, value) in [(*x, 140), (*left, 0)] {
            let ty = executable.program.field(field).range_type().unwrap();
            assert!(fields.contains(&(field, RangeValue { ty, value })));
        }
    };

    for steps in [1673, 1674, 1675] {
        let mut machine = Machine::new(
            &executable,
            ExecutionLimits {
                steps,
                call_depth: 2,
                expression_depth: 2,
                working_storage: 1328,
                ..ExecutionLimits::default()
            },
        );
        machine.start(root).unwrap();
        if steps < 1675 {
            let error = machine.resume().unwrap_err();
            assert_eq!(error.kind, ErrorKind::ConfiguredLimit("steps"));
            assert_eq!(
                (error.origin, error.expression),
                (origin, (steps == 1674).then_some(value.span))
            );
            assert_eq!((machine.steps, machine.next_frame), (steps, 66));
            let [frame] = machine.frames.as_slice() else {
                panic!("only compute remains live");
            };
            assert_eq!(
                (frame.id, frame.function, frame.block, frame.statement),
                (0, root, *exit, 0)
            );
            assert!(machine.values.is_empty());
            assert_eq!(machine.storage(), Some(1264));
            let slot = |local| {
                &frame
                    .slots
                    .iter()
                    .find(|(place, _)| *place == Place::Local(local))
                    .unwrap()
                    .1
            };
            let Slot::Available(Value::Public(result)) = slot(LocalId(0)) else {
                panic!("State remains in the root local");
            };
            assert_state(result);
            assert!(matches!(
                slot(LocalId(1)),
                Slot::Available(Value::Public(RuntimeValue::Range(RangeValue {
                    ty, value: 141
                }))) if *ty == word
            ));
            if steps == 1673 {
                assert!(machine.tasks.is_empty());
            } else {
                assert!(matches!(
                    machine.tasks.as_slice(),
                    [Task {
                        frame: 0,
                        action: Action::Return,
                        ..
                    }]
                ));
            }
            assert_eq!(
                machine.resume().unwrap_err().kind,
                ErrorKind::Integrity("execution is terminal")
            );
        } else {
            // Step the predecessor to the scheduled operand without modifying
            // any limit, then observe the Move, frame retirement and delivery.
            for _ in 0..10_000 {
                if machine.steps == 1674 {
                    break;
                }
                let task = machine.tasks.pop().expect("live predecessor Task");
                machine.step(task).unwrap();
            }
            assert_eq!((machine.steps, machine.next_frame), (1674, 66));
            assert!(matches!(
                machine.tasks.as_slice(),
                [
                    Task { frame: 0, action: Action::Return, .. },
                    Task { frame: 0, action: Action::Eval(operand, 1), .. }
                ] if std::ptr::eq(*operand, value)
            ));
            let operand = machine.tasks.pop().unwrap();
            machine.step(operand).unwrap();
            assert_eq!(machine.steps, 1675);
            assert_eq!(machine.frames.len(), 1);
            assert!(machine.frames[0]
                .slots
                .iter()
                .any(|(place, slot)| *place == Place::Local(LocalId(0))
                    && matches!(slot, Slot::Vacant)));
            let [Value::Public(moved)] = machine.values.as_slice() else {
                panic!("State moved to the return operand");
            };
            assert_state(moved);
            assert_eq!(machine.storage(), Some(1264));

            let ret = machine.tasks.pop().unwrap();
            machine.step(ret).unwrap();
            assert!(machine.frames.is_empty());
            let [Value::Public(retained)] = machine.values.as_slice() else {
                panic!("State retained after frame retirement");
            };
            assert_state(retained);
            assert_eq!(machine.storage(), Some(1136));
            let ExecutionResult::Value(result) = machine.resume().unwrap() else {
                panic!("State must be delivered");
            };
            assert_state(&result);
            assert_eq!(machine.steps, 1675);
            assert!(machine.tasks.is_empty());
            assert!(machine.values.is_empty());
            assert_eq!(machine.storage(), Some(1088));
        }
        assert_eq!(machine.max_storage.get(), 1328);
    }
}

#[test]
fn compute_reused_initializer_parameter_host_failure_preserves_committed_local_reset() {
    let source = include_str!("../../tests/bed_038_n1_data/computational.bow");
    let executable = prepare_execution(source, AdmissionLimits::default()).unwrap();
    let root = executable.entry("compute").unwrap();
    let mir = executable.function(root).unwrap();
    let (next, initializer, span) = mir
        .blocks()
        .find_map(|(_, block)| {
            block.statements().iter().find_map(|row| match row {
                Statement::Let {
                    local: LocalId(1),
                    initializer,
                    span,
                } => Some((LocalId(1), initializer, *span)),
                _ => None,
            })
        })
        .unwrap();
    let ExprKind::Call { function: step, .. } = &initializer.kind else {
        panic!("next initializer Call");
    };
    for (before_invoke, word, next_frame) in [(16, 10, 2), (40, 13, 3)] {
        let mut machine = Machine::new(
            &executable,
            ExecutionLimits {
                steps: before_invoke + 1,
                call_depth: 2,
                expression_depth: 2,
                working_storage: 1328,
                ..ExecutionLimits::default()
            },
        );
        machine.start(root).unwrap();
        // Let the machine reach the exact original Invoke without changing
        // any configured limit. Inject at the next actual parameter allocation.
        let mut reached = false;
        for _ in 0..256 {
            if machine.steps == before_invoke
                && machine.tasks.last().is_some_and(|task| {
                    task.frame == 0
                        && task.expression == Some(initializer.span)
                        && matches!(task.action, Action::Invoke(id, 1) if id == *step)
                })
            {
                reached = true;
                break;
            }
            let task = machine.tasks.pop().expect("live predecessor Task");
            machine.step(task).unwrap();
        }
        assert!(reached);
        let failure = temporaries::FAIL_ALLOCATION.with(|remaining| {
            let previous = remaining.replace(Some(0));
            let outcome = machine.resume();
            remaining.set(previous);
            outcome.unwrap_err()
        });
        assert_eq!(
            failure.kind,
            ErrorKind::Host("synthetic runtime allocation")
        );
        assert_eq!(
            (failure.origin, failure.expression),
            (span, Some(initializer.span))
        );
        assert_eq!(machine.steps, before_invoke + 1);
        assert_eq!(machine.max_storage.get(), 1328);
        assert_eq!(machine.storage(), Some(1264));
        assert_eq!(machine.next_frame, next_frame);
        assert_eq!((machine.frames.len(), machine.tasks.len()), (1, 2));
        assert!(
            matches!(machine.values.as_slice(), [Value::Public(RuntimeValue::Range(value))]
            if value.value == word)
        );
        let slot = &machine.frames[0]
            .slots
            .iter()
            .find(|(place, _)| *place == Place::Local(next))
            .unwrap()
            .1;
        assert!(matches!(slot, Slot::Uninitialized));
        assert_eq!(
            machine.resume().unwrap_err().kind,
            ErrorKind::Integrity("execution is terminal")
        );
    }
}

#[test]
fn compute_combined_fuel_and_storage_preserve_prior_reuse_precedence() {
    let source = include_str!("../../tests/bed_038_n1_data/computational.bow");
    let executable = prepare_execution(source, AdmissionLimits::default()).unwrap();
    let root = executable.entry("compute").unwrap();
    let mir = executable.function(root).unwrap();
    let (next, initializer, span) = mir
        .blocks()
        .find_map(|(_, block)| {
            block.statements().iter().find_map(|row| match row {
                Statement::Let {
                    local: LocalId(1),
                    initializer,
                    span,
                } => Some((LocalId(1), initializer, *span)),
                _ => None,
            })
        })
        .unwrap();
    for (working_storage, steps, word, next_frame, failure) in [
        (1327, 17, 10, 2, "working storage"),
        (1328, 40, 13, 3, "steps"),
    ] {
        let mut machine = Machine::new(
            &executable,
            ExecutionLimits {
                steps: 40,
                call_depth: 2,
                expression_depth: 2,
                working_storage,
                ..ExecutionLimits::default()
            },
        );
        machine.start(root).unwrap();
        let error = machine.resume().unwrap_err();
        assert_eq!(error.kind, ErrorKind::ConfiguredLimit(failure));
        assert_eq!(
            (error.origin, error.expression),
            (span, Some(initializer.span))
        );
        assert_eq!((machine.steps, machine.next_frame), (steps, next_frame));
        assert_eq!((machine.frames.len(), machine.tasks.len()), (1, 2));
        assert_eq!(machine.storage(), Some(1264));
        assert_eq!(machine.max_storage.get(), 1328);
        assert!(
            matches!(machine.values.as_slice(), [Value::Public(RuntimeValue::Range(value))]
            if value.value == word)
        );
        let slot = &machine.frames[0]
            .slots
            .iter()
            .find(|(place, _)| *place == Place::Local(next))
            .unwrap()
            .1;
        assert!(matches!(slot, Slot::Uninitialized));
        assert_eq!(
            machine.resume().unwrap_err().kind,
            ErrorKind::Integrity("execution is terminal")
        );
    }
}

#[test]
fn compute_first_next_fuel_and_local_storage_neighbors() {
    let source = include_str!("../../tests/bed_038_n1_data/computational.bow");
    let executable = prepare_execution(source, AdmissionLimits::default()).unwrap();
    let root = executable.entry("compute").unwrap();
    let mir = executable.function(root).unwrap();
    let Terminator::Goto { target: header } = mir.block(mir.entry()).terminator() else {
        panic!("compute entry Goto");
    };
    let Terminator::Branch {
        then_target: body, ..
    } = mir.block(*header).terminator()
    else {
        panic!("compute header Branch");
    };
    let Some(Statement::Let {
        local,
        initializer,
        span,
    }) = mir.block(*body).statements().first()
    else {
        panic!("first compute body Let");
    };
    assert_eq!(*local, LocalId(1));
    for (steps, limit, failure, cursor, tasks, slots, committed, attempted) in [
        (13, 1264, "steps", 0, 0, 1, 1200, 1200),
        (14, 1263, "working storage", 1, 1, 1, 1200, 1264),
        (14, 1264, "steps", 1, 2, 2, 1264, 1264),
    ] {
        let mut machine = Machine::new(
            &executable,
            ExecutionLimits {
                steps,
                call_depth: 2,
                expression_depth: 2,
                working_storage: limit,
                ..ExecutionLimits::default()
            },
        );
        machine.start(root).unwrap();
        let error = machine.resume().unwrap_err();
        assert_eq!(error.kind, ErrorKind::ConfiguredLimit(failure));
        assert_eq!(error.origin, *span);
        assert_eq!(error.expression, (tasks == 2).then_some(initializer.span));
        assert_eq!(machine.steps, steps);
        assert_eq!(machine.storage(), Some(committed));
        assert_eq!(machine.max_storage.get(), attempted);
        assert_eq!(machine.frames.len(), 1);
        let frame = &machine.frames[0];
        assert_eq!(frame.block, *body);
        assert_eq!(frame.statement, cursor);
        assert_eq!(frame.slots.len(), slots);
        assert_eq!(machine.tasks.len(), tasks);
        assert!(machine.values.is_empty());
        if tasks >= 1 {
            assert!(matches!(machine.tasks[0].action, Action::Drive));
        }
        let next = frame
            .slots
            .iter()
            .find(|(place, _)| *place == Place::Local(*local));
        if tasks == 2 {
            assert!(matches!(next, Some((_, Slot::Uninitialized))));
            assert!(matches!(
                machine.tasks[1].action,
                Action::Commit(Destination::Slot(Location { frame: 0, place: Place::Local(id) }))
                    if id == *local
            ));
        } else {
            assert!(next.is_none());
        }
        assert_eq!(
            machine.resume().unwrap_err().kind,
            ErrorKind::Integrity("execution is terminal")
        );
        assert_eq!(machine.tasks.len(), tasks);
        assert_eq!(machine.steps, steps);
    }
}

#[test]
fn compute_step_entry_storage_preserves_argument_until_parameter_installation() {
    let source = include_str!("../../tests/bed_038_n1_data/computational.bow");
    let executable = prepare_execution(source, AdmissionLimits::default()).unwrap();
    let root = executable.entry("compute").unwrap();
    let root_mir = executable.function(root).unwrap();
    let Terminator::Goto { target: header } = root_mir.block(root_mir.entry()).terminator() else {
        panic!("compute entry Goto");
    };
    let Terminator::Branch {
        then_target: body, ..
    } = root_mir.block(*header).terminator()
    else {
        panic!("compute header Branch");
    };
    let Some(Statement::Let {
        local,
        initializer,
        span,
    }) = root_mir.block(*body).statements().first()
    else {
        panic!("first compute body Let");
    };
    let ExprKind::Call {
        function,
        arguments,
    } = &initializer.kind
    else {
        panic!("compute next Call");
    };
    let [argument] = arguments.as_slice() else {
        panic!("step argument");
    };
    let ExprType::Range(word) = argument.ty else {
        panic!("step Word argument");
    };
    let step = executable
        .program
        .function(*function)
        .as_ordinary()
        .unwrap();
    assert_eq!(step.name, "step");
    let [parameter] = step.parameters.as_slice() else {
        panic!("step parameter");
    };
    let step_mir = executable.function(*function).unwrap();
    let step_origin = executable.origin(*function, step_mir.entry()).unwrap();
    assert!(step_mir.block(step_mir.entry()).statements().is_empty());
    assert!(matches!(
        step_mir.block(step_mir.entry()).terminator(),
        Terminator::Return { .. }
    ));

    for (limit, enters) in [(1327, false), (1328, true)] {
        let mut machine = Machine::new(
            &executable,
            ExecutionLimits {
                steps: 17,
                call_depth: 2,
                expression_depth: 2,
                working_storage: limit,
                ..ExecutionLimits::default()
            },
        );
        machine.start(root).unwrap();
        let error = machine.resume().unwrap_err();
        assert_eq!(machine.steps, 17);
        assert_eq!(machine.max_storage.get(), 1328);
        assert_eq!(machine.tasks.len(), 2);
        assert_eq!(machine.tasks[0].frame, 0);
        assert_eq!(machine.tasks[1].frame, 0);
        assert!(matches!(machine.tasks[0].action, Action::Drive));
        assert!(matches!(
            machine.tasks[1].action,
            Action::Commit(Destination::Slot(Location { frame: 0, place: Place::Local(id) }))
                if id == *local
        ));
        let caller = &machine.frames[0];
        assert_eq!(
            (caller.id, caller.function, caller.block, caller.statement),
            (0, root, *body, 1)
        );
        assert!(caller
            .slots
            .iter()
            .any(|(place, slot)| *place == Place::Local(*local)
                && matches!(slot, Slot::Uninitialized)));
        let exact_word = |value: &Value| matches!(value, Value::Public(RuntimeValue::Range(RangeValue { ty, value: 10 })) if *ty == word);
        if enters {
            assert_eq!(error.kind, ErrorKind::ConfiguredLimit("steps"));
            assert_eq!(error.origin, step_origin.span);
            assert_eq!(error.expression, None);
            assert_eq!(machine.storage(), Some(1328));
            assert_eq!(machine.next_frame, 3);
            assert!(machine.values.is_empty());
            assert_eq!(machine.frames.len(), 2);
            let callee = &machine.frames[1];
            assert_eq!(
                (callee.id, callee.function, callee.block, callee.statement),
                (2, *function, step_mir.entry(), 0)
            );
            assert_eq!(callee.call_site, initializer.span);
            assert!(matches!(
                callee.slots.as_slice(),
                [(Place::Parameter(id), Slot::Available(value))]
                    if id == parameter && exact_word(value)
            ));
        } else {
            assert_eq!(error.kind, ErrorKind::ConfiguredLimit("working storage"));
            assert_eq!(error.origin, *span);
            assert_eq!(error.expression, Some(initializer.span));
            assert_eq!(machine.storage(), Some(1264));
            assert_eq!(machine.next_frame, 2);
            assert_eq!(machine.frames.len(), 1);
            assert!(matches!(machine.values.as_slice(), [value] if exact_word(value)));
        }
        assert_eq!(
            machine.resume().unwrap_err().kind,
            ErrorKind::Integrity("execution is terminal")
        );
        assert_eq!(machine.steps, 17);
        assert_eq!(machine.tasks.len(), 2);
    }
}

#[test]
fn zero_byte_reservation_cannot_exceed_an_already_satisfied_fixed_limit() {
    // General reasoning: if S and L are representable usize values and
    // S <= L, then S.checked_add(0) is Some(S), which remains <= L. These
    // boundary examples exercise the arithmetic only; the full replay must
    // separately establish the fixed-limit and valid-prefix assumptions.
    for current in [0, 1, 719, 1328, usize::MAX] {
        for limit in [current, usize::MAX] {
            assert!(current <= limit);
            assert!(current.checked_add(0).is_some_and(|wanted| wanted <= limit));
        }
    }
}

#[test]
fn short_false_left_publication_storage_neighbors() {
    // Predecessor-machine source control, not a native carrier or replay row.
    let source = include_str!("../../tests/bed_038_n1_data/computational.bow");
    let executable = prepare_execution(source, AdmissionLimits::default()).unwrap();
    let root = executable.entry("short").unwrap();
    assert_eq!(root, FunctionId(4));
    let mir = executable.function(root).unwrap();
    let block = mir.block(mir.entry());
    let Terminator::Return { value } = block.terminator() else {
        panic!("short Return");
    };
    let ExprKind::Binary {
        op: BinaryOp::And,
        left,
        ..
    } = &value.kind
    else {
        panic!("short And");
    };
    assert!(matches!(&left.kind, ExprKind::BoolLiteral(false)));
    let origin = executable.origin(root, mir.entry()).unwrap().span;
    for (storage, succeeds) in [(543, false), (544, true)] {
        let limits = ExecutionLimits {
            steps: 4,
            call_depth: 2,
            expression_depth: 2,
            working_storage: storage,
            ..ExecutionLimits::default()
        };
        let mut machine = Machine::new(&executable, limits);
        machine.start(root).unwrap();
        let outcome = machine.resume();
        assert_eq!(machine.steps, 4);
        assert_eq!(machine.next_frame, 1, "the skipped RHS cannot enter step");
        assert_eq!(machine.max_storage.get(), 544);
        if succeeds {
            assert!(matches!(
                outcome,
                Ok(ExecutionResult::Value(RuntimeValue::Bool(false)))
            ));
            assert!(machine.frames.is_empty());
        } else {
            let error = outcome.unwrap_err();
            assert!(matches!(
                error.kind,
                ErrorKind::ConfiguredLimit("working storage")
            ));
            assert_eq!(error.origin, origin);
            assert_eq!(error.expression, Some(left.span));
            assert_eq!(machine.storage(), Some(496));
            assert_eq!(machine.frames.len(), 1);
            assert_eq!(machine.tasks.len(), 2);
            assert!(matches!(machine.tasks[0].action, Action::Return));
            assert!(matches!(machine.tasks[1].action, Action::ShortCircuit(..)));
            assert!(machine.values.is_empty());
        }
    }
}

#[test]
fn short_left_fuel_depth_storage_precedence_under_combined_limits() {
    let source = include_str!("../../tests/bed_038_n1_data/computational.bow");
    let executable = prepare_execution(source, AdmissionLimits::default()).unwrap();
    let root = executable.entry("short").unwrap();
    let mir = executable.function(root).unwrap();
    let origin = executable.origin(root, mir.entry()).unwrap().span;
    let Terminator::Return { value } = mir.block(mir.entry()).terminator() else {
        panic!("short Return");
    };
    let ExprKind::Binary {
        op: BinaryOp::And,
        left,
        ..
    } = &value.kind
    else {
        panic!("short And");
    };
    for (steps, depth, storage, failure, attempted_storage) in [
        (3, 1, 543, Some("steps"), 496),
        (4, 1, 543, Some("expression depth"), 496),
        (4, 2, 543, Some("working storage"), 544),
        (4, 2, 544, None, 544),
    ] {
        let limits = ExecutionLimits {
            steps,
            call_depth: 1,
            expression_depth: depth,
            working_storage: storage,
            ..ExecutionLimits::default()
        };
        limits.validate().unwrap();
        let mut machine = Machine::new(&executable, limits);
        machine.start(root).unwrap();
        let result = machine.resume();
        assert_eq!(machine.steps, steps);
        assert_eq!(machine.max_storage.get(), attempted_storage);
        assert_eq!(machine.next_frame, 1);
        if let Some(limit) = failure {
            let error = result.unwrap_err();
            assert_eq!(error.kind, ErrorKind::ConfiguredLimit(limit));
            assert_eq!(error.origin, origin);
            assert_eq!(error.expression, Some(left.span));
            assert_eq!(machine.storage(), Some(496));
            assert_eq!(machine.frames.len(), 1);
            assert_eq!(machine.tasks.len(), 2);
            assert!(matches!(machine.tasks[0].action, Action::Return));
            assert!(matches!(machine.tasks[1].action, Action::ShortCircuit(..)));
            assert!(machine.values.is_empty());
            assert_eq!(
                machine.resume().unwrap_err().kind,
                ErrorKind::Integrity("execution is terminal")
            );
            assert_eq!(machine.tasks.len(), 2);
            assert_eq!(machine.steps, steps);
        } else {
            assert!(matches!(
                result,
                Ok(ExecutionResult::Value(RuntimeValue::Bool(false)))
            ));
            assert!(machine.tasks.is_empty());
            assert!(machine.frames.is_empty());
            assert!(machine.values.is_empty());
            assert_eq!(machine.storage(), Some(544));
        }
    }
}

#[test]
fn short_left_value_allocation_failure_follows_storage_gate() {
    let source = include_str!("../../tests/bed_038_n1_data/computational.bow");
    let executable = prepare_execution(source, AdmissionLimits::default()).unwrap();
    let root = executable.entry("short").unwrap();
    let mir = executable.function(root).unwrap();
    let origin = executable.origin(root, mir.entry()).unwrap().span;
    let Terminator::Return { value } = mir.block(mir.entry()).terminator() else {
        panic!("short Return");
    };
    let ExprKind::Binary {
        op: BinaryOp::And,
        left,
        ..
    } = &value.kind
    else {
        panic!("short And");
    };
    for (storage, expected) in [
        (543, ErrorKind::ConfiguredLimit("working storage")),
        (544, ErrorKind::Host("synthetic runtime allocation")),
    ] {
        let limits = ExecutionLimits {
            steps: 4,
            call_depth: 1,
            expression_depth: 2,
            working_storage: storage,
            ..ExecutionLimits::default()
        };
        let mut machine = Machine::new(&executable, limits);
        machine.start(root).unwrap();
        // After start, the And Eval and left Eval queue growths precede
        // the first value allocation. The Return and ShortCircuit use
        // capacity freed by the preceding Task pops.
        let outcome = temporaries::FAIL_ALLOCATION.with(|remaining| {
            let previous = remaining.replace(Some(2));
            let outcome = machine.resume();
            remaining.set(previous);
            outcome
        });
        let error = outcome.unwrap_err();
        assert_eq!(error.kind, expected);
        assert_eq!(error.origin, origin);
        assert_eq!(error.expression, Some(left.span));
        assert_eq!(machine.steps, 4);
        assert_eq!(machine.max_storage.get(), 544);
        assert_eq!(machine.storage(), Some(496));
        assert_eq!(machine.next_frame, 1);
        assert_eq!(machine.frames.len(), 1);
        assert_eq!(machine.tasks.len(), 2);
        assert!(matches!(machine.tasks[0].action, Action::Return));
        assert!(matches!(machine.tasks[1].action, Action::ShortCircuit(..)));
        assert!(machine.values.is_empty());
        assert_eq!(machine.values.capacity(), 0);
        assert_eq!(
            machine.resume().unwrap_err().kind,
            ErrorKind::Integrity("execution is terminal")
        );
        assert_eq!(machine.tasks.len(), 2);
        assert!(machine.values.is_empty());
    }
}

#[test]
fn first_callee_return_operand_task_growth_storage_neighbors() {
    // The exact side can encounter a *later* storage gate; its next failure
    // proves the named Task growth succeeded without inventing a full trace.
    let source = include_str!("../../tests/bed_038_n1_data/computational.bow");
    let executable = prepare_execution(source, AdmissionLimits::default()).unwrap();
    for (name, root_id, callee_id, before, exact, later, before_fuel, later_fuel) in [
        ("compute", 2, 0, 648, 784, 920, 5, 6),
        ("trap", 3, 0, 648, 784, 920, 5, 6),
        ("wide_trap", 6, 5, 720, 856, 904, 6, 7),
    ] {
        let root = executable.entry(name).unwrap();
        assert_eq!(root, FunctionId(root_id));
        let callee = FunctionId(callee_id);
        let mir = executable.function(callee).unwrap();
        let block = mir.block(mir.entry());
        assert!(block.statements().is_empty());
        let Terminator::Return { value } = block.terminator() else {
            panic!("callee Return");
        };
        let origin = executable.origin(callee, mir.entry()).unwrap().span;
        for (storage, expected_current, expected_attempt, expected_fuel, expected_expression) in [
            (exact - 1, before, exact, before_fuel, None),
            (exact, exact, later, later_fuel, Some(value.span)),
        ] {
            let limits = ExecutionLimits {
                steps: 1_675,
                call_depth: 2,
                expression_depth: 2,
                working_storage: storage,
                ..ExecutionLimits::default()
            };
            let mut machine = Machine::new(&executable, limits);
            machine.start(root).unwrap();
            let error = machine.resume().unwrap_err();
            assert!(matches!(
                error.kind,
                ErrorKind::ConfiguredLimit("working storage")
            ));
            assert_eq!(error.origin, origin);
            assert_eq!(error.expression, expected_expression);
            assert_eq!(machine.steps, expected_fuel);
            assert_eq!(machine.storage(), Some(expected_current));
            assert_eq!(machine.max_storage.get(), expected_attempt);
            assert_eq!(machine.frames.len(), 2);
            assert_eq!(machine.frames[1].function, callee);
            assert_eq!(
                machine.tasks.len(),
                if storage == exact - 1 {
                    3 + usize::from(root_id == 6)
                } else {
                    4
                }
            );
            assert!(machine.values.is_empty());
        }
    }
}

#[test]
fn n1_first_machine_cut_neighbors_preserve_committed_queue_and_slot_state() {
    // Predecessor-interpreter source control only. These actual Machine
    // failures corroborate the separately source-derived private N1 prefix;
    // they are not native products, replay evidence, or full-path geometry.
    let source = include_str!("../../tests/bed_038_n1_data/computational.bow");
    let executable = prepare_execution(source, AdmissionLimits::default()).unwrap();
    assert_eq!(compatibility_schedule().machine[0], 88);
    assert_eq!(compatibility_schedule().machine[1], 136);
    assert_eq!(compatibility_schedule().machine[3], 64);
    for (name, threshold, next, queued, slots, cursor) in [
        ("compute", 87, 88, 0, 0, 0),
        ("compute", 88, 224, 0, 0, 0),
        ("compute", 223, 224, 0, 0, 0),
        ("compute", 224, 288, 1, 0, 1),
        ("compute", 287, 288, 1, 0, 1),
        ("compute", 288, 424, 1, 1, 1),
        ("compute", 423, 424, 1, 1, 1),
        ("compute", 424, 560, 2, 1, 1),
        ("compute", 559, 560, 2, 1, 1),
        ("trap", 287, 288, 1, 0, 1),
        ("trap", 423, 424, 1, 1, 1),
        ("trap", 559, 560, 2, 1, 1),
        ("short", 359, 360, 1, 0, 0),
        ("wide_trap", 359, 360, 1, 0, 0),
    ] {
        let root = executable.entry(name).unwrap();
        let limits = ExecutionLimits {
            steps: 10_000,
            call_depth: 2,
            expression_depth: 2,
            working_storage: threshold,
            ..ExecutionLimits::default()
        };
        limits.validate().unwrap();
        let mut machine = Machine::new(&executable, limits);
        let outcome = machine
            .start(root)
            .and_then(|()| machine.resume().map(|_| ()));
        let error = outcome.unwrap_err();
        assert_eq!(
            error.kind,
            ErrorKind::ConfiguredLimit("working storage"),
            "{name} storage {threshold}"
        );
        assert_eq!(
            machine.max_storage.get(),
            next,
            "{name} storage {threshold}"
        );
        assert_eq!(machine.tasks.len(), queued, "{name} storage {threshold}");
        let frame = machine.frames.first();
        if threshold < 88 {
            assert!(frame.is_none());
            assert_eq!(machine.steps, 1);
        } else {
            let frame = frame.unwrap();
            assert_eq!(frame.statement, cursor, "{name} storage {threshold}");
            assert_eq!(frame.slots.len(), slots, "{name} storage {threshold}");
            if slots == 1 {
                assert!(matches!(frame.slots[0].1, Slot::Uninitialized));
            }
        }
        if queued > 0 {
            assert_eq!(machine.tasks[0].frame, 0);
            assert!(
                matches!(machine.tasks[0].action, Action::Drive)
                    == (name == "compute" || name == "trap")
            );
        }
        if queued == 2 {
            assert!(matches!(machine.tasks[1].action, Action::Commit(_)));
        }
        assert!(machine.storage().unwrap() <= threshold);
    }
    for (name, kind, queued, slot_count) in [
        ("compute", 1, 0, 0),
        ("compute", 2, 2, 1),
        ("short", 1, 0, 0),
        ("short", 2, 1, 0),
    ] {
        let root = executable.entry(name).unwrap();
        let limits = ExecutionLimits {
            steps: kind,
            call_depth: 2,
            expression_depth: 2,
            working_storage: 1328,
            ..ExecutionLimits::default()
        };
        let mut machine = Machine::new(&executable, limits);
        machine.start(root).unwrap();
        let error = machine.resume().unwrap_err();
        assert_eq!(error.kind, ErrorKind::ConfiguredLimit("steps"));
        assert_eq!(machine.steps, kind);
        assert_eq!(machine.tasks.len(), queued);
        assert_eq!(machine.frames[0].slots.len(), slot_count);
        assert_eq!(
            machine.frames[0].statement,
            if kind == 1 {
                0
            } else if name == "compute" {
                1
            } else {
                0
            }
        );
    }
}

#[test]
fn n1_next_task_source_neighbors_expose_first_nested_entry_and_operand_cuts() {
    // Actual predecessor-machine diagnostics only. The native candidate has
    // no authority to execute these rows or use them as checker expectations.
    let executable = prepare_execution(
        include_str!("../../tests/bed_038_n1_data/computational.bow"),
        AdmissionLimits::default(),
    )
    .unwrap();
    for (name, storage, next, steps, frames, tasks) in [
        ("compute", 647, 648, 4, 1, 2),
        ("trap", 647, 648, 4, 1, 2),
        ("wide_trap", 495, 496, 3, 1, 2),
        ("wide_trap", 631, 632, 3, 1, 3),
        ("wide_trap", 719, 720, 5, 1, 3),
        ("short", 495, 496, 3, 1, 2),
        ("short", 543, 544, 4, 1, 2),
    ] {
        let root = executable.entry(name).unwrap();
        let limits = ExecutionLimits {
            steps: 10_000,
            call_depth: 2,
            expression_depth: 2,
            working_storage: storage,
            ..ExecutionLimits::default()
        };
        let mut machine = Machine::new(&executable, limits);
        machine.start(root).unwrap();
        let error = machine.resume().unwrap_err();
        assert_eq!(
            error.kind,
            ErrorKind::ConfiguredLimit("working storage"),
            "{name} storage {storage}"
        );
        assert_eq!(machine.max_storage.get(), next, "{name} storage {storage}");
        assert_eq!(machine.steps, steps, "{name} storage {storage}");
        assert_eq!(machine.frames.len(), frames, "{name} storage {storage}");
        assert_eq!(machine.tasks.len(), tasks, "{name} storage {storage}");
        assert!(machine.storage().unwrap() <= storage);
    }
    for (name, expected_steps, expected_tasks) in
        [("compute", 4, 2), ("trap", 4, 2), ("wide_trap", 5, 3)]
    {
        let root = executable.entry(name).unwrap();
        let mut machine = Machine::new(
            &executable,
            ExecutionLimits {
                steps: 10_000,
                call_depth: 1,
                expression_depth: 2,
                working_storage: 1328,
                ..ExecutionLimits::default()
            },
        );
        machine.start(root).unwrap();
        let error = machine.resume().unwrap_err();
        assert_eq!(error.kind, ErrorKind::ConfiguredLimit("call depth"));
        assert_eq!(machine.steps, expected_steps);
        assert_eq!(machine.frames.len(), 1);
        assert_eq!(machine.tasks.len(), expected_tasks);
    }
    for name in ["short", "wide_trap"] {
        let root = executable.entry(name).unwrap();
        let mut machine = Machine::new(
            &executable,
            ExecutionLimits {
                steps: 10_000,
                call_depth: 2,
                expression_depth: 1,
                working_storage: 1328,
                ..ExecutionLimits::default()
            },
        );
        machine.start(root).unwrap();
        let error = machine.resume().unwrap_err();
        assert_eq!(error.kind, ErrorKind::ConfiguredLimit("expression depth"));
        assert_eq!(machine.steps, 4);
    }
}

#[test]
fn seed_record_storage_neighbor_preserves_operands_or_commits_root_local() {
    let source = include_str!("../../tests/bed_038_n1_data/computational.bow");
    let executable = prepare_execution(source, AdmissionLimits::default()).unwrap();
    let seed = executable
        .function(executable.entry("seed").unwrap())
        .unwrap();
    let Terminator::Return { value: record } = seed.block(seed.entry()).terminator() else {
        panic!("seed Return");
    };
    let ExprKind::RecordConstruct {
        record: record_id,
        fields,
    } = &record.kind
    else {
        panic!("seed record");
    };
    let [left, right] = fields.as_slice() else {
        panic!("seed written fields");
    };
    let formed = |expression: &TypedExpr| {
        let (ExprKind::FormedRangeLiteral(value), ExprType::Range(ty)) =
            (&expression.kind, expression.ty)
        else {
            panic!("seed range field");
        };
        RangeValue { ty, value: *value }
    };
    let left_value = formed(&left.value);
    let right_value = formed(&right.value);
    let seed_origin = executable
        .origin(seed.function(), seed.entry())
        .unwrap()
        .span;

    for name in ["compute", "trap"] {
        let root = executable.entry(name).unwrap();
        let mir = executable.function(root).unwrap();
        let entry = mir.block(mir.entry());
        let Some(Statement::Let { local, .. }) = entry.statements().first() else {
            panic!("initial Let");
        };
        let drive_origin =
            if let Some(Statement::CopyFieldAssign { span, .. }) = entry.statements().get(1) {
                *span
            } else {
                executable.origin(root, mir.entry()).unwrap().span
            };
        for storage in [1199, 1200] {
            let mut machine = Machine::new(
                &executable,
                ExecutionLimits {
                    steps: 8,
                    call_depth: 2,
                    expression_depth: 2,
                    working_storage: storage,
                    ..ExecutionLimits::default()
                },
            );
            machine.start(root).unwrap();
            let error = machine.resume().unwrap_err();
            assert_eq!(machine.steps, 8);
            assert_eq!(machine.max_storage.get(), 1200);
            assert_eq!(machine.tasks.capacity(), 6);
            assert_eq!(machine.values.capacity(), 2);
            assert_eq!(machine.frames.capacity(), 2);
            assert_eq!(machine.frames[0].function, root);
            assert_eq!(machine.frames[0].statement, 1);
            let [(place, slot)] = machine.frames[0].slots.as_slice() else {
                panic!("first root local slot");
            };
            assert_eq!(*place, Place::Local(*local));
            if storage == 1199 {
                assert_eq!(error.kind, ErrorKind::ConfiguredLimit("working storage"));
                assert_eq!(error.origin, seed_origin);
                assert_eq!(error.expression, Some(record.span));
                assert_eq!(machine.storage(), Some(1152));
                assert_eq!(machine.frames.len(), 2);
                assert_eq!(machine.frames[1].function, seed.function());
                assert!(matches!(slot, Slot::Uninitialized));
                let [drive, commit, ret] = machine.tasks.as_slice() else {
                    panic!("seed builder queue");
                };
                assert!(matches!(drive.action, Action::Drive));
                assert!(
                    matches!(commit.action, Action::Commit(Destination::Slot(at))
                    if at.frame == 0 && at.place == Place::Local(*local))
                );
                assert!(matches!(ret.action, Action::Return));
                assert_eq!(ret.frame, 1);
                assert!(matches!(
                    machine.values.as_slice(),
                    [Value::Public(RuntimeValue::Range(actual_left)),
                     Value::Public(RuntimeValue::Range(actual_right))]
                        if actual_left == &left_value && actual_right == &right_value
                ));
            } else {
                // Exact builder storage also permits seed Return and Commit.
                // Fuel 8 reaches the next Drive's charge before further work.
                assert_eq!(error.kind, ErrorKind::ConfiguredLimit("steps"));
                assert_eq!(error.origin, drive_origin);
                assert_eq!(error.expression, None);
                assert_eq!(machine.storage(), Some(1200));
                assert_eq!(machine.frames.len(), 1);
                assert!(machine.tasks.is_empty());
                assert!(machine.values.is_empty());
                assert!(
                    matches!(slot, Slot::Available(Value::Public(RuntimeValue::Record {
                    record: actual, fields,
                })) if actual == record_id
                    && matches!(fields.as_slice(), [(lf, lv), (rf, rv)]
                        if *lf == left.field && lv == &left_value
                            && *rf == right.field && rv == &right_value))
                );
            }
            assert_eq!(
                machine.resume().unwrap_err().kind,
                ErrorKind::Integrity("execution is terminal")
            );
        }
    }
}

#[test]
fn wide_right_publication_storage_neighbor_preserves_left_or_reaches_range_trap() {
    let source = include_str!("../../tests/bed_038_n1_data/computational.bow");
    let executable = prepare_execution(source, AdmissionLimits::default()).unwrap();
    let root = executable.entry("wide_trap").unwrap();
    let mir = executable.function(root).unwrap();
    let Terminator::Return { value: binary } = mir.block(mir.entry()).terminator() else {
        panic!("wide Return");
    };
    let ExprKind::Binary {
        op: BinaryOp::Subtract,
        right,
        ..
    } = &binary.kind
    else {
        panic!("wide subtraction");
    };
    let ExprType::Range(ty) = binary.ty else {
        panic!("wide range");
    };
    let origin = executable.origin(root, mir.entry()).unwrap().span;

    for storage in [951, 952] {
        let mut machine = Machine::new(
            &executable,
            ExecutionLimits {
                steps: 8,
                call_depth: 2,
                expression_depth: 2,
                working_storage: storage,
                ..ExecutionLimits::default()
            },
        );
        machine.start(root).unwrap();
        let error = machine.resume().unwrap_err();
        assert_eq!(error.origin, origin);
        assert_eq!(machine.steps, 8);
        assert_eq!(machine.max_storage.get(), 952);
        assert_eq!(machine.frames.len(), 1);
        assert_eq!(machine.frames[0].function, root);
        assert_eq!(machine.frames.capacity(), 2);
        assert_eq!(machine.tasks.capacity(), 5);
        assert!(matches!(machine.tasks[0].action, Action::Return));
        if storage == 951 {
            assert_eq!(error.kind, ErrorKind::ConfiguredLimit("working storage"));
            assert_eq!(error.expression, Some(right.span));
            assert_eq!(machine.storage(), Some(904));
            assert_eq!(machine.tasks.len(), 2);
            assert!(matches!(machine.tasks[1].action, Action::Binary(..)));
            assert_eq!(machine.values.capacity(), 1);
            assert!(matches!(machine.values.as_slice(),
                [Value::Public(RuntimeValue::Range(RangeValue { ty: actual, value: i64::MIN }))]
                    if *actual == ty));
        } else {
            assert_eq!(
                error.kind,
                ErrorKind::RangeTrap {
                    ty,
                    min: i64::MIN,
                    max: i64::MAX,
                    computed: i128::from(i64::MIN) - 1,
                }
            );
            assert_eq!(error.expression, Some(binary.span));
            assert_eq!(machine.storage(), Some(952));
            assert_eq!(machine.tasks.len(), 1);
            assert_eq!(machine.values.capacity(), 2);
            assert!(machine.values.is_empty());
        }
        assert_eq!(
            machine.resume().unwrap_err().kind,
            ErrorKind::Integrity("execution is terminal")
        );
    }
}
