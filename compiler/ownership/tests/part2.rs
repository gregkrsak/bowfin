// Ownership unit test suite (part 2 of 3), included directly into
// crate::ownership::tests so all historical Cargo test identities remain exact.

// Inspect the actual normalized edge before while_loop consumes it. Public
// acceptance alone could otherwise conceal an unvalidated break candidate.
#[test]
fn break_recurrent_only_candidate_reduces_to_independent_false_exit() {
    for handle in ["let view = &owned;", "let view = &mut owned;"] {
        let p = typed(&format!("fn f(flag: bool) -> bool {{ let mut owned = false; {handle} while flag {{ let seen = *view; break; }} return owned; }}"));
        let f = p.functions()[0].as_ordinary().unwrap();
        let mut c = Checker::new(&p, f);
        c.statements(&f.body[..2], f.id).unwrap();
        let ValueStatement::While { body, span, .. } = &f.body[2] else {
            panic!()
        };
        let header = install_continue_target(&mut c, body, FutureUses::new());
        let target = c.targets.last().unwrap().clone();
        let canonical = (*target.exit).clone();
        let id = *c.loans.keys().next().unwrap();
        c.remaining.clear();
        c.expire();
        assert!(c.recurrent[0].contains(&id));
        assert!(c.loans.contains_key(&id));
        assert_eq!(c.break_edge(*span).unwrap(), Flow::Break);
        assert!(c.same_loop_state(&canonical));
        assert!(!c.same_loop_state(&header)); // Legitimate exit reduction, not a backedge.
        assert!(c.recurrent.is_empty());
        assert!(c.targets.is_empty());
        assert!(c.loop_scope.is_none());
        assert!(c.loans.is_empty());
        assert_eq!(c.handles, header.handles); // Dead spelling does not recreate a loan.
        assert_eq!(c.next_loan, header.next_loan);
        assert_atomic(&target.exit, &canonical); // Candidate never defines/replaces it.
    }
}
#[test]
fn break_installs_outside_before_expiry_and_preserves_original_provenance() {
    for mutable in [false, true] {
        for recurrent in [false, true] {
            let binding = if mutable {
                "let view = &mut owned;"
            } else {
                "let view = &owned;"
            };
            let use_in_body = if recurrent { "let seen = *view;" } else { "" };
            let use_after = if mutable {
                "*view = true;"
            } else {
                "let later = *view;"
            };
            let p = typed(&format!("fn f(flag: bool) -> bool {{ let mut owned = false; {binding} while flag {{ {use_in_body} break; }} {use_after} return owned; }}"));
            let f = p.functions()[0].as_ordinary().unwrap();
            let mut c = Checker::new(&p, f);
            c.statements(&f.body[..2], f.id).unwrap();
            let ValueStatement::While { body, span, .. } = &f.body[2] else {
                panic!()
            };
            let outside = future_uses(&f.body[3..]);
            let header = install_continue_target(&mut c, body, outside.clone());
            let target = c.targets.last().unwrap().clone();
            let id = *header.loans.keys().next().unwrap();
            // Simulate exhausted edge bookkeeping without expiring evidence.
            c.remaining.clear();
            assert_eq!(c.break_edge(*span).unwrap(), Flow::Break);
            assert_eq!(c.remaining, outside);
            assert!(c.same_loop_state(&target.exit));
            assert_eq!(c.handles, header.handles);
            assert_eq!(c.next_loan, header.next_loan);
            assert_eq!(c.loans[&id].owner, header.loans[&id].owner);
            assert_eq!(c.loans[&id].kind, header.loans[&id].kind);
            assert_eq!(c.loans[&id].held, 0);
            assert!(c.recurrent.is_empty());
            c.statements(&f.body[3..], f.id).unwrap();
            assert!(c.loans.is_empty());
        }
    }
}
#[test]
fn break_gate_rejects_frame_drift_before_legitimate_pop_hides_it() {
    let p = typed("fn f(flag: bool) -> bool { let owned = false; let view = &owned; while flag { let seen = *view; break; } return owned; }");
    let f = p.functions()[0].as_ordinary().unwrap();
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..2], f.id).unwrap();
    let ValueStatement::While { body, span, .. } = &f.body[2] else {
        panic!()
    };
    install_continue_target(&mut c, body, FutureUses::new());
    for frame in [BTreeSet::new(), BTreeSet::from([LoanId(999)])] {
        let mut broken = c.clone();
        *broken.recurrent.last_mut().unwrap() = frame;
        let before = broken.clone();
        let target = broken.targets.last().unwrap().clone();
        let mut erased = broken.clone();
        erased.project_break_exit(&target, *span).unwrap();
        assert!(erased.same_loop_state(&target.exit)); // Cleanup would erase the defect.
        assert!(broken
            .break_edge(*span)
            .unwrap_err()
            .message
            .contains("recurrent-obligation integrity"));
        assert_atomic(&broken, &before); // Restore injected state, not the header.
    }
}
#[test]
fn break_gate_rejects_carried_corruption_before_recurrent_only_expiry() {
    let p = typed("fn f(flag: bool) -> bool { let owned = false; let view = &owned; while flag { let seen = *view; break; } return owned; }");
    let f = p.functions()[0].as_ordinary().unwrap();
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..2], f.id).unwrap();
    let ValueStatement::While { body, span, .. } = &f.body[2] else {
        panic!()
    };
    let header = install_continue_target(&mut c, body, FutureUses::new());
    let id = *header.loans.keys().next().unwrap();
    for fault in 0..3 {
        let mut broken = c.clone();
        match fault {
            0 => broken.loans.get_mut(&id).unwrap().owner = None,
            1 => broken.loans.get_mut(&id).unwrap().kind = BorrowKind::Mutable,
            _ => {
                broken.loans.remove(&id);
            }
        }
        let before = broken.clone();
        let target = broken.targets.last().unwrap().clone();
        let mut erased = broken.clone();
        erased.project_break_exit(&target, *span).unwrap();
        assert!(erased.same_loop_state(&target.exit)); // All evidence legitimately expires.
        assert!(broken
            .break_edge(*span)
            .unwrap_err()
            .message
            .contains("carried-loan integrity"));
        assert_atomic(&broken, &before);
    }
}
#[test]
fn break_gate_never_clears_unbalanced_carried_or_fresh_holds() {
    let p = typed("fn f(flag: bool) -> bool { let owned = false; let view = &owned; while flag { let seen = *view; break; } return owned; }");
    let f = p.functions()[0].as_ordinary().unwrap();
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..2], f.id).unwrap();
    let ValueStatement::While { body, span, .. } = &f.body[2] else {
        panic!()
    };
    install_continue_target(&mut c, body, FutureUses::new());
    for fresh in [false, true] {
        let mut broken = c.clone();
        let id = if fresh {
            broken.add_loan(None, BorrowKind::Shared, *span)
        } else {
            *broken.loans.keys().next().unwrap()
        };
        broken.loans.get_mut(&id).unwrap().held = 1;
        let before = broken.clone();
        assert!(broken
            .break_edge(*span)
            .unwrap_err()
            .message
            .contains("unbalanced operation holds"));
        assert_atomic(&broken, &before);
        assert_eq!(broken.loans[&id].held, 1);
    }
}
#[test]
fn break_gate_rejects_fresh_or_missing_carried_handle_without_allocator_reset() {
    let p = typed("fn f(flag: bool) -> bool { let owned = false; let view = &owned; while flag { let seen = *view; break; } return owned; }");
    let f = p.functions()[0].as_ordinary().unwrap();
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..2], f.id).unwrap();
    let ValueStatement::While { body, span, .. } = &f.body[2] else {
        panic!()
    };
    let header = install_continue_target(&mut c, body, FutureUses::new());
    let place = *header.handles.keys().next().unwrap();
    for fault in 0..3 {
        let mut broken = c.clone();
        match fault {
            0 => {
                broken.handles.remove(&place);
            }
            1 => {
                broken.handles.insert(place, LoanId(999));
            }
            _ => {
                let id = broken.add_loan(None, BorrowKind::Shared, *span);
                broken.handles.insert(place, id);
            }
        }
        let before = broken.clone();
        assert!(broken
            .break_edge(*span)
            .unwrap_err()
            .message
            .contains("carried reference provenance"));
        assert_atomic(&broken, &before);
    }
}
#[test]
fn break_rejects_availability_drift_after_cleanup_and_rolls_back_every_field() {
    let p = typed("fn f(flag: bool, ticket: Ticket) -> bool { let owned = false; let view = &owned; while flag { let alias = view; let seen = *alias; break; } return owned; }");
    let f = p.functions()[0].as_ordinary().unwrap();
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..2], f.id).unwrap();
    let ValueStatement::While { body, span, .. } = &f.body[2] else {
        panic!()
    };
    let header = install_continue_target(&mut c, body, FutureUses::new());
    c.statements_with(&body[..2], f.id, &FutureUses::new())
        .unwrap();
    let ticket = Place::Parameter(f.parameters[1]);
    c.states.insert(
        ticket,
        State::Moved {
            span: *span,
            transfer: Transfer::Return(f.id),
        },
    );
    let before = c.clone();
    let target = c.targets.last().unwrap().clone();
    c.break_integrity(&target, *span).unwrap(); // No raw whole-state header comparison.
    let mut projected = c.clone();
    projected.project_break_exit(&target, *span).unwrap();
    assert_eq!(projected.states[&ticket], before.states[&ticket]); // Never repair availability.
    assert_eq!(projected.handles, header.handles);
    assert!(projected.loans.is_empty());
    assert!(projected.recurrent.is_empty());
    assert!(projected.targets.is_empty());
    assert!(!projected.same_loop_state(&target.exit));
    assert!(c
        .break_edge(*span)
        .unwrap_err()
        .message
        .contains("canonical loop-exit"));
    assert_atomic(&c, &before); // Alias and frame cleanup is transactional too.
}
#[test]
fn break_allocator_proof_precedes_reset_and_failure_is_atomic() {
    let p = typed("fn f(flag: bool) -> bool { let owned = false; let view = &owned; while flag { let seen = *view; break; } return owned; }");
    let f = p.functions()[0].as_ordinary().unwrap();
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..2], f.id).unwrap();
    let ValueStatement::While { body, span, .. } = &f.body[2] else {
        panic!()
    };
    let header = install_continue_target(&mut c, body, FutureUses::new());
    let mut broken = c.clone();
    broken.next_loan = 0;
    let before = broken.clone();
    assert!(broken
        .break_edge(*span)
        .unwrap_err()
        .message
        .contains("allocation state"));
    assert_atomic(&broken, &before); // Failed after frame pop and expiry, yet exact rollback.
    for handle in [false, true] {
        let mut broken = header.clone();
        let id = broken.add_loan(None, BorrowKind::Shared, *span);
        if handle {
            broken.loans.remove(&id);
            broken
                .handles
                .insert(*header.handles.keys().next().unwrap(), id);
        }
        let before = broken.clone();
        assert!(broken
            .normalize_loop_allocator(&header, *span, "break exit")
            .unwrap_err()
            .message
            .contains("survives break exit"));
        assert_atomic(&broken, &before);
    }
    let mut sibling = c.clone();
    assert_eq!(sibling.break_edge(*span).unwrap(), Flow::Break);
    assert_eq!(c.next_loan, header.next_loan);
    assert_eq!(c.targets.len(), 1);
}
#[test]
fn break_cleans_real_fresh_local_provenance_before_allocator_reuse() {
    let p = typed("fn f(flag: bool) -> bool { let mut owned = false; while flag { let access = &mut owned; let second = access; *second = true; break; } return owned; }");
    let f = p.functions()[0].as_ordinary().unwrap();
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..1], f.id).unwrap();
    let ValueStatement::While { body, span, .. } = &f.body[1] else {
        panic!()
    };
    let header = install_continue_target(&mut c, body, FutureUses::new());
    let target = c.targets.last().unwrap().clone();
    c.statements_with(&body[..3], f.id, &FutureUses::new())
        .unwrap();
    assert!(c.next_loan > header.next_loan);
    assert!(!c.handles.is_empty());
    assert_eq!(c.break_edge(*span).unwrap(), Flow::Break);
    assert!(c.same_loop_state(&target.exit));
    assert!(c.handles.is_empty());
    assert!(c.loans.is_empty());
    assert_eq!(c.next_loan, header.next_loan);
    assert!(c.states.is_empty()); // Branch-local Move handles were scoped, not repaired.
}
#[test]
fn inner_break_pops_exactly_one_frame_even_when_empty_and_preserves_outer_context() {
    for inner_use in ["", "let inside = *view;"] {
        let p = typed(&format!("fn f(flag: bool) -> bool {{ let owned = false; let view = &owned; while flag {{ while flag {{ {inner_use} break; }} let seen = *view; continue; }} return owned; }}"));
        let f = p.functions()[0].as_ordinary().unwrap();
        let mut c = Checker::new(&p, f);
        c.statements(&f.body[..2], f.id).unwrap();
        let ValueStatement::While { body, span, .. } = &f.body[2] else {
            panic!()
        };
        let outer = install_continue_target(&mut c, body, FutureUses::new());
        let outer_target = c.targets.last().unwrap().clone();
        let ValueStatement::While {
            body: inner_body,
            span: inner_span,
            ..
        } = &body[0]
        else {
            panic!()
        };
        let inner = install_continue_target(&mut c, inner_body, future_uses(&body[1..]));
        let inner_target = c.targets.last().unwrap().clone();
        let id = *c.loans.keys().next().unwrap();
        c.remaining.clear();
        c.expire();
        assert_eq!(c.recurrent.len(), 2);
        assert_eq!(c.recurrent[0], BTreeSet::from([id]));
        assert_eq!(c.break_edge(*inner_span).unwrap(), Flow::Break);
        assert!(c.same_loop_state(&inner_target.exit));
        assert_eq!(c.recurrent, outer.recurrent);
        assert_eq!(c.loans[&id].owner, inner.loans[&id].owner);
        assert_eq!(c.loans[&id].kind, inner.loans[&id].kind);
        assert_eq!(c.targets.len(), 1);
        assert!(Rc::ptr_eq(&c.targets[0].header, &outer_target.header));
        assert!(Rc::ptr_eq(&c.targets[0].exit, &outer_target.exit));
        assert_eq!(c.loop_scope, Some(LoopScope::new(&outer, false)));
        assert_eq!(c.continue_edge(*span).unwrap(), Flow::Continue);
        assert!(c.same_loop_state(&outer));
    }
}
#[test]
fn inner_only_recurrence_can_end_without_popping_empty_outer_frame() {
    let p = typed("fn f(flag: bool) -> bool { let mut owned = false; while flag { let view = &owned; while flag { let seen = *view; break; } owned = true; break; } return owned; }");
    let f = p.functions()[0].as_ordinary().unwrap();
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..1], f.id).unwrap();
    let ValueStatement::While { body, span, .. } = &f.body[1] else {
        panic!()
    };
    let outer = install_continue_target(&mut c, body, FutureUses::new());
    c.statements_with(&body[..1], f.id, &future_uses(&body[1..]))
        .unwrap();
    let ValueStatement::While {
        body: inner_body,
        span: inner_span,
        ..
    } = &body[1]
    else {
        panic!()
    };
    install_continue_target(&mut c, inner_body, future_uses(&body[2..]));
    let id = *c.loans.keys().next().unwrap();
    assert!(c.recurrent[1].contains(&id));
    assert_eq!(c.break_edge(*inner_span).unwrap(), Flow::Break);
    assert_eq!(c.recurrent, vec![BTreeSet::new()]);
    assert!(c.loans.is_empty());
    assert_eq!(c.targets.len(), 1);
    assert!(c.handles.values().any(|saved| *saved == id));
    c.statements_with(&body[2..3], f.id, &FutureUses::new())
        .unwrap();
    assert_eq!(c.break_edge(*span).unwrap(), Flow::Break);
    assert_eq!(c.next_loan, outer.next_loan);
    assert!(c.handles.is_empty());
    assert!(c.recurrent.is_empty());
    assert!(c.targets.is_empty());
}
#[test]
fn nested_break_failure_preserves_injected_frames_scope_targets_and_sibling() {
    let p = typed("fn f(flag: bool, ticket: Ticket) -> bool { let owned = false; let view = &owned; while flag { while flag { break; } let seen = *view; break; } return owned; }");
    let f = p.functions()[0].as_ordinary().unwrap();
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..2], f.id).unwrap();
    let ValueStatement::While { body, span, .. } = &f.body[2] else {
        panic!()
    };
    install_continue_target(&mut c, body, FutureUses::new());
    let ValueStatement::While {
        body: inner_body,
        span: inner_span,
        ..
    } = &body[0]
    else {
        panic!()
    };
    install_continue_target(&mut c, inner_body, future_uses(&body[1..]));
    for fault in 0..6 {
        let mut broken = c.clone();
        match fault {
            0 => broken.recurrent.swap(0, 1),
            1 => broken.recurrent[0].clear(),
            2 => broken.loop_scope.as_mut().unwrap().condition = true,
            3 => {
                broken.targets[0].outside.clear();
            }
            4 => {
                broken.states.insert(
                    Place::Parameter(f.parameters[1]),
                    State::Moved {
                        span: *inner_span,
                        transfer: Transfer::Return(f.id),
                    },
                );
            }
            _ => broken.next_loan = 0,
        }
        // Ensure the last fault is observable even if the original outer map was empty.
        if fault == 3 {
            broken.targets[0]
                .outside
                .insert(Place::Parameter(f.parameters[0]), 99);
        }
        let before = broken.clone();
        assert!(broken.break_edge(*inner_span).is_err());
        assert_atomic(&broken, &before);
        let mut sibling = c.clone();
        assert_eq!(sibling.break_edge(*inner_span).unwrap(), Flow::Break);
        assert_eq!(sibling.targets.len(), 1);
        assert_eq!(sibling.break_edge(*span).unwrap(), Flow::Break);
        assert!(sibling.targets.is_empty());
        assert!(sibling.recurrent.is_empty());
    }
}
#[test]
fn break_rejects_recreated_dead_carried_loan_before_exit_erases_it() {
    let p = typed("fn f(flag: bool) -> bool { let owned = false; let view = &owned; while flag { break; } return owned; }");
    let f = p.functions()[0].as_ordinary().unwrap();
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..2], f.id).unwrap();
    let ValueStatement::While { body, span, .. } = &f.body[2] else {
        panic!()
    };
    let header = install_continue_target(&mut c, body, FutureUses::new());
    assert!(header.loans.is_empty());
    let id = *header.handles.values().next().unwrap();
    c.loans.insert(
        id,
        Loan {
            owner: None,
            origin: LoanOrigin::Unbound,
            kind: BorrowKind::Shared,
            span: *span,
            held: 0,
        },
    );
    let before = c.clone();
    assert!(c
        .break_edge(*span)
        .unwrap_err()
        .message
        .contains("resurrected"));
    assert_atomic(&c, &before);
}
#[test]
fn all_terminal_mixed_edges_have_no_survivor_or_fabricated_suffix_join() {
    for arms in [
        "if flag { break; } else { continue; }",
        "if flag { continue; } else { break; }",
    ] {
        let p = typed(&format!(
            "fn f(flag: bool) -> bool {{ while flag {{ {arms} }} return true; }}"
        ));
        let f = p.functions()[0].as_ordinary().unwrap();
        let mut c = Checker::new(&p, f);
        let ValueStatement::While { body, .. } = &f.body[0] else {
            panic!()
        };
        install_continue_target(&mut c, body, FutureUses::new());
        assert_eq!(
            c.statements_with(body, f.id, &FutureUses::new()).unwrap(),
            Flow::NoFallthrough
        );
        // The enclosing state is not replaced by either terminal arm.
        assert_eq!(c.recurrent.len(), 1);
        assert_eq!(c.targets.len(), 1);
    }
}
#[test]
fn break_canonical_ids_ignore_all_diagnostic_display_names() {
    let rename = |p: &mut Program| {
        for range in &mut p.ranges {
            range.name = "display".into();
        }
        for record in &mut p.records {
            record.name = "display".into();
        }
        for function in &mut p.functions {
            match function {
                crate::hir::Function::Ordinary(f) => f.name = "display".into(),
                crate::hir::Function::Verified(f) => f.name = "display".into(),
            }
        }
        for parameter in &mut p.parameters {
            parameter.name = "display".into();
        }
        for local in &mut p.locals {
            local.name = "display".into();
        }
    };
    let mut p = typed("fn f(flag: bool) -> bool { let mut owned = false; while flag { let view = &owned; if flag { owned = true; break; } let seen = *view; } return owned; }");
    check(&p).unwrap();
    let before = crate::mir::lower(&p);
    rename(&mut p);
    check(&p).unwrap();
    assert_eq!(before, crate::mir::lower(&p));
    let mut p = typed("fn f(flag: bool) -> bool { let mut owned = false; let view = &owned; while flag { if flag { owned = true; break; } let seen = *view; } return owned; }");
    let before = check(&p).unwrap_err();
    rename(&mut p);
    let after = check(&p).unwrap_err();
    assert_eq!(before[0].span, after[0].span);
    assert_eq!(before[0].required, after[0].required);
    assert!(after[0].message.contains("display"));
}

