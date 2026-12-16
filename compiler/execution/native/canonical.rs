//! Bounded deterministic byte-writing primitives for a proposed N1 plan.
//! A byte digest is an association only; it never represents opaque approval.
//! Independent validation must precede any use as an emission authority.
use super::super::ExecutionError;

const MAX: usize = 65_536;
fn invalid() -> ExecutionError {
    ExecutionError::integrity("N1 canonical plan encoding")
}

type Sink<'a> = &'a mut dyn FnMut(&[u8]) -> Result<(), ExecutionError>;
type Work<'a> = &'a dyn Fn(usize) -> Result<(), ExecutionError>;

pub(super) struct Writer<'a> {
    bytes: Vec<u8>,
    sink: Option<Sink<'a>>,
    work: Option<Work<'a>>,
    length: usize,
}
impl<'a> Writer<'a> {
    pub(super) fn new() -> Self {
        Self {
            bytes: Vec::new(),
            sink: None,
            work: None,
            length: 0,
        }
    }

    /// Provide the same bounded encoding to a caller-owned sink without
    /// growing or retaining a second copy of the encoded bytes.
    pub(super) fn streaming(sink: Sink<'a>) -> Self {
        Self {
            bytes: Vec::new(),
            sink: Some(sink),
            work: None,
            length: 0,
        }
    }

    pub(super) fn streaming_metered(sink: Sink<'a>, work: Work<'a>) -> Self {
        Self {
            work: Some(work),
            ..Self::streaming(sink)
        }
    }

    pub(super) fn work(&self, units: usize) -> Result<(), ExecutionError> {
        match self.work {
            Some(pay) => pay(units),
            None => Ok(()),
        }
    }

    pub(super) fn offset(&self) -> Result<usize, ExecutionError> {
        self.work(1)?;
        Ok(self.length)
    }

    pub(super) fn bytes(&mut self, value: &[u8]) -> Result<(), ExecutionError> {
        self.work(1)?;
        let size = self.length.checked_add(value.len()).ok_or_else(invalid)?;
        if size > MAX {
            return Err(invalid());
        }
        if let Some(sink) = &mut self.sink {
            sink(value)?;
        } else {
            self.bytes
                .try_reserve_exact(value.len())
                .map_err(|_| invalid())?;
            self.bytes.extend_from_slice(value);
        }
        self.length = size;
        Ok(())
    }
    pub(super) fn byte(&mut self, value: u8) -> Result<(), ExecutionError> {
        self.bytes(&[value])
    }
    pub(super) fn u16(&mut self, value: u16) -> Result<(), ExecutionError> {
        self.bytes(&value.to_le_bytes())
    }
    pub(super) fn u32(&mut self, value: u32) -> Result<(), ExecutionError> {
        self.bytes(&value.to_le_bytes())
    }
    pub(super) fn u64(&mut self, value: u64) -> Result<(), ExecutionError> {
        self.bytes(&value.to_le_bytes())
    }
    /// Canonical unsigned LEB128; this preserves the exact value and does not
    /// coalesce any event, occurrence, lifecycle, or storage-cut identity.
    pub(super) fn var_u64(&mut self, mut value: u64) -> Result<(), ExecutionError> {
        loop {
            self.work(1)?;
            let mut byte = (value & 0x7f) as u8;
            value >>= 7;
            if value != 0 {
                byte |= 0x80;
            }
            self.byte(byte)?;
            if value == 0 {
                return Ok(());
            }
        }
    }
    pub(super) fn index(&mut self, value: usize) -> Result<(), ExecutionError> {
        self.work(1)?;
        self.u32(u32::try_from(value).map_err(|_| invalid())?)
    }
    /// The caller must only label the result as a validated-plan hash after a
    /// complete independently validated encoding has been established.
    pub(super) fn finish(self) -> Result<(Vec<u8>, [u8; 32]), ExecutionError> {
        if self.sink.is_some() {
            return Err(invalid());
        }
        let digest = super::sha256::digest(&self.bytes).ok_or_else(invalid)?;
        Ok((self.bytes, digest))
    }
}

/// Encode a proposed per-occurrence storage cut without merging operations or
/// allocations. This is a byte writer only, not evidence that the cut belongs
/// to the approved machine schedule.
pub(super) fn geometry_cut(
    writer: &mut Writer,
    cut: &super::plan::GeometryCut,
) -> Result<(), ExecutionError> {
    use super::plan::{GeometryVector, Publication};
    writer.work(1)?;
    if cut.components.len() > 2 {
        return Err(invalid());
    }
    writer.var_u64(u64::try_from(cut.operation).map_err(|_| invalid())?)?;
    writer.var_u64(u64::from(cut.occurrence))?;
    writer.var_u64(u64::from(cut.cut_ordinal))?;
    writer.byte(u8::try_from(cut.components.len()).map_err(|_| invalid())?)?;
    for part in &cut.components {
        writer.work(1)?;
        writer.byte(match part.vector {
            GeometryVector::Frames => 1,
            GeometryVector::Tasks => 2,
            GeometryVector::Values => 3,
            GeometryVector::FrameSlots => 4,
            GeometryVector::RecordFields => 5,
            GeometryVector::PublicFields => 6,
        })?;
        writer.var_u64(u64::from(part.instance))?;
        writer.var_u64(u64::from(part.before.length))?;
        writer.var_u64(u64::from(part.before.capacity))?;
        writer.var_u64(u64::from(part.after.length))?;
        writer.var_u64(u64::from(part.after.capacity))?;
        writer.var_u64(part.unit_bytes)?;
        writer.byte(u8::from(part.grows))?;
    }
    writer.var_u64(cut.current_bytes)?;
    writer.var_u64(cut.prospective_bytes)?;
    writer.var_u64(u64::from(cut.live_frames_before))?;
    writer.var_u64(u64::from(cut.live_tasks_before))?;
    writer.var_u64(u64::from(cut.live_values_before))?;
    writer.var_u64(cut.limit)?;
    writer.byte(u8::from(cut.succeeded))?;
    writer.byte(u8::from(cut.retained))?;
    writer.byte(match cut.publication {
        Publication::Frame => 1,
        Publication::Task => 2,
        Publication::Value => 3,
        Publication::FrameSlot => 4,
        Publication::RecordField => 5,
        Publication::PublicField => 6,
        Publication::LookupOnly => 7,
    })
}

