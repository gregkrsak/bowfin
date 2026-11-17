//! Source-bound operand generations in the four admitted interpreter fixtures.
//! Keep dynamic expression producers distinct from physical stack positions.

use super::{ObservedPrimary, Original, PhysicalEvidence, SyntheticBoundCapture};
use crate::{
    ast::BinaryOp,
    execution::{
        machine::conformance::n1::{
            ObservedCut, ObservedCutKind as Cut, ObservedOperand, ObservedPublication,
            ObservedTask, ObservedTaskKind as Task, ObservedTerminal, PhysicalEvent,
            PhysicalImage as Image, PhysicalKind as Event, PhysicalValue as Value,
        },
        ExecutionError, RuntimeValue,
    },
    hir::{
        ExprKind, ExprType, FieldId, FunctionId, ParameterId, ParameterType, Place, RangeTypeId,
        RecordId, TypedExpr, ValueType,
    },
    mir::{Statement, Terminator},
};

fn invalid() -> ExecutionError {
    ExecutionError::integrity("N1 interpreter operand custody")
}

fn require(test: bool) -> Result<(), ExecutionError> {
    if test {
        Ok(())
    } else {
        Err(invalid())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Expression {
    selection: usize,
    frame: u64,
    ordinal: usize,
    enqueuer: usize,
}

impl Expression {
    fn from(task: &ObservedTask) -> Result<Self, ExecutionError> {
        let Task::Eval { expression, .. } = task.kind else {
            return Err(invalid());
        };
        let enqueuer = task.enqueued_by_task_record.ok_or_else(invalid)?;
        require(enqueuer < task.record_index)?;
        Ok(Self {
            selection: task.record_index,
            frame: task.frame,
            ordinal: expression,
            enqueuer,
        })
    }
}

#[derive(Clone, Copy)]
enum Producer {
    Expression(Expression),
    Delivery,
}

/// One actual nonroot Return publication and its subsequent operand custody.
/// The stack position is observation data. The selected call and publication
/// identify the generation even when values and positions repeat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct CallResult {
    pub(super) call: usize,
    pub(super) callee: u64,
    pub(super) returned: usize,
    pub(super) published: usize,
    pub(super) index: usize,
    pub(super) value: Value,
    pub(super) consumed: Option<(usize, usize)>,
}

#[derive(Clone, Copy)]
struct Live {
    producer: Producer,
    publication: usize,
    value: Value,
    result: Option<usize>,
}

impl Live {
    fn child(
        self,
        original: &Original<'_, '_, '_>,
        source: &TypedExpr,
        scheduled_by: &ObservedTask,
    ) -> Result<(), ExecutionError> {
        let Producer::Expression(producer) = self.producer else {
            return Err(invalid());
        };
        require(
            producer.frame == scheduled_by.frame
                && producer.enqueuer == scheduled_by.record_index
                && producer.selection < self.publication
                && std::ptr::eq(original.expression(producer.ordinal)?, source)
                && value_type(self.value, source.ty),
        )
    }
}

fn value_type(value: Value, ty: ExprType) -> bool {
    match (value, ty) {
        (Value::Bool(_), ExprType::Bool) | (Value::Raw(_), ExprType::IntegerLiteral) => true,
        (Value::Range(actual, _), ExprType::Range(expected)) => actual == expected,
        (Value::State(actual, ..), ExprType::Record(expected)) => actual == expected,
        _ => false,
    }
}

fn operand(value: Value) -> ObservedOperand {
    match value {
        Value::Bool(value) => ObservedOperand::Bool(value),
        Value::Range(ty, value) => ObservedOperand::Range(ty, value),
        Value::Raw(value) => ObservedOperand::Raw(value),
        Value::State(..) => ObservedOperand::Other,
    }
}

#[derive(Clone, Copy)]
struct Parameter {
    id: ParameterId,
    source: Live,
}

#[derive(Clone, Copy)]
struct Frame {
    raw: u64,
    function: FunctionId,
    call: Option<Expression>,
    parameter: Option<Parameter>,
    base: usize,
}

struct Stack {
    // Frozen fixtures have at most two simultaneous operands and two frames.
    operands: [Option<Live>; 2],
    len: usize,
    frames: [Option<Frame>; 2],
    depth: usize,
    next_frame: u64,
}

impl Stack {
    fn frame(&self) -> Result<Frame, ExecutionError> {
        self.depth
            .checked_sub(1)
            .and_then(|index| self.frames[index])
            .ok_or_else(invalid)
    }

    fn enter(
        &mut self,
        function: FunctionId,
        call: Option<Expression>,
        parameter: Option<Parameter>,
    ) -> Result<(), ExecutionError> {
        *self.frames.get_mut(self.depth).ok_or_else(invalid)? = Some(Frame {
            raw: self.next_frame,
            function,
            call,
            parameter,
            base: self.len,
        });
        self.depth += 1;
        self.next_frame = self.next_frame.checked_add(1).ok_or_else(invalid)?;
        Ok(())
    }

    fn snapshot(&self, task: &ObservedTask) -> Result<(), ExecutionError> {
        let frame = self.frame()?;
        let newest = self.len.checked_sub(1).and_then(|i| self.operands[i]);
        let prior = self.len.checked_sub(2).and_then(|i| self.operands[i]);
        require(
            frame.raw == task.frame
                && frame.function == task.function
                && task.parent_frame
                    == self
                        .depth
                        .checked_sub(2)
                        .and_then(|i| self.frames[i])
                        .map(|f| f.raw)
                && task.operand_count == self.len
                && task.top_operands
                    == [
                        prior.map(|v| operand(v.value)),
                        newest.map(|v| operand(v.value)),
                    ],
        )
    }
}

#[derive(Clone, Copy)]
struct Edit {
    index: usize,
    replacement: Option<PhysicalEvent>,
}

struct Step<'a> {
    cuts: &'a [ObservedCut],
    events: &'a [PhysicalEvent],
    publications: &'a [ObservedPublication],
    executing: Option<usize>,
    latest: usize,
    failed: Option<usize>,
    stopped: bool,
    edit: Option<Edit>,
    results: Option<&'a mut Vec<CallResult>>,
}

