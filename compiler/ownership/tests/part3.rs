// Ownership unit test suite (part 3 of 3), included directly into
// crate::ownership::tests so all historical Cargo test identities remain exact.

#[test]
fn formed_first_middle_final_leaves_add_no_finite_or_recurrent_uses() {
    for position in 0..3 {
        let entries = ["last", "first", "middle"]
            .iter()
            .enumerate()
            .map(|(i, n)| format!("{n}: {}", if i == position { "80" } else { "read(view)" }))
            .collect::<Vec<_>>()
            .join(",");
        let p = multiple_typed(&format!(
            "fn f(view: &Percent) -> Triple {{return Triple {{{entries}}};}}"
        ));
        let f = return_function(&p);
        let (e, _) = operand(&f.body[0]);
        let mut uses = FutureUses::new();
        count_expression(e, &mut uses);
        let place = Place::Parameter(f.parameters[0]);
        assert_eq!(uses, FutureUses::from([(place, 2)]));
        assert_eq!(reference_uses(&f.body), BTreeSet::from([place]));
        let mut c = Checker::new(&p, f);
        let loan = c.handles[&place];
        c.recurrent.push(BTreeSet::from([loan]));
        prepared_expression(&mut c, e);
        let before = c.clone();
        c.expression(e, Transfer::Return(f.id)).unwrap();
        assert_eq!(c.loans[&loan].owner, before.loans[&loan].owner);
        assert_eq!(c.handles, before.handles);
        assert_eq!(c.recurrent, before.recurrent);
        assert_eq!(c.next_loan, before.next_loan);
        c.assert_no_holds();
    }
}
#[test]
fn formed_field_complete_expression_and_enclosing_call_restore_prepared_state() {
    let p=multiple_typed("fn f(t: Ticket,flag: bool) {receive3(Triple {last: consume(t),first: observe(&flag,80),middle: 100},t);}");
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
    assert!(prefix.next_loan > before.next_loan);
    assert!(c.call_statement(function, args, span).is_err());
    assert_atomic(&c, &before);
}
#[test]
fn formed_call_arguments_preserve_neighbor_finite_and_recurrent_reference_uses() {
    for position in 0..3 {
        let args = (0..3)
            .map(|i| if i == position { "80" } else { "read(view)" })
            .collect::<Vec<_>>()
            .join(",");
        let p=multiple_typed(&format!("fn tri(a: Percent,b: Percent,c: Percent) -> Percent {{return a;}} fn f(view: &Percent) -> Percent {{return tri({args});}}"));
        let f = return_function(&p);
        let (e, _) = operand(&f.body[0]);
        let place = Place::Parameter(f.parameters[0]);
        let mut finite = FutureUses::new();
        count_expression(e, &mut finite);
        assert_eq!(finite, FutureUses::from([(place, 2)]));
        assert_eq!(reference_uses(&f.body), BTreeSet::from([place]));
        let mut c = Checker::new(&p, f);
        let loan = c.handles[&place];
        c.recurrent.push(BTreeSet::from([loan]));
        prepared_expression(&mut c, e);
        let before = c.clone();
        c.expression(e, Transfer::Return(f.id)).unwrap();
        assert_eq!(c.handles, before.handles);
        assert_eq!(c.recurrent, before.recurrent);
        assert_eq!(c.next_loan, before.next_loan);
        c.assert_no_holds();
    }
}
const FIELD_HELPERS: &str = "fn sample(v: &Ticket) -> Percent { return 80; } fn sample_mut(v: &mut Ticket) -> Percent { return 80; } fn hold(v: &Ticket,p: Percent) -> Percent { return p; } fn join(a: Percent,b: Percent,c: Percent) -> Percent { return a; } fn finish(v: &Ticket) {} fn finish_mut(v: &mut Ticket) {}";
fn field_typed(body: &str) -> Program {
    record_typed(&format!("{FIELD_HELPERS} {body}"))
}
fn field_operation(c: &mut Checker<'_>, s: &ValueStatement) -> OwnershipResult {
    let ValueStatement::CopyFieldAssign {
        owner,
        record,
        field,
        value,
        owner_span,
        span,
        ..
    } = s
    else {
        panic!("field assignment")
    };
    c.copy_field_assign(*owner, *record, *field, value, *owner_span, *span)
}
#[test]
fn field_operation_late_root_failure_restores_exact_prepared_entry() {
    let p = field_typed(
        "fn f(t: Ticket,p: Percent) { let mut owned = t; owned.value = consume(owned); }",
    );
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..1], f.id).unwrap();
    let s = &f.body[1];
    c.remaining = statement_future(s, &FutureUses::new(), &FutureUses::new());
    c.expire();
    // Preserve legitimate enclosing contexts without treating the target as
    // pre-existing at this synthetic inner header.
    c.loop_scope = Some(LoopScope::new(&c, false));
    let ValueStatement::CopyFieldAssign { owner, .. } = s else {
        panic!()
    };
    c.loop_scope
        .as_mut()
        .unwrap()
        .header_places
        .remove(&Place::Local(*owner));
    c.recurrent.push(BTreeSet::new());
    add_test_target(&mut c);
    let before = c.clone();
    assert!(field_operation(&mut c, s)
        .unwrap_err()
        .message
        .contains("moved value"));
    assert_atomic(&c, &before);
    assert!(!c.terminal_return);
    // Invoke without any statement-list wrapper; final availability, not
    // RHS failure, must have caused the rollback of a successful consume.
    let ValueStatement::CopyFieldAssign { value, .. } = s else {
        panic!()
    };
    c.expression(value, Transfer::Local(*owner)).unwrap();
    assert_ne!(c.states, before.states);
}
#[test]
fn field_operation_nested_rhs_failure_restores_prefix_and_allocator() {
    let p=field_typed("fn f(t: Ticket,other: Ticket) { let mut owned = t; owned.value = hold(&owned,duplicate(other,other)); }");
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..1], f.id).unwrap();
    let before = c.clone();
    assert!(field_operation(&mut c, &f.body[1])
        .unwrap_err()
        .message
        .contains("moved value"));
    assert_atomic(&c, &before);
    assert_eq!(c.next_loan, 0);
}
#[test]
fn field_operation_final_shared_and_exclusive_conflicts_restore_successful_rhs_effects() {
    for (borrow, finish) in [("&owned", "finish"), ("&mut owned", "finish_mut")] {
        let p=field_typed(&format!("fn f(t: Ticket,other: Ticket) {{ let mut owned = t; let view = {borrow}; owned.value = consume(other); {finish}(view); }}"));
        let f = return_function(&p);
        let mut c = Checker::new(&p, f);
        c.statements(&f.body[..2], f.id).unwrap();
        let before = c.clone();
        let ValueStatement::CopyFieldAssign {
            owner, value, span, ..
        } = &f.body[2]
        else {
            panic!()
        };
        // Show that the well-typed RHS succeeds and consumes the unrelated
        // owner before the real helper reaches its final conflict check.
        let mut rhs_only = before.clone();
        rhs_only.expression(value, Transfer::Local(*owner)).unwrap();
        assert_ne!(
            rhs_only.states[&Place::Parameter(f.parameters[1])],
            State::Available
        );
        let error = field_operation(&mut c, &f.body[2]).unwrap_err();
        assert_eq!(
            error.message,
            "cannot assign owned.value while it is borrowed"
        );
        assert_eq!(error.span, *span);
        assert!(error.required.contains("field Ticket.value"));
        assert!(error.required.contains("declared named-range type Percent"));
        let kind = if borrow == "&owned" {
            "shared"
        } else {
            "exclusive"
        };
        assert!(error
            .required
            .contains(&format!("active {kind} whole-record loan")));
        let origin = before.loans.values().next().unwrap().span;
        assert_eq!(
            error.known,
            vec![format!(
                "the conflicting borrow began at line {}, column {}",
                origin.line, origin.column
            )]
        );
        assert_atomic(&c, &before);
        assert_eq!(
            c.states[&Place::Parameter(f.parameters[1])],
            State::Available
        );
    }
}
#[test]
fn field_operation_rollback_is_distinct_from_enclosing_list_entry() {
    let p=field_typed("fn f(t: Ticket,other: Ticket) { let mut owned = t; let unused = &owned; owned.value = consume(owned); }");
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..1], f.id).unwrap();
    let broad = c.clone();
    // An earlier statement in this list publishes a handle and advances the
    // loan allocator. Prepared field entry must retain those lawful effects.
    c.statement(&f.body[1], f.id, &FutureUses::new()).unwrap();
    c.remaining = statement_future(&f.body[2], &FutureUses::new(), &FutureUses::new());
    c.expire();
    let prepared = c.clone();
    assert_ne!(prepared.next_loan, broad.next_loan);
    assert!(field_operation(&mut c, &f.body[2]).is_err());
    assert_atomic(&c, &prepared);
    let mut outer = broad.clone();
    assert!(outer
        .statements_with(&f.body[1..], f.id, &FutureUses::new())
        .is_err());
    assert_atomic(&outer, &broad);
}
#[test]
fn field_operation_success_commits_unrelated_move_without_target_transfer_or_field_state() {
    let p = field_typed(
        "fn f(t: Ticket,other: Ticket) { let mut owned = t; owned.value = consume(other); }",
    );
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..1], f.id).unwrap();
    let before = c.clone();
    field_operation(&mut c, &f.body[1]).unwrap();
    let ValueStatement::CopyFieldAssign { owner, .. } = f.body[1] else {
        panic!()
    };
    assert_eq!(c.states[&Place::Local(owner)], State::Available);
    assert_ne!(
        c.states[&Place::Parameter(f.parameters[1])],
        State::Available
    );
    assert_eq!(c.states.len(), before.states.len());
    assert_eq!(c.handles, before.handles);
    assert_eq!(c.loans.len(), before.loans.len());
    assert_eq!(c.next_loan, before.next_loan);
    assert_eq!(
        c.states[&Place::Parameter(f.parameters[0])],
        before.states[&Place::Parameter(f.parameters[0])]
    );
}
#[test]
fn field_operation_success_commits_temporary_loan_allocation_and_last_use_expiry() {
    for rhs in ["sample(&owned)", "sample_mut(&mut owned)"] {
        let p = field_typed(&format!(
            "fn f(t: Ticket) {{ let mut owned = t; owned.value = {rhs}; }}"
        ));
        let f = return_function(&p);
        let mut c = Checker::new(&p, f);
        c.statements(&f.body[..1], f.id).unwrap();
        let before = c.clone();
        field_operation(&mut c, &f.body[1]).unwrap();
        assert_eq!(c.states, before.states);
        assert!(c.handles.is_empty());
        assert!(c.loans.is_empty());
        assert_eq!(c.next_loan, before.next_loan + 1);
    }
    let p = field_typed(
        "fn f(t: Ticket) { let mut owned = t; let view = &owned; owned.value = sample(view); }",
    );
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..2], f.id).unwrap();
    assert_eq!(c.loans.len(), 1);
    let states = c.states.clone();
    let handles = c.handles.clone();
    field_operation(&mut c, &f.body[2]).unwrap();
    assert!(c.loans.is_empty());
    assert_eq!(c.states, states);
    assert_eq!(c.handles, handles);
}
#[test]
fn field_operation_preserves_inherited_holds_recurrence_targets_and_terminal_context() {
    for kind in [BorrowKind::Shared, BorrowKind::Mutable] {
        for protection in ["held", "recurrent"] {
            let p =
                field_typed("fn f(t: Ticket,p: Percent) { let mut owned = t; owned.value = p; }");
            let f = return_function(&p);
            let mut c = Checker::new(&p, f);
            c.statements(&f.body[..1], f.id).unwrap();
            let ValueStatement::CopyFieldAssign { owner, .. } = f.body[1] else {
                panic!()
            };
            let loan = c.add_loan(Some(Place::Local(owner)), kind, f.span);
            if protection == "held" {
                c.loans.get_mut(&loan).unwrap().held = 2;
            }
            c.recurrent.push(if protection == "recurrent" {
                BTreeSet::from([loan])
            } else {
                BTreeSet::new()
            });
            add_test_target(&mut c);
            c.recurrent.push(BTreeSet::new());
            add_test_target(&mut c);
            c.loop_scope = Some(LoopScope::new(&c, false));
            c.terminal_return = true;
            let before = c.clone();
            assert!(field_operation(&mut c, &f.body[1]).is_err());
            assert_atomic(&c, &before);
        }
    }
    // An unrelated inherited operation hold is lawful and not globally balanced away.
    let p = field_typed(
        "fn f(t: Ticket,other: Ticket,p: Percent) { let mut owned = t; owned.value = p; }",
    );
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..1], f.id).unwrap();
    let loan = c.add_loan(
        Some(Place::Parameter(f.parameters[1])),
        BorrowKind::Shared,
        f.span,
    );
    c.loans.get_mut(&loan).unwrap().held = 1;
    let before = c.clone();
    field_operation(&mut c, &f.body[1]).unwrap();
    let mut expected = before;
    *expected
        .remaining
        .get_mut(&Place::Parameter(f.parameters[2]))
        .unwrap() -= 1;
    assert_atomic(&c, &expected);
}
#[test]
fn field_rhs_finite_and_recurrent_visitors_reach_every_nested_child_but_not_target() {
    for position in 0..3 {
        let mut args = ["80", "80", "80"];
        args[position] = "sample(view)";
        let p=field_typed(&format!("fn f(t: Ticket) {{ let mut owned = t; let view = &owned; owned.value = join({}, {}, {}); }}",args[0],args[1],args[2]));
        let f = return_function(&p);
        let s = &f.body[2];
        let view = p.locals[1].id;
        let owner = p.locals[0].id;
        let expected = BTreeMap::from([(Place::Local(view), 1)]);
        assert_eq!(future_uses(std::slice::from_ref(s)), expected);
        assert_eq!(
            reference_uses(std::slice::from_ref(s)),
            BTreeSet::from([Place::Local(view)])
        );
        assert!(!future_uses(std::slice::from_ref(s)).contains_key(&Place::Local(owner)));
        for container in [
            s.clone(),
            ValueStatement::If {
                condition: TypedExpr {
                    kind: ExprKind::BoolLiteral(true),
                    ty: ExprType::Bool,
                    span: f.span,
                },
                then_body: vec![s.clone()],
                else_body: vec![],
                span: f.span,
            },
            ValueStatement::While {
                condition: TypedExpr {
                    kind: ExprKind::BoolLiteral(true),
                    ty: ExprType::Bool,
                    span: f.span,
                },
                body: vec![s.clone()],
                span: f.span,
            },
        ] {
            assert_eq!(
                reference_uses(&[container.clone()]),
                BTreeSet::from([Place::Local(view)])
            );
            assert_eq!(future_uses(&[container]), expected);
        }
    }
}
#[test]
fn field_assignment_metadata_spelling_is_not_semantic_identity() {
    let mut p=field_typed("fn f(t: Ticket) -> Ticket { let mut owned = t; owned.value = sample(&owned); return owned; }");
    check(&p).unwrap();
    let before = crate::mir::lower(&p);
    for l in &mut p.locals {
        l.name = "display".into();
    }
    for r in &mut p.records {
        r.name = "display".into();
    }
    for f in &mut p.fields {
        f.name = "display".into();
    }
    check(&p).unwrap();
    assert_eq!(before, crate::mir::lower(&p));
}
const REFERENCE_FIELD_HELPERS: &str = "record Triple { first: Percent, middle: Percent, last: Percent } fn three(a: Percent,b: Percent,c: Percent) -> Percent { return a; } fn pair(a: Percent,b: Percent) -> Percent { return a; } fn triple(t: Triple) -> Percent { return t.first; } fn duplicate(a: Ticket,b: Ticket) -> Percent { return a.value; } fn receive(a: Percent,b: Percent) {}";
fn reference_typed(body: &str) -> Program {
    typed(&format!("{REFERENCE_FIELD_HELPERS} {body}"))
}
#[test]
fn reference_field_shared_and_exclusive_reads_preserve_identity_permission_holds_and_context() {
    for capability in ["&", "&mut "] {
        let p = reference_typed(&format!(
            "fn f(v: {capability}Ticket) -> Percent {{ return v.value; }}"
        ));
        let f = return_function(&p);
        let (value, _) = operand(&f.body[0]);
        let mut c = Checker::new(&p, f);
        let place = Place::Parameter(f.parameters[0]);
        let loan = c.handles[&place];
        c.loans.get_mut(&loan).unwrap().held = 2;
        c.recurrent.push(BTreeSet::from([loan]));
        add_test_target(&mut c);
        c.loop_scope = Some(LoopScope::new(&c, false));
        c.terminal_return = true;
        let before = c.clone();
        assert!(c
            .expression(value, Transfer::Return(f.id))
            .unwrap()
            .is_none());
        assert_eq!(c.remaining[&place], 0);
        c.remaining = before.remaining.clone();
        assert_atomic(&c, &before); // All other semantic state exactly unchanged.
    }
}
#[test]
fn reference_field_final_use_expires_without_allocating_consuming_or_returning_a_loan() {
    for capability in ["&", "&mut "] {
        let p = reference_typed(&format!(
            "fn f(v: {capability}Ticket) -> Percent {{ return v.value; }}"
        ));
        let f = return_function(&p);
        let (value, _) = operand(&f.body[0]);
        let mut c = Checker::new(&p, f);
        let before = c.clone();
        assert!(c
            .expression(value, Transfer::Return(f.id))
            .unwrap()
            .is_none());
        assert!(c.loans.is_empty());
        assert_eq!(c.states, before.states);
        assert_eq!(c.handles, before.handles);
        assert_eq!(c.next_loan, before.next_loan);
        assert!(!c.terminal_return);
    }
}
#[test]
fn reference_field_invalid_external_lineage_and_same_kind_compatible_loan_remapping_reject_atomically(
) {
    for capability in ["&", "&mut "] {
        let p=reference_typed(&format!("fn f(a: {capability}Ticket,b: {capability}Ticket) -> Percent {{ let seen = a.value; return b.value; }}"));
        let f = return_function(&p);
        let ValueStatement::Let {
            initializer: value, ..
        } = &f.body[0]
        else {
            panic!()
        };
        let original = Checker::new(&p, f);
        let a = Place::Parameter(f.parameters[0]);
        let b = Place::Parameter(f.parameters[1]);
        let loan = original.handles[&a];
        for defect in 0..9 {
            let mut c = original.clone();
            match defect {
                0 => {
                    c.handles.remove(&a);
                }
                1 => {
                    c.loans.remove(&loan);
                }
                2 => {
                    c.handles.insert(a, LoanId(usize::MAX));
                }
                3 => {
                    c.handles.insert(a, c.handles[&b]);
                } // Same record and permission, wrong origin.
                4 => {
                    c.loans.get_mut(&loan).unwrap().kind = if capability == "&" {
                        BorrowKind::Mutable
                    } else {
                        BorrowKind::Shared
                    };
                }
                5 => {
                    c.loans.get_mut(&loan).unwrap().origin =
                        LoanOrigin::ExternalParameter(f.parameters[1]);
                }
                6 => {
                    c.loans.get_mut(&loan).unwrap().owner = Some(b);
                }
                7 => {
                    c.states
                        .insert(a, State::ConditionalMove { span: value.span });
                }
                8 => {
                    let forged = c.loans[&loan].clone();
                    c.loans.insert(LoanId(usize::MAX), forged);
                    c.handles.insert(a, LoanId(usize::MAX));
                }
                _ => unreachable!(),
            }
            let before = c.clone();
            assert!(
                c.expression(value, Transfer::Return(f.id)).is_err(),
                "{capability}, defect {defect}"
            );
            assert_atomic(&c, &before);
        }
        for invalid in [
            Place::Parameter(ParameterId(usize::MAX)),
            Place::Local(LocalId(usize::MAX)),
        ] {
            let mut value = value.clone();
            let ExprKind::CopyReferenceFieldRead { reference, .. } = &mut value.kind else {
                panic!()
            };
            *reference = invalid;
            let mut c = original.clone();
            let before = c.clone();
            assert!(c.expression(&value, Transfer::Return(f.id)).is_err());
            assert_atomic(&c, &before);
        }
    }
}
#[test]
fn reference_field_local_origin_alias_transfer_and_owner_integrity_are_checked() {
    for capability in ["&", "&mut "] {
        let p=reference_typed(&format!("fn f(t: Ticket) -> Percent {{ let mut owned = t; let first = {capability}owned; let alias = first; return alias.value; }}"));
        let f = return_function(&p);
        let (value, _) = operand(&f.body[3]);
        let mut c = Checker::new(&p, f);
        c.statements(&f.body[..3], f.id).unwrap();
        let ExprKind::CopyReferenceFieldRead { reference, .. } = value.kind else {
            panic!()
        };
        let loan = c.handles[&reference];
        let owner = c.loans[&loan].owner.unwrap();
        assert!(c.clone().expression(value, Transfer::Return(f.id)).is_ok());
        for defect in 0..6 {
            let mut broken = c.clone();
            match defect {
                0 => {
                    broken.loans.get_mut(&loan).unwrap().owner =
                        Some(Place::Local(LocalId(usize::MAX)));
                }
                1 => {
                    broken.loans.get_mut(&loan).unwrap().span.end += 1;
                }
                2 => {
                    broken
                        .states
                        .insert(owner, State::ConditionalMove { span: value.span });
                }
                3 => {
                    broken.handles.remove(&Place::Local(LocalId(1)));
                }
                4 => {
                    broken.loans.get_mut(&loan).unwrap().origin =
                        LoanOrigin::ExternalParameter(f.parameters[0]);
                }
                5 => {
                    broken.states.insert(
                        Place::Local(LocalId(1)),
                        if capability == "&" {
                            State::ConditionalMove { span: value.span }
                        } else {
                            State::Available
                        },
                    );
                }
                _ => unreachable!(),
            }
            let before = broken.clone();
            assert!(
                broken.expression(value, Transfer::Return(f.id)).is_err(),
                "{capability}, defect {defect}"
            );
            assert_atomic(&broken, &before);
        }
    }
}
#[test]
fn reference_field_shared_same_owner_wrong_live_borrow_origin_is_not_interchangeable() {
    let p=reference_typed("fn f(t: Ticket) -> Percent { let first = &t; let second = &t; let observed = first.value; return second.value; }");
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..2], f.id).unwrap();
    let ValueStatement::Let {
        initializer: value, ..
    } = &f.body[2]
    else {
        panic!()
    };
    let first = Place::Local(LocalId(0));
    let second = Place::Local(LocalId(1));
    assert_ne!(c.handles[&first], c.handles[&second]);
    assert_eq!(c.loans.len(), 2);
    c.handles.insert(first, c.handles[&second]);
    let before = c.clone();
    assert!(c
        .expression(value, Transfer::Return(f.id))
        .unwrap_err()
        .message
        .contains("lineage"));
    assert_atomic(&c, &before);
}
#[test]
fn reference_field_every_call_and_constructor_position_restores_expired_prefix_at_expression_boundary(
) {
    for container in ["call", "construction"] {
        for position in 0..3 {
            let mut children = ["80", "80", "80"];
            children[position] = "view.value";
            let first = if container == "call" {
                format!("three({})", children.join(","))
            } else {
                format!(
                    "triple(Triple {{last:{},first:{},middle:{}}})",
                    children[0], children[1], children[2]
                )
            };
            let p=reference_typed(&format!("fn f(b: Ticket,t: Ticket) -> Percent {{ let view = &b; return pair({first},duplicate(t,t)); }}"));
            let f = return_function(&p);
            let (value, _) = operand(&f.body[1]);
            let mut c = Checker::new(&p, f);
            c.statements(&f.body[..1], f.id).unwrap();
            prepared_expression(&mut c, value);
            let before = c.clone();
            let ExprKind::Call { arguments, .. } = &value.kind else {
                panic!()
            };
            let place = Place::Local(LocalId(0));
            let loan = c.handles[&place];
            let mut prefix = c.clone();
            assert!(prefix
                .expression(&arguments[0], Transfer::Return(f.id))
                .unwrap()
                .is_none());
            assert!(!prefix.loans.contains_key(&loan));
            assert_eq!(prefix.remaining[&place], 0);
            let mut uses = FutureUses::new();
            count_expression(&arguments[0], &mut uses);
            assert_eq!(uses, FutureUses::from([(place, 1)]));
            assert_eq!(
                reference_uses(&f.body[1..]),
                BTreeSet::from([place, Place::Parameter(f.parameters[1])])
            );
            assert!(c
                .expression(value, Transfer::Return(f.id))
                .unwrap_err()
                .message
                .contains("moved value"));
            assert_atomic(&c, &before);
            // Direct expression transaction, not an enclosing statement list.
        }
    }
}
#[test]
fn reference_field_statement_call_and_return_transactions_restore_their_own_prepared_entries() {
    for returned in [false, true] {
        let body = if returned {
            "return pair(view.value,duplicate(t,t));"
        } else {
            "receive(view.value,duplicate(t,t));"
        };
        let p = reference_typed(&format!(
            "fn f(b: Ticket,t: Ticket){} {{ let view = &b; {body} }}",
            if returned { " -> Percent" } else { "" }
        ));
        let f = return_function(&p);
        let mut c = Checker::new(&p, f);
        c.statements(&f.body[..1], f.id).unwrap();
        if returned {
            let (value, span) = operand(&f.body[1]);
            prepared_expression(&mut c, value);
            let before = c.clone();
            assert!(c.return_edge(value, f.id, span).is_err());
            assert_atomic(&c, &before);
        } else {
            let (function, args, span) = statement_call(&f.body[1]);
            prepare_call(&mut c, args);
            let before = c.clone();
            assert!(c.call_statement(function, args, span).is_err());
            assert_atomic(&c, &before);
        }
    }
}
#[test]
fn reference_field_recurrence_preserves_external_origin_through_real_backedge_validation() {
    for capability in ["&", "&mut "] {
        let p=reference_typed(&format!("fn f(flag: bool,v: {capability}Ticket) -> Percent {{ while flag {{ let seen = v.value; continue; }} return v.value; }}"));
        let f = return_function(&p);
        let mut c = Checker::new(&p, f);
        let ValueStatement::While { body, span, .. } = &f.body[0] else {
            panic!()
        };
        let header = install_continue_target(&mut c, body, future_uses(&f.body[1..]));
        let original = c.clone();
        c.statements_with(body, f.id, &FutureUses::new()).unwrap();
        assert!(c.same_loop_state(&header));
        assert_eq!(c.recurrent, header.recurrent);
        assert_eq!(
            c.loans.values().next().unwrap().origin,
            original.loans.values().next().unwrap().origin
        );
        let mut corrupted = original.clone();
        corrupted.loans.values_mut().next().unwrap().origin =
            LoanOrigin::ExternalParameter(f.parameters[0]);
        assert!(corrupted.validate_loop_backedge(&header, *span).is_err());
    }
}
#[test]
fn reference_field_metadata_spelling_does_not_affect_ownership_or_mir_identity() {
    let mut p=reference_typed("fn f(flag: bool,v: &Ticket) -> Percent { let seen = if flag {v.value} else {v.value}; return seen; }");
    check(&p).unwrap();
    let before = crate::mir::lower(&p);
    for parameter in &mut p.parameters {
        parameter.name = "metadata".into();
    }
    for local in &mut p.locals {
        local.name = "metadata".into();
    }
    for record in &mut p.records {
        record.name = "metadata".into();
    }
    for field in &mut p.fields {
        field.name = "metadata".into();
    }
    check(&p).unwrap();
    let after = crate::mir::lower(&p);
    assert_eq!(before, after);
    // Names do not appear in canonical MIR expression leaves.
    for f in before.functions() {
        f.validate().unwrap();
    }
}
#[test]
fn reference_field_conditional_expression_failure_restores_entry_without_publishing_destination() {
    let p=reference_typed("fn f(flag: bool,b: Ticket,t: Ticket) -> Percent { let view = &b; let chosen = if flag {pair(view.value,duplicate(t,t))} else {view.value}; return chosen; }");
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..1], f.id).unwrap();
    let ValueStatement::Let {
        local, initializer, ..
    } = &f.body[1]
    else {
        panic!()
    };
    prepared_expression(&mut c, initializer);
    let before = c.clone();
    assert!(c.expression(initializer, Transfer::Local(*local)).is_err());
    assert_atomic(&c, &before);
    assert!(!c.handles.contains_key(&Place::Local(*local)));
    assert!(!c.states.contains_key(&Place::Local(*local)));
}
#[test]
fn reference_field_local_lineage_is_checked_before_recurrent_frame_discharge_on_break() {
    let p=reference_typed("fn f(flag: bool,t: Ticket) -> Percent { let view = &t; while flag {let seen = view.value; break;} return view.value; }");
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..1], f.id).unwrap();
    let ValueStatement::While { body, span, .. } = &f.body[1] else {
        panic!()
    };
    install_continue_target(&mut c, body, future_uses(&f.body[2..]));
    let loan = *c.loans.keys().next().unwrap();
    c.loans.get_mut(&loan).unwrap().origin = LoanOrigin::LocalBinding(LocalId(999));
    let before = c.clone();
    assert!(c
        .break_edge(*span)
        .unwrap_err()
        .message
        .contains("integrity"));
    assert_atomic(&c, &before);
}
#[test]
fn reference_field_join_rejects_changed_incoming_origin_before_erasing_evidence() {
    let p = reference_typed("fn f(a: &Ticket,b: &Ticket) -> Percent {return a.value;}");
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    let before = c.clone();
    for side in [0, 1] {
        let mut yes = c.clone();
        let mut no = c.clone();
        let incoming = if side == 0 { &mut yes } else { &mut no };
        let loan = incoming.handles[&Place::Parameter(f.parameters[0])];
        incoming.loans.get_mut(&loan).unwrap().origin =
            LoanOrigin::ExternalParameter(f.parameters[1]);
        assert!(c.join(yes, no, before.remaining.clone(), f.span).is_err());
        assert_atomic(&c, &before);
    }
}
fn join_mapping_fault(side: usize, missing: bool) {
    let p = reference_typed("fn f(a: &Ticket,b: &Ticket) -> Percent {return a.value;}");
    let f = return_function(&p);
    let mut entry = Checker::new(&p, f);
    let before = entry.clone();
    let mut yes = entry.clone();
    let mut no = entry.clone();
    let incoming = if side == 0 { &mut yes } else { &mut no };
    let a = Place::Parameter(f.parameters[0]);
    let b = Place::Parameter(f.parameters[1]);
    if missing {
        incoming.handles.remove(&a);
    } else {
        incoming.handles.insert(a, incoming.handles[&b]);
    }
    assert!(incoming.live_handle(a, f.span).is_err());
    assert!(entry
        .join(yes, no, before.remaining.clone(), f.span)
        .is_err());
    // Rejection precedes publishing entry mappings or discarding candidates.
    assert_atomic(&entry, &before);
}
#[test]
fn join_rejects_then_compatible_live_mapping_substitution() {
    join_mapping_fault(0, false);
}
#[test]
fn join_rejects_else_compatible_live_mapping_substitution() {
    join_mapping_fault(1, false);
}
#[test]
fn join_rejects_missing_then_mapping_before_entry_can_conceal_it() {
    join_mapping_fault(0, true);
}
#[test]
fn join_rejects_missing_else_mapping_before_entry_can_conceal_it() {
    join_mapping_fault(1, true);
}