/// Encode the plan's proposed FA3 relationship table in its deterministic
/// structural order. The table carries static operation identities; dynamic
/// work IDs are never inferred from its row index. Encoding cannot establish
/// independent correspondence or authorize native entry.
pub(super) fn relationships(
    writer: &mut Writer,
    plan: &super::plan::NativePlanV1<'_>,
) -> Result<(), ExecutionError> {
    if plan.relationships.len() > 128 {
        return Err(invalid());
    }
    for row in &plan.relationships {
        if !super::plan::relationship_matches(plan, *row) {
            return Err(invalid());
        }
    }
    write_relationships(writer, &plan.relationships)
}

/// Shared byte encoding. Callers validate correspondence before this walk.
pub(super) fn write_relationships(
    writer: &mut Writer,
    rows: &[super::plan::ReachRelationship],
) -> Result<(), ExecutionError> {
    writer.work(1)?;
    if rows.len() > 128 {
        return Err(invalid());
    }
    writer.index(rows.len())?;
    for row in rows {
        relationship(writer, *row)?;
    }
    Ok(())
}

fn relationship(
    writer: &mut Writer,
    row: super::plan::ReachRelationship,
) -> Result<(), ExecutionError> {
    writer.work(1)?;
    writer.u32(row.operation)?;
    writer.u32(row.parent_operation)?;
    writer.u16(row.operand_ordinal)?;
    writer.u16(row.parent_operand_arity)?;
    writer.u32(row.continuation_operation)?;
    writer.u32(row.producer_operation)?;
    match row.selected_target {
        Some(target) => {
            writer.byte(1)?;
            writer.index(target.0)
        }
        None => writer.byte(0),
    }
}

/// Encode the static identity, nominal type, color and all path-specific
/// exits for a slot site. The original-MIR validator must prove each field.
pub(super) fn slot_site(
    writer: &mut Writer,
    slot: &super::plan::SlotSite,
) -> Result<(), ExecutionError> {
    use super::plan::{
        ActivationSource, GenerationRule, LifetimeExitKind, LifetimePath, SlotRole, SlotValueKind,
    };
    writer.work(1)?;
    if slot.color >= 16 || slot.exits.len() > 64 {
        return Err(invalid());
    }
    writer.index(slot.operation)?;
    writer.byte(match slot.role {
        SlotRole::Parameter => 1,
        SlotRole::Local => 2,
        SlotRole::Expression => 3,
        SlotRole::RecordBuild => 4,
        SlotRole::CallArgument => 5,
        SlotRole::CallResult => 6,
        SlotRole::ReturnDelivery => 7,
        SlotRole::TrapOperand => 8,
        SlotRole::ControlValue => 9,
    })?;
    writer.u32(slot.subject)?;
    writer.index(slot.owner_function.0)?;
    writer.byte(match slot.value_kind {
        SlotValueKind::Bool => 1,
        SlotValueKind::Range => 2,
        SlotValueKind::State => 3,
        SlotValueKind::WideSigned => 4,
    })?;
    writer.u32(slot.nominal_type)?;
    writer.byte(match slot.activation {
        ActivationSource::Current => 1,
        ActivationSource::Parent => 2,
        ActivationSource::Child => 3,
    })?;
    writer.byte(match slot.generation {
        GenerationRule::FirstForSemanticIdentity => 1,
        GenerationRule::NextForSemanticIdentity => 2,
    })?;
    writer.u16(slot.color)?;
    writer.index(slot.exits.len())?;
    for exit in &slot.exits {
        writer.work(1)?;
        writer.byte(match exit.path {
            LifetimePath::Normal => 1,
            LifetimePath::RangeTrap => 2,
            LifetimePath::ConfiguredLimit => 3,
            LifetimePath::ForcedRhsControl => 4,
        })?;
        writer.index(exit.operation)?;
        writer.byte(match exit.kind {
            LifetimeExitKind::Vacant => 1,
            LifetimeExitKind::Transferred => 2,
            LifetimeExitKind::RetainedAtTerminal => 3,
        })?;
    }
    Ok(())
}