// Frozen BED-018 return-entry state: summaries/expiry are static inputs,
// and the terminal operand is the only transactional operation.
fn return_entry<'a>(c: &Checker<'a>, value: &TypedExpr) -> Checker<'a> {
    let mut entry = c.clone();
    entry.remaining.clear();
    count_expression(value, &mut entry.remaining);
    entry.expire();
    entry
}
fn operand(statement: &ValueStatement) -> (&TypedExpr, Span) {
    let ValueStatement::Return { value, span } = statement else {
        panic!("return operand")
    };
    (value, *span)
}
const RETURN_HELPERS: &str = "fn take(ticket: Ticket) -> Ticket { return ticket; } fn inspect(view: &Ticket) -> bool { return true; } fn holding(view: &Ticket, ticket: Ticket) -> Ticket { return ticket; } fn after(seen: bool, ticket: Ticket) -> Ticket { return ticket; } fn combine(first: Ticket, view: &bool, second: Ticket) -> Ticket { return second; } fn sink(access: &mut bool) -> bool { return true; } fn fresh() -> Ticket { return fresh(); }";
fn return_typed(body: &str) -> Program {
    typed(&format!("{RETURN_HELPERS} {body}"))
}
fn return_function(p: &Program) -> &ValueFunction {
    p.functions().last().unwrap().as_ordinary().unwrap()
}

