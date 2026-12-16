use super::{lower_accounted_with, request, CandidateFault, ExecutionError, STORAGE, WORK};
use crate::{
    ast::BinaryOp,
    execution::native::{
        accounted_machine_callee::{CalleeGate, CalleeValue},
        accounted_machine_next::{NextGate, NextPayload, NextTaskKind},
        accounted_machine_trap::{TrapPhase, TrapRow},
        admit::{admit_accounted, AdmittedAttempt},
        interpreter_ordered_cuts::check_trap,
    },
    hir::{ExprKind, ExprType, FunctionId, ParameterId},
    mir::{Statement, Terminator},
};
use std::fmt::Write;

const TRAP: FunctionId = FunctionId(3);

struct OriginalTrap {
    initial: CalleeValue,
    mutated: CalleeValue,
    rhs: CalleeValue,
    parameter: ParameterId,
    argument: CalleeValue,
    raw: CalleeValue,
    result: TrapPhase,
}

impl OriginalTrap {
    fn derive(admitted: &AdmittedAttempt<'_, '_>) -> Self {
        let executable = admitted.contract().executable;
        let root = executable.function(admitted.attempt().root()).unwrap();
        let body = root.block(root.entry());
        let [Statement::Let {
            local, initializer, ..
        }, Statement::CopyFieldAssign {
            owner,
            record,
            field,
            value: rhs,
            ..
        }] = body.statements()
        else {
            panic!("original trap Let and field assignment");
        };
        assert_eq!(owner, local);
        let ExprKind::Call {
            function: seed,
            arguments,
        } = &initializer.kind
        else {
            panic!("original seed Call");
        };
        assert!(arguments.is_empty());
        let seed = executable.function(*seed).unwrap();
        let Terminator::Return { value } = seed.block(seed.entry()).terminator() else {
            panic!("original seed Return");
        };
        let ExprKind::RecordConstruct {
            record: returned,
            fields,
        } = &value.kind
        else {
            panic!("original seed constructor");
        };
        assert_eq!(returned, record);
        let [first, second] = fields.as_slice() else {
            panic!("original written State fields");
        };
        let written = [first, second].map(|field| {
            let (ExprType::Range(ty), ExprKind::FormedRangeLiteral(value)) =
                (field.value.ty, &field.value.kind)
            else {
                panic!("formed field literal");
            };
            (field.field, ty, *value)
        });
        let (ExprType::Range(word), ExprKind::FormedRangeLiteral(new_x)) = (rhs.ty, &rhs.kind)
        else {
            panic!("formed assignment RHS");
        };
        let mut updated = written;
        let mut matches = updated.iter_mut().filter(|entry| entry.0 == *field);
        let (destination, ty, old_x) = matches.next().expect("exact destination field");
        assert!(matches.next().is_none());
        assert_eq!((*destination, *ty, *old_x, *new_x), (*field, word, 10, 11));
        *old_x = *new_x;

        let Terminator::Return { value: call } = body.terminator() else {
            panic!("original pending root Return");
        };
        let ExprKind::Call {
            function,
            arguments,
        } = &call.kind
        else {
            panic!("original failing step Call");
        };
        let [argument] = arguments.as_slice() else {
            panic!("original step argument");
        };
        let ExprKind::FormedRangeLiteral(argument_value) = argument.kind else {
            panic!("formed step argument");
        };
        let step = executable.function(*function).unwrap();
        let Terminator::Return { value: binary } = step.block(step.entry()).terminator() else {
            panic!("original pending callee Return");
        };
        let ExprKind::Binary {
            op: BinaryOp::Subtract,
            left,
            right,
        } = &binary.kind
        else {
            panic!("original failing Binary");
        };
        let (ExprKind::Parameter(parameter), ExprKind::IntegerLiteral(raw)) =
            (&left.kind, &right.kind)
        else {
            panic!("nominal left and raw signed right");
        };
        for expr in [argument, call, binary, left.as_ref(), right.as_ref()] {
            assert_eq!(
                admitted
                    .contract()
                    .expressions()
                    .iter()
                    .filter(|(original, _)| { std::ptr::eq(expr, *original) })
                    .count(),
                1
            );
        }
        for expr in [argument, call, binary, left.as_ref()] {
            assert_eq!(expr.ty, ExprType::Range(word));
        }
        assert_eq!(right.ty, ExprType::IntegerLiteral);
        let bounds = &executable.program.ranges()[word.0];
        let computed = i128::from(argument_value) - i128::from(*raw);
        assert_eq!((argument_value, *raw, computed), (999, -3, 1002));
        assert!(computed > i128::from(bounds.max));
        Self {
            initial: CalleeValue::Record(*record, written),
            mutated: CalleeValue::Record(*record, updated),
            rhs: CalleeValue::Range(word, *new_x),
            parameter: *parameter,
            argument: CalleeValue::Range(word, argument_value),
            raw: CalleeValue::Raw(*raw),
            result: TrapPhase::RangeTrap {
                range: word,
                min: bounds.min,
                max: bounds.max,
                computed,
            },
        }
    }