/// Encode an event operand as a bounded typed tree. A runtime emitter must
/// lower it to direct fixed code; these bytes never form a runtime dispatcher.
pub(super) fn event_operand(
    writer: &mut Writer,
    operand: &super::plan::EventOperand,
    depth: usize,
) -> Result<(), ExecutionError> {
    use super::plan::EventOperand::*;
    writer.work(1)?;
    if depth > 4 {
        return Err(invalid());
    }
    match operand {
        Constant(value) => {
            writer.byte(1)?;
            writer.u64(*value)
        }
        WorkId => writer.byte(2),
        ChildWorkId => writer.byte(3),
        ActivationId => writer.byte(4),
        ParentActivationId => writer.byte(5),
        CurrentFuel => writer.byte(6),
        CurrentStorage => writer.byte(7),
        AttemptedStorage => writer.byte(8),
        SelectedEdge => writer.byte(9),
        SelectedBlock => writer.byte(10),
        ExpressionDepth => writer.byte(11),
        CallDepth => writer.byte(12),
        LoopIteration => writer.byte(13),
        TrapLow => writer.byte(14),
        TrapHigh => writer.byte(15),
        ValueBits { slot, half } if *slot < 16 && *half < 2 => {
            writer.byte(16)?;
            writer.u16(*slot)?;
            writer.byte(*half)
        }
        SlotGeneration(slot) if *slot < 16 => {
            writer.byte(17)?;
            writer.u16(*slot)
        }
        Pack32(low, high) | Pack16(low, high) => {
            writer.byte(if matches!(operand, Pack32(_, _)) {
                18
            } else {
                19
            })?;
            event_operand(writer, low, depth + 1)?;
            event_operand(writer, high, depth + 1)
        }
        Pack32_16_16(low, middle, high) => {
            writer.byte(20)?;
            event_operand(writer, low, depth + 1)?;
            event_operand(writer, middle, depth + 1)?;
            event_operand(writer, high, depth + 1)
        }
        ParentWorkId => writer.byte(21),
        NextWorkId => writer.byte(22),
        ContinuationOperation => writer.byte(23),
        ProducerOperation => writer.byte(24),
        NextOperation => writer.byte(25),
        AttemptedFuel => writer.byte(26),
        PriorExpressionDepth => writer.byte(27),
        PriorCallDepth => writer.byte(28),
        NextSlotGeneration(slot) if *slot < 16 => {
            writer.byte(29)?;
            writer.u16(*slot)
        }
        StorageHighWater => writer.byte(30),
        ComputedLow => writer.byte(31),
        _ => Err(invalid()),
    }
}

fn optional_index(writer: &mut Writer, value: Option<usize>) -> Result<(), ExecutionError> {
    match value {
        Some(index) => {
            writer.byte(1)?;
            writer.index(index)
        }
        None => writer.byte(0),
    }
}
fn optional_slot(writer: &mut Writer, value: Option<u16>) -> Result<(), ExecutionError> {
    match value {
        Some(slot) if slot < 16 => {
            writer.byte(1)?;
            writer.u16(slot)
        }
        Some(_) => Err(invalid()),
        None => writer.byte(0),
    }
}
fn exit_target(writer: &mut Writer, target: super::plan::ExitTarget) -> Result<(), ExecutionError> {
    use super::plan::ExitTarget::*;
    match target {
        Continue(index) => {
            writer.byte(1)?;
            writer.index(index)
        }
        Return => writer.byte(2),
        TrapUnwind => writer.byte(3),
        LimitUnwind => writer.byte(4),
    }
}

/// Preserve the complete fixed event-template step, including condition,
/// operands, transfer and control targets. Independent validation of the
/// template's origin, order and semantic meaning remains mandatory.
pub(super) fn template_step(
    writer: &mut Writer,
    step: &super::plan::TemplateStep,
) -> Result<(), ExecutionError> {
    use super::plan::{
        CompletionDisposition, CompletionTarget, CutKind, EventCondition, EventKind, SlotAction,
        SuspensionReason, Transfer,
    };
    writer.work(1)?;
    writer.byte(match step.kind {
        EventKind::Cut => 1,
        EventKind::OpReached => 2,
        EventKind::OpSuspend => 3,
        EventKind::OpComplete => 4,
        EventKind::ActivationEnter => 5,
        EventKind::ActivationLeave => 6,
        EventKind::SlotWrite => 7,
        EventKind::SlotTransfer => 8,
        EventKind::Branch => 9,
        EventKind::ShortCircuit => 10,
        EventKind::ReturnDeliver => 11,
        EventKind::RangeTrap => 12,
        EventKind::LimitStop => 13,
        EventKind::Terminal => 14,
    })?;
    writer.byte(match step.condition {
        EventCondition::Always => 1,
        EventCondition::OnSuccess => 2,
        EventCondition::OnFailure => 3,
        EventCondition::OnTrap => 4,
        EventCondition::OnBranchTrue => 5,
        EventCondition::OnBranchFalse => 6,
        EventCondition::OnGrowth => 7,
        EventCondition::OnCopy => 8,
        EventCondition::OnMove => 9,
    })?;
    writer.byte(match step.cut {
        None => 0,
        Some(CutKind::Fuel) => 1,
        Some(CutKind::CallDepth) => 2,
        Some(CutKind::ExpressionDepth) => 3,
        Some(CutKind::LogicalStorage) => 4,
    })?;
    optional_index(writer, step.child)?;
    writer.byte(match step.suspension_reason {
        None => 0,
        Some(SuspensionReason::Child) => 1,
        Some(SuspensionReason::Call) => 2,
        Some(SuspensionReason::Control) => 3,
    })?;
    match step.completion {
        None => writer.byte(0)?,
        Some(completion) => {
            writer.byte(1)?;
            writer.byte(match completion.disposition {
                CompletionDisposition::Value => 1,
                CompletionDisposition::Control => 2,
                CompletionDisposition::NoValue => 3,
                CompletionDisposition::Terminal => 4,
            })?;
            optional_slot(writer, completion.result_slot)?;
            match completion.target {
                CompletionTarget::ResumeParent { parent_operation } => {
                    writer.byte(1)?;
                    writer.u32(parent_operation)?;
                }
                CompletionTarget::Fresh { relationship: row } => {
                    writer.byte(2)?;
                    relationship(writer, row)?;
                }
                CompletionTarget::NoSuccessor => writer.byte(3)?,
            }
        }
    }
    optional_slot(writer, step.source_slot)?;
    optional_slot(writer, step.destination_slot)?;
    writer.byte(match step.transfer {
        None => 0,
        Some(Transfer::Copy) => 1,
        Some(Transfer::Move) => 2,
    })?;
    writer.byte(match step.slot_action {
        None => 0,
        Some(SlotAction::Reserve) => 1,
        Some(SlotAction::Partial) => 2,
        Some(SlotAction::Available) => 3,
        Some(SlotAction::Vacate) => 4,
        Some(SlotAction::InPlaceMutation) => 5,
    })?;
    writer.u16(step.mask_before)?;
    writer.u16(step.mask_after)?;
    event_operand(writer, &step.activation, 0)?;
    event_operand(writer, &step.subject, 0)?;
    event_operand(writer, &step.payload0, 0)?;
    event_operand(writer, &step.payload1, 0)?;
    match step.growth_component {
        Some(value) => {
            writer.byte(1)?;
            writer.u16(value)?;
        }
        None => writer.byte(0)?,
    }
    exit_target(writer, step.success_target)?;
    exit_target(writer, step.failure_target)?;
    writer.u32(step.detail)
}