#[test]
fn join_accepts_one_sided_expiry_without_requiring_dead_historical_handles() {
    let p = reference_typed("fn f(a: &Ticket) -> Percent {return a.value;}");
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    let a = Place::Parameter(f.parameters[0]);
    let id = c.handles[&a];
    let mut yes = c.clone();
    yes.remaining.clear();
    yes.expire();
    assert!(!yes.loans.contains_key(&id));
    let no = c.clone();
    let suffix = c.remaining.clone();
    c.join(yes, no, suffix, f.span).unwrap();
    assert_eq!(c.live_handle(a, f.span).unwrap(), id);
}
fn join_legal_lineage(exclusive: bool) {
    let capability = if exclusive { "&mut " } else { "&" };
    let p = reference_typed(&format!(
        "fn f(v: {capability}Ticket) -> Percent {{let alias = v; return alias.value;}}"
    ));
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..1], f.id).unwrap();
    let alias = Place::Local(LocalId(0));
    let id = c.live_handle(alias, f.span).unwrap();
    if exclusive {
        assert!(matches!(
            c.states[&Place::Parameter(f.parameters[0])],
            State::Moved { .. }
        ));
    }
    let suffix = c.remaining.clone();
    c.join(c.clone(), c.clone(), suffix, f.span).unwrap();
    assert_eq!(c.live_handle(alias, f.span).unwrap(), id);
}
#[test]
fn join_preserves_legitimate_shared_alias() {
    join_legal_lineage(false);
}
#[test]
fn join_preserves_legitimate_exclusive_transfer_from_moved_source() {
    join_legal_lineage(true);
}
#[test]
fn join_preserves_conditional_move_and_branch_local_transfer_cleanup() {
    let p = reference_typed(
        "fn f(v: &mut Ticket) -> Percent {let alias = v; let next = alias; return next.value;}",
    );
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..1], f.id).unwrap();
    let mut yes = c.clone();
    yes.statements(&f.body[1..2], f.id).unwrap();
    let no = c.clone();
    let alias = Place::Local(LocalId(0));
    c.join(yes, no, FutureUses::from([(alias, 1)]), f.span)
        .unwrap();
    assert!(matches!(c.states[&alias], State::ConditionalMove { .. }));
    assert!(c.available(alias, f.span).is_err());
    assert!(!c.handles.contains_key(&Place::Local(LocalId(1))));
    assert_eq!(c.loans.len(), 1);
}

