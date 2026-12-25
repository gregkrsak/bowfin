// Ownership unit test suite split across three source files via include! so
// compiler/ownership/mod.rs stays concise while every crate::ownership::tests
// Cargo test identity remains unchanged.

use super::*;
use crate::{compile_source, parse_source, resolve, types};
const DECLARATIONS: &str =
    "type Percent = range 0..100; record Ticket { value: Percent } record Other { value: Percent }";
fn typed(body: &str) -> Program {
    let ast = parse_source(&format!("{DECLARATIONS} {body}")).unwrap();
    types::check(resolve::resolve(&ast).unwrap()).unwrap()
}
#[test]
fn replacement_transfers_rhs_and_preserves_target_availability() {
    let source = "type Percent = range 0..100; record Ticket { value: Percent } fn f(first: Ticket, second: Ticket) -> Ticket { let mut current = first; current = second; return current; }";
    let program = types::check(resolve::resolve(&parse_source(source).unwrap()).unwrap()).unwrap();
    let function = program.functions()[0].as_ordinary().unwrap();
    let mut checker = Checker::new(&program, function);
    checker
        .statements(&function.body[..1], function.id)
        .unwrap();
    checker
        .statements(&function.body[1..2], function.id)
        .unwrap();
    assert_eq!(
        checker.states[&Place::Local(program.locals()[0].id)],
        State::Available
    );
    assert!(matches!(
        checker.states[&Place::Parameter(function.parameters[1])],
        State::Moved { .. }
    ));
    assert_eq!(checker.replacement_target, None);
    assert!(checker.loans.is_empty());
}

#[test]
fn replacement_failure_restores_complete_prepared_state() {
    let p = typed("fn receive(a: Ticket,v: &bool,b: Ticket) -> Ticket { return a; } fn f(first: Ticket,other: Ticket,flag: bool) -> Ticket { let mut target=first; target=receive(other,&flag,target); return target; }");
    let f = p.functions().last().unwrap().as_ordinary().unwrap();
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..1], f.id).unwrap();
    let ValueStatement::Assign { local, value, span } = &f.body[1] else {
        panic!()
    };
    let before = c.clone();
    assert!(c.replace_owned(*local, value, *span).is_err());
    assert_atomic(&c, &before);
}

#[test]
fn replacement_final_loan_failure_rolls_back_successful_rhs_transfer() {
    let p = typed("fn receive(a: Ticket,v: &Ticket) -> Ticket { return a; } fn inspect(v: &Ticket) {} fn f(first: Ticket,other: Ticket) -> Ticket { let mut target=first; let view=&target; target=receive(other,view); inspect(view); return target; }");
    let f = p.functions().last().unwrap().as_ordinary().unwrap();
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..2], f.id).unwrap();
    let ValueStatement::Assign { local, value, span } = &f.body[2] else {
        panic!()
    };
    let before = c.clone();
    let mut prefix = c.clone();
    prefix.expression(value, Transfer::Local(*local)).unwrap();
    assert_ne!(prefix.states, before.states);
    assert!(c
        .replace_owned(*local, value, *span)
        .unwrap_err()
        .message
        .contains("while it is borrowed"));
    assert_atomic(&c, &before);
}

