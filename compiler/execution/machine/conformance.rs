//! Separately admitted, non-owning conformance evidence. This module does not
//! execute source or grant an operation. The ordinary driver remains unchanged.
use super::*;
use std::cell::Ref;
#[cfg(test)]
thread_local! {
    static SWAP_PARAMETERS:std::cell::Cell<Option<(FunctionId,Place,Place)>>=const {std::cell::Cell::new(None)};
}
mod authority;
mod compare;
#[cfg(test)]
#[allow(
    dead_code,
    clippy::collapsible_if,
    clippy::needless_lifetimes,
    clippy::nonminimal_bool,
    clippy::too_many_arguments,
    clippy::type_complexity
)]
pub(in crate::execution) mod n1;
pub(in crate::execution) mod replay;
#[cfg(test)]
mod sentinel_tests;
pub use compare::{compare, Comparison, ComparisonLimits};

/// All limits belong to observation, never to ordinary fuel or storage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub records: usize,
    pub work: usize,
    pub storage: usize,
    pub lineage: usize,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            records: 32_768,
            work: 1_000_000,
            storage: 16_777_216,
            lineage: 128,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Incomplete {
    Admission,
    Allocation,
    Records,
    Work,
    UncoveredState,
    InvalidState,
    Pending,
    Lineage,
    Authority,
    UnmatchedPhysicalFailure,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Cut {
    Start,
    Fuel,
    Storage(usize),
    Depth,
    ExpressionDepth(usize),
    Transition,
    Final,
}

// A flat vocabulary bounds traversal, comparison and destruction. No record
// contains a live payload, heap-owning recursive value or authority handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Record {
    Cut(Cut, u64, usize, Span, Option<Span>, bool),
    Accounting(ExecutionLimits, Option<usize>),
    Frame(u64, FunctionId, BasicBlockId, usize, Option<u64>, Span),
    FrameStorage(usize),
    Slot(Place, u8),
    Operand,
    Bool(bool),
    Range(hir::RangeTypeId, i64),
    Raw(i64),
    Reference(BorrowKind, ReferentType, u64, Place),
    NoValue,
    End,
    Delivered,
    Stop(u8, Span, Option<Span>),
    Trap(hir::RangeTypeId, i64, i64, i128),
    Limit(&'static str),
    Meta(Part, [u64; 8]),
    Origin(Span),
    Payload,
    Absent,
    TemporaryBegin(u64, u64, crate::mir::temporaries::RegionId, Option<u64>),
    TemporaryRegister(u64, usize, crate::mir::temporaries::SiteId),
    TemporaryTransfer(u64, usize, crate::mir::temporaries::Destination),
    TemporaryCleanup(u64, usize),
    TemporaryRetire(u64),
    ResourceEvent(u8, u64),
    TrustedEvent(trusted::Event),
    Continuation(u64),
    CallSite(Span),
    Expression(usize),
    ExprType(ExprType),
    Binary(BinaryOp),
    Destination(u64, Place, Option<(hir::RecordId, hir::FieldId)>),
    OriginKind(OriginKind),
    Inventory(usize, usize, usize, usize, u8),
    Executing,
    Publication(usize, bool),
    Transit(usize, bool),
    CleanupLeaf(u64, bool),
    LogicalActivation(usize, u64, FunctionId, Option<usize>, Span, u64),
    Control(replay::Address, u8),
    ControlledResponse(replay::Address, replay::Response),
    Releasing(replay::Address, u8, u64),
}
/// Fixed-shape relational rows. Positions are defined by the named row schema,
/// not by a Rust struct layout, address or renderer representation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Part {
    Record,
    Field,
    ResultLayer,
    ResultChain,
    ResultHandle,
    TemporaryHandle,
    SensorHandle,
    Leaf,
    ResultCell,
    ResultMatch,
    ResultMatchFrame,
    InertRecord,
    TemporaryActivation,
    TemporaryOwner,
    State,
    ResourceFrame,
    Scope,
    Generation,
    GenerationSlot,
    PendingRecord,
    PendingField,
    Replacement,
    ReplacementState,
    Holder,
    Buffers,
    TrustedState,
    Token,
    Receipt,
    PendingReceipt,
    Production,
    Completion,
    CompletionOutcome,
    ResultTicket,
    TrustedRetained,
    Task,
    Initializer,
    #[cfg(test)]
    N1Marker,
    #[cfg(test)]
    N1Builder,
    #[cfg(test)]
    N1Pending,
    #[cfg(test)]
    N1ValueCut,
    #[cfg(test)]
    N1QueuePush,
    #[cfg(test)]
    N1QueueEnd,
    #[cfg(test)]
    N1TaskOriginA,
    #[cfg(test)]
    N1TaskOriginB,
    #[cfg(test)]
    N1SlotTransition,
    #[cfg(test)]
    N1SlotBefore,
    #[cfg(test)]
    N1SlotAfter,
}
pub(super) const ABSENT: u64 = u64::MAX;
pub(super) struct Capture {
    pub(super) records: Vec<Record>,
    limits: Limits,
    work: usize,
    pub(super) incomplete: Option<Incomplete>,
    finished: bool,
    expressions: Vec<(usize, usize)>,
    snapshots: usize,
    sealed_count: Option<usize>,
    controlled: bool,
}
pub(super) fn compatibility_shapes() -> [usize; 2] {
    [
        size_of::<Record>(),
        size_of::<std::cell::RefCell<Option<Capture>>>(),
    ]
}
pub(super) fn comparison_shapes() -> [usize; 8] {
    compare::compatibility_shapes()
}
impl Capture {
    fn new(limits: Limits, contract: &contract::Contract<'_>) -> Self {
        let mut capture = Self {
            records: Vec::new(),
            limits,
            work: 0,
            incomplete: None,
            finished: false,
            expressions: Vec::new(),
            snapshots: 0,
            sealed_count: None,
            controlled: false,
        };
        let units = contract.schedule();
        let bytes = limits
            .records
            .checked_mul(units.observation[0])
            .and_then(|n| n.checked_add(units.observation[1]));
        let bytes = bytes.and_then(|n| {
            n.checked_add(
                contract
                    .expressions()
                    .len()
                    .checked_mul(units.extraction[2])?,
            )
        });
        if limits.records == 0
            || limits.records > 1_048_576
            || limits.work == 0
            || limits.work > 100_000_000
            || limits.storage > 268_435_456
            || limits.lineage == 0
            || limits.lineage > 256
            || bytes.map_or(true, |n| n > limits.storage)
        {
            capture.incomplete = Some(Incomplete::Admission);
        } else if capture.records.try_reserve_exact(limits.records).is_err()
            || capture
                .expressions
                .try_reserve_exact(contract.expressions().len())
                .is_err()
        {
            capture.incomplete = Some(Incomplete::Allocation);
        } else if contract.expressions().len() > limits.work {
            capture.incomplete = Some(Incomplete::Work);
        } else {
            capture.work = contract.expressions().len();
            capture.expressions.extend(
                contract
                    .expressions()
                    .iter()
                    .map(|(value, ordinal)| (*value as *const TypedExpr as usize, *ordinal)),
            );
        }
        #[cfg(test)]
        n1::mark_capture(&mut capture);
        capture
    }
    pub(super) fn fail(&mut self, reason: Incomplete) {
        if self.incomplete.is_none() {
            self.incomplete = Some(reason);
        }
    }
    pub(super) fn push(&mut self, record: Record) {
        if self.incomplete.is_some() {
            return;
        }
        if !self.spend() {
            return;
        }
        if self.records.len() == self.limits.records {
            self.fail(Incomplete::Records);
        } else {
            // Capacity was reserved before execution. This cannot allocate.
            self.records.push(record);
        }
    }
    pub(super) fn spend(&mut self) -> bool {
        if self.incomplete.is_some() {
            return false;
        }
        if self.work == self.limits.work {
            self.fail(Incomplete::Work);
            return false;
        }
        self.work += 1;
        true
    }
    fn spend_many(&mut self, amount: usize) -> bool {
        if self.incomplete.is_some() {
            return false;
        }
        let Some(work) = self
            .work
            .checked_add(amount)
            .filter(|n| *n <= self.limits.work)
        else {
            self.fail(Incomplete::Work);
            return false;
        };
        self.work = work;
        true
    }
    pub(super) fn row(&mut self, part: Part, values: &[u64]) {
        if values.len() > 8 {
            self.fail(Incomplete::InvalidState);
            return;
        }
        let mut data = [ABSENT; 8];
        data[..values.len()].copy_from_slice(values);
        self.push(Record::Meta(part, data));
    }
    fn expression(&mut self, value: &TypedExpr) {
        for index in 0..self.expressions.len() {
            if !self.spend() {
                return;
            }
            let (address, ordinal) = self.expressions[index];
            if address == value as *const TypedExpr as usize {
                self.push(Record::Expression(ordinal));
                return;
            }
        }
        self.fail(Incomplete::InvalidState);
    }
    fn fields(&mut self, fields: &[hir::RecordFieldInit]) {
        for field in fields {
            if !self.spend() {
                return;
            }
            self.row(Part::Initializer, &[field.field.0 as u64]);
            self.expression(&field.value);
        }
        self.push(Record::End);
    }
    fn task(&mut self, task: &Task<'_>) {
        // Copied scheduler origins are private until a logical action reaches
        // its approved gate. Reached cuts carry the actual canonical origin.
        self.push(Record::Continuation(task.frame));
        match &task.action {
            Action::Drive => self.row(Part::Task, &[0]),
            Action::Eval(e, d) => {
                self.row(Part::Task, &[1, *d as u64]);
                self.expression(e);
            }
            Action::SiteEval(e, d, a, s) => {
                self.row(Part::Task, &[2, *d as u64, *a, s.0 as u64]);
                self.expression(e);
            }
            Action::RegisterTemporary(a, s) => self.row(Part::Task, &[3, *a, s.0 as u64]),
            Action::FinishTemporary(a) => self.row(Part::Task, &[4, *a]),
            Action::SiteShortCircuit(op, e, d, a, s) => {
                self.row(Part::Task, &[5, *d as u64, *a, s.0 as u64]);
                self.push(Record::Binary(*op));
                self.expression(e);
            }
            Action::Negate => self.row(Part::Task, &[6]),
            Action::Binary(op, ty) => {
                self.row(Part::Task, &[7]);
                self.push(Record::Binary(*op));
                self.push(Record::ExprType(*ty));
            }
            Action::ShortCircuit(op, e, d) => {
                self.row(Part::Task, &[8, *d as u64]);
                self.push(Record::Binary(*op));
                self.expression(e);
            }
            Action::Record(r, fields) => {
                self.row(Part::Task, &[9, r.0 as u64]);
                self.fields(fields);
            }
            Action::Invoke(f, count) => {
                self.row(Part::Task, &[10, f.0 as u64, *count as u64]);
                self.push(Record::CallSite(
                    task.expression.unwrap_or(task.origin.span),
                ));
            }
            Action::Commit(destination) => {
                self.row(Part::Task, &[11]);
                match destination {
                    Destination::Slot(at) => {
                        self.push(Record::Destination(at.frame, at.place, None))
                    }
                    Destination::Field(at, r, f) => {
                        self.push(Record::Destination(at.frame, at.place, Some((*r, *f))))
                    }
                }
            }
            Action::ReplaceCommit(id) => self.row(Part::Task, &[12, *id]),
            Action::Select(yes, no) => self.row(Part::Task, &[13, yes.0 as u64, no.0 as u64]),
            Action::Return => self.row(Part::Task, &[14]),
            Action::DropNoValue => self.row(Part::Task, &[15]),
            Action::PendingNext(id, fields, index, depth) => {
                self.row(Part::Task, &[16, *id, *index as u64, *depth as u64]);
                self.fields(fields);
            }
            Action::PendingField(id, field) => self.row(Part::Task, &[17, *id, field.0 as u64]),
            Action::ResultRecordNext(id, fields, depth) => {
                self.row(Part::Task, &[18, *id as u64, *depth as u64]);
                self.fields(fields);
            }
            Action::ResultRecordField(id, fields, depth) => {
                self.row(Part::Task, &[19, *id as u64, *depth as u64]);
                self.fields(fields);
            }
            Action::ResultComplete(id) => self.row(Part::Task, &[20, id.0 as u64]),
            Action::ResultSelect(ty, yes, no) => {
                self.row(Part::Task, &[21, ty.0 as u64, yes.0 as u64, no.0 as u64])
            }
            Action::TrustedInvoke(plan, count, activation) => {
                self.row(Part::Task, &[22, *plan as u64, *count as u64, *activation])
            }
            Action::CompletionAttempt => self.row(Part::Task, &[23]),
            Action::CompletionRelease => self.row(Part::Task, &[24]),
            Action::CompletionDeliver => self.row(Part::Task, &[25]),
        }
        self.push(Record::End);
    }
    fn public(&mut self, value: &RuntimeValue) {
        match value {
            RuntimeValue::Bool(v) => self.push(Record::Bool(*v)),
            RuntimeValue::Range(v) => self.push(Record::Range(v.ty, v.value)),
            RuntimeValue::Record { record, fields } => {
                self.range_record(*record, fields, fields.capacity());
            }
            RuntimeValue::Result(layers) => {
                self.row(Part::ResultChain, &[layers.capacity() as u64]);
                for layer in layers {
                    if !self.spend() {
                        return;
                    }
                    self.row(
                        Part::ResultLayer,
                        &[
                            layer.ty.0 as u64,
                            match layer.tag {
                                hir::ResultTag::Ok => 0,
                                hir::ResultTag::Error => 1,
                            },
                        ],
                    );
                    match &layer.payload {
                        None => self.push(Record::Absent),
                        Some(ResultPayload::Bool(value)) => self.push(Record::Bool(*value)),
                        Some(ResultPayload::Range(value)) => {
                            self.push(Record::Range(value.ty, value.value))
                        }
                        Some(ResultPayload::Record { record, fields }) => {
                            self.range_record(*record, fields, fields.capacity());
                        }
                    }
                }
                self.push(Record::End);
            }
        }
    }
    fn ordered_index<T>(
        &mut self,
        fields: &[(hir::FieldId, T)],
        previous: Option<usize>,
    ) -> Option<usize> {
        let mut selected = None;
        for (index, (field, _)) in fields.iter().enumerate() {
            if !self.spend() {
                return None;
            }
            if previous.is_some_and(|p| field.0 <= p) {
                continue;
            }
            match selected {
                None => selected = Some(index),
                Some(old) if fields[old].0 == *field => {
                    self.fail(Incomplete::InvalidState);
                    return None;
                }
                Some(old) if field.0 < fields[old].0 .0 => selected = Some(index),
                _ => (),
            }
        }
        if selected.is_none() {
            self.fail(Incomplete::InvalidState);
        }
        selected
    }
    fn range_record(
        &mut self,
        record: hir::RecordId,
        fields: &[(hir::FieldId, RangeValue)],
        capacity: usize,
    ) {
        self.row(Part::Record, &[record.0 as u64, capacity as u64, 0]);
        let mut previous = None;
        for _ in 0..fields.len() {
            let Some(index) = self.ordered_index(fields, previous) else {
                return;
            };
            let (field, value) = &fields[index];
            previous = Some(field.0);
            self.row(Part::Field, &[field.0 as u64]);
            self.push(Record::Range(value.ty, value.value));
        }
        self.push(Record::End);
    }
    pub(super) fn value(&mut self, value: &Value) {
        self.value_at(value, 0);
    }
    fn value_at(&mut self, value: &Value, depth: usize) {
        if !self.spend() {
            return;
        }
        if depth == self.limits.lineage {
            self.fail(Incomplete::Lineage);
            return;
        }
        match value {
            Value::Public(v) => self.public(v),
            Value::Raw(v) => self.push(Record::Raw(*v)),
            Value::Reference {
                kind,
                referent,
                location,
            } => self.push(Record::Reference(
                *kind,
                *referent,
                location.frame,
                location.place,
            )),
            Value::Completion => self.push(Record::NoValue),
            Value::Result(id) => self.row(Part::ResultHandle, &[id.0 as u64]),
            Value::Temporary(id) => {
                self.row(Part::TemporaryHandle, &[id.activation, id.ordinal as u64])
            }
            Value::Resource { ty, identity } => {
                self.row(Part::SensorHandle, &[ty.0 as u64, *identity])
            }
            Value::Leaf {
                resource,
                record,
                identity,
            } => self.row(Part::Leaf, &[resource.0 as u64, record.0 as u64, *identity]),
            Value::Aggregate { record, fields } => {
                self.row(
                    Part::Record,
                    &[record.0 as u64, fields.capacity() as u64, 1],
                );
                let mut previous = None;
                for _ in 0..fields.len() {
                    let Some(index) = self.ordered_index(fields, previous) else {
                        return;
                    };
                    let (field, value) = &fields[index];
                    previous = Some(field.0);
                    self.row(Part::Field, &[field.0 as u64]);
                    self.value_at(value, depth + 1);
                }
                self.push(Record::End);
            }
        }
    }
    pub(super) fn outcome(&mut self, outcome: Result<&ExecutionResult, &ExecutionError>) {
        match outcome {
            Ok(v) => {
                self.push(Record::Delivered);
                match v {
                    ExecutionResult::NoValue => self.push(Record::NoValue),
                    ExecutionResult::Value(v) => self.public(v),
                }
            }
            Err(e) => {
                let class = match e.kind {
                    ErrorKind::RangeTrap { .. } => 1,
                    ErrorKind::ConfiguredLimit(_) => 2,
                    ErrorKind::Integrity(_) => 3,
                    ErrorKind::Host(_) => 4,
                    _ => {
                        self.fail(Incomplete::UncoveredState);
                        return;
                    }
                };
                self.push(Record::Stop(class, e.origin, e.expression));
                match e.kind {
                    ErrorKind::RangeTrap {
                        ty,
                        min,
                        max,
                        computed,
                    } => self.push(Record::Trap(ty, min, max, computed)),
                    ErrorKind::ConfiguredLimit(name) => self.push(Record::Limit(name)),
                    _ => (),
                }
                // Diagnostic trace wording/capacity are presentation. Logical
                // activations have already been captured, without taking the
                // session's reserved diagnostic backing.
            }
        }
        self.push(Record::End);
        self.finished = true;
        self.sealed_count = Some(self.records.len());
    }
}