// The scope charges the fixed checker state separately from the retained
// typed projections. Checker work is charged against the admitted attempt.
pub(super) const SCRATCH_BYTES: usize =
    std::mem::size_of::<Stack>() + std::mem::size_of::<Step<'static>>();

impl Step<'_> {
    fn next_event(
        &mut self,
        original: &Original<'_, '_, '_>,
    ) -> Result<Option<PhysicalEvent>, ExecutionError> {
        while let Some((event, tail)) = self.events.split_first() {
            original.work(1)?;
            let event = match self.edit {
                Some(edit) if edit.index == event.index => edit.replacement,
                _ => Some(*event),
            };
            if let Some(event) = event {
                // Let slot allocation and reinitialization belong to the
                // independently checked local-generation layer.
                if !matches!(event.kind, Event::Allocate(_) | Event::Reinitialize(_)) {
                    return Ok(Some(event));
                }
            }
            self.events = tail;
        }
        Ok(None)
    }

    fn take_cut(
        &mut self,
        original: &Original<'_, '_, '_>,
        len: usize,
    ) -> Result<ObservedCut, ExecutionError> {
        original.work(1)?;
        let (cut, tail) = self.cuts.split_first().ok_or_else(invalid)?;
        require(cut.record_index > self.latest && cut.value_count == len && !self.stopped)?;
        self.latest = cut.record_index;
        self.cuts = tail;
        self.stopped = Some(cut.record_index) == self.failed;
        Ok(*cut)
    }

    fn cut(
        &mut self,
        original: &Original<'_, '_, '_>,
        stack: &Stack,
        predicate: impl FnOnce(Cut) -> bool,
    ) -> Result<bool, ExecutionError> {
        let cut = *self.cuts.first().ok_or_else(invalid)?;
        require(
            predicate(cut.kind)
                && self
                    .next_event(original)?
                    .map_or(true, |event| event.index > cut.record_index),
        )?;
        self.take_cut(original, stack.len)?;
        Ok(!self.stopped)
    }

    fn event(
        &mut self,
        original: &Original<'_, '_, '_>,
        len: usize,
        kind: Event,
        frame: Option<u64>,
    ) -> Result<PhysicalEvent, ExecutionError> {
        let event = self.next_event(original)?.ok_or_else(invalid)?;
        while self
            .cuts
            .first()
            .is_some_and(|cut| cut.record_index < event.index)
        {
            self.take_cut(original, len)?;
        }
        require(
            event.executing == self.executing
                && event.index > self.latest
                && event.kind == kind
                && event.frame == frame
                && (!self.stopped || kind == Event::ValueCut(false)),
        )?;
        self.latest = event.index;
        self.events = &self.events[1..];
        Ok(event)
    }

    // These predecessor effects occur before the next semantic cut in the
    // selected action. A Pop cannot be moved across a failed publication.
    fn direct_event(
        &mut self,
        original: &Original<'_, '_, '_>,
        len: usize,
        kind: Event,
        frame: Option<u64>,
    ) -> Result<PhysicalEvent, ExecutionError> {
        let next = self.next_event(original)?.ok_or_else(invalid)?;
        require(
            self.cuts
                .first()
                .map_or(true, |cut| next.index < cut.record_index),
        )?;
        self.event(original, len, kind, frame)
    }

    fn pending(
        &mut self,
        original: &Original<'_, '_, '_>,
        stack: &Stack,
        frame: u64,
    ) -> Result<(Value, ObservedPublication), ExecutionError> {
        let (publication, tail) = self.publications.split_first().ok_or_else(invalid)?;
        let publication = *publication;
        let next = self.next_event(original)?.ok_or_else(invalid)?;
        let Event::Pending(value) = next.kind else {
            return Err(invalid());
        };
        require(
            publication.frame == frame
                && publication.pending_record == next.index
                && publication.pending_record.checked_add(1)
                    == Some(publication.storage_cut_record),
        )?;
        self.direct_event(original, stack.len, Event::Pending(value), Some(frame))?;
        require(
            self.cuts
                .first()
                .is_some_and(|cut| cut.record_index == publication.storage_cut_record),
        )?;
        let passed = self.cut(original, stack, |cut| matches!(cut, Cut::Storage(_)))?;
        let result = self.event(original, stack.len, Event::ValueCut(passed), Some(frame))?;
        require(result.index == publication.result_record && passed == publication.succeeded)?;
        self.publications = tail;
        Ok((value, publication))
    }

    fn publish(
        &mut self,
        original: &Original<'_, '_, '_>,
        stack: &mut Stack,
        frame: u64,
        producer: Producer,
        accepts: impl FnOnce(Value) -> bool,
    ) -> Result<bool, ExecutionError> {
        let (value, publication) = self.pending(original, stack, frame)?;
        require(accepts(value))?;
        if !publication.succeeded {
            return Ok(false);
        }

        let event = self.event(original, stack.len, Event::Push(stack.len), Some(frame))?;
        require(
            publication.result_record.checked_add(1) == Some(event.index)
                && event.before == Image::Absent
                && event.after == Image::Available(value),
        )?;
        *stack.operands.get_mut(stack.len).ok_or_else(invalid)? = Some(Live {
            producer,
            publication: event.index,
            value,
            result: None,
        });
        stack.len += 1;
        Ok(true)
    }

    fn pop(
        &mut self,
        original: &Original<'_, '_, '_>,
        stack: &mut Stack,
        frame: Option<u64>,
    ) -> Result<Live, ExecutionError> {
        let index = stack.len.checked_sub(1).ok_or_else(invalid)?;
        let live = stack.operands[index].ok_or_else(invalid)?;
        let raw = self.direct_event(original, stack.len, Event::Pop(index), frame)?;
        require(
            live.publication < raw.index
                && raw.before == Image::Available(live.value)
                && raw.after == Image::Absent,
        )?;
        if let Some(result) = live.result {
            original.work(1)?;
            let consumer = self.executing.ok_or_else(invalid)?;
            let row = self
                .results
                .as_deref_mut()
                .and_then(|rows| rows.get_mut(result))
                .ok_or_else(invalid)?;
            let Producer::Expression(expression) = live.producer else {
                return Err(invalid());
            };
            require(
                frame == Some(expression.frame)
                    && row.call == expression.selection
                    && row.index == index
                    && row.published == live.publication
                    && row.value == live.value
                    && row.published < consumer
                    && consumer < raw.index
                    && row.consumed.is_none(),
            )?;
            row.consumed = Some((consumer, raw.index));
        }
        stack.operands[index] = None;
        stack.len = index;
        Ok(live)
    }

    fn finish(
        &mut self,
        original: &Original<'_, '_, '_>,
        stack: &Stack,
    ) -> Result<(), ExecutionError> {
        require(self.next_event(original)?.is_none() && self.publications.is_empty())?;
        while !self.cuts.is_empty() {
            self.take_cut(original, stack.len)?;
        }
        Ok(())
    }
}