fn loop_lineage_fault(edge: usize, transfer: bool) {
    // There is no outside reference use: discharge would erase the loan.
    let capability = if transfer { "&mut " } else { "&" };
    let p = reference_typed(&format!("fn f(flag: bool,v: {capability}Ticket) -> Percent {{let carried = v; while flag {{let seen = carried.value;}} return 80;}}"));
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..1], f.id).unwrap();
    let ValueStatement::While { body, span, .. } = &f.body[1] else {
        panic!()
    };
    let header = install_continue_target(&mut c, body, FutureUses::new());
    let carried = Place::Local(LocalId(0));
    let id = c.handles[&carried];
    c.remaining.clear();
    c.expire();
    assert!(c.loans.contains_key(&id));
    assert!(c.targets.last().unwrap().exit.loans.is_empty());
    if transfer {
        let State::Moved { transfer, .. } = c
            .states
            .get_mut(&Place::Parameter(f.parameters[1]))
            .unwrap()
        else {
            panic!()
        };
        *transfer = Transfer::Local(LocalId(999));
    } else {
        c.loans.get_mut(&id).unwrap().span = *span;
        assert_ne!(c.loans[&id].span, header.loans[&id].span);
    }
    assert!(c.live_handle(carried, *span).is_err());
    let before = c.clone();
    match edge {
        0 => {
            assert!(c.validate_loop_backedge(&header, *span).is_err());
        }
        1 => {
            assert!(c.continue_edge(*span).is_err());
        }
        2 => {
            assert!(c.break_edge(*span).is_err());
        }
        _ => unreachable!(),
    }
    assert_atomic(&c, &before); // No cleanup, normalization or discharge hid it.
}
#[test]
fn recurrent_backedge_rejects_changed_origin_span() {
    loop_lineage_fault(0, false);
}
#[test]
fn continue_rejects_changed_origin_span() {
    loop_lineage_fault(1, false);
}
#[test]
fn break_rejects_changed_origin_span_before_recurrence_only_discharge() {
    loop_lineage_fault(2, false);
}
#[test]
fn recurrent_backedge_rejects_corrupted_exclusive_transfer_payload() {
    loop_lineage_fault(0, true);
}
#[test]
fn continue_rejects_corrupted_exclusive_transfer_payload() {
    loop_lineage_fault(1, true);
}
#[test]
fn break_rejects_corrupted_exclusive_transfer_before_recurrence_only_discharge() {
    loop_lineage_fault(2, true);
}