impl Machine<'_> {
    #[cfg(test)]
    pub(super) fn conformance_parameter_control(&mut self, function: FunctionId) {
        if self.observation.borrow().is_none() {
            return;
        }
        let control = SWAP_PARAMETERS.with(|slot| slot.get());
        let Some((target, first, second)) = control else {
            return;
        };
        if target != function {
            return;
        }
        SWAP_PARAMETERS.with(|slot| slot.set(None));
        let slots = &mut self.frames.last_mut().unwrap().slots;
        let a = slots.iter().position(|(place, _)| *place == first).unwrap();
        let b = slots
            .iter()
            .position(|(place, _)| *place == second)
            .unwrap();
        let (a, b) = if a < b { (a, b) } else { (b, a) };
        let (left, right) = slots.split_at_mut(b);
        // A deliberately wrong, but locally typed and conserving, engine
        // transfer. Actual payloads move; no token or Result is cloned.
        std::mem::swap(&mut left[a].1, &mut right[0].1);
    }
    pub(super) fn observe_cleanup_leaf(&self, value: &Value, finished: bool) {
        let Value::Leaf { identity, .. } = value else {
            return;
        };
        if let Some(capture) = self.observation.borrow_mut().as_mut() {
            capture.push(Record::CleanupLeaf(*identity, finished));
        }
    }
    pub(super) fn observe_transit(
        &self,
        id: results::OwnerId,
        finished: bool,
        destination: Option<Destination>,
    ) {
        if let Some(c) = self.observation.borrow_mut().as_mut() {
            c.push(Record::Transit(id.0, finished));
            if !finished {
                c.push(match destination {
                    None => Record::Operand,
                    Some(Destination::Slot(at)) => Record::Destination(at.frame, at.place, None),
                    Some(Destination::Field(at, record, field)) => {
                        Record::Destination(at.frame, at.place, Some((record, field)))
                    }
                });
            }
        }
    }
    pub(super) fn observe_publication(&self, root: results::OwnerId, delivered: bool) {
        if let Some(c) = self.observation.borrow_mut().as_mut() {
            c.push(Record::Publication(root.0, delivered));
        }
    }
    pub(super) fn observe_action(&self, task: &Task<'_>) {
        if let Some(c) = self.observation.borrow_mut().as_mut() {
            #[cfg(test)]
            n1::record_task_origin(c, &self.n1_observation_failed, task);
            c.push(Record::Executing);
            c.task(task);
        }
    }
    pub(super) fn observe(&self, cut: Cut) {
        let mut observer = self.observation.borrow_mut();
        let Some(c) = observer.as_mut() else {
            return;
        };
        if c.incomplete.is_some() {
            return;
        }
        if self.frames.len() > c.limits.lineage {
            c.fail(Incomplete::Lineage);
            return;
        }
        c.push(Record::Cut(
            cut,
            self.steps,
            self.frames.len(),
            self.origin.span,
            self.expression,
            self.terminal,
        ));
        c.push(Record::OriginKind(self.origin.kind));
        let mut slots = 0usize;
        for frame in &self.frames {
            if !c.spend() {
                return;
            }
            slots = slots.saturating_add(frame.slots.len());
        }
        c.push(Record::Inventory(
            c.snapshots,
            slots,
            self.values.len(),
            self.tasks.len(),
            u8::from(self.resources.is_some())
                | (u8::from(self.results.is_some()) << 1)
                | (u8::from(self.temporaries.is_some()) << 2)
                | (u8::from(self.trusted.is_some()) << 3),
        ));
        c.snapshots += 1;
        let start = c.records.len();
        let mut parent = None;
        for f in &self.frames {
            if c.incomplete.is_some() {
                return;
            }
            let Ok(definition) = self.executable.function(f.function) else {
                c.fail(Incomplete::InvalidState);
                return;
            };
            let mut found = false;
            for (id, block) in definition.blocks() {
                if c.incomplete.is_some() {
                    return;
                }
                if !c.spend() {
                    return;
                }
                if id == f.block {
                    found = f.statement <= block.statements().len();
                    break;
                }
            }
            if !found {
                c.fail(Incomplete::InvalidState);
                return;
            }
            c.push(Record::Frame(
                f.id,
                f.function,
                f.block,
                f.statement,
                parent,
                f.call_site,
            ));
            c.push(Record::FrameStorage(f.slots.capacity()));
            parent = Some(f.id);
            for (place, slot) in &f.slots {
                if c.incomplete.is_some() {
                    return;
                }
                let state = match slot {
                    Slot::Uninitialized => 0,
                    Slot::Available(_) => 1,
                    Slot::Vacant => 2,
                    Slot::Transferred => 3,
                    Slot::Cleaned => 4,
                    Slot::Replacing => 5,
                };
                c.push(Record::Slot(*place, state));
                if let Slot::Available(value) = slot {
                    c.value(value);
                }
            }
            c.push(Record::End);
        }
        for value in &self.values {
            if c.incomplete.is_some() {
                return;
            }
            c.push(Record::Operand);
            c.value(value);
        }
        for task in &self.tasks {
            if !c.spend() {
                return;
            }
            #[cfg(test)]
            n1::record_task_origin(c, &self.n1_observation_failed, task);
            c.task(task);
        }
        if let Some(s) = &self.resources {
            s.observe(c);
        }
        if let Some(s) = &self.results {
            s.observe(c);
        }
        if let Some(s) = &self.temporaries {
            s.observe(c);
        }
        if let Some(s) = &self.trusted {
            s.observe(c);
        }
        // Each storage traversal element has a row above. Admit a conservative
        // multiple before the second walk, including nested payloads.
        let work = c
            .records
            .len()
            .saturating_sub(start)
            .saturating_mul(4)
            .saturating_add(1);
        if !c.spend_many(work) {
            return;
        }
        c.push(Record::Accounting(self.limits, self.storage()));
        c.row(
            Part::Buffers,
            &[
                self.frames.capacity() as u64,
                self.tasks.capacity() as u64,
                self.values.capacity() as u64,
                self.staged_return.unwrap_or(ABSENT),
                self.site.map_or(ABSENT, |s| s.0),
                self.site.map_or(ABSENT, |s| s.1 .0 as u64),
            ],
        );
        c.push(Record::End);
    }
}