pub(super) fn limit_suffix(
    writer: &mut Writer,
    suffix: &super::plan::LimitSuffix,
) -> Result<(), ExecutionError> {
    use super::plan::CutKind;
    writer.work(1)?;
    if suffix.steps.is_empty() || suffix.steps.len() > 4 {
        return Err(invalid());
    }
    writer.index(suffix.operation)?;
    writer.index(suffix.cut_template_index)?;
    writer.byte(match suffix.cut {
        CutKind::Fuel => 1,
        CutKind::CallDepth => 2,
        CutKind::ExpressionDepth => 3,
        CutKind::LogicalStorage => 4,
    })?;
    match suffix.storage_ordinal {
        Some(index) => {
            writer.byte(1)?;
            writer.u16(index)?;
        }
        None => writer.byte(0)?,
    }
    writer.u32(suffix.primary)?;
    writer.index(suffix.steps.len())?;
    for step in &suffix.steps {
        template_step(writer, step)?;
    }
    Ok(())
}

/// Preserve the exact static source location with bounded canonical indices.
pub(super) fn span(writer: &mut Writer, span: crate::lexer::Span) -> Result<(), ExecutionError> {
    for value in [span.line, span.column, span.start, span.end] {
        writer.index(value)?;
    }
    Ok(())
}

/// Encode the original admitted expression shape, types, operands and source
/// spans. This has no authority to admit the expression or validate any plan.
pub(super) fn expression(
    writer: &mut Writer,
    expression: &crate::hir::TypedExpr,
    depth: usize,
) -> Result<(), ExecutionError> {
    use crate::{
        ast::BinaryOp,
        hir::{ExprKind, ExprType, Place},
    };
    writer.work(1)?;
    if depth == 0 || depth > 4 {
        return Err(invalid());
    }
    match expression.ty {
        ExprType::Bool => writer.byte(1)?,
        ExprType::IntegerLiteral => writer.byte(2)?,
        ExprType::Range(id) => {
            writer.byte(3)?;
            writer.index(id.0)?;
        }
        ExprType::Record(id) => {
            writer.byte(4)?;
            writer.index(id.0)?;
        }
        _ => return Err(invalid()),
    }
    span(writer, expression.span)?;
    match &expression.kind {
        ExprKind::BoolLiteral(value) => {
            writer.byte(1)?;
            writer.byte(u8::from(*value))
        }
        ExprKind::IntegerLiteral(value) => {
            writer.byte(2)?;
            writer.bytes(&value.to_le_bytes())
        }
        ExprKind::FormedRangeLiteral(value) => {
            writer.byte(3)?;
            writer.bytes(&value.to_le_bytes())
        }
        ExprKind::Parameter(id) => {
            writer.byte(4)?;
            writer.index(id.0)
        }
        ExprKind::Local(id) => {
            writer.byte(5)?;
            writer.index(id.0)
        }
        ExprKind::CopyFieldRead {
            owner,
            record,
            field,
        } => {
            writer.byte(6)?;
            match owner {
                Place::Parameter(id) => {
                    writer.byte(1)?;
                    writer.index(id.0)?;
                }
                Place::Local(id) => {
                    writer.byte(2)?;
                    writer.index(id.0)?;
                }
            }
            writer.index(record.0)?;
            writer.index(field.0)
        }
        ExprKind::RecordConstruct { record, fields } => {
            if fields.len() > 2 {
                return Err(invalid());
            }
            writer.byte(7)?;
            writer.index(record.0)?;
            writer.index(fields.len())?;
            for field in fields {
                writer.work(1)?;
                writer.index(field.field.0)?;
                span(writer, field.span)?;
                self::expression(writer, &field.value, depth + 1)?;
            }
            Ok(())
        }
        ExprKind::Call {
            function,
            arguments,
        } => {
            if arguments.len() > 1 {
                return Err(invalid());
            }
            writer.byte(8)?;
            writer.index(function.0)?;
            writer.index(arguments.len())?;
            for argument in arguments {
                self::expression(writer, argument, depth + 1)?;
            }
            Ok(())
        }
        ExprKind::Binary { op, left, right } => {
            writer.byte(9)?;
            writer.byte(match op {
                BinaryOp::Subtract => 1,
                BinaryOp::LessEqual => 2,
                BinaryOp::Equal => 3,
                BinaryOp::And => 4,
                _ => return Err(invalid()),
            })?;
            self::expression(writer, left, depth + 1)?;
            self::expression(writer, right, depth + 1)
        }
        _ => Err(invalid()),
    }
}

