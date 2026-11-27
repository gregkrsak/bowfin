//! Joined pre-emission terminal inventories for the original `compute` trace.
//!
//! The work census below follows candidate work rows independently of the
//! source walk's open stack. Slot rows enter this check only through the
//! already matched source and candidate slot replay. Terminal suffixes can
//! abandon work and holds, but cannot change that matched slot inventory.

use super::{
    accounted_compute_cut_ledger::CUTS,
    accounted_machine_next::NextGate,
    compute_join_budget::Budget,
    compute_slot_replay::{Hold, Inventory, State},
    compute_work_evidence::{self, CutWork, TimelineEvent, WorkPoint, WORK_DEPTH},
    plan::{EventKind, EventOperand, ExitTarget, LimitSuffix, NativePlanV1},
};
use crate::execution::ExecutionError;
use std::cmp::Ordering;

const ACTIVATION_DEPTH: usize = 2;

fn mismatch() -> ExecutionError {
    ExecutionError::integrity("N1 joined compute stopped inventory")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Activation {
    id: u32,
    parent: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct WorkIdentity {
    work: u32,
    operation: u32,
    occurrence: u32,
    activation: u32,
    parent_activation: u32,
}

impl From<WorkPoint> for WorkIdentity {
    fn from(point: WorkPoint) -> Self {
        Self {
            work: point.work,
            operation: point.operation,
            occurrence: point.occurrence,
            activation: point.activation,
            parent_activation: point.parent_activation,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Disposition {
    stopped: WorkIdentity,
    // The terminal chain discharges suspended work innermost first.
    abandoned: [Option<WorkIdentity>; WORK_DEPTH - 1],
    activations: [Option<Activation>; ACTIVATION_DEPTH],
    abandoned_hold: Option<Hold>,
    retained: Inventory,
}

#[derive(Clone, Copy)]
struct OpenWork {
    work: [Option<WorkIdentity>; WORK_DEPTH],
    len: usize,
}

impl OpenWork {
    const EMPTY: Self = Self {
        work: [None; WORK_DEPTH],
        len: 0,
    };

    fn push(&mut self, point: WorkIdentity) -> Result<(), ExecutionError> {
        *self.work.get_mut(self.len).ok_or_else(mismatch)? = Some(point);
        self.len += 1;
        Ok(())
    }

    fn last(&self) -> Option<WorkIdentity> {
        self.len.checked_sub(1).and_then(|last| self.work[last])
    }

    fn pop(&mut self) -> Result<WorkIdentity, ExecutionError> {
        self.len = self.len.checked_sub(1).ok_or_else(mismatch)?;
        self.work[self.len].take().ok_or_else(mismatch)
    }
}

#[derive(Clone, Copy)]
pub(super) struct StopVerifier {
    open: OpenWork,
    active: [Option<Activation>; ACTIVATION_DEPTH],
    depth: usize,
    reached: u32,
    completed: u32,
    cuts: usize,
    maxima: [u64; 4],
    reachable: [usize; 4],
    expected: Option<Disposition>,
    actual: Option<Disposition>,
    rejected_ownership_control: bool,
    rejected_generation_control: bool,
}

impl StopVerifier {
    pub(super) fn new(budget: &Budget<'_, '_, '_>) -> Result<Self, ExecutionError> {
        // The open-work, activation and limit arrays stay live through every
        // cut. Pay for initializing their elements before retention.
        budget.work(WORK_DEPTH + ACTIVATION_DEPTH + 8)?;
        Ok(Self {
            open: OpenWork::EMPTY,
            active: [None; ACTIVATION_DEPTH],
            depth: 0,
            reached: 0,
            completed: 0,
            cuts: 0,
            maxima: [1; 4],
            reachable: [0; 4],
            expected: None,
            actual: None,
            rejected_ownership_control: false,
            rejected_generation_control: false,
        })
    }
}

fn activation_operand(operand: &EventOperand, selected: WorkPoint) -> Option<u32> {
    match *operand {
        EventOperand::Constant(value) => u32::try_from(value).ok(),
        EventOperand::ActivationId => Some(selected.activation),
        EventOperand::ParentActivationId => Some(selected.parent_activation),
        _ => None,
    }
}

/// Probe independently checked, ordered descriptors without walking the
/// whole suffix table at every cut or non-cut position.
pub(super) fn select_suffix_at<'a>(
    plan: &'a NativePlanV1<'_>,
    operation: usize,
    occurrence: u32,
    template_index: usize,
    budget: &Budget<'_, '_, '_>,
) -> Result<Option<&'a LimitSuffix>, ExecutionError> {
    budget.work(1)?;
    if plan
        .next_let_qualification()
        .is_some_and(|(binding, ..)| binding == operation)
    {
        // The occurrence selector indexes one visit and can inspect up to
        // three cut descriptors before checking the corresponding suffix.
        budget.work(6)?;
        return Ok(plan.operation_limit_suffix_at(operation, occurrence, template_index));
    }
    let target = (operation, template_index);
    let mut low = 0;
    let mut high = plan.limit_suffixes.len();
    while low < high {
        budget.work(1)?;
        let middle = low + (high - low) / 2;
        let suffix = &plan.limit_suffixes[middle];
        match (suffix.operation, suffix.cut_template_index).cmp(&target) {
            Ordering::Less => low = middle + 1,
            Ordering::Greater => high = middle,
            Ordering::Equal => return Ok(Some(suffix)),
        }
    }
    Ok(None)
}

impl StopVerifier {
    /// A cut returns the exact row count of its checked, separately stored
    /// suffix. The failed cut and fuel-selected reach belong to its prefix.
    pub(super) fn observe(
        &mut self,
        plan: &NativePlanV1<'_>,
        event: &TimelineEvent<'_>,
        before: &Inventory,
        budget: &Budget<'_, '_, '_>,
        controls: bool,
    ) -> Result<Option<usize>, ExecutionError> {
        budget.work(1)?;
        let TimelineEvent::Boundary {
            position, row, cut, ..
        } = event
        else {
            return Ok(None);
        };
        let Some(row) = row else { return Ok(None) };
        let point = position.point;
        match row.kind {
            EventKind::OpReached => {
                self.reached = self.reached.checked_add(1).ok_or_else(mismatch)?;
                if point.work != self.reached {
                    return Err(mismatch());
                }
                self.open.push(point.into())?;
            }
            EventKind::OpComplete => {
                if self.open.pop()? != point.into() {
                    return Err(mismatch());
                }
                self.completed = self.completed.checked_add(1).ok_or_else(mismatch)?;
            }
            EventKind::ActivationEnter => {
                let identity = Activation {
                    id: point.activation,
                    parent: point.parent_activation,
                };
                if self
                    .depth
                    .checked_sub(1)
                    .and_then(|i| self.active[i])
                    .map_or(0, |a| a.id)
                    != identity.parent
                    || activation_operand(&row.subject, point) != Some(identity.id)
                    || activation_operand(&row.activation, point) != Some(identity.parent)
                {
                    return Err(mismatch());
                }
                *self.active.get_mut(self.depth).ok_or_else(mismatch)? = Some(identity);
                self.depth += 1;
            }
            EventKind::ActivationLeave => {
                self.depth = self.depth.checked_sub(1).ok_or_else(mismatch)?;
                if self.active[self.depth].take()
                    != Some(Activation {
                        id: activation_operand(&row.subject, point).ok_or_else(mismatch)?,
                        parent: activation_operand(&row.activation, point).ok_or_else(mismatch)?,
                    })
                {
                    return Err(mismatch());
                }
            }
            EventKind::Cut => {
                let suffix_rows = self.cut(
                    plan,
                    cut.ok_or_else(mismatch)?,
                    point,
                    before,
                    budget,
                    controls,
                )?;
                return Ok(Some(suffix_rows));
            }
            _ => (),
        }
        Ok(None)
    }

    pub(super) fn depth_maxima(&self) -> [u64; 2] {
        [self.maxima[1], self.maxima[2]]
    }

    fn cut(
        &mut self,
        plan: &NativePlanV1<'_>,
        visit: CutWork,
        selected: WorkPoint,
        before: &Inventory,
        budget: &Budget<'_, '_, '_>,
        controls: bool,
    ) -> Result<usize, ExecutionError> {
        budget.work(4)?;
        if visit.diagnostic != self.cuts || visit.work != selected.work {
            return Err(mismatch());
        }
        if self.cuts == 0 {
            for pair in plan.limit_suffixes.windows(2) {
                budget.work(1)?;
                if (pair[0].operation, pair[0].cut_template_index)
                    >= (pair[1].operation, pair[1].cut_template_index)
                {
                    return Err(mismatch());
                }
            }
        }
        self.cuts += 1;
        let dimension = match visit.cut.kind {
            NextGate::Fuel => 0,
            NextGate::CallDepth => 1,
            NextGate::ExpressionDepth => 2,
            NextGate::Storage => 3,
        };
        if visit.cut.before > visit.cut.prospective {
            return Err(mismatch());
        }
        let reachable = visit.cut.prospective > self.maxima[dimension];
        if reachable {
            self.reachable[dimension] += 1;
            self.maxima[dimension] = visit.cut.prospective;
        }

        budget.work(2)?;
        let facts = plan
            .operation_facts_at(selected.operation as usize, selected.occurrence)
            .ok_or_else(mismatch)?;
        let cut_row = facts
            .template
            .get(visit.template_index)
            .ok_or_else(mismatch)?;
        budget.work(WORK_DEPTH)?;
        let mut candidate_work = self.open;
        let reached = if visit.cut.kind == NextGate::Fuel {
            budget.work(1)?;
            let successor = visit.template_index.checked_add(1).ok_or_else(mismatch)?;
            let reached = facts.template.get(successor).ok_or_else(mismatch)?;
            if self.reached.checked_add(1) != Some(selected.work)
                || cut_row.failure_target != ExitTarget::Continue(successor)
                || reached.kind != EventKind::OpReached
                || reached.failure_target != ExitTarget::LimitUnwind
            {
                return Err(mismatch());
            }
            // The failed fuel event still owns this selection's reached row.
            candidate_work.push(selected.into())?;
            selected.work
        } else {
            if cut_row.failure_target != ExitTarget::LimitUnwind {
                return Err(mismatch());
            }
            self.reached
        };
        budget.work(WORK_DEPTH)?;
        if candidate_work.last() != Some(selected.into())
            || reached.checked_sub(self.completed) != Some(candidate_work.len as u32)
            || candidate_work.len != visit.open_count
            || candidate_work.work.into_iter().ne(visit
                .open_work
                .map(|open| open.map(|item| item.point.into())))
        {
            return Err(mismatch());
        }

        self.expected = Some(Self::source_disposition(visit, selected, before, budget)?);
        let (actual, suffix_rows) =
            self.replay_suffix(plan, visit, selected, before, candidate_work, budget)?;
        self.actual = Some(actual);
        let expected = self.expected.as_ref().ok_or_else(mismatch)?;
        let actual = self.actual.as_mut().ok_or_else(mismatch)?;
        check_disposition(expected, actual, budget)?;
        if controls && !self.rejected_ownership_control && actual.abandoned_hold.is_some() {
            budget.work(2)?;
            let hold = actual.abandoned_hold.ok_or_else(mismatch)?;
            let mut wrong_hold = hold;
            // Preserve the entire nominal slot/work/cut projections and the
            // held row's exact bytes, but abandon the wrong callee identity.
            wrong_hold.callee = hold.callee.checked_add(1).ok_or_else(mismatch)?;
            actual.abandoned_hold = Some(wrong_hold);
            require_disposition_rejection(check_disposition(expected, actual, budget))?;
            actual.abandoned_hold = Some(hold);
            // Permit the same unwind, then claim a change to the held
            // carrier row after the cut. The entire nominal replay is intact.
            let slot = usize::from(hold.row);
            actual.retained.rows[slot].lifecycle_uses ^= 1;
            require_disposition_rejection(check_disposition(expected, actual, budget))?;
            actual.retained.rows[slot].lifecycle_uses ^= 1;
            self.rejected_ownership_control = true;
        }
        if controls && reachable && !self.rejected_generation_control {
            for index in 0..actual.retained.rows.len() {
                budget.work(1)?;
                let row = actual.retained.rows[index];
                if row.state != State::Available || row.value.is_none() {
                    continue;
                }
                let mut generation = row.generation.ok_or_else(mismatch)?;
                // The same live row keeps the same payload, owner and mask.
                // Only the claimed stopped generation number changes.
                generation.number = generation.number.checked_add(1).ok_or_else(mismatch)?;
                actual.retained.rows[index].generation = Some(generation);
                require_disposition_rejection(check_disposition(expected, actual, budget))?;
                actual.retained.rows[index] = row;
                self.rejected_generation_control = true;
                break;
            }
        }
        Ok(suffix_rows)
    }

    fn source_disposition(
        visit: CutWork,
        stopped: WorkPoint,
        before: &Inventory,
        budget: &Budget<'_, '_, '_>,
    ) -> Result<Disposition, ExecutionError> {
        budget.work(WORK_DEPTH + ACTIVATION_DEPTH + before.rows.len())?;
        let mut expected = Disposition {
            stopped: stopped.into(),
            abandoned: [None; WORK_DEPTH - 1],
            activations: visit.unwind.map(|unwind| {
                unwind.map(|leaf| Activation {
                    id: leaf.activation,
                    parent: leaf.parent_activation,
                })
            }),
            abandoned_hold: before.hold,
            retained: Inventory {
                hold: None,
                ..*before
            },
        };
        for (destination, ancestor) in expected
            .abandoned
            .iter_mut()
            .zip(visit.open_work.into_iter().rev().flatten().skip(1))
        {
            if !ancestor.entered {
                return Err(mismatch());
            }
            *destination = Some(ancestor.point.into());
        }
        for row in &expected.retained.rows {
            budget.work(1)?;
            if matches!(
                row.state,
                State::Reserved | State::Partial | State::Available
            ) {
                let generation = row.generation.ok_or_else(mismatch)?;
                budget.work(ACTIVATION_DEPTH)?;
                if !expected
                    .activations
                    .iter()
                    .flatten()
                    .any(|active| active.id == generation.activation)
                {
                    return Err(mismatch());
                }
            }
        }
        budget.work(ACTIVATION_DEPTH + WORK_DEPTH)?;
        let child = expected
            .activations
            .into_iter()
            .flatten()
            .find(|leaf| leaf.parent != 0);
        match (before.hold, child) {
            (None, None) => (),
            (Some(hold), Some(child))
                if hold.callee == child.id
                    && hold.caller == child.parent
                    && before.rows.get(usize::from(hold.row)) == Some(&hold.retained)
                    && expected.abandoned.iter().flatten().any(|work| {
                        work.activation == child.parent
                            && work.operation as usize == hold.result_site
                            && work.work == hold.call_work
                    }) =>
            {
                ()
            }
            _ => return Err(mismatch()),
        }
        Ok(expected)
    }

    fn replay_suffix(
        &self,
        plan: &NativePlanV1<'_>,
        visit: CutWork,
        selected: WorkPoint,
        before: &Inventory,
        mut open: OpenWork,
        budget: &Budget<'_, '_, '_>,
    ) -> Result<(Disposition, usize), ExecutionError> {
        let suffix = select_suffix_at(
            plan,
            visit.cut.operation as usize,
            visit.occurrence,
            visit.template_index,
            budget,
        )?
        .ok_or_else(mismatch)?;
        compute_work_evidence::check_limit_suffix_rows_accounted(budget, visit, suffix)?;
        let [_, leaves @ .., _] = suffix.steps.as_slice() else {
            return Err(mismatch());
        };
        budget.work(before.rows.len() + WORK_DEPTH + ACTIVATION_DEPTH)?;
        let mut result = Disposition {
            stopped: open.pop()?,
            abandoned: [None; WORK_DEPTH - 1],
            activations: [None; ACTIVATION_DEPTH],
            abandoned_hold: None,
            retained: *before,
        };
        // The checked suffix has no writer or transfer row. Its only changes
        // to the retained inventory are ownership bookkeeping below. Every
        // indexed row, including unused and dead generations, is untouched.
        if leaves.len() != self.depth {
            return Err(mismatch());
        }
        let mut abandoned = 0;
        for (index, leaf) in leaves.iter().enumerate() {
            budget.work(1)?;
            let identity = Activation {
                id: activation_operand(&leaf.subject, selected).ok_or_else(mismatch)?,
                parent: activation_operand(&leaf.activation, selected).ok_or_else(mismatch)?,
            };
            if leaf.kind != EventKind::ActivationLeave
                || Some(identity) != self.active[self.depth - index - 1]
            {
                return Err(mismatch());
            }
            result.activations[index] = Some(identity);
            loop {
                budget.work(1)?;
                if !open
                    .last()
                    .is_some_and(|point| point.activation == identity.id)
                {
                    break;
                }
                budget.work(1)?;
                *result.abandoned.get_mut(abandoned).ok_or_else(mismatch)? = Some(open.pop()?);
                abandoned += 1;
            }
            budget.work(1)?;
            if result
                .retained
                .hold
                .is_some_and(|hold| hold.callee == identity.id)
            {
                budget.work(1)?;
                let hold = result.retained.hold.take().ok_or_else(mismatch)?;
                if result.abandoned_hold.is_some()
                    || hold.caller != identity.parent
                    || before.rows.get(usize::from(hold.row)) != Some(&hold.retained)
                {
                    return Err(mismatch());
                }
                result.abandoned_hold = Some(hold);
            }
        }
        if open.len != 0 || result.retained.hold.is_some() {
            return Err(mismatch());
        }
        Ok((result, suffix.steps.len()))
    }

    pub(super) fn finish(
        &self,
        budget: &Budget<'_, '_, '_>,
        controls: bool,
    ) -> Result<(), ExecutionError> {
        budget.work(16)?;
        if self.reached != 1_675
            || self.completed != self.reached
            || self.open.len != 0
            || self.depth != 0
            || self.cuts != CUTS
            || self.maxima != [1_675, 2, 2, 1_328]
            || self.reachable != [1_674, 1, 1, 14]
            || (controls && !(self.rejected_ownership_control && self.rejected_generation_control))
        {
            return Err(mismatch());
        }
        Ok(())
    }
}

fn check_disposition(
    expected: &Disposition,
    actual: &Disposition,
    budget: &Budget<'_, '_, '_>,
) -> Result<(), ExecutionError> {
    budget.work(WORK_DEPTH + ACTIVATION_DEPTH + actual.retained.rows.len() + 1)?;
    if expected == actual {
        Ok(())
    } else {
        Err(mismatch())
    }
}

fn require_disposition_rejection(result: Result<(), ExecutionError>) -> Result<(), ExecutionError> {
    match result {
        Err(error) if error == mismatch() => Ok(()),
        Err(error) => Err(error),
        Ok(()) => Err(mismatch()),
    }
}
