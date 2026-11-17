//! Validate exact pending interpreter work against original MIR scheduling.

use super::{
    ObservedCut, ObservedCutKind, ObservedOperand, ObservedTask, ObservedTaskKind as Task,
    Original, Owner, Role, Source,
};
use crate::execution::machine::conformance::n1::ObservedEnqueue;
use crate::execution::ExecutionError;
use crate::hir::{ExprKind, Place, TypedExpr};
use crate::lexer::Span;
use crate::mir::{Origin, Statement, Terminator};

const PENDING_LIMIT: usize = 6;

pub(super) const SCRATCH_BYTES: usize =
    std::mem::size_of::<Queue<'_>>() + std::mem::size_of::<Step<'_, '_>>();

pub(super) fn invalid() -> ExecutionError {
    ExecutionError::integrity("N1 interpreter queue custody")
}

struct Queue<'c> {
    cuts: &'c [ObservedCut],
    pushes: &'c [ObservedEnqueue],
    pending: [Option<ObservedEnqueue>; PENDING_LIMIT],
    len: usize,
    capacity: usize,
    task_bytes: usize,
    failed_at: Option<usize>,
    stopped: bool,
    next_frame: u64,
}

struct Step<'c, 's> {
    queue: &'s mut Queue<'c>,
    before: usize,
    after: usize,
    enqueuer: Option<usize>,
    origin: Origin,
    frame: u64,
}

impl Queue<'_> {
    fn cut(
        &mut self,
        predicate: impl FnOnce(ObservedCutKind) -> bool,
    ) -> Result<usize, ExecutionError> {
        let (cut, later) = self.cuts.split_first().ok_or_else(invalid)?;
        if self
            .pushes
            .first()
            .is_some_and(|push| push.record_index <= cut.record_index)
            || cut.task_count != self.len
            || !predicate(cut.kind)
        {
            return Err(invalid());
        }
        self.stopped |= self.failed_at == Some(cut.record_index);
        self.cuts = later;
        Ok(cut.record_index)
    }

    fn pop(&mut self, task: &ObservedTask) -> Result<(), ExecutionError> {
        self.len = self.len.checked_sub(1).ok_or_else(invalid)?;
        let queued = self.pending[self.len].take().ok_or_else(invalid)?;
        if self.stopped
            || queued.record_index != task.enqueued_record
            || queued.record_index >= task.record_index
            || queued.enqueued_by_task_record != task.enqueued_by_task_record
            || queued.frame != task.frame
            || queued.kind != task.kind
            || queued.origin_kind != task.origin_kind
            || queued.origin_span != task.origin_span
            || queued.expression_span != task.expression_span
        {
            return Err(invalid());
        }
        Ok(())
    }
}

impl Step<'_, '_> {
    fn gate(
        &mut self,
        original: &Original<'_, '_, '_>,
        predicate: impl FnOnce(ObservedCutKind) -> bool,
    ) -> Result<(), ExecutionError> {
        if self.queue.stopped {
            return Ok(());
        }
        original.work(1)?;
        let record = self.queue.cut(predicate)?;
        if record <= self.after || record >= self.before {
            return Err(invalid());
        }
        self.after = record;
        Ok(())
    }

    fn push(
        &mut self,
        original: &Original<'_, '_, '_>,
        kind: Task,
        expression: Option<Span>,
    ) -> Result<(), ExecutionError> {
        if self.queue.stopped {
            return Ok(());
        }
        original.work(1)?;
        if self.queue.len == self.queue.capacity {
            let bytes = self.queue.task_bytes;
            self.gate(original, |kind| kind == ObservedCutKind::Storage(bytes))?;
            if self.queue.stopped {
                return Ok(());
            }
            self.queue.capacity = self.queue.capacity.checked_add(1).ok_or_else(invalid)?;
        }
        let (row, later) = self.queue.pushes.split_first().ok_or_else(invalid)?;
        if row.record_index <= self.after
            || row.record_index >= self.before
            || self
                .queue
                .cuts
                .first()
                .is_some_and(|cut| row.record_index >= cut.record_index)
            || row.enqueued_by_task_record != self.enqueuer
            || row.frame != self.frame
            || row.kind != kind
            || row.origin_kind != self.origin.kind
            || row.origin_span != self.origin.span
            || row.expression_span != expression
        {
            return Err(invalid());
        }
        *self
            .queue
            .pending
            .get_mut(self.queue.len)
            .ok_or_else(invalid)? = Some(*row);
        self.queue.len += 1;
        self.after = row.record_index;
        self.queue.pushes = later;
        Ok(())
    }

    fn allocate_frame(&mut self, original: &Original<'_, '_, '_>) -> Result<(), ExecutionError> {
        self.gate(original, |kind| kind == ObservedCutKind::Fuel)?;
        self.gate(original, |kind| kind == ObservedCutKind::Depth)?;
        let task_bytes = self.queue.task_bytes;
        self.gate(
            original,
            |kind| matches!(kind, ObservedCutKind::Storage(bytes) if bytes != task_bytes),
        )?;
        if !self.queue.stopped {
            self.frame = self.queue.next_frame;
            self.queue.next_frame = self.frame.checked_add(1).ok_or_else(invalid)?;
            self.push(original, Task::Drive, None)?;
        }
        Ok(())
    }