#[test]
fn classification_uses_canonical_value_types_not_aggregate_fields_or_names() {
    let mut program = compile_source(DECLARATIONS).unwrap();
    for range in &mut program.ranges {
        range.name = "display".into();
    }
    for record in &mut program.records {
        record.name = "display".into();
    }
    assert_eq!(ownership_kind(ValueType::Bool), OwnershipKind::Copy);
    assert_eq!(
        ownership_kind(ValueType::Range(program.ranges()[0].id)),
        OwnershipKind::Copy
    );
    for record in program.records() {
        assert_eq!(
            ownership_kind(ValueType::Record(record.id)),
            OwnershipKind::Move
        );
    }
}
#[test]
fn parameters_start_available_and_return_consumes_the_new_local_owner() {
    let program = typed(
        "fn forward(ticket: Ticket, unused: Ticket) -> Ticket { let next = ticket; return next; }",
    );
    let f = program.functions()[0].as_ordinary().unwrap();
    let mut checker = Checker::new(&program, f);
    assert_eq!(
        checker.states[&Place::Parameter(f.parameters[0])],
        State::Available
    );
    assert_eq!(
        checker.states[&Place::Parameter(f.parameters[1])],
        State::Available
    );
    checker.body(f).unwrap();
    let local = program.locals()[0].id;
    assert!(
        matches!(checker.states[&Place::Parameter(f.parameters[0])], State::Moved { transfer: Transfer::Local(id), .. } if id == local)
    );
    assert!(
        matches!(checker.states[&Place::Local(local)], State::Moved { transfer: Transfer::Return(id), .. } if id == f.id)
    );
    assert_eq!(
        checker.states[&Place::Parameter(f.parameters[1])],
        State::Available
    );
}
#[test]
fn ownership_state_is_isolated_to_each_function_and_copy_values_are_not_consumed() {
    let program = typed("fn first(ticket: Ticket) -> Ticket { return ticket; } fn second(ticket: Ticket, value: Percent) -> Ticket { let first = value; let second = value; return ticket; }");
    let first = program.functions()[0].as_ordinary().unwrap();
    let second = program.functions()[1].as_ordinary().unwrap();
    let mut checker = Checker::new(&program, first);
    checker.body(first).unwrap();
    let mut checker = Checker::new(&program, second);
    assert!(!checker
        .states
        .contains_key(&Place::Parameter(first.parameters[0])));
    checker.body(second).unwrap();
    assert_eq!(checker.states.len(), 1);
    assert!(!checker
        .states
        .contains_key(&Place::Parameter(second.parameters[1])));
    for local in program.locals() {
        assert!(!checker.states.contains_key(&Place::Local(local.id)));
    }
}
#[test]
fn parameter_local_function_and_type_metadata_renaming_preserves_ownership() {
    fn rename(program: &mut Program) {
        for range in &mut program.ranges {
            range.name = "display".into();
        }
        for record in &mut program.records {
            record.name = "display".into();
        }
        for parameter in &mut program.parameters {
            parameter.name = "display".into();
        }
        for local in &mut program.locals {
            local.name = "display".into();
        }
        for f in &mut program.functions {
            if let crate::hir::Function::Ordinary(f) = f {
                f.name = "display".into();
            }
        }
    }
    let identity = "fn identity(ticket: Ticket) -> Ticket { return ticket; }";
    let valid = format!("{identity} fn forward(ticket: Ticket) -> Ticket {{ let first = identity(ticket); let next = first; return next; }}");
    let mut program = typed(&valid);
    rename(&mut program);
    check(&program).unwrap();
    for body in [
        "fn bad(ticket: Ticket) -> Ticket { let next = ticket; return ticket; }",
        "fn bad(ticket: Ticket) -> Ticket { let first = ticket; let next = first; return first; }",
        "fn bad(ticket: Ticket) -> Ticket { let next = identity(ticket); return ticket; }",
    ] {
        let mut program = typed(&format!("{identity} {body}"));
        let original = check(&program).unwrap_err();
        rename(&mut program);
        let renamed = check(&program).unwrap_err();
        assert_eq!(renamed.len(), 1);
        assert_eq!(original[0].span, renamed[0].span);
        assert_eq!(renamed[0].message, "use of moved value display");
        assert!(renamed[0].known[0].contains("display"));
    }
}
#[test]
fn loan_provenance_liveness_and_conflicts_ignore_all_display_names() {
    fn rename(program: &mut Program) {
        for range in &mut program.ranges {
            range.name = "display".into();
        }
        for record in &mut program.records {
            record.name = "display".into();
        }
        for field in &mut program.fields {
            field.name = "display".into();
        }
        for parameter in &mut program.parameters {
            parameter.name = "display".into();
        }
        for local in &mut program.locals {
            local.name = "display".into();
        }
        for f in &mut program.functions {
            if let crate::hir::Function::Ordinary(f) = f {
                f.name = "display".into();
            }
        }
    }
    let declarations = "fn inspect(value: &Ticket) -> bool { return true; } fn exclusive(value: &mut Ticket) -> bool { return true; }";
    for body in [
        "let view = &ticket; let first = view; let second = view; let a = inspect(first); let b = inspect(second); return ticket;",
        "let mut owned = ticket; let first = &mut owned; let second = first; let a = exclusive(second); let b = exclusive(&mut owned); return owned;",
        "let view = &ticket; let unused = view; return ticket;",
    ] {
        let mut program = typed(&format!("{declarations} fn example(ticket: Ticket) -> Ticket {{ {body} }}"));
        let original = program.functions()[2].as_ordinary().unwrap().body.clone();
        check(&program).unwrap();
        rename(&mut program);
        assert_eq!(program.functions()[2].as_ordinary().unwrap().body, original);
        check(&program).unwrap();
    }
    for body in [
        "let view = &ticket; let alias = view; let moved = ticket; let predecessor_ok = inspect(alias); return moved;",
        "let mut owned = ticket; let access = &mut owned; let next = access; let view = &owned; let predecessor_ok = exclusive(next); return owned;",
        "let mut owned = ticket; let access = &mut owned; let predecessor_ok = exclusive(access); let bad = exclusive(access); return owned;",
    ] {
        let mut program = typed(&format!("{declarations} fn example(ticket: Ticket) -> Ticket {{ {body} }}"));
        let original = check(&program).unwrap_err();
        rename(&mut program);
        let renamed = check(&program).unwrap_err();
        assert_eq!(original[0].span, renamed[0].span);
        assert!(renamed[0].message.contains("display"));
        assert!(!renamed[0].message.contains("LoanId"));
        assert_eq!(original[0].known.len(), renamed[0].known.len());
    }
}
#[test]
fn reference_classification_and_external_provenance_are_function_local() {
    let program = typed("fn sink(value: &mut Ticket) -> bool { return true; } fn relay(value: &mut Ticket) -> bool { let next = value; return sink(next); } fn shared(value: &Ticket) -> bool { let first = value; let second = value; return true; }");
    let referent = crate::hir::ReferentType::Record(program.records()[0].id);
    assert_eq!(
        ownership_kind(ValueType::SharedRef(referent)),
        OwnershipKind::Copy
    );
    assert_eq!(
        ownership_kind(ValueType::MutableRef(referent)),
        OwnershipKind::Move
    );
    let f = program.functions()[1].as_ordinary().unwrap();
    let mut checker = Checker::new(&program, f);
    assert_eq!(checker.loans.len(), 1);
    assert!(checker.loans.values().all(|loan| loan.owner.is_none()));
    checker.body(f).unwrap();
    assert!(checker.loans.is_empty());
    assert!(matches!(
        checker.states[&Place::Parameter(f.parameters[0])],
        State::Moved { .. }
    ));
    let f = program.functions()[2].as_ordinary().unwrap();
    let mut checker = Checker::new(&program, f);
    assert!(checker.states.is_empty());
    checker.body(f).unwrap();
    assert!(checker.states.is_empty());
    assert!(checker.loans.is_empty());
}
#[test]
fn dereference_and_write_identity_remain_independent_of_diagnostic_names() {
    fn rename(program: &mut Program) {
        for range in &mut program.ranges {
            range.name = "display".into();
        }
        for record in &mut program.records {
            record.name = "display".into();
        }
        for field in &mut program.fields {
            field.name = "display".into();
        }
        for parameter in &mut program.parameters {
            parameter.name = "display".into();
        }
        for local in &mut program.locals {
            local.name = "display".into();
        }
        for f in &mut program.functions {
            if let crate::hir::Function::Ordinary(f) = f {
                f.name = "display".into();
            }
        }
    }
    for body in [
        "fn good(value: Percent, replacement: Percent) -> Percent { let mut owned = value; let view = &owned; let alias = view; let before = *view; let after = *alias; let access = &mut owned; *access = replacement; *access = *access; return owned; }",
        "fn good(value: &mut Percent) -> Percent { let first = value; let observed = *first; return *first; }",
    ] {
        let mut program = typed(body);
        let original = program.functions()[0].as_ordinary().unwrap().body.clone();
        check(&program).unwrap();
        rename(&mut program);
        assert_eq!(original, program.functions()[0].as_ordinary().unwrap().body);
        check(&program).unwrap();
    }
    for body in [
        "fn bad(value: &Ticket) -> Ticket { return *value; }",
        "fn bad(value: &mut Ticket, replacement: Ticket) -> bool { *value = replacement; return true; }",
        "fn bad(value: Percent) -> Percent { let mut owned = value; let access = &mut owned; let next = access; return *access; }",
        "fn bad(value: Percent) -> Percent { let mut owned = value; let access = &mut owned; *access = owned; return owned; }",
        "fn bad(value: Percent) -> Percent { let mut owned = value; let view = &owned; let access = &mut owned; return *view; }",
    ] {
        let mut program = typed(body);
        let original = check(&program).unwrap_err();
        rename(&mut program);
        let renamed = check(&program).unwrap_err();
        assert_eq!(original[0].span, renamed[0].span);
        assert!(renamed[0].message.contains("display"));
        assert_eq!(original[0].known.len(), renamed[0].known.len());
        assert!(!renamed[0].message.contains("LoanId"));
    }
}
#[test]
fn borrowed_copy_access_preserves_handle_availability_and_loan_identity() {
    let program = typed("fn update(value: &mut Percent, replacement: Percent) -> Percent { let before = *value; *value = replacement; return *value; }");
    let f = program.functions()[0].as_ordinary().unwrap();
    let reference = Place::Parameter(f.parameters[0]);
    let mut checker = Checker::new(&program, f);
    let original_loan = checker.handles[&reference];
    let ValueStatement::Let {
        local, initializer, ..
    } = &f.body[0]
    else {
        panic!("let")
    };
    assert_eq!(
        checker
            .expression(initializer, Transfer::Local(*local))
            .unwrap(),
        None
    );
    assert_eq!(checker.states[&reference], State::Available);
    assert_eq!(checker.handles[&reference], original_loan);
    assert_eq!(checker.loans.len(), 1);
    assert_eq!(checker.next_loan, 1);
    // Full read/write/read leaves the handle available and releases the original
    // external loan after last use; no replacement/destruction state is added.
    let mut checker = Checker::new(&program, f);
    checker.body(f).unwrap();
    assert_eq!(checker.states[&reference], State::Available);
    assert_eq!(checker.next_loan, 1);
    assert!(checker.loans.is_empty());
}
#[test]
fn possible_joined_loan_survives_conditional_handle_unavailability() {
    let p = typed("fn sink(access: &mut Percent) -> bool { return true; } fn bad(flag: bool, value: Percent) -> Percent { let mut owned = value; let access = &mut owned; if flag { let done = sink(access); } let observed = owned; return *access; }");
    let f = p.functions()[1].as_ordinary().unwrap();
    let mut checker = Checker::new(&p, f);
    checker.statements(&f.body[..3], f.id).unwrap();
    let access = Place::Local(p.locals()[1].id);
    assert!(matches!(
        checker.states[&access],
        State::ConditionalMove { .. }
    ));
    let loan = checker.handles[&access];
    assert!(checker.loans.contains_key(&loan));
    checker.expire();
    assert!(checker.loans.contains_key(&loan));
    assert!(checker.loans.values().all(|loan| loan.held == 0));
    let error = checker.statements(&f.body[3..], f.id).unwrap_err();
    assert!(error.message.contains("exclusively borrowed"));
}
#[test]
fn all_path_expiry_does_not_restore_the_moved_handle_or_export_branch_loans() {
    let p = typed("fn sink(access: &mut Percent) -> bool { return true; } fn example(flag: bool, value: Percent) -> Percent { let mut owned = value; let access = &mut owned; if flag { let next = access; let done = sink(next); } else { let other = &mut owned; *other = value; } return owned; }");
    let f = p.functions()[1].as_ordinary().unwrap();
    let mut checker = Checker::new(&p, f);
    checker.statements(&f.body[..3], f.id).unwrap();
    assert!(matches!(
        checker.states[&Place::Local(p.locals()[1].id)],
        State::ConditionalMove { .. }
    ));
    assert!(checker.loans.is_empty());
    assert_eq!(checker.handles.len(), 1);
    assert!(!checker
        .handles
        .contains_key(&Place::Local(p.locals()[2].id)));
    assert!(!checker
        .handles
        .contains_key(&Place::Local(p.locals()[4].id)));
    checker.statements(&f.body[3..], f.id).unwrap();
}
#[test]
fn future_use_decomposition_preserves_suffix_and_excludes_sibling_counts() {
    let p = typed("fn example(flag: bool, view: &Percent, access: &mut Percent) -> Percent { if flag { let observed = *view; } else { let observed = *access; } return *view; }");
    let f = p.functions()[0].as_ordinary().unwrap();
    let ValueStatement::If {
        condition,
        then_body,
        else_body,
        ..
    } = &f.body[0]
    else {
        panic!()
    };
    let mut all = future_uses(&f.body);
    let mut condition_uses = FutureUses::new();
    count_expression(condition, &mut condition_uses);
    subtract_uses(&mut all, &condition_uses);
    let then_uses = future_uses(then_body);
    let else_uses = future_uses(else_body);
    subtract_uses(&mut all, &then_uses);
    subtract_uses(&mut all, &else_uses);
    let view = Place::Parameter(f.parameters[1]);
    let access = Place::Parameter(f.parameters[2]);
    let then_future = with_branch_uses(&all, &then_uses);
    let else_future = with_branch_uses(&all, &else_uses);
    assert_eq!(then_future[&view], 2);
    assert_eq!(then_future[&access], 0);
    assert_eq!(else_future[&view], 1);
    assert_eq!(else_future[&access], 1);
}
#[test]
fn path_liveness_outcomes_ignore_all_display_names() {
    fn rename(p: &mut Program) {
        for r in &mut p.ranges {
            r.name = "display".into();
        }
        for r in &mut p.records {
            r.name = "display".into();
        }
        for field in &mut p.fields {
            field.name = "display".into();
        }
        for parameter in &mut p.parameters {
            parameter.name = "display".into();
        }
        for local in &mut p.locals {
            local.name = "display".into();
        }
        for f in &mut p.functions {
            if let crate::hir::Function::Ordinary(f) = f {
                f.name = "display".into();
            }
        }
    }
    for body in [
        "fn example(flag: bool, value: Percent) -> Percent { let mut owned = value; let view = &owned; if flag { let alias = view; let observed = *alias; } else { let access = &mut owned; *access = value; } return owned; }",
        "fn example(flag: bool, value: Percent) -> Percent { let mut owned = value; let first = &mut owned; if flag { let second = first; *second = value; } else { let observed = owned; } return owned; }",
    ] {
        let mut p = typed(body);
        check(&p).unwrap();
        let before = crate::mir::lower(&p);
        rename(&mut p);
        check(&p).unwrap();
        assert_eq!(before, crate::mir::lower(&p));
    }
    for body in [
        "fn bad(flag: bool, value: Percent) -> Percent { let mut owned = value; let view = &owned; if flag { let observed = *view; } else { let access = &mut owned; } return *view; }",
        "fn sink(access: &mut Percent) -> bool { return true; } fn bad(flag: bool, value: Percent) -> Percent { let mut owned = value; let access = &mut owned; if flag { let done = sink(access); } let observed = owned; return *access; }",
    ] {
        let mut p = typed(body);
        let before = check(&p).unwrap_err();
        rename(&mut p);
        let after = check(&p).unwrap_err();
        assert_eq!(before[0].span, after[0].span);
        assert_eq!(before[0].known, after[0].known);
        assert!(after[0].message.contains("display"));
    }
}
#[test]
fn loops_preserve_header_state_and_scope_nested_copy_locals() {
    let p = typed("fn f(flag: bool, value: Percent, ticket: Ticket) -> Percent { let mut owned = value; let view = &owned; while flag { let copied = owned; if flag { let observed = copied; } while flag { let nested = copied; } } return *view; }");
    let f = p.functions()[0].as_ordinary().unwrap();
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..2], f.id).unwrap();
    c.expire();
    let header = c.clone();
    assert_eq!(header.loans.len(), 1);
    c.statements(&f.body[2..3], f.id).unwrap();
    assert!(c.same_loop_state(&header));
    assert_ne!(c.remaining, header.remaining);
    assert!(c.loop_scope.is_none());
    assert_eq!(c.states.len(), 1); // Untouched record parameter only.
    assert_eq!(c.handles.len(), 1); // No body-local provenance escapes.
    c.statements(&f.body[3..], f.id).unwrap();
    assert!(c.loans.is_empty());
}
#[test]
fn expired_loans_do_not_resurrect_at_backedges() {
    let p = typed("fn f(flag: bool, value: Percent) -> Percent { let mut owned = value; let view = &owned; let observed = *view; while flag { owned = value; while flag { owned = owned; } } return owned; }");
    let f = p.functions()[0].as_ordinary().unwrap();
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..3], f.id).unwrap();
    assert!(c.loans.is_empty());
    let header = c.clone();
    c.statements(&f.body[3..4], f.id).unwrap();
    assert!(c.same_loop_state(&header));
    assert!(c.loans.is_empty());
}
#[test]
fn forbidden_loop_activity_cannot_silently_change_outer_state() {
    for (body, message) in [
        ("fn f(flag: bool, ticket: Ticket) -> Ticket { while flag { let moved = ticket; } return ticket; }", "pre-existing non-Copy value"),
        ("fn f(flag: bool, access: &mut Percent, value: Percent) -> Percent { while flag { let moved = access; } return value; }", "loop-carried mutable reference"),
    ] {
        let p = typed(body);
        let f = p.functions()[0].as_ordinary().unwrap();
        let mut c = Checker::new(&p, f);
        c.expire();
        let header = c.clone();
        let error = c.statements(&f.body[..1], f.id).unwrap_err();
        assert!(error.message.contains(message));
        assert!(error.required.contains("unchanged provenance") || error.required.contains("future generalized cyclic"));
        assert!(c.same_loop_state(&header));
    }
}
#[test]
fn loop_state_equality_detects_drift_but_ignores_display_metadata() {
    let mut p = typed("fn f(flag: bool, value: Percent, ticket: Ticket) -> Percent { let mut owned = value; let view = &owned; while flag { let copied = owned; } return *view; }");
    let f = p.functions()[0].as_ordinary().unwrap();
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..2], f.id).unwrap();
    let mut drift = c.clone();
    drift.states.insert(
        Place::Parameter(f.parameters[2]),
        State::ConditionalMove { span: f.span },
    );
    assert!(!drift.same_loop_state(&c));
    let mut drift = c.clone();
    drift.handles.clear();
    assert!(!drift.same_loop_state(&c));
    let mut drift = c.clone();
    drift.loans.clear();
    assert!(!drift.same_loop_state(&c));
    let mut drift = c.clone();
    drift.next_loan += 1;
    assert!(!drift.same_loop_state(&c));
    let mut metadata = c.clone();
    for loan in metadata.loans.values_mut() {
        loan.span = Span {
            start: 0,
            end: 0,
            ..f.span
        };
    }
    assert!(metadata.same_loop_state(&c));
    let owner = Place::Parameter(f.parameters[2]);
    metadata.states.insert(
        owner,
        State::Moved {
            span: f.span,
            transfer: Transfer::Return(f.id),
        },
    );
    let mut same_availability = metadata.clone();
    same_availability.states.insert(
        owner,
        State::Moved {
            span: Span {
                start: 0,
                end: 0,
                ..f.span
            },
            transfer: Transfer::Local(p.locals()[0].id),
        },
    );
    assert!(same_availability.same_loop_state(&metadata));
    let before = crate::mir::lower(&p);
    check(&p).unwrap();
    for local in &mut p.locals {
        local.name = "display".into();
    }
    for param in &mut p.parameters {
        param.name = "display".into();
    }
    for range in &mut p.ranges {
        range.name = "display".into();
    }
    for f in &mut p.functions {
        if let crate::hir::Function::Ordinary(f) = f {
            f.name = "display".into();
        }
    }
    check(&p).unwrap();
    assert_eq!(before, crate::mir::lower(&p));
}
#[test]
fn iteration_local_move_states_evolve_then_leave_header_unchanged() {
    let p = typed("fn fresh() -> Ticket { return fresh(); } fn consume(value: Ticket) -> bool { return true; } fn f(flag: bool, ticket: Ticket) -> Ticket { while flag { let first = fresh(); let second = first; let unused = fresh(); let done = consume(second); } return ticket; }");
    let f = p.functions()[2].as_ordinary().unwrap();
    let mut c = Checker::new(&p, f);
    c.expire();
    let header = c.clone();
    let ValueStatement::While {
        condition, body, ..
    } = &f.body[0]
    else {
        panic!()
    };
    let mut iteration = c.clone();
    iteration.loop_scope = Some(LoopScope::new(&header, true));
    iteration
        .expression(condition, Transfer::Return(f.id))
        .unwrap();
    iteration.loop_scope.as_mut().unwrap().condition = false;
    iteration.statements(body, f.id).unwrap();
    let places: Vec<_> = body
        .iter()
        .map(|s| match s {
            ValueStatement::Let { local, .. } => Place::Local(*local),
            _ => panic!(),
        })
        .collect();
    assert!(matches!(iteration.states[&places[0]], State::Moved { .. }));
    assert!(matches!(iteration.states[&places[1]], State::Moved { .. }));
    assert_eq!(iteration.states[&places[2]], State::Available);
    assert!(!iteration.same_loop_state(&header));
    iteration.scope_loop_locals(&header);
    assert!(iteration.same_loop_state(&header));
    assert_eq!(iteration.states.len(), 1);
    // Actual loop checking uses the same cleanup, including owners not consumed
    // explicitly; scope exit does not imply runtime destruction or cleanup code.
    c.statements(&f.body[..1], f.id).unwrap();
    assert!(c.same_loop_state(&header));
    assert!(c.loop_scope.is_none());
    c.statements(&f.body[1..], f.id).unwrap();
}
#[test]
fn carried_move_and_replacement_failures_preserve_original_checker_state() {
    for body in [
        "fn f(flag: bool, ticket: Ticket) -> Ticket { while flag { let moved = ticket; } return ticket; }",
        "fn consume(value: Ticket) -> bool { return true; } fn f(flag: bool, ticket: Ticket) -> Ticket { while flag { let done = consume(ticket); } return ticket; }",
        "fn f(flag: bool, ticket: Ticket) -> Ticket { while flag { if flag { let moved = ticket; } } return ticket; }",
        "fn f(flag: bool, ticket: Ticket) -> Ticket { while flag { while flag { let moved = ticket; } } return ticket; }",
        "fn fresh() -> Ticket { return fresh(); } fn f(flag: bool, ticket: Ticket) -> Ticket { while flag { let mut local = fresh(); local = ticket; } return ticket; }",
        "fn fresh() -> Ticket { return fresh(); } fn pair(first: Ticket, second: Ticket) -> bool { return true; } fn f(flag: bool, ticket: Ticket) -> Ticket { while flag { let local = fresh(); let done = pair(local, ticket); } return ticket; }",
    ] {
        let p = typed(body);
        let f = p.functions().last().unwrap().as_ordinary().unwrap();
        let mut c = Checker::new(&p, f);
        c.expire();
        let header = c.clone();
        let error = c.statements(&f.body[..1], f.id).unwrap_err();
        assert!(error.message.contains("pre-existing non-Copy") || error.message.contains("cannot replace non-Copy"));
        assert!(c.same_loop_state(&header));
        assert_eq!(c.remaining, header.remaining);
        // The transfer guard itself is atomic, independently of loop cloning.
        c.loop_scope = Some(LoopScope::new(&header, false));
        assert!(c.consume(Place::Parameter(f.parameters[1]), f.span, Transfer::Return(f.id)).is_err());
        assert!(c.same_loop_state(&header));
        assert_eq!(c.remaining, header.remaining);
    }
}
#[test]
fn nested_loop_header_protects_outer_iteration_owner_without_mutation() {
    let p = typed("fn fresh() -> Ticket { return fresh(); } fn f(flag: bool) -> bool { while flag { let outer = fresh(); while flag { let moved = outer; } } return flag; }");
    let f = p.functions()[1].as_ordinary().unwrap();
    let ValueStatement::While { body, .. } = &f.body[0] else {
        panic!()
    };
    let mut c = Checker::new(&p, f);
    c.loop_scope = Some(LoopScope::new(&c, false));
    c.statements(&body[..1], f.id).unwrap();
    let ValueStatement::Let { local, .. } = body[0] else {
        panic!()
    };
    let owner = Place::Local(local);
    assert!(!c
        .loop_scope
        .as_ref()
        .unwrap()
        .header_places
        .contains(&owner));
    let outer = c.clone();
    let error = c.statements(&body[1..], f.id).unwrap_err();
    assert!(error.message.contains("pre-existing non-Copy value outer"));
    assert_eq!(c.states[&owner], State::Available);
    assert!(c.same_loop_state(&outer));
    assert_eq!(c.remaining, outer.remaining);
}
#[test]
fn lexical_cleanup_cannot_hide_drift_of_a_header_owner() {
    let p = typed("fn fresh() -> Ticket { return fresh(); } fn f(flag: bool, ticket: Ticket) -> Ticket { while flag { let local = fresh(); } return ticket; }");
    let f = p.functions()[1].as_ordinary().unwrap();
    let c = Checker::new(&p, f);
    let mut drift = c.clone();
    drift.states.insert(
        Place::Parameter(f.parameters[1]),
        State::Moved {
            span: f.span,
            transfer: Transfer::Return(f.id),
        },
    );
    let ValueStatement::While { body, .. } = &f.body[0] else {
        panic!()
    };
    let ValueStatement::Let { local, .. } = body[0] else {
        panic!()
    };
    drift.states.insert(Place::Local(local), State::Available);
    drift.scope_loop_locals(&c);
    assert!(!drift.states.contains_key(&Place::Local(local)));
    assert!(!drift.same_loop_state(&c));
}
#[test]
fn iteration_local_acceptance_and_carried_rejections_ignore_display_names() {
    fn rename(p: &mut Program) {
        for r in &mut p.ranges {
            r.name = "display".into();
        }
        for r in &mut p.records {
            r.name = "display".into();
        }
        for field in &mut p.fields {
            field.name = "display".into();
        }
        for parameter in &mut p.parameters {
            parameter.name = "display".into();
        }
        for local in &mut p.locals {
            local.name = "display".into();
        }
        for function in &mut p.functions {
            if let crate::hir::Function::Ordinary(f) = function {
                f.name = "display".into();
            }
        }
    }
    for body in [
        "fn fresh() -> Ticket { return fresh(); } fn consume(ticket: Ticket) -> bool { return true; } fn f(flag: bool) -> bool { while flag { let first = fresh(); let second = first; if flag { let done = consume(second); } else { let done = consume(second); } } return flag; }",
        "fn fresh() -> Ticket { return fresh(); } fn consume(ticket: Ticket) -> bool { return true; } fn f(flag: bool) -> bool { while flag { let first = fresh(); while flag { let second = fresh(); let done = consume(second); } let done = consume(first); } return flag; }",
    ] {
        let mut p = typed(body);
        check(&p).unwrap();
        let before = crate::mir::lower(&p);
        rename(&mut p);
        check(&p).unwrap();
        assert_eq!(before, crate::mir::lower(&p));
    }
    for body in [
        "fn f(flag: bool, ticket: Ticket) -> bool { while flag { let moved = ticket; } return flag; }",
        "fn fresh() -> Ticket { return fresh(); } fn f(flag: bool) -> bool { while flag { let outer = fresh(); while flag { let moved = outer; } } return flag; }",
    ] {
        let mut p = typed(body);
        let before = check(&p).unwrap_err();
        rename(&mut p);
        let after = check(&p).unwrap_err();
        assert_eq!(before[0].span, after[0].span);
        assert_eq!(before[0].required, after[0].required);
        assert_eq!(before[0].known, after[0].known);
        assert!(after[0].message.contains("pre-existing non-Copy value display"));
    }
}
#[test]
fn header_handle_transfer_and_condition_guards_are_atomic() {
    let p = typed("fn f(flag: bool, access: &mut Percent, value: Percent) -> Percent { while flag { let next = access; } return value; }");
    let f = p.functions()[0].as_ordinary().unwrap();
    let mut c = Checker::new(&p, f);
    c.expire();
    let header = c.clone();
    let reference = Place::Parameter(f.parameters[1]);
    c.loop_scope = Some(LoopScope::new(&header, false));
    assert!(c
        .consume(reference, f.span, Transfer::Return(f.id))
        .unwrap_err()
        .message
        .contains("loop-carried mutable reference"));
    assert!(c.same_loop_state(&header));
    assert_eq!(c.remaining, header.remaining);
    c.loop_scope.as_mut().unwrap().condition = true;
    for write in [false, true] {
        assert!(c
            .borrowed_access(reference, f.span, write)
            .unwrap_err()
            .message
            .contains("while conditions"));
    }
    assert!(c.same_loop_state(&header));
    assert_eq!(c.remaining, header.remaining);
    c.assert_no_holds();
}
#[test]
fn body_loans_and_aliases_evolve_then_cleanup_restores_header_allocator() {
    let p = typed("fn f(flag: bool, value: Percent) -> Percent { let mut current = value; let outside = &value; while flag { let view = &value; let alias = view; let observed = *alias; let access = &mut current; *access = observed; } return *outside; }");
    let f = p.functions()[0].as_ordinary().unwrap();
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..2], f.id).unwrap();
    let header = c.clone();
    let ValueStatement::While { body, span, .. } = &f.body[2] else {
        panic!()
    };
    let mut iteration = c.clone();
    iteration.loop_scope = Some(LoopScope::new(&header, false));
    iteration.statements(&body[..2], f.id).unwrap();
    let ValueStatement::Let { local: view, .. } = body[0] else {
        panic!()
    };
    let ValueStatement::Let { local: alias, .. } = body[1] else {
        panic!()
    };
    let provenance = iteration.handles[&Place::Local(view)];
    assert_eq!(provenance, iteration.handles[&Place::Local(alias)]);
    assert_eq!(provenance.0, header.next_loan);
    assert!(iteration.loans.contains_key(&provenance));
    iteration.statements(&body[2..], f.id).unwrap();
    assert!(iteration.next_loan > header.next_loan);
    assert!(iteration.handles.len() > header.handles.len());
    iteration.finish_loop_provenance(&header, *span).unwrap();
    assert!(iteration.same_loop_state(&header));
    assert_eq!(iteration.next_loan, header.next_loan);
    c.statements(&f.body[2..3], f.id).unwrap();
    assert!(c.same_loop_state(&header));
}
#[test]
fn allocator_normalization_cannot_hide_surviving_loan_or_handle() {
    let p = typed("fn f(view: &Percent, value: Percent) -> Percent { return *view; }");
    let f = p.functions()[0].as_ordinary().unwrap();
    let header = Checker::new(&p, f);
    let reference = Place::Parameter(f.parameters[0]);
    let owner = Place::Parameter(f.parameters[1]);
    for dangling in [false, true] {
        let mut broken = header.clone();
        let new = broken.add_loan(Some(owner), BorrowKind::Shared, f.span);
        // Fault injection: a header handle must never acquire new provenance.
        broken.handles.insert(reference, new);
        if dangling {
            broken.loans.remove(&new);
        }
        let allocated = broken.next_loan;
        let error = broken.finish_loop_provenance(&header, f.span).unwrap_err();
        assert!(error
            .message
            .contains("iteration-created reference state survives"));
        assert_eq!(broken.next_loan, allocated);
        assert_eq!(broken.handles[&reference], new);
    }
    let mut broken = header.clone();
    let new = broken.add_loan(Some(owner), BorrowKind::Mutable, f.span);
    broken.loans.get_mut(&new).unwrap().held = 1; // Escaped operation hold.
    let allocated = broken.next_loan;
    assert!(broken.finish_loop_provenance(&header, f.span).is_err());
    assert_eq!(broken.next_loan, allocated);
    assert!(broken.loans.contains_key(&new));
    let mut broken = header.clone();
    broken.next_loan -= 1;
    assert!(broken
        .finish_loop_provenance(&header, f.span)
        .unwrap_err()
        .message
        .contains("allocation state"));
    assert_ne!(broken.next_loan, header.next_loan);
}
#[test]
fn lexical_handle_cleanup_expires_loan_before_safe_allocator_reuse() {
    let p = typed(
        "fn f(value: Percent) -> Percent { while false { let view = &value; } return value; }",
    );
    let f = p.functions()[0].as_ordinary().unwrap();
    let header = Checker::new(&p, f);
    let ValueStatement::While { body, span, .. } = &f.body[0] else {
        panic!()
    };
    let ValueStatement::Let { local, .. } = body[0] else {
        panic!()
    };
    let mut iteration = header.clone();
    let new = iteration.add_loan(
        Some(Place::Parameter(f.parameters[0])),
        BorrowKind::Shared,
        *span,
    );
    iteration.handles.insert(Place::Local(local), new);
    // A branch/body scoped handle cannot escape even with stale suffix counts.
    iteration.remaining.insert(Place::Local(local), 1);
    iteration.expire();
    assert!(iteration.loans.contains_key(&new));
    iteration.finish_loop_provenance(&header, *span).unwrap();
    assert!(!iteration.handles.contains_key(&Place::Local(local)));
    assert!(!iteration.loans.contains_key(&new));
    assert!(iteration.same_loop_state(&header));
}
#[test]
fn post_loop_loan_reuse_cannot_alias_transient_provenance_or_header_loan() {
    let p = typed("fn f(flag: bool, value: Percent) -> Percent { let mut first = value; let mut second = value; let outside = &first; while flag { let view = &second; let before = *view; } let access = &mut second; *access = value; return *outside; }");
    let f = p.functions()[0].as_ordinary().unwrap();
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..3], f.id).unwrap();
    let header = c.clone();
    c.statements(&f.body[3..4], f.id).unwrap();
    assert!(c.same_loop_state(&header));
    let reused = LoanId(header.next_loan);
    assert!(!c.loans.contains_key(&reused));
    c.statements(&f.body[4..5], f.id).unwrap();
    let ValueStatement::Let { local: access, .. } = f.body[4] else {
        panic!()
    };
    let ValueStatement::Let { local: second, .. } = f.body[1] else {
        panic!()
    };
    assert_eq!(c.handles[&Place::Local(access)], reused);
    assert_eq!(c.loans[&reused].owner, Some(Place::Local(second)));
    assert_eq!(c.loans[&reused].kind, BorrowKind::Mutable);
    assert_eq!(c.loans.len(), 2);
    for (place, id) in &header.handles {
        assert_eq!(c.handles[place], *id);
    }
    c.statements(&f.body[5..], f.id).unwrap();
    assert!(c.loans.is_empty());
}
#[test]
fn nested_loops_preserve_outer_provenance_and_restore_relative_boundary() {
    let p = typed("fn f(flag: bool, value: Percent) -> Percent { while flag { let outer = &value; while flag { let inner = &value; let observed = *inner; } let later = *outer; } return value; }");
    let f = p.functions()[0].as_ordinary().unwrap();
    let ValueStatement::While { body, span, .. } = &f.body[0] else {
        panic!()
    };
    let mut c = Checker::new(&p, f);
    let header = c.clone();
    c.loop_scope = Some(LoopScope::new(&header, false));
    c.statements(&body[..1], f.id).unwrap();
    let ValueStatement::Let { local, .. } = body[0] else {
        panic!()
    };
    let outer = Place::Local(local);
    let provenance = c.handles[&outer];
    let before_inner = c.clone();
    c.statements(&body[1..2], f.id).unwrap();
    assert!(c.same_loop_state(&before_inner));
    assert!(c.loop_handle(outer, *span).is_ok()); // Restored outer boundary.
    let mut inner = c.clone();
    inner.loop_scope = Some(LoopScope::new(&c, false));
    assert!(inner.loop_handle(outer, *span).is_ok());
    assert!(inner
        .loop_scope
        .as_ref()
        .unwrap()
        .header_handles
        .contains(&outer));
    assert!(c.loans.contains_key(&provenance));
    c.statements(&body[2..], f.id).unwrap();
    c.finish_loop_provenance(&header, *span).unwrap();
    assert!(c.same_loop_state(&header));
}
#[test]
fn untouched_exclusive_header_loan_remains_semantically_identical() {
    let p = typed("fn f(flag: bool, value: Percent) -> Percent { let mut first = value; let mut second = value; let outside = &mut first; while flag { let inside = &mut second; *inside = value; } return *outside; }");
    let f = p.functions()[0].as_ordinary().unwrap();
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..3], f.id).unwrap();
    let header = c.clone();
    c.statements(&f.body[3..4], f.id).unwrap();
    assert!(c.same_loop_state(&header));
    assert_eq!(c.loans.len(), 1);
    assert_eq!(c.loans.values().next().unwrap().kind, BorrowKind::Mutable);
}
#[test]
fn iteration_borrowing_uses_identity_independent_of_display_metadata() {
    fn rename(p: &mut Program) {
        for r in &mut p.ranges {
            r.name = "display".into();
        }
        for r in &mut p.records {
            r.name = "display".into();
        }
        for f in &mut p.fields {
            f.name = "display".into();
        }
        for v in &mut p.parameters {
            v.name = "display".into();
        }
        for v in &mut p.locals {
            v.name = "display".into();
        }
        for f in &mut p.functions {
            if let crate::hir::Function::Ordinary(f) = f {
                f.name = "display".into();
            }
        }
    }
    for body in [
        "fn f(flag: bool, value: Percent) -> Percent { let mut current = value; while flag { let view = &current; if flag { let alias = view; let before = *alias; } else { let access = &mut current; *access = value; } } return current; }",
        "fn f(flag: bool, value: Percent) -> Percent { while flag { let outer = &value; while flag { let inner = &value; let before = *inner; } let after = *outer; } return value; }",
    ] {
        let mut p = typed(body);
        check(&p).unwrap();
        let before = crate::mir::lower(&p);
        rename(&mut p);
        check(&p).unwrap();
        assert_eq!(before, crate::mir::lower(&p));
    }
    for body in [
        "fn f(flag: bool, access: &mut Percent, value: Percent) -> Percent { while flag { let moved = access; } return value; }",
        "fn f(flag: bool, value: Percent) -> Percent { let mut owned = value; while flag { let access = &mut owned; while flag { let moved = access; } } return value; }",
    ] {
        let mut p = typed(body);
        let before = check(&p).unwrap_err();
        rename(&mut p);
        let after = check(&p).unwrap_err();
        assert_eq!(before[0].span, after[0].span);
        assert_eq!(before[0].required, after[0].required);
        assert_eq!(before[0].known, after[0].known);
        assert!(after[0].message.contains("loop-carried mutable reference display"));
    }
}
fn assert_atomic(actual: &Checker<'_>, before: &Checker<'_>) {
    assert_eq!(actual.function, before.function);
    assert_eq!(actual.states, before.states);
    assert_eq!(actual.handles, before.handles);
    assert_eq!(actual.remaining, before.remaining);
    assert_eq!(actual.next_loan, before.next_loan);
    assert_eq!(actual.terminal_return, before.terminal_return);
    assert_eq!(actual.replacement_target, before.replacement_target);
    assert_eq!(actual.recurrent, before.recurrent);
    assert_eq!(actual.compensations, before.compensations);
    assert_eq!(actual.in_scope_places, before.in_scope_places);
    assert_eq!(actual.targets.len(), before.targets.len());
    for (actual, before) in actual.targets.iter().zip(&before.targets) {
        assert_eq!(actual.outside, before.outside);
        assert!(Rc::ptr_eq(&actual.header, &before.header));
        assert!(Rc::ptr_eq(&actual.exit, &before.exit));
    }
    let loans = |c: &Checker<'_>| {
        c.loans
            .iter()
            .map(|(id, l)| (*id, l.owner, l.origin, l.kind, l.span, l.held))
            .collect::<Vec<_>>()
    };
    assert_eq!(loans(actual), loans(before));
    let scope = |c: &Checker<'_>| {
        c.loop_scope.as_ref().map(|s| {
            (
                s.header_places.clone(),
                s.header_handles.clone(),
                s.header_loans.clone(),
                s.condition,
            )
        })
    };
    assert_eq!(scope(actual), scope(before));
}
fn pin_body<'a>(c: &mut Checker<'a>, body: &[ValueStatement]) -> Checker<'a> {
    let finite = c.remaining.clone();
    let frame = reference_uses(body)
        .iter()
        .filter_map(|p| c.handles.get(p).copied())
        .collect();
    c.recurrent.push(frame);
    assert_eq!(finite, c.remaining); // Obligations never encode or repair counts.
    c.expire();
    let header = c.clone();
    c.loop_scope = Some(LoopScope::new(&header, false));
    header
}
#[test]
fn recurrent_shared_identity_survives_reads_aliases_and_cleanup() {
    let p = typed("fn f(flag: bool) -> bool { let owned = false; let view = &owned; while flag { let first = *view; let alias = view; let second = *alias; let last = *view; } return owned; }");
    let f = p.functions()[0].as_ordinary().unwrap();
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..2], f.id).unwrap();
    let ValueStatement::While { body, span, .. } = &f.body[2] else {
        panic!()
    };
    let header = pin_body(&mut c, body);
    let id = *header.loans.keys().next().unwrap();
    for statement in body {
        c.statements(std::slice::from_ref(statement), f.id).unwrap();
        assert_eq!(c.loans.len(), 1);
        assert!(c.loans.contains_key(&id));
        assert_eq!(c.loans[&id].owner, header.loans[&id].owner);
    }
    assert!(c.handles.len() > header.handles.len());
    c.validate_loop_backedge(&header, *span).unwrap();
    assert!(c.same_loop_state(&header));
    assert_eq!(c.handles, header.handles); // Alias removed, original still live.
    assert!(c.loans.contains_key(&id)); // Checked before obligation discharge.
    c.recurrent.pop();
    c.expire();
    assert!(c.loans.is_empty());
}
#[test]
fn recurrent_mutable_reads_and_copy_writes_preserve_exact_provenance() {
    let p = typed("fn f(flag: bool) -> bool { let mut owned = false; let access = &mut owned; while flag { let first = *access; *access = *access; *access = true; let second = *access; } return owned; }");
    let f = p.functions()[0].as_ordinary().unwrap();
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..2], f.id).unwrap();
    let ValueStatement::While { body, span, .. } = &f.body[2] else {
        panic!()
    };
    let header = pin_body(&mut c, body);
    for statement in body {
        c.statements(std::slice::from_ref(statement), f.id).unwrap();
        assert_eq!(c.handles, header.handles);
        assert_eq!(c.states, header.states);
        assert_eq!(c.loans.len(), 1);
        c.assert_no_holds();
    }
    c.validate_loop_backedge(&header, *span).unwrap();
    assert!(c.same_loop_state(&header));
}
#[test]
fn skipped_branch_and_zero_finite_counts_cannot_expire_recurrent_loan() {
    let p = typed("fn f(flag: bool, choice: bool) -> bool { let owned = false; let view = &owned; while flag { if choice { let seen = *view; } } return owned; }");
    let f = p.functions()[0].as_ordinary().unwrap();
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..2], f.id).unwrap();
    let ValueStatement::While { body, span, .. } = &f.body[2] else {
        panic!()
    };
    let header = pin_body(&mut c, body);
    let ValueStatement::If {
        condition,
        then_body,
        else_body,
        ..
    } = &body[0]
    else {
        panic!()
    };
    c.expression(condition, Transfer::Return(f.id)).unwrap();
    let (mut yes, mut no, suffix) = c.split(&future_uses(then_body), &future_uses(else_body));
    no.remaining.clear();
    no.expire();
    assert_eq!(no.loans.len(), 1); // Skipped use cannot open a protection gap.
    yes.statements(then_body, f.id).unwrap();
    assert_eq!(yes.loans.len(), 1);
    c.join(yes, no, suffix, f.span).unwrap();
    assert_eq!(c.loans.len(), 1);
    c.validate_loop_backedge(&header, *span).unwrap();
}
#[test]
fn false_exit_uses_suffix_not_backedge_liveness() {
    for later in [false, true] {
        let source = if later {
            "fn f(flag: bool) -> bool { let owned = false; let view = &owned; while flag { let seen = *view; } return *view; }"
        } else {
            "fn f(flag: bool) -> bool { let owned = false; let view = &owned; while flag { let seen = *view; } return owned; }"
        };
        let p = typed(source);
        let f = p.functions()[0].as_ordinary().unwrap();
        let mut c = Checker::new(&p, f);
        c.statements(&f.body[..2], f.id).unwrap();
        let id = *c.loans.keys().next().unwrap();
        c.statements(&f.body[2..3], f.id).unwrap();
        assert!(c.recurrent.is_empty());
        assert_eq!(c.loans.contains_key(&id), later);
        c.statements(&f.body[3..], f.id).unwrap();
        assert!(c.loans.is_empty());
    }
}
#[test]
fn inner_exit_keeps_enclosing_obligation_even_without_finite_uses() {
    let p = typed("fn f(flag: bool) -> bool { let owned = false; let view = &owned; while flag { while flag { let seen = *view; } } return owned; }");
    let f = p.functions()[0].as_ordinary().unwrap();
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..2], f.id).unwrap();
    let ValueStatement::While { body, span, .. } = &f.body[2] else {
        panic!()
    };
    let header = pin_body(&mut c, body);
    c.statements(body, f.id).unwrap();
    assert_eq!(c.recurrent.len(), 1);
    assert_eq!(c.recurrent, header.recurrent);
    assert_eq!(c.loans.len(), 1);
    for place in header.handles.keys() {
        assert_eq!(c.remaining[place], 0);
    }
    c.validate_loop_backedge(&header, *span).unwrap();
    c.recurrent.pop();
    c.expire();
    assert!(c.loans.is_empty());
}
#[test]
fn outer_iteration_local_provenance_carries_inner_then_dies_before_outer_backedge() {
    let p = typed("fn f(flag: bool) -> bool { let owned = false; while flag { let view = &owned; while flag { let seen = *view; } let after = *view; } return owned; }");
    let f = p.functions()[0].as_ordinary().unwrap();
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..1], f.id).unwrap();
    let ValueStatement::While { body, span, .. } = &f.body[1] else {
        panic!()
    };
    let header = pin_body(&mut c, body);
    assert!(header.recurrent[0].is_empty());
    c.statements(&body[..1], f.id).unwrap();
    let id = *c.loans.keys().next().unwrap();
    let inner_header = c.clone();
    c.statements(&body[1..2], f.id).unwrap();
    assert!(c.same_loop_state(&inner_header));
    assert!(c.loans.contains_key(&id));
    c.statements(&body[2..], f.id).unwrap();
    assert!(c.loans.is_empty());
    c.validate_loop_backedge(&header, *span).unwrap();
    assert_eq!(c.next_loan, header.next_loan);
    assert!(c.handles.is_empty());
}
#[test]
fn expired_carried_provenance_cannot_be_resurrected_at_loop_entry() {
    let p = typed(
        "fn f(flag: bool, view: &bool) -> bool { while flag { let seen = *view; } return flag; }",
    );
    let f = p.functions()[0].as_ordinary().unwrap();
    let mut c = Checker::new(&p, f);
    c.loans.clear();
    let before = c.clone();
    let ValueStatement::While {
        condition,
        body,
        span,
    } = &f.body[0]
    else {
        panic!()
    };
    assert!(c
        .while_loop(condition, body, *span, f.id)
        .unwrap_err()
        .message
        .contains("no longer active"));
    assert_atomic(&c, &before);
    let place = Place::Parameter(f.parameters[1]);
    assert!(c.borrowed_access(place, *span, false).is_err());
    assert_atomic(&c, &before);
}
#[test]
fn backedge_validation_rejects_identity_owner_kind_and_obligation_drift() {
    let p = typed("fn f(flag: bool) -> bool { let owned = false; let view = &owned; while flag { let seen = *view; } return owned; }");
    let f = p.functions()[0].as_ordinary().unwrap();
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..2], f.id).unwrap();
    let ValueStatement::While { body, span, .. } = &f.body[2] else {
        panic!()
    };
    let header = pin_body(&mut c, body);
    c.statements(body, f.id).unwrap();
    let id = *header.loans.keys().next().unwrap();
    let mut missing = c.clone();
    missing.loans.remove(&id);
    assert!(missing.validate_loop_backedge(&header, *span).is_err());
    let mut changed_owner = c.clone();
    changed_owner.loans.get_mut(&id).unwrap().owner = None;
    assert!(changed_owner
        .validate_loop_backedge(&header, *span)
        .is_err());
    let mut changed_kind = c.clone();
    changed_kind.loans.get_mut(&id).unwrap().kind = BorrowKind::Mutable;
    assert!(changed_kind.validate_loop_backedge(&header, *span).is_err());
    let mut released = c.clone();
    released.recurrent.pop();
    released.expire();
    assert!(released.loans.is_empty());
    assert!(released.validate_loop_backedge(&header, *span).is_err());
    let mut refreshed = c.clone();
    let loan = refreshed.add_loan(header.loans[&id].owner, BorrowKind::Shared, *span);
    *refreshed.handles.values_mut().next().unwrap() = loan;
    let allocation = refreshed.next_loan;
    assert!(refreshed
        .validate_loop_backedge(&header, *span)
        .unwrap_err()
        .message
        .contains("survives while backedge"));
    assert_eq!(refreshed.next_loan, allocation); // Normalization cannot hide refresh.
}
#[test]
fn failed_carried_transfer_and_write_rhs_are_fully_atomic() {
    let p = typed("fn sink(access: &mut bool) -> bool { return false; } fn f(flag: bool) -> bool { let mut owned = false; let access = &mut owned; while flag { *access = sink(access); } return owned; }");
    let f = p.functions()[1].as_ordinary().unwrap();
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..2], f.id).unwrap();
    let ValueStatement::While { body, .. } = &f.body[2] else {
        panic!()
    };
    pin_body(&mut c, body);
    let before = c.clone();
    let reference = *c.handles.keys().next().unwrap();
    assert!(c
        .consume(reference, f.span, Transfer::Return(f.id))
        .unwrap_err()
        .message
        .contains("loop-carried mutable"));
    assert_atomic(&c, &before);
    assert!(c
        .statements(body, f.id)
        .unwrap_err()
        .message
        .contains("loop-carried mutable"));
    assert_atomic(&c, &before);
    c.assert_no_holds();
    let ValueStatement::DerefAssign { value, .. } = &body[0] else {
        panic!()
    };
    let id = c.handles[&reference];
    c.loans.get_mut(&id).unwrap().held = 1;
    let held_before = c.clone();
    assert!(c
        .expression(value, Transfer::WriteThrough(reference))
        .is_err());
    assert_atomic(&c, &held_before); // Failed RHS preserves its caller's existing hold.
}
#[test]
fn nested_call_failure_restores_earlier_argument_counts_and_holds() {
    let p = typed("fn sink(access: &mut bool) -> bool { return false; } fn both(view: &bool, value: bool) -> bool { return value; } fn f(flag: bool) -> bool { let first = false; let view = &first; let mut second = false; let access = &mut second; while flag { let done = both(view, sink(access)); } return false; }");
    let f = p.functions()[2].as_ordinary().unwrap();
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..4], f.id).unwrap();
    let ValueStatement::While { body, .. } = &f.body[4] else {
        panic!()
    };
    pin_body(&mut c, body);
    let before = c.clone();
    let ValueStatement::Let { initializer, .. } = &body[0] else {
        panic!()
    };
    assert!(c.expression(initializer, Transfer::Return(f.id)).is_err());
    assert_atomic(&c, &before);
    c.assert_no_holds();
}
#[test]
fn failed_recurrent_owner_assignment_restores_rhs_liveness() {
    let p = typed("fn f(flag: bool) -> bool { let mut owned = false; let view = &owned; while flag { owned = *view; } return owned; }");
    let f = p.functions()[0].as_ordinary().unwrap();
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..2], f.id).unwrap();
    let ValueStatement::While { body, .. } = &f.body[2] else {
        panic!()
    };
    pin_body(&mut c, body);
    let before = c.clone();
    assert!(c
        .statements(body, f.id)
        .unwrap_err()
        .message
        .contains("cannot assign"));
    assert_atomic(&c, &before);
}
#[test]
fn recurrent_conflicting_borrow_rejects_without_allocator_or_hold_changes() {
    let p = typed("fn f(flag: bool) -> bool { let mut owned = false; let access = &mut owned; while flag { let other = &owned; *access = true; } return owned; }");
    let f = p.functions()[0].as_ordinary().unwrap();
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..2], f.id).unwrap();
    let ValueStatement::While { body, .. } = &f.body[2] else {
        panic!()
    };
    pin_body(&mut c, body);
    let before = c.clone();
    let owner = c.loans.values().next().unwrap().owner.unwrap();
    assert!(c
        .borrow(owner, BorrowKind::Shared, f.span)
        .unwrap_err()
        .message
        .contains("exclusive borrow"));
    assert_atomic(&c, &before);
    assert!(c.statements(&body[..1], f.id).is_err());
    assert_atomic(&c, &before);
}
#[test]
fn post_loop_new_loan_cannot_alias_carried_or_transient_provenance() {
    let p = typed("fn f(flag: bool) -> bool { let mut owned = false; let view = &owned; while flag { let seen = *view; let temporary = &owned; let second = *temporary; } let access = &mut owned; *access = true; return owned; }");
    let f = p.functions()[0].as_ordinary().unwrap();
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..2], f.id).unwrap();
    let carried = *c.loans.keys().next().unwrap();
    let allocator = c.next_loan;
    c.statements(&f.body[2..3], f.id).unwrap();
    assert!(c.loans.is_empty());
    assert_eq!(c.next_loan, allocator);
    c.statements(&f.body[3..4], f.id).unwrap();
    let fresh = *c.loans.keys().next().unwrap();
    assert_ne!(carried, fresh);
    assert_eq!(fresh, LoanId(allocator));
    assert_eq!(c.loans[&fresh].kind, BorrowKind::Mutable);
    c.statements(&f.body[4..], f.id).unwrap();
    assert!(c.loans.is_empty());
}
#[test]
fn recurrent_semantics_and_mir_ignore_all_diagnostic_display_names() {
    fn rename(p: &mut Program) {
        for r in &mut p.ranges {
            r.name = "display".into();
        }
        for r in &mut p.records {
            r.name = "display".into();
        }
        for field in &mut p.fields {
            field.name = "display".into();
        }
        for parameter in &mut p.parameters {
            parameter.name = "display".into();
        }
        for local in &mut p.locals {
            local.name = "display".into();
        }
        for f in &mut p.functions {
            if let crate::hir::Function::Ordinary(f) = f {
                f.name = "display".into();
            }
        }
    }
    let mut p = typed("fn f(flag: bool, value: Percent) -> Percent { let view = &value; while flag { let alias = view; while flag { let seen = *alias; } } return value; }");
    check(&p).unwrap();
    let before = crate::mir::lower(&p);
    rename(&mut p);
    check(&p).unwrap();
    assert_eq!(before, crate::mir::lower(&p));
    let mut p = typed("fn f(flag: bool) -> bool { let mut owned = false; let view = &owned; while flag { let seen = *view; owned = true; } return owned; }");
    let before = check(&p).unwrap_err();
    rename(&mut p);
    let after = check(&p).unwrap_err();
    assert_eq!(before[0].span, after[0].span);
    assert_eq!(before[0].required, after[0].required);
    assert_eq!(before[0].known, after[0].known);
    assert!(after[0].message.contains("display"));
}

