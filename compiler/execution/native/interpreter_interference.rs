//! Abstract lifetimes for the no-Let interpreter closures.

use super::interference_graph::{self, Change, Generation, Key, Relation};
use super::interference_sites::key;
use super::{
    ObservedCutKind as Cut, ObservedTask, ObservedTaskKind as Task, ObservedTerminal, Original,
    PhysicalEvidence, PhysicalKind, ProjectionBudget,
};
use crate::execution::ExecutionError;
use crate::hir::{ExprKind, FunctionId};
use crate::mir::Terminator;

fn invalid() -> ExecutionError {
    ExecutionError::integrity("N1 no-Let interference source")
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Drive(FunctionId),
    Eval(usize),
    Enter(FunctionId, Key),
    Short(Key),
    Binary(Key),
    Return(FunctionId),
}

fn schedule(
    original: &Original<'_, '_, '_>,
    budget: &mut ProjectionBudget,
) -> Result<Vec<Step>, ExecutionError> {
    let root = original.admitted.contract().entry();
    let executable = original.admitted.contract().executable;
    let entry = executable.function_with_work(root, || original.work(1))?;
    let body = original.body(root, entry.entry())?;
    let Terminator::Return { value } = body.terminator() else {
        return Err(invalid());
    };
    if !body.statements().is_empty() {
        return Err(invalid());
    }
    let ExprKind::Binary { op, left, right } = &value.kind else {
        return Err(invalid());
    };
    let mut steps = budget.buffer(9)?;
    let ordinal = original.expression_ordinal(value)?;
    let lhs = original.expression_ordinal(left)?;
    let parent_key = key(original.site(original.ordinal(ordinal)?, 0)?, 0);
    steps.extend([Step::Drive(root), Step::Eval(ordinal), Step::Eval(lhs)]);
    match (root, op, &left.kind) {
        (FunctionId(4), crate::ast::BinaryOp::And, ExprKind::BoolLiteral(false)) => {
            steps.extend([Step::Short(parent_key), Step::Return(root)]);
        }
        (
            FunctionId(6),
            crate::ast::BinaryOp::Subtract,
            ExprKind::Call {
                function,
                arguments,
            },
        ) if arguments.is_empty() => {
            let callee = executable.function_with_work(*function, || original.work(1))?;
            let body = original.body(*function, callee.entry())?;
            let Terminator::Return { value: operand } = body.terminator() else {
                return Err(invalid());
            };
            if !body.statements().is_empty()
                || !matches!(&operand.kind, ExprKind::FormedRangeLiteral(_))
                || !matches!(&right.kind, ExprKind::IntegerLiteral(_))
            {
                return Err(invalid());
            }
            let call = key(original.site(original.ordinal(lhs)?, 0)?, 0);
            steps.extend([
                Step::Enter(*function, call),
                Step::Drive(*function),
                Step::Eval(original.expression_ordinal(operand)?),
                Step::Return(*function),
                Step::Eval(original.expression_ordinal(right)?),
                Step::Binary(parent_key),
            ]);
        }
        _ => return Err(invalid()),
    }
    original.work(steps.len())?;
    Ok(steps)
}

fn require_step(task: &ObservedTask, step: Step) -> Result<(), ExecutionError> {
    let matches = match (task.kind, step) {
        (Task::Drive, Step::Drive(function)) | (Task::Return, Step::Return(function)) => {
            task.function == function
        }
        (Task::Eval { expression, .. }, Step::Eval(expected)) => expression == expected,
        (
            Task::Invoke {
                function,
                arguments: 0,
                ..
            },
            Step::Enter(expected, _),
        ) => function == expected,
        (Task::ShortCircuit { .. }, Step::Short(_)) | (Task::Binary { .. }, Step::Binary(_)) => {
            true
        }
        _ => false,
    };
    if matches {
        Ok(())
    } else {
        Err(invalid())
    }
}

struct Lifetime {
    operands: [Option<Generation>; 2],
    hold: Option<Generation>,
    delivery: Option<Generation>,
    widened: Option<Generation>,
}

impl Lifetime {
    fn put(&mut self, index: usize, generation: Generation) -> Result<(), ExecutionError> {
        let cell = self.operands.get_mut(index).ok_or_else(invalid)?;
        if cell.is_some() {
            return Err(invalid());
        }
        *cell = Some(generation);
        Ok(())
    }

    fn take(&mut self, index: usize) -> Result<Generation, ExecutionError> {
        self.operands
            .get_mut(index)
            .and_then(Option::take)
            .ok_or_else(invalid)
    }
}

fn generation(task: &ObservedTask, site: Key) -> Generation {
    Generation {
        site,
        frame: task.frame,
        selected: task.record_index,
        incarnation: 1,
    }
}