fn enqueuer<'a>(
    original: &Original<'_, '_, '_>,
    prior: &'a [ObservedTask],
    task: &ObservedTask,
) -> Result<&'a ObservedTask, ExecutionError> {
    let key = task.enqueued_by_task_record.ok_or_else(invalid)?;
    original.work(2 + (usize::BITS - prior.len().leading_zeros()) as usize)?;
    let index = prior
        .binary_search_by_key(&key, |selected| selected.record_index)
        .map_err(|_| invalid())?;
    let owner = &prior[index];
    require(owner.frame == task.frame && owner.function == task.function)?;
    Ok(owner)
}

fn state_field(value: Value, record: RecordId, field: FieldId) -> Result<Value, ExecutionError> {
    let Value::State(actual, first, second) = value else {
        return Err(invalid());
    };
    require(actual == record)?;
    let bits = [first, second].get(field.0).copied().ok_or_else(invalid)?;
    Ok(Value::Range(RangeTypeId(field.0), bits))
}

fn value_of(image: Image) -> Result<Value, ExecutionError> {
    let Image::Available(value) = image else {
        return Err(invalid());
    };
    Ok(value)
}

fn leaf(
    original: &Original<'_, '_, '_>,
    step: &mut Step<'_>,
    stack: &mut Stack,
    task: &ObservedTask,
    expression: Expression,
    depth: u64,
) -> Result<(), ExecutionError> {
    if !step.cut(original, stack, |cut| cut == Cut::Fuel)?
        || !step.cut(original, stack, |cut| {
            matches!(cut, Cut::ExpressionDepth(actual) if u64::try_from(actual).ok() == Some(depth))
        })?
    {
        return Ok(());
    }
    let source = original.expression(expression.ordinal)?;
    let frame = Some(task.frame);
    let value = match &source.kind {
        ExprKind::BoolLiteral(bits) => Value::Bool(*bits),
        ExprKind::IntegerLiteral(bits) => Value::Raw(*bits),
        ExprKind::FormedRangeLiteral(bits) => {
            let ExprType::Range(ty) = source.ty else {
                return Err(invalid());
            };
            Value::Range(ty, *bits)
        }
        ExprKind::Parameter(id) => {
            let parameter = stack.frame()?.parameter.ok_or_else(invalid)?;
            require(parameter.id == *id)?;
            let event = step.direct_event(
                original,
                stack.len,
                Event::Read(Place::Parameter(*id)),
                frame,
            )?;
            let value = parameter.source.value;
            require(
                parameter.source.publication < event.index
                    && event.before == Image::Available(value)
                    && event.before == event.after,
            )?;
            value
        }
        ExprKind::Local(id) => {
            let place = Place::Local(*id);
            if matches!(source.ty, ExprType::Record(_)) {
                if !step.cut(original, stack, |cut| cut == Cut::Storage(0))? {
                    return Ok(());
                }
                let event = step.direct_event(original, stack.len, Event::Move(place), frame)?;
                require(event.after == Image::Vacant)?;
                value_of(event.before)?
            } else {
                let event = step.direct_event(original, stack.len, Event::Read(place), frame)?;
                require(event.before == event.after)?;
                value_of(event.after)?
            }
        }
        ExprKind::CopyFieldRead {
            owner,
            record,
            field,
        } => {
            let event =
                step.direct_event(original, stack.len, Event::ReadField(*owner, *field), frame)?;
            let value = state_field(value_of(event.before)?, *record, *field)?;
            require(event.after == Image::Available(value))?;
            value
        }
        ExprKind::Call { .. } | ExprKind::Binary { .. } | ExprKind::RecordConstruct { .. } => {
            // These expressions produce through an independently selected
            // continuation or exactly one successful nonroot Return.
            return Ok(());
        }
        _ => return Err(invalid()),
    };
    require(value_type(value, source.ty))?;
    step.publish(
        original,
        stack,
        task.frame,
        Producer::Expression(expression),
        |actual| actual == value,
    )?;
    Ok(())
}

