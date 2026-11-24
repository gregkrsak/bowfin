//! Pre-emission proof of the original compute work projection. Source MIR
//! drives the walk. Installed templates and acquired diagnostic cuts are
//! checked against it; neither can choose a branch or a work predecessor.

use super::{
    accounted_compute_cut_ledger::{ComputeCut, CutSite},
    accounted_machine_next::NextGate,
    compute_plan,
    plan::{
        self, Completion, CompletionDisposition, CompletionTarget, CutKind, EventCondition,
        EventKind, EventOperand, LimitSuffix, NativePlanV1, OperationFacts, PlanRole,
        ReachRelationship, SuspensionReason, TemplateStep,
    },
};
use crate::{
    execution::{contract::Contract, ExecutionError},
    hir::{ExprKind, ExprType, FunctionId, TypedExpr},
    mir::{BasicBlockId, OriginKind, Statement, Terminator},
};

const NONE: u32 = u32::MAX;
const NO_OPERAND: u16 = u16::MAX;
const OPERATIONS: usize = 40;
const WORK_DEPTH: usize = 7;

fn mismatch() -> ExecutionError {
    ExecutionError::integrity("N1 original compute EV2 work chronology")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Work {
    id: u32,
    operation: u32,
    occurrence: u32,
    activation: u32,
    parent_activation: u32,
}

impl Work {
    fn index(self) -> usize {
        self.operation as usize
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ActivationUnwind {
    pub(super) activation: u32,
    pub(super) parent_activation: u32,
    /// The innermost open ancestor in this activation. The selected work
    /// itself is excluded, including when its fuel cut was denied.
    pub(super) ancestor: u32,
}

#[derive(Clone, Copy)]
pub(super) struct CutWork {
    pub(super) cut: ComputeCut,
    pub(super) template_index: usize,
    pub(super) occurrence: u32,
    pub(super) work: u32,
    pub(super) open_count: usize,
    pub(super) unwind: [Option<ActivationUnwind>; 2],
    selected: Work,
    cut_activation: u32,
}

#[derive(Clone, Copy)]
struct Link {
    work: Work,
    parent: Option<Work>,
    producer: u32,
    ordinal: u16,
    arity: u16,
    selected_target: Option<BasicBlockId>,
}

impl Link {
    fn relationship(self) -> ReachRelationship {
        let parent = self.parent.map_or(NONE, |work| work.operation);
        ReachRelationship {
            operation: self.work.operation,
            parent_operation: parent,
            operand_ordinal: self.ordinal,
            parent_operand_arity: self.arity,
            continuation_operation: parent,
            producer_operation: self.producer,
            selected_target: self.selected_target,
        }
    }
}

struct Cursor<'a> {
    steps: &'a [TemplateStep],
    next: usize,
    branch: Option<bool>,
}

fn projected(kind: EventKind) -> bool {
    matches!(
        kind,
        EventKind::Cut
            | EventKind::OpReached
            | EventKind::OpSuspend
            | EventKind::OpComplete
            | EventKind::ActivationEnter
            | EventKind::ActivationLeave
            | EventKind::Branch
            | EventKind::ReturnDeliver
            | EventKind::LimitStop
            | EventKind::RangeTrap
            | EventKind::ShortCircuit
            | EventKind::Terminal
    )
}

impl<'a> Cursor<'a> {
    fn skip(&mut self, growth: bool) -> Result<(), ExecutionError> {
        while let Some(row) = self.steps.get(self.next) {
            if projected(row.kind)
                && ((row.condition == EventCondition::OnGrowth
                    && (row.kind, row.cut) != (EventKind::Cut, Some(CutKind::LogicalStorage)))
                    || (matches!(
                        row.condition,
                        EventCondition::OnBranchTrue | EventCondition::OnBranchFalse
                    ) && row.kind != EventKind::OpComplete))
            {
                return Err(mismatch());
            }
            let excluded = match row.condition {
                EventCondition::OnGrowth => !growth,
                EventCondition::OnBranchTrue => self.branch == Some(false),
                EventCondition::OnBranchFalse => self.branch == Some(true),
                _ => false,
            };
            if projected(row.kind) && !excluded {
                break;
            }
            self.next += 1;
        }
        Ok(())
    }

    fn take(
        &mut self,
        kind: EventKind,
        growth: bool,
    ) -> Result<(usize, &'a TemplateStep), ExecutionError> {
        self.skip(growth)?;
        let index = self.next;
        let row = self.steps.get(index).ok_or_else(mismatch)?;
        if row.kind != kind
            || (row.condition == EventCondition::OnGrowth) != growth
            || matches!(
                row.condition,
                EventCondition::OnFailure | EventCondition::OnTrap
            )
            || (self.branch.is_none()
                && matches!(
                    row.condition,
                    EventCondition::OnBranchTrue | EventCondition::OnBranchFalse
                ))
        {
            return Err(mismatch());
        }
        self.next += 1;
        Ok((index, row))
    }

    fn finish(mut self) -> Result<(), ExecutionError> {
        self.skip(false)?;
        if self.next != self.steps.len() {
            return Err(mismatch());
        }
        Ok(())
    }
}

#[derive(Default)]
struct Counts {
    reached: usize,
    suspended: usize,
    completed: usize,
    entered: usize,
    left: usize,
    branches: usize,
    deliveries: usize,
    terminals: usize,
}

impl Counts {
    fn expected(&self) -> bool {
        [
            self.reached,
            self.suspended,
            self.completed,
            self.entered,
            self.left,
            self.branches,
            self.deliveries,
            self.terminals,
        ] == [1675, 1157, 1675, 66, 66, 129, 1, 1]
    }
}

#[derive(Clone, Copy)]
struct OpenWork {
    work: Work,
    // Entry work exists after selection, but the activation first exists
    // after the frame reservation and its activation-enter event.
    entered: bool,
}

struct Walker<'p, 'c, 's, F, C> {
    plan: &'p NativePlanV1<'p>,
    retained: &'c Contract<'s>,
    cuts: &'p [ComputeCut],
    select_facts: F,
    visit_cut: C,
    colors: [Option<u16>; OPERATIONS],
    stack: Vec<OpenWork>,
    limit_counts: [u32; OPERATIONS],
    counts: Counts,
    cut_cursor: usize,
    next_work: u32,
    next_activation: u32,
    iterations: Vec<compute_plan::ComputeIteration>,
    iteration: usize,
    header: BasicBlockId,
    body: BasicBlockId,
}

fn pack(low: u32, high: u32) -> u64 {
    u64::from(low) | (u64::from(high) << 32)
}

struct Bind {
    work: Work,
    parent_work: u32,
    continuation: u32,
    producer: u32,
    child_work: Option<u32>,
    next_work: Option<u32>,
    branch: Option<(u32, BasicBlockId)>,
    delivery: Option<(u16, [i64; 2])>,
    fuel: u64,
    high_water: u64,
}

impl Bind {
    fn new(link: Link) -> Self {
        Self {
            work: link.work,
            parent_work: link.parent.map_or(0, |work| work.id),
            continuation: link.parent.map_or(NONE, |work| work.operation),
            producer: link.producer,
            child_work: None,
            next_work: None,
            branch: None,
            delivery: None,
            fuel: 0,
            high_water: 0,
        }
    }

    fn resolve(&self, expression: &EventOperand) -> Option<u64> {
        use EventOperand::*;
        Some(match expression {
            Constant(value) => *value,
            WorkId => u64::from(self.work.id),
            ParentWorkId => u64::from(self.parent_work),
            ChildWorkId => u64::from(self.child_work?),
            NextWorkId => u64::from(self.next_work?),
            ContinuationOperation => u64::from(self.continuation),
            ProducerOperation => u64::from(self.producer),
            ActivationId => u64::from(self.work.activation),
            ParentActivationId => u64::from(self.work.parent_activation),
            SelectedEdge => u64::from(self.branch?.0),
            SelectedBlock => self.branch?.1 .0 as u64,
            ValueBits { slot, half } => {
                let (expected, fields) = self.delivery?;
                if *slot != expected {
                    return None;
                }
                *fields.get(usize::from(*half))? as u64
            }
            CurrentFuel => self.fuel,
            StorageHighWater => self.high_water,
            Pack32(low, high) => pack(
                u32::try_from(self.resolve(low)?).ok()?,
                u32::try_from(self.resolve(high)?).ok()?,
            ),
            Pack16(low, high) => {
                u64::from(u16::try_from(self.resolve(low)?).ok()?)
                    | (u64::from(u16::try_from(self.resolve(high)?).ok()?) << 16)
            }
            Pack32_16_16(low, middle, high) => {
                u64::from(u32::try_from(self.resolve(low)?).ok()?)
                    | (u64::from(u16::try_from(self.resolve(middle)?).ok()?) << 32)
                    | (u64::from(u16::try_from(self.resolve(high)?).ok()?) << 48)
            }
            _ => return None,
        })
    }

    fn matches(&self, row: &TemplateStep, activation: u32, subject: u32, data: [u64; 2]) -> bool {
        self.resolve(&row.activation) == Some(u64::from(activation))
            && self.resolve(&row.subject) == Some(u64::from(subject))
            && self.resolve(&row.payload0) == Some(data[0])
            && self.resolve(&row.payload1) == Some(data[1])
    }
}

impl<'p, F, C> Walker<'p, '_, '_, F, C>
where
    F: Fn(usize, u32) -> Option<&'p OperationFacts>,
    C: FnMut(CutWork) -> Result<(), ExecutionError>,
{
    fn source_position(
        &self,
        function: FunctionId,
        block: BasicBlockId,
        statement: usize,
        role: PlanRole,
    ) -> Result<u32, ExecutionError> {
        let mut matched = self.plan.operations.iter().enumerate().filter(|(_, op)| {
            (op.function, op.block, op.statement, op.role) == (function, block, statement, role)
        });
        let (index, _) = matched.next().ok_or_else(mismatch)?;
        if matched.next().is_some() {
            return Err(mismatch());
        }
        u32::try_from(index).map_err(|_| mismatch())
    }

    fn expression_position(&self, expression: &TypedExpr) -> Result<u32, ExecutionError> {
        let mut mentions = self
            .retained
            .expressions()
            .iter()
            .filter(|(original, _)| std::ptr::eq(*original, expression));
        let (_, site) = mentions.next().ok_or_else(mismatch)?;
        if mentions.next().is_some() {
            return Err(mismatch());
        }
        let mut matched =
            self.plan.operations.iter().enumerate().filter(|(_, op)| {
                op.contract_site == Some(*site) && op.role == PlanRole::Expression
            });
        let (index, _) = matched.next().ok_or_else(mismatch)?;
        if matched.next().is_some() {
            return Err(mismatch());
        }
        u32::try_from(index).map_err(|_| mismatch())
    }

    fn first(&self, function: FunctionId, block: BasicBlockId) -> Result<u32, ExecutionError> {
        let definition = self.retained.executable.function(function)?;
        let role = if definition.block(block).statements().is_empty() {
            PlanRole::Terminator
        } else {
            PlanRole::Statement
        };
        self.source_position(function, block, 0, role)
    }

    fn start(&mut self, mut link: Link, entry: bool) -> Result<(Link, Cursor<'p>), ExecutionError> {
        let visit = self
            .limit_counts
            .get_mut(link.work.index())
            .ok_or_else(mismatch)?;
        *visit = visit.checked_add(1).ok_or_else(mismatch)?;
        if self.next_work != link.work.id
            || self.stack.len() == WORK_DEPTH
            || self.stack.last().map(|row| row.work) != link.parent
        {
            return Err(mismatch());
        }
        self.next_work += 1;
        link.work.occurrence = *visit;
        let facts = (self.select_facts)(link.work.index(), *visit).ok_or_else(mismatch)?;
        let mut cursor = Cursor {
            steps: &facts.template,
            next: 0,
            branch: None,
        };
        self.stack.push(OpenWork {
            work: link.work,
            entered: !entry,
        });
        let ambient = if entry {
            link.work.parent_activation
        } else {
            link.work.activation
        };
        self.cut(
            &mut cursor,
            link.work,
            NextGate::Fuel,
            CutSite::Charge,
            ambient,
        )?;
        let (_, row) = cursor.take(EventKind::OpReached, false)?;
        let context = Bind::new(link);
        let relation = link.relationship();
        if !self.plan.relationships.contains(&relation)
            || !context.matches(
                row,
                ambient,
                link.work.id,
                [
                    pack(
                        context.parent_work,
                        u32::from(link.ordinal) | (u32::from(link.arity) << 16),
                    ),
                    pack(context.continuation, link.producer),
                ],
            )
        {
            return Err(mismatch());
        }
        self.counts.reached += 1;
        Ok((link, cursor))
    }

    fn link(
        &self,
        operation: u32,
        parent: Option<Work>,
        producer: u32,
        operand: (u16, u16),
        activation: (u32, u32),
        selected_target: Option<BasicBlockId>,
    ) -> Link {
        Link {
            work: Work {
                id: self.next_work,
                operation,
                occurrence: 0,
                activation: activation.0,
                parent_activation: activation.1,
            },
            parent,
            producer,
            ordinal: operand.0,
            arity: operand.1,
            selected_target,
        }
    }

    fn ordinary_child(
        &self,
        parent: Work,
        operation: u32,
        operand: (u16, u16),
        selected_target: Option<BasicBlockId>,
        producer: u32,
    ) -> Link {
        self.link(
            operation,
            Some(parent),
            producer,
            operand,
            (parent.activation, parent.parent_activation),
            selected_target,
        )
    }

    fn unwind(&self) -> Result<[Option<ActivationUnwind>; 2], ExecutionError> {
        let mut rows = [None; 2];
        let mut used = 0;
        for (distance, open) in self.stack.iter().rev().enumerate() {
            if !open.entered {
                continue;
            }
            let work = open.work;
            if used > 0 {
                let row: &mut ActivationUnwind = rows[used - 1].as_mut().ok_or_else(mismatch)?;
                if row.activation == work.activation {
                    if distance > 0 && row.ancestor == NONE {
                        row.ancestor = work.operation;
                    }
                    continue;
                }
            }
            *rows.get_mut(used).ok_or_else(mismatch)? = Some(ActivationUnwind {
                activation: work.activation,
                parent_activation: work.parent_activation,
                ancestor: if distance == 0 { NONE } else { work.operation },
            });
            used += 1;
        }
        Ok(rows)
    }

    fn cut(
        &mut self,
        cursor: &mut Cursor<'p>,
        work: Work,
        kind: NextGate,
        site: CutSite,
        activation: u32,
    ) -> Result<(), ExecutionError> {
        let (index, row) = cursor.take(EventKind::Cut, site == CutSite::Queue)?;
        let cut = *self.cuts.get(self.cut_cursor).ok_or_else(mismatch)?;
        let facts = self
            .plan
            .operations
            .get(work.index())
            .ok_or_else(mismatch)?;
        let source = self
            .stack
            .iter()
            .rev()
            .map(|open| &self.plan.operations[open.work.index()])
            .find(|operation| operation.role != PlanRole::Expression)
            .ok_or_else(mismatch)?;
        let origin = match source.role {
            PlanRole::Entry => OriginKind::FunctionBoundary,
            PlanRole::Statement => OriginKind::Statement,
            PlanRole::Terminator => source.origin_kind,
            PlanRole::Expression => return Err(mismatch()),
        };
        let (tag, expected_kind, before, attempted) = match kind {
            NextGate::Fuel => (
                1,
                CutKind::Fuel,
                EventOperand::CurrentFuel,
                EventOperand::AttemptedFuel,
            ),
            NextGate::CallDepth => (
                2,
                CutKind::CallDepth,
                EventOperand::PriorCallDepth,
                EventOperand::CallDepth,
            ),
            NextGate::ExpressionDepth => (
                3,
                CutKind::ExpressionDepth,
                EventOperand::PriorExpressionDepth,
                EventOperand::ExpressionDepth,
            ),
            NextGate::Storage => (
                4,
                CutKind::LogicalStorage,
                EventOperand::CurrentStorage,
                EventOperand::AttemptedStorage,
            ),
        };
        let mut context = Bind::new(Link {
            work,
            parent: None,
            producer: NONE,
            ordinal: NO_OPERAND,
            arity: 0,
            selected_target: None,
        });
        context.fuel = cut.before;
        if (cut.operation, cut.occurrence, cut.kind, cut.site)
            != (work.operation, work.id - 1, kind, site)
            || (cut.origin.kind, cut.origin.span) != (origin, source.origin)
            || cut.expression != facts.expression.as_ref().map(|expression| expression.span)
            || row.cut != Some(expected_kind)
            || row.growth_component != (site == CutSite::Queue).then_some(0)
            || context.resolve(&row.activation) != Some(u64::from(activation))
            || row.subject != EventOperand::Constant(tag)
            || row.payload0 != before
            || row.payload1 != attempted
        {
            return Err(mismatch());
        }
        match kind {
            NextGate::Fuel
                if cut.before == u64::from(work.id - 1)
                    && cut.before.checked_add(self.retained.schema().fuel_unit())
                        == Some(cut.prospective) =>
            {
                ()
            }
            NextGate::CallDepth
                if cut.before == (activation != 0) as u64 && cut.before + 1 == cut.prospective =>
            {
                ()
            }
            NextGate::ExpressionDepth if cut.before + 1 == cut.prospective => (),
            NextGate::Storage => (),
            _ => return Err(mismatch()),
        }
        let unwind = self.unwind()?;
        (self.visit_cut)(CutWork {
            cut,
            template_index: index,
            occurrence: work.occurrence,
            work: work.id,
            open_count: self.stack.len(),
            unwind,
            selected: work,
            cut_activation: activation,
        })?;
        self.cut_cursor += 1;
        Ok(())
    }

    fn storage(
        &mut self,
        cursor: &mut Cursor<'p>,
        work: Work,
        site: CutSite,
    ) -> Result<(), ExecutionError> {
        self.cut(cursor, work, NextGate::Storage, site, work.activation)
    }

    fn suspend(
        &mut self,
        cursor: &mut Cursor<'p>,
        owner: Link,
        child: Link,
        reason: SuspensionReason,
    ) -> Result<(), ExecutionError> {
        let (_, row) = cursor.take(EventKind::OpSuspend, false)?;
        let mut context = Bind::new(owner);
        context.child_work = Some(child.work.id);
        let tag = match reason {
            SuspensionReason::Child => 1,
            SuspensionReason::Call => 2,
            SuspensionReason::Control => 3,
        };
        if row.child != Some(child.work.index())
            || row.suspension_reason != Some(reason)
            || !context.matches(
                row,
                owner.work.activation,
                owner.work.id,
                [
                    pack(child.work.id, child.work.operation),
                    pack(owner.work.operation, tag),
                ],
            )
        {
            return Err(mismatch());
        }
        self.counts.suspended += 1;
        Ok(())
    }

    fn finish_work(
        &mut self,
        cursor: &mut Cursor<'p>,
        link: Link,
        successor: Option<Link>,
        disposition: CompletionDisposition,
        slot: Option<u16>,
    ) -> Result<(), ExecutionError> {
        let (_, row) = cursor.take(EventKind::OpComplete, false)?;
        let target = if let Some(successor) = successor {
            CompletionTarget::Fresh {
                relationship: successor.relationship(),
            }
        } else if let Some(parent) = link.parent {
            CompletionTarget::ResumeParent {
                parent_operation: parent.operation,
            }
        } else {
            CompletionTarget::NoSuccessor
        };
        let (next_work, next_operation) = if let Some(successor) = successor {
            (successor.work.id, successor.work.operation)
        } else {
            link.parent
                .map_or((0, NONE), |parent| (parent.id, parent.operation))
        };
        let tag = match disposition {
            CompletionDisposition::Value => 1,
            CompletionDisposition::Control => 2,
            CompletionDisposition::NoValue => 3,
            CompletionDisposition::Terminal => 4,
        };
        let mut context = Bind::new(link);
        context.next_work = Some(next_work);
        if row.completion
            != Some(Completion {
                disposition,
                result_slot: slot,
                target,
            })
            || !context.matches(
                row,
                link.work.activation,
                link.work.id,
                [
                    pack(tag, slot.map_or(NONE, u32::from)),
                    pack(next_work, next_operation),
                ],
            )
            || self.stack.pop().map(|frame| frame.work) != Some(link.work)
        {
            return Err(mismatch());
        }
        self.counts.completed += 1;
        Ok(())
    }

    fn color(&self, operation: u32) -> Result<u16, ExecutionError> {
        self.colors
            .get(operation as usize)
            .copied()
            .flatten()
            .ok_or_else(mismatch)
    }

    fn expression_child(
        &mut self,
        cursor: &mut Cursor<'p>,
        parent: Link,
        expression: &TypedExpr,
        operand: (u16, u16),
        reason: SuspensionReason,
        depth: u64,
    ) -> Result<(), ExecutionError> {
        let child = self.ordinary_child(
            parent.work,
            self.expression_position(expression)?,
            operand,
            None,
            parent.work.operation,
        );
        self.suspend(cursor, parent, child, reason)?;
        self.expression(child, expression, depth)
    }

    fn expression(
        &mut self,
        link: Link,
        value: &TypedExpr,
        depth: u64,
    ) -> Result<(), ExecutionError> {
        let (link, mut rows) = self.start(link, false)?;
        let measure = self.cuts.get(self.cut_cursor).ok_or_else(mismatch)?;
        if (measure.before, measure.prospective) != (depth - 1, depth) {
            return Err(mismatch());
        }
        self.cut(
            &mut rows,
            link.work,
            NextGate::ExpressionDepth,
            CutSite::Depth,
            link.work.activation,
        )?;
        match &value.kind {
            ExprKind::Call {
                function,
                arguments,
            } => {
                if let [argument] = arguments.as_slice() {
                    self.expression_child(
                        &mut rows,
                        link,
                        argument,
                        (0, 1),
                        SuspensionReason::Child,
                        depth + 1,
                    )?;
                } else if !arguments.is_empty() {
                    return Err(mismatch());
                }
                let callee = self.retained.executable.function(*function)?;
                let child = self.link(
                    self.source_position(*function, callee.entry(), usize::MAX, PlanRole::Entry)?,
                    Some(link.work),
                    link.work.operation,
                    (NO_OPERAND, 0),
                    (self.next_activation, link.work.activation),
                    None,
                );
                self.suspend(&mut rows, link, child, SuspensionReason::Call)?;
                self.function(child, *function, arguments.len() as u16)?;
            }
            ExprKind::Binary { left, right, .. } => {
                for (expression, ordinal) in [(&**left, 0), (&**right, 1)] {
                    self.expression_child(
                        &mut rows,
                        link,
                        expression,
                        (ordinal, 2),
                        SuspensionReason::Child,
                        depth + 1,
                    )?;
                }
                self.storage(&mut rows, link.work, CutSite::ValuePublication)?;
            }
            ExprKind::RecordConstruct { fields, .. } => {
                let [left, right] = fields.as_slice() else {
                    return Err(mismatch());
                };
                for _ in 0..2 {
                    self.storage(&mut rows, link.work, CutSite::Queue)?;
                }
                for (expression, ordinal) in [(&left.value, 0), (&right.value, 1)] {
                    self.expression_child(
                        &mut rows,
                        link,
                        expression,
                        (ordinal, 2),
                        SuspensionReason::Child,
                        depth + 1,
                    )?;
                }
                self.storage(&mut rows, link.work, CutSite::RecordFields)?;
                self.storage(&mut rows, link.work, CutSite::ValuePublication)?;
            }
            ExprKind::Local(_) if matches!(value.ty, ExprType::Record(_)) => {
                self.storage(&mut rows, link.work, CutSite::MoveLookup)?;
                self.storage(&mut rows, link.work, CutSite::ValuePublication)?;
            }
            ExprKind::IntegerLiteral(_)
            | ExprKind::FormedRangeLiteral(_)
            | ExprKind::Parameter(_)
            | ExprKind::Local(_)
            | ExprKind::CopyFieldRead { .. } => {
                self.storage(&mut rows, link.work, CutSite::ValuePublication)?;
            }
            _ => return Err(mismatch()),
        }
        let slot = self.color(link.work.operation)?;
        self.finish_work(
            &mut rows,
            link,
            None,
            CompletionDisposition::Value,
            Some(slot),
        )?;
        rows.finish()
    }

    fn statement(
        &mut self,
        link: Link,
        statement: &Statement,
        next: u32,
    ) -> Result<Link, ExecutionError> {
        let (link, mut rows) = self.start(link, false)?;
        match statement {
            Statement::Let { initializer, .. } => {
                self.storage(&mut rows, link.work, CutSite::LocalLookup)?;
                // The initial binding is the first root body operation. Its
                // Commit and initializer grow the otherwise retained queue.
                if link
                    .parent
                    .is_some_and(|parent| parent.operation == link.producer)
                {
                    for _ in 0..2 {
                        self.storage(&mut rows, link.work, CutSite::Queue)?;
                    }
                }
                self.expression_child(
                    &mut rows,
                    link,
                    initializer,
                    (0, 1),
                    SuspensionReason::Child,
                    1,
                )?;
                self.storage(&mut rows, link.work, CutSite::LocalPublication)?;
            }
            Statement::CopyFieldAssign { value, .. } => {
                self.expression_child(&mut rows, link, value, (0, 1), SuspensionReason::Child, 1)?;
                self.storage(&mut rows, link.work, CutSite::FieldLookup)?;
            }
            _ => return Err(mismatch()),
        }
        let entry = link.parent.ok_or_else(mismatch)?;
        let successor =
            self.ordinary_child(entry, next, (NO_OPERAND, 0), None, link.work.operation);
        self.finish_work(
            &mut rows,
            link,
            Some(successor),
            CompletionDisposition::NoValue,
            None,
        )?;
        rows.finish()?;
        Ok(successor)
    }

    fn branch(
        &mut self,
        link: Link,
        rows: &mut Cursor<'p>,
        condition: &TypedExpr,
        selected: bool,
        function: FunctionId,
        source: BasicBlockId,
        target: BasicBlockId,
    ) -> Result<(), ExecutionError> {
        let operand = self.expression_position(condition)?;
        self.expression_child(rows, link, condition, (0, 1), SuspensionReason::Control, 1)?;
        let edge = plan::selected_branch_edge(self.plan, function, source, selected)?;
        let (_, row) = rows.take(EventKind::Branch, false)?;
        let mut context = Bind::new(link);
        context.branch = Some((edge.id, target));
        let predicate = u64::from(selected);
        context.delivery = Some((self.color(operand)?, [i64::from(selected), 0]));
        if edge.target != target
            || !context.matches(
                row,
                link.work.activation,
                edge.id,
                [predicate, target.0 as u64],
            )
        {
            return Err(mismatch());
        }
        rows.branch = Some(selected);
        self.counts.branches += 1;
        Ok(())
    }

    fn return_value(
        &mut self,
        link: Link,
        entry: Link,
        mut rows: Cursor<'p>,
        value: &TypedExpr,
        result: u16,
    ) -> Result<Cursor<'p>, ExecutionError> {
        let caller = entry.parent.map_or(NONE, |parent| parent.operation);
        // Seed is the only nullary nonroot call in this closure. Its Return
        // schedules the third pending task growth outside the constructor.
        if entry.work.activation == 2 {
            self.storage(&mut rows, link.work, CutSite::Queue)?;
        }
        self.expression_child(&mut rows, link, value, (0, 1), SuspensionReason::Child, 1)?;
        self.storage(&mut rows, link.work, CutSite::ReturnPublication)?;
        let (_, leave) = rows.take(EventKind::ActivationLeave, false)?;
        let mut context = Bind::new(link);
        if !context.matches(
            leave,
            entry.work.parent_activation,
            entry.work.activation,
            [
                pack(link.work.operation, caller),
                pack(u32::from(result), 1),
            ],
        ) {
            return Err(mismatch());
        }
        self.counts.left += 1;
        if entry.parent.is_none() {
            let last = self.iterations.last().ok_or_else(mismatch)?;
            let fields = [last.after_x, last.after_left];
            let (_, delivered) = rows.take(EventKind::ReturnDeliver, false)?;
            context.delivery = Some((result, fields));
            if !context.matches(
                delivered,
                entry.work.activation,
                u32::from(result),
                fields.map(|value| value as u64),
            ) {
                return Err(mismatch());
            }
            self.counts.deliveries += 1;
        }
        self.finish_work(
            &mut rows,
            link,
            None,
            CompletionDisposition::Value,
            Some(result),
        )?;
        Ok(rows)
    }

    fn function(
        &mut self,
        entry: Link,
        function: FunctionId,
        arguments: u16,
    ) -> Result<(), ExecutionError> {
        let definition = self.retained.executable.function(function)?;
        let (entry, mut entry_rows) = self.start(entry, true)?;
        let ambient = entry.work.parent_activation;
        self.cut(
            &mut entry_rows,
            entry.work,
            NextGate::CallDepth,
            CutSite::Depth,
            ambient,
        )?;
        self.cut(
            &mut entry_rows,
            entry.work,
            NextGate::Storage,
            CutSite::Frame,
            ambient,
        )?;
        let caller = entry.parent.map_or(NONE, |parent| parent.operation);
        let result = entry
            .parent
            .map(|call| self.color(call.operation))
            .transpose()?;
        let (_, enter) = entry_rows.take(EventKind::ActivationEnter, false)?;
        let context = Bind::new(entry);
        let argument_slot = u32::from(arguments) | (u32::from(result.unwrap_or(NO_OPERAND)) << 16);
        if entry.work.activation != self.next_activation
            || !context.matches(
                enter,
                ambient,
                entry.work.activation,
                [pack(function.0 as u32, caller), pack(caller, argument_slot)],
            )
        {
            return Err(mismatch());
        }
        self.stack.last_mut().ok_or_else(mismatch)?.entered = true;
        self.next_activation += 1;
        self.counts.entered += 1;
        if entry.parent.is_none() {
            self.storage(&mut entry_rows, entry.work, CutSite::Queue)?;
        }
        let mut block = definition.entry();
        let first = self.first(function, block)?;
        let mut next = self.ordinary_child(
            entry.work,
            first,
            (NO_OPERAND, 0),
            None,
            entry.work.operation,
        );
        // There are a finite 64 loop iterations. The work bound catches a
        // malformed traversal even if it never arrives at the expected exit.
        for _ in 0..1675 {
            let body = definition.block(block);
            for (index, statement) in body.statements().iter().enumerate() {
                let next_index = index + 1;
                let role = if next_index == body.statements().len() {
                    PlanRole::Terminator
                } else {
                    PlanRole::Statement
                };
                let successor = self.source_position(function, block, next_index, role)?;
                next = self.statement(next, statement, successor)?;
            }
            let (control, mut rows) = self.start(next, false)?;
            let target = match body.terminator() {
                Terminator::Goto { target } => *target,
                Terminator::Branch {
                    condition,
                    then_target,
                    else_target,
                } if function == self.plan.root => {
                    let selected = if block == self.header {
                        self.iteration < self.iterations.len()
                    } else if block == self.body {
                        let selected = self
                            .iterations
                            .get(self.iteration)
                            .ok_or_else(mismatch)?
                            .inner_true;
                        self.iteration += 1;
                        selected
                    } else {
                        return Err(mismatch());
                    };
                    let target = if selected { *then_target } else { *else_target };
                    self.branch(
                        control, &mut rows, condition, selected, function, block, target,
                    )?;
                    target
                }
                Terminator::Return { value } => {
                    let result = match result {
                        Some(color) => color,
                        None => self.color(control.work.operation)?,
                    };
                    let mut tail = self.return_value(control, entry, rows, value, result)?;
                    if entry.parent.is_none() {
                        self.finish_work(
                            &mut entry_rows,
                            entry,
                            None,
                            CompletionDisposition::Terminal,
                            None,
                        )?;
                        let (_, term) = tail.take(EventKind::Terminal, false)?;
                        let mut result_bind = Bind::new(control);
                        result_bind.fuel = u64::from(self.next_work - 1);
                        result_bind.high_water = self
                            .cuts
                            .iter()
                            .filter(|cut| cut.kind == NextGate::Storage)
                            .map(|cut| cut.prospective)
                            .max()
                            .ok_or_else(mismatch)?;
                        if !result_bind.matches(
                            term,
                            entry.work.activation,
                            2,
                            [result_bind.fuel, result_bind.high_water],
                        ) {
                            return Err(mismatch());
                        }
                        self.counts.terminals += 1;
                    } else {
                        self.finish_work(
                            &mut entry_rows,
                            entry,
                            None,
                            CompletionDisposition::Value,
                            Some(result),
                        )?;
                    }
                    tail.finish()?;
                    return entry_rows.finish();
                }
                _ => return Err(mismatch()),
            };
            let first = self.first(function, target)?;
            next = self.ordinary_child(
                entry.work,
                first,
                (NO_OPERAND, 0),
                Some(target),
                control.work.operation,
            );
            self.finish_work(
                &mut rows,
                control,
                Some(next),
                CompletionDisposition::Control,
                None,
            )?;
            rows.finish()?;
            block = target;
        }
        Err(mismatch())
    }
}

