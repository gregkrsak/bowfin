//! Reconcile original compute and trap cut ledgers with independently selected
//! interpreter work. Observation remains a diagnostic input, not an N1 view.

use super::super::{
    contract::{self, Role, Site},
    machine::conformance::{
        n1::{
            FinalSlotValue, ObservedCut, ObservedCutKind, ObservedEnqueue, ObservedOperand,
            ObservedPrimary, ObservedPublication, ObservedTask, ObservedTaskKind, ObservedTerminal,
            PhysicalEvent, PhysicalImage, PhysicalKind, SyntheticBoundCapture,
            SyntheticCaptureGuard,
        },
        Session,
    },
    ErrorKind, ExecutionError, ExecutionLimits, RuntimeValue,
};
use super::{
    accounted_compute_cut_ledger::{ComputeCut, CutSite, CUTS},
    accounted_machine_next::NextGate,
    accounted_trap_cut_ledger::{TrapCutLedger, TrapCutSite},
    admit::AdmittedAttempt,
    carrier::NonceIssuer,
    fixture_test::{Boundary, Case, FixtureApproval},
    interpreter_capture_fit,
};
use crate::{
    ast::BinaryOp,
    hir::{ExprKind, ExprType, FunctionId, Place, TypedExpr},
    lexer::Span,
    mir::{BasicBlock, BasicBlockId, Origin, OriginKind, Statement, Terminator},
};

#[path = "interpreter_queue_custody.rs"]
mod queue_custody;

#[path = "compute_seed_failures.rs"]
mod compute_seed_failures;

#[path = "interpreter_compute_recurrence.rs"]
mod compute_recurrence;

#[path = "compute_loop_observations.rs"]
mod compute_loop_observations;

#[path = "interpreter_record_custody.rs"]
mod record_custody;

#[path = "interpreter_operand_custody.rs"]
mod operand_custody;

#[path = "interpreter_call_holds.rs"]
mod call_holds;

#[path = "interpreter_fa10.rs"]
mod fa10;

#[path = "interpreter_fa9.rs"]
mod fa9;

#[path = "interpreter_interference.rs"]
mod interference;
#[path = "interpreter_interference_graph.rs"]
mod interference_graph;
#[path = "interpreter_interference_short.rs"]
mod interference_short;
#[path = "interpreter_interference_sites.rs"]
mod interference_sites;

#[path = "interpreter_invocation.rs"]
mod invocation;
#[path = "interpreter_invocation_locals.rs"]
mod invocation_locals;
#[path = "interpreter_invocation_values.rs"]
mod invocation_values;

const ROOT: FunctionId = FunctionId(2);
const TRAP: FunctionId = FunctionId(3);
const REACHES: u32 = 1_675;
const SELECTED_TASKS: usize = 2_382;
// Each Eval that produces a value publishes once, except that a Call's
// value is published by its callee's distinct Return.
const PUBLICATIONS: usize = 1_093;

fn mismatch() -> ExecutionError {
    ExecutionError::integrity("N1 interpreter cut evidence")
}

fn tag(kind: OriginKind) -> Result<u32, ExecutionError> {
    match kind {
        OriginKind::FunctionBoundary => Ok(1),
        OriginKind::Statement => Ok(2),
        OriginKind::If => Ok(3),
        OriginKind::While => Ok(4),
        _ => Err(mismatch()),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Source {
    Entry(FunctionId),
    Site(Site),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Owner {
    source: Source,
    operation: u32,
    occurrence: u32,
    origin: Origin,
    expression: Option<Span>,
}

struct Original<'b, 'a, 's> {
    admitted: &'b AdmittedAttempt<'a, 's>,
    expression_positions: [usize; 64],
}

impl<'b, 'a, 's> Original<'b, 'a, 's> {
    fn new(admitted: &'b AdmittedAttempt<'a, 's>) -> Result<Self, ExecutionError> {
        let mut original = Self {
            admitted,
            expression_positions: [usize::MAX; 64],
        };
        // The admitted Contract is immutable for all of these invocation
        // checks. Validate exact lookup uniqueness once before using its index.
        let expressions = admitted.contract().expressions();
        for (position, &(expression, ordinal)) in expressions.iter().enumerate() {
            let site = original.ordinal(ordinal)?;
            if site.role != Role::Expression || site.origin != expression.span {
                return Err(mismatch());
            }
            for &(prior, _) in &expressions[..position] {
                original.work(1)?;
                if std::ptr::eq(prior, expression) {
                    return Err(mismatch());
                }
            }
            let indexed = original
                .expression_positions
                .get_mut(ordinal)
                .ok_or_else(mismatch)?;
            if std::mem::replace(indexed, position) != usize::MAX {
                return Err(mismatch());
            }
        }
        let sites = admitted.contract().sites();
        for (index, site) in sites.iter().enumerate() {
            original.work(1)?;
            if site.ordinal != index {
                return Err(mismatch());
            }
            if site.role != Role::Expression {
                for prior in &sites[..index] {
                    original.work(1)?;
                    if (prior.function, prior.block, prior.statement, prior.role)
                        == (site.function, site.block, site.statement, site.role)
                    {
                        return Err(mismatch());
                    }
                }
            } else if original
                .expression_positions
                .get(index)
                .copied()
                .unwrap_or(usize::MAX)
                == usize::MAX
            {
                return Err(mismatch());
            }
        }
        Ok(original)
    }

    fn expression_ordinal(&self, expression: &TypedExpr) -> Result<usize, ExecutionError> {
        for &(source, ordinal) in self.admitted.contract().expressions() {
            self.work(1)?;
            if std::ptr::eq(source, expression) {
                return Ok(ordinal);
            }
        }
        Err(mismatch())
    }

    fn work(&self, amount: usize) -> Result<(), ExecutionError> {
        self.admitted.attempt().work(amount)
    }

    fn body(
        &self,
        function: FunctionId,
        block: BasicBlockId,
    ) -> Result<&'a BasicBlock, ExecutionError> {
        let executable = self.admitted.contract().executable;
        let function = executable.function_with_work(function, || self.work(1))?;
        if block.0 >= function.blocks().len() {
            return Err(mismatch());
        }
        self.work(1)?;
        Ok(function.block(block))
    }

    fn function_position(&self, function: FunctionId) -> Result<usize, ExecutionError> {
        let mut found = None;
        for (index, candidate) in self.admitted.contract().functions().iter().enumerate() {
            self.work(1)?;
            if *candidate == function && found.replace(index).is_some() {
                return Err(mismatch());
            }
        }
        found.ok_or_else(mismatch)
    }

    fn entry(&self, function: FunctionId, occurrence: u32) -> Result<Owner, ExecutionError> {
        let contract = self.admitted.contract();
        let position = self.function_position(function)?;
        let mut first = None;
        for site in contract.sites() {
            self.work(1)?;
            if site.function == function {
                first = Some(site.ordinal);
                break;
            }
        }
        let ordinal = first.ok_or_else(mismatch)?;
        self.work(1)?;
        let declaration = contract
            .executable
            .program
            .functions()
            .get(function.0)
            .filter(|source| source.id() == function)
            .ok_or_else(mismatch)?;
        Ok(Owner {
            source: Source::Entry(function),
            operation: u32::try_from(ordinal.checked_add(position).ok_or_else(mismatch)?)
                .map_err(|_| mismatch())?,
            occurrence,
            origin: Origin {
                span: declaration.span(),
                kind: OriginKind::FunctionBoundary,
            },
            expression: None,
        })
    }

    fn ordinal(&self, ordinal: usize) -> Result<Site, ExecutionError> {
        self.work(1)?;
        let site = *self
            .admitted
            .contract()
            .sites()
            .get(ordinal)
            .ok_or_else(mismatch)?;
        if site.ordinal != ordinal {
            return Err(mismatch());
        }
        Ok(site)
    }

    fn expression(&self, ordinal: usize) -> Result<&'a TypedExpr, ExecutionError> {
        self.work(1)?;
        let index = *self
            .expression_positions
            .get(ordinal)
            .ok_or_else(mismatch)?;
        let (expression, _) = self
            .admitted
            .contract()
            .expressions()
            .get(index)
            .ok_or_else(mismatch)?;
        Ok(expression)
    }

    fn site(&self, site: Site, occurrence: u32) -> Result<Owner, ExecutionError> {
        let position = self.function_position(site.function)?;
        let executable = self.admitted.contract().executable;
        let body = self.body(site.function, site.block)?;
        let statement = body.statements().get(site.statement);
        let origin = if let Some(statement) = statement {
            Origin {
                span: contract::statement_span(statement),
                kind: OriginKind::Statement,
            }
        } else if site.statement == body.statements().len() {
            executable.origin_with_work(site.function, site.block, || self.work(1))?
        } else {
            return Err(mismatch());
        };
        let expression = match site.role {
            Role::Expression => {
                let expression = self.expression(site.ordinal)?;
                if expression.span != site.origin {
                    return Err(mismatch());
                }
                Some(expression.span)
            }
            Role::Statement | Role::Terminator if site.origin == origin.span => None,
            _ => return Err(mismatch()),
        };
        let operation = site
            .ordinal
            .checked_add(position)
            .and_then(|n| n.checked_add(1))
            .and_then(|n| u32::try_from(n).ok())
            .ok_or_else(mismatch)?;
        Ok(Owner {
            source: Source::Site(site),
            operation,
            occurrence,
            origin,
            expression,
        })
    }

    fn drive(&self, task: &ObservedTask, occurrence: u32) -> Result<Owner, ExecutionError> {
        let body = self.body(task.function, task.block)?;
        let role = match task.statement.cmp(&body.statements().len()) {
            std::cmp::Ordering::Less => Role::Statement,
            std::cmp::Ordering::Equal => Role::Terminator,
            std::cmp::Ordering::Greater => return Err(mismatch()),
        };
        for site in self.admitted.contract().sites() {
            self.work(1)?;
            if (site.function, site.block, site.statement, site.role)
                == (task.function, task.block, task.statement, role)
            {
                return self.site(*site, occurrence);
            }
        }
        Err(mismatch())
    }

    fn enqueued_eval(
        &self,
        parent: Owner,
        parent_task: &ObservedTask,
        child: &TypedExpr,
    ) -> Result<u64, ExecutionError> {
        let Source::Site(site) = parent.source else {
            return Err(mismatch());
        };
        let body = self.body(site.function, site.block)?;
        let occurs = match (site.role, parent_task.kind) {
            (Role::Statement, ObservedTaskKind::Drive) => {
                match body.statements().get(site.statement) {
                    Some(Statement::Let { initializer, .. }) => std::ptr::eq(initializer, child),
                    Some(Statement::CopyFieldAssign { value, .. }) => std::ptr::eq(value, child),
                    _ => return Err(mismatch()),
                }
            }
            (Role::Terminator, ObservedTaskKind::Drive) => match body.terminator() {
                Terminator::Return { value } => std::ptr::eq(value, child),
                Terminator::Branch { condition, .. } => std::ptr::eq(condition, child),
                _ => return Err(mismatch()),
            },
            (Role::Expression, ObservedTaskKind::Eval { depth, .. }) => {
                let expression = self.expression(site.ordinal)?;
                let appears = match &expression.kind {
                    ExprKind::Binary { left, right, .. } => {
                        std::ptr::eq(&**left, child) || std::ptr::eq(&**right, child)
                    }
                    ExprKind::Call { arguments, .. } => {
                        arguments.iter().any(|value| std::ptr::eq(value, child))
                    }
                    ExprKind::RecordConstruct { fields, .. } => {
                        fields.iter().any(|field| std::ptr::eq(&field.value, child))
                    }
                    _ => return Err(mismatch()),
                };
                if !appears {
                    return Err(mismatch());
                }
                return depth.checked_add(1).ok_or_else(mismatch);
            }
            _ => return Err(mismatch()),
        };
        if occurs {
            Ok(1)
        } else {
            Err(mismatch())
        }
    }

    fn check_drive_enqueuer(
        &self,
        task: &ObservedTask,
        parent: &ObservedTask,
        owner: Owner,
    ) -> Result<(), ExecutionError> {
        let executable = self.admitted.contract().executable;
        match (parent.kind, owner.source) {
            (ObservedTaskKind::Invoke { function, .. }, Source::Entry(entry))
                if function == entry =>
            {
                let callee = executable.function_with_work(function, || self.work(1))?;
                if task.function != function
                    || task.block != callee.entry()
                    || task.statement != 0
                    || task.parent_frame != Some(parent.frame)
                    || task.frame <= parent.frame
                {
                    return Err(mismatch());
                }
            }
            (ObservedTaskKind::Drive, Source::Site(site)) if site.role == Role::Statement => {
                if task.frame != parent.frame
                    || task.block != site.block
                    || task.statement != site.statement.checked_add(1).ok_or_else(mismatch)?
                {
                    return Err(mismatch());
                }
            }
            (ObservedTaskKind::Drive, Source::Site(site)) if site.role == Role::Terminator => {
                let body = self.body(site.function, site.block)?;
                if !matches!(body.terminator(), Terminator::Goto { target }
                    if *target == task.block && task.statement == 0 && task.frame == parent.frame)
                {
                    return Err(mismatch());
                }
            }
            (ObservedTaskKind::Select { yes, no }, Source::Site(site))
                if site.role == Role::Terminator =>
            {
                let target = match parent.top_operands[1] {
                    Some(ObservedOperand::Bool(true)) => yes,
                    Some(ObservedOperand::Bool(false)) => no,
                    _ => return Err(mismatch()),
                };
                if task.block != target || task.statement != 0 || task.frame != parent.frame {
                    return Err(mismatch());
                }
            }
            _ => return Err(mismatch()),
        }
        Ok(())
    }

    // For continuations, the owned operation is the enqueuer's original
    // action, not another occurrence with the same origin or storage delta.
    fn check_continuation(&self, task: &ObservedTask, owner: Owner) -> Result<(), ExecutionError> {
        let Source::Site(site) = owner.source else {
            return Err(mismatch());
        };
        let expected = match (task.kind, site.role) {
            (
                ObservedTaskKind::Commit {
                    frame,
                    place,
                    field,
                },
                Role::Statement,
            ) => {
                let body = self.body(site.function, site.block)?;
                frame == task.frame
                    && match (body.statements().get(site.statement), field) {
                        (Some(Statement::Let { local, .. }), None) => place == Place::Local(*local),
                        (
                            Some(Statement::CopyFieldAssign {
                                owner,
                                record,
                                field,
                                ..
                            }),
                            Some(target),
                        ) => place == Place::Local(*owner) && target == (*record, *field),
                        _ => false,
                    }
            }
            (ObservedTaskKind::Select { yes, no }, Role::Terminator) => {
                matches!(self.body(site.function, site.block)?.terminator(),
                    Terminator::Branch { then_target, else_target, .. } if (*then_target, *else_target) == (yes, no))
            }
            (ObservedTaskKind::Return, Role::Terminator) => matches!(
                self.body(site.function, site.block)?.terminator(),
                Terminator::Return { .. }
            ),
            (ObservedTaskKind::Binary { operation, ty }, Role::Expression) => {
                let expression = self.expression(site.ordinal)?;
                expression.ty == ty
                    && matches!(expression.kind, ExprKind::Binary { op, .. } if op == operation)
            }
            (
                ObservedTaskKind::ShortCircuit {
                    operation,
                    right_expression,
                    ..
                },
                Role::Expression,
            ) => {
                let expression = self.expression(site.ordinal)?;
                let expected_right = self.expression(right_expression)?;
                matches!(operation, BinaryOp::And | BinaryOp::Or)
                    && matches!(&expression.kind, ExprKind::Binary { op, right, .. }
                        if *op == operation && std::ptr::eq(&**right, expected_right))
            }
            (ObservedTaskKind::Record { record, fields }, Role::Expression) => {
                let expression = self.expression(site.ordinal)?;
                let ExprKind::RecordConstruct {
                    record: declared,
                    fields: original,
                } = &expression.kind
                else {
                    return Err(mismatch());
                };
                let [left, right] = original.as_slice() else {
                    return Err(mismatch());
                };
                *declared == record
                    && [(left.field, &left.value), (right.field, &right.value)]
                        .into_iter()
                        .zip(fields)
                        .all(|((field, expression), (actual, ordinal))| {
                            actual == field
                                && self
                                    .expression(ordinal)
                                    .is_ok_and(|source| std::ptr::eq(source, expression))
                        })
            }
            _ => false,
        };
        if expected {
            Ok(())
        } else {
            Err(mismatch())
        }
    }

    fn task(
        &self,
        task: &ObservedTask,
        enqueuer: Option<(&ObservedTask, Owner)>,
        occurrence: u32,
    ) -> Result<Selection, ExecutionError> {
        self.work(1)?;
        if task.enqueued_record >= task.record_index {
            return Err(mismatch());
        }
        if task.kind == ObservedTaskKind::Drive {
            if let Some((parent, owner)) = enqueuer {
                self.check_drive_enqueuer(task, parent, owner)?;
            } else {
                let entry = self.admitted.contract().entry();
                let root = self
                    .admitted
                    .contract()
                    .executable
                    .function_with_work(entry, || self.work(1))?;
                if task.frame != 0
                    || task.function != entry
                    || task.parent_frame.is_some()
                    || task.block != root.entry()
                    || task.statement != 0
                {
                    return Err(mismatch());
                }
            }
            let owner = self.drive(task, occurrence)?;
            return Ok(Selection::new(owner, true, owner));
        }
        let (parent, source) = enqueuer.ok_or_else(mismatch)?;
        if parent.frame != task.frame || parent.function != task.function {
            return Err(mismatch());
        }
        match task.kind {
            ObservedTaskKind::Eval { expression, depth } => {
                let site = self.ordinal(expression)?;
                let Source::Site(parent_site) = source.source else {
                    return Err(mismatch());
                };
                let body = self.body(site.function, site.block)?;
                let current = site
                    .statement
                    .checked_add(usize::from(site.statement < body.statements().len()))
                    .ok_or_else(mismatch)?;
                if site.role != Role::Expression
                    || (site.function, site.block, current)
                        != (task.function, task.block, task.statement)
                    || parent_site.statement != site.statement
                    || parent_site.block != site.block
                    || self.enqueued_eval(source, parent, self.expression(expression)?)? != depth
                {
                    return Err(mismatch());
                }
                let owner = self.site(site, occurrence)?;
                Selection::from_task(task, owner, true, owner)
            }
            ObservedTaskKind::Invoke {
                function,
                arguments,
                callsite,
            } => {
                let (ObservedTaskKind::Eval { expression, .. }, Source::Site(site)) =
                    (parent.kind, source.source)
                else {
                    return Err(mismatch());
                };
                let expression = self.expression(expression)?;
                let ExprKind::Call {
                    function: declared,
                    arguments: original,
                } = &expression.kind
                else {
                    return Err(mismatch());
                };
                if site.role != Role::Expression
                    || *declared != function
                    || u64::try_from(original.len()).ok() != Some(arguments)
                    || callsite != expression.span
                {
                    return Err(mismatch());
                }
                Selection::from_task(task, self.entry(function, occurrence)?, true, source)
            }
            _ => {
                self.check_continuation(task, source)?;
                Selection::from_task(task, source, false, source)
            }
        }
    }

    fn storage_site(
        &self,
        owner: Owner,
        task: Option<&ObservedTask>,
        frame_count: usize,
        entry_frames_before: Option<usize>,
        bytes: usize,
        publication: Option<ObservedPublication>,
    ) -> Result<CutSite, ExecutionError> {
        use ObservedTaskKind as Task;
        if let Some(publication) = publication {
            let task = task.ok_or_else(mismatch)?;
            if publication.frame != task.frame
                || publication.pending_record <= task.record_index
                || publication.pending_record.checked_add(1) != Some(publication.storage_cut_record)
                || publication.result_record <= publication.storage_cut_record
            {
                return Err(mismatch());
            }
            return match task.kind {
                Task::Return => Ok(CutSite::ReturnPublication),
                Task::Eval { .. } | Task::Binary { .. } | Task::Record { .. } => {
                    Ok(CutSite::ValuePublication)
                }
                _ => Err(mismatch()),
            };
        }
        if matches!(owner.source, Source::Entry(_)) {
            let before = entry_frames_before.ok_or_else(mismatch)?;
            if frame_count == before {
                return Ok(CutSite::Frame);
            }
            if frame_count != before.checked_add(1).ok_or_else(mismatch)? {
                return Err(mismatch());
            }
        }
        let schedule = self.admitted.contract().schedule();
        match task.map(|task| task.kind) {
            Some(Task::Commit { field: Some(_), .. }) => Ok(CutSite::FieldLookup),
            Some(Task::Commit { field: None, .. }) => Ok(CutSite::LocalPublication),
            Some(Task::Record { .. }) => Ok(CutSite::RecordFields),
            Some(Task::Eval { expression, .. }) if bytes == 0 => {
                let source = self.expression(expression)?;
                if matches!(source.kind, ExprKind::Local(_))
                    && matches!(source.ty, ExprType::Record(_))
                {
                    Ok(CutSite::MoveLookup)
                } else {
                    Err(mismatch())
                }
            }
            Some(Task::Drive)
                if matches!(owner.source, Source::Site(site) if site.role == Role::Statement)
                    && (bytes == 0 || bytes == schedule.machine[3]) =>
            {
                let Source::Site(site) = owner.source else {
                    return Err(mismatch());
                };
                if matches!(
                    self.body(site.function, site.block)?
                        .statements()
                        .get(site.statement),
                    Some(Statement::Let { .. })
                ) {
                    Ok(CutSite::LocalLookup)
                } else {
                    Err(mismatch())
                }
            }
            _ if bytes == schedule.machine[1] => Ok(CutSite::Queue),
            _ => Err(mismatch()),
        }
    }
}