fn value_type(writer: &mut Writer, value: crate::hir::ValueType) -> Result<(), ExecutionError> {
    use crate::hir::ValueType;
    match value {
        ValueType::Bool => writer.byte(1),
        ValueType::Range(id) => {
            writer.byte(2)?;
            writer.index(id.0)
        }
        ValueType::Record(id) => {
            writer.byte(3)?;
            writer.index(id.0)
        }
        _ => Err(invalid()),
    }
}

/// Encode bounded source type, record, field, local and parameter tables.
/// Names are deliberately absent: stable canonical IDs, types and source
/// origins are the semantic identities. A separate validator must verify
/// correspondence and that no unencoded unsupported declarations are admitted.
pub(super) fn source_tables(
    writer: &mut Writer,
    program: &crate::hir::Program,
) -> Result<(), ExecutionError> {
    use crate::hir::{DeclarationOrigin, ParameterType};
    writer.work(1)?;
    if program.ranges.len() > 3
        || program.records.len() > 1
        || program.fields.len() > 2
        || program.locals.len() > 3
        || program.parameters.len() > 1
    {
        return Err(invalid());
    }
    writer.index(program.ranges.len())?;
    for range in &program.ranges {
        writer.work(1)?;
        writer.index(range.id.0)?;
        writer.bytes(&range.min.to_le_bytes())?;
        writer.bytes(&range.max.to_le_bytes())?;
        match range.origin {
            DeclarationOrigin::Source(location) => span(writer, location)?,
            _ => return Err(invalid()),
        }
    }
    writer.index(program.records.len())?;
    for record in &program.records {
        writer.work(1)?;
        if record.fields.len() > 2 {
            return Err(invalid());
        }
        writer.index(record.id.0)?;
        span(writer, record.span)?;
        writer.index(record.fields.len())?;
        for field in &record.fields {
            writer.index(field.0)?;
        }
    }
    writer.index(program.fields.len())?;
    for field in &program.fields {
        writer.work(1)?;
        writer.index(field.id.0)?;
        writer.index(field.record.0)?;
        value_type(writer, field.ty)?;
        span(writer, field.span)?;
    }
    writer.index(program.locals.len())?;
    for local in &program.locals {
        writer.work(1)?;
        writer.index(local.id.0)?;
        writer.index(local.function.0)?;
        writer.byte(u8::from(local.mutable))?;
        value_type(writer, local.ty)?;
        span(writer, local.span)?;
    }
    writer.index(program.parameters.len())?;
    for parameter in &program.parameters {
        writer.work(1)?;
        writer.index(parameter.id.0)?;
        writer.index(parameter.function.0)?;
        match parameter.ty {
            ParameterType::Value(ty) => value_type(writer, ty)?,
            _ => return Err(invalid()),
        }
        span(writer, parameter.span)?;
    }
    Ok(())
}

/// Encode a proposed function and its exact control-flow edges, including
/// written source origins and the admitted statement and terminator operands.
pub(super) fn function(
    writer: &mut Writer,
    function: &super::plan::PlanFunction,
) -> Result<(), ExecutionError> {
    use crate::mir::{OriginKind, Statement, Terminator};
    writer.work(1)?;
    if function.blocks.len() > 9 {
        return Err(invalid());
    }
    writer.index(function.id.0)?;
    writer.index(function.entry.0)?;
    writer.index(function.blocks.len())?;
    for block in &function.blocks {
        writer.work(1)?;
        writer.index(block.id.0)?;
        writer.byte(match block.origin.kind {
            OriginKind::Statement => 1,
            OriginKind::If => 2,
            OriginKind::While => 3,
            _ => return Err(invalid()),
        })?;
        span(writer, block.origin.span)?;
        if block.statements.len() > 5 {
            return Err(invalid());
        }
        writer.index(block.statements.len())?;
        for statement in &block.statements {
            writer.work(1)?;
            match statement {
                Statement::Let {
                    local,
                    initializer,
                    span: location,
                } => {
                    writer.byte(1)?;
                    writer.index(local.0)?;
                    span(writer, *location)?;
                    expression(writer, initializer, 1)?;
                }
                Statement::CopyFieldAssign {
                    owner,
                    record,
                    field,
                    owner_span,
                    field_span,
                    value,
                    span: location,
                } => {
                    writer.byte(2)?;
                    writer.index(owner.0)?;
                    writer.index(record.0)?;
                    writer.index(field.0)?;
                    span(writer, *owner_span)?;
                    span(writer, *field_span)?;
                    span(writer, *location)?;
                    expression(writer, value, 1)?;
                }
                _ => return Err(invalid()),
            }
        }
        writer.work(1)?;
        match &block.terminator {
            Terminator::Goto { target } => {
                writer.byte(1)?;
                writer.index(target.0)?;
            }
            Terminator::Branch {
                condition,
                then_target,
                else_target,
            } => {
                writer.byte(2)?;
                writer.index(then_target.0)?;
                writer.index(else_target.0)?;
                expression(writer, condition, 1)?;
            }
            Terminator::Return { value } => {
                writer.byte(3)?;
                expression(writer, value, 1)?;
            }
            _ => return Err(invalid()),
        }
    }
    Ok(())
}