enum Engine<'a> {
    Ordinary {
        machine: Machine<'a>,
        outcome: Option<Result<ExecutionResult, ExecutionError>>,
    },
    Selected(trusted::ExecutionSession<'a>),
}
/// Retains the actual interpreter session; evidence owns no resource token.
/// Public conformance inputs are the already approved zero-parameter root and
/// existing limits. No source/public resource input authority is added.
pub struct Session<'a> {
    contract: &'a contract::Contract<'a>,
    engine: Engine<'a>,
    entry: FunctionId,
    authority: Option<authority::View<'a>>,
}
impl<'a> Session<'a> {
    pub fn new(
        contract: &'a contract::Contract<'a>,
        execution: ExecutionLimits,
        observation: Limits,
    ) -> Result<Self, ExecutionError> {
        Self::new_inner(contract, execution, observation, None)
    }
    // Construct an internal controlled conformance session over an approved
    // Contract with addressed responses or bounded physical-failure gates.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(in crate::execution) fn new_controlled(
        contract: &'a contract::Contract<'a>,
        execution: ExecutionLimits,
        observation: Limits,
        input: replay::Input<'_>,
    ) -> Result<Self, ExecutionError> {
        Self::new_inner(contract, execution, observation, Some(input))
    }
    fn new_inner(
        contract: &'a contract::Contract<'a>,
        execution: ExecutionLimits,
        observation: Limits,
        input: Option<replay::Input<'_>>,
    ) -> Result<Self, ExecutionError> {
        contract.validate()?;
        checked_entry(contract.executable, contract.entry(), execution)?;
        let controller = input
            .map(|input| replay::Controller::admit(contract, execution, input))
            .transpose()?;
        let authority = authority::View::extract(contract, authority::Limits::default());
        let engine = if contract.executable.trusted.is_some() {
            Engine::Selected(trusted::ExecutionSession::new(
                contract.executable,
                contract.entry(),
                execution,
            )?)
        } else {
            Engine::Ordinary {
                machine: Machine::new(contract.executable, execution),
                outcome: None,
            }
        };
        let mut session = Self {
            contract,
            engine,
            entry: contract.entry(),
            authority: None,
        };
        *session.machine_mut().control.get_mut() = controller;
        let mut capture = Capture::new(observation, contract);
        match authority {
            Ok(view) => session.authority = Some(view),
            Err(reason) => capture.fail(reason),
        };
        capture.controlled = session.machine().control.borrow().is_some();
        *session.machine_mut().observation.get_mut() = Some(capture);
        session.machine().observe(Cut::Start);
        Ok(session)
    }
    fn machine(&self) -> &Machine<'a> {
        match &self.engine {
            Engine::Ordinary { machine, .. } => machine,
            Engine::Selected(s) => &s.machine,
        }
    }
    fn machine_mut(&mut self) -> &mut Machine<'a> {
        match &mut self.engine {
            Engine::Ordinary { machine, .. } => machine,
            Engine::Selected(s) => &mut s.machine,
        }
    }
    /// Human presentation is separate from complete structured authority.
    /// Rendering failure does not advance or modify the retained execution.
    pub fn render_authority_summary(
        &self,
        allowance: usize,
        verbose: bool,
    ) -> Result<String, ExecutionError> {
        self.authority
            .as_ref()
            .ok_or_else(|| ExecutionError::integrity("structured authority evidence incomplete"))?
            .render_summary(allowance, verbose)
    }
    pub fn advance(&mut self) -> Result<&ExecutionResult, &ExecutionError> {
        match &mut self.engine {
            Engine::Ordinary { machine, outcome } => {
                if outcome.is_none() {
                    *outcome = Some(machine.start(self.entry).and_then(|_| machine.resume()));
                    if outcome.as_ref().unwrap().is_err() {
                        machine.terminal = true;
                    }
                    machine.observe(Cut::Final);
                    machine
                        .observation
                        .borrow_mut()
                        .as_mut()
                        .unwrap()
                        .outcome(outcome.as_ref().unwrap().as_ref());
                }
                outcome.as_ref().unwrap().as_ref()
            }
            Engine::Selected(s) => s.advance(),
        }
    }
    fn capture(&self) -> Ref<'_, Capture> {
        Ref::map(self.machine().observation.borrow(), |o| o.as_ref().unwrap())
    }
    fn primary(&self) -> Option<Result<&ExecutionResult, &ExecutionError>> {
        match &self.engine {
            Engine::Ordinary { outcome, .. } => outcome.as_ref().map(Result::as_ref),
            Engine::Selected(session) => session.recorded(),
        }
    }
    /// Capture completion and capture budgets only. Success does not establish
    /// observation validity or conformance; compare validates both full views.
    pub fn completeness(&self) -> Result<(), Incomplete> {
        let c = self.capture();
        if let Some(reason) = c.incomplete {
            Err(reason)
        } else if !c.finished {
            Err(Incomplete::Pending)
        } else {
            Ok(())
        }
    }
    pub fn record_count(&self) -> usize {
        self.capture().records.len()
    }
    // Project a non-owning ActualCustodyView from a trusted conformance session.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(in crate::execution) fn project_actual_custody_view(
        &'a self,
    ) -> Result<
        crate::execution::native_v2::custody_view::ActualCustodyView<'a>,
        crate::execution::native_v2::custody_view::CustodyViewError,
    > {
        match &self.engine {
            Engine::Selected(session) => session.project_actual_custody_view(),
            Engine::Ordinary { .. } => Err(
                crate::execution::native_v2::custody_view::CustodyViewError::MissingTrustedSession,
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn generous() -> Limits {
        Limits {
            records: 262_144,
            work: 10_000_000,
            storage: 67_108_864,
            lineage: 128,
        }
    }
    #[test]
    fn first_caller_drive_fuel_neighbors_preserve_branch_and_local_custody() {
        let source = include_str!("../../tests/bed_038_n1_data/computational.bow");
        let executable = prepare_execution(source, AdmissionLimits::default()).unwrap();
        let root = executable.entry("compute").unwrap();
        let mir = executable.function(root).unwrap();
        let entry = mir.block(mir.entry());
        let [Statement::Let { local: state, .. }] = entry.statements() else {
            panic!("missing original compute state binding");
        };
        let Terminator::Goto { target: header } = entry.terminator() else {
            panic!("missing original compute loop entry");
        };
        let Terminator::Branch {
            then_target: body, ..
        } = mir.block(*header).terminator()
        else {
            panic!("missing original compute loop body");
        };
        let body_block = mir.block(*body);
        let [Statement::Let { local: next, .. }] = body_block.statements() else {
            panic!("missing original first scalar binding");
        };
        let Terminator::Branch {
            condition,
            then_target,
            else_target,
        } = body_block.terminator()
        else {
            panic!("missing original next comparison Branch");
        };
        let ExprKind::Binary {
            op: BinaryOp::LessEqual,
            left,
            right,
        } = &condition.kind
        else {
            panic!("missing original next comparison");
        };
        assert!(matches!(left.kind, ExprKind::Local(local) if local == *next));
        assert!(matches!(right.kind, ExprKind::IntegerLiteral(16)));
        let ExprType::Range(word) = left.ty else {
            panic!("missing original Word identity");
        };
        assert_eq!(executable.program.ranges()[word.0].name, "Word");
        let origin = executable.origin(root, *body).unwrap();
        let contract =
            contract::Contract::extract(&executable, root, contract::Limits::default()).unwrap();
        assert_eq!(contract.schema().fuel_unit(), 1);
        let local = Place::Local(*next);
        let exact_word = |value: &Value| {
            matches!(value, Value::Public(RuntimeValue::Range(value))
                if value.ty == word && value.value == 13)
        };

        // The literal's attempted charge at 24 is the final positive-fuel
        // neighbor. No run reaches its publication, Binary, or Select.
        for (steps, stop, queue_len) in [
            (21, None, 0),
            (22, Some(condition.span), 1),
            (23, Some(left.span), 3),
            (24, Some(right.span), 2),
        ] {
            let limits = ExecutionLimits {
                steps,
                call_depth: 2,
                expression_depth: 2,
                working_storage: 1328,
                ..ExecutionLimits::default()
            };
            let mut session = Session::new(&contract, limits, Limits::default()).unwrap();
            let failure = session.advance().unwrap_err();
            assert_eq!(failure.kind, ErrorKind::ConfiguredLimit("steps"));
            assert_eq!((failure.origin, failure.expression), (origin.span, stop));
            assert_eq!(session.completeness(), Ok(()));
            let machine = session.machine();
            assert!(machine.terminal);
            assert_eq!((machine.steps, machine.next_frame), (steps, 3));
            assert_eq!(
                (machine.storage(), machine.max_storage.get()),
                (Some(1264), 1328)
            );
            let [frame] = machine.frames.as_slice() else {
                panic!("missing sole retained caller");
            };
            assert_eq!(
                (frame.id, frame.function, frame.block, frame.statement),
                (0, root, *body, 1)
            );
            assert_eq!(frame.slots.len(), 2);
            assert!(exact_word(
                machine
                    .slot(Location {
                        frame: 0,
                        place: local
                    })
                    .unwrap()
            ));
            let Value::Public(RuntimeValue::Record { fields, .. }) = machine
                .slot(Location {
                    frame: 0,
                    place: Place::Local(*state),
                })
                .unwrap()
            else {
                panic!("missing retained caller state");
            };
            assert_eq!(fields.len(), 2);
            for (name, expected) in [("x", 10), ("left", 64)] {
                assert!(fields
                    .iter()
                    .any(
                        |(field, value)| executable.program.fields()[field.0].name == name
                            && value.value == expected
                    ));
            }
            assert_eq!(machine.tasks.len(), queue_len);
            assert!(machine
                .tasks
                .iter()
                .all(|task| task.frame == 0 && task.origin == origin));
            if steps >= 22 {
                let select = &machine.tasks[0];
                assert!(matches!(select.action, Action::Select(yes, no)
                    if (yes, no) == (*then_target, *else_target)));
                assert_eq!(select.expression, None);
            }
            if steps >= 23 {
                let binary = &machine.tasks[1];
                assert!(matches!(
                    binary.action,
                    Action::Binary(BinaryOp::LessEqual, ExprType::Bool)
                ));
                assert_eq!(binary.expression, Some(condition.span));
            }
            if steps == 23 {
                let literal = &machine.tasks[2];
                assert!(matches!(literal.action, Action::Eval(expr, 2)
                    if std::ptr::eq(expr, right.as_ref())));
                assert_eq!(literal.expression, Some(right.span));
            }
            if steps == 24 {
                assert!(matches!(machine.values.as_slice(), [value] if exact_word(value)));
            } else {
                assert!(machine.values.is_empty());
            }

            // Check the observed suffix itself. Fuel is recorded before its
            // attempted charge. Depth and the left publication are observed only
            // after their corresponding successful fuel cuts.
            let capture = session.capture();
            let first = Record::Cut(Cut::Fuel, 21, 1, origin.span, None, false);
            let begin = capture
                .records
                .iter()
                .position(|record| *record == first)
                .unwrap();
            let suffix = &capture.records[begin..];
            let mut cuts = suffix
                .iter()
                .copied()
                .filter(|record| matches!(record, Record::Cut(..)));
            let mut check = |kind, fuel, expression, terminal| {
                assert_eq!(
                    cuts.next(),
                    Some(Record::Cut(
                        kind,
                        fuel,
                        1,
                        origin.span,
                        expression,
                        terminal
                    ))
                );
            };
            check(Cut::Fuel, 21, None, false);
            if steps >= 22 {
                check(Cut::Transition, 22, None, false);
                check(Cut::Fuel, 22, Some(condition.span), false);
            }
            if steps >= 23 {
                check(Cut::ExpressionDepth(1), 23, Some(condition.span), false);
                check(Cut::Transition, 23, Some(condition.span), false);
                check(Cut::Fuel, 23, Some(left.span), false);
            }
            if steps == 24 {
                check(Cut::ExpressionDepth(2), 24, Some(left.span), false);
                check(Cut::Storage(0), 24, Some(left.span), false);
                check(Cut::Transition, 24, Some(left.span), false);
                check(Cut::Fuel, 24, Some(right.span), false);
            }
            check(Cut::Transition, steps, stop, true);
            check(Cut::Final, steps, stop, true);
            assert!(cuts.next().is_none());
            assert_eq!(
                suffix
                    .iter()
                    .filter(|row| **row == Record::Executing)
                    .count() as u64,
                steps - 21
            );
            let mut accounting_rows = 0;
            for row in suffix {
                if let Record::Accounting(configured, current) = row {
                    assert_eq!((*configured, *current), (limits, Some(1264)));
                    accounting_rows += 1;
                }
            }
            assert_eq!(
                accounting_rows,
                suffix
                    .iter()
                    .filter(|row| matches!(row, Record::Cut(..)))
                    .count()
            );
        }
    }

    #[test]
    fn first_true_assignment_actual_fuel_neighbors_and_checked_commit() {
        check_first_true_arm(FirstTrueArmStop::AssignmentCommit);
    }

    #[test]
    fn first_true_arm_goto_actual_fuel_neighbor_and_checked_enqueue() {
        check_first_true_arm(FirstTrueArmStop::GotoEnqueue);
    }

    #[test]
    fn first_joined_statement_actual_fuel_neighbor_and_unselected_rhs() {
        check_first_true_arm(FirstTrueArmStop::JoinedRhsEnqueue);
    }

    #[test]
    fn first_joined_binary_actual_fuel_neighbor_and_unselected_operands() {
        check_first_true_arm(FirstTrueArmStop::JoinedOperandsEnqueue);
    }

    #[test]
    fn first_joined_left_actual_fuel_neighbor_and_field_publication() {
        check_first_true_arm(FirstTrueArmStop::JoinedLeftPublication);
    }

    #[test]
    fn first_joined_right_actual_fuel_neighbor_and_raw_literal_publication() {
        check_first_true_arm(FirstTrueArmStop::JoinedRightPublication);
    }

    #[test]
    fn first_joined_subtraction_actual_step_and_nominal_publication() {
        check_first_true_arm(FirstTrueArmStop::JoinedSubtractionPublication);
    }

    #[test]
    fn first_joined_commit_actual_step_and_field_write() {
        check_first_true_arm(FirstTrueArmStop::JoinedCommit);
    }

    mod third_backedge {
        include!("conformance/third_backedge.rs");
    }

    #[test]
    fn through_third_backedge_actual_ordinary_execution() {
        check_first_true_arm(FirstTrueArmStop::ThirdBackedge);
    }

    #[test]
    fn compute_completion_actual_ordinary_execution() {
        check_first_true_arm(FirstTrueArmStop::ComputeCompletion);
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum FirstTrueArmStop {
        AssignmentCommit,
        GotoEnqueue,
        JoinedRhsEnqueue,
        JoinedOperandsEnqueue,
        JoinedLeftPublication,
        JoinedRightPublication,
        JoinedSubtractionPublication,
        JoinedCommit,
        ThirdBackedge,
        ComputeCompletion,
    }

    fn check_first_true_arm(stop: FirstTrueArmStop) {
        use Cut::{ExpressionDepth, Final, Fuel, Storage, Transition};

        let source = include_str!("../../tests/bed_038_n1_data/computational.bow");
        let executable = prepare_execution(source, AdmissionLimits::default()).unwrap();
        let root = executable.entry("compute").unwrap();
        let mir = executable.function(root).unwrap();
        let entry = mir.block(mir.entry());
        let [Statement::Let { local: state, .. }] = entry.statements() else {
            panic!("missing original caller state binding");
        };
        let Terminator::Goto { target: header } = entry.terminator() else {
            panic!("missing original loop entry");
        };
        let Terminator::Branch {
            then_target: body, ..
        } = mir.block(*header).terminator()
        else {
            panic!("missing original loop body");
        };
        let body_block = mir.block(*body);
        let [Statement::Let { local: next, .. }] = body_block.statements() else {
            panic!("missing original scalar binding");
        };
        let Terminator::Branch {
            then_target: yes,
            else_target: no,
            ..
        } = body_block.terminator()
        else {
            panic!("missing original inner Branch");
        };
        let branch_origin = executable.origin(root, *body).unwrap();
        let [Statement::CopyFieldAssign {
            owner,
            record,
            field,
            value: rhs,
            span,
            ..
        }] = mir.block(*yes).statements()
        else {
            panic!("missing original true-arm CopyFieldAssign");
        };
        assert_eq!(owner, state);
        assert!(matches!(rhs.kind, ExprKind::Local(local) if local == *next));
        let ExprType::Range(word) = rhs.ty else {
            panic!("missing original Word identity");
        };
        let definition = &executable.program.fields()[field.0];
        assert_eq!(
            (
                definition.record,
                definition.name.as_str(),
                definition.range_type()
            ),
            (*record, "x", Some(word))
        );
        let origin = Origin {
            span: *span,
            kind: OriginKind::Statement,
        };
        let state_at = Location {
            frame: 0,
            place: Place::Local(*state),
        };
        let next_at = Location {
            frame: 0,
            place: Place::Local(*next),
        };
        let contract =
            contract::Contract::extract(&executable, root, contract::Limits::default()).unwrap();
        assert_eq!(contract.schema().fuel_unit(), 1);
        let limits = ExecutionLimits {
            steps: 27,
            call_depth: 2,
            expression_depth: 2,
            working_storage: 1328,
            ..ExecutionLimits::default()
        };
        let exact_word = |value: &Value| matches!(value, Value::Public(RuntimeValue::Range(value)) if value.ty == word && value.value == 13);
        let inspect_fields_at = |machine: &Machine<'_>, steps, block, cursor, x, left| {
            let [frame] = machine.frames.as_slice() else {
                panic!("expected the sole caller frame");
            };
            assert_eq!(
                (frame.id, frame.function, frame.block, frame.statement),
                (0, root, block, cursor)
            );
            assert_eq!(
                (machine.steps, machine.next_frame, frame.slots.len()),
                (steps, 3, 2)
            );
            assert_eq!(
                (machine.storage(), machine.max_storage.get()),
                (Some(1264), 1328)
            );
            assert!(exact_word(machine.slot(next_at).unwrap()));
            let Value::Public(RuntimeValue::Record {
                record: actual,
                fields,
            }) = machine.slot(state_at).unwrap()
            else {
                panic!("expected the original caller-owned record");
            };
            assert_eq!((actual, fields.len()), (record, 2));
            for (name, number) in [("x", x), ("left", left)] {
                assert!(fields.iter().any(|(field_id, value)| {
                    let declared = &executable.program.fields()[field_id.0];
                    declared.record == *record
                        && declared.name == name
                        && declared.range_type() == Some(value.ty)
                        && value.value == number
                }));
            }
        };
        let inspect_at = |machine: &Machine<'_>, steps, block, cursor, x| {
            inspect_fields_at(machine, steps, block, cursor, x, 64);
        };
        let inspect = |machine: &Machine<'_>, steps, cursor, x| {
            inspect_at(machine, steps, *yes, cursor, x);
        };
        let drive = |task: &Task<'_>, expected| {
            assert_eq!(
                (task.frame, task.origin, task.expression),
                (0, expected, None)
            );
            assert!(matches!(task.action, Action::Drive));
        };
        let commit = |task: &Task<'_>| {
            assert_eq!(
                (task.frame, task.origin, task.expression),
                (0, origin, None)
            );
            assert!(
                matches!(task.action, Action::Commit(Destination::Field(at, r, f))
                if (at, r, f) == (state_at, *record, *field))
            );
        };
        let check_capture = |capture: &Capture,
                             limits,
                             expected: &[(Cut, u64, Option<Span>, bool)],
                             selected,
                             final_x| {
            assert_eq!(capture.incomplete, None);
            let first = Record::Cut(Fuel, 25, 1, *span, None, false);
            let start = capture
                .records
                .iter()
                .position(|row| *row == first)
                .unwrap();
            let suffix = &capture.records[start..];
            let cuts = suffix
                .iter()
                .copied()
                .filter(|row| matches!(row, Record::Cut(..)));
            assert!(cuts.eq(expected.iter().map(
                |&(cut, fuel, expression, terminal)| Record::Cut(
                    cut, fuel, 1, *span, expression, terminal
                )
            )));
            assert_eq!(
                suffix
                    .iter()
                    .filter(|row| **row == Record::Executing)
                    .count(),
                selected
            );
            let mut accounting = 0;
            for row in suffix {
                if let Record::Accounting(configured, actual) = row {
                    assert_eq!((*configured, *actual), (limits, Some(1264)));
                    accounting += 1;
                }
            }
            assert_eq!(accounting, expected.len());
            for (index, snapshot) in suffix
                .split(|row| matches!(row, Record::Cut(..)))
                .skip(1)
                .enumerate()
            {
                let x = if index + 1 == expected.len() {
                    final_x
                } else {
                    10
                };
                assert!(snapshot.windows(2).any(|rows| matches!(rows,
                        [Record::Meta(Part::Field, words), Record::Range(ty, value)]
                            if words[0] == field.0 as u64 && *ty == word && *value == x)));
                assert!(snapshot.windows(2).any(|rows| matches!(rows,
                        [Record::Slot(place, 1), Record::Range(ty, 13)]
                            if *place == next_at.place && *ty == word)));
            }
        };

        for (steps, expression) in [(25, None), (26, Some(rhs.span))] {
            let limits = ExecutionLimits { steps, ..limits };
            let mut session = Session::new(&contract, limits, Limits::default()).unwrap();
            let failure = session.advance().unwrap_err();
            assert_eq!(failure.kind, ErrorKind::ConfiguredLimit("steps"));
            assert_eq!((failure.origin, failure.expression), (*span, expression));
            assert_eq!(session.completeness(), Ok(()));
            let machine = session.machine();
            assert!(machine.terminal && machine.values.is_empty());
            inspect(machine, steps, usize::from(steps == 26), 10);
            if steps == 25 {
                assert!(machine.tasks.is_empty());
                check_capture(
                    &session.capture(),
                    limits,
                    &[
                        (Fuel, 25, None, false),
                        (Transition, 25, None, true),
                        (Final, 25, None, true),
                    ],
                    0,
                    10,
                );
            } else {
                let [pending, stored] = machine.tasks.as_slice() else {
                    panic!("denied RHS leaves exact Drive and field Commit queued");
                };
                drive(pending, origin);
                commit(stored);
                check_capture(
                    &session.capture(),
                    limits,
                    &[
                        (Fuel, 25, None, false),
                        (Transition, 26, None, false),
                        (Fuel, 26, expression, false),
                        (Transition, 26, expression, true),
                        (Final, 26, expression, true),
                    ],
                    1,
                    10,
                );
            }
        }

        // Step the live interpreter to the authorized endpoint without resume.
        let actual_limits = ExecutionLimits {
            steps: match stop {
                FirstTrueArmStop::AssignmentCommit => 27,
                FirstTrueArmStop::GotoEnqueue => 28,
                FirstTrueArmStop::JoinedRhsEnqueue => 29,
                FirstTrueArmStop::JoinedOperandsEnqueue => 30,
                FirstTrueArmStop::JoinedLeftPublication => 31,
                FirstTrueArmStop::JoinedRightPublication
                | FirstTrueArmStop::JoinedSubtractionPublication
                | FirstTrueArmStop::JoinedCommit => 32,
                FirstTrueArmStop::ThirdBackedge => 83,
                FirstTrueArmStop::ComputeCompletion => 1675,
            },
            ..limits
        };
        let observation = if stop == FirstTrueArmStop::ComputeCompletion {
            Limits {
                records: 524_288,
                storage: 134_217_728,
                ..generous()
            }
        } else {
            Limits::default()
        };
        let mut session = Session::new(&contract, actual_limits, observation).unwrap();
        let machine = session.machine_mut();
        machine.start(root).unwrap();
        loop {
            let caller = machine.frames.first().unwrap();
            assert!([mir.entry(), *header, *body].contains(&caller.block));
            let task = machine.tasks.last().unwrap();
            let branch = task.frame == 0
                && task.origin == branch_origin
                && matches!(task.action, Action::Select(a, b) if (a, b) == (*yes, *no));
            if branch {
                assert_eq!((machine.steps, caller.block), (25, *body));
                assert!(matches!(
                    machine.values.as_slice(),
                    [Value::Public(RuntimeValue::Bool(true))]
                ));
            }
            let selected = machine.tasks.pop().unwrap();
            machine.step(selected).unwrap();
            if branch {
                break;
            }
        }
        inspect(machine, 25, 0, 10);
        let [incoming] = machine.tasks.as_slice() else {
            panic!("missing exact true-arm Drive");
        };
        drive(incoming, branch_origin);
        assert!(machine.values.is_empty());
        let selected = machine.tasks.pop().unwrap();
        machine.step(selected).unwrap();

        inspect(machine, 26, 1, 10);
        let [pending, stored, eval] = machine.tasks.as_slice() else {
            panic!("missing true-arm work");
        };
        drive(pending, origin);
        commit(stored);
        assert_eq!(
            (eval.frame, eval.origin, eval.expression),
            (0, origin, Some(rhs.span))
        );
        assert!(matches!(eval.action, Action::Eval(expr, 1) if std::ptr::eq(expr, rhs)));
        assert!(machine.values.is_empty());
        let selected = machine.tasks.pop().unwrap();
        machine.step(selected).unwrap();

        inspect(machine, 27, 1, 10);
        let [pending, stored] = machine.tasks.as_slice() else {
            panic!("missing pending field Commit");
        };
        drive(pending, origin);
        commit(stored);
        assert!(matches!(machine.values.as_slice(), [value] if exact_word(value)));
        let selected = machine.tasks.pop().unwrap();
        machine.step(selected).unwrap();

        inspect(machine, 27, 1, 13);
        let [pending] = machine.tasks.as_slice() else {
            panic!("expected unselected successor Drive");
        };
        drive(pending, origin);
        assert!(!machine.terminal && machine.values.is_empty());
        let rhs_span = Some(rhs.span);
        check_capture(
            &session.capture(),
            actual_limits,
            &[
                (Fuel, 25, None, false),
                (Transition, 26, None, false),
                (Fuel, 26, rhs_span, false),
                (ExpressionDepth(1), 27, rhs_span, false),
                (Storage(0), 27, rhs_span, false),
                (Transition, 27, rhs_span, false),
                (Storage(0), 27, None, false),
                (Transition, 27, None, false),
            ],
            2,
            13,
        );
        if stop == FirstTrueArmStop::AssignmentCommit {
            return;
        }

        let arm = mir.block(*yes);
        let Terminator::Goto { target: join } = arm.terminator() else {
            panic!("missing original true-arm Goto");
        };
        let goto_origin = executable.origin(root, *yes).unwrap();
        let mut sites = contract.sites().iter().filter(|site| {
            (site.function, site.block, site.statement) == (root, *yes, arm.statements().len())
        });
        let goto = sites.next().unwrap();
        assert!(sites.next().is_none());
        assert_eq!((*yes, *join), (BasicBlockId(4), BasicBlockId(6)));
        assert_eq!(
            (goto.ordinal, goto.role, goto.origin),
            (18, contract::Role::Terminator, goto_origin.span)
        );
        assert_eq!(goto_origin, branch_origin);

        let check_drive_capture = |suffix: &[Record], limits, point, terminal: bool| {
            let (before, origin, tasks_after): (u64, Origin, usize) = point;
            let cuts = suffix.iter().copied().filter_map(|row| {
                if let Record::Cut(cut, fuel, 1, span, None, terminal) = row {
                    assert_eq!(span, origin.span);
                    Some((cut, fuel, terminal))
                } else {
                    assert!(!matches!(row, Record::Cut(..)));
                    None
                }
            });
            let steps = before + u64::from(!terminal);
            let mut expected = vec![(Fuel, before, false), (Transition, steps, terminal)];
            if terminal {
                expected.push((Final, steps, true));
            }
            assert!(cuts.eq(expected.iter().copied()));
            assert_eq!(
                suffix
                    .iter()
                    .filter(|row| **row == Record::Executing)
                    .count(),
                1
            );
            let origins = suffix.iter().filter_map(|row| match row {
                Record::OriginKind(kind) => Some(*kind),
                _ => None,
            });
            assert!(origins.eq(expected.iter().map(|_| origin.kind)));
            assert!(suffix
                .iter()
                .filter_map(|row| match row {
                    Record::Accounting(configured, actual) => Some((*configured, *actual)),
                    _ => None,
                })
                .eq(expected.iter().map(|_| (limits, Some(1264)))));
            let inventory = suffix.iter().filter_map(|row| match row {
                Record::Inventory(_, slots, values, tasks, engine) => {
                    Some((*slots, *values, *tasks, *engine))
                }
                _ => None,
            });
            assert!(inventory.eq(expected.iter().map(|(cut, _, _)| {
                let tasks = if *cut == Transition && !terminal {
                    tasks_after
                } else {
                    0
                };
                (2, 0, tasks, 0)
            })));
            let buffers = suffix.iter().filter_map(|row| match row {
                Record::Meta(Part::Buffers, words) => Some(&words[..6]),
                _ => None,
            });
            let retained = [2, 6, 2, ABSENT, ABSENT, ABSENT];
            assert!(buffers.eq(expected.iter().map(|_| retained.as_slice())));
        };

        let start = session.capture().records.len();
        let machine = session.machine_mut();
        let selected = machine.tasks.pop().unwrap();
        drive(&selected, origin);
        machine.step(selected).unwrap();
        inspect_at(machine, 28, *join, 0, 13);
        assert!(!machine.terminal && machine.values.is_empty());
        assert_eq!(machine.staged_return, None);
        let [queued] = machine.tasks.as_slice() else {
            panic!("expected only the unselected Goto-owned Drive");
        };
        drive(queued, goto_origin);
        {
            let capture = session.capture();
            assert_eq!(capture.incomplete, None);
            check_drive_capture(
                &capture.records[start..],
                actual_limits,
                (27, goto_origin, 1),
                false,
            );
        }

        let check_denied_drive = |at, cursor, steps, origin: Origin| {
            let limits = ExecutionLimits { steps, ..limits };
            let mut denied = Session::new(&contract, limits, Limits::default()).unwrap();
            let failure = denied.advance().unwrap_err();
            assert_eq!(failure.kind, ErrorKind::ConfiguredLimit("steps"));
            assert_eq!((failure.origin, failure.expression), (origin.span, None));
            assert_eq!(denied.completeness(), Ok(()));
            let machine = denied.machine();
            inspect_at(machine, steps, at, cursor, 13);
            assert!(machine.terminal && machine.values.is_empty() && machine.tasks.is_empty());
            assert_eq!(machine.staged_return, None);
            let capture = denied.capture();
            let fuel = Record::Cut(Fuel, steps, 1, origin.span, None, false);
            let start = capture.records.iter().position(|row| *row == fuel).unwrap();
            let selection = capture.records[..start]
                .iter()
                .rposition(|row| *row == Record::Executing)
                .unwrap();
            check_drive_capture(
                &capture.records[selection..],
                limits,
                (steps, origin, 0),
                true,
            );
        };
        if stop == FirstTrueArmStop::GotoEnqueue {
            check_denied_drive(*yes, 1, 27, goto_origin);
            return;
        }

        let [Statement::CopyFieldAssign {
            owner,
            record: joined_record,
            field: joined_field,
            value: joined_rhs,
            span: joined_span,
            ..
        }] = mir.block(*join).statements()
        else {
            panic!("expected the original joined CopyFieldAssign");
        };
        let joined_origin = Origin {
            span: *joined_span,
            kind: OriginKind::Statement,
        };
        assert_eq!((joined_span.start, joined_span.end), (598, 626));
        assert_eq!((owner, joined_record), (state, record));
        let definition = &executable.program.fields()[joined_field.0];
        let steps_type = definition.range_type().unwrap();
        assert_eq!(
            (definition.record, definition.name.as_str()),
            (*record, "left")
        );
        assert_eq!(joined_rhs.ty, ExprType::Range(steps_type));
        let ExprKind::Binary {
            op: BinaryOp::Subtract,
            left,
            right,
        } = &joined_rhs.kind
        else {
            panic!("expected the original joined RHS Binary");
        };
        assert!(
            matches!(left.kind, ExprKind::CopyFieldRead { owner, record: r, field: f }
            if (owner, r, f) == (state_at.place, *record, *joined_field))
        );
        assert!(matches!(right.kind, ExprKind::IntegerLiteral(1)));
        assert_eq!(right.ty, ExprType::IntegerLiteral);
        assert_eq!((joined_rhs.span.start, joined_rhs.span.end), (611, 625));
        assert_eq!((right.span.start, right.span.end), (624, 625));
        let mut sites = contract
            .sites()
            .iter()
            .filter(|site| (site.function, site.block, site.statement) == (root, *join, 0));
        let statement_site = sites.next().unwrap();
        assert_eq!(
            (
                statement_site.ordinal,
                statement_site.role,
                statement_site.origin
            ),
            (24, contract::Role::Statement, joined_origin.span)
        );
        for (ordinal, expression) in [(25, joined_rhs), (26, left.as_ref()), (27, right.as_ref())] {
            let site = sites.next().unwrap();
            assert_eq!(
                (site.ordinal, site.role, site.origin),
                (ordinal, contract::Role::Expression, expression.span)
            );
            assert!(contract
                .expressions()
                .iter()
                .any(|(original, id)| std::ptr::eq(*original, expression) && *id == ordinal));
        }
        assert!(sites.next().is_none());

        check_denied_drive(*join, 0, 28, joined_origin);

        let start = session.capture().records.len();
        let machine = session.machine_mut();
        let selected = machine.tasks.pop().unwrap();
        drive(&selected, goto_origin);
        machine.step(selected).unwrap();
        inspect_at(machine, 29, *join, 1, 13);
        assert!(!machine.terminal && machine.values.is_empty());
        assert_eq!(machine.staged_return, None);
        let [pending, commit, eval] = machine.tasks.as_slice() else {
            panic!("expected joined Drive, field Commit and the unselected RHS");
        };
        drive(pending, joined_origin);
        let joined_commit = |task: &Task<'_>| {
            assert_eq!(
                (task.frame, task.origin, task.expression),
                (0, joined_origin, None)
            );
            assert!(
                matches!(task.action, Action::Commit(Destination::Field(at, r, f))
                if (at, r, f) == (state_at, *record, *joined_field))
            );
        };
        joined_commit(commit);
        assert_eq!(
            (eval.frame, eval.origin, eval.expression),
            (0, joined_origin, Some(joined_rhs.span))
        );
        assert!(matches!(eval.action, Action::Eval(expr, 1) if std::ptr::eq(expr, joined_rhs)));
        let capture = session.capture();
        assert_eq!(capture.incomplete, None);
        let suffix = &capture.records[start..];
        check_drive_capture(suffix, actual_limits, (28, joined_origin, 3), false);
        assert!(suffix
            .iter()
            .filter_map(|row| match row {
                Record::Frame(0, function, block, cursor, None, _) =>
                    Some((*function, *block, *cursor)),
                _ => None,
            })
            .eq([(root, *join, 0), (root, *join, 1)]));
        if stop == FirstTrueArmStop::JoinedRhsEnqueue {
            return;
        }
        let eval_begin = capture.records.len();
        drop(capture);

        let joined_expression = Some(joined_rhs.span);
        let check_eval_capture = |suffix: &[Record], limits, terminal: bool| {
            let expected = if terminal {
                [(Fuel, 29, false), (Transition, 29, true), (Final, 29, true)]
            } else {
                [
                    (Fuel, 29, false),
                    (ExpressionDepth(1), 30, false),
                    (Transition, 30, false),
                ]
            };
            let cuts = suffix
                .iter()
                .copied()
                .filter(|row| matches!(row, Record::Cut(..)));
            assert!(cuts.eq(expected.into_iter().map(|(cut, fuel, terminal)| {
                Record::Cut(
                    cut,
                    fuel,
                    1,
                    joined_origin.span,
                    joined_expression,
                    terminal,
                )
            })));
            let mut execution = suffix
                .iter()
                .enumerate()
                .filter(|(_, row)| **row == Record::Executing);
            let (selected, _) = execution.next().unwrap();
            assert!(execution.next().is_none());
            assert!(matches!(
                &suffix[selected + 1..selected + 4],
                [Record::Continuation(0), Record::Meta(Part::Task, words), Record::Expression(25)]
                    if words[..2] == [1, 1]
            ));
            let inventories = suffix.iter().filter_map(|row| match row {
                Record::Inventory(_, slots, values, tasks, engine) => {
                    Some((*slots, *values, *tasks, *engine))
                }
                _ => None,
            });
            let final_tasks = if terminal { 2 } else { 5 };
            assert!(inventories.eq([2, 2, final_tasks].map(|tasks| (2, 0, tasks, 0))));
            let accounting = suffix.iter().filter_map(|row| match row {
                Record::Accounting(configured, actual) => Some((*configured, *actual)),
                _ => None,
            });
            assert!(accounting.eq([(limits, Some(1264)); 3]));
            let buffers = suffix.iter().filter_map(|row| match row {
                Record::Meta(Part::Buffers, words) => Some(&words[..6]),
                _ => None,
            });
            let retained = [2, 6, 2, ABSENT, ABSENT, ABSENT];
            assert!(buffers.eq([retained.as_slice(); 3]));
            let frames = suffix.iter().filter_map(|row| match row {
                Record::Frame(0, function, block, cursor, None, _) => {
                    Some((*function, *block, *cursor))
                }
                _ => None,
            });
            assert!(frames.eq([(root, *join, 1); 3]));
        };

        // Fixed fuel 29 reaches selection of E26 and denies its charge.
        let denied_limits = ExecutionLimits {
            steps: 29,
            ..limits
        };
        let mut denied = Session::new(&contract, denied_limits, Limits::default()).unwrap();
        let failure = denied.advance().unwrap_err();
        assert_eq!(failure.kind, ErrorKind::ConfiguredLimit("steps"));
        assert_eq!(
            (failure.origin, failure.expression),
            (joined_origin.span, joined_expression)
        );
        assert_eq!(denied.completeness(), Ok(()));
        let denied_machine = denied.machine();
        inspect_at(denied_machine, 29, *join, 1, 13);
        assert!(denied_machine.terminal && denied_machine.values.is_empty());
        assert_eq!(denied_machine.staged_return, None);
        let [pending, commit] = denied_machine.tasks.as_slice() else {
            panic!("E26 fuel denial must retain only D25 and C25");
        };
        drive(pending, joined_origin);
        joined_commit(commit);
        {
            let capture = denied.capture();
            let denied_fuel =
                Record::Cut(Fuel, 29, 1, joined_origin.span, joined_expression, false);
            let fuel_at = capture
                .records
                .iter()
                .position(|row| *row == denied_fuel)
                .unwrap();
            let selected = capture.records[..fuel_at]
                .iter()
                .rposition(|row| *row == Record::Executing)
                .unwrap();
            check_eval_capture(&capture.records[selected..], denied_limits, true);
        }

        let check_operand_eval = |task: &Task<'_>, expression: &TypedExpr| {
            assert_eq!(
                (task.frame, task.origin, task.expression),
                (0, joined_origin, Some(expression.span))
            );
            assert!(matches!(task.action, Action::Eval(expr, 2) if std::ptr::eq(expr, expression)));
        };
        let check_binary_pending = |tasks: &[Task<'_>]| {
            let [pending, commit, binary] = tasks else {
                panic!("expected D25, C25 and the unselected Binary");
            };
            drive(pending, joined_origin);
            joined_commit(commit);
            assert_eq!(
                (binary.frame, binary.origin, binary.expression),
                (0, joined_origin, joined_expression)
            );
            assert!(matches!(
                binary.action,
                Action::Binary(BinaryOp::Subtract, ty) if ty == joined_rhs.ty
            ));
        };
        let check_joined_pending = |tasks: &[Task<'_>]| {
            let (right_eval, pending) = tasks.split_last().unwrap();
            check_binary_pending(pending);
            check_operand_eval(right_eval, right);
        };

        // Dispatch exactly E26. The left operand is topmost and remains unselected.
        let machine = session.machine_mut();
        let selected = machine.tasks.pop().unwrap();
        machine.step(selected).unwrap();
        inspect_at(machine, 30, *join, 1, 13);
        assert!(!machine.terminal && machine.values.is_empty());
        assert_eq!(machine.staged_return, None);
        let (left_eval, pending) = machine.tasks.split_last().unwrap();
        check_joined_pending(pending);
        check_operand_eval(left_eval, left);
        let capture = session.capture();
        assert_eq!(capture.incomplete, None);
        check_eval_capture(&capture.records[eval_begin..], actual_limits, false);
        if stop == FirstTrueArmStop::JoinedOperandsEnqueue {
            return;
        }
        let left_begin = capture.records.len();
        drop(capture);

        let left_expression = Some(left.span);
        let check_operand_capture =
            |suffix: &[Record],
             limits,
             (expression, ordinal),
             task_count,
             expected: &[(Cut, u64, bool, usize)]| {
                let cuts = suffix
                    .iter()
                    .copied()
                    .filter(|row| matches!(row, Record::Cut(..)));
                assert!(cuts.eq(expected.iter().map(|&(cut, fuel, terminal, _)| {
                    Record::Cut(cut, fuel, 1, joined_origin.span, expression, terminal)
                })));
                let mut execution = suffix
                    .iter()
                    .enumerate()
                    .filter(|(_, row)| **row == Record::Executing);
                let (selected, _) = execution.next().unwrap();
                assert!(execution.next().is_none());
                assert!(matches!(
                    &suffix[selected + 1..selected + 4],
                    [Record::Continuation(0), Record::Meta(Part::Task, words), Record::Expression(actual)]
                        if words[..2] == [1, 2] && *actual == ordinal
                ));
                let snapshots = suffix.split(|row| matches!(row, Record::Cut(..))).skip(1);
                let retained = [2, 6, 2, ABSENT, ABSENT, ABSENT];
                let operands = [
                    [Record::Operand, Record::Range(steps_type, 64)],
                    [Record::Operand, Record::Raw(1)],
                ];
                for (snapshot, &(_, _, _, value_count)) in snapshots.zip(expected) {
                    assert!(snapshot.iter().any(|row| matches!(
                        row,
                        Record::Inventory(_, 2, values, tasks, 0)
                            if (*values, *tasks) == (value_count, task_count)
                    )));
                    assert!(snapshot.contains(&Record::Accounting(limits, Some(1264))));
                    assert!(snapshot.iter().any(|row| matches!(
                        row,
                        Record::Meta(Part::Buffers, words) if words[..6] == retained
                    )));
                    assert!(snapshot.iter().any(|row| matches!(
                        row,
                        Record::Frame(0, function, block, 1, None, _)
                            if (*function, *block) == (root, *join)
                    )));
                    assert!(snapshot.windows(2).any(|rows| matches!(rows,
                    [Record::Meta(Part::Field, words), Record::Range(ty, 64)]
                        if words[0] == joined_field.0 as u64 && *ty == steps_type)));
                    assert!(snapshot.windows(2).any(|rows| matches!(rows,
                    [Record::Slot(place, 1), Record::Range(ty, 13)]
                        if (*place, *ty) == (next_at.place, word))));
                    let captured_operands = snapshot
                        .windows(2)
                        .filter(|rows| rows[0] == Record::Operand);
                    assert!(captured_operands
                        .eq(operands[..value_count].iter().map(|value| value.as_slice())));
                }
            };

        let denied_limits = ExecutionLimits {
            steps: 30,
            ..limits
        };
        let mut denied = Session::new(&contract, denied_limits, Limits::default()).unwrap();
        let failure = denied.advance().unwrap_err();
        assert_eq!(failure.kind, ErrorKind::ConfiguredLimit("steps"));
        assert_eq!(
            (failure.origin, failure.expression),
            (joined_origin.span, left_expression)
        );
        assert_eq!(denied.completeness(), Ok(()));
        let denied_machine = denied.machine();
        inspect_at(denied_machine, 30, *join, 1, 13);
        assert!(denied_machine.terminal && denied_machine.values.is_empty());
        assert_eq!(denied_machine.staged_return, None);
        check_joined_pending(&denied_machine.tasks);
        {
            let capture = denied.capture();
            let fuel = Record::Cut(Fuel, 30, 1, joined_origin.span, left_expression, false);
            let fuel_at = capture.records.iter().position(|row| *row == fuel).unwrap();
            let selected = capture.records[..fuel_at]
                .iter()
                .rposition(|row| *row == Record::Executing)
                .unwrap();
            check_operand_capture(
                &capture.records[selected..],
                denied_limits,
                (left_expression, 26),
                4,
                &[
                    (Fuel, 30, false, 0),
                    (Transition, 30, true, 0),
                    (Final, 30, true, 0),
                ],
            );
        }

        // Select the original left field read once. Leave E28 on top.
        let machine = session.machine_mut();
        let selected = machine.tasks.pop().unwrap();
        check_operand_eval(&selected, left);
        machine.step(selected).unwrap();
        inspect_at(machine, 31, *join, 1, 13);
        assert!(!machine.terminal);
        assert_eq!(machine.staged_return, None);
        check_joined_pending(&machine.tasks);
        assert!(matches!(
            machine.values.as_slice(),
            [Value::Public(RuntimeValue::Range(value))]
                if value.ty == steps_type && value.value == 64
        ));
        let capture = session.capture();
        assert_eq!(capture.incomplete, None);
        check_operand_capture(
            &capture.records[left_begin..],
            actual_limits,
            (left_expression, 26),
            4,
            &[
                (Fuel, 30, false, 0),
                (ExpressionDepth(2), 31, false, 0),
                (Storage(0), 31, false, 0),
                (Transition, 31, false, 1),
            ],
        );
        if stop == FirstTrueArmStop::JoinedLeftPublication {
            return;
        }
        let right_begin = capture.records.len();
        drop(capture);

        let right_expression = Some(right.span);
        let denied_limits = ExecutionLimits {
            steps: 31,
            ..limits
        };
        let mut denied = Session::new(&contract, denied_limits, Limits::default()).unwrap();
        let failure = denied.advance().unwrap_err();
        assert_eq!(failure.kind, ErrorKind::ConfiguredLimit("steps"));
        assert_eq!(
            (failure.origin, failure.expression),
            (joined_origin.span, right_expression)
        );
        assert_eq!(denied.completeness(), Ok(()));
        let denied_machine = denied.machine();
        inspect_at(denied_machine, 31, *join, 1, 13);
        assert!(denied_machine.terminal);
        assert_eq!(denied_machine.staged_return, None);
        check_binary_pending(&denied_machine.tasks);
        assert!(matches!(
            denied_machine.values.as_slice(),
            [Value::Public(RuntimeValue::Range(value))]
                if value.ty == steps_type && value.value == 64
        ));
        {
            let capture = denied.capture();
            let fuel = Record::Cut(Fuel, 31, 1, joined_origin.span, right_expression, false);
            let fuel_at = capture.records.iter().position(|row| *row == fuel).unwrap();
            let selected = capture.records[..fuel_at]
                .iter()
                .rposition(|row| *row == Record::Executing)
                .unwrap();
            check_operand_capture(
                &capture.records[selected..],
                denied_limits,
                (right_expression, 27),
                3,
                &[
                    (Fuel, 31, false, 1),
                    (Transition, 31, true, 1),
                    (Final, 31, true, 1),
                ],
            );
        }

        // Select the original right literal once. Leave B26 on top.
        let machine = session.machine_mut();
        let selected = machine.tasks.pop().unwrap();
        check_operand_eval(&selected, right);
        machine.step(selected).unwrap();
        inspect_at(machine, 32, *join, 1, 13);
        assert!(!machine.terminal);
        assert_eq!(machine.staged_return, None);
        check_binary_pending(&machine.tasks);
        assert!(matches!(
            machine.values.as_slice(),
            [Value::Public(RuntimeValue::Range(value)), Value::Raw(1)]
                if value.ty == steps_type && value.value == 64
        ));
        let capture = session.capture();
        assert_eq!(capture.incomplete, None);
        check_operand_capture(
            &capture.records[right_begin..],
            actual_limits,
            (right_expression, 27),
            3,
            &[
                (Fuel, 31, false, 1),
                (ExpressionDepth(2), 32, false, 1),
                (Storage(0), 32, false, 1),
                (Transition, 32, false, 2),
            ],
        );
        if stop == FirstTrueArmStop::JoinedRightPublication {
            return;
        }
        let binary_begin = capture.records.len();
        drop(capture);

        // Step B26 explicitly. Its publication leaves both continuations pending.
        let machine = session.machine_mut();
        let selected = machine.tasks.pop().unwrap();
        assert_eq!(
            (selected.frame, selected.origin, selected.expression),
            (0, joined_origin, joined_expression)
        );
        let result_type = ExprType::Range(steps_type);
        assert!(matches!(
            selected.action,
            Action::Binary(BinaryOp::Subtract, ty) if ty == result_type
        ));
        machine.step(selected).unwrap();
        inspect_at(machine, 32, *join, 1, 13);
        assert!(!machine.terminal);
        assert_eq!(machine.staged_return, None);
        let [pending, commit] = machine.tasks.as_slice() else {
            panic!("expected the unselected D25 and C25");
        };
        drive(pending, joined_origin);
        joined_commit(commit);
        assert!(matches!(
            machine.values.as_slice(),
            [Value::Public(RuntimeValue::Range(value))]
                if value.ty == steps_type && value.value == 63
        ));

        let capture = session.capture();
        assert_eq!(capture.incomplete, None);
        let suffix = &capture.records[binary_begin..];
        let mut execution = suffix
            .iter()
            .enumerate()
            .filter(|(_, row)| **row == Record::Executing);
        let (selected, _) = execution.next().unwrap();
        assert!(execution.next().is_none());
        assert!(matches!(
            &suffix[selected + 1..selected + 5],
            [
                Record::Continuation(0),
                Record::Meta(Part::Task, words),
                Record::Binary(BinaryOp::Subtract),
                Record::ExprType(ty)
            ] if words[0] == 7 && *ty == result_type
        ));
        let cuts = suffix
            .iter()
            .copied()
            .filter(|row| matches!(row, Record::Cut(..)));
        assert!(cuts.eq([Storage(0), Transition]
            .map(|cut| { Record::Cut(cut, 32, 1, joined_origin.span, joined_expression, false) })));
        let snapshots = suffix.split(|row| matches!(row, Record::Cut(..))).skip(1);
        let retained = [2, 6, 2, ABSENT, ABSENT, ABSENT];
        let result = [Record::Operand, Record::Range(steps_type, 63)];
        for (snapshot, value_count) in snapshots.zip([0usize, 1]) {
            assert!(snapshot.iter().any(|row| matches!(
                row,
                Record::Inventory(_, 2, values, 2, 0) if *values == value_count
            )));
            assert!(snapshot.contains(&Record::Accounting(actual_limits, Some(1264))));
            assert!(snapshot.iter().any(|row| matches!(
                row,
                Record::Meta(Part::Buffers, words) if words[..6] == retained
            )));
            assert!(snapshot.iter().any(|row| matches!(
                row,
                Record::Frame(0, function, block, 1, None, _)
                    if (*function, *block) == (root, *join)
            )));
            assert!(snapshot.windows(2).any(|rows| matches!(rows,
                [Record::Meta(Part::Field, words), Record::Range(ty, 64)]
                    if words[0] == joined_field.0 as u64 && *ty == steps_type)));
            assert!(snapshot.windows(2).any(|rows| matches!(rows,
                [Record::Slot(place, 1), Record::Range(ty, 13)]
                    if (*place, *ty) == (next_at.place, word))));
            let operands = snapshot
                .windows(2)
                .filter(|rows| rows[0] == Record::Operand);
            assert!(operands.eq(std::iter::repeat(result.as_slice()).take(value_count)));
        }
        if stop == FirstTrueArmStop::JoinedSubtractionPublication {
            return;
        }
        let commit_begin = capture.records.len();
        drop(capture);

        // Select only the original field Commit. Its existing owner slot is
        // reserved before the field is written, with no new fuel charge.
        let machine = session.machine_mut();
        let call_site = machine.frames[0].call_site;
        let selected = machine.tasks.pop().unwrap();
        joined_commit(&selected);
        machine.step(selected).unwrap();
        inspect_fields_at(machine, 32, *join, 1, 13, 63);
        assert!(!machine.terminal && machine.values.is_empty());
        assert_eq!((machine.staged_return, machine.site), (None, None));
        assert_eq!((machine.origin, machine.expression), (joined_origin, None));
        let [pending] = machine.tasks.as_slice() else {
            panic!("expected only the unselected D25");
        };
        drive(pending, joined_origin);

        let capture = session.capture();
        assert_eq!(capture.incomplete, None);
        let suffix = &capture.records[commit_begin..];
        let mut executing = suffix.iter().filter(|row| **row == Record::Executing);
        assert_eq!(executing.next(), Some(&Record::Executing));
        assert!(executing.next().is_none());
        assert!(matches!(
            &suffix[..4],
            [
                Record::Executing,
                Record::Continuation(0),
                Record::Meta(Part::Task, words),
                Record::Destination(0, place, Some((r, f)))
            ] if words[0] == 11 && (*place, *r, *f) == (state_at.place, *record, *joined_field)
        ));
        let cuts = suffix
            .iter()
            .copied()
            .filter(|row| matches!(row, Record::Cut(..)));
        assert!(cuts.eq([Storage(0), Transition].map(|cut| Record::Cut(
            cut,
            32,
            1,
            joined_origin.span,
            None,
            false
        ))));
        let snapshots = suffix.split(|row| matches!(row, Record::Cut(..))).skip(1);
        for (snapshot, left) in snapshots.zip([64, 63]) {
            assert!(snapshot.contains(&Record::OriginKind(OriginKind::Statement)));
            assert!(snapshot
                .iter()
                .any(|row| matches!(row, Record::Inventory(_, 2, 0, 1, 0))));
            assert!(snapshot.contains(&Record::Accounting(actual_limits, Some(1264))));
            assert!(snapshot.contains(&Record::Frame(0, root, *join, 1, None, call_site)));
            assert!(snapshot.contains(&Record::FrameStorage(2)));
            assert!(snapshot.iter().any(|row| matches!(
                row,
                Record::Meta(Part::Buffers, words) if words[..6] == retained
            )));
            assert!(snapshot.windows(2).any(|rows| matches!(
                rows,
                [Record::Continuation(0), Record::Meta(Part::Task, words)] if words[0] == 0
            )));
            assert!(snapshot.windows(2).any(|rows| matches!(
                rows,
                [Record::Slot(place, 1), Record::Range(ty, 13)]
                    if (*place, *ty) == (next_at.place, word)
            )));
            assert!(snapshot.windows(2).any(|rows| matches!(
                rows,
                [Record::Slot(place, 1), Record::Meta(Part::Record, words)]
                    if *place == state_at.place && words[..3] == [record.0 as u64, 2, 0]
            )));
            for (field, ty, value) in [(*field, word, 13), (*joined_field, steps_type, left)] {
                assert!(snapshot.windows(2).any(|rows| matches!(
                    rows,
                    [Record::Meta(Part::Field, words), Record::Range(kind, number)]
                        if words[0] == field.0 as u64 && (*kind, *number) == (ty, value)
                )));
            }
            assert!(!snapshot.contains(&Record::Operand));
        }
        if matches!(
            stop,
            FirstTrueArmStop::ThirdBackedge | FirstTrueArmStop::ComputeCompletion
        ) {
            drop(capture);
            third_backedge::finish(&mut session, stop == FirstTrueArmStop::ComputeCompletion);
        }
    }

    #[test]
    fn selected_completion_census_preserves_real_delivery_and_repeat() {
        use crate::trusted::{Grants, Scenario, Selection};
        for scenario in [
            Scenario::Sample,
            Scenario::FinishIoFailure,
            Scenario::FinishPartialIoFailure,
        ] {
            let selection = Selection::sensor_demo(scenario, Grants::ALL, &["sample"]).unwrap();
            let e = prepare_execution_with_profile(
                include_str!("../../../examples/sensor_finish.bow"),
                AdmissionLimits::default(),
                &selection,
            )
            .unwrap();
            let c = contract::Contract::extract(
                &e,
                e.entry("sample").unwrap(),
                contract::Limits::default(),
            )
            .unwrap();
            let mut session = Session::new(&c, ExecutionLimits::default(), generous()).unwrap();
            let mut reference =
                trusted::ExecutionSession::new(&e, c.entry(), ExecutionLimits::default()).unwrap();
            assert_eq!(session.advance().unwrap(), reference.advance().unwrap());
            assert_eq!(session.completeness(), Ok(()));
            let count = session.record_count();
            session.advance().unwrap();
            assert_eq!(session.record_count(), count);
            let Engine::Selected(actual) = &session.engine else {
                unreachable!()
            };
            assert_eq!(actual.events(), reference.events());
            assert_eq!(actual.live_sensors(), 0);
        }
    }
    #[test]
    fn selected_observation_exhaustion_never_reclassifies_a_fuel_stop() {
        use crate::trusted::{Grants, Scenario, Selection};
        let selection = Selection::sensor_demo(Scenario::Sample, Grants::ALL, &["sample"]).unwrap();
        let e = prepare_execution_with_profile(
            include_str!("../../../examples/sensor_finish.bow"),
            AdmissionLimits::default(),
            &selection,
        )
        .unwrap();
        let c = contract::Contract::extract(
            &e,
            e.entry("sample").unwrap(),
            contract::Limits::default(),
        )
        .unwrap();
        for steps in [1, 3, 20, 40, 80, 120] {
            let limits = ExecutionLimits {
                steps,
                ..ExecutionLimits::default()
            };
            let mut reference = trusted::ExecutionSession::new(&e, c.entry(), limits).unwrap();
            let mut session = Session::new(
                &c,
                limits,
                Limits {
                    records: 1,
                    ..Limits::default()
                },
            )
            .unwrap();
            assert_eq!(session.advance(), reference.advance());
            assert!(session.completeness().is_err());
            let Engine::Selected(actual) = &session.engine else {
                unreachable!()
            };
            assert_eq!(actual.events(), reference.events());
            assert_eq!(actual.live_sensors(), reference.live_sensors());
        }
    }
    #[test]
    fn ordinary_capture_is_admitted_separately_and_repeat_is_read_only() {
        let e =
            prepare_execution("fn demo()->bool{return true;}", AdmissionLimits::default()).unwrap();
        let c =
            contract::Contract::extract(&e, e.entry("demo").unwrap(), contract::Limits::default())
                .unwrap();
        let mut s = Session::new(&c, ExecutionLimits::default(), Limits::default()).unwrap();
        assert_eq!(s.completeness(), Err(Incomplete::Pending));
        assert_eq!(
            s.advance().unwrap(),
            &ExecutionResult::Value(RuntimeValue::Bool(true))
        );
        assert_eq!(s.completeness(), Ok(()));
        let count = s.record_count();
        s.advance().unwrap();
        assert_eq!(s.record_count(), count);
    }
    #[test]
    fn exhausted_observation_preserves_primary_execution() {
        let e =
            prepare_execution("fn demo()->bool{return true;}", AdmissionLimits::default()).unwrap();
        let c =
            contract::Contract::extract(&e, e.entry("demo").unwrap(), contract::Limits::default())
                .unwrap();
        for limits in [
            Limits {
                records: 1,
                ..Limits::default()
            },
            Limits {
                work: 1,
                ..Limits::default()
            },
            Limits {
                storage: 1,
                ..Limits::default()
            },
        ] {
            let mut s = Session::new(&c, ExecutionLimits::default(), limits).unwrap();
            assert_eq!(
                s.advance().unwrap(),
                &execute(&e, c.entry(), ExecutionLimits::default()).unwrap()
            );
            assert!(s.completeness().is_err());
        }
    }
}

#[cfg(test)]
mod replay_tests;