fn apply(
    original: &Original<'_, '_, '_>,
    task: &ObservedTask,
    step: Step,
    cuts: &[super::ObservedCut],
    (lifetime, changes): (&mut Lifetime, &mut Vec<Change>),
    (denied, published): (bool, bool),
) -> Result<(), ExecutionError> {
    original.work(1)?;
    if changes.capacity().saturating_sub(changes.len()) < 4 {
        return Err(invalid());
    }
    match step {
        Step::Drive(_) => (),
        Step::Eval(ordinal) if published => {
            let site = key(original.site(original.ordinal(ordinal)?, 0)?, 0);
            let value = generation(task, site);
            lifetime.put(task.operand_count, value)?;
            changes.push(Change::Begin(value));
        }
        Step::Eval(_) => (),
        Step::Enter(function, site) if !denied => {
            // Successful folded frame cut and the authenticated activation.
            if cuts.last().map(|c| c.frame_count) != Some(2)
                || function == original.admitted.contract().entry()
            {
                return Err(invalid());
            }
            let hold = Generation {
                incarnation: 0,
                ..generation(task, site)
            };
            if lifetime.hold.replace(hold).is_some() {
                return Err(invalid());
            }
            changes.push(Change::Begin(hold));
        }
        Step::Enter(..) => (),
        Step::Short(site) => {
            let left = lifetime.take(0)?;
            // The short-circuit consumes the original control before its
            // own result publication. A failed publication adds no result.
            changes.push(Change::End(left));
            if published {
                let value = generation(task, site);
                changes.push(Change::Begin(value));
                lifetime.put(0, value)?;
            }
        }
        Step::Binary(site) => {
            if denied || published {
                return Err(invalid());
            }
            let right = lifetime.take(1)?;
            let left = lifetime.take(0)?;
            let trap = generation(task, Key { subsite: 1, ..site });
            // At trap publication both operands still participate in
            // custody. Their vacancies follow the widened reservation.
            changes.extend([Change::Begin(trap), Change::End(right), Change::End(left)]);
            lifetime.widened = Some(trap);
        }
        Step::Return(function) if published => {
            let source = lifetime.take(0)?;
            if function == original.admitted.contract().entry() {
                let result = generation(task, key(original.drive(task, 0)?, 0));
                changes.push(Change::Begin(result));
                lifetime.delivery = Some(result);
            } else {
                let hold = lifetime.hold.take().ok_or_else(invalid)?;
                let result = Generation {
                    selected: task.record_index,
                    incarnation: 1,
                    ..hold
                };
                changes.push(Change::Convert(hold, result));
                lifetime.put(0, result)?;
            }
            // Scalar Copy retains the source through result reservation
            // and transfer, including when the physical Pop was earlier.
            changes.push(Change::End(source));
        }
        Step::Return(_) => (),
    }
    Ok(())
}

pub(super) fn check(
    original: &Original<'_, '_, '_>,
    evidence: PhysicalEvidence<'_>,
    terminal: &ObservedTerminal<'_, '_, '_, '_>,
    budget: &mut ProjectionBudget,
    controls: bool,
) -> Result<Relation, ExecutionError> {
    let expected = schedule(original, budget)?;
    let tasks = evidence.projection.tasks;
    let complete = matches!(terminal.primary_tag, 2 | 3);
    if (complete && expected.len() != tasks.len()) || tasks.len() > expected.len() {
        return Err(invalid());
    }
    let mut cuts = evidence.projection.cuts;
    let mut events = evidence.physical;
    let mut changes = budget.buffer(4 * expected.len() + 4)?;
    budget.charge((
        0,
        std::mem::size_of::<Lifetime>() + std::mem::size_of::<[Generation; 6]>(),
    ))?;
    let mut lifetime = Lifetime {
        operands: [None; 2],
        hold: None,
        delivery: None,
        widened: None,
    };
    let mut stopped_at = None;
    let denied = terminal.failed_cut.map(|cut| cut.record_index);
    for (position, (&step, task)) in expected.iter().zip(tasks).enumerate() {
        original.work(1)?;
        require_step(task, step)?;
        let until = tasks
            .get(position + 1)
            .map_or(terminal.final_cut.record_index, |next| next.record_index);
        let cut_end = cuts.iter().take_while(|c| c.record_index < until).count();
        let event_end = events.iter().take_while(|e| e.index < until).count();
        original.work(cut_end + event_end + 2)?;
        let (cut_window, tail) = cuts.split_at(cut_end);
        cuts = tail;
        let (raw, tail) = events.split_at(event_end);
        events = tail;
        let failed = denied.is_some_and(|at| task.record_index < at && at < until);
        if stopped_at.is_some() || (failed && position + 1 != tasks.len()) {
            return Err(invalid());
        }
        if failed {
            stopped_at = denied;
        }
        let count = raw
            .iter()
            .filter(|event| matches!(event.kind, PhysicalKind::Push(_)))
            .count();
        let expects_publication = match step {
            Step::Eval(ordinal) => !matches!(
                original.expression(ordinal)?.kind,
                ExprKind::Binary { .. } | ExprKind::Call { .. }
            ),
            Step::Return(_) | Step::Short(_) => true,
            _ => false,
        };
        if count != usize::from(expects_publication && !failed)
            || matches!(step, Step::Binary(_)) && terminal.primary_tag != 3
            || cut_window.last().map(|cut| cut.kind) != Some(Cut::Transition)
        {
            return Err(invalid());
        }
        apply(
            original,
            task,
            step,
            cut_window,
            (&mut lifetime, &mut changes),
            (failed, count == 1),
        )?;
    }
    if !events.is_empty()
        || (!tasks.is_empty() && stopped_at != denied)
        || (complete && (lifetime.hold.is_some() || lifetime.operands != [None; 2]))
        || (terminal.primary_tag == 2) != lifetime.delivery.is_some()
        || (terminal.primary_tag == 3) != lifetime.widened.is_some()
    {
        return Err(invalid());
    }
    let mut retained = budget.buffer(5)?;
    retained.extend(lifetime.operands.into_iter().flatten());
    retained.extend(lifetime.hold);
    retained.extend(lifetime.delivery);
    retained.extend(lifetime.widened);
    original.work(retained.len())?;
    interference_graph::check(original, budget, &changes, &retained, controls)
}