/// Preserve bounded plan-local CFG identities and their original endpoints.
/// Deterministic proposed order is not a substitute for the independent
/// approved-MIR edge validator.
pub(super) fn edges(
    writer: &mut Writer,
    plan: &super::plan::NativePlanV1<'_>,
) -> Result<(), ExecutionError> {
    if plan.edges.len() > 18 || super::plan::edge_table(plan)? != plan.edges {
        return Err(invalid());
    }
    write_edges(writer, &plan.edges)
}

/// Shared byte encoding. Callers validate correspondence before this walk.
pub(super) fn write_edges(
    writer: &mut Writer,
    edges: &[super::plan::PlanEdge],
) -> Result<(), ExecutionError> {
    use super::plan::EdgeKind;
    writer.work(1)?;
    if edges.len() > 18 {
        return Err(invalid());
    }
    writer.index(edges.len())?;
    for edge in edges {
        writer.work(1)?;
        writer.u32(edge.id)?;
        writer.index(edge.function.0)?;
        writer.index(edge.source.0)?;
        writer.index(edge.target.0)?;
        writer.byte(match edge.kind {
            EdgeKind::Goto => 1,
            EdgeKind::BranchTrue => 2,
            EdgeKind::BranchFalse => 3,
        })?;
    }
    Ok(())
}

/// Encode one complete proposed operation identity and its attributes. The
/// original MIR structure and every fact must still be independently checked.
pub(super) fn operation(
    writer: &mut Writer,
    operation: &super::plan::PlanOperation,
) -> Result<(), ExecutionError> {
    // Missing facts are incomplete, not a valid empty template.
    operation_with_facts(
        writer,
        operation,
        operation.facts.as_ref().ok_or_else(invalid)?,
    )
}

pub(super) fn operation_with_facts(
    writer: &mut Writer,
    operation: &super::plan::PlanOperation,
    facts: &super::plan::OperationFacts,
) -> Result<(), ExecutionError> {
    operation_identity(writer, operation)?;
    operation_facts(writer, facts)
}

pub(super) fn operation_identity(
    writer: &mut Writer,
    operation: &super::plan::PlanOperation,
) -> Result<(), ExecutionError> {
    use super::plan::PlanRole;
    use crate::mir::OriginKind;
    writer.work(1)?;
    writer.index(operation.function.0)?;
    writer.index(operation.block.0)?;
    if operation.statement == usize::MAX {
        writer.byte(0)?;
    } else {
        writer.byte(1)?;
        writer.index(operation.statement)?;
    }
    writer.byte(match operation.role {
        PlanRole::Entry => 1,
        PlanRole::Statement => 2,
        PlanRole::Terminator => 3,
        PlanRole::Expression => 4,
    })?;
    optional_index(writer, operation.contract_site)?;
    span(writer, operation.origin)?;
    writer.byte(match operation.origin_kind {
        OriginKind::FunctionBoundary => 1,
        OriginKind::Statement => 2,
        OriginKind::If => 3,
        OriginKind::While => 4,
        _ => return Err(invalid()),
    })?;
    match &operation.expression {
        Some(value) => {
            writer.byte(1)?;
            expression(writer, value, 1)?;
        }
        None => writer.byte(0)?,
    }
    if operation.children.len() > 64 {
        return Err(invalid());
    }
    writer.index(operation.children.len())?;
    for &child in &operation.children {
        writer.index(child)?;
    }
    Ok(())
}

/// Canonical encoding of an operation's proposed attributes. This routine
/// preserves every supplied fact, but is not a validator of provenance or
/// completeness and cannot make the resulting plan eligible for emission.
pub(super) fn operation_facts(
    writer: &mut Writer,
    facts: &super::plan::OperationFacts,
) -> Result<(), ExecutionError> {
    use super::plan::Responsibility;
    writer.work(1)?;
    if facts.slots.len() > 16_384 || facts.template.len() > 16_384 {
        return Err(invalid());
    }
    writer.byte(facts.fuel_charge)?;
    writer.byte(facts.structural_depth)?;
    optional_index(writer, facts.continuation)?;
    writer.index(facts.slots.len())?;
    for slot in &facts.slots {
        slot_site(writer, slot)?;
    }
    writer.index(facts.template.len())?;
    for step in &facts.template {
        template_step(writer, step)?;
    }
    match facts.responsibility {
        Responsibility::Generated => writer.byte(1),
        Responsibility::Primitive(name) => {
            // Names describe the selected primitive and are never runtime
            // operation selectors. Validation must still enforce the closed
            // primitive set and the generated-responsibility policy.
            if name.is_empty() || name.len() > 64 {
                return Err(invalid());
            }
            for byte in name.bytes() {
                writer.work(1)?;
                if !byte.is_ascii() {
                    return Err(invalid());
                }
            }
            writer.byte(2)?;
            writer.index(name.len())?;
            writer.bytes(name.as_bytes())
        }
    }
}