fn install_continue_target<'a>(
    c: &mut Checker<'a>,
    body: &[ValueStatement],
    outside: FutureUses,
) -> Checker<'a> {
    let header = pin_body(c, body);
    let exit = Rc::new(header.false_exit(&outside, header.loop_scope.clone()));
    c.targets.push(LoopTarget {
        header: Rc::new(header.clone()),
        exit,
        outside,
    });
    header
}
#[test]
fn continue_preserves_recurrent_only_shared_and_mutable_provenance() {
    for source in [
        "fn f(flag: bool) -> bool { let owned = false; let view = &owned; while flag { let seen = *view; continue; } return owned; }",
        "fn f(flag: bool) -> bool { let mut owned = false; let access = &mut owned; while flag { *access = true; continue; } return owned; }",
    ] {
        let p = typed(source); let f = p.functions()[0].as_ordinary().unwrap();
        let mut c = Checker::new(&p, f); c.statements(&f.body[..2], f.id).unwrap();
        let ValueStatement::While { body, span, .. } = &f.body[2] else { panic!() };
        let header = install_continue_target(&mut c, body, FutureUses::new());
        let id = *c.loans.keys().next().unwrap();
        c.remaining.clear(); c.expire();
        assert!(c.loans.contains_key(&id)); assert_eq!(c.loans[&id].held, 0);
        assert_eq!(c.continue_edge(*span).unwrap(), Flow::Continue);
        assert!(c.same_loop_state(&header));
        assert_eq!(c.loans[&id].owner, header.loans[&id].owner);
        assert_eq!(c.loans[&id].kind, header.loans[&id].kind);
        assert_eq!(c.recurrent, header.recurrent); // Continue never discharges a frame.
        assert_eq!(c.targets.len(), 1);
    }
}
#[test]
fn continue_validation_cleanup_failure_restores_every_state_field() {
    let p = typed("fn f(flag: bool) -> bool { let owned = false; let view = &owned; while flag { let alias = view; let seen = *alias; continue; } return owned; }");
    let f = p.functions()[0].as_ordinary().unwrap();
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..2], f.id).unwrap();
    let ValueStatement::While { body, span, .. } = &f.body[2] else {
        panic!()
    };
    let header = install_continue_target(&mut c, body, FutureUses::new());
    c.statements_with(&body[..2], f.id, &FutureUses::new())
        .unwrap();
    let carried = *header.loans.keys().next().unwrap();
    for fault in 0..5 {
        let mut broken = c.clone();
        match fault {
            0 => broken.loans.get_mut(&carried).unwrap().owner = None,
            1 => broken.loans.get_mut(&carried).unwrap().kind = BorrowKind::Mutable,
            2 => {
                broken.loans.remove(&carried);
            }
            3 => {
                broken.recurrent.clear();
            }
            _ => {
                *broken.handles.values_mut().next().unwrap() = LoanId(999);
            }
        }
        let before = broken.clone();
        let e = broken.continue_edge(*span).unwrap_err();
        assert!(e.message.contains("continue backedge rejected"));
        assert_atomic(&broken, &before); // Alias cleanup must also roll back.
        assert!(broken.handles.len() > header.handles.len());
    }
}
#[test]
fn continue_allocator_cannot_hide_surviving_fresh_loan_or_handle() {
    let p = typed("fn f(flag: bool) -> bool { let owned = false; let view = &owned; while flag { let seen = *view; continue; } return owned; }");
    let f = p.functions()[0].as_ordinary().unwrap();
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..2], f.id).unwrap();
    let ValueStatement::While { body, span, .. } = &f.body[2] else {
        panic!()
    };
    let header = install_continue_target(&mut c, body, FutureUses::new());
    for surviving_handle in [false, true] {
        let mut broken = c.clone();
        let fresh = broken.add_loan(None, BorrowKind::Shared, *span);
        if surviving_handle {
            let place = *header.handles.keys().next().unwrap();
            broken.handles.insert(place, fresh);
            broken.remaining.insert(place, 1);
        } else {
            broken.loans.get_mut(&fresh).unwrap().held = 1;
        }
        let before = broken.clone();
        assert!(broken
            .continue_edge(*span)
            .unwrap_err()
            .message
            .contains("iteration-created reference state"));
        assert_atomic(&broken, &before);
        assert!(broken.next_loan > header.next_loan);
        assert!(broken.loans.contains_key(&fresh));
    }
}
#[test]
fn continue_rejects_injected_carried_availability_change_atomically() {
    let p =
        typed("fn f(flag: bool, ticket: Ticket) -> bool { while flag { continue; } return flag; }");
    let f = p.functions()[0].as_ordinary().unwrap();
    let mut c = Checker::new(&p, f);
    let ValueStatement::While { body, span, .. } = &f.body[0] else {
        panic!()
    };
    install_continue_target(&mut c, body, FutureUses::new());
    c.states.insert(
        Place::Parameter(f.parameters[1]),
        State::Moved {
            span: *span,
            transfer: Transfer::Return(f.id),
        },
    );
    let before = c.clone();
    assert!(c
        .continue_edge(*span)
        .unwrap_err()
        .message
        .contains("does not preserve"));
    assert_atomic(&c, &before);
}
#[test]
fn continue_cleans_transient_local_provenance_before_allocator_reset() {
    let p = typed("fn f(flag: bool) -> bool { let mut owned = false; while flag { let access = &mut owned; *access = true; continue; } return owned; }");
    let f = p.functions()[0].as_ordinary().unwrap();
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..1], f.id).unwrap();
    let ValueStatement::While { body, .. } = &f.body[1] else {
        panic!()
    };
    let header = install_continue_target(&mut c, body, FutureUses::new());
    assert_eq!(
        c.statements_with(body, f.id, &FutureUses::new()).unwrap(),
        Flow::Continue
    );
    assert!(c.same_loop_state(&header));
    assert!(c.handles.is_empty());
    assert!(c.loans.is_empty());
    assert_eq!(c.next_loan, header.next_loan);
}
#[test]
fn continue_edge_future_is_known_before_conflicting_owner_operation() {
    let p = typed("fn f(flag: bool) -> bool { let mut owned = false; while flag { let view = &owned; if flag { owned = true; continue; } let seen = *view; } return owned; }");
    let f = p.functions()[0].as_ordinary().unwrap();
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..1], f.id).unwrap();
    let ValueStatement::While { body, .. } = &f.body[1] else {
        panic!()
    };
    install_continue_target(&mut c, body, FutureUses::new());
    let ValueStatement::If { then_body, .. } = &body[1] else {
        panic!()
    };
    let after = future_uses(&body[2..]);
    let before = block_future(then_body, &after, &FutureUses::new());
    let ValueStatement::Let { local, .. } = &body[0] else {
        panic!()
    };
    assert_eq!(before.get(&Place::Local(*local)).copied().unwrap_or(0), 0);
    assert!(after[&Place::Local(*local)] > 0);
    assert_eq!(
        c.statements_with(body, f.id, &FutureUses::new()).unwrap(),
        Flow::Fallthrough
    );
    assert!(c.loans.is_empty());
}
#[test]
fn all_continue_false_exit_is_independent_and_retains_post_loop_suffix_only() {
    for post_use in [false, true] {
        let suffix = if post_use {
            "return *view;"
        } else {
            "return owned;"
        };
        let p = typed(&format!("fn f(flag: bool) -> bool {{ let owned = false; let view = &owned; while flag {{ if flag {{ let seen = *view; continue; }} else {{ continue; }} }} {suffix} }}"));
        let f = p.functions()[0].as_ordinary().unwrap();
        let mut c = Checker::new(&p, f);
        c.statements(&f.body[..2], f.id).unwrap();
        let id = *c.loans.keys().next().unwrap();
        c.statements(&f.body[2..3], f.id).unwrap();
        assert!(c.targets.is_empty());
        assert!(c.recurrent.is_empty());
        assert!(c.loop_scope.is_none());
        assert_eq!(c.loans.contains_key(&id), post_use);
        c.statements(&f.body[3..], f.id).unwrap();
        assert!(c.loans.is_empty());
    }
}
#[test]
fn nested_all_continue_false_exit_preserves_outer_frame_and_target() {
    let p = typed("fn f(flag: bool) -> bool { let owned = false; let view = &owned; while flag { while flag { if flag { let seen = *view; continue; } else { continue; } } continue; } return owned; }");
    let f = p.functions()[0].as_ordinary().unwrap();
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..2], f.id).unwrap();
    let ValueStatement::While { body, span, .. } = &f.body[2] else {
        panic!()
    };
    let outer = install_continue_target(&mut c, body, FutureUses::new());
    c.statements_with(&body[..1], f.id, &FutureUses::new())
        .unwrap();
    assert_eq!(c.recurrent, outer.recurrent);
    assert_eq!(c.targets.len(), 1);
    assert!(c.same_loop_state(&outer));
    c.remaining.clear();
    c.expire();
    assert_eq!(c.loans.len(), 1);
    assert_eq!(c.continue_edge(*span).unwrap(), Flow::Continue);
    assert!(c.same_loop_state(&outer));
}
#[test]
fn failed_nested_continue_operation_restores_parent_target_and_summary() {
    let p = typed("fn f(flag: bool) -> bool { let mut owned = false; let view = &owned; while flag { while flag { owned = true; let seen = *view; continue; } continue; } return owned; }");
    let f = p.functions()[0].as_ordinary().unwrap();
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..2], f.id).unwrap();
    let ValueStatement::While { body, .. } = &f.body[2] else {
        panic!()
    };
    install_continue_target(&mut c, body, FutureUses::new());
    let before = c.clone();
    assert!(c
        .statements_with(body, f.id, &FutureUses::new())
        .unwrap_err()
        .message
        .contains("cannot assign"));
    assert_atomic(&c, &before);
}
#[test]
fn continue_metadata_renaming_preserves_identity_cfg_and_ownership() {
    let mut p = typed("fn f(flag: bool) -> bool { let mut owned = false; let view = &owned; while flag { if flag { let alias = view; let seen = *alias; continue; } else { continue; } } return owned; }");
    check(&p).unwrap();
    let before = crate::mir::lower(&p);
    for local in &mut p.locals {
        local.name = "renamed".into();
    }
    for parameter in &mut p.parameters {
        parameter.name = "renamed".into();
    }
    check(&p).unwrap();
    assert_eq!(before, crate::mir::lower(&p));
}