/// The numeric frontier proves which of these conditional cut denials can
/// occur under fixed limits. Here every nominal cut has its own independently
/// reconstructed open work/activation chain, even when dominated by an
/// earlier cut of the same kind. A failed fuel cut already owns its selected
/// reached identity. Its normal completion, and all ancestor completions,
/// are absent from the suffix.
pub(super) fn check_limit_suffix(
    plan: &NativePlanV1<'_>,
    visit: CutWork,
) -> Result<(), ExecutionError> {
    let operation = visit.cut.operation;
    let suffix = plan
        .operation_limit_suffix_at(operation as usize, visit.occurrence, visit.template_index)
        .ok_or_else(mismatch)?;
    check_limit_suffix_rows(visit, suffix)
}

fn check_limit_suffix_rows(visit: CutWork, suffix: &LimitSuffix) -> Result<(), ExecutionError> {
    let operation = visit.cut.operation;
    let [stop, leaves @ .., terminal] = suffix.steps.as_slice() else {
        return Err(mismatch());
    };
    let context = Bind::new(Link {
        work: visit.selected,
        parent: None,
        producer: NONE,
        ordinal: NO_OPERAND,
        arity: 0,
        selected_target: None,
    });
    if visit.work != visit.cut.occurrence + 1
        || visit.open_count == 0
        || stop.kind != EventKind::LimitStop
        || terminal.kind != EventKind::Terminal
        || context.resolve(&stop.activation) != Some(u64::from(visit.cut_activation))
        || context.resolve(&terminal.activation) != Some(u64::from(visit.cut_activation))
        || leaves.len() != visit.unwind.iter().flatten().count()
    {
        return Err(mismatch());
    }
    for (leaf, expected) in leaves.iter().zip(visit.unwind.into_iter().flatten()) {
        if leaf.kind != EventKind::ActivationLeave
            || !context.matches(
                leaf,
                expected.parent_activation,
                expected.activation,
                [pack(operation, expected.ancestor), pack(NONE, 3)],
            )
        {
            return Err(mismatch());
        }
    }
    Ok(())
}