/// Exact bounds remain proposals until independently derived from the
/// original approved program and its complete occurrence schedule.
pub(super) fn static_maxima(
    writer: &mut Writer,
    maxima: super::plan::StaticMaxima,
) -> Result<(), ExecutionError> {
    for value in [
        maxima.frames,
        maxima.tasks,
        maxima.values,
        maxima.slots,
        maxima.events,
        maxima.call_depth,
        maxima.expression_depth,
        maxima.loop_iterations,
    ] {
        writer.u32(value)?;
    }
    Ok(())
}

/// These are byte associations, not a replacement for checking the original
/// approval capability and schedule against the retained executable.
pub(super) fn association(
    writer: &mut Writer,
    association: &super::plan::PlanAssociation,
) -> Result<(), ExecutionError> {
    use super::plan::{Backend, NativeMode, Target};
    writer.bytes(&association.fixture_sha256)?;
    writer.bytes(&association.contract_sha256)?;
    writer.byte(match association.target {
        Target::X86_64LinuxSysV => 1,
    })?;
    writer.byte(match association.backend {
        Backend::DirectLlvm => 1,
        Backend::RestrictedC => 2,
    })?;
    writer.byte(match association.mode {
        NativeMode::Unoptimized => 1,
    })?;
    for value in association.schedule {
        writer.u64(value)?;
    }
    Ok(())
}

/// Produce a deterministic, root-specific identification record for the
/// retained original approval and its approved MIR. Its digest is only a
/// transport association: the original opaque approval capability, pointer
/// identity and independently validated plan remain mandatory.
pub(super) fn approved_contract_record(
    plan: &super::plan::NativePlanV1<'_>,
) -> Result<(Vec<u8>, [u8; 32]), ExecutionError> {
    super::validate::structural(plan)?;
    let contract = super::admit::admit(plan.fixture, plan.root)?;
    contract.validate()?;
    let fixture =
        super::sha256::digest(super::fixture::Fixture::frozen_bytes()).ok_or_else(invalid)?;
    let mut writer = Writer::new();
    write_approved_contract_record(&mut writer, plan, &contract, &fixture)?;
    writer.finish()
}

/// Encode the same source record from a caller-retained, checked approval.
pub(super) fn write_approved_contract_record(
    writer: &mut Writer,
    plan: &super::plan::NativePlanV1<'_>,
    contract: &super::super::contract::Contract<'_>,
    fixture: &[u8; 32],
) -> Result<(), ExecutionError> {
    use super::super::contract::{Role, Schema};
    writer.work(1)?;
    if contract.schema() != Schema::V1
        || !std::ptr::eq(contract.executable, plan.executable)
        || contract.entry() != plan.root
        || contract.functions().len() != plan.functions.len()
        || contract.sites().len() > 64
    {
        return Err(invalid());
    }
    writer.bytes(b"BWN1CONTRACT")?;
    writer.u32(1)?;
    writer.bytes(fixture)?;
    let compiler = env!("CARGO_PKG_VERSION").as_bytes();
    writer.index(compiler.len())?;
    writer.bytes(compiler)?;
    writer.index(contract.entry().0)?;
    let schedule = contract.schedule();
    const QUANTITIES: usize = 48;
    writer.index(QUANTITIES)?;
    let mut count = 0;
    for quantity in schedule.quantities() {
        writer.work(1)?;
        if count == QUANTITIES {
            return Err(invalid());
        }
        writer.u64(u64::try_from(quantity).map_err(|_| invalid())?)?;
        count += 1;
    }
    if count != QUANTITIES {
        return Err(invalid());
    }
    source_tables(writer, &plan.executable.program)?;
    writer.index(plan.functions.len())?;
    for (planned, &approved_id) in plan.functions.iter().zip(contract.functions()) {
        writer.work(1)?;
        if planned.id != approved_id {
            return Err(invalid());
        }
        function(writer, planned)?;
    }
    writer.index(contract.sites().len())?;
    for site in contract.sites() {
        writer.work(1)?;
        writer.index(site.function.0)?;
        writer.index(site.block.0)?;
        writer.index(site.statement)?;
        writer.index(site.ordinal)?;
        writer.byte(match site.role {
            Role::Statement => 1,
            Role::Terminator => 2,
            Role::Expression => 3,
        })?;
        span(writer, site.origin)?;
    }
    Ok(())
}