#[test]
fn return_finite_summary_is_operand_only_even_with_all_skipped_contexts() {
    let p = typed("fn f(flag: bool, value: bool) -> bool { return value; }");
    let f = return_function(&p);
    let (value, _) = operand(&f.body[0]);
    let outside = BTreeMap::from([(Place::Parameter(f.parameters[0]), 9)]);
    let expected = BTreeMap::from([(Place::Parameter(f.parameters[1]), 1)]);
    assert_eq!(statement_future(&f.body[0], &outside, &outside), expected);
    assert_eq!(block_future(&f.body, &outside, &outside), expected);
    let mut c = Checker::new(&p, f);
    c.remaining = outside;
    let entry = return_entry(&c, value);
    assert_eq!(entry.remaining, expected);
}
#[test]
fn return_entry_expiry_is_not_rolled_back_to_old_outside_summary() {
    let p = return_typed("fn f(flag: bool, ticket: Ticket) -> Ticket { let view = &ticket; while flag { return combine(ticket, &flag, ticket); } return after(inspect(view), ticket); }");
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..1], f.id).unwrap();
    let ValueStatement::While { body, .. } = &f.body[1] else {
        panic!()
    };
    let outside = future_uses(&f.body[2..]);
    install_continue_target(&mut c, body, outside.clone());
    assert_eq!(c.loans.len(), 1);
    let (value, span) = operand(&body[0]);
    let entry = return_entry(&c, value);
    assert!(entry.loans.is_empty());
    assert!(!entry
        .remaining
        .contains_key(&Place::Local(p.locals()[0].id)));
    assert!(c
        .return_edge(value, f.id, span)
        .unwrap_err()
        .message
        .contains("moved value"));
    assert_atomic(&c, &entry);
    // The statement-list wrapper must preserve exactly that same boundary.
    let mut direct = entry.clone();
    direct.remaining = outside.clone();
    assert!(direct.statements_with(body, f.id, &outside).is_err());
    assert_atomic(&direct, &entry);
    assert!(!c.terminal_return);
}
#[test]
fn terminal_permission_is_not_the_return_transfer_tag_or_while_condition_tag() {
    let p = return_typed("fn f(flag: bool, ticket: Ticket) -> Ticket { while flag { return take(take(ticket)); } return fresh(); }");
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    let ValueStatement::While { body, .. } = &f.body[0] else {
        panic!()
    };
    install_continue_target(&mut c, body, FutureUses::new());
    let (value, span) = operand(&body[0]);
    c = return_entry(&c, value);
    let entry = c.clone();
    assert!(c
        .expression(value, Transfer::Return(f.id))
        .unwrap_err()
        .message
        .contains("pre-existing non-Copy"));
    assert_atomic(&c, &entry);
    assert_eq!(c.return_edge(value, f.id, span).unwrap(), Flow::Return);
    assert!(matches!(
        c.states[&Place::Parameter(f.parameters[1])],
        State::Moved { .. }
    ));
    assert!(!c.terminal_return);
    assert_eq!(c.targets.len(), 1);
    assert_eq!(c.recurrent.len(), 1);
}
#[test]
fn return_hold_conflict_restores_created_provenance_and_permission() {
    let p = return_typed("fn f(flag: bool, ticket: Ticket) -> Ticket { while flag { return holding(&ticket, ticket); } return fresh(); }");
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    let ValueStatement::While { body, .. } = &f.body[0] else {
        panic!()
    };
    install_continue_target(&mut c, body, FutureUses::new());
    let (value, span) = operand(&body[0]);
    let entry = return_entry(&c, value);
    assert!(c
        .return_edge(value, f.id, span)
        .unwrap_err()
        .message
        .contains("shared-borrowed"));
    assert_atomic(&c, &entry);
    assert_eq!(c.next_loan, 0);
    assert!(!c.terminal_return);
    // A failed operand cannot grant a later ordinary expression permission.
    let ticket = TypedExpr {
        kind: ExprKind::Parameter(f.parameters[1]),
        ty: value.ty,
        span,
    };
    assert!(c
        .expression(&ticket, Transfer::Return(f.id))
        .unwrap_err()
        .message
        .contains("pre-existing non-Copy"));
}
#[test]
fn late_nested_return_argument_rolls_back_earlier_move_borrow_counts_and_holds() {
    let p = return_typed("fn f(flag: bool, ticket: Ticket) -> Ticket { while flag { return combine(take(ticket), &flag, ticket); } return fresh(); }");
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    let ValueStatement::While { body, .. } = &f.body[0] else {
        panic!()
    };
    install_continue_target(&mut c, body, FutureUses::new());
    let (value, span) = operand(&body[0]);
    let entry = return_entry(&c, value);
    assert!(c
        .return_edge(value, f.id, span)
        .unwrap_err()
        .message
        .contains("moved value"));
    assert_atomic(&c, &entry);
    assert_eq!(
        c.states[&Place::Parameter(f.parameters[1])],
        State::Available
    );
    assert!(c.loans.is_empty());
}
#[test]
fn fallible_final_return_validation_restores_successful_operand_effects() {
    let p = return_typed("fn f(flag: bool, ticket: Ticket) -> Ticket { while flag { return take(ticket); } return fresh(); }");
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    let ValueStatement::While { body, .. } = &f.body[0] else {
        panic!()
    };
    install_continue_target(&mut c, body, FutureUses::new());
    let (value, span) = operand(&body[0]);
    let held = c.add_loan(None, BorrowKind::Shared, span);
    c.loans.get_mut(&held).unwrap().held = 1; // Invalid escaped operation hold.
    let entry = return_entry(&c, value);
    let mut successful_operand = entry.clone();
    successful_operand.terminal_return = true;
    successful_operand
        .expression(value, Transfer::Return(f.id))
        .unwrap();
    assert!(matches!(
        successful_operand.states[&Place::Parameter(f.parameters[1])],
        State::Moved { .. }
    ));
    assert!(c
        .return_edge(value, f.id, span)
        .unwrap_err()
        .message
        .contains("operation holds"));
    assert_atomic(&c, &entry);
    assert_eq!(c.loans[&held].held, 1); // Rollback, never hold clearing/repair.
}
#[test]
fn return_success_preserves_original_recurrence_and_never_normalizes_local_successor() {
    let p = typed("fn f(flag: bool) -> bool { let mut owned = false; let view = &owned; while flag { let temporary = &flag; return *view; } return owned; }");
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..2], f.id).unwrap();
    let ValueStatement::While { body, .. } = &f.body[2] else {
        panic!()
    };
    let header = install_continue_target(&mut c, body, future_uses(&f.body[3..]));
    let carried = *header.loans.keys().next().unwrap();
    let mut after = FutureUses::new();
    count_expression(operand(&body[1]).0, &mut after);
    c.statements_with(&body[..1], f.id, &after).unwrap();
    let next = c.next_loan;
    assert!(next > header.next_loan);
    let frames = c.recurrent.clone();
    let targets = c.targets.clone();
    let handles = c.handles.clone();
    let (value, span) = operand(&body[1]);
    assert_eq!(c.return_edge(value, f.id, span).unwrap(), Flow::Return);
    assert_eq!(c.next_loan, next); // No header allocator reset.
    assert_eq!(c.handles, handles); // No lexical successor cleanup.
    assert_eq!(c.recurrent, frames); // No frame discharge.
    assert_eq!(c.loans[&carried].owner, header.loans[&carried].owner);
    assert_eq!(c.loans[&carried].kind, header.loans[&carried].kind);
    assert_eq!(c.remaining[&Place::Local(p.locals()[1].id)], 0);
    assert!(Rc::ptr_eq(&c.targets[0].header, &targets[0].header));
    assert!(Rc::ptr_eq(&c.targets[0].exit, &targets[0].exit));
    assert!(c.loans.values().all(|l| l.held == 0));
    assert!(!c.terminal_return);
}
#[test]
fn return_only_reference_use_discovers_original_recurrent_loan() {
    let p = typed("fn f(flag: bool) -> bool { let owned = false; let view = &owned; while flag { return *view; } return owned; }");
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..2], f.id).unwrap();
    let ValueStatement::While { body, .. } = &f.body[2] else {
        panic!()
    };
    let carried = c.handles[&Place::Local(p.locals()[1].id)];
    install_continue_target(&mut c, body, FutureUses::new());
    assert_eq!(c.recurrent.last().unwrap(), &BTreeSet::from([carried]));
    let (value, span) = operand(&body[0]);
    c.return_edge(value, f.id, span).unwrap();
    assert!(c.loans.contains_key(&carried));
    assert!(!c.terminal_return);
}
#[test]
fn return_nested_call_does_not_expire_recurrence_after_last_finite_reference_use() {
    let p = return_typed("fn f(flag: bool, ticket: Ticket) -> Ticket { let view = &ticket; while flag { return after(inspect(view), ticket); } return fresh(); }");
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..1], f.id).unwrap();
    let ValueStatement::While { body, .. } = &f.body[1] else {
        panic!()
    };
    let header = install_continue_target(&mut c, body, FutureUses::new());
    let id = *header.loans.keys().next().unwrap();
    let (value, span) = operand(&body[0]);
    let entry = return_entry(&c, value);
    assert!(c
        .return_edge(value, f.id, span)
        .unwrap_err()
        .message
        .contains("shared-borrowed"));
    assert_atomic(&c, &entry);
    assert_eq!(c.recurrent[0], BTreeSet::from([id]));
    assert_eq!(c.loans[&id].owner, header.loans[&id].owner);
}
#[test]
fn return_empty_inner_frame_cannot_discharge_enclosing_recurrence() {
    let p = return_typed("fn f(flag: bool, ticket: Ticket) -> Ticket { let view = &ticket; while flag { while flag { return ticket; } let seen = inspect(view); } return fresh(); }");
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..1], f.id).unwrap();
    let ValueStatement::While { body: outer, .. } = &f.body[1] else {
        panic!()
    };
    install_continue_target(&mut c, outer, FutureUses::new());
    let ValueStatement::While { body: inner, .. } = &outer[0] else {
        panic!()
    };
    install_continue_target(&mut c, inner, FutureUses::new());
    assert_eq!(c.recurrent.len(), 2);
    assert!(!c.recurrent[0].is_empty());
    assert!(c.recurrent[1].is_empty());
    let (value, span) = operand(&inner[0]);
    let entry = return_entry(&c, value);
    assert!(c
        .return_edge(value, f.id, span)
        .unwrap_err()
        .message
        .contains("shared-borrowed"));
    assert_atomic(&c, &entry);
}
#[test]
fn return_permission_never_authorizes_carried_mutable_handle_transfer() {
    let p = return_typed("fn f(flag: bool, access: &mut bool) -> bool { while flag { return sink(access); } return false; }");
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    let ValueStatement::While { body, .. } = &f.body[0] else {
        panic!()
    };
    install_continue_target(&mut c, body, FutureUses::new());
    let (value, span) = operand(&body[0]);
    let entry = return_entry(&c, value);
    assert!(c
        .return_edge(value, f.id, span)
        .unwrap_err()
        .message
        .contains("loop-carried mutable reference"));
    assert_atomic(&c, &entry);
}
#[test]
fn return_success_balances_nested_direct_borrow_call_holds() {
    let p = return_typed("fn f(flag: bool, ticket: Ticket) -> Ticket { while flag { return after(inspect(&ticket), ticket); } return fresh(); }");
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    let ValueStatement::While { body, .. } = &f.body[0] else {
        panic!()
    };
    install_continue_target(&mut c, body, FutureUses::new());
    let (value, span) = operand(&body[0]);
    assert_eq!(c.return_edge(value, f.id, span).unwrap(), Flow::Return);
    assert!(c.loans.is_empty());
    assert_eq!(c.next_loan, 1);
    assert!(!c.terminal_return);
}
#[test]
fn return_branch_state_does_not_enter_survivor_or_canonical_false_exit() {
    let p = return_typed("fn f(flag: bool, ticket: Ticket) -> Ticket { while flag { if flag { let temporary = &flag; return ticket; } else { continue; } } return ticket; }");
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    let ValueStatement::While { body, .. } = &f.body[0] else {
        panic!()
    };
    let header = install_continue_target(&mut c, body, future_uses(&f.body[1..]));
    let before = c.clone();
    assert_eq!(
        c.statements_with(body, f.id, &FutureUses::new()).unwrap(),
        Flow::NoFallthrough
    );
    // Both alternatives terminate locally; neither becomes a merged state.
    assert_eq!(c.states, before.states);
    assert_eq!(c.next_loan, before.next_loan);
    assert!(!c.terminal_return);
    let exit = &c.targets[0].exit;
    assert_eq!(
        exit.states[&Place::Parameter(f.parameters[1])],
        State::Available
    );
    assert_eq!(exit.next_loan, header.next_loan);
    assert!(!exit.terminal_return);
}
#[test]
fn return_survivor_keeps_actual_move_effect_without_repair() {
    let p = return_typed("fn f(flag: bool, ticket: Ticket) -> Ticket { if flag { return fresh(); } else { let moved = ticket; } return ticket; }");
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    let after = future_uses(&f.body[1..]);
    assert_eq!(
        c.statements_with(&f.body[..1], f.id, &after).unwrap(),
        Flow::Fallthrough
    );
    assert!(matches!(
        c.states[&Place::Parameter(f.parameters[1])],
        State::Moved { .. }
    ));
    let (value, span) = operand(&f.body[1]);
    let entry = return_entry(&c, value);
    assert!(c
        .return_edge(value, f.id, span)
        .unwrap_err()
        .message
        .contains("moved value"));
    assert_atomic(&c, &entry);
}
#[test]
fn return_callee_checker_never_inherits_callers_terminal_permission() {
    let p = return_typed("fn caller(flag: bool, ticket: Ticket) -> Ticket { while flag { return invalid(flag, ticket); } return fresh(); } fn invalid(flag: bool, ticket: Ticket) -> Ticket { while flag { let moved = ticket; return moved; } return fresh(); }");
    let errors = check(&p).unwrap_err();
    assert!(errors[0].message.contains("pre-existing non-Copy"));
}
#[test]
fn return_metadata_renaming_preserves_ids_cfg_recurrence_and_errors() {
    fn rename(p: &mut Program) {
        for range in &mut p.ranges {
            range.name = "display".into();
        }
        for record in &mut p.records {
            record.name = "display".into();
        }
        for f in &mut p.functions {
            if let crate::hir::Function::Ordinary(f) = f {
                f.name = "display".into();
            }
        }
        for parameter in &mut p.parameters {
            parameter.name = "display".into();
        }
        for local in &mut p.locals {
            local.name = "display".into();
        }
    }
    let mut p = return_typed("fn f(flag: bool, ticket: Ticket) -> Ticket { while flag { if flag { return take(ticket); } else { continue; } } return ticket; }");
    check(&p).unwrap();
    let before = crate::mir::lower(&p);
    rename(&mut p);
    check(&p).unwrap();
    assert_eq!(before, crate::mir::lower(&p));
    let mut p = return_typed("fn f(flag: bool, ticket: Ticket) -> Ticket { let view = &ticket; while flag { return after(inspect(view), ticket); } return fresh(); }");
    let before = check(&p).unwrap_err();
    rename(&mut p);
    let after = check(&p).unwrap_err();
    assert_eq!(before[0].span, after[0].span);
    assert_eq!(before[0].required, after[0].required);
    assert!(after[0].message.contains("display"));
}