#[derive(Clone, Copy)]
struct Selection {
    owner: Owner,
    reaches: bool,
    runtime_origin: Origin,
    runtime_expression: Option<Span>,
}

impl Selection {
    fn new(owner: Owner, reaches: bool, runtime_source: Owner) -> Self {
        Self {
            owner,
            reaches,
            runtime_origin: runtime_source.origin,
            runtime_expression: runtime_source.expression,
        }
    }

    fn from_task(
        task: &ObservedTask,
        owner: Owner,
        reaches: bool,
        runtime_source: Owner,
    ) -> Result<Self, ExecutionError> {
        if (task.origin_kind, task.origin_span, task.expression_span)
            != (
                runtime_source.origin.kind,
                runtime_source.origin.span,
                runtime_source.expression,
            )
        {
            return Err(mismatch());
        }
        Ok(Self::new(owner, reaches, runtime_source))
    }
}

struct ProjectionBudget {
    work: usize,
    storage: usize,
}

impl ProjectionBudget {
    fn charge(&mut self, (work, storage): (usize, usize)) -> Result<(), ExecutionError> {
        self.work = self.work.checked_sub(work).ok_or_else(mismatch)?;
        self.storage = self.storage.checked_sub(storage).ok_or_else(mismatch)?;
        Ok(())
    }

    fn buffer<T>(&mut self, len: usize) -> Result<Vec<T>, ExecutionError> {
        let size = std::mem::size_of::<T>();
        let mut rows = Vec::new();
        self.charge((0, len.checked_mul(size).ok_or_else(mismatch)?))?;
        rows.try_reserve_exact(len).map_err(|_| mismatch())?;
        if rows.capacity() != len {
            return Err(mismatch());
        }
        Ok(rows)
    }
}

#[derive(Clone, Copy)]
struct Projection<'p> {
    cuts: &'p [ObservedCut],
    tasks: &'p [ObservedTask],
    publications: &'p [ObservedPublication],
}

#[derive(Clone, Copy)]
struct PhysicalEvidence<'a> {
    projection: Projection<'a>,
    enqueues: &'a [ObservedEnqueue],
    physical: &'a [PhysicalEvent],
}

#[derive(Clone, Copy)]
enum Ledger<'a> {
    Compute(&'a [ComputeCut]),
    Trap(&'a TrapCutLedger),
}

impl Ledger<'_> {
    fn is_trap(self) -> bool {
        matches!(self, Self::Trap(_))
    }

    fn rows(self) -> usize {
        match self {
            Self::Compute(rows) => rows.len(),
            Self::Trap(ledger) => ledger.rows.len(),
        }
    }

    fn nominal_reaches(self) -> u32 {
        match self {
            Self::Compute(_) => REACHES,
            Self::Trap(_) => 18,
        }
    }

    fn accepts(self, index: usize, actual: ComputeCut) -> bool {
        match self {
            Self::Compute(rows) => rows.get(index) == Some(&actual),
            Self::Trap(ledger) => ledger.rows.get(index).is_some_and(|row| {
                use CutSite as C;
                use TrapCutSite as T;
                // The actual capture binds each growth cut to its original
                // executing operation. It does not give every unselected
                // continuation an independent N1 queue-subsite identity.
                let site = match row.site {
                    T::Fuel => C::Charge,
                    T::Depth => C::Depth,
                    T::ReserveFrame => C::Frame,
                    T::ReserveLocal => C::LocalLookup,
                    T::ReserveRecordFields => C::RecordFields,
                    T::ValuePublication | T::RecordPublication => C::ValuePublication,
                    T::ReturnPublication => C::ReturnPublication,
                    T::LetPublication => C::LocalPublication,
                    T::LookupFieldOwner => C::FieldLookup,
                    T::RootDriveGrowth
                    | T::LetCommitGrowth
                    | T::LetOperandGrowth
                    | T::ReturnOperandGrowth
                    | T::RecordRightGrowth
                    | T::RecordLeftGrowth => C::Queue,
                };
                (
                    row.operation,
                    row.ordinal,
                    row.kind,
                    site,
                    row.before,
                    row.prospective,
                ) == (
                    actual.operation,
                    actual.occurrence,
                    actual.kind,
                    actual.site,
                    actual.before,
                    actual.prospective,
                )
            }),
        }
    }
}

struct Prefix {
    fuel: u64,
    storage_high: u64,
    semantic_cuts: usize,
    failure: Option<(usize, u32)>,
    trap_transition: Option<usize>,
}

fn select_task(
    original: &Original<'_, '_, '_>,
    tasks: &[ObservedTask],
    previous_owners: &[Owner],
    occurrence: u32,
) -> Result<Selection, ExecutionError> {
    let index = previous_owners.len();
    let actual = tasks.get(index).ok_or_else(mismatch)?;
    let previous = actual
        .enqueued_by_task_record
        .map(|record| {
            if record >= actual.enqueued_record {
                return Err(mismatch());
            }
            // Reserve an upper bound on the exact binary-search comparisons.
            original.work(2 + (usize::BITS - index.leading_zeros()) as usize)?;
            let parent = tasks[..index]
                .binary_search_by_key(&record, |task| task.record_index)
                .map_err(|_| mismatch())?;
            Ok((&tasks[parent], previous_owners[parent]))
        })
        .transpose()?;
    if index > 0 && (actual.record_index <= tasks[index - 1].record_index || previous.is_none()) {
        return Err(mismatch());
    }
    original.task(actual, previous, occurrence)
}

fn observation(
    original: &Original<'_, '_, '_>,
    cut: &ObservedCut,
    task: Option<&ObservedTask>,
    owner: Owner,
    entry_frames_before: Option<usize>,
    publication: Option<ObservedPublication>,
) -> Result<(NextGate, CutSite, u64, u64, bool, u32), ExecutionError> {
    let (kind, site, before, prospective, limit, failure) = match cut.kind {
        ObservedCutKind::Fuel => {
            let unit = original.admitted.contract().schema().fuel_unit();
            let next = cut.fuel_observed.checked_add(unit).ok_or_else(mismatch)?;
            (
                NextGate::Fuel,
                CutSite::Charge,
                cut.fuel_observed,
                next,
                cut.limits.steps,
                4,
            )
        }
        ObservedCutKind::Depth if matches!(owner.source, Source::Entry(_)) => {
            let before = cut.frame_count as u64;
            (
                NextGate::CallDepth,
                CutSite::Depth,
                before,
                before.checked_add(1).ok_or_else(mismatch)?,
                cut.limits.call_depth as u64,
                5,
            )
        }
        ObservedCutKind::ExpressionDepth(depth) => {
            if !matches!(task.map(|task| task.kind), Some(ObservedTaskKind::Eval { depth: selected, .. })
                if selected == depth as u64)
            {
                return Err(mismatch());
            }
            let before = depth.checked_sub(1).ok_or_else(mismatch)?;
            (
                NextGate::ExpressionDepth,
                CutSite::Depth,
                before as u64,
                depth as u64,
                cut.limits.expression_depth as u64,
                6,
            )
        }
        ObservedCutKind::Storage(bytes) => {
            let site = original.storage_site(
                owner,
                task,
                cut.frame_count,
                entry_frames_before,
                bytes,
                publication,
            )?;
            let next = cut.actual_storage.checked_add(bytes).ok_or_else(mismatch)?;
            (
                NextGate::Storage,
                site,
                cut.actual_storage as u64,
                next as u64,
                cut.limits.working_storage as u64,
                7,
            )
        }
        _ => return Err(mismatch()),
    };
    let succeeded = prospective <= limit;
    if publication.is_some_and(|row| row.succeeded != succeeded) {
        return Err(mismatch());
    }
    Ok((kind, site, before, prospective, succeeded, failure))
}