#[test]
fn outer_local_inner_continue_retains_original_id_then_outer_cleanup_reclaims_it() {
    let p = typed("fn f(flag: bool) -> bool { let owned = false; while flag { let view = &owned; while flag { let seen = *view; continue; } continue; } return owned; }");
    let f = p.functions()[0].as_ordinary().unwrap();
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..1], f.id).unwrap();
    let ValueStatement::While { body, span, .. } = &f.body[1] else {
        panic!()
    };
    let outer = install_continue_target(&mut c, body, FutureUses::new());
    let uses = future_uses(&body[1..]);
    c.statements_with(&body[..1], f.id, &uses).unwrap();
    let id = *c.loans.keys().next().unwrap();
    let ValueStatement::While {
        body: inner_body,
        span: inner_span,
        ..
    } = &body[1]
    else {
        panic!()
    };
    let inner = install_continue_target(&mut c, inner_body, FutureUses::new());
    c.remaining.clear();
    c.expire();
    assert_eq!(c.recurrent.len(), 2);
    assert_eq!(c.continue_edge(*inner_span).unwrap(), Flow::Continue);
    assert!(c.same_loop_state(&inner));
    assert!(c.loans.contains_key(&id));
    assert_eq!(c.targets.len(), 2);
    assert_eq!(c.recurrent.len(), 2);
    // Emulate the checked inner false edge: only its frame/context ends.
    c.recurrent.pop();
    c.targets.pop();
    c.loop_scope = Some(LoopScope::new(&outer, false));
    c.expire();
    assert!(c.loans.is_empty());
    assert_eq!(c.continue_edge(*span).unwrap(), Flow::Continue);
    assert!(c.same_loop_state(&outer));
    assert_eq!(c.next_loan, outer.next_loan);
    assert!(c.handles.is_empty());
}

include!("part2.rs");
include!("part3.rs");