fn invoke(
    original: &Original<'_, '_, '_>,
    step: &mut Step<'_>,
    stack: &mut Stack,
    owner: &ObservedTask,
    function: FunctionId,
    count: u64,
) -> Result<(), ExecutionError> {
    let call = Expression::from(owner)?;
    let source = original.expression(call.ordinal)?;
    let ExprKind::Call {
        function: target,
        arguments,
    } = &source.kind
    else {
        return Err(invalid());
    };
    require(*target == function && u64::try_from(arguments.len()).ok() == Some(count))?;
    let declaration = original
        .admitted
        .contract()
        .executable
        .program
        .functions()
        .get(function.0)
        .filter(|declaration| declaration.id() == function)
        .and_then(|declaration| declaration.as_ordinary())
        .ok_or_else(invalid)?;
    require(declaration.parameters.len() == arguments.len())?;
    if !step.cut(original, stack, |cut| cut == Cut::Fuel)?
        || !step.cut(original, stack, |cut| cut == Cut::Depth)?
        || !step.cut(original, stack, |cut| matches!(cut, Cut::Storage(_)))?
    {
        // Before the packed entry reserve passes, all caller arguments
        // remain live and no child parameter can own them.
        return Ok(());
    }
    let parameter = match (arguments.as_slice(), declaration.parameters.as_slice()) {
        ([], []) => None,
        ([argument], [parameter]) => {
            let index = stack.len.checked_sub(1).ok_or_else(invalid)?;
            let value = stack.operands[index].ok_or_else(invalid)?;
            value.child(original, argument, owner)?;
            // Call results in these fixtures go to an original Commit,
            // Return, or Binary. Argument transfer cannot erase one.
            require(value.result.is_none())?;
            let Value::Range(ty, _) = value.value else {
                return Err(invalid());
            };
            let formal = original
                .admitted
                .contract()
                .executable
                .program
                .parameter(*parameter);
            require(
                formal.function == function
                    && formal.id == *parameter
                    && matches!(formal.ty, ParameterType::Range(id) | ParameterType::Value(ValueType::Range(id)) if id == ty),
            )?;
            let frame = Some(stack.next_frame);
            let receive = step.direct_event(
                original,
                stack.len,
                Event::BindParameter(*parameter, index),
                frame,
            )?;
            require(
                receive.before == Image::Absent && receive.after == Image::Available(value.value),
            )?;
            let truncate = step.direct_event(
                original,
                stack.len,
                Event::TruncateArguments {
                    start: index,
                    count: 1,
                },
                frame,
            )?;
            require(receive.index.checked_add(3) == Some(truncate.index))?;
            stack.operands[index] = None;
            stack.len = index;
            Some(Parameter {
                id: *parameter,
                source: value,
            })
        }
        _ => return Err(invalid()),
    };
    stack.enter(function, Some(call), parameter)
}