/// Establish the work projection for every reachable source occurrence and
/// pass every source-owned conditional-cut position to an independent suffix
/// checker. This projection does not authenticate any carrier or slot row.
pub(super) fn check<'p>(
    plan: &'p NativePlanV1<'p>,
    original: &Contract<'_>,
    cuts: &'p [ComputeCut],
    facts_at: impl Fn(usize, u32) -> Option<&'p OperationFacts>,
    visit_cut: impl FnMut(CutWork) -> Result<(), ExecutionError>,
) -> Result<(), ExecutionError> {
    super::validate::structural_approval(plan, original, original.entry())?;
    super::validate::edges(plan)?;
    super::validate::relationships(plan)?;
    let shape = compute_plan::structure(plan).map_err(|_| mismatch())?;
    let root = original.executable.function(original.entry())?;
    let Terminator::Goto { target: header } = root.block(root.entry()).terminator() else {
        return Err(mismatch());
    };
    let Terminator::Branch {
        then_target: body, ..
    } = root.block(*header).terminator()
    else {
        return Err(mismatch());
    };
    let mut stack = Vec::new();
    stack
        .try_reserve_exact(WORK_DEPTH)
        .map_err(|_| mismatch())?;
    let mut walker = Walker {
        plan,
        retained: original,
        cuts,
        select_facts: facts_at,
        visit_cut,
        colors: super::compute_loop_colors::colors(plan, original)?,
        stack,
        limit_counts: [0; OPERATIONS],
        counts: Counts::default(),
        cut_cursor: 0,
        next_work: 1,
        next_activation: 1,
        iterations: compute_plan::nominal_control_path(plan).map_err(|_| mismatch())?,
        iteration: 0,
        header: *header,
        body: *body,
    };
    let entry = walker.link(
        shape.root_entry as u32,
        None,
        NONE,
        (NO_OPERAND, 0),
        (1, 0),
        None,
    );
    if let Err(error) = walker.function(entry, plan.root, 0) {
        #[cfg(test)]
        eprintln!(
            "compute work projection rejected at diagnostic position {}, open operation {:?}",
            walker.cut_cursor,
            walker.stack.last().map(|open| open.work.operation),
        );
        return Err(error);
    }
    let occurrences = compute_plan::occurrence_proposal(plan).map_err(|_| mismatch())?;
    if !walker.stack.is_empty()
        || walker.cut_cursor != cuts.len()
        || cuts.len() != super::accounted_compute_cut_ledger::CUTS
        || walker.iteration != walker.iterations.len()
        || walker.iterations.len() != 64
        || !walker.counts.expected()
        || occurrences.by_operation.as_slice() != walker.limit_counts
    {
        return Err(mismatch());
    }
    Ok(())
}