    fn check_tail(&self, rows: &[TrapRow]) {
        let write = rows
            .iter()
            .position(|row| row.phase == TrapPhase::MutateField)
            .unwrap();
        let cut = rows[write - 1];
        let update = rows[write];
        assert_eq!(cut.phase, TrapPhase::LookupFieldOwner);
        assert_eq!(cut.task, update.task);
        assert_eq!(cut.before, cut.after);
        assert_eq!(cut.after.record, self.initial);
        assert_eq!(cut.after.machine.held, Some(self.rhs));
        assert_eq!(
            (cut.after.machine.steps, cut.after.machine.storage),
            (10, 1200)
        );
        assert_eq!(
            cut.gate,
            Some(CalleeGate {
                kind: NextGate::Storage,
                prospective: 1200
            })
        );
        assert_eq!(update.after.record, self.mutated);
        assert_eq!(update.after.machine.held, None);
        assert!(
            matches!(update.task.payload, NextPayload::CommitField { frame: 0, local, .. } if local == update.after.local)
        );
        assert!(rows[..write]
            .iter()
            .all(|row| row.after.record == self.initial));
        assert!(rows[write + 1..]
            .iter()
            .all(|row| row.before.record == self.mutated && row.after.record == self.mutated));

        let last = rows.last().unwrap();
        assert_eq!((last.phase, last.gate), (self.result, None));
        assert_eq!(
            (last.before.machine.left_operand, last.before.machine.held),
            (Some(self.argument), Some(self.raw))
        );
        let frame = last.after.frame.unwrap();
        assert_eq!(
            (frame.frame, frame.parameter, frame.parameter_value),
            (2, self.parameter, Some(self.argument))
        );
        let machine = last.after.machine;
        assert_eq!(
            (machine.steps, machine.frame_count, machine.storage),
            (18, 2, 1264)
        );
        let [Some(root_return), Some(callee_return), None, None, None, None] = machine.queue else {
            panic!("exact two abandoned Return continuations");
        };
        assert_eq!(
            (root_return.kind, root_return.frame),
            (NextTaskKind::Return, 0)
        );
        assert_eq!(
            (callee_return.kind, callee_return.frame),
            (NextTaskKind::Return, frame.frame)
        );
        assert_eq!((machine.queue_len, machine.values_len), (2, 0));
        assert_eq!(machine.values, [None; 2]);
        assert_eq!((machine.left_operand, machine.held), (None, None));
        assert!(!last.after.argument_completion);
    }
}

#[test]
fn fixture_roots_trap_preserves_committed_prefix_through_true_range_failure() {
    let retained = request(TRAP);
    let attempt = retained.begin_attempt(WORK, STORAGE).unwrap();
    let admitted = admit_accounted(&attempt).unwrap();
    let original = OriginalTrap::derive(&admitted);
    let mut reached = (false, None);
    let mut receipt = String::new();
    let result = lower_accounted_with(&admitted, |view| match view {
        CandidateFault::TrapTail(rows) => {
            assert!(!reached.0);
            original.check_tail(&rows);
            reached.0 = true;
        }
        CandidateFault::CheckedTrapCuts(ledger) => {
            assert!(reached.0);
            assert!(reached
                .1
                .replace(check_trap(&admitted, ledger, false))
                .is_none());
            assert_eq!(ledger.rows.len(), 52);
            writeln!(receipt, "trap checked cuts begin").unwrap();
            writeln!(
                receipt,
                "ordinal\toperation\tsite\tkind\tbefore\tprospective"
            )
            .unwrap();
            for cut in &ledger.rows {
                writeln!(
                    receipt,
                    "{}\t{}\t{:?}\t{:?}\t{}\t{}",
                    cut.ordinal, cut.operation, cut.site, cut.kind, cut.before, cut.prospective
                )
                .unwrap();
            }
            writeln!(receipt, "trap checked cuts end").unwrap();
        }
        _ => {}
    });
    result.and(reached.1.expect("checked trap ledger")).unwrap();
    drop(admitted);
    attempt.finish_closed().unwrap();
    assert_eq!(retained.attempt_storage_snapshot().0, 0);
    eprint!("{receipt}");
    eprintln!("trap ordinary reconciliation: eight FC6 semantic cases; RangeTrap Word(1002) from Word(999) − Raw(-3), retained State(x=11,left=64), fuel 18, storage 1264");
}

#[test]
fn fixture_roots_trap_rejects_restored_x_after_failure() {
    let retained = request(TRAP);
    let attempt = retained.begin_attempt(WORK, STORAGE).unwrap();
    let admitted = admit_accounted(&attempt).unwrap();
    let original = OriginalTrap::derive(&admitted);
    let mut injected = false;
    let result = lower_accounted_with(&admitted, |view| match view {
        CandidateFault::TrapTail(mut rows) => {
            let last = rows.last_mut().unwrap();
            assert_eq!(
                (last.phase, last.before.record, last.after.record),
                (original.result, original.mutated, original.mutated)
            );
            // Keep the exact terminal operation and arithmetic. Restore only
            // the pre-assignment record, simulating rollback across the trap.
            last.after.record = original.initial;
            injected = true;
        }
        CandidateFault::CheckedTrapCuts(_) => panic!("rollback reached checked trap projection"),
        _ => {}
    });
    assert!(injected);
    let expected = ExecutionError::integrity("N1 original trap Machine tail");
    assert_eq!(result, Err(expected.clone()));
    let remaining = attempt.remaining();
    assert_eq!(
        lower_accounted_with(&admitted, |_| panic!("rejected trap resumed")),
        Err(expected.clone())
    );
    assert_eq!(attempt.remaining(), remaining);
    drop(admitted);
    assert_eq!(attempt.finish_closed(), Err(expected));
    assert_eq!(retained.attempt_storage_snapshot().0, 0);
}