fn record(
    original: &Original<'_, '_, '_>,
    step: &mut Step<'_>,
    stack: &mut Stack,
    owner: &ObservedTask,
) -> Result<(), ExecutionError> {
    let expression = Expression::from(owner)?;
    let source = original.expression(expression.ordinal)?;
    let ExprKind::RecordConstruct { record, fields } = &source.kind else {
        return Err(invalid());
    };
    let [first, second] = fields.as_slice() else {
        return Err(invalid());
    };
    let fields_bytes = original.admitted.contract().schedule().machine[5]
        .checked_mul(2)
        .ok_or_else(invalid)?;
    if !step.cut(original, stack, |cut| cut == Cut::Storage(fields_bytes))? {
        // The public-field-vector reserve precedes either source removal.
        return Ok(());
    }
    let start = stack.len.checked_sub(2).ok_or_else(invalid)?;
    let mut values = [0; 2];
    let mut mask = 0u64;
    let mut last_build = None::<usize>;
    for (ordinal, field) in [first, second].into_iter().enumerate() {
        let position = start + ordinal;
        let live = stack.operands[position].ok_or_else(invalid)?;
        live.child(original, &field.value, owner)?;
        // A checked call-result generation may only end at its caller Pop.
        require(live.result.is_none())?;
        let Value::Range(ty, value) = live.value else {
            return Err(invalid());
        };
        let bit = 1u64
            .checked_shl(u32::try_from(field.field.0).map_err(|_| invalid())?)
            .ok_or_else(invalid)?;
        require(mask & bit == 0)?;
        mask |= bit;
        *values.get_mut(field.field.0).ok_or_else(invalid)? = value;
        // All physical child removals and builder writes are between the
        // initial field-vector reserve and the separate publication reserve.
        let frame = Some(owner.frame);
        let removed = step.direct_event(
            original,
            stack.len,
            Event::DrainField(position, field.field),
            frame,
        )?;
        require(
            live.publication < removed.index
                && removed.before == Image::Available(live.value)
                && removed.after == Image::Absent
                && last_build.map_or(true, |index| index.checked_add(1) == Some(removed.index)),
        )?;
        let build = step.direct_event(
            original,
            stack.len,
            Event::BuildField {
                record: *record,
                field: field.field,
                ty,
                value,
                ordinal: ordinal + 1,
                mask,
            },
            frame,
        )?;
        require(removed.index.checked_add(3) == Some(build.index))?;
        last_build = Some(build.index);
        stack.operands[position] = None;
    }
    require(mask == 3)?;
    stack.len = start;
    let value = Value::State(*record, values[0], values[1]);
    step.publish(
        original,
        stack,
        owner.frame,
        Producer::Expression(expression),
        |actual| actual == value,
    )?;
    Ok(())
}

fn binary(
    original: &Original<'_, '_, '_>,
    step: &mut Step<'_>,
    stack: &mut Stack,
    owner: &ObservedTask,
    short: bool,
    trapped: bool,
) -> Result<(), ExecutionError> {
    let expression = Expression::from(owner)?;
    let source = original.expression(expression.ordinal)?;
    let ExprKind::Binary { op, left, right } = &source.kind else {
        return Err(invalid());
    };
    let frame = Some(owner.frame);
    if short {
        let actual = step.pop(original, stack, frame)?;
        actual.child(original, left, owner)?;
        // The only admitted short-circuit expression skips its right child.
        require(matches!(
            (*op, actual.value),
            (BinaryOp::And, Value::Bool(false)) | (BinaryOp::Or, Value::Bool(true))
        ))?;
        require(!trapped)?;
        step.publish(
            original,
            stack,
            owner.frame,
            Producer::Expression(expression),
            |value| value == actual.value,
        )?;
        return Ok(());
    }
    let rhs = step.pop(original, stack, frame)?;
    rhs.child(original, right, owner)?;
    let lhs = step.pop(original, stack, frame)?;
    lhs.child(original, left, owner)?;
    require(lhs.publication < rhs.publication)?;
    if trapped {
        // The prevalidated primary and exact terminal owner select this
        // branch, not the absence of a proposed publication row.
        require(*op == BinaryOp::Subtract)?;
        return Ok(());
    }
    // This custody check binds the observed result to its original
    // selected expression and exact operands, without redoing arithmetic.
    step.publish(
        original,
        stack,
        owner.frame,
        Producer::Expression(expression),
        |value| value_type(value, source.ty),
    )?;
    Ok(())
}