/// Encode every currently represented portion of a complete proposed plan.
/// An absent fact, association, or maxima is an error, never an empty default.
/// The retained original approval capability and the independently validated
/// occurrence/event/geometry/liveness proofs remain separate requirements:
/// this function must not construct a `ValidatedPlan` or authorize emission.
pub(super) fn proposal(
    plan: &super::plan::NativePlanV1<'_>,
) -> Result<(Vec<u8>, [u8; 32]), ExecutionError> {
    if plan.functions.is_empty()
        || plan.functions.len() > 3
        || plan.operations.is_empty()
        || plan.operations.len() > 64
        || plan.geometry.is_empty()
        || plan.geometry.len() > 16_384
        || plan.relationships.is_empty()
        || plan.limit_suffixes.is_empty()
        || plan.limit_suffixes.len() > 16_384
    {
        return Err(invalid());
    }
    let mut writer = Writer::new();
    writer.bytes(b"BWN1PLAN")?;
    writer.u32(1)?;
    writer.index(plan.root.0)?;
    association(&mut writer, plan.association.as_ref().ok_or_else(invalid)?)?;
    source_tables(&mut writer, &plan.executable.program)?;
    writer.index(plan.functions.len())?;
    for item in &plan.functions {
        function(&mut writer, item)?;
    }
    edges(&mut writer, plan)?;
    writer.index(plan.operations.len())?;
    for item in &plan.operations {
        operation(&mut writer, item)?;
    }
    relationships(&mut writer, plan)?;
    // Bind FA4's static successful-depth-update sites to their operation and
    // template positions. Actual success and dynamic attempted values remain
    // local execution/replay facts; this table may not manufacture an event.
    // Preserve serializer/validator separation: encode exactly the supplied
    // depth-cut rows, including malformed proposals, without granting them
    // authority. Independent validation must require the complete valid set.
    let mut depth_sites = Vec::new();
    depth_sites.try_reserve_exact(64).map_err(|_| invalid())?;
    for (operation, op) in plan.operations.iter().enumerate() {
        let facts = op.facts.as_ref().ok_or_else(invalid)?;
        for (template_index, step) in facts.template.iter().enumerate() {
            let (kind, header_offset) = match step.cut {
                Some(super::plan::CutKind::CallDepth) => (1_u8, 84_u32),
                Some(super::plan::CutKind::ExpressionDepth) => (2_u8, 92_u32),
                _ => continue,
            };
            if depth_sites.len() >= 64 {
                return Err(invalid());
            }
            depth_sites.push((operation, template_index, kind, header_offset));
        }
    }
    writer.index(depth_sites.len())?;
    for (operation, template_index, kind, header_offset) in depth_sites {
        writer.index(operation)?;
        writer.index(template_index)?;
        writer.byte(kind)?;
        writer.u32(header_offset)?;
    }
    writer.index(plan.geometry.len())?;
    for cut in &plan.geometry {
        geometry_cut(&mut writer, cut)?;
    }
    writer.index(plan.limit_suffixes.len())?;
    for suffix in &plan.limit_suffixes {
        limit_suffix(&mut writer, suffix)?;
    }
    static_maxima(&mut writer, plan.maxima.ok_or_else(invalid)?)?;
    writer.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn approved_contract_record_binds_selected_root_and_backend_without_authorizing() {
        use super::super::{
            admit,
            fixture::Fixture,
            plan::{self, Backend},
        };
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let wide = fixture.executable().entry("wide_trap").unwrap();
        let short = fixture.executable().entry("short").unwrap();
        let wide_contract = admit::admit(&fixture, wide).unwrap();
        let short_contract = admit::admit(&fixture, short).unwrap();
        let mut wide_plan = plan::lower(&fixture, &wide_contract).unwrap();
        let short_plan = plan::lower(&fixture, &short_contract).unwrap();
        let (bytes, digest) = approved_contract_record(&wide_plan).unwrap();
        assert_eq!(super::super::sha256::digest(&bytes), Some(digest));
        assert_ne!(digest, approved_contract_record(&short_plan).unwrap().1);
        let llvm = plan::proposed_association(&wide_plan, Backend::DirectLlvm).unwrap();
        let c = plan::proposed_association(&wide_plan, Backend::RestrictedC).unwrap();
        assert_eq!(llvm.contract_sha256, c.contract_sha256);
        assert_eq!(llvm.fixture_sha256, c.fixture_sha256);
        wide_plan.association = Some(llvm);
        assert!(plan::check_selected_association(&wide_plan, Backend::DirectLlvm).is_ok());
        assert!(plan::check_selected_association(&wide_plan, Backend::RestrictedC).is_err());
        wide_plan.association.as_mut().unwrap().schedule[0] ^= 1;
        assert!(plan::check_selected_association(&wide_plan, Backend::DirectLlvm).is_err());
    }
    #[test]
    fn writer_rejects_exceeding_the_fixed_byte_ceiling() {
        let mut writer = Writer::new();
        writer.bytes(&[0; MAX]).unwrap();
        assert!(writer.byte(0).is_err());
        assert_eq!(writer.finish().unwrap().0.len(), MAX);
    }

    #[test]
    fn operand_encoding_preserves_kind_width_and_rejects_bad_slots() {
        use super::super::plan::EventOperand;
        let mut first = Writer::new();
        event_operand(
            &mut first,
            &EventOperand::Pack32(
                Box::new(EventOperand::Constant(1)),
                Box::new(EventOperand::WorkId),
            ),
            0,
        )
        .unwrap();
        let first = first.finish().unwrap();
        let mut second = Writer::new();
        event_operand(
            &mut second,
            &EventOperand::Pack16(
                Box::new(EventOperand::Constant(1)),
                Box::new(EventOperand::WorkId),
            ),
            0,
        )
        .unwrap();
        let second = second.finish().unwrap();
        assert_ne!(first.0, second.0);
        assert_ne!(first.1, second.1);
        let mut invalid_writer = Writer::new();
        assert!(event_operand(
            &mut invalid_writer,
            &EventOperand::ValueBits { slot: 16, half: 0 },
            0
        )
        .is_err());
        assert!(event_operand(
            &mut invalid_writer,
            &EventOperand::ValueBits { slot: 0, half: 2 },
            0
        )
        .is_err());
    }
}