fn lawful_carried_lineage(exclusive: bool) {
    let capability = if exclusive { "&mut " } else { "&" };
    let p = reference_typed(&format!("fn f(flag: bool,v: {capability}Ticket) -> Percent {{let carried = v; while flag {{let seen = carried.value;}} return 80;}}"));
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..1], f.id).unwrap();
    let ValueStatement::While { body, span, .. } = &f.body[1] else {
        panic!()
    };
    let header = install_continue_target(&mut c, body, FutureUses::new());
    c.statements_with(body, f.id, &FutureUses::new()).unwrap();
    let carried = Place::Local(LocalId(0));
    let id = c.live_handle(carried, *span).unwrap();
    assert_eq!(c.remaining.get(&carried).copied().unwrap_or(0), 0);
    let mut back = c.clone();
    back.validate_loop_backedge(&header, *span).unwrap();
    let mut next = c.clone();
    assert_eq!(next.continue_edge(*span).unwrap(), Flow::Continue);
    assert_eq!(c.break_edge(*span).unwrap(), Flow::Break);
    assert!(!c.loans.contains_key(&id));
    assert!(c.recurrent.is_empty());
}
#[test]
fn shared_carried_lineage_accepts_backedge_continue_final_use_and_discharge() {
    lawful_carried_lineage(false);
}
#[test]
fn transferred_exclusive_carried_lineage_accepts_backedge_continue_and_discharge() {
    lawful_carried_lineage(true);
}
#[test]
fn initializer_index_borrows_direct_reference_and_unrelated_initializers() {
    let p = typed("fn f(t: Ticket, flag: bool) -> Percent {let other = flag; let view = &t; let predecessor_result = view.value; return predecessor_result;}");
    let f = p.functions()[0].as_ordinary().unwrap();
    let c = Checker::new(&p, f);
    assert!(c.initializers.invalid.is_none());
    assert_eq!(c.initializers.entries.len(), 3);
    for statement in &f.body {
        if let ValueStatement::Let {
            local, initializer, ..
        } = statement
        {
            assert!(std::ptr::eq(
                c.initializers.get(f.id, *local).unwrap(),
                initializer
            ));
        }
    }
    check(&p).unwrap();
}
#[test]
fn initializer_index_covers_then_else_while_and_nested_compositions() {
    let p = typed("fn f(t: Ticket, flag: bool) -> Percent {if flag {let a = &t; while flag {if flag {let b = a; let x = b.value; continue;} else {let c = &t; let y = c.value; break;}}} else {while flag {let d = &t; let z = d.value;}} let e = &t; return e.value;}");
    let f = p.functions()[0].as_ordinary().unwrap();
    let c = Checker::new(&p, f);
    fn inspect(c: &Checker<'_>, body: &[ValueStatement]) -> usize {
        let mut count = 0;
        for statement in body {
            match statement {
                ValueStatement::Let {
                    local, initializer, ..
                } => {
                    assert!(std::ptr::eq(
                        c.initializers.get(c.function, *local).unwrap(),
                        initializer
                    ));
                    count += 1;
                }
                ValueStatement::If {
                    then_body,
                    else_body,
                    ..
                } => {
                    count += inspect(c, then_body) + inspect(c, else_body);
                }
                ValueStatement::While { body, .. } => count += inspect(c, body),
                _ => {}
            }
        }
        count
    }
    assert_eq!(inspect(&c, &f.body), p.locals().len());
    assert_eq!(c.initializers.entries.len(), p.locals().len());
    check(&p).unwrap();
}
#[test]
fn initializer_index_lookup_uses_ids_independent_of_unrelated_order_and_function() {
    for declarations in [
        "let first = flag; let second = flag;",
        "let second = flag; let first = flag;",
    ] {
        let p = typed(&format!("fn f(t: Ticket,flag: bool) -> Percent {{{declarations} let view = &t; return view.value;}} fn g(t: Ticket,flag: bool) -> Percent {{let view = &t; return view.value;}}"));
        for f in p.functions().iter().filter_map(|f| f.as_ordinary()) {
            let c = Checker::new(&p, f);
            assert!(c.initializers.invalid.is_none());
            for local in p.locals() {
                let found = c.initializers.get(f.id, local.id);
                assert_eq!(found.is_some(), local.function == f.id);
                assert!(c
                    .initializers
                    .get(FunctionId(usize::MAX), local.id)
                    .is_none());
            }
        }
        check(&p).unwrap();
    }
}
fn indexed_chain(n: usize, exclusive: bool) -> Program {
    let capability = if exclusive { "&mut " } else { "&" };
    let mut body = format!("fn f(r0: {capability}Ticket) -> Percent {{");
    for i in 1..=n {
        body.push_str(&format!("let r{i} = r{};", i - 1));
    }
    body.push_str(&format!("return r{n}.value;}}"));
    typed(&body)
}
#[test]
fn initializer_index_deep_shared_chain_retains_one_live_authority() {
    let p = indexed_chain(128, false);
    let f = p.functions()[0].as_ordinary().unwrap();
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..128], f.id).unwrap();
    let id = c.handles[&Place::Parameter(f.parameters[0])];
    assert_eq!(c.initializers.entries.len(), 128);
    assert!(c.handles.values().all(|loan| *loan == id));
    assert_eq!(
        c.live_handle(Place::Local(LocalId(127)), f.span).unwrap(),
        id
    );
    check(&p).unwrap();
}
#[test]
fn initializer_index_exclusive_chain_validates_moved_source_edges_live() {
    let p = indexed_chain(64, true);
    let f = p.functions()[0].as_ordinary().unwrap();
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..64], f.id).unwrap();
    let last = Place::Local(LocalId(63));
    let id = c.live_handle(last, f.span).unwrap();
    assert!(matches!(
        c.states[&Place::Parameter(f.parameters[0])],
        State::Moved {
            transfer: Transfer::Local(LocalId(0)),
            ..
        }
    ));
    let mut broken = c.clone();
    let State::Moved { transfer, .. } = broken.states.get_mut(&Place::Local(LocalId(30))).unwrap()
    else {
        panic!()
    };
    *transfer = Transfer::Local(LocalId(999));
    assert!(broken.live_handle(last, f.span).is_err());
    assert_eq!(c.live_handle(last, f.span).unwrap(), id);
    assert!(Rc::ptr_eq(&c.initializers, &broken.initializers));
    check(&p).unwrap();
}
#[test]
fn initializer_index_is_shared_across_snapshots_and_expression_rollback() {
    let p = reference_typed("fn f(b: Ticket,t: Ticket) -> Percent {let view = &b; return pair(view.value,duplicate(t,t));}");
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..1], f.id).unwrap();
    let (value, _) = operand(&f.body[1]);
    prepared_expression(&mut c, value);
    let before = c.clone();
    initializer_probe::reset();
    for _ in 0..100 {
        assert!(Rc::ptr_eq(&c.initializers, &c.clone().initializers));
    }
    assert_eq!(initializer_probe::counts().construction_visits, 0);
    assert!(c.expression(value, Transfer::Return(f.id)).is_err());
    assert_atomic(&c, &before);
    assert!(Rc::ptr_eq(&c.initializers, &before.initializers));
    assert_eq!(initializer_probe::counts().construction_visits, 0);
}
#[test]
fn initializer_index_faults_fail_closed_before_ownership_without_panic() {
    for fault in 0..11 {
        let mut p = typed("fn f(t: Ticket) -> Percent {let view = &t; return view.value;} fn g(t: Ticket) -> Percent {let view = &t; return view.value;}");
        let foreign = p.locals()[1].id;
        match fault {
            0 => {
                let crate::hir::Function::Ordinary(f) = &mut p.functions[0] else {
                    panic!()
                };
                f.body.remove(0);
            }
            1 => {
                let crate::hir::Function::Ordinary(f) = &mut p.functions[0] else {
                    panic!()
                };
                f.body.insert(1, f.body[0].clone());
            }
            2 | 3 => {
                let crate::hir::Function::Ordinary(f) = &mut p.functions[0] else {
                    panic!()
                };
                let ValueStatement::Let { local, .. } = &mut f.body[0] else {
                    panic!()
                };
                *local = if fault == 2 {
                    LocalId(usize::MAX)
                } else {
                    foreign
                };
            }
            4 => p.locals[0].function = FunctionId(1),
            5 => p.locals[0].id = LocalId(999),
            6 => {
                let crate::hir::Function::Ordinary(f) = &mut p.functions[0] else {
                    panic!()
                };
                let ValueStatement::Let { initializer, .. } = &mut f.body[0] else {
                    panic!()
                };
                initializer.ty = ExprType::Bool;
            }
            7 => {
                let mut orphan = p.locals[0].clone();
                orphan.id = LocalId(p.locals.len());
                p.locals.push(orphan);
            }
            8..=10 => {
                let crate::hir::Function::Ordinary(f) = &mut p.functions[0] else {
                    panic!()
                };
                let ValueStatement::Let { initializer, .. } = &mut f.body[0] else {
                    panic!()
                };
                initializer.kind = match fault {
                    8 => ExprKind::Local(LocalId(usize::MAX)),
                    9 => ExprKind::Local(foreign),
                    _ => ExprKind::Parameter(ParameterId(usize::MAX)),
                };
            }
            _ => unreachable!(),
        }
        let f = p.functions()[0].as_ordinary().unwrap();
        let c = Checker::new(&p, f);
        assert!(c.initializers.invalid.is_some(), "fault {fault}");
        assert!(c.initializers.get(f.id, LocalId(0)).is_none());
        let errors = check(&p).unwrap_err();
        assert!(
            errors[0]
                .message
                .contains("canonical local initializer index"),
            "fault {fault}"
        );
    }
}
#[test]
fn initializer_index_missing_entry_never_falls_back_to_body_scan() {
    let p = typed("fn f(t: Ticket) -> Percent {let view = &t; return view.value;}");
    let f = p.functions()[0].as_ordinary().unwrap();
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..1], f.id).unwrap();
    let view = Place::Local(LocalId(0));
    c.live_handle(view, f.span).unwrap();
    // Replace structural metadata only in this injected private fixture.
    c.initializers = Rc::new(Initializers {
        function: f.id,
        entries: BTreeMap::new(),
        arm_bindings: BTreeSet::new(),
        invalid: None,
    });
    initializer_probe::reset();
    assert!(c.live_handle(view, f.span).is_err());
    assert_eq!(initializer_probe::counts().lookups, 1);
    assert_eq!(initializer_probe::counts().construction_visits, 0);
}
#[test]
fn initializer_index_rejects_same_typed_but_malformed_initializer_lineage() {
    let mut p = indexed_chain(2, false);
    let crate::hir::Function::Ordinary(f) = &mut p.functions[0] else {
        panic!()
    };
    let ValueStatement::Let { initializer, .. } = &mut f.body[1] else {
        panic!()
    };
    initializer.kind = ExprKind::Local(LocalId(1)); // Self-cycle, exact ref type.
    let f = p.functions()[0].as_ordinary().unwrap();
    let mut c = Checker::new(&p, f);
    assert!(c.initializers.invalid.is_none()); // Location is sound; lineage is not cached.
    c.handles.insert(
        Place::Local(LocalId(1)),
        c.handles[&Place::Parameter(f.parameters[0])],
    );
    assert!(c.live_handle(Place::Local(LocalId(1)), f.span).is_err());
}
#[test]
fn initializer_index_actual_events_separate_construction_lookup_lineage_and_depth() {
    for n in [0, 1, 10, 25, 50] {
        for family in ["shared", "exclusive", "fanout", "scalar"] {
            let p = if family == "shared" || family == "exclusive" {
                indexed_chain(n, family == "exclusive")
            } else {
                let mut body = if family == "fanout" {
                    "fn f(r0: &Ticket) -> Percent {".to_owned()
                } else {
                    "fn f(r0: Percent) -> Percent {".to_owned()
                };
                for i in 1..=n {
                    body.push_str(&format!(
                        "let r{i} = r{};",
                        if family == "fanout" { 0 } else { i - 1 }
                    ));
                }
                body.push_str(&format!(
                    "return r{n}{};}}",
                    if family == "fanout" { ".value" } else { "" }
                ));
                typed(&body)
            };
            let f = p.functions()[0].as_ordinary().unwrap();
            initializer_probe::reset();
            let mut c = Checker::new(&p, f);
            let construction = initializer_probe::counts();
            assert_eq!(construction.construction_visits, n + 1);
            assert_eq!(construction.lookups, 0);
            assert_eq!(c.initializers.entries.len(), n);
            let snapshot = c.clone();
            assert!(Rc::ptr_eq(&c.initializers, &snapshot.initializers));
            c.body(f).unwrap();
            let actual = initializer_probe::counts();
            let (lookups, calls, depth) = match family {
                "shared" | "exclusive" => (n * (n + 1) / 2, (n + 1) * (n + 2) / 2, n + 1),
                "fanout" => (
                    usize::from(n > 0),
                    n + 1 + usize::from(n > 0),
                    if n > 0 { 2 } else { 1 },
                ),
                _ => (0, 0, 0),
            };
            assert_eq!(actual.construction_visits, n + 1); // No per-ancestor statement scans.
            assert_eq!(
                (actual.lookups, actual.origin_calls, actual.max_depth),
                (lookups, calls, depth),
                "{family} n={n}"
            );
        }
    }
}
fn reference_write(c: &mut Checker<'_>, s: &ValueStatement) -> OwnershipResult {
    let ValueStatement::CopyReferenceFieldAssign {
        reference,
        record,
        field,
        value,
        reference_span,
        span,
        ..
    } = s
    else {
        panic!()
    };
    c.copy_reference_field_assign(*reference, *record, *field, value, *reference_span, *span)
}
fn prepare_reference_write(c: &mut Checker<'_>, s: &ValueStatement) {
    c.remaining = future_uses(std::slice::from_ref(s));
    c.expire();
}
fn assert_reference_write_atomic(c: &Checker<'_>, before: &Checker<'_>) {
    assert_atomic(c, before);
    assert!(Rc::ptr_eq(&c.initializers, &before.initializers));
}
#[test]
fn reference_write_inert_rhs_has_no_intrinsic_transfer_or_allocation_and_only_its_own_hold() {
    let p = field_typed("fn f(v: &mut Ticket) {v.value=80;}");
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    let target = Place::Parameter(f.parameters[0]);
    let id = c.handles[&target];
    c.loans.get_mut(&id).unwrap().held = 2;
    c.recurrent.push(BTreeSet::from([id]));
    add_test_target(&mut c);
    c.loop_scope = Some(LoopScope::new(&c, false));
    c.terminal_return = true;
    prepare_reference_write(&mut c, &f.body[0]);
    let before = c.clone();
    reference_write(&mut c, &f.body[0]).unwrap();
    assert_eq!(c.remaining[&target], 0);
    c.remaining = before.remaining.clone();
    assert_reference_write_atomic(&c, &before);
}
#[test]
fn reference_write_final_use_expires_only_after_complete_write() {
    let p = field_typed("fn f(v: &mut Ticket) {v.value=v.value;}");
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    let before = c.clone();
    let target = Place::Parameter(f.parameters[0]);
    assert_eq!(c.remaining[&target], 2);
    reference_write(&mut c, &f.body[0]).unwrap();
    assert_eq!(c.remaining[&target], 0);
    assert!(c.loans.is_empty());
    assert_eq!(c.handles, before.handles);
    assert_eq!(c.states, before.states);
    assert_eq!(c.next_loan, before.next_loan);
}
#[test]
fn reference_write_success_retains_lawful_temporary_allocator_advancement() {
    for rhs in [
        "sample(&other)",
        "sample_mut(&mut other)",
        "hold(&other,sample(&other))",
    ] {
        let p = field_typed(&format!(
            "fn f(v: &mut Ticket,t: Ticket) {{let mut other=t; v.value={rhs};}}"
        ));
        let f = return_function(&p);
        let mut c = Checker::new(&p, f);
        c.statements(&f.body[..1], f.id).unwrap();
        prepare_reference_write(&mut c, &f.body[1]);
        let before = c.clone();
        reference_write(&mut c, &f.body[1]).unwrap();
        assert!(c.next_loan > before.next_loan);
        assert_eq!(c.states, before.states);
        assert_eq!(c.handles, before.handles);
        assert!(c.loans.is_empty());
        c.assert_no_holds();
    }
}
#[test]
fn reference_write_success_commits_unrelated_owner_transfer() {
    let p = field_typed("fn f(v: &mut Ticket,t: Ticket) {v.value=consume(t);}");
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    let before = c.clone();
    reference_write(&mut c, &f.body[0]).unwrap();
    assert!(matches!(
        c.states[&Place::Parameter(f.parameters[1])],
        State::Moved { .. }
    ));
    assert_eq!(
        c.states[&Place::Parameter(f.parameters[0])],
        State::Available
    );
    assert_eq!(c.next_loan, before.next_loan);
    c.assert_no_holds();
}
#[test]
fn reference_write_late_rhs_failure_restores_prepared_operation_not_list_entry() {
    let p=field_typed("fn fresh() -> Ticket {return fresh();} fn f(flag: bool,v: &mut Ticket) {while flag {let t=fresh(); let other=fresh(); v.value=join(consume(t),sample(&other),duplicate(other,other));}}");
    let f = return_function(&p);
    let ValueStatement::While { body, .. } = &f.body[0] else {
        panic!()
    };
    let s = &body[2];
    let mut c = Checker::new(&p, f);
    install_continue_target(&mut c, body, FutureUses::new());
    c.statements_with(&body[..2], f.id, &future_uses(&body[2..]))
        .unwrap();
    let target = Place::Parameter(f.parameters[1]);
    let id = c.handles[&target];
    assert!(c.loop_scope.is_some());
    assert!(!c.targets.is_empty());
    assert!(!c.recurrent.is_empty());
    c.terminal_return = true;
    prepare_reference_write(&mut c, s);
    let before = c.clone();
    let ValueStatement::CopyReferenceFieldAssign { value, .. } = s else {
        panic!()
    };
    let ExprKind::Call { arguments, .. } = &value.kind else {
        panic!()
    };
    let mut prefix = c.clone();
    prefix.loans.get_mut(&id).unwrap().held += 1;
    prefix
        .expression(&arguments[0], Transfer::WriteThrough(target))
        .unwrap();
    prefix
        .expression(&arguments[1], Transfer::WriteThrough(target))
        .unwrap();
    assert_ne!(prefix.states, before.states);
    assert!(prefix.next_loan > before.next_loan);
    assert!(prefix
        .expression(&arguments[2], Transfer::WriteThrough(target))
        .is_err());
    assert!(reference_write(&mut c, s)
        .unwrap_err()
        .message
        .contains("moved value"));
    assert_reference_write_atomic(&c, &before);
}
#[test]
fn reference_write_successful_rhs_transfer_fails_at_final_gate_and_restores_exact_entry() {
    let p = field_typed("fn f(v: &mut Ticket) {v.value=inspect_mut(v);}");
    let f = return_function(&p);
    let s = &f.body[0];
    let mut c = Checker::new(&p, f);
    prepare_reference_write(&mut c, s);
    let before = c.clone();
    let target = Place::Parameter(f.parameters[0]);
    let id = c.handles[&target];
    let ValueStatement::CopyReferenceFieldAssign { value, .. } = s else {
        panic!()
    };
    // Independently prove that the entire RHS succeeds; failure is final availability.
    let mut rhs = c.clone();
    *rhs.remaining.get_mut(&target).unwrap() -= 1;
    rhs.loans.get_mut(&id).unwrap().held += 1;
    rhs.expression(value, Transfer::WriteThrough(target))
        .unwrap();
    assert!(matches!(rhs.states[&target], State::Moved { .. }));
    assert!(rhs.loans.contains_key(&id));
    assert_eq!(rhs.loans[&id].held, 1);
    assert!(rhs.available(target, value.span).is_err());
    assert!(reference_write(&mut c, s)
        .unwrap_err()
        .message
        .contains("moved value"));
    assert_reference_write_atomic(&c, &before);
}
#[test]
fn reference_write_nested_calls_cannot_expire_or_release_target_retention() {
    let p=field_typed("fn f(t: Ticket,other: Ticket) {let mut owned=t; let v=&mut owned; v.value=hold(&other,join(v.value,sample(&other),owned.value));}");
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..2], f.id).unwrap();
    prepare_reference_write(&mut c, &f.body[2]);
    let before = c.clone();
    assert!(reference_write(&mut c, &f.body[2])
        .unwrap_err()
        .message
        .contains("exclusively borrowed"));
    assert_reference_write_atomic(&c, &before);
    let p=field_typed("fn f(t: Ticket,other: Ticket) {let mut owned=t; let v=&mut owned; v.value=hold(&other,join(v.value,sample(&other),80));}");
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..2], f.id).unwrap();
    let target = Place::Local(p.locals()[1].id);
    let id = c.handles[&target];
    c.loans.get_mut(&id).unwrap().held = 2;
    prepare_reference_write(&mut c, &f.body[2]);
    reference_write(&mut c, &f.body[2]).unwrap();
    assert_eq!(c.loans[&id].held, 2);
}
#[test]
fn reference_write_faults_reject_live_mapping_origin_owner_span_kind_and_availability_atomically() {
    let p = field_typed("fn f(a: &mut Ticket,b: &mut Ticket) {a.value=80; b.value=80;}");
    let f = return_function(&p);
    let c = Checker::new(&p, f);
    let a = Place::Parameter(f.parameters[0]);
    let b = Place::Parameter(f.parameters[1]);
    let id = c.handles[&a];
    for defect in 0..8 {
        let mut broken = c.clone();
        match defect {
            0 => {
                broken.handles.insert(a, broken.handles[&b]);
            }
            1 => {
                broken.handles.remove(&a);
            }
            2 => broken.loans.get_mut(&id).unwrap().span.end += 1,
            3 => {
                broken.loans.get_mut(&id).unwrap().origin =
                    LoanOrigin::ExternalParameter(f.parameters[1])
            }
            4 => broken.loans.get_mut(&id).unwrap().owner = Some(b),
            5 => broken.loans.get_mut(&id).unwrap().kind = BorrowKind::Shared,
            6 => {
                broken
                    .states
                    .insert(a, State::ConditionalMove { span: f.span });
            }
            7 => {
                broken.loans.remove(&id);
            }
            _ => unreachable!(),
        };
        assert!(broken.live_handle(a, f.span).is_err() || broken.available(a, f.span).is_err());
        let before = broken.clone();
        assert!(
            reference_write(&mut broken, &f.body[0]).is_err(),
            "defect {defect}"
        );
        assert_reference_write_atomic(&broken, &before);
    }
}
#[test]
fn reference_write_transferred_recipient_validates_exact_transfer_payload_without_source_availability(
) {
    let p=field_typed("fn f(t: Ticket) {let mut owned=t; let first=&mut owned; let second=first; second.value=80;}");
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    c.statements(&f.body[..3], f.id).unwrap();
    prepare_reference_write(&mut c, &f.body[3]);
    let valid = c.clone();
    assert!(matches!(
        c.states[&Place::Local(p.locals()[1].id)],
        State::Moved { .. }
    ));
    reference_write(&mut c, &f.body[3]).unwrap();
    let mut broken = valid;
    let State::Moved { transfer, .. } = broken
        .states
        .get_mut(&Place::Local(p.locals()[1].id))
        .unwrap()
    else {
        panic!()
    };
    *transfer = Transfer::Local(LocalId(999));
    let before = broken.clone();
    assert!(reference_write(&mut broken, &f.body[3]).is_err());
    assert_reference_write_atomic(&broken, &before);
}
#[test]
fn reference_write_invalid_target_ids_and_field_metadata_reject_without_panic() {
    let p = field_typed("fn f(v: &mut Ticket) {v.value=80;}");
    let f = return_function(&p);
    for defect in 0..5 {
        let mut s = f.body[0].clone();
        let ValueStatement::CopyReferenceFieldAssign {
            reference,
            record,
            field,
            value,
            ..
        } = &mut s
        else {
            panic!()
        };
        match defect {
            0 => *reference = Place::Parameter(ParameterId(usize::MAX)),
            1 => *reference = Place::Local(LocalId(usize::MAX)),
            2 => *record = RecordId(usize::MAX),
            3 => *field = FieldId(usize::MAX),
            4 => value.ty = ExprType::Range(crate::hir::RangeTypeId(usize::MAX)),
            _ => unreachable!(),
        };
        let mut c = Checker::new(&p, f);
        let before = c.clone();
        assert!(reference_write(&mut c, &s).is_err());
        assert_reference_write_atomic(&c, &before);
    }
}
#[test]
fn reference_write_summaries_count_target_and_every_nested_rhs_child() {
    for construction in [false, true] {
        for pos in 0..3 {
            let mut args = ["80", "80", "80"];
            args[pos] = "v.value";
            let rhs = if construction {
                format!(
                    "triple(Triple {{last:{},first:{},middle:{}}})",
                    args[0], args[1], args[2]
                )
            } else {
                format!("three({})", args.join(","))
            };
            let p = reference_typed(&format!("fn f(v: &mut Ticket) {{v.value={rhs};}}"));
            let f = return_function(&p);
            let target = Place::Parameter(f.parameters[0]);
            assert_eq!(future_uses(&f.body), FutureUses::from([(target, 2)]));
            assert_eq!(reference_uses(&f.body), BTreeSet::from([target]));
            let mut c = Checker::new(&p, f);
            let id = c.handles[&target];
            c.recurrent.push(BTreeSet::from([id]));
            let before = c.clone();
            reference_write(&mut c, &f.body[0]).unwrap();
            assert_eq!(c.remaining[&target], 0);
            assert_eq!(c.next_loan, before.next_loan);
            assert_eq!(c.handles, before.handles);
            assert!(c.loans.contains_key(&id));
            c.assert_no_holds();
            assert!(Rc::ptr_eq(&c.initializers, &before.initializers));
        }
    }
}
#[test]
fn reference_write_join_rejects_mapping_substitution_before_write_authorization() {
    let p = field_typed("fn f(a: &mut Ticket,b: &mut Ticket) {a.value=80; b.value=80;}");
    let f = return_function(&p);
    let c = Checker::new(&p, f);
    let a = Place::Parameter(f.parameters[0]);
    let b = Place::Parameter(f.parameters[1]);
    for side in [false, true] {
        let mut entry = c.clone();
        let mut broken = c.clone();
        broken.handles.insert(a, broken.handles[&b]);
        assert!(reference_write(&mut broken, &f.body[0]).is_err());
        let before = entry.clone();
        let (yes, no) = if side {
            (broken, c.clone())
        } else {
            (c.clone(), broken)
        };
        assert!(entry.join(yes, no, c.remaining.clone(), f.span).is_err());
        assert_reference_write_atomic(&entry, &before);
    }
}
#[test]
fn reference_write_recurrent_edges_validate_lineage_before_discharge() {
    let p = field_typed(
        "fn f(flag: bool,v: &mut Ticket) {let carried=v; while flag {carried.value=80;}}",
    );
    let f = return_function(&p);
    let mut entry = Checker::new(&p, f);
    entry.statements(&f.body[..1], f.id).unwrap();
    let ValueStatement::While { body, span, .. } = &f.body[1] else {
        panic!()
    };
    let header = install_continue_target(&mut entry, body, FutureUses::new());
    let carried = Place::Local(p.locals()[0].id);
    let id = entry.handles[&carried];
    for edge in 0..3 {
        for defect in 0..2 {
            let mut c = entry.clone();
            if defect == 0 {
                c.loans.get_mut(&id).unwrap().span.end += 1;
            } else {
                let State::Moved { transfer, .. } = c
                    .states
                    .get_mut(&Place::Parameter(f.parameters[1]))
                    .unwrap()
                else {
                    panic!()
                };
                *transfer = Transfer::Local(LocalId(999));
            }
            let before = c.clone();
            assert!(reference_write(&mut c, &body[0]).is_err());
            assert_reference_write_atomic(&c, &before);
            let result = match edge {
                0 => c.validate_loop_backedge(&header, *span),
                1 => c.continue_edge(*span).map(|_| ()),
                2 => c.break_edge(*span).map(|_| ()),
                _ => unreachable!(),
            };
            assert!(result.is_err());
            assert_reference_write_atomic(&c, &before);
        }
    }
    for edge in 0..3 {
        let mut c = entry.clone();
        prepare_reference_write(&mut c, &body[0]);
        reference_write(&mut c, &body[0]).unwrap();
        assert!(c.loans.contains_key(&id));
        match edge {
            0 => c.validate_loop_backedge(&header, *span).unwrap(),
            1 => {
                c.continue_edge(*span).unwrap();
            }
            2 => {
                c.break_edge(*span).unwrap();
            }
            _ => unreachable!(),
        };
        if edge == 2 {
            assert!(c.loans.is_empty());
        } else {
            assert!(c.loans.contains_key(&id));
        }
        c.assert_no_holds();
    }
}
#[test]
fn reference_write_final_gate_rejects_a_different_live_id_even_with_identical_lineage() {
    let p = field_typed("fn f(v: &mut Ticket) {v.value=80;}");
    let f = return_function(&p);
    let mut c = Checker::new(&p, f);
    let ValueStatement::CopyReferenceFieldAssign {
        reference,
        record,
        reference_span,
        ..
    } = &f.body[0]
    else {
        panic!()
    };
    let original = c.handles[reference];
    c.loans.get_mut(&original).unwrap().held = 1;
    c.validate_reference_write_completion(*reference, *record, original, *reference_span)
        .unwrap();
    let replacement = LoanId(c.next_loan);
    c.next_loan += 1;
    c.loans.insert(replacement, c.loans[&original].clone());
    c.handles.insert(*reference, replacement);
    // The sole active mapping and canonical lineage are valid on their own.
    assert_eq!(
        c.exclusive_record_handle(*reference, *record, *reference_span)
            .unwrap(),
        replacement
    );
    let before = c.clone();
    assert!(c
        .validate_reference_write_completion(*reference, *record, original, *reference_span)
        .is_err());
    assert_reference_write_atomic(&c, &before);
}