fn returned(
    original: &Original<'_, '_, '_>,
    step: &mut Step<'_>,
    stack: &mut Stack,
    owner: &ObservedTask,
) -> Result<(), ExecutionError> {
    let Terminator::Return { value } = original.body(owner.function, owner.block)?.terminator()
    else {
        return Err(invalid());
    };
    let frame = stack.frame()?;
    let result = step.pop(original, stack, Some(frame.raw))?;
    result.child(original, value, owner)?;
    require(stack.len == frame.base)?;
    let producer = frame.call.map_or(Producer::Delivery, Producer::Expression);
    if step.publish(original, stack, frame.raw, producer, |value| {
        value == result.value
    })? {
        step.direct_event(
            original,
            stack.len,
            Event::Retire(frame.function),
            Some(frame.raw),
        )?;
        if let (Some(call), Some(rows)) = (frame.call, step.results.as_deref_mut()) {
            original.work(1)?;
            require(rows.len() < rows.capacity())?;
            let live = stack
                .operands
                .get_mut(frame.base)
                .and_then(Option::as_mut)
                .ok_or_else(invalid)?;
            live.result = Some(rows.len());
            rows.push(CallResult {
                call: call.selection,
                callee: frame.raw,
                returned: step.executing.ok_or_else(invalid)?,
                published: live.publication,
                index: frame.base,
                value: live.value,
                consumed: None,
            });
        }
        stack.depth = stack.depth.checked_sub(1).ok_or_else(invalid)?;
        stack.frames[stack.depth] = None;
    }
    Ok(())
}

fn committed(
    original: &Original<'_, '_, '_>,
    step: &mut Step<'_>,
    stack: &mut Stack,
    owner: &ObservedTask,
    dest: Place,
    field: Option<(RecordId, FieldId)>,
) -> Result<(), ExecutionError> {
    let body = original.body(owner.function, owner.block)?;
    let statement = body.statements().get(owner.statement).ok_or_else(invalid)?;
    let result = step.pop(original, stack, Some(owner.frame))?;
    let child = match statement {
        Statement::Let {
            initializer, local, ..
        } if dest == Place::Local(*local) && field.is_none() => initializer,
        Statement::CopyFieldAssign {
            owner,
            record,
            field: field_id,
            value,
            ..
        } if dest == Place::Local(*owner) && field == Some((*record, *field_id)) => value,
        _ => return Err(invalid()),
    };
    result.child(original, child, owner)?;
    // The result is already consumed if this destination storage cut fails.
    if !step.cut(original, stack, |cut| matches!(cut, Cut::Storage(_)))? {
        return Ok(());
    }
    if let Some((record, field)) = field {
        let event = step.direct_event(
            original,
            stack.len,
            Event::WriteField(dest, field),
            Some(owner.frame),
        )?;
        let before = value_of(event.before)?;
        let after = value_of(event.after)?;
        let unchanged = FieldId(1usize.checked_sub(field.0).ok_or_else(invalid)?);
        require(
            state_field(after, record, field)? == result.value
                && state_field(after, record, unchanged)?
                    == state_field(before, record, unchanged)?,
        )?;
    } else {
        let event = step.direct_event(
            original,
            stack.len,
            Event::PublishSlot(dest),
            Some(owner.frame),
        )?;
        require(
            event.before == Image::Uninitialized && event.after == Image::Available(result.value),
        )?;
    }
    Ok(())
}

fn select(
    original: &Original<'_, '_, '_>,
    step: &mut Step<'_>,
    stack: &mut Stack,
    prior: &[ObservedTask],
    task: &ObservedTask,
    trapped: bool,
) -> Result<(), ExecutionError> {
    stack.snapshot(task)?;
    match task.kind {
        Task::Drive => Ok(()),
        Task::Eval { depth, .. } => {
            leaf(original, step, stack, task, Expression::from(task)?, depth)
        }
        Task::Invoke {
            function,
            arguments,
            ..
        } => invoke(
            original,
            step,
            stack,
            enqueuer(original, prior, task)?,
            function,
            arguments,
        ),
        Task::Record { .. } => record(original, step, stack, enqueuer(original, prior, task)?),
        Task::Return => returned(original, step, stack, enqueuer(original, prior, task)?),
        Task::Commit { place, field, .. } => committed(
            original,
            step,
            stack,
            enqueuer(original, prior, task)?,
            place,
            field,
        ),
        Task::Select { .. } => {
            let owner = enqueuer(original, prior, task)?;
            let Terminator::Branch { condition, .. } =
                original.body(owner.function, owner.block)?.terminator()
            else {
                return Err(invalid());
            };
            let value = step.pop(original, stack, Some(task.frame))?;
            value.child(original, condition, owner)?;
            require(matches!(value.value, Value::Bool(_)))
        }
        Task::Binary { .. } | Task::ShortCircuit { .. } => binary(
            original,
            step,
            stack,
            enqueuer(original, prior, task)?,
            matches!(task.kind, Task::ShortCircuit { .. }),
            trapped,
        ),
    }
}