#[cfg(test)]
pub(super) fn controls(
    plan: &NativePlanV1<'_>,
    original: &Contract<'_>,
    cuts: &[ComputeCut],
) -> Result<(), ExecutionError> {
    let shape = compute_plan::structure(plan).map_err(|_| mismatch())?;
    let root = original.executable.function(original.entry())?;
    let tail = plan
        .operations
        .get(shape.root_return)
        .ok_or_else(mismatch)?;
    let [operand] = tail.children.as_slice() else {
        return Err(mismatch());
    };
    let root_entry = shape.root_entry;
    let backedge = plan
        .operations
        .iter()
        .enumerate()
        .filter_map(|(index, operation)| {
            (operation.function == plan.root
                && operation.role == PlanRole::Terminator
                && index > shape.root_return
                && matches!(
                    root.block(operation.block).terminator(),
                    Terminator::Goto { .. }
                ))
            .then_some(index)
        })
        .next_back()
        .ok_or_else(mismatch)?;

    // Change one later backedge's next operation while keeping its fresh
    // work ID and symbolic completion-target identity otherwise unchanged.
    let mut wrong_backedge = plan
        .operation_facts_at(backedge, 64)
        .ok_or_else(mismatch)?
        .clone();
    let row = wrong_backedge
        .template
        .iter_mut()
        .find(|row| row.kind == EventKind::OpComplete)
        .ok_or_else(mismatch)?;
    let EventOperand::Pack32(_, selected_operation) = &mut row.payload1 else {
        return Err(mismatch());
    };
    **selected_operation = EventOperand::Constant(shape.root_return as u64);
    if check(
        plan,
        original,
        cuts,
        |operation, occurrence| {
            if (operation, occurrence) == (backedge, 64) {
                Some(&wrong_backedge)
            } else {
                plan.operation_facts_at(operation, occurrence)
            }
        },
        |_| Ok(()),
    ) != Err(mismatch())
    {
        return Err(mismatch());
    }

    // Omitting the final root Entry completion cannot be repaired by the
    // earlier Return completion or a valid terminal row.
    let mut missing = plan
        .operation_facts_at(root_entry, 1)
        .ok_or_else(mismatch)?
        .clone();
    missing
        .template
        .retain(|row| row.kind != EventKind::OpComplete);
    if check(
        plan,
        original,
        cuts,
        |operation, occurrence| {
            if operation == root_entry {
                Some(&missing)
            } else {
                plan.operation_facts_at(operation, occurrence)
            }
        },
        |_| Ok(()),
    ) != Err(mismatch())
    {
        return Err(mismatch());
    }

    let mut stop = None;
    check(
        plan,
        original,
        cuts,
        |operation, occurrence| plan.operation_facts_at(operation, occurrence),
        |visit| {
            if visit.cut.operation == *operand as u32 && visit.cut.kind == NextGate::Fuel {
                stop = Some(visit);
            }
            Ok(())
        },
    )?;
    let stop = stop.ok_or_else(mismatch)?;
    check_limit_suffix(plan, stop)?;
    let mut false_ancestor = plan
        .operation_limit_suffix_at(*operand, stop.occurrence, stop.template_index)
        .ok_or_else(mismatch)?
        .clone();
    let [_, leave, _] = false_ancestor.steps.as_mut_slice() else {
        return Err(mismatch());
    };
    let EventOperand::Pack32(_, ancestor) = &mut leave.payload0 else {
        return Err(mismatch());
    };
    **ancestor = EventOperand::Constant(root_entry as u64);
    if check_limit_suffix_rows(stop, &false_ancestor) != Err(mismatch()) {
        return Err(mismatch());
    }
    Ok(())
}
