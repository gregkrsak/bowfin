//! Source-positioned slot replay of the admitted compute candidate.
//! The ordinary and work projections do not choose any slot transition.

use super::{
    accounted_compute_cut_ledger::CutSite,
    carrier::SLOT_CAPACITY,
    compute_loop_colors::{self, OPERATIONS},
    compute_plan::{self, ComputeStructure},
    compute_slot_payloads::{Oracle, Value},
    compute_work_evidence::{TimelineBoundary, TimelineEvent, TimelinePosition, WorkPoint},
    liveness::{Site, SiteRole},
    plan::{
        ActivationSource, EventCondition, EventKind, EventOperand, ExitTarget, GenerationRule,
        NativePlanV1, PlanRole, SlotAction, SlotRole, SlotValueKind, SuspensionReason,
        TemplateStep, Transfer,
    },
    validate::{self, HoldStaticAssociation},
};
use crate::{
    ast::BinaryOp,
    execution::{contract::Contract, ExecutionError},
    hir::{ExprKind, ExprType, Place},
    mir::Statement,
};

const SEGMENT_SLOTS: usize = 5;

fn phase() -> ExecutionError {
    ExecutionError::integrity("N1 compute joined slot phase")
}

fn payload() -> ExecutionError {
    ExecutionError::integrity("N1 compute joined slot payload and generation")
}