    fn ordinal(
        &self,
        original: &Original<'_, '_, '_>,
        expression: &TypedExpr,
    ) -> Result<usize, ExecutionError> {
        let mut found = None;
        for &(source, ordinal) in original.admitted.contract().expressions() {
            original.work(1)?;
            if std::ptr::eq(source, expression) && found.replace(ordinal).is_some() {
                return Err(invalid());
            }
        }
        found.ok_or_else(invalid)
    }

    fn eval(
        &mut self,
        original: &Original<'_, '_, '_>,
        expression: &TypedExpr,
        depth: u64,
    ) -> Result<(), ExecutionError> {
        if self.queue.stopped {
            return Ok(());
        }
        let expression_id = self.ordinal(original, expression)?;
        self.push(
            original,
            Task::Eval {
                expression: expression_id,
                depth,
            },
            Some(expression.span),
        )
    }

    fn drive(
        &mut self,
        original: &Original<'_, '_, '_>,
        owner: Owner,
    ) -> Result<(), ExecutionError> {
        self.gate(original, |kind| kind == ObservedCutKind::Fuel)?;
        if self.queue.stopped {
            return Ok(());
        }
        let Source::Site(site) = owner.source else {
            return Err(invalid());
        };
        let body = original.body(site.function, site.block)?;
        match site.role {
            Role::Statement => {
                self.push(original, Task::Drive, None)?;
                let (place, field, value) = match body.statements().get(site.statement) {
                    Some(Statement::Let {
                        local, initializer, ..
                    }) => {
                        let slot = original.admitted.contract().schedule().machine[3];
                        self.gate(original, |kind| {
                            matches!(kind, ObservedCutKind::Storage(bytes) if bytes == 0 || bytes == slot)
                        })?;
                        (*local, None, initializer)
                    }
                    Some(Statement::CopyFieldAssign {
                        owner,
                        record,
                        field,
                        value,
                        ..
                    }) => (*owner, Some((*record, *field)), value),
                    _ => return Err(invalid()),
                };
                self.push(
                    original,
                    Task::Commit {
                        frame: self.frame,
                        place: Place::Local(place),
                        field,
                    },
                    None,
                )?;
                self.eval(original, value, 1)
            }
            Role::Terminator => match body.terminator() {
                Terminator::Goto { .. } => self.push(original, Task::Drive, None),
                Terminator::Branch {
                    condition,
                    then_target,
                    else_target,
                    ..
                } => {
                    self.push(
                        original,
                        Task::Select {
                            yes: *then_target,
                            no: *else_target,
                        },
                        None,
                    )?;
                    self.eval(original, condition, 1)
                }
                Terminator::Return { value } => {
                    self.push(original, Task::Return, None)?;
                    self.eval(original, value, 1)
                }
                _ => Err(invalid()),
            },
            _ => Err(invalid()),
        }
    }

    fn expression(
        &mut self,
        original: &Original<'_, '_, '_>,
        expression: usize,
        depth: u64,
    ) -> Result<(), ExecutionError> {
        use crate::ast::BinaryOp::{And, Or};
        self.gate(original, |kind| kind == ObservedCutKind::Fuel)?;
        self.gate(original, |kind| matches!(kind, ObservedCutKind::ExpressionDepth(actual) if actual as u64 == depth))?;
        if self.queue.stopped {
            return Ok(());
        }
        let expr = original.expression(expression)?;
        let child_depth = depth.checked_add(1).ok_or_else(invalid)?;
        match &expr.kind {
            ExprKind::Binary {
                op: op @ (And | Or),
                left,
                right,
            } => {
                let right_expression = self.ordinal(original, right)?;
                self.push(
                    original,
                    Task::ShortCircuit {
                        operation: *op,
                        right_expression,
                        depth: child_depth,
                    },
                    Some(expr.span),
                )?;
                self.eval(original, left, child_depth)?;
            }
            ExprKind::Binary { op, left, right } => {
                self.push(
                    original,
                    Task::Binary {
                        operation: *op,
                        ty: expr.ty,
                    },
                    Some(expr.span),
                )?;
                self.eval(original, right, child_depth)?;
                self.eval(original, left, child_depth)?;
            }
            ExprKind::RecordConstruct { record, fields } => {
                let [first, second] = fields.as_slice() else {
                    return Err(invalid());
                };
                let fields = [
                    (first.field, self.ordinal(original, &first.value)?),
                    (second.field, self.ordinal(original, &second.value)?),
                ];
                self.push(
                    original,
                    Task::Record {
                        record: *record,
                        fields,
                    },
                    Some(expr.span),
                )?;
                self.eval(original, &second.value, child_depth)?;
                self.eval(original, &first.value, child_depth)?;
            }
            ExprKind::Call {
                function,
                arguments,
            } => {
                let count = u64::try_from(arguments.len()).map_err(|_| invalid())?;
                self.push(
                    original,
                    Task::Invoke {
                        function: *function,
                        arguments: count,
                        callsite: expr.span,
                    },
                    Some(expr.span),
                )?;
                for argument in arguments.iter().rev() {
                    original.work(1)?;
                    self.eval(original, argument, child_depth)?;
                }
            }
            _ => (),
        }
        Ok(())
    }