fn reconcile(
    original: &Original<'_, '_, '_>,
    expected: Ledger<'_>,
    projection: Projection<'_>,
    limits: ExecutionLimits,
    owners: &mut Vec<Owner>,
) -> Result<Prefix, ExecutionError> {
    owners.clear();
    let Projection {
        cuts,
        tasks,
        publications,
    } = projection;
    if expected.rows() != if expected.is_trap() { 52 } else { CUTS }
        || cuts.len() < 2
        || cuts.first().map(|cut| cut.kind) != Some(ObservedCutKind::Start)
        || cuts.last().map(|cut| cut.kind) != Some(ObservedCutKind::Final)
    {
        return Err(mismatch());
    }
    let root = original.entry(original.admitted.contract().entry(), 0)?;
    let mut selected = Selection::new(root, true, root);
    let mut current = None;
    let mut charged = false;
    let mut reaches = 0u32;
    let mut publications = publications.iter().copied().peekable();
    let mut entry_frames_before = None;
    let mut prefix = Prefix {
        fuel: 0,
        storage_high: 0,
        semantic_cuts: 0,
        failure: None,
        trap_transition: None,
    };

    for (index, cut) in cuts.iter().enumerate() {
        original.work(1)?;
        if cut.limits != limits
            || (index > 0 && cut.record_index <= cuts[index - 1].record_index)
            || cut.fuel_observed != prefix.fuel
        {
            return Err(mismatch());
        }
        match cut.kind {
            ObservedCutKind::Start if index == 0 => {
                if cut.task_count != 0
                    || cut.frame_count != 0
                    || cut.value_count != 0
                    || cut.actual_storage != 0
                    || cut.terminal
                {
                    return Err(mismatch());
                }
                continue;
            }
            ObservedCutKind::Final if index + 1 == cuts.len() => {
                let terminal = prefix.failure.is_some() || prefix.trap_transition.is_some();
                if current.is_some()
                    || cut.terminal != terminal
                    || (!terminal
                        && (cut.frame_count != 0 || cut.task_count != 0 || cut.value_count != 0))
                {
                    return Err(mismatch());
                }
                continue;
            }
            ObservedCutKind::Start | ObservedCutKind::Final => return Err(mismatch()),
            _ => (),
        }
        if prefix.trap_transition.is_some() {
            return Err(mismatch());
        }

        if let Some(task) = tasks
            .get(owners.len())
            .filter(|task| task.record_index < cut.record_index)
        {
            if current.is_some() || !charged && selected.reaches || prefix.failure.is_some() {
                return Err(mismatch());
            }
            selected = select_task(original, tasks, owners, reaches)?;
            current = Some(task);
            if owners.len() == owners.capacity() {
                return Err(mismatch());
            }
            owners.push(selected.owner);
            charged = !selected.reaches;
            entry_frames_before = None;
        }
        if cut.kind == ObservedCutKind::Transition {
            if cut.terminal && prefix.failure.is_none() && expected.is_trap() {
                prefix.trap_transition = Some(cut.record_index);
            }
            if current.take().is_none()
                || !charged
                || cut.terminal != (prefix.failure.is_some() || prefix.trap_transition.is_some())
                || publications
                    .peek()
                    .is_some_and(|row| row.result_record < cut.record_index)
            {
                return Err(mismatch());
            }
            continue;
        }
        let owner = selected.owner;
        if (current.is_none() && !owners.is_empty())
            || prefix.failure.is_some()
            || cut.terminal
            || cut.origin != selected.runtime_origin.span
            || cut.origin_tag != tag(selected.runtime_origin.kind)?
            || cut.expression != selected.runtime_expression
        {
            return Err(mismatch());
        }
        if let Some(pending) = publications.peek() {
            if pending.storage_cut_record < cut.record_index {
                return Err(mismatch());
            }
        }
        let publication = publications.next_if(|row| row.storage_cut_record == cut.record_index);
        if let Some(publication) = &publication {
            let boundary = cuts.get(index + 1).ok_or_else(mismatch)?;
            if publication.result_record >= boundary.record_index {
                return Err(mismatch());
            }
        }
        let (kind, site, before, prospective, succeeded, failure) = observation(
            original,
            cut,
            current,
            owner,
            entry_frames_before,
            publication,
        )?;
        if kind == NextGate::Fuel {
            if charged || owner.occurrence != reaches {
                return Err(mismatch());
            }
            charged = true;
            reaches = reaches.checked_add(1).ok_or_else(mismatch)?;
            if succeeded {
                prefix.fuel = prospective;
            }
        } else if !charged {
            return Err(mismatch());
        }
        if kind == NextGate::CallDepth && entry_frames_before.replace(cut.frame_count).is_some() {
            return Err(mismatch());
        }
        if kind == NextGate::Storage {
            prefix.storage_high = prefix.storage_high.max(prospective);
        }

        let actual = ComputeCut {
            operation: owner.operation,
            occurrence: owner.occurrence,
            kind,
            site,
            origin: owner.origin,
            expression: owner.expression,
            before,
            prospective,
        };
        if !expected.accepts(prefix.semantic_cuts, actual) {
            return Err(mismatch());
        }
        prefix.semantic_cuts += 1;
        if !succeeded {
            prefix.failure = Some((cut.record_index, failure));
        }
    }
    if owners.len() != tasks.len()
        || !charged
        || publications.next().is_some()
        || (prefix.failure.is_none()
            && (prefix.semantic_cuts != expected.rows()
                || reaches != expected.nominal_reaches()
                || if expected.is_trap() {
                    prefix.trap_transition.is_none()
                } else {
                    owners.len() != SELECTED_TASKS
                }))
    {
        return Err(mismatch());
    }
    Ok(prefix)
}

fn returned_state(bound: &SyntheticBoundCapture<'_, '_, '_>) -> Result<(), ExecutionError> {
    let ObservedPrimary::Returned(RuntimeValue::Record { record, fields }) =
        bound.observed_primary().map_err(|_| mismatch())?
    else {
        return Err(mismatch());
    };
    let [(first, x), (second, left)] = fields.as_slice() else {
        return Err(mismatch());
    };
    let (first, x, second, left) = if first.0 == 0 {
        (first, x, second, left)
    } else {
        (second, left, first, x)
    };
    if (
        record.0, first.0, x.ty.0, x.value, second.0, left.ty.0, left.value,
    ) != (0, 0, 0, 140, 1, 1, 0)
    {
        return Err(mismatch());
    }
    Ok(())
}

fn retained_place(original: &Original<'_, '_, '_>) -> Result<Place, ExecutionError> {
    let entry = original.admitted.contract().entry();
    let function = original
        .admitted
        .contract()
        .executable
        .function_with_work(entry, || original.work(1))?;
    if entry == TRAP {
        let block = original.body(entry, function.entry())?;
        let [Statement::Let {
            local, initializer, ..
        }, Statement::CopyFieldAssign { owner, record, .. }] = block.statements()
        else {
            return Err(mismatch());
        };
        if local != owner || initializer.ty != ExprType::Record(*record) {
            return Err(mismatch());
        }
        return Ok(Place::Local(*local));
    }
    let mut local = None;
    for (_, block) in function.blocks() {
        original.work(1)?;
        if let Terminator::Return { value } = block.terminator() {
            let ExprKind::Local(owner) = value.kind else {
                return Err(mismatch());
            };
            if value.ty != ExprType::Record(crate::hir::RecordId(0))
                || local.replace(owner).is_some()
            {
                return Err(mismatch());
            }
        }
    }
    Ok(Place::Local(local.ok_or_else(mismatch)?))
}

fn retained_state(
    original: &Original<'_, '_, '_>,
    bound: &SyntheticBoundCapture<'_, '_, '_>,
    budget: &mut ProjectionBudget,
    expected: (i64, i64),
) -> Result<(i64, i64), ExecutionError> {
    let place = retained_place(original)?;
    let slots = bound
        .project_final_slots(3, budget.work, budget.storage)
        .map_err(|_| mismatch())?;
    budget.charge(slots.resources())?;
    let mut row = None;
    for slot in slots.rows() {
        original.work(1)?;
        if slot.frame == 0 && slot.place == place && row.replace(slot).is_some() {
            return Err(mismatch());
        }
    }
    let slot = row.ok_or_else(mismatch)?;
    let FinalSlotValue::State(record, x, left) = slot.value else {
        return Err(mismatch());
    };
    if slot.state != 1 || record.0 != 0 || (x, left) != expected {
        return Err(mismatch());
    }
    Ok((x, left))
}

fn trapped_state(
    original: &Original<'_, '_, '_>,
    bound: &SyntheticBoundCapture<'_, '_, '_>,
    case: Case,
    terminal: &ObservedTerminal<'_, '_, '_, '_>,
    (task, owner): (&ObservedTask, Owner),
    trap_transition: usize,
) -> Result<(), ExecutionError> {
    let ObservedPrimary::RangeTrap(error) = bound.observed_primary().map_err(|_| mismatch())?
    else {
        return Err(mismatch());
    };
    let ErrorKind::RangeTrap {
        ty,
        min,
        max,
        computed,
    } = error.kind
    else {
        return Err(mismatch());
    };
    let Source::Site(site) = owner.source else {
        return Err(mismatch());
    };
    if site.role != Role::Expression
        || site.function != task.function
        || site.block != task.block
        || task.kind
            != (ObservedTaskKind::Binary {
                operation: BinaryOp::Subtract,
                ty: ExprType::Range(ty),
            })
    {
        return Err(mismatch());
    }
    let subtraction = original.expression(site.ordinal)?;
    let ExprKind::Binary {
        op: BinaryOp::Subtract,
        left,
        right,
    } = &subtraction.kind
    else {
        return Err(mismatch());
    };
    let (ExprKind::Parameter(parameter), ExprKind::IntegerLiteral(raw)) = (&left.kind, &right.kind)
    else {
        return Err(mismatch());
    };
    let step = original.body(site.function, site.block)?;
    if !matches!(step.terminator(), Terminator::Return { value } if std::ptr::eq(value, subtraction))
        || subtraction.ty != ExprType::Range(ty)
        || left.ty != ExprType::Range(ty)
        || right.ty != ExprType::IntegerLiteral
        || site.statement != step.statements().len()
    {
        return Err(mismatch());
    }
    let executable = original.admitted.contract().executable;
    let trap = executable.function_with_work(TRAP, || original.work(1))?;
    let trap_body = original.body(TRAP, trap.entry())?;
    let Terminator::Return { value: call } = trap_body.terminator() else {
        return Err(mismatch());
    };
    let ExprKind::Call {
        function,
        arguments,
    } = &call.kind
    else {
        return Err(mismatch());
    };
    let [argument] = arguments.as_slice() else {
        return Err(mismatch());
    };
    let ExprKind::FormedRangeLiteral(argument_value) = argument.kind else {
        return Err(mismatch());
    };
    original.work(3)?;
    let range = executable.program.ranges().get(ty.0).ok_or_else(mismatch)?;
    let parameter = executable
        .program
        .parameters()
        .get(parameter.0)
        .ok_or_else(mismatch)?;
    let actual = i128::from(argument_value) - i128::from(*raw);
    let final_frame = terminal.final_frame.ok_or_else(mismatch)?;
    let [callee, caller] = error.trace.as_slice() else {
        return Err(mismatch());
    };
    let entry = original.entry(TRAP, 0)?;
    if *function != task.function
        || parameter.function != *function
        || argument.ty != ExprType::Range(ty)
        || call.ty != ExprType::Range(ty)
        || (range.id, range.min, range.max) != (ty, min, max)
        || !(min..=max).contains(&argument_value)
        || (i128::from(min)..=i128::from(max)).contains(&actual)
        || computed != actual
        || case.expected_trap() != Some((u32::try_from(ty.0).map_err(|_| mismatch())?, actual))
        || task.operand_count != 2
        || task.top_operands
            != [
                Some(ObservedOperand::Range(ty, argument_value)),
                Some(ObservedOperand::Raw(*raw)),
            ]
        || task.record_index >= trap_transition
        || trap_transition >= terminal.final_cut.record_index
        || (
            terminal.final_cut.frame_count,
            terminal.final_cut.task_count,
            terminal.final_cut.value_count,
        ) != (2, 2, 0)
        || (
            final_frame.raw_frame,
            final_frame.function,
            final_frame.block,
            final_frame.statement,
            final_frame.parent_frame,
        ) != (
            task.frame,
            task.function,
            task.block,
            site.statement,
            Some(0),
        )
        || task.parent_frame != Some(0)
        || error.trace_truncated
        || (
            callee.function,
            callee.call_site,
            caller.function,
            caller.call_site,
        ) != (*function, call.span, TRAP, entry.origin.span)
        || error.origin != owner.origin.span
        || error.expression != Some(subtraction.span)
    {
        return Err(mismatch());
    }
    Ok(())
}