#[test]
fn return_tagged_while_condition_has_no_terminal_permission() {
    let p = return_typed("fn predicate(ticket: Ticket) -> bool { return true; } fn f(ticket: Ticket) -> Ticket { while predicate(ticket) { return ticket; } return fresh(); }");
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    let ValueStatement::While {
        condition, body, ..
    } = &f.body[0]
    else {
        panic!()
    };
    install_continue_target(&mut c, body, FutureUses::new());
    c.loop_scope.as_mut().unwrap().condition = true;
    c.remaining.clear();
    count_expression(condition, &mut c.remaining);
    let before = c.clone();
    assert!(c
        .expression(condition, Transfer::Return(f.id))
        .unwrap_err()
        .message
        .contains("while conditions"));
    assert_atomic(&c, &before);
    assert!(!c.terminal_return);
}
#[test]
fn returning_branch_move_allocator_and_permission_never_enter_real_fallthrough() {
    let p = return_typed("fn f(flag: bool, ticket: Ticket) -> Ticket { if flag { let temporary = &flag; return take(ticket); } let moved = ticket; return moved; }");
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    let after = future_uses(&f.body[1..]);
    assert_eq!(
        c.statements_with(&f.body[..1], f.id, &after).unwrap(),
        Flow::Fallthrough
    );
    assert_eq!(
        c.states[&Place::Parameter(f.parameters[1])],
        State::Available
    );
    assert_eq!(c.next_loan, 0);
    assert!(c.loans.is_empty());
    assert!(c.handles.is_empty());
    assert!(!c.terminal_return);
    assert_eq!(
        c.statements_with(&f.body[1..], f.id, &FutureUses::new())
            .unwrap(),
        Flow::Return
    );
}