    fn selected(
        &mut self,
        original: &Original<'_, '_, '_>,
        owner: Owner,
        task: &ObservedTask,
    ) -> Result<(), ExecutionError> {
        match task.kind {
            Task::Drive => self.drive(original, owner),
            Task::Eval { expression, depth } => self.expression(original, expression, depth),
            Task::Invoke { .. } => self.allocate_frame(original),
            Task::Select { .. } => self.push(original, Task::Drive, None),
            Task::ShortCircuit {
                operation,
                right_expression,
                depth,
            } => {
                use crate::ast::BinaryOp::{And, Or};
                match (operation, task.top_operands[1]) {
                    (And, Some(ObservedOperand::Bool(false)))
                    | (Or, Some(ObservedOperand::Bool(true))) => Ok(()),
                    (And, Some(ObservedOperand::Bool(true)))
                    | (Or, Some(ObservedOperand::Bool(false))) => {
                        self.eval(original, original.expression(right_expression)?, depth)
                    }
                    _ => Err(invalid()),
                }
            }
            Task::Binary { .. } | Task::Record { .. } | Task::Commit { .. } | Task::Return => {
                Ok(())
            }
        }
    }

    // Only non-queue effects may follow scheduling. The mandatory transition
    // delimits a selected action. Root start has separate Start/Final framing.
    fn finish(&mut self, original: &Original<'_, '_, '_>) -> Result<(), ExecutionError> {
        let mut transitioned = false;
        while let Some(cut) = self
            .queue
            .cuts
            .first()
            .filter(|cut| cut.record_index < self.before)
        {
            original.work(1)?;
            let kind = cut.kind;
            if transitioned
                || cut.record_index <= self.after
                || matches!(kind, ObservedCutKind::Start | ObservedCutKind::Final)
                || kind == ObservedCutKind::Storage(self.queue.task_bytes)
                || (self.queue.stopped && kind != ObservedCutKind::Transition)
            {
                return Err(invalid());
            }
            self.after = self.queue.cut(|_| true)?;
            transitioned = kind == ObservedCutKind::Transition;
        }
        if transitioned != self.enqueuer.is_some()
            || self
                .queue
                .pushes
                .first()
                .is_some_and(|push| push.record_index < self.before)
        {
            return Err(invalid());
        }
        Ok(())
    }
}

/// Validate the raw queue prefix without deriving the expected pushes or pop
/// order from capture rows. The prior local validator binds exact snapshots
/// and the selected-task proof binds each source owner and frame cursor.
pub(super) fn validate(
    original: &Original<'_, '_, '_>,
    cuts: &[ObservedCut],
    tasks: &[ObservedTask],
    owners: &[Owner],
    pushes: &[ObservedEnqueue],
    failed_at: Option<usize>,
) -> Result<(), ExecutionError> {
    if owners.len() != tasks.len() {
        return Err(invalid());
    }
    let last = cuts.last().ok_or_else(invalid)?.record_index;
    let mut queue = Queue {
        cuts,
        pushes,
        pending: [None; PENDING_LIMIT],
        len: 0,
        capacity: 0,
        task_bytes: original.admitted.contract().schedule().machine[1],
        failed_at,
        stopped: false,
        next_frame: 0,
    };
    original.work(1)?;
    let first = queue.cut(|kind| kind == ObservedCutKind::Start)?;
    let root = original.entry(original.admitted.contract().entry(), 0)?;
    let mut start = Step {
        queue: &mut queue,
        before: tasks.first().map_or(last, |task| task.record_index),
        after: first,
        enqueuer: None,
        origin: root.origin,
        frame: 0,
    };
    start.allocate_frame(original)?;
    start.finish(original)?;
    for (index, (task, owner)) in tasks.iter().zip(owners).enumerate() {
        original.work(1)?;
        queue.pop(task)?;
        let mut step = Step {
            queue: &mut queue,
            before: tasks.get(index + 1).map_or(last, |next| next.record_index),
            after: task.record_index,
            enqueuer: Some(task.record_index),
            origin: if matches!(task.kind, Task::Invoke { .. }) {
                // The entry's execution owner is the callee. Its queue
                // descriptor still carries the already checked call origin.
                Origin {
                    kind: task.origin_kind,
                    span: task.origin_span,
                }
            } else {
                owner.origin
            },
            frame: task.frame,
        };
        step.selected(original, *owner, task)?;
        step.finish(original)?;
    }
    original.work(1)?;
    queue.cut(|kind| kind == ObservedCutKind::Final)?;
    if !queue.cuts.is_empty() || !queue.pushes.is_empty() || queue.stopped != failed_at.is_some() {
        return Err(invalid());
    }
    Ok(())
}