// Focused unit regression for Issue #285 ([F-274-2]): verify that
// Checker::arm_on_error validates the newly armed compensation together with
// all currently active compensations in strict LIFO order, rejecting all five
// cross-handler borrow-versus-move and double-move conflict patterns at the
// conflicting on error statement (even when the newer handler is later de-armed
// before an or return or when no or return follows), while preserving sequential
// LIFO re-borrows, sequential de-arming, and L3 transient straight-line borrows.
#[test]
fn issue_285_arm_on_error_rejects_conflicting_active_lifo_compensation_stacks() {
    use crate::{compile_source, FrontendError};

    let header = "
type Val = range 0..100;
type ErrCode = range 1..10;
record Boxed { x: Val }
linear record Guard { id: Val }

function drop_guard(g: Guard) {
    let Guard { id: _id } = g;
}
function drop_with_ref(view: &Boxed, g: Guard) {
    let Guard { id } = g;
    let _sum = view.x + id;
}
function drop_with_mut_ref(view: &mutable Boxed, g: Guard) {
    let Guard { id } = g;
    view.x = id;
}
function drop_with_move(b: Boxed, g: Guard) {
    let Guard { id } = g;
    let _sum = b.x + id;
}
function drop_watching_guard(other: &Guard, g: Guard) {
    let Guard { id } = g;
    let _sum = other.id + id;
}
function mk_val(v: Val) -> Val {
    return v;
}
function fallible_ok() -> Result<success: Val, failure: ErrCode> {
    return Ok(mk_val(1));
}
";

    // Each tuple records (label, function body, conflicting target, earlier target).
    // All five conflict patterns from Issue #285 are tested both when g2 is
    // immediately de-armed with no or return and when followed by an or return.
    let conflict_cases: &[(&str, &str, &str, &str)] = &[
        (
            "case1_named_shared_borrow_in_older_handler_and_move_in_newer_dearmed",
            "function bad() {
    let b = Boxed { x: 1 };
    let view = &b;
    let g1 = Guard { id: 1 };
    on error drop_with_ref(view, g1);
    let g2 = Guard { id: 2 };
    on error drop_with_move(b, g2);
    drop_guard(g2);
    drop_guard(g1);
}",
            "g2",
            "g1",
        ),
        (
            "case1b_named_shared_borrow_in_older_handler_and_move_in_newer_before_or_return",
            "function bad() -> Result<success: Val, failure: ErrCode> {
    let b = Boxed { x: 1 };
    let view = &b;
    let g1 = Guard { id: 1 };
    on error drop_with_ref(view, g1);
    let g2 = Guard { id: 2 };
    on error drop_with_move(b, g2);
    drop_guard(g2);
    let v = fallible_ok() or return;
    drop_guard(g1);
    return Ok(v);
}",
            "g2",
            "g1",
        ),
        (
            "case2_inline_shared_borrow_in_older_handler_and_lifo_move_in_newer",
            "function bad() {
    let b = Boxed { x: 1 };
    let g1 = Guard { id: 1 };
    on error drop_with_ref(&b, g1);
    let g2 = Guard { id: 2 };
    on error drop_with_move(b, g2);
    drop_guard(g2);
    drop_guard(g1);
}",
            "g2",
            "g1",
        ),
        (
            "case3_double_move_of_same_non_copy_local_across_two_active_handlers",
            "function bad() {
    let b = Boxed { x: 1 };
    let g1 = Guard { id: 1 };
    on error drop_with_move(b, g1);
    let g2 = Guard { id: 2 };
    on error drop_with_move(b, g2);
    drop_guard(g2);
    drop_guard(g1);
}",
            "g2",
            "g1",
        ),
        (
            "case4_double_move_of_same_mutable_reference_handle_across_two_active_handlers",
            "function bad() {
    let mutable b = Boxed { x: 1 };
    let r = &mutable b;
    let g1 = Guard { id: 1 };
    on error drop_with_mut_ref(r, g1);
    let g2 = Guard { id: 2 };
    on error drop_with_mut_ref(r, g2);
    drop_guard(g2);
    drop_guard(g1);
}",
            "g2",
            "g1",
        ),
        (
            "case5_older_handler_borrows_newer_linear_guard_consumed_first_in_lifo_order",
            "function bad() {
    let g1 = Guard { id: 1 };
    let g2 = Guard { id: 2 };
    on error drop_watching_guard(&g2, g1);
    on error drop_guard(g2);
    drop_guard(g2);
    drop_guard(g1);
}",
            "g2",
            "g1",
        ),
    ];

    for &(label, body, target_name, earlier_name) in conflict_cases {
        let src = format!("{header}
{body}
");
        let second_on_error_line = src
            .lines()
            .enumerate()
            .filter_map(|(idx, line)| line.trim_start().starts_with("on error ").then_some(idx + 1))
            .nth(1)
            .expect("second on error line");

        let err = compile_source(&src).expect_err(label);
        let rendered = err.to_string();
        assert!(
            !rendered.contains('\x60') && !rendered.contains('*'),
            "{label}: unexpected Markdown formatting in diagnostic: {rendered}"
        );
        let FrontendError::Ownership(diags) = err else {
            panic!("{label}: expected ownership error, got {rendered}");
        };
        assert_eq!(diags.len(), 1, "{label}");
        assert_eq!(
            diags[0].span.line, second_on_error_line,
            "{label}: diagnostic must anchor at conflicting second on error statement"
        );
        let expected_prefix = format!(
            "invalid on error compensation for {target_name}: conflicts with active on error compensation for {earlier_name}:"
        );
        // Case 1 attaches to an active named handle loan at the candidate call site
        // directly ("cannot move b while it is shared-borrowed") or via the cross-handler
        // LIFO simulation prefix; accept either exact ownership rejection anchored at g2.
        assert!(
            diags[0].message.contains(&expected_prefix)
                || diags[0].message.contains(&format!(
                    "invalid on error compensation for {target_name}: cannot move b while it is shared-borrowed"
                )),
            "{label}: unexpected diagnostic message: {}",
            diags[0].message
        );
    }

    // Positive controls:
    // 1. Sequential LIFO shared borrows and sequential LIFO inline &mutable
    //    re-borrows across two active handlers remain valid.
    // 2. De-arming g1 before arming g2 allows g2 to move b by value.
    // 3. Uncaptured L3 transient straight-line &mutable borrows expiring before
    //    or return remain valid alongside stacked compensations.
    let positive_src = format!(
        "{header}
function valid_lifo_reborrows_and_dearming() -> Result<success: Val, failure: ErrCode> {{
    let mutable b = Boxed {{ x: 5 }};
    let transient = &mutable b;
    let g1 = Guard {{ id: 1 }};
    on error drop_with_mut_ref(&mutable b, g1);
    let g2 = Guard {{ id: 2 }};
    on error drop_with_mut_ref(&mutable b, g2);
    transient.x = 9;
    let step = fallible_ok() or return;
    drop_guard(g2);
    drop_guard(g1);

    let b2 = Boxed {{ x: 7 }};
    let g3 = Guard {{ id: 3 }};
    on error drop_with_ref(&b2, g3);
    drop_guard(g3);
    let g4 = Guard {{ id: 4 }};
    on error drop_with_move(b2, g4);
    drop_guard(g4);
    return Ok(step);
}}
"
    );
    compile_source(&positive_src).expect("sequential LIFO re-borrows and de-arming must pass");
}