// B19-01 tests invoke the statement transaction directly. A surrounding
// expression/statement-list/conditional rollback cannot mask a partial commit.
const NO_VALUE_HELPERS: &str = "fn observe(view: &bool) {} fn consume(ticket: Ticket) {} fn receive(first: Ticket, held: &bool, last: Ticket) {} fn nested(first: Ticket, held: &bool, last: bool) {} fn touch(access: &mut bool) -> bool { return true; } fn read(view: &bool) -> bool { return *view; } fn shared_bool(view: &bool, last: bool) {} fn reset(access: &mut bool) {}";
fn no_value_typed(source: &str) -> Program {
    typed(&format!("{NO_VALUE_HELPERS} {source}"))
}
fn statement_call(statement: &ValueStatement) -> (FunctionId, &[TypedExpr], Span) {
    let ValueStatement::CallNoValue {
        function,
        arguments,
        span,
    } = statement
    else {
        panic!("no-value call")
    };
    (*function, arguments, *span)
}
fn prepare_call(c: &mut Checker<'_>, arguments: &[TypedExpr]) {
    c.remaining.clear();
    for argument in arguments {
        count_expression(argument, &mut c.remaining);
    }
    c.expire();
}
#[test]
fn no_value_late_argument_failure_restores_direct_transaction_entry() {
    let p = no_value_typed("fn f(ticket: Ticket, flag: bool) { receive(ticket, &flag, ticket); }");
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    let (callee, args, span) = statement_call(&f.body[0]);
    prepare_call(&mut c, args);
    let entry = c.clone();
    assert!(c
        .call_statement(callee, args, span)
        .unwrap_err()
        .message
        .contains("moved value"));
    assert_atomic(&c, &entry);
    assert_eq!(c.next_loan, 0);
    assert!(c.loans.is_empty());
    assert_eq!(
        c.states[&Place::Parameter(f.parameters[0])],
        State::Available
    );
}
#[test]
fn no_value_nested_hold_failure_restores_prefix_move_and_all_borrow_state() {
    let p=no_value_typed("fn f(ticket: Ticket) { let mut value = false; nested(ticket, &value, touch(&mut value)); }");
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..1], f.id).unwrap();
    let (callee, args, span) = statement_call(&f.body[1]);
    prepare_call(&mut c, args);
    let entry = c.clone();
    assert!(c
        .call_statement(callee, args, span)
        .unwrap_err()
        .message
        .contains("shared borrow is active"));
    assert_atomic(&c, &entry);
    assert_eq!(c.next_loan, 0);
    assert!(!c.terminal_return);
}
#[test]
fn no_value_final_call_validation_rolls_back_successful_arguments_without_clearing_fault() {
    let p = no_value_typed("fn f(ticket: Ticket) { consume(ticket); }");
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    let (callee, args, span) = statement_call(&f.body[0]);
    prepare_call(&mut c, args);
    let defect = c.add_loan(None, BorrowKind::Shared, span);
    c.loans.get_mut(&defect).unwrap().held = 1;
    let entry = c.clone();
    let mut successful = c.clone();
    successful.call_arguments(callee, args).unwrap();
    assert!(matches!(
        successful.states[&Place::Parameter(f.parameters[0])],
        State::Moved { .. }
    ));
    assert!(c
        .call_statement(callee, args, span)
        .unwrap_err()
        .message
        .contains("balanced operation holds"));
    assert_atomic(&c, &entry);
    assert_eq!(c.loans[&defect].held, 1);
}
#[test]
fn no_value_call_error_preserves_nested_loop_context_recurrence_and_finite_continuation() {
    let p=no_value_typed("fn f(flag: bool) { let mut owned = false; let view = &owned; while flag { while flag { shared_bool(view, touch(&mut owned)); return; } observe(view); } }");
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..2], f.id).unwrap();
    let ValueStatement::While { body: outer, .. } = &f.body[2] else {
        panic!()
    };
    install_continue_target(&mut c, outer, FutureUses::new());
    let ValueStatement::While { body: inner, .. } = &outer[0] else {
        panic!()
    };
    install_continue_target(&mut c, inner, FutureUses::new());
    let (callee, args, span) = statement_call(&inner[0]);
    prepare_call(&mut c, args);
    let entry = c.clone();
    assert_eq!(entry.recurrent.len(), 2);
    assert!(c.call_statement(callee, args, span).is_err());
    assert_atomic(&c, &entry);
}
#[test]
fn no_value_call_never_inherits_value_return_move_permission() {
    let p = no_value_typed(
        "fn f(flag: bool, ticket: Ticket) { while flag { consume(ticket); return; } }",
    );
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    let ValueStatement::While { body, .. } = &f.body[0] else {
        panic!()
    };
    install_continue_target(&mut c, body, FutureUses::new());
    let (callee, args, span) = statement_call(&body[0]);
    prepare_call(&mut c, args);
    // Even privileged inherited context cannot give a statement the exemption.
    c.terminal_return = true;
    let entry = c.clone();
    assert!(c
        .call_statement(callee, args, span)
        .unwrap_err()
        .message
        .contains("pre-existing non-Copy"));
    assert_atomic(&c, &entry);
}
#[test]
fn no_value_successful_call_has_exact_move_destination_and_balanced_holds() {
    let p = no_value_typed(
        "fn f(ticket: Ticket, flag: bool, second: Ticket) { receive(ticket, &flag, second); }",
    );
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    let (callee, args, span) = statement_call(&f.body[0]);
    prepare_call(&mut c, args);
    c.call_statement(callee, args, span).unwrap();
    let callee = p.function(callee).as_ordinary().unwrap();
    assert!(
        matches!(c.states[&Place::Parameter(f.parameters[0])],State::Moved{transfer:Transfer::Argument(id),..} if id==callee.parameters[0])
    );
    assert!(
        matches!(c.states[&Place::Parameter(f.parameters[2])],State::Moved{transfer:Transfer::Argument(id),..} if id==callee.parameters[2])
    );
    assert!(c.remaining.values().all(|n| *n == 0));
    assert!(c.loans.is_empty());
    assert_eq!(c.next_loan, 1);
    assert!(!c.terminal_return);
}
#[test]
fn no_value_nested_calls_release_only_their_own_holds() {
    let p =
        no_value_typed("fn f(value: bool) { let view = &value; shared_bool(view, read(view)); }");
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..1], f.id).unwrap();
    let (callee, args, span) = statement_call(&f.body[1]);
    prepare_call(&mut c, args);
    let id = c.handles[&Place::Local(p.locals()[0].id)];
    // Inspect the receiving call's prefix independently of the shared helper.
    let loan = c
        .expression(
            &args[0],
            Transfer::Argument(p.function(callee).as_ordinary().unwrap().parameters[0]),
        )
        .unwrap()
        .unwrap();
    assert_eq!(loan, id);
    c.loans.get_mut(&id).unwrap().held += 1;
    c.expire();
    c.expression(
        &args[1],
        Transfer::Argument(p.function(callee).as_ordinary().unwrap().parameters[1]),
    )
    .unwrap();
    assert_eq!(c.loans[&id].held, 1); // Nested read must not release the receiving hold.
    c.loans.get_mut(&id).unwrap().held -= 1;
    c.expire();
    assert!(c.loans.is_empty());
    let mut full = Checker::new(&p, f);
    full.statements(&f.body[..1], f.id).unwrap();
    prepare_call(&mut full, args);
    full.call_statement(callee, args, span).unwrap();
    assert!(full.loans.is_empty());
}
#[test]
fn no_value_arguments_are_in_finite_and_recurrent_traversal_including_nested_calls() {
    let p=no_value_typed("fn f(flag: bool) { let value = false; let view = &value; while flag { while flag { shared_bool(view, read(view)); } } }");
    let f = return_function(&p);
    let view = Place::Local(p.locals()[1].id);
    let ValueStatement::While { body, .. } = &f.body[2] else {
        panic!()
    };
    assert_eq!(future_uses(body)[&view], 2);
    assert!(reference_uses(body).contains(&view));
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..2], f.id).unwrap();
    let original = c.handles[&view];
    install_continue_target(&mut c, body, FutureUses::new());
    assert_eq!(c.recurrent[0], BTreeSet::from([original]));
}
#[test]
fn no_value_bare_return_summary_excludes_every_finite_continuation() {
    let p = no_value_typed("fn f(flag: bool) { return; }");
    let f = return_function(&p);
    let outside = BTreeMap::from([(Place::Parameter(f.parameters[0]), 10)]);
    assert!(statement_future(&f.body[0], &outside, &outside).is_empty());
    assert!(block_future(&f.body, &outside, &outside).is_empty());
}
#[test]
fn no_value_bare_return_failed_hold_validation_keeps_prepared_not_old_summary_state() {
    let p = no_value_typed(
        "fn f(flag: bool) { let view = &flag; while flag { return; } observe(view); }",
    );
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..1], f.id).unwrap();
    let ValueStatement::While { body, .. } = &f.body[1] else {
        panic!()
    };
    let ValueStatement::ReturnNoValue { span } = body[0] else {
        panic!()
    };
    let held = c.add_loan(None, BorrowKind::Mutable, span);
    c.loans.get_mut(&held).unwrap().held = 1;
    let old = c.clone();
    let mut entry = c.clone();
    entry.remaining.clear();
    entry.expire();
    assert!(entry.loans.len() < old.loans.len());
    assert!(c
        .bare_return(span)
        .unwrap_err()
        .message
        .contains("balanced operation holds"));
    assert_atomic(&c, &entry);
    let mut wrapper = old;
    let after = wrapper.remaining.clone();
    assert!(wrapper.statements_with(body, f.id, &after).is_err());
    assert_atomic(&wrapper, &entry);
    assert!(!c.terminal_return);
    assert_eq!(c.loans[&held].held, 1);
}
#[test]
fn no_value_bare_return_preserves_original_provenance_all_frames_and_allocator() {
    let p=no_value_typed("fn f(flag: bool) { let value = false; let view = &value; while flag { while flag { return; } observe(view); } }");
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..2], f.id).unwrap();
    let ValueStatement::While { body: outer, .. } = &f.body[2] else {
        panic!()
    };
    install_continue_target(&mut c, outer, FutureUses::new());
    let ValueStatement::While { body: inner, .. } = &outer[0] else {
        panic!()
    };
    install_continue_target(&mut c, inner, FutureUses::new());
    assert!(!c.recurrent[0].is_empty());
    assert!(c.recurrent[1].is_empty());
    let ValueStatement::ReturnNoValue { span } = inner[0] else {
        panic!()
    };
    let mut entry = c.clone();
    entry.remaining.clear();
    entry.expire();
    assert_eq!(c.bare_return(span).unwrap(), Flow::Return);
    assert_atomic(&c, &entry);
    assert!(!c.terminal_return);
}
#[test]
fn no_value_normal_completion_rejects_unbalanced_holds_without_normalization() {
    let p = no_value_typed("fn f(ticket: Ticket) {}");
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    let held = c.add_loan(None, BorrowKind::Shared, f.span);
    c.loans.get_mut(&held).unwrap().held = 1;
    let entry = c.clone();
    assert!(c
        .complete_no_value(f.span)
        .unwrap_err()
        .message
        .contains("balanced operation holds"));
    assert_atomic(&c, &entry);
    // The function-body path must invoke the fallible completion check too.
    let mut expected = c.clone();
    expected.remaining.clear();
    expected.expire();
    assert!(c.body(f).is_err());
    assert_atomic(&c, &expected);
}
#[test]
fn no_value_normal_completion_does_not_consume_unused_owner_or_normalize_state() {
    let p = no_value_typed("fn f(ticket: Ticket) {}");
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    let entry = c.clone();
    c.complete_no_value(f.span).unwrap();
    assert_atomic(&c, &entry);
    assert_eq!(
        c.states[&Place::Parameter(f.parameters[0])],
        State::Available
    );
    c.body(f).unwrap();
    assert_eq!(
        c.states[&Place::Parameter(f.parameters[0])],
        State::Available
    );
}
#[test]
fn no_value_terminated_move_does_not_enter_fallthrough_sibling() {
    let p=no_value_typed("fn f(flag: bool, ticket: Ticket) { if flag { consume(ticket); return; } consume(ticket); }");
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    let after = future_uses(&f.body[1..]);
    assert_eq!(
        c.statements_with(&f.body[..1], f.id, &after).unwrap(),
        Flow::Fallthrough
    );
    assert_eq!(
        c.states[&Place::Parameter(f.parameters[1])],
        State::Available
    );
    assert!(!c.terminal_return);
    c.statements_with(&f.body[1..], f.id, &FutureUses::new())
        .unwrap();
    assert!(matches!(
        c.states[&Place::Parameter(f.parameters[1])],
        State::Moved { .. }
    ));
}
#[test]
fn no_value_top_level_completion_keeps_conditional_move_and_local_suffix_still_checks_it() {
    let p = no_value_typed("fn f(flag: bool, ticket: Ticket) { if flag { consume(ticket); } }");
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    c.body(f).unwrap();
    assert!(matches!(
        c.states[&Place::Parameter(f.parameters[1])],
        State::ConditionalMove { .. }
    ));
    let entry = c.clone();
    c.complete_no_value(f.span).unwrap();
    assert_atomic(&c, &entry);
}
#[test]
fn no_value_call_and_bare_return_outcomes_ignore_all_display_names() {
    fn rename(p: &mut Program) {
        for range in &mut p.ranges {
            range.name = "display".into();
        }
        for record in &mut p.records {
            record.name = "display".into();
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
    let mut p=no_value_typed("fn f(flag: bool) { let value = false; let view = &value; while flag { observe(view); if flag { return; } } }");
    check(&p).unwrap();
    let original = crate::mir::lower(&p);
    rename(&mut p);
    check(&p).unwrap();
    assert_eq!(original, crate::mir::lower(&p));
    let mut p =
        no_value_typed("fn f(ticket: Ticket, flag: bool) { receive(ticket, &flag, ticket); }");
    let original = check(&p).unwrap_err();
    rename(&mut p);
    let renamed = check(&p).unwrap_err();
    assert_eq!(original[0].span, renamed[0].span);
    assert_eq!(original[0].required, renamed[0].required);
    assert!(renamed[0].message.contains("display"));
}

const RECORD_HELPERS: &str = "fn consume(t: Ticket) -> Percent { return t.value; } fn duplicate(a: Ticket,b: Ticket) -> Percent { return a.value; } fn prefix(a: Ticket,view: &bool,b: Ticket) -> Percent { return a.value; } fn receive(b: Other,t: Ticket) {} fn read(view: &Percent) -> Percent { return *view; } fn inspect_mut(access: &mut Ticket) -> Percent { return inspect_mut(access); }";
fn record_typed(body: &str) -> Program {
    typed(&format!("{RECORD_HELPERS} {body}"))
}
fn prepared_expression(c: &mut Checker<'_>, value: &TypedExpr) {
    c.remaining.clear();
    count_expression(value, &mut c.remaining);
    c.expire();
}
fn add_test_target(c: &mut Checker<'_>) {
    let header = Rc::new(c.clone());
    c.targets.push(LoopTarget {
        header: header.clone(),
        exit: header,
        outside: c.remaining.clone(),
    });
}

#[test]
fn construction_success_is_fresh_and_has_only_written_initializer_effects() {
    let p = record_typed("fn f(p: Percent) -> Ticket { return Ticket { value: p }; }");
    let f = return_function(&p);
    let (value, _) = operand(&f.body[0]);
    let ExprKind::RecordConstruct { record, fields } = &value.kind else {
        panic!()
    };
    assert_eq!(p.record(*record).fields[0], fields[0].field);
    assert_eq!(p.field(fields[0].field).record, *record);
    let mut c = Checker::new(&p, f);
    prepared_expression(&mut c, value);
    let mut expected = c.clone();
    expected
        .remaining
        .insert(Place::Parameter(f.parameters[0]), 0);
    assert!(c
        .expression(value, Transfer::Return(f.id))
        .unwrap()
        .is_none());
    assert_atomic(&c, &expected);
    assert!(p.bindings().is_empty());
    assert!(p.locals().is_empty());
}
#[test]
fn construction_direct_expression_rolls_back_successful_move_loan_hold_prefix() {
    let p = record_typed(
        "fn f(t: Ticket,flag: bool) -> Other { return Other { value: prefix(t,&flag,t) }; }",
    );
    let f = return_function(&p);
    let (value, _) = operand(&f.body[0]);
    let mut c = Checker::new(&p, f);
    prepared_expression(&mut c, value);
    let before = c.clone();
    let ExprKind::RecordConstruct { fields, .. } = &value.kind else {
        panic!()
    };
    let child = &fields[0].value;
    let ExprKind::Call { arguments, .. } = &child.kind else {
        panic!()
    };
    let mut prefix = c.clone();
    prefix
        .expression(&arguments[0], Transfer::Return(f.id))
        .unwrap();
    let loan = prefix
        .expression(&arguments[1], Transfer::Return(f.id))
        .unwrap()
        .unwrap();
    prefix.loans.get_mut(&loan).unwrap().held += 1;
    assert_ne!(prefix.states, before.states);
    assert_ne!(prefix.next_loan, before.next_loan);
    assert!(prefix.loans[&loan].held > 0);
    assert!(c
        .expression(value, Transfer::Return(f.id))
        .unwrap_err()
        .message
        .contains("moved value"));
    assert_atomic(&c, &before);
}
#[test]
fn construction_failure_does_not_publish_destination_owner() {
    let p = record_typed("fn f(t: Ticket) { let destination = Other { value: duplicate(t,t) }; }");
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    let ValueStatement::Let {
        local, initializer, ..
    } = &f.body[0]
    else {
        panic!()
    };
    prepared_expression(&mut c, initializer);
    let before = c.clone();
    assert!(c.statement(&f.body[0], f.id, &FutureUses::new()).is_err());
    assert_atomic(&c, &before);
    assert!(!c.states.contains_key(&Place::Local(*local)));
}
#[test]
fn construction_rollback_preserves_nested_context_and_recurrent_provenance() {
    let p=record_typed("fn f(t: Ticket,flag: bool) -> Other { let view = &flag; return Other { value: prefix(t,view,t) }; }");
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..1], f.id).unwrap();
    let loan = *c.loans.keys().next().unwrap();
    c.recurrent.push(BTreeSet::from([loan]));
    add_test_target(&mut c);
    c.recurrent.push(BTreeSet::new());
    add_test_target(&mut c);
    c.loop_scope = Some(LoopScope::new(&c, false));
    let (value, _) = operand(&f.body[1]);
    prepared_expression(&mut c, value);
    c.terminal_return = true;
    let before = c.clone();
    assert!(c.expression(value, Transfer::Return(f.id)).is_err());
    assert_atomic(&c, &before);
}
#[test]
fn construction_inside_kd033_preserves_prepared_return_entry_on_failure() {
    let p = record_typed("fn f(t: Ticket) -> Other { return Other { value: duplicate(t,t) }; }");
    let f = return_function(&p);
    let (value, span) = operand(&f.body[0]);
    let mut c = Checker::new(&p, f);
    c.loop_scope = Some(LoopScope::new(&c, false));
    prepared_expression(&mut c, value);
    let before = c.clone();
    assert!(c
        .return_edge(value, f.id, span)
        .unwrap_err()
        .message
        .contains("moved value"));
    assert_atomic(&c, &before);
}
#[test]
fn construction_successful_call_prefix_rolls_back_at_later_argument() {
    let p = record_typed("fn f(t: Ticket) { receive(Other { value: consume(t) },t); }");
    let f = return_function(&p);
    let (function, args, span) = statement_call(&f.body[0]);
    let mut c = Checker::new(&p, f);
    prepare_call(&mut c, args);
    let before = c.clone();
    let mut prefix = c.clone();
    assert!(prefix
        .expression(
            &args[0],
            Transfer::Argument(p.function(function).as_ordinary().unwrap().parameters[0])
        )
        .unwrap()
        .is_none());
    assert_ne!(prefix.states, before.states);
    assert!(c
        .call_statement(function, args, span)
        .unwrap_err()
        .message
        .contains("moved value"));
    assert_atomic(&c, &before);
}
#[test]
fn construction_statement_call_final_validation_rolls_back_successful_initializer() {
    let p=record_typed("fn f(t: Ticket,flag: bool,p: Percent) { receive(Other { value: consume(t) },Ticket { value: p }); }");
    // Use the successful construction only: injected outstanding hold causes final validation.
    let f = return_function(&p);
    let (function, args, span) = statement_call(&f.body[0]);
    let mut c = Checker::new(&p, f);
    let loan = c.add_loan(
        Some(Place::Parameter(f.parameters[1])),
        BorrowKind::Shared,
        f.span,
    );
    c.loans.get_mut(&loan).unwrap().held = 1;
    prepare_call(&mut c, args);
    let before = c.clone();
    let mut success = c.clone();
    success.call_arguments(function, args).unwrap();
    assert_ne!(success.states, before.states);
    assert!(c
        .call_statement(function, args, span)
        .unwrap_err()
        .message
        .contains("balanced operation holds"));
    assert_atomic(&c, &before);
}
#[test]
fn copy_field_read_preserves_available_root_transfer_history_and_all_other_state() {
    let p = record_typed("fn f(t: Ticket) -> Ticket { let seen = t.value; return t; }");
    let f = return_function(&p);
    let ValueStatement::Let { initializer, .. } = &f.body[0] else {
        panic!()
    };
    let mut c = Checker::new(&p, f);
    prepared_expression(&mut c, initializer);
    let mut expected = c.clone();
    expected
        .remaining
        .insert(Place::Parameter(f.parameters[0]), 0);
    let entries = c.states.len();
    assert!(c
        .expression(initializer, Transfer::Return(f.id))
        .unwrap()
        .is_none());
    assert_atomic(&c, &expected);
    assert_eq!(c.states.len(), entries);
    assert!(c.handles.is_empty());
    assert!(c.loans.is_empty());
}
#[test]
fn field_reads_reject_moved_and_conditional_roots_without_partial_entries() {
    let p = record_typed("fn f(t: Ticket) -> Percent { return t.value; }");
    let f = return_function(&p);
    let (value, _) = operand(&f.body[0]);
    let owner = Place::Parameter(f.parameters[0]);
    for state in [
        State::Moved {
            span: f.span,
            transfer: Transfer::Return(f.id),
        },
        State::ConditionalMove { span: f.span },
    ] {
        let mut c = Checker::new(&p, f);
        c.states.insert(owner, state);
        prepared_expression(&mut c, value);
        let before = c.clone();
        assert!(c.expression(value, Transfer::Return(f.id)).is_err());
        assert_atomic(&c, &before);
        assert_eq!(c.states.len(), 1);
    }
}
#[test]
fn shared_whole_record_loan_survives_field_read_with_later_handle_use() {
    let p=record_typed("fn inspect(view: &Ticket) -> Percent { return inspect(view); } fn f(t: Ticket) -> Percent { let view = &t; let seen = t.value; let checked = inspect(view); return seen; }");
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..1], f.id).unwrap();
    let ValueStatement::Let { initializer, .. } = &f.body[1] else {
        panic!()
    };
    let owner = Place::Parameter(f.parameters[0]);
    let before = c.clone();
    let mut expected = before.clone();
    *expected.remaining.get_mut(&owner).unwrap() -= 1;
    c.expression(initializer, Transfer::Return(f.id)).unwrap();
    assert_atomic(&c, &expected);
    assert_eq!(c.loans.len(), 1);
}
#[test]
fn exclusive_read_failure_preserves_finite_required_whole_record_loan() {
    let p=record_typed("fn f(t: Ticket) -> Percent { let mut owned = t; let access = &mut owned; let seen = owned.value; return inspect_mut(access); }");
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..2], f.id).unwrap();
    let ValueStatement::Let { initializer, .. } = &f.body[2] else {
        panic!()
    };
    let before = c.clone();
    assert!(c
        .expression(initializer, Transfer::Return(f.id))
        .unwrap_err()
        .message
        .contains("exclusively borrowed"));
    assert_atomic(&c, &before);
}
#[test]
fn exclusive_recurrence_blocks_field_read_with_no_finite_uses_or_holds() {
    for empty_inner in [false, true] {
        let p=record_typed("fn f(t: Ticket) -> Percent { let mut owned = t; let access = &mut owned; let seen = owned.value; return inspect_mut(access); }");
        let f = return_function(&p);
        let mut c = Checker::new(&p, f);
        c.statements(&f.body[..2], f.id).unwrap();
        let loan = *c.loans.keys().next().unwrap();
        c.recurrent.push(BTreeSet::from([loan]));
        add_test_target(&mut c);
        if empty_inner {
            c.recurrent.push(BTreeSet::new());
            add_test_target(&mut c);
        }
        c.loop_scope = Some(LoopScope::new(&c, false));
        c.remaining.clear();
        c.expire();
        let ValueStatement::Let { initializer, .. } = &f.body[2] else {
            panic!()
        };
        let ExprKind::CopyFieldRead { owner, .. } = initializer.kind else {
            panic!()
        };
        let before = c.clone();
        assert_eq!(c.loans[&loan].held, 0);
        assert!(c
            .copy_field_read(owner, initializer.span)
            .unwrap_err()
            .message
            .contains("exclusively borrowed"));
        assert_atomic(&c, &before);
        assert_eq!(c.states.len(), before.states.len());
    }
}
#[test]
fn field_read_never_expires_or_changes_unrelated_protected_loans() {
    let p=record_typed("fn f(t: Ticket,flag: bool) -> Percent { let view = &flag; let seen = t.value; let used = read_flag(view); return seen; } fn read_flag(view: &bool) -> bool { return *view; }");
    let f = p
        .functions()
        .iter()
        .filter_map(|f| f.as_ordinary())
        .find(|f| f.name == "f")
        .unwrap();
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..1], f.id).unwrap();
    let loan = *c.loans.keys().next().unwrap();
    c.recurrent.push(BTreeSet::from([loan]));
    let ValueStatement::Let { initializer, .. } = &f.body[1] else {
        panic!()
    };
    let mut expected = c.clone();
    *expected
        .remaining
        .get_mut(&Place::Parameter(f.parameters[0]))
        .unwrap() -= 1;
    c.expression(initializer, Transfer::Return(f.id)).unwrap();
    assert_atomic(&c, &expected);
}
#[test]
fn construction_both_visitors_descend_through_nested_children() {
    let p=record_typed("fn f(flag: bool,p: Percent) -> Ticket { let view = &p; while flag { let b = Ticket { value: read(view) }; } return Ticket { value: p }; }");
    let f = return_function(&p);
    let ValueStatement::While { body, .. } = &f.body[1] else {
        panic!()
    };
    let ValueStatement::Let { initializer, .. } = &body[0] else {
        panic!()
    };
    let ValueStatement::Let { local: view, .. } = f.body[0] else {
        panic!()
    };
    let mut uses = FutureUses::new();
    count_expression(initializer, &mut uses);
    assert_eq!(uses[&Place::Local(view)], 1);
    assert!(reference_uses(body).contains(&Place::Local(view)));
    check(&p).unwrap();
}
#[test]
fn construction_recurrence_preserves_original_shared_provenance_at_backedge() {
    let p=record_typed("fn f(flag: bool,p: Percent) -> Ticket { let view = &p; while flag { let b = Ticket { value: read(view) }; } return Ticket { value: p }; }");
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..1], f.id).unwrap();
    let ValueStatement::While { body, span, .. } = &f.body[1] else {
        panic!()
    };
    let loan = *c.loans.keys().next().unwrap();
    let header = pin_body(&mut c, body);
    c.statements(body, f.id).unwrap();
    assert_eq!(c.recurrent.last().unwrap(), &BTreeSet::from([loan]));
    assert!(c.loans.contains_key(&loan));
    assert!(c.states.len() > header.states.len());
    c.validate_loop_backedge(&header, *span).unwrap();
    assert!(c.same_loop_state(&header));
    assert_eq!(c.next_loan, header.next_loan);
    assert_eq!(c.states.len(), header.states.len());
    assert_eq!(c.handles, header.handles);
    assert_eq!(c.loans[&loan].owner, header.loans[&loan].owner);
    assert_eq!(c.loans[&loan].kind, header.loans[&loan].kind);
    assert_eq!(c.recurrent, header.recurrent);
    c.assert_no_holds();
}
#[test]
fn record_identity_and_ownership_ignore_diagnostic_names() {
    let mut p=record_typed("fn f(flag: bool,p: Percent) -> Ticket { let b = if flag { Ticket { value: p } } else { Ticket { value: p } }; let seen = b.value; return b; }");
    check(&p).unwrap();
    let m = crate::mir::lower(&p);
    for r in &mut p.records {
        r.name = "same".into();
    }
    for r in &mut p.ranges {
        r.name = "same".into();
    }
    for f in &mut p.fields {
        f.name = "same".into();
    }
    for v in &mut p.locals {
        v.name = "same".into();
    }
    for v in &mut p.parameters {
        v.name = "same".into();
    }
    p.validate_record_expressions().unwrap();
    check(&p).unwrap();
    assert_eq!(m, crate::mir::lower(&p));
}
fn multiple_typed(body: &str) -> Program {
    record_typed(&format!("record Triple {{ first: Percent, middle: Percent, last: Percent }} fn inspect3(view: &Triple) -> Percent {{ return inspect3(view); }} fn observe(view: &bool,p: Percent) -> Percent {{ return p; }} fn receive3(b: Triple,t: Ticket) {{}} fn hold3(view: &bool,b: Triple) {{}} {body}"))
}
#[test]
fn multi_initializer_prefix_move_and_allocator_effects_roll_back_complete_prepared_state() {
    let p=multiple_typed("fn f(t: Ticket,flag: bool,p: Percent,view: &Percent) -> Triple { return Triple { last: consume(t), first: observe(&flag,p), middle: consume(t) }; }");
    let f = return_function(&p);
    let (e, _) = operand(&f.body[0]);
    let mut c = Checker::new(&p, f);
    let carried = *c.loans.keys().next().unwrap();
    c.recurrent.push(BTreeSet::from([carried]));
    c.recurrent.push(BTreeSet::new());
    add_test_target(&mut c);
    c.loop_scope = Some(LoopScope::new(&c, false));
    c.terminal_return = true; // Actual operand context, not retroactive permission.
    c.loans.get_mut(&carried).unwrap().held = 1; // Prepared enclosing operation protection.
    prepared_expression(&mut c, e);
    let before = c.clone();
    let ExprKind::RecordConstruct { fields, .. } = &e.kind else {
        panic!()
    };
    let mut prefix = c.clone();
    prefix
        .expression(&fields[0].value, Transfer::Return(f.id))
        .unwrap();
    prefix
        .expression(&fields[1].value, Transfer::Return(f.id))
        .unwrap();
    assert_ne!(prefix.states, before.states);
    assert!(prefix.next_loan > before.next_loan);
    assert_eq!(prefix.loans[&carried].held, 1);
    assert!(c
        .expression(e, Transfer::Return(f.id))
        .unwrap_err()
        .message
        .contains("moved value"));
    assert_atomic(&c, &before);
}
#[test]
fn multi_initializers_visit_first_middle_final_and_reverse_written_order() {
    for position in 0..3 {
        let names = ["last", "middle", "first"];
        let entries = names
            .iter()
            .enumerate()
            .map(|(i, n)| format!("{n}: {}", if i == position { "consume(t)" } else { "p" }))
            .collect::<Vec<_>>()
            .join(",");
        let p = multiple_typed(&format!(
            "fn f(t: Ticket,p: Percent) -> Triple {{ return Triple {{ {entries} }}; }}"
        ));
        let f = return_function(&p);
        let (e, _) = operand(&f.body[0]);
        let mut c = Checker::new(&p, f);
        prepared_expression(&mut c, e);
        assert!(c.expression(e, Transfer::Return(f.id)).unwrap().is_none());
        assert!(matches!(
            c.states[&Place::Parameter(f.parameters[0])],
            State::Moved { .. }
        ));
        assert_eq!(c.states.len(), 1); // Whole Ticket only; no field/destination owner.
        assert!(c.handles.is_empty());
        assert!(c.loans.is_empty());
        assert!(p.bindings().is_empty());
    }
}
#[test]
fn multi_construction_failure_never_publishes_destination_or_fields() {
    let p=multiple_typed("fn f(t: Ticket,p: Percent) -> Triple { let predecessor_result = Triple { middle: consume(t), first: p, last: consume(t) }; return predecessor_result; }");
    let f = return_function(&p);
    let ValueStatement::Let {
        local, initializer, ..
    } = &f.body[0]
    else {
        panic!()
    };
    let mut c = Checker::new(&p, f);
    prepared_expression(&mut c, initializer);
    let before = c.clone();
    assert!(c.statement(&f.body[0], f.id, &FutureUses::new()).is_err());
    assert!(!c.states.contains_key(&Place::Local(*local)));
    assert_atomic(&c, &before);
}
#[test]
fn multi_construction_complete_call_prefix_is_rolled_back_by_later_argument() {
    let p=multiple_typed("fn f(t: Ticket,p: Percent) { receive3(Triple { last: consume(t), first: p, middle: p },t); }");
    let f = return_function(&p);
    let (function, args, span) = statement_call(&f.body[0]);
    let mut c = Checker::new(&p, f);
    prepare_call(&mut c, args);
    let before = c.clone();
    let mut prefix = c.clone();
    prefix
        .expression(
            &args[0],
            Transfer::Argument(p.function(function).as_ordinary().unwrap().parameters[0]),
        )
        .unwrap();
    assert_ne!(prefix.states, before.states);
    assert!(c.call_statement(function, args, span).is_err());
    assert_atomic(&c, &before);
}
#[test]
fn multi_construction_preserves_legitimate_receiving_call_hold_until_enclosing_release() {
    let p=multiple_typed("fn f(flag: bool,p: Percent) { hold3(&flag,Triple { last: p, first: observe(&flag,p), middle: p }); }");
    let f = return_function(&p);
    let (function, args, _) = statement_call(&f.body[0]);
    let mut c = Checker::new(&p, f);
    prepare_call(&mut c, args);
    // Reproduce the existing call_arguments receiving hold at the exact boundary.
    let params = &p.function(function).as_ordinary().unwrap().parameters;
    let loan = c
        .expression(&args[0], Transfer::Argument(params[0]))
        .unwrap()
        .unwrap();
    c.loans.get_mut(&loan).unwrap().held += 1;
    let entry = c.clone();
    c.expression(&args[1], Transfer::Argument(params[1]))
        .unwrap();
    assert_eq!(c.loans[&loan].held, 1);
    assert_eq!(c.recurrent, entry.recurrent);
    assert_eq!(c.terminal_return, entry.terminal_return);
    assert_eq!(c.next_loan, entry.next_loan + 1); // Nested observe borrow only.
    c.loans.get_mut(&loan).unwrap().held -= 1;
    c.expire();
    assert!(c.loans.is_empty());
    let mut whole = Checker::new(&p, f);
    prepare_call(&mut whole, args);
    whole.call_arguments(function, args).unwrap();
    whole.assert_no_holds();
    assert!(whole.loans.is_empty());
}
#[test]
fn multi_constructor_kd033_return_transaction_restores_real_entry_on_late_failure() {
    let p=multiple_typed("fn f(t: Ticket,p: Percent,flag: bool) -> Triple { while flag { return Triple { middle: consume(t), first: p, last: consume(t) }; } return Triple { first: consume(t), middle: p, last: p }; }");
    let f = return_function(&p);
    let ValueStatement::While { body, .. } = &f.body[0] else {
        panic!()
    };
    let (e, span) = operand(&body[0]);
    let mut c = Checker::new(&p, f);
    c.loop_scope = Some(LoopScope::new(&c, false));
    c.recurrent.push(BTreeSet::new());
    add_test_target(&mut c);
    prepared_expression(&mut c, e);
    let before = c.clone();
    assert!(c.return_edge(e, f.id, span).is_err());
    assert_atomic(&c, &before);
}
#[test]
fn multi_finite_and_recurrent_visitors_reach_every_written_initializer() {
    let p=multiple_typed("fn f(a: &Percent,b: &Percent,c: &Percent) -> Triple { return Triple { last: read(c), first: read(a), middle: read(b) }; }");
    let f = return_function(&p);
    let (e, _) = operand(&f.body[0]);
    let mut uses = FutureUses::new();
    count_expression(e, &mut uses);
    for id in &f.parameters {
        assert_eq!(uses[&Place::Parameter(*id)], 1);
    }
    assert_eq!(
        reference_uses(&f.body),
        f.parameters
            .iter()
            .map(|id| Place::Parameter(*id))
            .collect()
    );
    let mut c = Checker::new(&p, f);
    let frame = c.loans.keys().copied().collect();
    c.recurrent.push(frame);
    add_test_target(&mut c);
    prepared_expression(&mut c, e);
    let before = c.clone();
    c.expression(e, Transfer::Return(f.id)).unwrap();
    assert_eq!(c.recurrent, before.recurrent);
    assert_eq!(c.handles, before.handles);
    assert_eq!(c.loans.len(), 3);
    c.assert_no_holds();
}
#[test]
fn multi_fields_preserve_recurrent_provenance_through_real_backedge_cleanup() {
    let p=multiple_typed("fn f(flag: bool,p: Percent) -> Triple { let view = &p; while flag { let b = Triple { last: read(view), first: read(view), middle: read(view) }; } return Triple { first: p, middle: p, last: p }; }");
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..1], f.id).unwrap();
    let ValueStatement::While { body, span, .. } = &f.body[1] else {
        panic!()
    };
    let header = pin_body(&mut c, body);
    let loan = *header.loans.keys().next().unwrap();
    c.statements(body, f.id).unwrap();
    assert!(c.loans.contains_key(&loan));
    c.validate_loop_backedge(&header, *span).unwrap();
    assert!(c.same_loop_state(&header));
    assert_eq!(c.recurrent, header.recurrent);
}
#[test]
fn multiple_field_reads_never_create_partial_state_loan_or_provenance() {
    let p=multiple_typed("fn f(t: Triple) -> Triple { let a = t.first; let b = t.middle; let c = t.last; return t; }");
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    let before = c.clone();
    for statement in &f.body[..3] {
        let ValueStatement::Let { initializer, .. } = statement else {
            panic!()
        };
        c.expression(initializer, Transfer::Return(f.id)).unwrap();
    }
    let mut expected = before.clone();
    *expected
        .remaining
        .get_mut(&Place::Parameter(f.parameters[0]))
        .unwrap() -= 3;
    assert_atomic(&c, &expected);
    assert!(c.handles.is_empty());
    assert!(c.loans.is_empty());
    assert_eq!(c.states.len(), 1);
}
#[test]
fn multi_call_failure_restores_real_exclusive_argument_hold_and_allocator() {
    let p=multiple_typed("fn protect(access: &mut Triple,b: Triple) {} fn f(b: Triple,p: Percent) { let mut owned = b; protect(&mut owned,Triple { last: p, first: p, middle: owned.middle }); }");
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..1], f.id).unwrap();
    let (function, args, span) = statement_call(&f.body[1]);
    prepare_call(&mut c, args);
    let before = c.clone();
    let mut prefix = c.clone();
    let parameter = p.function(function).as_ordinary().unwrap().parameters[0];
    let loan = prefix
        .expression(&args[0], Transfer::Argument(parameter))
        .unwrap()
        .unwrap();
    prefix.loans.get_mut(&loan).unwrap().held += 1;
    assert!(prefix.next_loan > before.next_loan);
    assert_eq!(prefix.loans[&loan].kind, BorrowKind::Mutable);
    assert!(c
        .call_statement(function, args, span)
        .unwrap_err()
        .message
        .contains("exclusively borrowed"));
    assert_atomic(&c, &before);
}
#[test]
fn multi_record_identity_and_ownership_are_independent_of_display_spelling() {
    let mut p=multiple_typed("fn f(t: Ticket,p: Percent) -> Triple { return Triple { last: consume(t), first: p, middle: p }; }");
    check(&p).unwrap();
    let m = crate::mir::lower(&p);
    for r in &mut p.records {
        r.name = "display".into();
    }
    for r in &mut p.ranges {
        r.name = "display".into();
    }
    for field in &mut p.fields {
        field.name = format!("display_{}", field.id.0);
    }
    for parameter in &mut p.parameters {
        parameter.name = "display".into();
    }
    p.validate_record_expressions().unwrap();
    check(&p).unwrap();
    assert_eq!(m, crate::mir::lower(&p));
}
#[test]
fn formed_leaf_preserves_complete_state_holds_targets_and_recurrence() {
    let p = multiple_typed("fn f(p: Percent,view: &Percent) -> Percent {return 80;}");
    let f = return_function(&p);
    let (e, _) = operand(&f.body[0]);
    let mut c = Checker::new(&p, f);
    let loan = *c.loans.keys().next().unwrap();
    c.loans.get_mut(&loan).unwrap().held = 2; // Legitimate inherited operation holds.
    c.recurrent.push(BTreeSet::from([loan]));
    c.recurrent.push(BTreeSet::new());
    c.loop_scope = Some(LoopScope::new(&c, false));
    add_test_target(&mut c);
    for terminal in [false, true] {
        c.terminal_return = terminal;
        let entry = c.clone();
        assert_eq!(c.expression(e, Transfer::Return(f.id)).unwrap(), None);
        assert_atomic(&c, &entry);
    }
    let mut finite = FutureUses::new();
    count_expression(e, &mut finite);
    assert!(finite.is_empty());
    assert!(reference_uses(&f.body).is_empty());
}
#[test]
fn formed_initializer_between_real_effects_retains_complete_expression_rollback() {
    let p=multiple_typed("fn f(t: Ticket,flag: bool,view: &Percent) -> Triple {return Triple {last: consume(t),first: observe(&flag,80),middle: consume(t)};}");
    let f = return_function(&p);
    let (e, span) = operand(&f.body[0]);
    let mut c = Checker::new(&p, f);
    let loan = *c.loans.keys().next().unwrap();
    c.recurrent.push(BTreeSet::from([loan]));
    c.recurrent.push(BTreeSet::new());
    c.loans.get_mut(&loan).unwrap().held = 1;
    c.loop_scope = Some(LoopScope::new(&c, false));
    add_test_target(&mut c);
    prepared_expression(&mut c, e);
    let before = c.clone();
    let ExprKind::RecordConstruct { fields, .. } = &e.kind else {
        panic!()
    };
    let mut prefix = c.clone();
    prefix.terminal_return = true;
    prefix
        .expression(&fields[0].value, Transfer::Return(f.id))
        .unwrap();
    prefix
        .expression(&fields[1].value, Transfer::Return(f.id))
        .unwrap();
    assert_ne!(prefix.states, before.states);
    assert!(prefix.next_loan > before.next_loan);
    let mut complete = c.clone();
    complete.terminal_return = true;
    let expression_entry = complete.clone();
    assert!(complete.expression(e, Transfer::Return(f.id)).is_err());
    assert_atomic(&complete, &expression_entry);
    assert!(c.return_edge(e, f.id, span).is_err());
    assert_atomic(&c, &before);
}
#[test]
fn formed_middle_call_argument_does_not_release_receiving_hold() {
    let p=multiple_typed("fn hold(view: &mut bool,p: Percent,flag: bool) {} fn f(flag: bool) {let mut owned=flag; hold(&mut owned,80,owned);}");
    let f = return_function(&p);
    let (function, args, span) = statement_call(&f.body[1]);
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..1], f.id).unwrap();
    prepare_call(&mut c, args);
    let before = c.clone();
    assert!(c
        .call_statement(function, args, span)
        .unwrap_err()
        .message
        .contains("exclusively borrowed"));
    assert_atomic(&c, &before);
}