fn prefix<'a, T>(
    original: &Original<'_, '_, '_>,
    rows: &mut &'a [T],
    before: impl Fn(&T) -> bool,
) -> Result<&'a [T], ExecutionError> {
    let mut count = 0usize;
    for row in rows.iter() {
        original.work(1)?;
        if !before(row) {
            break;
        }
        count += 1;
    }
    let (head, tail) = (*rows).split_at(count);
    *rows = tail;
    Ok(head)
}

fn delivered(
    bound: &SyntheticBoundCapture<'_, '_, '_>,
    value: Value,
) -> Result<(), ExecutionError> {
    let ObservedPrimary::Returned(primary) = bound.observed_primary().map_err(|_| invalid())?
    else {
        return Err(invalid());
    };
    match (value, primary) {
        (Value::Bool(actual), RuntimeValue::Bool(expected)) => require(actual == *expected),
        (Value::Range(ty, bits), RuntimeValue::Range(expected)) => {
            require(ty == expected.ty && bits == expected.value)
        }
        (Value::State(id, ..), RuntimeValue::Record { record, fields }) => {
            require(id == *record && fields.len() == 2 && fields[0].0 != fields[1].0)?;
            for (field, expected) in fields {
                require(
                    state_field(value, id, *field)? == Value::Range(expected.ty, expected.value),
                )?;
            }
            Ok(())
        }
        _ => Err(invalid()),
    }
}

fn check_inner(
    original: &Original<'_, '_, '_>,
    bound: &SyntheticBoundCapture<'_, '_, '_>,
    evidence: PhysicalEvidence<'_>,
    terminal: &ObservedTerminal<'_, '_, '_, '_>,
    edit: Option<Edit>,
    mut results: Option<&mut Vec<CallResult>>,
) -> Result<(), ExecutionError> {
    let mut cuts = evidence.projection.cuts;
    let mut events = evidence.physical;
    let mut publications = evidence.projection.publications;
    let tasks = evidence.projection.tasks;
    let failed = terminal.failed_cut.as_ref().map(|cut| cut.record_index);
    let mut stack = Stack {
        operands: [None; 2],
        len: 0,
        frames: [None; 2],
        depth: 0,
        next_frame: 0,
    };

    let first_selection = tasks
        .first()
        .map_or(terminal.final_cut.record_index, |task| task.record_index);
    let startup = prefix(original, &mut cuts, |cut| {
        cut.record_index < first_selection
    })?;
    let (first, rest) = startup.split_first().ok_or_else(invalid)?;
    require(first.kind == Cut::Start && first.value_count == 0)?;
    let mut latest = first.record_index;
    let mut failure_seen = false;
    for cut in rest {
        original.work(1)?;
        require(
            cut.record_index > latest
                && cut.value_count == 0
                && !failure_seen
                && matches!(cut.kind, Cut::Fuel | Cut::Depth | Cut::Storage(_)),
        )?;
        latest = cut.record_index;
        failure_seen = Some(cut.record_index) == failed;
    }
    require(
        events
            .first()
            .map_or(true, |event| event.index >= first_selection),
    )?;
    if !tasks.is_empty() {
        require(!failure_seen)?;
        stack.enter(original.admitted.contract().entry(), None, None)?;
    }

    for (index, task) in tasks.iter().enumerate() {
        original.work(1)?;
        require(!failure_seen && task.record_index > latest)?;
        let inside = prefix(original, &mut cuts, |cut| {
            !matches!(cut.kind, Cut::Transition | Cut::Final)
        })?;
        let (transition, tail) = cuts.split_first().ok_or_else(invalid)?;
        require(transition.kind == Cut::Transition && transition.record_index > task.record_index)?;
        cuts = tail;
        let rows = prefix(original, &mut events, |event| {
            event.index < transition.record_index
        })?;
        let publications = prefix(original, &mut publications, |publication| {
            publication.pending_record < transition.record_index
        })?;
        let trapped = terminal.primary_tag == 3 && index + 1 == tasks.len();
        require(!trapped || matches!(task.kind, Task::Binary { .. }))?;
        let mut step = Step {
            cuts: inside,
            events: rows,
            publications,
            executing: Some(task.record_index),
            latest: task.record_index,
            failed,
            stopped: false,
            edit,
            results: results.as_deref_mut(),
        };
        select(
            original,
            &mut step,
            &mut stack,
            &tasks[..index],
            task,
            trapped,
        )?;
        step.finish(original, &stack)?;
        failure_seen = step.stopped;
        require(
            transition.record_index > step.latest
                && transition.value_count == stack.len
                && transition.frame_count == stack.depth
                && transition.terminal == (failure_seen || trapped),
        )?;
        latest = transition.record_index;
    }

    let [final_cut] = cuts else {
        return Err(invalid());
    };
    require(
        final_cut.kind == Cut::Final
            && final_cut.record_index == terminal.final_cut.record_index
            && failure_seen == failed.is_some()
            && final_cut.terminal == (terminal.primary_tag != 2)
            && latest < final_cut.record_index,
    )?;
    if terminal.primary_tag == 2 {
        require(stack.depth == 0 && stack.len == 1 && !tasks.is_empty())?;
        let mut delivery = Step {
            cuts: &[],
            events,
            publications,
            executing: None,
            latest,
            failed,
            stopped: false,
            edit,
            results,
        };
        let output = delivery.pop(original, &mut stack, None)?;
        require(
            matches!(output.producer, Producer::Delivery)
                && delivery.latest < final_cut.record_index,
        )?;
        delivery.finish(original, &stack)?;
        delivered(bound, output.value)?;
    } else {
        require(events.is_empty() && publications.is_empty())?;
    }
    require(
        final_cut.value_count == stack.len
            && (tasks.is_empty() || final_cut.frame_count == stack.depth),
    )
}