fn custody() -> ExecutionError {
    ExecutionError::integrity("N1 compute joined slot custody")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum State {
    Unused,
    Reserved,
    Partial,
    Available,
    Transferred,
    Vacant,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Generation {
    pub(super) site: usize,
    pub(super) activation: u32,
    pub(super) number: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Row {
    pub(super) generation: Option<Generation>,
    pub(super) state: State,
    pub(super) value: Option<Value>,
    pub(super) field_mask: u16,
    pub(super) lifecycle_uses: u8,
    pub(super) outbound: u8,
}

impl Row {
    const EMPTY: Self = Self {
        generation: None,
        state: State::Unused,
        value: None,
        field_mask: 0,
        lifecycle_uses: 0,
        outbound: 0,
    };

    fn eligible(self) -> bool {
        self == Self::EMPTY
            || (self
                .generation
                .is_some_and(|generation| generation.number > 0)
                && matches!(self.lifecycle_uses, 3..=5)
                && match self.state {
                    State::Vacant => self.outbound <= 2,
                    State::Transferred => matches!(self.outbound, 1..=2),
                    _ => false,
                })
    }

    fn use_generation(&mut self) -> Result<(), ExecutionError> {
        if self.lifecycle_uses >= 5 {
            return Err(custody());
        }
        self.lifecycle_uses += 1;
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Hold {
    pub(super) result_site: usize,
    pub(super) callee: u32,
    pub(super) caller: u32,
    pub(super) row: u16,
    pub(super) retained: Row,
    pub(super) call_work: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Inventory {
    pub(super) rows: [Row; SLOT_CAPACITY],
    pub(super) hold: Option<Hold>,
}

#[derive(Clone, Copy)]
struct SitePosition {
    role: SiteRole,
    subject: u32,
    visits: u32,
}

fn role_tag(role: SiteRole) -> (SlotRole, u64) {
    match role {
        SiteRole::Parameter => (SlotRole::Parameter, 1),
        SiteRole::Local => (SlotRole::Local, 2),
        SiteRole::Expression => (SlotRole::Expression, 3),
        SiteRole::RecordBuild => (SlotRole::RecordBuild, 4),
        SiteRole::CallArgument => (SlotRole::CallArgument, 5),
        SiteRole::CallResult => (SlotRole::CallResult, 6),
        SiteRole::ReturnDelivery => (SlotRole::ReturnDelivery, 7),
        SiteRole::TrapOperand => (SlotRole::TrapOperand, 8),
        SiteRole::ControlValue => (SlotRole::ControlValue, 9),
    }
}

#[derive(Clone, Copy)]
struct Captured<'a> {
    position: TimelinePosition,
    row: &'a TemplateStep,
}

#[derive(Clone, Copy)]
struct SlotSegment<'a> {
    rows: [Option<Captured<'a>>; SEGMENT_SLOTS],
    count: usize,
    next: usize,
}

impl<'a> SlotSegment<'a> {
    const EMPTY: Self = Self {
        rows: [None; SEGMENT_SLOTS],
        count: 0,
        next: 0,
    };

    fn append(
        &mut self,
        position: TimelinePosition,
        row: &'a TemplateStep,
    ) -> Result<(), ExecutionError> {
        *self.rows.get_mut(self.count).ok_or_else(phase)? = Some(Captured { position, row });
        self.count += 1;
        Ok(())
    }

    fn take(&mut self, boundary: TimelinePosition) -> Result<Captured<'a>, ExecutionError> {
        let row = self
            .rows
            .get(self.next)
            .copied()
            .flatten()
            .ok_or_else(phase)?;
        if row.position.point != boundary.point
            || row.position.boundary != boundary.boundary
            || row.position.diagnostic != boundary.diagnostic
            || row.position.template_index >= boundary.template_index
        {
            return Err(phase());
        }
        self.next += 1;
        Ok(row)
    }
}

struct Expected {
    kind: EventKind,
    condition: EventCondition,
    activation: u32,
    subject: u64,
    data: [u64; 2],
    source: Option<u16>,
    destination: Option<u16>,
    action: Option<SlotAction>,
    transfer: Option<Transfer>,
    masks: [u16; 2],
    detail: u32,
}

impl Expected {
    fn write(action: SlotAction, color: u16, activation: u32, data: [u64; 2]) -> Self {
        let tag = match action {
            SlotAction::Reserve => 1,
            SlotAction::Partial => 2,
            SlotAction::Available | SlotAction::InPlaceMutation => 3,
            SlotAction::Vacate => 4,
        };
        Self {
            kind: EventKind::SlotWrite,
            condition: EventCondition::OnSuccess,
            activation,
            subject: u64::from(color) | (tag << 16),
            data,
            source: (action == SlotAction::Vacate).then_some(color),
            destination: (action != SlotAction::Vacate).then_some(color),
            action: Some(action),
            transfer: None,
            masks: [0; 2],
            detail: 0,
        }
    }

    fn transfer(
        mode: Transfer,
        source: u16,
        destination: u16,
        context: u32,
        from: Generation,
        to: Generation,
    ) -> Self {
        let (condition, tag) = match mode {
            Transfer::Copy => (EventCondition::OnCopy, 1),
            Transfer::Move => (EventCondition::OnMove, 2),
        };
        Self {
            kind: EventKind::SlotTransfer,
            condition,
            activation: context,
            subject: u64::from(source) | (u64::from(destination) << 16),
            data: [pack32(from.number, to.number), pack32(to.activation, tag)],
            source: Some(source),
            destination: Some(destination),
            action: None,
            transfer: Some(mode),
            masks: [0; 2],
            detail: 0,
        }
    }
}

fn pack32(low: u32, high: u32) -> u64 {
    u64::from(low) | (u64::from(high) << 32)
}

struct Segment<'a> {
    position: TimelinePosition,
    rows: SlotSegment<'a>,
}

impl Segment<'_> {
    fn point(&self) -> WorkPoint {
        self.position.point
    }
}

#[derive(Clone, Copy)]
pub(super) struct Replay<'a, 'p, 'f, 'o> {
    plan: &'p NativePlanV1<'f>,
    oracle: &'a Oracle<'o>,
    shape: ComputeStructure,
    sites: [Option<SitePosition>; OPERATIONS],
    colors: [Option<u16>; OPERATIONS],
    seed: HoldStaticAssociation,
    step: HoldStaticAssociation,
    inventory: Inventory,
    pending: SlotSegment<'p>,
    counts: [u32; OPERATIONS],
    previous_activation: [u32; OPERATIONS],
    last_binary: Option<(u32, u64)>,
    call_admission: Option<(WorkPoint, WorkPoint)>,
    active_callee: Option<(u32, usize)>,
    entered: u32,
    converted: u32,
    writes: usize,
    mutations: usize,
    transfers: usize,
}

impl<'a, 'p, 'f, 'o> Replay<'a, 'p, 'f, 'o> {
    pub(super) fn new(
        plan: &'p NativePlanV1<'f>,
        original: &Contract<'_>,
        oracle: &'a Oracle<'o>,
    ) -> Result<Self, ExecutionError> {
        validate::structural_approval(plan, original, original.entry())?;
        let shape = compute_plan::structure(plan).map_err(|_| phase())?;
        let colors = compute_loop_colors::colors(plan, original)?;
        let occurrence = compute_plan::occurrence_proposal(plan).map_err(|_| phase())?;
        let mut sites = [None; OPERATIONS];
        let source_sites = compute_plan::successful_value_sites(plan).map_err(|_| phase())?;
        for Site { key, role, subject } in source_sites {
            let index = key.operation as usize;
            if key.within_operation != 0 || colors.get(index).copied().flatten().is_none() {
                return Err(phase());
            }
            sites[index] = Some(SitePosition {
                role,
                subject,
                visits: occurrence.by_operation[index],
            });
        }
        let seed = validate::derive_hold_static_association(plan, shape.seed_call)?;
        let step = validate::derive_hold_static_association(plan, shape.step_call)?;
        Ok(Self {
            plan,
            oracle,
            shape,
            sites,
            colors,
            seed,
            step,
            inventory: Inventory {
                rows: [Row::EMPTY; SLOT_CAPACITY],
                hold: None,
            },
            pending: SlotSegment::EMPTY,
            counts: [0; OPERATIONS],
            previous_activation: [0; OPERATIONS],
            last_binary: None,
            call_admission: None,
            active_callee: None,
            entered: 0,
            converted: 0,
            writes: 0,
            mutations: 0,
            transfers: 0,
        })
    }

    pub(super) fn inventory(&self) -> &Inventory {
        &self.inventory
    }

    fn color(&self, site: usize) -> Result<u16, ExecutionError> {
        self.colors
            .get(site)
            .copied()
            .flatten()
            .filter(|color| usize::from(*color) < SLOT_CAPACITY)
            .ok_or_else(custody)
    }

    fn occupied(
        &self,
        site: usize,
        state: State,
    ) -> Result<(u16, Row, Generation), ExecutionError> {
        let color = self.color(site)?;
        let row = self.inventory.rows[usize::from(color)];
        let generation = row
            .generation
            .filter(|generation| generation.site == site)
            .ok_or_else(custody)?;
        if row.state != state {
            return Err(custody());
        }
        Ok((color, row, generation))
    }

    fn resolve_leaf(
        &self,
        operand: &EventOperand,
        point: WorkPoint,
        reserve: Option<(u16, u32)>,
    ) -> Option<u64> {
        use EventOperand::*;
        Some(match operand {
            Constant(value) => *value,
            ActivationId => u64::from(point.activation),
            ParentActivationId => u64::from(point.parent_activation),
            ComputedLow => self.last_binary.filter(|(work, _)| *work == point.work)?.1,
            ValueBits { slot, half } => {
                let row = self.inventory.rows.get(usize::from(*slot))?;
                if !matches!(row.state, State::Available | State::Partial) {
                    return None;
                }
                *row.value?.bits.get(usize::from(*half))?
            }
            SlotGeneration(slot) => u64::from(
                self.inventory
                    .rows
                    .get(usize::from(*slot))?
                    .generation?
                    .number,
            ),
            NextSlotGeneration(slot) => u64::from(reserve.filter(|(color, _)| *color == *slot)?.1),
            _ => return None,
        })
    }

    fn resolve(
        &self,
        operand: &EventOperand,
        point: WorkPoint,
        reserve: Option<(u16, u32)>,
    ) -> Option<u64> {
        use EventOperand::{Pack32, Pack32_16_16};
        let child = |operand| self.resolve_leaf(operand, point, reserve);
        Some(match operand {
            Pack32(low, high) => pack32(
                u32::try_from(child(low)?).ok()?,
                u32::try_from(child(high)?).ok()?,
            ),
            Pack32_16_16(low, middle, high) => {
                u64::from(u32::try_from(child(low)?).ok()?)
                    | (u64::from(u16::try_from(child(middle)?).ok()?) << 32)
                    | (u64::from(u16::try_from(child(high)?).ok()?) << 48)
            }
            _ => child(operand)?,
        })
    }

    fn compare(
        &mut self,
        segment: &mut Segment<'_>,
        expected: Expected,
        reserve: Option<(u16, u32)>,
    ) -> Result<(), ExecutionError> {
        let hit = segment.rows.take(segment.position)?;
        let row = hit.row;
        let next = ExitTarget::Continue(
            hit.position
                .template_index
                .checked_add(1)
                .ok_or_else(phase)?,
        );
        if row.kind != expected.kind
            || row.condition != expected.condition
            || row.child.is_some()
            || row.suspension_reason.is_some()
            || row.completion.is_some()
            || row.cut.is_some()
            || row.growth_component.is_some()
            || row.source_slot != expected.source
            || row.destination_slot != expected.destination
            || row.transfer != expected.transfer
            || row.slot_action != expected.action
            || [row.mask_before, row.mask_after] != expected.masks
            || row.detail != expected.detail
            || row.success_target != next
            || row.failure_target != next
        {
            return Err(phase());
        }
        let value = |operand| self.resolve(operand, segment.point(), reserve);
        if value(&row.activation) != Some(u64::from(expected.activation))
            || value(&row.subject) != Some(expected.subject)
            || value(&row.payload0) != Some(expected.data[0])
            || value(&row.payload1) != Some(expected.data[1])
        {
            return Err(payload());
        }
        if expected.kind == EventKind::SlotTransfer {
            self.transfers += 1;
        } else {
            self.writes += 1;
        }
        Ok(())
    }

    fn reserve(
        &mut self,
        segment: &mut Segment<'_>,
        site: usize,
        activation: u32,
    ) -> Result<(), ExecutionError> {
        let color = self.color(site)?;
        let index = usize::from(color);
        if !self.inventory.rows[index].eligible()
            || self.inventory.hold.is_some_and(|hold| hold.row == color)
        {
            return Err(custody());
        }
        let definition = self.plan.operations.get(site).ok_or_else(custody)?;
        let source = self.sites[site].ok_or_else(custody)?;
        let occurrence = self.counts[site]
            .checked_add(1)
            .filter(|visit| *visit <= source.visits)
            .ok_or_else(custody)?;
        let generation = if definition.function == self.plan.root {
            if activation != 1 {
                return Err(custody());
            }
            occurrence
        } else {
            if self.active_callee.map(|(active, _)| active) != Some(activation)
                || self.previous_activation[site] >= activation
            {
                return Err(custody());
            }
            1
        };
        let value = self.oracle.value(site, occurrence, activation)?;
        let facts = self
            .plan
            .operation_facts_at(site, occurrence)
            .ok_or_else(phase)?;
        let [metadata] = facts.slots.as_slice() else {
            return Err(phase());
        };
        let (role, tag) = role_tag(source.role);
        let rule = if activation == 1
            && source.visits > 1
            && (site != self.shape.next_let || occurrence != 1)
        {
            GenerationRule::NextForSemanticIdentity
        } else {
            GenerationRule::FirstForSemanticIdentity
        };
        if metadata.operation != site
            || metadata.owner_function != definition.function
            || metadata.role != role
            || metadata.subject != source.subject
            || metadata.color != color
            || metadata.value_kind != value.kind
            || metadata.nominal_type != value.nominal
            || metadata.generation != rule
            || metadata.activation != ActivationSource::Current
        {
            return Err(payload());
        }
        let words = [
            u64::from(generation) | (tag << 32) | (1 << 48),
            pack32(source.subject, value.nominal),
        ];
        self.compare(
            segment,
            Expected::write(SlotAction::Reserve, color, activation, words),
            Some((color, generation)),
        )?;
        self.counts[site] = occurrence;
        self.previous_activation[site] = activation;
        self.inventory.rows[index] = Row {
            generation: Some(Generation {
                site,
                activation,
                number: generation,
            }),
            state: State::Reserved,
            value: Some(Value {
                bits: [0; 2],
                ..value
            }),
            field_mask: 0,
            lifecycle_uses: 1,
            outbound: 0,
        };
        Ok(())
    }

    fn available(
        &mut self,
        segment: &mut Segment<'_>,
        site: usize,
        previous: State,
    ) -> Result<(), ExecutionError> {
        let (color, mut row, generation) = self.occupied(site, previous)?;
        let expected = self
            .oracle
            .value(site, self.counts[site], generation.activation)?;
        let mut event = Expected::write(
            SlotAction::Available,
            color,
            generation.activation,
            expected.bits,
        );
        if previous == State::Partial {
            if row.field_mask != 3 || row.value != Some(expected) {
                return Err(custody());
            }
            event.masks = [3, 3];
        }
        self.compare(segment, event, None)?;
        row.use_generation()?;
        row.state = State::Available;
        row.value = Some(expected);
        self.inventory.rows[usize::from(color)] = row;
        Ok(())
    }

    fn vacate(
        &mut self,
        segment: &mut Segment<'_>,
        site: usize,
        conditional_copy: bool,
    ) -> Result<(), ExecutionError> {
        let (color, mut row, generation) = self.occupied(site, State::Available)?;
        let mut event = Expected::write(SlotAction::Vacate, color, generation.activation, [0; 2]);
        if conditional_copy {
            event.condition = EventCondition::OnCopy;
        }
        self.compare(segment, event, None)?;
        row.use_generation()?;
        row.state = State::Vacant;
        row.value.as_mut().ok_or_else(custody)?.bits = [0; 2];
        self.inventory.rows[usize::from(color)] = row;
        Ok(())
    }

    fn transfer(
        &mut self,
        segment: &mut Segment<'_>,
        source: usize,
        target: usize,
        mode: Transfer,
    ) -> Result<(), ExecutionError> {
        let (from_color, mut from, source_generation) = self.occupied(source, State::Available)?;
        let (to_color, mut to, target_generation) = self.occupied(target, State::Reserved)?;
        let value = self
            .oracle
            .value(target, self.counts[target], target_generation.activation)?;
        if from.value != Some(value)
            || (value.kind == SlotValueKind::State && from.field_mask != 3)
            || to.value
                != Some(Value {
                    bits: [0; 2],
                    ..value
                })
            || from_color == to_color
            || from.outbound >= 2
        {
            return Err(custody());
        }
        let event = Expected::transfer(
            mode,
            from_color,
            to_color,
            segment.point().activation,
            source_generation,
            target_generation,
        );
        self.compare(segment, event, None)?;
        from.use_generation()?;
        from.outbound += 1;
        if mode == Transfer::Move {
            from.state = State::Transferred;
        }
        to.use_generation()?;
        to.state = State::Available;
        to.field_mask = from.field_mask;
        to.value = from.value;
        self.inventory.rows[usize::from(from_color)] = from;
        self.inventory.rows[usize::from(to_color)] = to;
        Ok(())
    }

    fn set_field(
        &mut self,
        segment: &mut Segment<'_>,
        owner: usize,
        child: usize,
        field: usize,
        initializing: bool,
    ) -> Result<(), ExecutionError> {
        let (child_color, rhs, rhs_generation) = self.occupied(child, State::Available)?;
        let owner_color = self.color(owner)?;
        let current = self.inventory.rows[usize::from(owner_color)];
        let before_state = if initializing && current.field_mask == 0 {
            State::Reserved
        } else if initializing {
            State::Partial
        } else {
            State::Available
        };
        let (_, mut current, generation) = self.occupied(owner, before_state)?;
        let mut value = current
            .value
            .filter(|value| value.kind == SlotValueKind::State)
            .ok_or_else(custody)?;
        let rhs_value = rhs.value.ok_or_else(custody)?;
        let mask_before = current.field_mask;
        if generation.activation != rhs_generation.activation
            || field >= 2
            || rhs_value.kind != SlotValueKind::Range
        {
            return Err(custody());
        }
        value.bits[field] = rhs_value.bits[0];
        let mask_after = mask_before | (1 << field);
        let action = if initializing {
            if mask_before == mask_after {
                return Err(custody());
            }
            current.use_generation()?;
            current.state = State::Partial;
            SlotAction::Partial
        } else {
            let point = segment.point();
            let mutation = self
                .oracle
                .mutation(point.operation as usize, point.occurrence)?;
            if mutation.owner != owner
                || mutation.rhs != child
                || mutation.field as usize != field
                || mutation.mask_before != mask_before
                || mutation.mask_after != mask_after
                || current.value != Some(mutation.before)
                || value != mutation.after
            {
                return Err(payload());
            }
            self.mutations += 1;
            SlotAction::InPlaceMutation
        };
        let mut event = Expected::write(action, owner_color, generation.activation, value.bits);
        event.source = Some(child_color);
        event.masks = [mask_before, mask_after];
        event.detail = u32::try_from(field).map_err(|_| payload())?;
        self.compare(segment, event, None)?;
        current.value = Some(value);
        current.field_mask = mask_after;
        self.inventory.rows[usize::from(owner_color)] = current;
        self.vacate(segment, child, false)
    }

    fn children<const N: usize>(&self, operation: usize) -> Result<[usize; N], ExecutionError> {
        self.plan
            .operations
            .get(operation)
            .ok_or_else(phase)?
            .children
            .as_slice()
            .try_into()
            .map_err(|_| phase())
    }

    fn new_binding(
        &mut self,
        segment: &mut Segment<'_>,
        source: usize,
        target: usize,
        mode: Transfer,
    ) -> Result<(), ExecutionError> {
        self.reserve(segment, target, segment.point().activation)?;
        self.transfer(segment, source, target, mode)
    }

    fn enter(&mut self, point: WorkPoint) -> Result<(), ExecutionError> {
        let operation = point.operation as usize;
        if point.activation != self.entered.checked_add(1).ok_or_else(custody)? {
            return Err(custody());
        }
        if operation == self.shape.root_entry {
            if point.activation != 1
                || point.parent_activation != 0
                || self.call_admission.is_some()
            {
                return Err(custody());
            }
        } else {
            let (call, callee) = self.call_admission.take().ok_or_else(custody)?;
            let binding = if operation == self.shape.seed_entry {
                self.seed
            } else {
                self.step
            };
            let call_op = binding.call as usize;
            let color = self.color(call_op)?;
            let retained = self.inventory.rows[usize::from(color)];
            if operation != binding.entry as usize
                || point.work != callee.work
                || point.operation != callee.operation
                || point.activation != callee.activation
                || point.parent_activation != call.activation
                || call.operation != binding.call
                || !retained.eligible()
                || self.active_callee.is_some()
                || self.inventory.hold.is_some()
            {
                return Err(custody());
            }
            self.active_callee = Some((point.activation, operation));
            self.inventory.hold = Some(Hold {
                result_site: call_op,
                callee: point.activation,
                caller: point.parent_activation,
                row: color,
                retained,
                call_work: call.work,
            });
        }
        self.entered = point.activation;
        Ok(())
    }

    fn convert(
        &mut self,
        segment: &mut Segment<'_>,
        binding: HoldStaticAssociation,
    ) -> Result<(), ExecutionError> {
        let point = segment.point();
        let realized = self.inventory.hold.take().ok_or_else(custody)?;
        if realized.result_site != binding.call as usize
            || realized.callee != point.activation
            || realized.caller != point.parent_activation
            || binding.return_operation != point.operation
            || self.active_callee != Some((point.activation, binding.entry as usize))
            || self.inventory.rows[usize::from(realized.row)] != realized.retained
        {
            return Err(custody());
        }
        self.reserve(segment, realized.result_site, realized.caller)?;
        self.converted += 1;
        Ok(())
    }

    fn release(&mut self, point: WorkPoint) -> Result<(), ExecutionError> {
        if self.inventory.hold.is_some()
            || self.inventory.rows.iter().any(|row| {
                row.generation.is_some_and(|generation| {
                    generation.activation == point.activation
                        && generation.site != self.shape.root_return
                }) && matches!(
                    row.state,
                    State::Available | State::Reserved | State::Partial
                )
            })
        {
            return Err(custody());
        }
        if point.operation as usize != self.shape.root_return {
            if self.active_callee.take().map(|(activation, _)| activation) != Some(point.activation)
            {
                return Err(custody());
            }
        }
        Ok(())
    }

    fn complete_expression(&mut self, segment: &mut Segment<'_>) -> Result<(), ExecutionError> {
        let point = segment.point();
        let operation = point.operation as usize;
        let expression = self.plan.operations[operation]
            .expression
            .as_ref()
            .ok_or_else(phase)?;
        match &expression.kind {
            ExprKind::Call { .. } => {
                let (_, _, generation) = self.occupied(operation, State::Available)?;
                if generation.activation != point.activation
                    || self.counts[operation] != point.occurrence
                {
                    return Err(custody());
                }
            }
            ExprKind::RecordConstruct { .. } => {
                self.available(segment, operation, State::Partial)?
            }
            ExprKind::Local(local) => {
                let (source, mode) = if matches!(expression.ty, ExprType::Record(_)) {
                    (self.shape.initial_let, Transfer::Move)
                } else {
                    (self.shape.next_let, Transfer::Copy)
                };
                if self.sites[source].ok_or_else(phase)?.subject as usize != local.0 {
                    return Err(phase());
                }
                self.new_binding(segment, source, operation, mode)?;
            }
            ExprKind::Parameter(parameter) => {
                let source = self.shape.step_entry;
                if self.sites[source].ok_or_else(phase)?.subject as usize != parameter.0 {
                    return Err(phase());
                }
                self.new_binding(segment, source, operation, Transfer::Copy)?;
            }
            ExprKind::CopyFieldRead {
                owner: Place::Local(local),
                field,
                ..
            } => {
                let source = self.shape.initial_let;
                let (_, record, _) = self.occupied(source, State::Available)?;
                let selected = record
                    .value
                    .ok_or_else(custody)?
                    .bits
                    .get(field.0)
                    .copied()
                    .ok_or_else(payload)?;
                let expected = self
                    .oracle
                    .value(operation, point.occurrence, point.activation)?;
                if self.sites[source].ok_or_else(phase)?.subject as usize != local.0
                    || record.field_mask != 3
                    || expected.bits != [selected, 0]
                {
                    return Err(payload());
                }
                self.reserve(segment, operation, point.activation)?;
                self.available(segment, operation, State::Reserved)?;
            }
            ExprKind::Binary { .. }
            | ExprKind::IntegerLiteral(_)
            | ExprKind::FormedRangeLiteral(_) => {
                self.reserve(segment, operation, point.activation)?;
                self.available(segment, operation, State::Reserved)?;
                if matches!(expression.kind, ExprKind::Binary { .. }) {
                    let (work, _) = self.last_binary.take().ok_or_else(custody)?;
                    if work != point.work {
                        return Err(phase());
                    }
                }
            }
            _ => return Err(phase()),
        }
        Ok(())
    }

    fn publication(&mut self, segment: &mut Segment<'_>) -> Result<(), ExecutionError> {
        let point = segment.point();
        let site = point.operation as usize;
        let Some(expression) = self.plan.operations[site].expression.as_ref() else {
            return Err(phase());
        };
        match &expression.kind {
            ExprKind::RecordConstruct { fields, .. } => {
                let [left, right] = self.children(site)?;
                let [first, second] = fields.as_slice() else {
                    return Err(phase());
                };
                let first = first.field.0;
                let second = second.field.0;
                self.reserve(segment, site, point.activation)?;
                self.set_field(segment, site, left, first, true)?;
                self.set_field(segment, site, right, second, true)?;
            }
            ExprKind::Binary { op, .. } => {
                let [left, right] = self.children(site)?;
                let (_, a, _) = self.occupied(left, State::Available)?;
                let (_, b, _) = self.occupied(right, State::Available)?;
                let integer = |row: Row| -> Result<i64, ExecutionError> {
                    Ok(row
                        .value
                        .filter(|value| value.kind == SlotValueKind::Range)
                        .ok_or_else(payload)?
                        .bits[0] as i64)
                };
                let x = integer(a)?;
                let y = integer(b)?;
                let bits = match op {
                    BinaryOp::LessEqual => u64::from(x <= y),
                    BinaryOp::Subtract => x.checked_sub(y).ok_or_else(payload)? as u64,
                    _ => return Err(phase()),
                };
                let expected = self
                    .oracle
                    .value(site, point.occurrence, point.activation)?;
                if expected.bits != [bits, 0]
                    || self.last_binary.replace((point.work, bits)).is_some()
                {
                    return Err(payload());
                }
                self.vacate(segment, right, false)?;
                self.vacate(segment, left, false)?;
            }
            _ => (),
        }
        Ok(())
    }

    fn validate_segment(&mut self, segment: &mut Segment<'_>) -> Result<(), ExecutionError> {
        let point = segment.point();
        let site = point.operation as usize;
        let operation = self.plan.operations.get(site).ok_or_else(phase)?;
        match segment.position.boundary {
            TimelineBoundary::Enter => self.enter(point)?,
            TimelineBoundary::EntryBody if site == self.shape.step_entry => {
                let [argument] = self.children(self.shape.step_call)?;
                self.new_binding(segment, argument, site, Transfer::Copy)?;
                self.vacate(segment, argument, true)?;
            }
            TimelineBoundary::Suspend {
                child,
                reason: SuspensionReason::Call,
            } => {
                if ![self.shape.seed_call, self.shape.step_call].contains(&site)
                    || self.call_admission.replace((point, child)).is_some()
                {
                    return Err(custody());
                }
            }
            TimelineBoundary::Suspend {
                child,
                reason: SuspensionReason::Child,
            } if site == self.shape.next_let => {
                if child.operation as usize != self.shape.step_call {
                    return Err(phase());
                }
                if point.occurrence > 1 {
                    let (_, _, previous) = self.occupied(site, State::Available)?;
                    if previous.number + 1 != point.occurrence {
                        return Err(custody());
                    }
                    self.vacate(segment, site, false)?;
                }
            }
            TimelineBoundary::Cut(_, CutSite::ValuePublication) => self.publication(segment)?,
            TimelineBoundary::Branch => {
                if !self.shape.branches.contains(&site) {
                    return Err(phase());
                }
                let [predicate] = self.children(site)?;
                self.vacate(segment, predicate, false)?;
            }
            TimelineBoundary::Complete if site == self.shape.initial_let => {
                self.new_binding(segment, self.shape.seed_call, site, Transfer::Move)?
            }
            TimelineBoundary::Complete if site == self.shape.next_let => {
                self.new_binding(segment, self.shape.step_call, site, Transfer::Copy)?;
                self.vacate(segment, self.shape.step_call, true)?;
            }
            TimelineBoundary::Complete if self.shape.field_assignments.contains(&site) => {
                let block = self
                    .plan
                    .executable
                    .function(operation.function)?
                    .block(operation.block);
                let Some(Statement::CopyFieldAssign { owner, field, .. }) =
                    block.statements().get(operation.statement)
                else {
                    return Err(phase());
                };
                let state = self.shape.initial_let;
                let [rhs] = self.children(site)?;
                if self.sites[state].ok_or_else(phase)?.subject as usize != owner.0 {
                    return Err(phase());
                }
                self.set_field(segment, state, rhs, field.0, false)?;
            }
            TimelineBoundary::Complete if operation.role == PlanRole::Expression => {
                self.complete_expression(segment)?
            }
            TimelineBoundary::Leave => {
                let [operand] = self.children(site)?;
                if site == self.shape.root_return {
                    self.new_binding(segment, operand, site, Transfer::Move)?;
                    self.vacate(segment, self.shape.next_let, false)?;
                } else if point.operation == self.seed.return_operation {
                    self.convert(segment, self.seed)?;
                    self.transfer(segment, operand, self.shape.seed_call, Transfer::Move)?;
                } else if point.operation == self.step.return_operation {
                    self.convert(segment, self.step)?;
                    self.transfer(segment, operand, self.shape.step_call, Transfer::Copy)?;
                    self.vacate(segment, operand, false)?;
                    self.vacate(segment, self.shape.step_entry, false)?;
                } else {
                    return Err(phase());
                }
                self.release(point)?;
            }
            _ => (),
        }
        if segment.rows.next != segment.rows.count {
            return Err(phase());
        }
        Ok(())
    }

    pub(super) fn accept(
        &mut self,
        event: TimelineEvent<'p>,
        mut work: impl FnMut(usize) -> Result<(), ExecutionError>,
    ) -> Result<(), ExecutionError> {
        // The new bounded replay uses one fixed pending segment, performs no
        // dynamic allocation, and prepays each read/compare before consuming it.
        // Per-row payload operands allow at most one compound packing level.
        work(1)?;
        match event {
            TimelineEvent::Slot { position, row } => {
                work(1)?;
                self.pending.append(position, row)
            }
            TimelineEvent::Boundary { position, .. } => {
                let rows = std::mem::replace(&mut self.pending, SlotSegment::EMPTY);
                work(
                    4 + rows.count * 32
                        + if position.boundary == TimelineBoundary::Leave {
                            SLOT_CAPACITY
                        } else {
                            0
                        },
                )?;
                self.validate_segment(&mut Segment { position, rows })
            }
        }
    }

    pub(super) fn finish(&self) -> Result<(usize, usize), ExecutionError> {
        let mut live = self.inventory.rows.iter().filter_map(|row| {
            matches!(
                row.state,
                State::Available | State::Reserved | State::Partial
            )
            .then_some(row)
        });
        let delivery = live.next().ok_or_else(custody)?;
        if live.next().is_some()
            || delivery.state != State::Available
            || delivery.generation
                != Some(Generation {
                    site: self.shape.root_return,
                    activation: 1,
                    number: 1,
                })
            || delivery.value != Some(self.oracle.value(self.shape.root_return, 1, 1)?)
            || delivery.field_mask != 3
            || self.inventory.hold.is_some()
            || self.active_callee.is_some()
            || self.call_admission.is_some()
            || self.last_binary.is_some()
            || self.pending.count != 0
            || self.counts.iter().sum::<u32>() != 1_222
            || (self.entered, self.converted, self.mutations) != (66, 65, 128)
            || self.writes + self.transfers != 3_791
        {
            return Err(custody());
        }
        Ok((self.writes, self.transfers))
    }
}