// Focused unit regression for Issue #288 ([F-274-5]): verify that reusing a
// record after let Record { ... } = value reports record-destructuring transfer
// provenance naming the record type rather than leaking an internal _destructure
// carrier local, and never collides with a user-declared _destructure local.
#[test]
fn issue_288_record_destructure_use_after_move_names_record_and_isolates_user_destructure_local() {
    use crate::{compile_source, FrontendError};

    let cases: &[(&str, &str, &str)] = &[
        (
            "plain_record_use_after_destructure",
            "
type Val = range 0..10;
record Pair { a: Val, b: Val }
function consume(p: Pair) -> Val { return p.a; }
function bad(p: Pair) -> Val {
    let Pair { a, b } = p;
    return a + b + consume(p);
}
",
            "p was previously moved by record destructuring of Pair at line 6, column 25",
        ),
        (
            "linear_record_with_user_defined_destructure_local_in_scope",
            "
type Val = range 0..10;
linear record Token { id: Val }
function bad(t: Token, other: Token) -> Val {
    let _destructure = other;
    let Token { id } = t;
    let Token { id: _other_id } = _destructure;
    let Token { id: second } = t;
    return id + second;
}
",
            "t was previously moved by record destructuring of Token at line 6, column 24",
        ),
    ];

    for &(label, src, expected_known) in cases {
        let err = compile_source(src).expect_err(label);
        let rendered = err.to_string();
        assert!(
            !rendered.contains('\x60') && !rendered.contains('*'),
            "{label}: unexpected Markdown formatting: {rendered}"
        );
        assert!(
            !rendered.contains("into local _destructure"),
            "{label}: leaked internal _destructure local name: {rendered}"
        );
        let FrontendError::Ownership(diags) = err else {
            panic!("{label}: expected ownership error, got {rendered}");
        };
        assert_eq!(diags.len(), 1, "{label}");
        assert_eq!(
            diags[0].required,
            "a non-Copy value cannot be reused after record destructuring; use its unpacked field bindings",
            "{label}"
        );
        assert!(
            diags[0].known.iter().any(|k| k == expected_known),
            "{label}: expected '{expected_known}' in {:?}",
            diags[0].known
        );
    }

    // Control: an actual ordinary user binding named _destructure still reports
    // "into local _destructure" honestly when the user moved into that variable.
    let ordinary_user_local = "
type Val = range 0..10;
record Pair { a: Val }
function consume(p: Pair) -> Val { return p.a; }
function user_move(p: Pair) -> Val {
    let _destructure = p;
    return _destructure.a + consume(p);
}
";
    let FrontendError::Ownership(user_diags) =
        compile_source(ordinary_user_local).expect_err("ordinary move into _destructure")
    else {
        panic!("expected ownership error on ordinary user _destructure move");
    };
    assert!(user_diags[0]
        .known
        .iter()
        .any(|k| k.contains("p was previously moved into local _destructure")));
}