fn controls(
    original: &Original<'_, '_, '_>,
    bound: &SyntheticBoundCapture<'_, '_, '_>,
    evidence: PhysicalEvidence<'_>,
    terminal: &ObservedTerminal<'_, '_, '_, '_>,
) -> Result<(), ExecutionError> {
    let mut first_push = None;
    let mut build = None;
    let mut recent_one = None::<PhysicalEvent>;
    let mut crossed = None;
    for event in evidence.physical {
        original.work(1)?;
        match event.kind {
            Event::Push(_) if first_push.is_none() => first_push = Some(*event),
            kind @ Event::BuildField { ordinal: 1, .. } => build = Some((*event, kind)),
            Event::Pop(_) if event.before == Image::Available(Value::Raw(1)) => {
                if let Some(previous) = recent_one {
                    if event.executing != previous.executing && event.frame == previous.frame {
                        crossed = Some((*event, previous.executing));
                        break;
                    }
                }
                recent_one = Some(*event);
            }
            _ => (),
        }
    }
    if let Some(push) = first_push {
        let omit = Edit {
            index: push.index,
            replacement: None,
        };
        require(
            check_inner(original, bound, evidence, terminal, Some(omit), None) == Err(invalid()),
        )?;
        let relocate = Edit {
            index: push.index,
            replacement: Some(PhysicalEvent {
                index: push.index.checked_add(1).ok_or_else(invalid)?,
                ..push
            }),
        };
        require(
            check_inner(original, bound, evidence, terminal, Some(relocate), None)
                == Err(invalid()),
        )?;
    }
    if let Some((
        event,
        Event::BuildField {
            record,
            field,
            ty,
            value,
            ordinal,
            mask,
        },
    )) = build
    {
        let wrong_mask = Edit {
            index: event.index,
            replacement: Some(PhysicalEvent {
                kind: Event::BuildField {
                    record,
                    field,
                    ty,
                    value,
                    ordinal,
                    mask: mask ^ 3,
                },
                ..event
            }),
        };
        require(
            check_inner(original, bound, evidence, terminal, Some(wrong_mask), None)
                == Err(invalid()),
        )?;
    }
    // Compute repeats the same raw literal. A later consuming action
    // cannot borrow the producer/consumer association from the earlier one
    // while keeping value, frame, storage size, and event position equal.
    if original.admitted.contract().entry() == FunctionId(2) {
        let (event, earlier) = crossed.ok_or_else(invalid)?;
        let mutation = Edit {
            index: event.index,
            replacement: Some(PhysicalEvent {
                executing: earlier,
                ..event
            }),
        };
        require(
            check_inner(original, bound, evidence, terminal, Some(mutation), None)
                == Err(invalid()),
        )?;
    }
    Ok(())
}

pub(super) fn validate(
    original: &Original<'_, '_, '_>,
    bound: &SyntheticBoundCapture<'_, '_, '_>,
    evidence: PhysicalEvidence<'_>,
    terminal: &ObservedTerminal<'_, '_, '_, '_>,
    check_controls: bool,
    results: &mut Vec<CallResult>,
) -> Result<(), ExecutionError> {
    require(results.is_empty())?;
    check_inner(original, bound, evidence, terminal, None, Some(results))?;
    if check_controls {
        controls(original, bound, evidence, terminal)?;
    }
    Ok(())
}