fn check_projection_controls(
    original: &Original<'_, '_, '_>,
    expected: Ledger<'_>,
    projection: Projection<'_>,
    limits: ExecutionLimits,
    owners: &mut Vec<Owner>,
    budget: &mut ProjectionBudget,
) -> Result<(), ExecutionError> {
    let Projection {
        cuts,
        tasks,
        publications,
    } = projection;
    // The three terminal storage cuts request equal totals. A copy of the
    // later Return publication cannot become an available-local lookup even
    // when its timestamp is put back at the expected position.
    let mut lookup = None;
    for cut in cuts {
        original.work(1)?;
        if cut.fuel_observed == u64::from(REACHES)
            && cut.kind == ObservedCutKind::Storage(0)
            && lookup.replace(cut.record_index).is_some()
        {
            return Err(mismatch());
        }
    }
    let lookup = lookup.ok_or_else(mismatch)?;
    let mut changed = budget.buffer(cuts.len())?;
    changed.extend_from_slice(cuts);
    let lookup = changed
        .binary_search_by_key(&lookup, |cut| cut.record_index)
        .map_err(|_| mismatch())?;
    let later = changed
        .iter()
        .skip(lookup + 1)
        .rev()
        .find(|cut| matches!(cut.kind, ObservedCutKind::Storage(_)))
        .copied()
        .ok_or_else(mismatch)?;
    if later.actual_storage.checked_add(match later.kind {
        ObservedCutKind::Storage(delta) => delta,
        _ => return Err(mismatch()),
    }) != Some(changed[lookup].actual_storage)
    {
        return Err(mismatch());
    }
    changed[lookup] = ObservedCut {
        record_index: changed[lookup].record_index,
        ..later
    };
    let reject = reconcile(
        original,
        expected,
        Projection {
            cuts: &changed,
            tasks,
            publications,
        },
        limits,
        owners,
    );
    if reject.err() != Some(mismatch()) {
        return Err(mismatch());
    }

    // Same static Commit signature, frame, destination and source origin,
    // different owning occurrence. Keeping the successor position alone
    // would let this count-preserving older-parent substitution survive.
    let mut changed = budget.buffer(tasks.len())?;
    changed.extend_from_slice(tasks);
    let mut first = None;
    for selected in &mut changed {
        original.work(1)?;
        if !matches!(
            selected.kind,
            ObservedTaskKind::Commit { field: Some(_), .. }
        ) {
            continue;
        }
        if let Some((kind, origin, parent)) = first {
            if selected.kind == kind
                && selected.origin_span == origin
                && selected.enqueued_by_task_record != parent
            {
                selected.enqueued_by_task_record = parent;
                if reconcile(
                    original,
                    expected,
                    Projection {
                        cuts,
                        tasks: &changed,
                        publications,
                    },
                    limits,
                    owners,
                )
                .err()
                    == Some(mismatch())
                {
                    return Ok(());
                }
                return Err(mismatch());
            }
        } else {
            first = Some((
                selected.kind,
                selected.origin_span,
                selected.enqueued_by_task_record,
            ));
        }
    }
    Err(mismatch())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CustodyControl {
    Ordinary,
    Probe,
    RejectRecordOwner,
    RejectCallResult,
    RejectHeldLifetime,
    BindingFuel(u64),
    RejectFa9Source,
    RejectFa10Source,
    RejectInvocationEdge,
}

impl CustodyControl {
    fn from_probe(probe: bool) -> Self {
        if probe {
            Self::Probe
        } else {
            Self::Ordinary
        }
    }
}

fn check_case(
    original: &Original<'_, '_, '_>,
    expected: Ledger<'_>,
    case: Case,
    issuer: &NonceIssuer,
    control: CustodyControl,
) -> Result<interference_graph::Relation, ExecutionError> {
    check_case_observing(original, expected, case, issuer, control, |_, _, _, _| {
        Ok(())
    })
}

fn check_case_observing(
    original: &Original<'_, '_, '_>,
    expected: Ledger<'_>,
    case: Case,
    issuer: &NonceIssuer,
    control: CustodyControl,
    observe: impl FnOnce(
        &SyntheticBoundCapture<'_, '_, '_>,
        &ObservedTerminal<'_, '_, '_, '_>,
        usize,
        Option<(i64, i64)>,
    ) -> Result<(), ExecutionError>,
) -> Result<interference_graph::Relation, ExecutionError> {
    let controls = control == CustodyControl::Probe;
    let fit = interpreter_capture_fit::advice(original.admitted, case)?;
    let compare = fit.comparison();
    let issued = issuer.issue_synthetic().map_err(|_| mismatch())?;
    let nonce = issued.value();
    let guard =
        SyntheticCaptureGuard::arm_synthetic(issued, compare.work).map_err(|_| mismatch())?;
    let fixed_fuel = if let CustodyControl::BindingFuel(fuel) = control {
        // The source-bound FA9/FA10 stops use the nominal comparison envelope.
        // Only the fixed execution fuel changes, before creating the Session.
        if expected.is_trap()
            || case.controls.fuel != u64::from(REACHES)
            || !matches!(fuel, 14 | 37 | 38)
        {
            return Err(mismatch());
        }
        Some(fuel)
    } else {
        None
    };
    let limits = ExecutionLimits {
        steps: fixed_fuel.unwrap_or(case.controls.fuel),
        working_storage: usize::try_from(case.controls.logical_storage).map_err(|_| mismatch())?,
        call_depth: usize::try_from(case.controls.call_depth).map_err(|_| mismatch())?,
        expression_depth: usize::try_from(case.controls.expression_depth)
            .map_err(|_| mismatch())?,
        ..ExecutionLimits::default()
    };
    let mut session = Session::new(original.admitted.contract(), limits, fit.observation())?;
    let _ = session.advance();
    let bound = guard
        .validate(&session, original.admitted.contract(), nonce, compare)
        .map_err(|_| mismatch())?;
    if !std::ptr::eq(original.admitted.contract(), bound.contract()) {
        return Err(mismatch());
    }
    let mut budget = ProjectionBudget {
        work: compare.work,
        storage: compare.storage,
    };
    budget.charge(bound.resources())?;
    let cuts = bound
        .project_cuts(fit.maximum_cuts(), budget.work, budget.storage)
        .map_err(|_| mismatch())?;
    budget.charge(cuts.resources())?;
    let tasks = bound
        .project_tasks(fit.maximum_tasks(), budget.work, budget.storage)
        .map_err(|_| mismatch())?;
    budget.charge(tasks.resources())?;
    let publications = bound
        .project_publications(PUBLICATIONS, budget.work, budget.storage)
        .map_err(|_| mismatch())?;
    budget.charge(publications.resources())?;

    let projection = Projection {
        cuts: cuts.rows(),
        tasks: tasks.rows(),
        publications: publications.rows(),
    };
    let mut owners = budget.buffer(tasks.rows().len())?;
    let prefix = reconcile(original, expected, projection, limits, &mut owners)?;
    let enqueues = bound
        .project_enqueues(fit.maximum_tasks(), budget.work, budget.storage)
        .map_err(|_| mismatch())?;
    budget.charge(enqueues.resources())?;
    budget.charge((0, queue_custody::SCRATCH_BYTES))?;
    queue_custody::validate(
        original,
        cuts.rows(),
        tasks.rows(),
        &owners,
        enqueues.rows(),
        prefix.failure.map(|(record, _)| record),
    )?;
    if !expected.is_trap() && limits.steps == u64::from(REACHES) && case.dimension == "fuel" {
        compute_recurrence::check(original, projection, controls)?;
    }

    if controls {
        check_queue_controls(
            original,
            cuts.rows(),
            tasks.rows(),
            &owners,
            enqueues.rows(),
            &mut budget,
        )?;
    }
    if controls && !expected.is_trap() {
        check_projection_controls(
            original,
            expected,
            projection,
            limits,
            &mut owners,
            &mut budget,
        )?;
    }
    let terminal = bound
        .project_terminal(fit.maximum_cuts(), budget.work, budget.storage)
        .map_err(|_| mismatch())?;
    budget.charge((terminal.work, terminal.storage))?;
    let (failed_at, outcome) = match (prefix.failure, prefix.trap_transition) {
        (Some((record, kind)), None) => (Some(record), kind),
        (None, Some(_)) => (None, 3),
        (None, None) => (None, 2),
        _ => return Err(mismatch()),
    };
    let matrix_outcome = if fixed_fuel.is_some() {
        4
    } else if case.delivery_expected() {
        2
    } else if case.expected_trap().is_some() {
        3
    } else {
        match case.dimension {
            "fuel" => 4,
            "call_depth" => 5,
            "expression_depth" => 6,
            "storage" => 7,
            _ => return Err(mismatch()),
        }
    };
    if terminal.primary_tag != outcome
        || outcome != matrix_outcome
        || terminal.failed_cut.map(|cut| cut.record_index) != failed_at
        || terminal.final_cut.fuel_observed != prefix.fuel
        || terminal.attempted_storage_high as u64 != prefix.storage_high
        || terminal.final_cut.terminal != (outcome != 2)
    {
        return Err(mismatch());
    }
    if let Ledger::Compute(rows) = expected {
        let resources = super::interpreter_next_custody::check(
            original.admitted,
            &bound,
            rows,
            (cuts.rows(), tasks.rows(), publications.rows()),
            (budget.work, budget.storage),
            controls,
        )?;
        budget.charge(resources)?;
    }
    let relation = check_physical_custody(
        original,
        &bound,
        (projection, enqueues.rows()),
        &terminal,
        &mut budget,
        fit.maximum_tasks(),
        control,
    )?
    .ok_or_else(mismatch)?;
    if let Some(transition) = prefix.trap_transition {
        trapped_state(
            original,
            &bound,
            case,
            &terminal,
            (
                tasks.rows().last().ok_or_else(mismatch)?,
                *owners.last().ok_or_else(mismatch)?,
            ),
            transition,
        )?;
    }
    let retained = if outcome == 2 {
        returned_state(&bound)?;
        None
    } else if let Some(state) = case.required_retained_state {
        Some(retained_state(original, &bound, &mut budget, state)?)
    } else {
        None
    };
    observe(&bound, &terminal, tasks.rows().len(), retained)?;
    Ok(relation)
}

pub(super) struct NominalFixtureObservation {
    pub(super) outcome: Result<RuntimeValue, ExecutionError>,
    pub(super) fuel: u64,
    pub(super) storage: usize,
    pub(super) peak_storage: usize,
    pub(super) selected_tasks: usize,
    pub(super) frames: usize,
    pub(super) pending_tasks: usize,
    pub(super) values: usize,
    pub(super) retained_state: Option<(i64, i64)>,
}

fn fixture_nominal(
    admitted: &AdmittedAttempt<'_, '_>,
    expected: Ledger<'_>,
    name: &'static str,
    fuel: u64,
) -> Result<NominalFixtureObservation, ExecutionError> {
    let attempt = admitted.attempt();
    (|| {
        let cases = FixtureApproval::case_rows(name).ok_or_else(mismatch)?;
        attempt.work(cases.len())?;
        let case = cases
            .into_iter()
            .find(|case| {
                case.boundary == Boundary::Semantic
                    && case.dimension == "fuel"
                    && case.controls.fuel == fuel
            })
            .ok_or_else(mismatch)?;
        let issuer = NonceIssuer::new(1).map_err(|_| mismatch())?;
        let original = Original::new(admitted)?;
        let mut observed = None;
        check_case_observing(
            &original,
            expected,
            case,
            &issuer,
            CustodyControl::Ordinary,
            |bound, terminal, selected_tasks, retained_state| {
                let outcome = match bound.observed_primary().map_err(|_| mismatch())? {
                    ObservedPrimary::Returned(value) => Ok(value.clone()),
                    ObservedPrimary::RangeTrap(error) => Err(error.clone()),
                    _ => return Err(mismatch()),
                };
                let final_cut = terminal.final_cut;
                observed = Some(NominalFixtureObservation {
                    outcome,
                    fuel: final_cut.fuel_observed,
                    storage: final_cut.actual_storage,
                    peak_storage: terminal.attempted_storage_high,
                    selected_tasks,
                    frames: final_cut.frame_count,
                    pending_tasks: final_cut.task_count,
                    values: final_cut.value_count,
                    retained_state,
                });
                Ok(())
            },
        )?;
        observed.ok_or_else(mismatch)
    })()
    .map_err(|error| attempt.fail(error))
}

pub(super) fn check_fixture_nominal_compute(
    admitted: &AdmittedAttempt<'_, '_>,
    rows: &[ComputeCut],
) -> Result<NominalFixtureObservation, ExecutionError> {
    if admitted.contract().entry() != ROOT {
        return Err(admitted.attempt().fail(mismatch()));
    }
    fixture_nominal(
        admitted,
        Ledger::Compute(rows),
        "compute",
        u64::from(REACHES),
    )
}

pub(super) fn check_fixture_nominal_trap(
    admitted: &AdmittedAttempt<'_, '_>,
    ledger: &TrapCutLedger,
) -> Result<NominalFixtureObservation, ExecutionError> {
    if admitted.contract().entry() != TRAP {
        return Err(admitted.attempt().fail(mismatch()));
    }
    ledger.require(admitted)?;
    fixture_nominal(admitted, Ledger::Trap(ledger), "trap", 18)
}

/// Short and wide have their own proved cut ledgers. This pass consumes their
/// already local-validated capture and checks original-source queue custody
/// through the actual first failure or return/trap.
pub(super) fn check_short_wide_capture(
    admitted: &AdmittedAttempt<'_, '_>,
    bound: &SyntheticBoundCapture<'_, '_, '_>,
    bounds: interpreter_capture_fit::CaptureFit,
    terminal: &ObservedTerminal<'_, '_, '_, '_>,
    resources: (usize, usize),
    controls: bool,
) -> Result<(), ExecutionError> {
    short_wide_relation(admitted, bound, bounds, terminal, resources, controls).map(|_| ())
}

fn short_wide_relation(
    admitted: &AdmittedAttempt<'_, '_>,
    bound: &SyntheticBoundCapture<'_, '_, '_>,
    bounds: interpreter_capture_fit::CaptureFit,
    terminal: &ObservedTerminal<'_, '_, '_, '_>,
    resources: (usize, usize),
    controls: bool,
) -> Result<interference_graph::Relation, ExecutionError> {
    if !matches!(admitted.contract().entry(), FunctionId(4) | FunctionId(6))
        || !std::ptr::eq(admitted.contract(), bound.contract())
    {
        return Err(mismatch());
    }
    let original = Original::new(admitted)?;
    let mut budget = ProjectionBudget {
        work: resources.0,
        storage: resources.1,
    };
    let cuts = bound
        .project_cuts(bounds.maximum_cuts(), budget.work, budget.storage)
        .map_err(|_| mismatch())?;
    budget.charge(cuts.resources())?;
    let tasks = bound
        .project_tasks(bounds.maximum_tasks(), budget.work, budget.storage)
        .map_err(|_| mismatch())?;
    budget.charge(tasks.resources())?;
    let enqueues = bound
        .project_enqueues(bounds.maximum_tasks(), budget.work, budget.storage)
        .map_err(|_| mismatch())?;
    budget.charge(enqueues.resources())?;
    budget.charge((0, queue_custody::SCRATCH_BYTES))?;
    let mut owners = budget.buffer(tasks.rows().len())?;
    let mut next = 1u32;
    for _ in tasks.rows() {
        let selected = select_task(&original, tasks.rows(), &owners, next)?;
        owners.push(selected.owner);
        next = next
            .checked_add(u32::from(selected.reaches))
            .ok_or_else(mismatch)?;
    }
    let failure = terminal.failed_cut.map(|cut| cut.record_index);
    queue_custody::validate(
        &original,
        cuts.rows(),
        tasks.rows(),
        &owners,
        enqueues.rows(),
        failure,
    )?;
    let publications = bound
        .project_publications(bounds.maximum_tasks(), budget.work, budget.storage)
        .map_err(|_| mismatch())?;
    budget.charge(publications.resources())?;
    let projection = Projection {
        cuts: cuts.rows(),
        tasks: tasks.rows(),
        publications: publications.rows(),
    };
    let relation = check_physical_custody(
        &original,
        bound,
        (projection, enqueues.rows()),
        terminal,
        &mut budget,
        bounds.maximum_tasks(),
        CustodyControl::from_probe(controls),
    )?;
    if controls {
        check_stopped_queue_controls(
            &original,
            cuts.rows(),
            tasks.rows(),
            &owners,
            enqueues.rows(),
            failure,
            &mut budget,
        )?;
    }
    relation.ok_or_else(mismatch)
}

// Both callers independently validate the original source relation of each
// selected task and the complete queue prefix before entering this layer.
fn check_physical_custody(
    original: &Original<'_, '_, '_>,
    bound: &SyntheticBoundCapture<'_, '_, '_>,
    (projection, enqueues): (Projection<'_>, &[ObservedEnqueue]),
    terminal: &ObservedTerminal<'_, '_, '_, '_>,
    budget: &mut ProjectionBudget,
    maximum_tasks: usize,
    control: CustodyControl,
) -> Result<Option<interference_graph::Relation>, ExecutionError> {
    let controls = control == CustodyControl::Probe;
    // Per selected action, the retained observer emits at most nine physical
    // event headers. A successful root delivery pops once after selection.
    let maximum_rows = maximum_tasks
        .checked_mul(9)
        .and_then(|rows| rows.checked_add(1))
        .ok_or_else(mismatch)?;
    let physical = bound
        .project_physical_events(maximum_rows, budget.work, budget.storage)
        .map_err(|_| mismatch())?;
    budget.charge(physical.resources())?;
    budget.charge((0, std::mem::size_of::<Original<'_, '_, '_>>()))?;
    if !physical.belongs_to(bound) || !std::ptr::eq(original.admitted.contract(), bound.contract())
    {
        return Err(mismatch());
    }
    let evidence = PhysicalEvidence {
        projection,
        enqueues,
        physical: physical.rows(),
    };
    budget.charge((0, operand_custody::SCRATCH_BYTES))?;
    let mut results = budget.buffer(call_holds::maximum_calls(
        original.admitted.contract().entry(),
    )?)?;
    operand_custody::validate(original, bound, evidence, terminal, controls, &mut results)?;
    if control == CustodyControl::RejectRecordOwner {
        let mut changed = budget.buffer(evidence.physical.len())?;
        original.work(evidence.physical.len())?;
        changed.extend_from_slice(evidence.physical);
        let row = changed
            .iter_mut()
            .find(|row| matches!(row.kind, PhysicalKind::WriteField(..)))
            .ok_or_else(mismatch)?;
        row.frame = Some(1);
        let fault = PhysicalEvidence {
            physical: &changed,
            ..evidence
        };
        record_custody::check(original, bound, fault, terminal, budget, false)?;
        return Err(mismatch());
    }
    record_custody::check(original, bound, evidence, terminal, budget, controls)?;
    if control == CustodyControl::RejectCallResult {
        let first = results.first_mut().ok_or_else(mismatch)?;
        for event in evidence.physical {
            original.work(1)?;
            // Actual Return source and actual result hold equal values at
            // the same interpreter position. Substitute only the boundary.
            if event.executing == Some(first.returned)
                && event.kind == PhysicalKind::Pop(first.index)
                && event.before == PhysicalImage::Available(first.value)
            {
                first.published = event.index;
                break;
            }
        }
    }
    call_holds::check(
        original,
        bound,
        evidence,
        terminal,
        budget,
        &results,
        (controls, control == CustodyControl::RejectHeldLifetime),
    )?;
    if matches!(original.admitted.contract().entry(), ROOT | TRAP) {
        fa10::check(
            original,
            evidence,
            terminal,
            budget,
            &results,
            (controls, control == CustodyControl::RejectFa10Source),
        )?;
    }
    match original.admitted.contract().entry() {
        ROOT => fa9::check(
            original,
            evidence,
            terminal,
            budget,
            &results,
            (controls, control == CustodyControl::RejectFa9Source),
        )?,
        FunctionId(4) | FunctionId(6) => {
            return interference::check(original, evidence, terminal, budget, controls).map(Some);
        }
        _ => (),
    }
    if matches!(original.admitted.contract().entry(), ROOT | TRAP) {
        return invocation::check(
            original,
            evidence,
            terminal,
            &results,
            budget,
            (controls, control == CustodyControl::RejectInvocationEdge),
        )
        .map(Some);
    }
    Ok(None)
}

fn check_queue_controls(
    original: &Original<'_, '_, '_>,
    cuts: &[ObservedCut],
    tasks: &[ObservedTask],
    owners: &[Owner],
    pushes: &[ObservedEnqueue],
    budget: &mut ProjectionBudget,
) -> Result<(), ExecutionError> {
    let mut altered = budget.buffer(pushes.len())?;
    altered.extend_from_slice(pushes);
    // Move one enqueue exactly onto the work's first required growth cut.
    // Matching task identity and counts still cannot justify the phase.
    let root = altered.first_mut().ok_or_else(mismatch)?;
    root.record_index = cuts
        .iter()
        .find(|cut| {
            cut.kind == ObservedCutKind::Storage(original.admitted.contract().schedule().machine[1])
        })
        .ok_or_else(mismatch)?
        .record_index;
    if queue_custody::validate(original, cuts, tasks, owners, &altered, None)
        != Err(queue_custody::invalid())
    {
        return Err(mismatch());
    }
    altered.copy_from_slice(pushes);
    if original.admitted.contract().entry() == TRAP {
        // Root and callee Return are both pending. Exchange their exact
        // descriptors, leaving count, raw chronology and enqueuers intact.
        let mut returns = altered
            .iter_mut()
            .filter(|push| push.kind == ObservedTaskKind::Return && matches!(push.frame, 0 | 2));
        let first = returns.next().ok_or_else(mismatch)?;
        let second = returns.next().ok_or_else(mismatch)?;
        if returns.next().is_some() || first.frame == second.frame {
            return Err(mismatch());
        }
        std::mem::swap(&mut first.frame, &mut second.frame);
        std::mem::swap(&mut first.origin_span, &mut second.origin_span);
    } else {
        // Keep the exact same static Commit but substitute an earlier
        // dynamic enqueuer at the same original assignment site.
        let mut first = None;
        let mut changed = false;
        for push in &mut altered {
            original.work(1)?;
            if !matches!(push.kind, ObservedTaskKind::Commit { field: Some(_), .. }) {
                continue;
            }
            if let Some((kind, origin, enqueuer)) = first {
                if (push.kind, push.origin_span) == (kind, origin)
                    && push.enqueued_by_task_record != enqueuer
                {
                    push.enqueued_by_task_record = enqueuer;
                    changed = true;
                    break;
                }
            } else {
                first = Some((push.kind, push.origin_span, push.enqueued_by_task_record));
            }
        }
        if !changed {
            return Err(mismatch());
        }
    }
    if queue_custody::validate(original, cuts, tasks, owners, &altered, None)
        != Err(queue_custody::invalid())
    {
        return Err(mismatch());
    }
    Ok(())
}

fn check_stopped_queue_controls(
    original: &Original<'_, '_, '_>,
    cuts: &[ObservedCut],
    tasks: &[ObservedTask],
    owners: &[Owner],
    pushes: &[ObservedEnqueue],
    failed_at: Option<usize>,
    budget: &mut ProjectionBudget,
) -> Result<(), ExecutionError> {
    // Swapping the pending RHS descriptor keeps its depth, count, timestamp,
    // and correct enqueuer. Its exact original expression still must match.
    let mut altered = budget.buffer(pushes.len().checked_add(1).ok_or_else(mismatch)?)?;
    altered.extend_from_slice(pushes);
    let selected = tasks.last().ok_or_else(mismatch)?;
    let ObservedTaskKind::Eval {
        expression: left, ..
    } = selected.kind
    else {
        return Err(mismatch());
    };
    let mut replaced = false;
    for push in &mut altered {
        original.work(1)?;
        if push.enqueued_by_task_record != selected.enqueued_by_task_record {
            continue;
        }
        match &mut push.kind {
            ObservedTaskKind::ShortCircuit {
                right_expression, ..
            } => {
                *right_expression = left;
                replaced = true;
            }
            ObservedTaskKind::Eval { expression, .. } if *expression != left => {
                *expression = left;
                replaced = true;
            }
            _ => (),
        }
    }
    if !replaced
        || queue_custody::validate(original, cuts, tasks, owners, &altered, failed_at)
            != Err(queue_custody::invalid())
    {
        return Err(mismatch());
    }
    altered.copy_from_slice(pushes);
    // Removing the selected task's append or duplicating it in place of a
    // different descriptor must fail locally even with unchanged cuts.
    let last = altered.pop().ok_or_else(mismatch)?;
    if queue_custody::validate(original, cuts, tasks, owners, &altered, failed_at)
        != Err(queue_custody::invalid())
    {
        return Err(mismatch());
    }
    altered.push(last);
    let (earlier, most_recent) = altered.split_at_mut(pushes.len() - 1);
    let same = earlier.last_mut().ok_or_else(mismatch)?;
    *same = most_recent[0];
    if queue_custody::validate(original, cuts, tasks, owners, &altered, failed_at)
        != Err(queue_custody::invalid())
    {
        return Err(mismatch());
    }
    altered.copy_from_slice(pushes);
    let stop = failed_at.ok_or_else(mismatch)?;
    let push = *pushes.last().ok_or_else(mismatch)?;
    if push.record_index >= stop {
        return Err(mismatch());
    }
    altered.push(ObservedEnqueue {
        record_index: stop.checked_add(1).ok_or_else(mismatch)?,
        enqueued_by_task_record: Some(selected.record_index),
        ..push
    });
    if queue_custody::validate(original, cuts, tasks, owners, &altered, failed_at)
        != Err(queue_custody::invalid())
    {
        return Err(mismatch());
    }
    Ok(())
}

/// Bind each lawful FC6 compute Session to the same admitted Contract and
/// independently checked nominal cut ledger. Each stopped row must match the
/// nominal prefix through its first failed source gate. Exhaustion and
/// pre-entry controls are handled separately by their own evidence checks.
pub(super) fn check(
    admitted: &AdmittedAttempt<'_, '_>,
    expected: &[ComputeCut],
) -> Result<(), ExecutionError> {
    check_with_controls(admitted, expected, false)
}

#[test]
fn compute_evidence_slice_reconciles_ordinary_backedges_and_rejects_wrong_owners() {
    super::plan::check_compute_interpreter(true).unwrap();
}

pub(super) fn check_compute_loop_stops(
    admitted: &AdmittedAttempt<'_, '_>,
    expected: &[ComputeCut],
) -> Result<(), ExecutionError> {
    let result = (|| {
        let cases = FixtureApproval::case_rows("compute").ok_or_else(mismatch)?;
        admitted.attempt().work(cases.len())?;
        let nominal = cases
            .into_iter()
            .find(|case| {
                case.boundary == Boundary::Semantic
                    && case.dimension == "fuel"
                    && case.controls.fuel == u64::from(REACHES)
            })
            .ok_or_else(mismatch)?;
        let original = Original::new(admitted)?;
        compute_loop_observations::check(&original, expected, nominal)
    })();
    result.map_err(|error| admitted.attempt().fail(error))
}

/// Compare every non-fuel limit window at both legal endpoints and selected
/// distinct fuel boundaries with the original ordinary interpreter. All fuel
/// singleton configurations also execute normally and must return the expected
/// resource kind; only the selected fuel probes carry exact diagnostic rows.
pub(super) fn check_compute_frontier_stops(
    admitted: &AdmittedAttempt<'_, '_>,
    expected: &[ComputeCut],
) -> Result<(), ExecutionError> {
    use super::compute_limit_frontier;
    const FUEL_PROBES: [u64; 9] = [1, 26, 31, 1_647, 1_648, 1_654, 1_667, 1_673, 1_674];
    let result = (|| {
        let frontier = compute_limit_frontier::derive(expected)?;
        let cases = FixtureApproval::case_rows("compute").ok_or_else(mismatch)?;
        admitted.attempt().work(cases.len())?;
        let nominal = cases
            .into_iter()
            .find(|case| {
                case.boundary == Boundary::Semantic
                    && case.dimension == "fuel"
                    && case.controls.fuel == u64::from(REACHES)
            })
            .ok_or_else(mismatch)?;
        let original = Original::new(admitted)?;
        let fit = interpreter_capture_fit::advice(admitted, nominal)?;
        let issuer = NonceIssuer::new(30 + FUEL_PROBES.len()).map_err(|_| mismatch())?;
        let retained = admitted.contract();
        let compare = fit.comparison();
        let ledger = Ledger::Compute(expected);
        let mut probes = 0;
        let mut fuel_runs = 0;
        for window in frontier.windows() {
            original.work(1)?;
            if window.kind == NextGate::Fuel {
                let limits = window.limits(window.first)?;
                let result = crate::execution::execute(retained.executable, ROOT, limits);
                if window.first != window.last
                    || !matches!(
                        result,
                        Err(ExecutionError {
                            kind: ErrorKind::ConfiguredLimit("steps"),
                            ..
                        })
                    )
                {
                    return Err(mismatch());
                }
                fuel_runs += 1;
                if !FUEL_PROBES.contains(&window.first) {
                    continue;
                }
            }
            let tag = match window.kind {
                NextGate::Fuel => 4,
                NextGate::CallDepth => 5,
                NextGate::ExpressionDepth => 6,
                NextGate::Storage => 7,
            };
            let semantic = *expected.get(window.cut).ok_or_else(mismatch)?;
            let endpoints = [
                Some(window.first),
                (window.first != window.last).then_some(window.last),
            ];
            for cap in endpoints.into_iter().flatten() {
                let limits = window.limits(cap)?;
                let issued = issuer.issue_synthetic().map_err(|_| mismatch())?;
                let nonce = issued.value();
                let guard = SyntheticCaptureGuard::arm_synthetic(issued, compare.work)
                    .map_err(|_| mismatch())?;
                let mut session = Session::new(retained, limits, fit.observation())?;
                let _ = session.advance();
                let bound = guard
                    .validate(&session, retained, nonce, compare)
                    .map_err(|_| mismatch())?;
                let mut budget = ProjectionBudget {
                    work: compare.work,
                    storage: compare.storage,
                };
                budget.charge(bound.resources())?;
                let cuts = bound
                    .project_cuts(fit.maximum_cuts(), budget.work, budget.storage)
                    .map_err(|_| mismatch())?;
                budget.charge(cuts.resources())?;
                let tasks = bound
                    .project_tasks(fit.maximum_tasks(), budget.work, budget.storage)
                    .map_err(|_| mismatch())?;
                budget.charge(tasks.resources())?;
                let publications = bound
                    .project_publications(PUBLICATIONS, budget.work, budget.storage)
                    .map_err(|_| mismatch())?;
                budget.charge(publications.resources())?;
                let mut owners = budget.buffer(tasks.rows().len())?;
                let prefix = reconcile(
                    &original,
                    ledger,
                    Projection {
                        cuts: cuts.rows(),
                        tasks: tasks.rows(),
                        publications: publications.rows(),
                    },
                    limits,
                    &mut owners,
                )?;
                let enqueues = bound
                    .project_enqueues(fit.maximum_tasks(), budget.work, budget.storage)
                    .map_err(|_| mismatch())?;
                budget.charge(enqueues.resources())?;
                budget.charge((0, queue_custody::SCRATCH_BYTES))?;
                let (failed_at, primary) = prefix.failure.ok_or_else(mismatch)?;
                queue_custody::validate(
                    &original,
                    cuts.rows(),
                    tasks.rows(),
                    &owners,
                    enqueues.rows(),
                    Some(failed_at),
                )?;
                let terminal = bound
                    .project_terminal(fit.maximum_cuts(), budget.work, budget.storage)
                    .map_err(|_| mismatch())?;
                budget.charge((terminal.work, terminal.storage))?;
                let failed = terminal.failed_cut.ok_or_else(mismatch)?;
                if prefix.semantic_cuts != window.cut + 1
                    || prefix.trap_transition.is_some()
                    || primary != tag
                    || terminal.primary_tag != tag
                    || failed.record_index != failed_at
                    || !terminal.final_cut.terminal
                    || (semantic.operation == 0
                        && semantic.site == CutSite::Frame
                        && terminal.final_cut.frame_count != 0)
                    || (semantic.operation == 0
                        && semantic.site == CutSite::Queue
                        && terminal.final_cut.frame_count != 1)
                {
                    return Err(mismatch());
                }
                probes += 1;
                eprintln!("compute frontier {:?} {}: failed cut {} at operation {} {:?}, fuel {}, storage {}, frames {}", window.kind, cap, window.cut, semantic.operation, semantic.site, terminal.final_cut.fuel_observed, terminal.final_cut.actual_storage, terminal.final_cut.frame_count);
            }
        }
        if fuel_runs != 1_674 || probes != 39 {
            return Err(mismatch());
        }
        eprintln!("compute frontier ordinary executions: {fuel_runs} fuel-cap primary outcomes; {probes} exact diagnostic stops with checked cuts and queue custody");
        Ok(())
    })();
    result.map_err(|error| admitted.attempt().fail(error))
}

pub(super) fn check_with_controls(
    admitted: &AdmittedAttempt<'_, '_>,
    expected: &[ComputeCut],
    controls: bool,
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    if attempt.root() != ROOT || admitted.contract().entry() != ROOT {
        return Err(mismatch());
    }
    let result = (|| {
        const LAWFUL_CASES: usize = 12;
        let cases = FixtureApproval::case_rows("compute").ok_or_else(mismatch)?;
        let issuer = NonceIssuer::new(LAWFUL_CASES + if controls { 3 } else { 0 })
            .map_err(|_| mismatch())?;
        let original = Original::new(admitted)?;
        let mut count = 0usize;
        let mut controlled = false;
        let mut paths = None;
        for case in cases {
            attempt.work(1)?;
            if case.boundary != Boundary::Semantic {
                continue;
            }
            count = count.checked_add(1).ok_or_else(mismatch)?;
            let nominal = case.dimension == "fuel" && case.controls.fuel == u64::from(REACHES);
            if nominal && std::mem::replace(&mut controlled, true) {
                return Err(mismatch());
            }
            if nominal {
                compute_seed_failures::check(&original, expected, case, controls)?;
            }
            let relation = check_case(
                &original,
                Ledger::Compute(expected),
                case,
                &issuer,
                CustodyControl::from_probe(controls && nominal),
            )?;
            merge_path(&original, &mut paths, relation)?;
            if controls && nominal {
                for fuel in [14, 37, 38] {
                    check_case(
                        &original,
                        Ledger::Compute(expected),
                        case,
                        &issuer,
                        CustodyControl::BindingFuel(fuel),
                    )?;
                }
            }
        }
        if count != LAWFUL_CASES || !controlled {
            return Err(mismatch());
        }
        invocation::check_abstract_assignment(&original, &paths.ok_or_else(mismatch)?, controls)
    })();
    result.map_err(|error| attempt.fail(error))
}

pub(super) fn reject_fa9_source_control(
    admitted: &AdmittedAttempt<'_, '_>,
    expected: &[ComputeCut],
) -> Result<(), ExecutionError> {
    reject_compute_custody_control(admitted, expected, CustodyControl::RejectFa9Source)
}

pub(super) fn reject_fa10_compute_source_control(
    admitted: &AdmittedAttempt<'_, '_>,
    expected: &[ComputeCut],
) -> Result<(), ExecutionError> {
    reject_compute_custody_control(admitted, expected, CustodyControl::RejectFa10Source)
}

pub(super) fn reject_invocation_edge_control(
    admitted: &AdmittedAttempt<'_, '_>,
    expected: &TrapCutLedger,
) -> Result<(), ExecutionError> {
    reject_trap_custody_control(admitted, expected, CustodyControl::RejectInvocationEdge)
}

fn merge_path(
    original: &Original<'_, '_, '_>,
    accumulated: &mut Option<interference_graph::Relation>,
    relation: interference_graph::Relation,
) -> Result<(), ExecutionError> {
    if let Some(paths) = accumulated {
        paths.merge(original, &relation)
    } else {
        *accumulated = Some(relation);
        Ok(())
    }
}

pub(super) fn reject_fa10_trap_source_control(
    admitted: &AdmittedAttempt<'_, '_>,
    expected: &TrapCutLedger,
) -> Result<(), ExecutionError> {
    reject_trap_custody_control(admitted, expected, CustodyControl::RejectFa10Source)
}

fn reject_compute_custody_control(
    admitted: &AdmittedAttempt<'_, '_>,
    expected: &[ComputeCut],
    control: CustodyControl,
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    let result = (|| {
        let original = Original::new(admitted)?;
        let cases = FixtureApproval::case_rows("compute").ok_or_else(mismatch)?;
        let issuer = NonceIssuer::new(1).map_err(|_| mismatch())?;
        attempt.work(cases.len())?;
        let nominal = cases
            .into_iter()
            .find(|case| {
                case.boundary == Boundary::Semantic
                    && case.dimension == "fuel"
                    && case.controls.fuel == u64::from(REACHES)
            })
            .ok_or_else(mismatch)?;
        check_case(
            &original,
            Ledger::Compute(expected),
            nominal,
            &issuer,
            control,
        )
        .map(|_| ())
    })();
    result.map_err(|error| attempt.fail(error))
}

/// Match the trap's own capture to the checked nominal ledger. Exhausting a
/// configured limit must stop at the first matching failed gate. A nominal
/// range error is an independently checked cut-free terminal transition.
pub(super) fn check_trap(
    admitted: &AdmittedAttempt<'_, '_>,
    expected: &TrapCutLedger,
    controls: bool,
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    if attempt.root() != TRAP || admitted.contract().entry() != TRAP {
        return Err(mismatch());
    }
    expected.require(admitted)?;
    let result = (|| {
        const LAWFUL_CASES: usize = 8;
        let cases = FixtureApproval::case_rows("trap").ok_or_else(mismatch)?;
        let issuer = NonceIssuer::new(LAWFUL_CASES).map_err(|_| mismatch())?;
        let original = Original::new(admitted)?;
        let mut count = 0usize;
        let mut paths = None;
        for case in cases {
            attempt.work(1)?;
            if case.boundary == Boundary::Semantic {
                count = count.checked_add(1).ok_or_else(mismatch)?;
                let relation = check_case(
                    &original,
                    Ledger::Trap(expected),
                    case,
                    &issuer,
                    CustodyControl::from_probe(
                        controls && case.dimension == "fuel" && case.controls.fuel == 18,
                    ),
                )?;
                merge_path(&original, &mut paths, relation)?;
            }
        }
        if count != LAWFUL_CASES {
            return Err(mismatch());
        }
        invocation::check_abstract_assignment(&original, &paths.ok_or_else(mismatch)?, controls)
    })();
    result.map_err(|error| attempt.fail(error))
}

// Exercise the ordinary accounted failure handoff at the first checker that
// observes a deliberately crossed record-local frame.
pub(super) fn reject_record_owner_control(
    admitted: &AdmittedAttempt<'_, '_>,
    expected: &TrapCutLedger,
) -> Result<(), ExecutionError> {
    reject_trap_custody_control(admitted, expected, CustodyControl::RejectRecordOwner)
}

pub(super) fn reject_call_result_control(
    admitted: &AdmittedAttempt<'_, '_>,
    expected: &TrapCutLedger,
) -> Result<(), ExecutionError> {
    reject_trap_custody_control(admitted, expected, CustodyControl::RejectCallResult)
}

pub(super) fn reject_held_lifetime_control(
    admitted: &AdmittedAttempt<'_, '_>,
    expected: &TrapCutLedger,
) -> Result<(), ExecutionError> {
    reject_trap_custody_control(admitted, expected, CustodyControl::RejectHeldLifetime)
}

fn reject_trap_custody_control(
    admitted: &AdmittedAttempt<'_, '_>,
    expected: &TrapCutLedger,
    control: CustodyControl,
) -> Result<(), ExecutionError> {
    expected.require(admitted)?;
    let attempt = admitted.attempt();
    let result = (|| {
        let cases = FixtureApproval::case_rows("trap").ok_or_else(mismatch)?;
        let mut selected = None;
        for case in cases {
            attempt.work(1)?;
            if case.boundary == Boundary::Semantic
                && case.dimension == "fuel"
                && case.controls.fuel == 18
                && selected.replace(case).is_some()
            {
                return Err(mismatch());
            }
        }
        let issuer = NonceIssuer::new(1).map_err(|_| mismatch())?;
        check_case(
            &Original::new(admitted)?,
            Ledger::Trap(expected),
            selected.ok_or_else(mismatch)?,
            &issuer,
            control,
        )
        .map(|_| ())
    })();
    result.map_err(|error| attempt.fail(error))
}

#[test]
fn ev2_seed_held_lifetimes_through_actual_storage_neighbors() {
    use super::{
        admit::admit_accounted,
        fixture::{Fixture, Request},
    };
    use crate::execution::machine::conformance::Incomplete;

    let request = Request::new(Fixture::prepare(Fixture::frozen_bytes()).unwrap(), TRAP).unwrap();
    let nominal = FixtureApproval::case_rows("trap")
        .unwrap()
        .into_iter()
        .find(|case| {
            case.boundary == Boundary::Semantic
                && case.dimension == "fuel"
                && case.controls.fuel == 18
        })
        .unwrap();
    // The first publication is reachable at 1104. The second is reachable
    // at 1152. The builder's field-vector cut is the first request for 1200;
    // the builder and seed Return publications request that same total.
    let neighbors = [
        (1103, 1056, 48, 0),
        (1104, 1104, 48, 1),
        (1151, 1104, 48, 1),
        (1152, 1152, 48, 2),
        (1199, 1152, 48, 2),
        (1200, 1200, 64, 3),
    ];
    let issuer = NonceIssuer::new(neighbors.len()).unwrap();
    for (limit, before, bytes, stage) in neighbors {
        let attempt = request.begin_attempt(4_000_000, 20_000_000).unwrap();
        {
            let admitted = admit_accounted(&attempt).unwrap();
            let original = Original::new(&admitted).unwrap();
            // Borrow the nominal diagnostic ceiling for these smaller
            // focused Sessions. The FC6 descriptor table remains intact.
            let fit = interpreter_capture_fit::advice(&admitted, nominal).unwrap();
            let comparison = fit.comparison();
            let issued = issuer.issue_synthetic().unwrap();
            let nonce = issued.value();
            let guard = SyntheticCaptureGuard::arm_synthetic(issued, comparison.work).unwrap();
            let limits = ExecutionLimits {
                steps: 18,
                working_storage: limit,
                call_depth: 2,
                expression_depth: 2,
                ..ExecutionLimits::default()
            };
            let contract = admitted.contract();
            let mut session = Session::new(contract, limits, fit.observation()).unwrap();
            assert!(session.advance().is_err(), "storage {limit}");
            let bound = guard
                .validate(&session, contract, nonce, comparison)
                .unwrap();
            let mut budget = ProjectionBudget {
                work: comparison.work,
                storage: comparison.storage,
            };
            budget.charge(bound.resources()).unwrap();
            let cuts = bound
                .project_cuts(fit.maximum_cuts(), budget.work, budget.storage)
                .unwrap();
            budget.charge(cuts.resources()).unwrap();
            let tasks = bound
                .project_tasks(fit.maximum_tasks(), budget.work, budget.storage)
                .unwrap();
            budget.charge(tasks.resources()).unwrap();
            let publications = bound
                .project_publications(fit.maximum_tasks(), budget.work, budget.storage)
                .unwrap();
            budget.charge(publications.resources()).unwrap();
            let enqueues = bound
                .project_enqueues(fit.maximum_tasks(), budget.work, budget.storage)
                .unwrap();
            budget.charge(enqueues.resources()).unwrap();
            let terminal = bound
                .project_terminal(fit.maximum_cuts(), budget.work, budget.storage)
                .unwrap();
            budget.charge((terminal.work, terminal.storage)).unwrap();
            let failed = terminal.failed_cut.unwrap();
            let selected = tasks.rows().last().unwrap();
            let final_frame = terminal.final_frame.unwrap();
            assert_eq!(terminal.primary_tag, 7, "storage {limit}");
            assert_eq!(
                failed.kind,
                ObservedCutKind::Storage(bytes),
                "storage {limit}"
            );
            assert_eq!(failed.actual_storage, before, "storage {limit}");
            assert_eq!(terminal.final_cut.actual_storage, before);
            assert!(selected.record_index < failed.record_index);
            assert_eq!(final_frame.raw_frame, selected.frame);
            assert_eq!(terminal.final_cut.value_count, selected.operand_count);

            let mut owners = budget.buffer(tasks.rows().len()).unwrap();
            let mut occurrence = 1;
            for _ in tasks.rows() {
                let selection = select_task(&original, tasks.rows(), &owners, occurrence).unwrap();
                owners.push(selection.owner);
                occurrence += u32::from(selection.reaches);
            }
            budget.charge((0, queue_custody::SCRATCH_BYTES)).unwrap();
            queue_custody::validate(
                &original,
                cuts.rows(),
                tasks.rows(),
                &owners,
                enqueues.rows(),
                Some(failed.record_index),
            )
            .unwrap();

            let seed = FunctionId(0);
            let step = FunctionId(1);
            let left = Some(ObservedOperand::Range(crate::hir::RangeTypeId(1), 64));
            let right = Some(ObservedOperand::Range(crate::hir::RangeTypeId(0), 10));
            let body = original
                .body(seed, contract.executable.function(seed).unwrap().entry())
                .unwrap();
            let Terminator::Return { value } = body.terminator() else {
                panic!("missing original seed Return");
            };
            let ExprKind::RecordConstruct { fields, .. } = &value.kind else {
                panic!("missing original seed constructor");
            };
            match stage {
                0 | 1 => {
                    let ObservedTaskKind::Eval { expression, .. } = selected.kind else {
                        panic!("storage {limit} stopped outside the expected child publication");
                    };
                    assert_eq!(final_frame.function, seed);
                    assert!(std::ptr::eq(
                        original.expression(expression).unwrap(),
                        &fields[stage].value
                    ));
                    assert_eq!(
                        selected.top_operands,
                        [None, if stage == 0 { None } else { left }]
                    );
                }
                2 => {
                    let ObservedTaskKind::Record {
                        fields: observed, ..
                    } = selected.kind
                    else {
                        panic!("storage {limit} stopped outside the expected constructor reserve");
                    };
                    assert_eq!(final_frame.function, seed);
                    assert_eq!(
                        observed.map(|(field, _)| field),
                        [fields[0].field, fields[1].field]
                    );
                    assert_eq!(selected.top_operands, [left, right]);
                    assert!(matches!(
                        bound.constructor_children(selected.record_index, budget.work),
                        Err(Incomplete::InvalidState)
                    ));
                }
                3 => {
                    assert_eq!(final_frame.function, TRAP);
                    assert!(matches!(selected.kind, ObservedTaskKind::Invoke {
                        function, arguments: 1, ..
                    } if function == step));
                    assert_eq!(
                        selected.top_operands,
                        [
                            None,
                            Some(ObservedOperand::Range(crate::hir::RangeTypeId(0), 999))
                        ]
                    );
                }
                _ => unreachable!(),
            }
            check_physical_custody(
                &original,
                &bound,
                (
                    Projection {
                        cuts: cuts.rows(),
                        tasks: tasks.rows(),
                        publications: publications.rows(),
                    },
                    enqueues.rows(),
                ),
                &terminal,
                &mut budget,
                fit.maximum_tasks(),
                CustodyControl::Ordinary,
            )
            .unwrap();
        }
        attempt.finish_closed().unwrap();
    }
}

#[test]
fn ev2_trap_step_return_fuel_denial_retains_callee_without_queuing_operand() {
    use super::{
        admit::admit_accounted,
        fixture::{Fixture, Request},
    };

    let request = Request::new(Fixture::prepare(Fixture::frozen_bytes()).unwrap(), TRAP).unwrap();
    let nominal = FixtureApproval::case_rows("trap")
        .unwrap()
        .into_iter()
        .find(|case| {
            case.boundary == Boundary::Semantic
                && case.dimension == "fuel"
                && case.controls.fuel == 18
        })
        .unwrap();
    let attempt = request.begin_attempt(4_000_000, 20_000_000).unwrap();
    {
        let admitted = admit_accounted(&attempt).unwrap();
        let contract = admitted.contract();
        let original = Original::new(&admitted).unwrap();
        let fit = interpreter_capture_fit::advice(&admitted, nominal).unwrap();
        let comparison = fit.comparison();
        let issuer = NonceIssuer::new(1).unwrap();
        let issued = issuer.issue_synthetic().unwrap();
        let nonce = issued.value();
        let guard = SyntheticCaptureGuard::arm_synthetic(issued, comparison.work).unwrap();
        let limits = ExecutionLimits {
            steps: 14,
            working_storage: 1264,
            call_depth: 2,
            expression_depth: 2,
            ..ExecutionLimits::default()
        };
        let mut session = Session::new(contract, limits, fit.observation()).unwrap();
        assert!(session.advance().is_err());
        let bound = guard
            .validate(&session, contract, nonce, comparison)
            .unwrap();
        let mut budget = ProjectionBudget {
            work: comparison.work,
            storage: comparison.storage,
        };
        budget.charge(bound.resources()).unwrap();
        let cuts = bound
            .project_cuts(fit.maximum_cuts(), budget.work, budget.storage)
            .unwrap();
        budget.charge(cuts.resources()).unwrap();
        let tasks = bound
            .project_tasks(fit.maximum_tasks(), budget.work, budget.storage)
            .unwrap();
        budget.charge(tasks.resources()).unwrap();
        let enqueues = bound
            .project_enqueues(fit.maximum_tasks(), budget.work, budget.storage)
            .unwrap();
        budget.charge(enqueues.resources()).unwrap();
        let terminal = bound
            .project_terminal(fit.maximum_cuts(), budget.work, budget.storage)
            .unwrap();
        budget.charge((terminal.work, terminal.storage)).unwrap();

        let mut owners = budget.buffer(tasks.rows().len()).unwrap();
        let mut occurrence = 1;
        for _ in tasks.rows() {
            let selection = select_task(&original, tasks.rows(), &owners, occurrence).unwrap();
            owners.push(selection.owner);
            occurrence += u32::from(selection.reaches);
        }
        let failed = terminal.failed_cut.unwrap();
        budget.charge((0, queue_custody::SCRATCH_BYTES)).unwrap();
        queue_custody::validate(
            &original,
            cuts.rows(),
            tasks.rows(),
            &owners,
            enqueues.rows(),
            Some(failed.record_index),
        )
        .unwrap();

        let selected = tasks.rows().last().unwrap();
        let final_frame = terminal.final_frame.unwrap();
        let owner = owners.last().unwrap();
        let Source::Site(site) = owner.source else {
            panic!("fuel denial did not select an original MIR site");
        };
        assert_eq!(site.role, Role::Terminator);
        assert_eq!(site.function, FunctionId(1));
        let body = original.body(site.function, site.block).unwrap();
        let Terminator::Return { value } = body.terminator() else {
            panic!("fuel denial did not select the callee Return");
        };
        assert!(matches!(
            value.kind,
            ExprKind::Binary {
                op: BinaryOp::Subtract,
                ..
            }
        ));
        assert_eq!(site.statement, body.statements().len());
        assert_eq!(selected.kind, ObservedTaskKind::Drive);
        // Drive was enqueued at the call site. The fuel cut belongs to the
        // original callee terminator selected when Drive executes.
        assert_eq!(owner.origin.span, failed.origin);
        assert_eq!(owner.occurrence, 14);
        assert_eq!(selected.frame, final_frame.raw_frame);
        assert_eq!(final_frame.function, site.function);
        assert_eq!(final_frame.parent_frame, selected.parent_frame);
        assert_eq!(selected.parent_frame, Some(0));
        assert!(selected.record_index < failed.record_index);
        assert_eq!(terminal.primary_tag, 4);
        assert_eq!(failed.kind, ObservedCutKind::Fuel);
        assert_eq!(failed.fuel_observed, 14);
        assert_eq!(failed.frame_count, 2);
        assert_eq!((failed.value_count, failed.task_count), (0, 1));
        assert_eq!(failed.actual_storage, 1264);
        assert_eq!(terminal.final_cut.fuel_observed, failed.fuel_observed);
        assert_eq!(terminal.final_cut.frame_count, failed.frame_count);
        assert_eq!(terminal.final_cut.value_count, failed.value_count);
        assert_eq!(terminal.final_cut.task_count, failed.task_count);
        assert_eq!(terminal.final_cut.actual_storage, failed.actual_storage);
        assert!(enqueues
            .rows()
            .iter()
            .all(|row| row.enqueued_by_task_record != Some(selected.record_index)));

        let slots = bound
            .project_final_slots(2, budget.work, budget.storage)
            .unwrap();
        budget.charge(slots.resources()).unwrap();
        let definition = contract.executable.program.functions()[site.function.0]
            .as_ordinary()
            .unwrap();
        let [parameter] = definition.parameters.as_slice() else {
            panic!("expected the original step parameter");
        };
        assert!(slots.rows().iter().any(|slot| {
            slot.frame == final_frame.raw_frame
                && slot.place == Place::Parameter(*parameter)
                && slot.state == 1
                && slot.value == FinalSlotValue::Range(crate::hir::RangeTypeId(0), 999)
        }));

        let publications = bound
            .project_publications(fit.maximum_tasks(), budget.work, budget.storage)
            .unwrap();
        budget.charge(publications.resources()).unwrap();
        check_physical_custody(
            &original,
            &bound,
            (
                Projection {
                    cuts: cuts.rows(),
                    tasks: tasks.rows(),
                    publications: publications.rows(),
                },
                enqueues.rows(),
            ),
            &terminal,
            &mut budget,
            fit.maximum_tasks(),
            CustodyControl::Ordinary,
        )
        .unwrap();
    }
    attempt.finish_closed().unwrap();
}

#[test]
fn ev2_trap_step_binary_observes_actual_fuel_neighbors_and_range_trap() {
    use super::{
        admit::admit_accounted,
        fixture::{Fixture, Request},
    };

    let request = Request::new(Fixture::prepare(Fixture::frozen_bytes()).unwrap(), TRAP).unwrap();
    let attempt = request.begin_attempt(4_000_000, 20_000_000).unwrap();
    {
        let admitted = admit_accounted(&attempt).unwrap();
        let contract = admitted.contract();
        let original = Original::new(&admitted).unwrap();
        let root = contract.executable.function(TRAP).unwrap();
        let root_body = original.body(TRAP, root.entry()).unwrap();
        let Terminator::Return { value: call } = root_body.terminator() else {
            panic!("expected the original trap Return");
        };
        let ExprKind::Call {
            function,
            arguments,
        } = &call.kind
        else {
            panic!("expected the pending step Call");
        };
        let [argument] = arguments.as_slice() else {
            panic!("expected one admitted argument");
        };
        let ExprKind::FormedRangeLiteral(input) = argument.kind else {
            panic!("expected a formed range argument");
        };
        let function = *function;
        let callee = contract.executable.function(function).unwrap();
        let body = original.body(function, callee.entry()).unwrap();
        let declaration = contract.executable.program.function(function);
        let [parameter] = declaration.as_ordinary().unwrap().parameters.as_slice() else {
            panic!("expected the admitted step parameter");
        };
        let Terminator::Return { value: binary } = body.terminator() else {
            panic!("expected the original step Return");
        };
        let ExprKind::Binary {
            op: BinaryOp::Subtract,
            left,
            right,
        } = &binary.kind
        else {
            panic!("expected the pending subtraction");
        };
        let (ExprType::Range(range), ExprKind::IntegerLiteral(raw)) = (binary.ty, &right.kind)
        else {
            panic!("expected the formed subtraction type and lowered literal");
        };
        assert!(matches!(left.kind, ExprKind::Parameter(actual) if actual == *parameter));
        assert_eq!(left.ty, binary.ty);
        assert_eq!(argument.ty, binary.ty);
        assert_eq!(right.ty, ExprType::IntegerLiteral);
        let range_def = &contract.executable.program.ranges()[range.0];
        let result = i128::from(input) - i128::from(*raw);
        assert_eq!(range_def.id, range);
        assert!((range_def.min..=range_def.max).contains(&input));
        assert!(result > i128::from(range_def.max));

        // On this admitted straight-line path every Contract site and every
        // entry is charged once. The arithmetic continuation adds no charge.
        for &function in contract.functions() {
            let body = contract.executable.function(function).unwrap();
            assert_eq!(body.blocks().len(), 1);
            assert!(matches!(
                body.block(body.entry()).terminator(),
                Terminator::Return { .. }
            ));
        }
        assert!(body.statements().is_empty());
        let unit = contract.schema().fuel_unit();
        let reaches = u64::try_from(contract.functions().len() + contract.sites().len()).unwrap();
        let nominal_fuel = reaches * unit;
        let before_binary = nominal_fuel - 3 * unit;
        let nominal = FixtureApproval::case_rows("trap")
            .unwrap()
            .into_iter()
            .find(|case| {
                case.boundary == Boundary::Semantic
                    && case.dimension == "fuel"
                    && case.controls.fuel == nominal_fuel
            })
            .unwrap();
        let [frame_bytes, task_bytes, value_bytes, slot_bytes, _, field_bytes, ..] =
            contract.schedule().machine;
        // Seed has already left. Retained capacities are two frames, six
        // Tasks and two values, plus the root record and callee parameter.
        let storage =
            2 * frame_bytes + 6 * task_bytes + 2 * value_bytes + 2 * slot_bytes + 2 * field_bytes;
        assert_eq!(
            u64::try_from(storage).unwrap(),
            nominal.controls.logical_storage
        );
        let fit = interpreter_capture_fit::advice(&admitted, nominal).unwrap();
        let comparison = fit.comparison();
        let issuer = NonceIssuer::new(4).unwrap();
        let operands = [binary, left.as_ref(), right.as_ref()];
        let ordinals = operands.map(|expr| original.expression_ordinal(expr).unwrap());
        let source_sites = ordinals.map(|ordinal| original.ordinal(ordinal).unwrap());

        for (stage, (pending_tasks, live_values)) in
            [(2, 0), (4, 0), (3, 1), (2, 0)].into_iter().enumerate()
        {
            let fuel = before_binary + (stage as u64) * unit;
            let limits = ExecutionLimits {
                steps: fuel,
                working_storage: storage,
                call_depth: 2,
                expression_depth: 2,
                ..ExecutionLimits::default()
            };
            let issued = issuer.issue_synthetic().unwrap();
            let nonce = issued.value();
            let guard = SyntheticCaptureGuard::arm_synthetic(issued, comparison.work).unwrap();
            let mut session = Session::new(contract, limits, fit.observation()).unwrap();
            assert!(session.advance().is_err(), "fuel {fuel}");
            let bound = guard
                .validate(&session, contract, nonce, comparison)
                .unwrap();
            assert!(std::ptr::eq(bound.contract(), contract));
            let mut budget = ProjectionBudget {
                work: comparison.work,
                storage: comparison.storage,
            };
            budget.charge(bound.resources()).unwrap();
            let cuts = bound
                .project_cuts(fit.maximum_cuts(), budget.work, budget.storage)
                .unwrap();
            budget.charge(cuts.resources()).unwrap();
            let tasks = bound
                .project_tasks(fit.maximum_tasks(), budget.work, budget.storage)
                .unwrap();
            budget.charge(tasks.resources()).unwrap();
            let enqueues = bound
                .project_enqueues(fit.maximum_tasks(), budget.work, budget.storage)
                .unwrap();
            budget.charge(enqueues.resources()).unwrap();
            let publications = bound
                .project_publications(fit.maximum_tasks(), budget.work, budget.storage)
                .unwrap();
            budget.charge(publications.resources()).unwrap();
            let terminal = bound
                .project_terminal(fit.maximum_cuts(), budget.work, budget.storage)
                .unwrap();
            budget.charge((terminal.work, terminal.storage)).unwrap();

            let mut owners = budget.buffer(tasks.rows().len()).unwrap();
            let mut occurrence = 1;
            for _ in tasks.rows() {
                let selection = select_task(&original, tasks.rows(), &owners, occurrence).unwrap();
                owners.push(selection.owner);
                occurrence += u32::from(selection.reaches);
            }
            budget.charge((0, queue_custody::SCRATCH_BYTES)).unwrap();
            queue_custody::validate(
                &original,
                cuts.rows(),
                tasks.rows(),
                &owners,
                enqueues.rows(),
                terminal.failed_cut.map(|cut| cut.record_index),
            )
            .unwrap();

            let final_frame = terminal.final_frame.unwrap();
            assert_eq!(
                (
                    final_frame.function,
                    final_frame.block,
                    final_frame.parent_frame
                ),
                (function, callee.entry(), Some(0))
            );
            let mut evals = [None; 3];
            for (child, (&site, &ordinal)) in source_sites.iter().zip(&ordinals).enumerate() {
                let depth = if child == 0 { 1 } else { 2 };
                let expected = ObservedTaskKind::Eval {
                    expression: ordinal,
                    depth,
                };
                let mut observed =
                    tasks
                        .rows()
                        .iter()
                        .zip(&owners)
                        .enumerate()
                        .filter(|(_, (task, owner))| {
                            task.kind == expected && owner.source == Source::Site(site)
                        });
                if child > stage {
                    assert!(observed.next().is_none());
                    continue;
                }
                let (position, (task, owner)) = observed.next().unwrap();
                assert!(observed.next().is_none());
                assert_eq!(
                    (task.frame, task.parent_frame),
                    (final_frame.raw_frame, Some(0))
                );
                evals[child] = Some(*task);
                let next_task = tasks
                    .rows()
                    .get(position + 1)
                    .map_or(terminal.final_cut.record_index, |next| next.record_index);
                let mut selected_cuts = cuts.rows().iter().filter(|cut| {
                    task.record_index < cut.record_index
                        && cut.record_index < next_task
                        && !matches!(cut.kind, ObservedCutKind::Transition)
                });
                let charged = selected_cuts.next().unwrap();
                assert_eq!(charged.kind, ObservedCutKind::Fuel);
                assert_eq!(charged.fuel_observed, before_binary + (child as u64) * unit);
                assert_eq!(
                    (charged.origin, charged.expression, charged.limits),
                    (owner.origin.span, owner.expression, limits)
                );
                assert_eq!(charged.actual_storage, storage);
                if child < stage {
                    let admitted = selected_cuts.next().unwrap();
                    assert_eq!(
                        admitted.kind,
                        ObservedCutKind::ExpressionDepth(depth as usize)
                    );
                    assert_eq!(admitted.fuel_observed, charged.fuel_observed + unit);
                    if child != 0 {
                        let publish = selected_cuts.next().unwrap();
                        assert_eq!(publish.kind, ObservedCutKind::Storage(0));
                        assert_eq!(publish.actual_storage, storage);
                        assert_eq!(publish.value_count, child - 1);
                    }
                } else {
                    assert_eq!(
                        terminal.failed_cut.unwrap().record_index,
                        charged.record_index
                    );
                }
                assert!(
                    selected_cuts.next().is_none(),
                    "extra eval cut at fuel {fuel}"
                );
            }

            let binary_eval = evals[0].unwrap();
            let producer = binary_eval.enqueued_by_task_record.unwrap();
            let position = tasks
                .rows()
                .iter()
                .position(|task| task.record_index == producer)
                .unwrap();
            assert!(matches!(owners[position].source, Source::Site(site)
                if site.role == Role::Terminator && site.function == function
                    && site.block == callee.entry() && site.statement == body.statements().len()));
            assert_eq!(tasks.rows()[position].kind, ObservedTaskKind::Drive);
            let pending = cuts
                .rows()
                .iter()
                .find(|cut| {
                    cut.kind == ObservedCutKind::Transition
                        && binary_eval.enqueued_record < cut.record_index
                        && cut.record_index < binary_eval.record_index
                })
                .unwrap();
            assert_eq!(
                (
                    pending.fuel_observed,
                    pending.frame_count,
                    pending.task_count,
                    pending.value_count,
                    pending.actual_storage
                ),
                (before_binary, 2, 3, 0, storage)
            );
            if let Some(left) = evals[1] {
                assert_eq!(left.enqueued_by_task_record, Some(binary_eval.record_index));
                assert_eq!(left.top_operands, [None; 2]);
                if let Some(right) = evals[2] {
                    assert_eq!(
                        right.enqueued_by_task_record,
                        Some(binary_eval.record_index)
                    );
                    assert!(left.record_index < right.record_index);
                    assert_eq!(
                        right.top_operands,
                        [None, Some(ObservedOperand::Range(range, input))]
                    );
                }
            }

            let final_cut = terminal.final_cut;
            assert!(final_cut.terminal);
            assert_eq!(
                (
                    final_cut.fuel_observed,
                    final_cut.frame_count,
                    final_cut.task_count,
                    final_cut.value_count,
                    final_cut.actual_storage
                ),
                (fuel, 2, pending_tasks, live_values, storage)
            );
            assert_eq!(terminal.successful_call_depth_max, 2);
            assert_eq!(terminal.successful_expression_depth_max, 2);
            let slots = bound
                .project_final_slots(2, budget.work, budget.storage)
                .unwrap();
            budget.charge(slots.resources()).unwrap();
            assert!(slots
                .rows()
                .iter()
                .any(|slot| slot.frame == final_frame.raw_frame
                    && slot.place == Place::Parameter(*parameter)
                    && slot.state == 1
                    && slot.value == FinalSlotValue::Range(range, input)));

            let last = tasks.rows().last().unwrap();
            if stage == operands.len() {
                assert_eq!(terminal.primary_tag, 3);
                assert!(terminal.failed_cut.is_none());
                let transition = cuts
                    .rows()
                    .iter()
                    .find(|cut| {
                        cut.kind == ObservedCutKind::Transition
                            && cut.terminal
                            && last.record_index < cut.record_index
                    })
                    .unwrap();
                trapped_state(
                    &original,
                    &bound,
                    nominal,
                    &terminal,
                    (last, *owners.last().unwrap()),
                    transition.record_index,
                )
                .unwrap();
                assert_eq!(last.enqueued_by_task_record, Some(binary_eval.record_index));
            } else {
                assert_eq!(terminal.primary_tag, 4);
                assert_eq!(*last, evals[stage].unwrap());
            }
            check_physical_custody(
                &original,
                &bound,
                (
                    Projection {
                        cuts: cuts.rows(),
                        tasks: tasks.rows(),
                        publications: publications.rows(),
                    },
                    enqueues.rows(),
                ),
                &terminal,
                &mut budget,
                fit.maximum_tasks(),
                CustodyControl::Ordinary,
            )
            .unwrap();
            eprintln!(
                "step Binary fuel {fuel}: primary {}, frames {}, pending tasks {}, values {}, storage {}",
                terminal.primary_tag,
                final_cut.frame_count,
                final_cut.task_count,
                final_cut.value_count,
                final_cut.actual_storage,
            );
        }
    }
    attempt.finish_closed().unwrap();
}

#[test]
fn ev2_no_let_interference_checks_each_prefix_and_canonical_assignment() {
    use super::{
        admit::admit_accounted,
        fixture::{Fixture, Request},
    };
    for (root, id, fuel, census) in [
        ("short", FunctionId(4), 4, (3, 1, 3, 2)),
        ("wide_trap", FunctionId(6), 8, (4, 4, 5, 3)),
    ] {
        let request = Request::new(Fixture::prepare(Fixture::frozen_bytes()).unwrap(), id).unwrap();
        let attempt = request.begin_attempt(4_000_000, 20_000_000).unwrap();
        {
            let admitted = admit_accounted(&attempt).unwrap();
            let original = Original::new(&admitted).unwrap();
            let mut cases = FixtureApproval::case_rows(root).unwrap();
            if id == FunctionId(6) {
                cases.push(FixtureApproval::fa4_wide_storage_case());
            }
            let issuer = NonceIssuer::new(cases.len() + 1).unwrap();
            let nominal = *cases
                .iter()
                .find(|case| {
                    case.boundary == Boundary::Semantic
                        && case.dimension == "fuel"
                        && case.controls.fuel == fuel
                })
                .unwrap();
            let capture = |case: Case| {
                let fit = interpreter_capture_fit::advice(&admitted, case).unwrap();
                let comparison = fit.comparison();
                let issue = issuer.issue_synthetic().unwrap();
                let nonce = issue.value();
                let guard = SyntheticCaptureGuard::arm_synthetic(issue, comparison.work).unwrap();
                let limits = ExecutionLimits {
                    steps: case.controls.fuel,
                    call_depth: usize::try_from(case.controls.call_depth).unwrap(),
                    expression_depth: usize::try_from(case.controls.expression_depth).unwrap(),
                    working_storage: usize::try_from(case.controls.logical_storage).unwrap(),
                    ..ExecutionLimits::default()
                };
                let mut session =
                    Session::new(admitted.contract(), limits, fit.observation()).unwrap();
                let _ = session.advance();
                let bound = guard
                    .validate(&session, admitted.contract(), nonce, comparison)
                    .unwrap();
                let (work, storage) = bound.resources();
                let (work, storage) = (comparison.work - work, comparison.storage - storage);
                let terminal = bound
                    .project_terminal(fit.maximum_cuts(), work, storage)
                    .unwrap();
                short_wide_relation(
                    &admitted,
                    &bound,
                    fit,
                    &terminal,
                    (work - terminal.work, storage - terminal.storage),
                    false,
                )
                .unwrap()
            };
            let mut relation = capture(nominal);
            assert_eq!(relation.summary(), census);
            for case in cases
                .into_iter()
                .filter(|case| case.boundary == Boundary::Semantic)
            {
                let prefix = capture(case);
                relation.contains(&original, &prefix).unwrap();
                eprintln!(
                    "{root} {} {:?} {:?}",
                    case.dimension,
                    case.controls,
                    prefix.summary()
                );
            }
            // These small checks use the same cutoff as the admitted
            // comparison path, independently of carrier space.
            let limits = interpreter_capture_fit::advice(&admitted, nominal)
                .unwrap()
                .comparison();
            let mut budget = ProjectionBudget {
                work: limits.work,
                storage: limits.storage,
            };
            if id == FunctionId(4) {
                let forced = interference_short::forced(&original, &mut budget, true).unwrap();
                assert_eq!(forced.summary(), (7, 12, 7, 5));
                let mut reverse = forced.clone();
                reverse.merge(&original, &relation).unwrap();
                relation.merge(&original, &forced).unwrap();
                assert_eq!(relation, reverse);
                assert_eq!(relation.summary(), (9, 13, 10, 5));
            }
            let sites = interference_sites::sites(&original, &mut budget).unwrap();
            let allocation = relation.assignment(&original, &sites, true).unwrap();
            assert_eq!(allocation.used, if id == FunctionId(4) { 5 } else { 3 });
            let expected_rows: &[u8] = if id == FunctionId(4) {
                &[0, 1, 0, 0, 0, 1, 0, 2, 0, 1, 3, 4]
            } else {
                &[0, 0, 0, 1, 2, 0]
            };
            assert_eq!(&allocation.rows[..sites.len()], expected_rows);
            eprintln!("{root} relation={relation:?}");
            eprintln!(
                "{root} rows={:?} sites={sites:?}",
                &allocation.rows[..sites.len()]
            );
        }
        attempt.finish_closed().unwrap();
    }
}
