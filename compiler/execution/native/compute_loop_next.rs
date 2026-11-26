//! Pre-emission source proof for the recurring next Let, step Call and its
//! first operand. The two Let templates have distinct occurrence predicates.

use super::super::{
    compute_loop_colors::LoopSource,
    validate::{self, SourceWork},
};
use super::{
    contained_relationship, finish_template, operand_relationship, pack32, relationship_matches,
    template_base, ActivationSource, Completion, CompletionDisposition, CompletionTarget, CutKind,
    EventCondition, EventKind, EventOperand as Operand, ExitTarget, Fa8OccurrenceCase,
    GenerationRule, GeometryVector, LifetimeExit, LifetimeExitKind, LifetimePath, LimitSuffix,
    NativePlanV1, OperationFacts, PlanRole, Publication, ReachRelationship, Responsibility,
    SlotAction, SlotRole, SlotSite, SlotValueKind, SuspensionReason, TemplateAssembly,
    TemplateStep, Transfer, NO_OPERAND, NO_OPERATION,
};
use crate::{
    execution::{
        contract::{Contract, Role},
        ExecutionError,
    },
    hir::{ExprKind, ExprType, FieldId, FunctionId, LocalId, Place, RangeTypeId, RecordId},
    mir::{OriginKind, Statement, Terminator},
};

use CutKind::{ExpressionDepth, Fuel, LogicalStorage};
use EventCondition::{Always, OnCopy, OnFailure, OnSuccess};
use EventKind::{
    ActivationLeave, Cut, LimitStop, OpComplete, OpReached, OpSuspend, SlotTransfer, SlotWrite,
    Terminal,
};

pub(in crate::execution::native) struct NextOperations {
    pub(in crate::execution::native) binding: BindingTemplates,
    pub(in crate::execution::native) common: [(usize, OperationFacts); 2],
    pub(in crate::execution::native) common_limits: Vec<LimitSuffix>,
}

#[derive(Clone)]
pub(in crate::execution::native) struct BindingTemplates {
    first: OperationFacts,
    reused: OperationFacts,
    first_limits: Vec<LimitSuffix>,
    reused_limits: Vec<LimitSuffix>,
}

impl BindingTemplates {
    fn select(&self, case: Fa8OccurrenceCase) -> (&OperationFacts, &[LimitSuffix]) {
        match case {
            Fa8OccurrenceCase::First => (&self.first, &self.first_limits),
            Fa8OccurrenceCase::Reused => (&self.reused, &self.reused_limits),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PriorLocal {
    Absent,
    Available(u32),
    Vacant(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FailedPrefix {
    cut_index: usize,
    prior_local: PriorLocal,
    new_local: Option<u32>,
    call_result: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BindingVisit {
    occurrence: u32,
    case: Fa8OccurrenceCase,
    prior_local: Option<u32>,
    new_local: u32,
    call_result: u32,
    child_activation: u32,
    failures: [FailedPrefix; 3],
}

/// An installed source-plan fragment. These are semantic generation names
/// and conditional failed prefixes, without a carrier or runtime work ID.
#[derive(Clone)]
pub(super) struct QualifiedNextLet {
    operation: usize,
    parent_activation: u32,
    local: u32,
    hold: super::super::validate::HoldStaticAssociation,
    templates: BindingTemplates,
    visits: Vec<BindingVisit>,
}

impl QualifiedNextLet {
    pub(super) fn operation(&self) -> usize {
        self.operation
    }

    fn visit(&self, occurrence: u32) -> Option<&BindingVisit> {
        self.visits
            .get(usize::try_from(occurrence).ok()?.checked_sub(1)?)
            .filter(|visit| visit.occurrence == occurrence)
    }

    pub(super) fn facts_at(&self, occurrence: u32) -> Option<&OperationFacts> {
        Some(self.templates.select(self.visit(occurrence)?.case).0)
    }

    pub(super) fn schedule_variant(
        &self,
        occurrence: u32,
    ) -> Option<(Fa8OccurrenceCase, &OperationFacts, &[LimitSuffix])> {
        let case = self.visit(occurrence)?.case;
        let (facts, suffixes) = self.templates.select(case);
        Some((case, facts, suffixes))
    }

    pub(super) fn corrupt_schedule(
        &mut self,
        fault: super::compute_schedule::QualificationFault,
    ) -> Result<(), ExecutionError> {
        use super::compute_schedule::QualificationFault::*;
        let reuse = self.visits.get_mut(1).ok_or_else(rejected)?;
        match fault {
            OmitVariant => reuse.occurrence = 0,
            DuplicateVariant => reuse.case = Fa8OccurrenceCase::First,
            ReuseCutIndex => {
                self.templates
                    .reused_limits
                    .get_mut(2)
                    .ok_or_else(rejected)?
                    .cut_template_index = 4;
            }
            OccurrenceLink => reuse.child_activation = self.parent_activation,
            DualOwnership => return Err(rejected()),
        }
        Ok(())
    }

    pub(super) fn suffix_at(&self, occurrence: u32, index: usize) -> Option<&LimitSuffix> {
        let visit = self.visit(occurrence)?;
        self.suffix_from_visit(visit, index, || Ok(()))
            .ok()
            .flatten()
    }

    fn suffix_from_visit(
        &self,
        visit: &BindingVisit,
        index: usize,
        mut compare: impl FnMut() -> Result<(), ExecutionError>,
    ) -> Result<Option<&LimitSuffix>, ExecutionError> {
        for (descriptor, prefix) in visit.failures.iter().enumerate() {
            compare()?;
            if prefix.cut_index == index {
                compare()?;
                return Ok(self
                    .templates
                    .select(visit.case)
                    .1
                    .get(descriptor)
                    .filter(|suffix| suffix.cut_template_index == index));
            }
        }
        Ok(None)
    }

    pub(super) fn summary(&self) -> (usize, usize, [usize; 2], usize) {
        let templates = &self.templates;
        (
            self.operation,
            self.visits.len(),
            [
                templates.first.template.len(),
                templates.reused.template.len(),
            ],
            templates.first_limits.len() + templates.reused_limits.len(),
        )
    }
}

pub(super) struct Source {
    binding: usize,
    call: usize,
    argument: usize,
    callee: usize,
    root_return: usize,
    binding_reach: ReachRelationship,
    call_reach: ReachRelationship,
    arg_reach: ReachRelationship,
    successor: ReachRelationship,
}

#[derive(Clone, Copy)]
pub(super) struct Colors {
    state: u16,
    local: u16,
    result: u16,
    argument: u16,
}

const NEXT_SUBJECT: u32 = 1;
const WORD: u32 = 0;

fn rejected() -> ExecutionError {
    ExecutionError::integrity("N1 compute recurrent next Let, step Call and field argument")
}

fn source(plan: &NativePlanV1<'_>, retained: &Contract<'_>) -> Result<Source, ExecutionError> {
    use super::super::{compute_plan, validate};
    validate::structural_approval(plan, retained, FunctionId(2))?;
    validate::relationships(plan)?;
    validate::edges(plan)?;
    let shape = compute_plan::structure(plan).map_err(|_| rejected())?;
    let original = retained.executable.function(plan.root)?;
    let Terminator::Goto { target: header } = original.block(original.entry()).terminator() else {
        return Err(rejected());
    };
    let header_block = original.block(*header);
    let Terminator::Branch {
        then_target: body, ..
    } = header_block.terminator()
    else {
        return Err(rejected());
    };
    let body_block = original.block(*body);
    let [Statement::Let {
        local: LocalId(1),
        initializer,
        ..
    }] = body_block.statements()
    else {
        return Err(rejected());
    };
    let ExprKind::Call {
        function: FunctionId(1),
        arguments,
    } = &initializer.kind
    else {
        return Err(rejected());
    };
    let [argument] = arguments.as_slice() else {
        return Err(rejected());
    };
    if initializer.ty != ExprType::Range(RangeTypeId(0))
        || argument.ty != initializer.ty
        || !matches!(
            argument.kind,
            ExprKind::CopyFieldRead {
                owner: Place::Local(LocalId(0)),
                record: RecordId(0),
                field: FieldId(0),
            }
        )
        || !matches!(body_block.terminator(), Terminator::Branch { .. })
    {
        return Err(rejected());
    }

    let binding = shape.next_let;
    let call = shape.step_call;
    let callee = shape.step_entry;
    let [arg] = plan.operations[call].children.as_slice() else {
        return Err(rejected());
    };
    let arg = *arg;
    let header_index = shape.branches[0];
    let following_index = shape.branches[1];
    if plan.operations[binding].block != *body
        || plan.operations[binding].statement != 0
        || plan.operations[call].expression.as_ref() != Some(initializer)
        || plan.operations[arg].expression.as_ref() != Some(argument)
        || !plan.operations[arg].children.is_empty()
        || plan.operations[header_index].block != *header
        || plan.operations[following_index].block != *body
        || plan.operations[following_index].statement != 1
        || plan.operations[following_index].role != PlanRole::Terminator
    {
        return Err(rejected());
    }
    let binding_reach =
        contained_relationship(plan, shape.root_entry, header_index, binding, Some(*body))?;
    let call_reach = operand_relationship(plan, binding, 0)?;
    let arg_reach = operand_relationship(plan, call, 0)?;
    let successor = contained_relationship(plan, shape.root_entry, binding, following_index, None)?;
    let callee_reach = contained_relationship(plan, call, call, callee, None)?;
    if usize::try_from(call_reach.operation).ok() != Some(call)
        || usize::try_from(arg_reach.operation).ok() != Some(arg)
        || [call_reach, arg_reach]
            .iter()
            .any(|row| row.operand_ordinal != 0 || row.parent_operand_arity != 1)
        || ![
            binding_reach,
            call_reach,
            arg_reach,
            successor,
            callee_reach,
        ]
        .into_iter()
        .all(|row| relationship_matches(plan, row))
    {
        return Err(rejected());
    }
    Ok(Source {
        binding,
        call,
        argument: arg,
        callee,
        root_return: shape.root_return,
        binding_reach,
        call_reach,
        arg_reach,
        successor,
    })
}

// Independently rebind the three caller sites against the retained original
// MIR, admitted Contract and metered source/relationship proof. The callee
// slots and their transfer rows belong to the already installed Step family.
pub(super) fn source_accounted(
    plan: &NativePlanV1<'_>,
    original: &Contract<'_>,
    source: &LoopSource,
    work: SourceWork<'_>,
) -> Result<Source, ExecutionError> {
    const ROOT: FunctionId = FunctionId(2);
    const STEP: FunctionId = FunctionId(1);
    let shape = &source.shape;
    work(1)?;
    if plan.root != ROOT
        || original.entry() != ROOT
        || !std::ptr::eq(plan.executable, original.executable)
    {
        return Err(rejected());
    }
    let root = validate::source_function(plan, ROOT, work)?;
    let entry = validate::source_block(root, root.entry(), work)?;
    let Terminator::Goto { target: header } = entry.terminator() else {
        return Err(rejected());
    };
    let header_block = validate::source_block(root, *header, work)?;
    let Terminator::Branch {
        then_target: body, ..
    } = header_block.terminator()
    else {
        return Err(rejected());
    };
    let body_block = validate::source_block(root, *body, work)?;
    let [Statement::Let {
        local: LocalId(1),
        span,
        initializer,
    }] = body_block.statements()
    else {
        return Err(rejected());
    };
    let ExprKind::Call {
        function: STEP,
        arguments,
    } = &initializer.kind
    else {
        return Err(rejected());
    };
    let [argument] = arguments.as_slice() else {
        return Err(rejected());
    };
    work(1)?;
    if (*header, *body) != (source.header, source.body)
        || initializer.ty != ExprType::Range(RangeTypeId(0))
        || argument.ty != initializer.ty
        || !matches!(
            argument.kind,
            ExprKind::CopyFieldRead {
                owner: Place::Local(LocalId(0)),
                record: RecordId(0),
                field: FieldId(0),
            }
        )
        || !matches!(body_block.terminator(), Terminator::Branch { .. })
    {
        return Err(rejected());
    }
    let locals = original.executable.program.locals();
    work(2)?;
    let state = locals.first().ok_or_else(rejected)?;
    let next = locals.get(1).ok_or_else(rejected)?;
    if (
        state.function,
        state.id,
        state.ty,
        next.function,
        next.id,
        next.ty,
    ) != (
        ROOT,
        LocalId(0),
        crate::hir::ValueType::Record(RecordId(0)),
        ROOT,
        LocalId(1),
        crate::hir::ValueType::Range(RangeTypeId(0)),
    ) {
        return Err(rejected());
    }
    let binding = shape.next_let;
    let call = shape.step_call;
    let callee = shape.step_entry;
    let arg = *match plan
        .operations
        .get(call)
        .ok_or_else(rejected)?
        .children
        .as_slice()
    {
        [arg] => arg,
        _ => return Err(rejected()),
    };
    work(6)?;
    if (
        shape.initial_let,
        binding,
        call,
        arg,
        callee,
        shape.root_return,
    ) != (1, 8, 9, 10, 35, 15)
        || [binding, call, arg, callee].map(|id| source.occurrences[id]) != [64; 4]
    {
        return Err(rejected());
    }
    let header_index = shape.branches[0];
    let following_index = shape.branches[1];
    let mut child_relationships = [None; 2];
    for (index, operation, origin, expression, child) in [
        (0, binding, *span, None, Some(call)),
        (1, call, initializer.span, Some(initializer), Some(arg)),
        (2, arg, argument.span, Some(argument), None),
    ] {
        let (role, candidate_role) = if expression.is_some() {
            (Role::Expression, PlanRole::Expression)
        } else {
            (Role::Statement, PlanRole::Statement)
        };
        let mut ordinal = None;
        for site in original.sites() {
            work(1)?;
            if (
                site.function,
                site.block,
                site.statement,
                site.role,
                site.origin,
            ) == (ROOT, *body, 0, role, origin)
                && ordinal.replace(site.ordinal).is_some()
            {
                return Err(rejected());
            }
        }
        work(1)?;
        let operation_row = plan.operations.get(operation).ok_or_else(rejected)?;
        if (
            operation_row.function,
            operation_row.block,
            operation_row.statement,
            operation_row.role,
            operation_row.origin,
            operation_row.contract_site,
        ) != (
            ROOT,
            *body,
            0,
            candidate_role,
            origin,
            Some(ordinal.ok_or_else(rejected)?),
        ) || match child {
            Some(id) => operation_row.children.as_slice() != [id],
            None => !operation_row.children.is_empty(),
        } || match (operation_row.expression.as_ref(), expression) {
            (Some(candidate), Some(expected)) => {
                !validate::expression_matches(candidate, expected, work)?
            }
            (None, None) => false,
            _ => true,
        } {
            return Err(rejected());
        }
        if let Some(child) = child {
            work(1)?;
            child_relationships[index] = Some(ReachRelationship {
                operation: child as u32,
                parent_operation: operation as u32,
                operand_ordinal: 0,
                parent_operand_arity: 1,
                continuation_operation: operation as u32,
                producer_operation: operation as u32,
                selected_target: None,
            });
        }
    }
    let header_origin = original
        .executable
        .origin_with_work(ROOT, *header, || work(1))?;
    work(3)?;
    let [Some(call_reach), Some(arg_reach)] = child_relationships else {
        return Err(rejected());
    };
    let header_op = plan.operations.get(header_index).ok_or_else(rejected)?;
    let following_op = plan.operations.get(following_index).ok_or_else(rejected)?;
    if (
        header_op.function,
        header_op.block,
        header_op.statement,
        header_op.role,
    ) != (
        ROOT,
        *header,
        header_block.statements().len(),
        PlanRole::Terminator,
    ) || (
        following_op.function,
        following_op.block,
        following_op.statement,
        following_op.role,
    ) != (
        ROOT,
        *body,
        body_block.statements().len(),
        PlanRole::Terminator,
    ) || header_origin.kind != OriginKind::While
    {
        return Err(rejected());
    }
    let hold = validate::hold_static_association_from_source(plan, call, work)?;
    if hold != source.step
        || (
            hold.caller,
            hold.callee,
            hold.call,
            hold.entry,
            hold.continuation,
            hold.arguments,
        ) != (ROOT, STEP, call as u32, callee as u32, call as u32, 1)
    {
        return Err(rejected());
    }
    let contained = |operation: usize, parent: usize, producer: usize, target| ReachRelationship {
        operation: operation as u32,
        parent_operation: parent as u32,
        operand_ordinal: NO_OPERAND,
        parent_operand_arity: 0,
        continuation_operation: parent as u32,
        producer_operation: producer as u32,
        selected_target: target,
    };
    let binding_reach = contained(binding, shape.root_entry, header_index, Some(*body));
    let successor = contained(following_index, shape.root_entry, binding, None);
    let callee_reach = contained(callee, call, call, None);
    let expected = [
        binding_reach,
        call_reach,
        arg_reach,
        successor,
        callee_reach,
    ];
    let mut seen = [0_u8; 5];
    for relationship in &plan.relationships {
        work(expected.len())?;
        for (count, original) in seen.iter_mut().zip(expected) {
            if *relationship == original {
                *count = count.checked_add(1).ok_or_else(rejected)?;
            } else if relationship.operation == original.operation {
                return Err(rejected());
            }
        }
    }
    if seen != [1; 5] {
        return Err(rejected());
    }
    Ok(Source {
        binding,
        call,
        argument: arg,
        callee,
        root_return: shape.root_return,
        binding_reach,
        call_reach,
        arg_reach,
        successor,
    })
}

pub(super) fn colors_accounted(
    s: &Source,
    source: &LoopSource,
    work: SourceWork<'_>,
) -> Result<Colors, ExecutionError> {
    const CAPACITY: usize = super::super::carrier::SLOT_CAPACITY;
    work(4)?;
    let [Some(state), Some(local), Some(result), Some(argument)] =
        [source.shape.initial_let, s.binding, s.call, s.argument].map(|id| source.colors[id])
    else {
        return Err(rejected());
    };
    work(7)?;
    if [state, local, result, argument]
        .into_iter()
        .any(|color| usize::from(color) >= CAPACITY)
        || state != 0
        || [local, result, argument].contains(&state)
        || result == argument
        || result == local
    {
        return Err(rejected());
    }
    Ok(Colors {
        state,
        local,
        result,
        argument,
    })
}

pub(super) fn propose_accounted(
    plan: &NativePlanV1<'_>,
    original: &Contract<'_>,
    source: &LoopSource,
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<NextOperations, ExecutionError> {
    let TemplateAssembly::Accounted { attempt, cleanup } = &*assembly else {
        return Err(rejected());
    };
    attempt.require_executable(original.executable)?;
    cleanup.require_attempt(attempt)?;
    assembly.work(1)?;
    if plan.root != attempt.root() || !std::ptr::eq(plan.fixture, attempt.fixture()) {
        return Err(rejected());
    }
    let work = &|units| assembly.work(units);
    let s = source_accounted(plan, original, source, work)?;
    let colors = colors_accounted(&s, source, work)?;
    build(&s, colors, assembly)
}

#[cfg(test)]
fn pack3(first: Operand, second: u16, third: u16) -> Operand {
    Operand::Pack32_16_16(
        Box::new(first),
        Box::new(Operand::Constant(u64::from(second))),
        Box::new(Operand::Constant(u64::from(third))),
    )
}

fn constant(value: usize) -> Operand {
    Operand::Constant(value as u64)
}

fn cut_data(kind: CutKind) -> (u64, u32, Operand, Operand) {
    match kind {
        Fuel => (1, 4, Operand::CurrentFuel, Operand::AttemptedFuel),
        ExpressionDepth => (
            3,
            6,
            Operand::PriorExpressionDepth,
            Operand::ExpressionDepth,
        ),
        LogicalStorage => (4, 7, Operand::CurrentStorage, Operand::AttemptedStorage),
        CutKind::CallDepth => (2, 5, Operand::PriorCallDepth, Operand::CallDepth),
    }
}

fn cut(kind: CutKind, condition: EventCondition) -> TemplateStep {
    let (tag, _, before, after) = cut_data(kind);
    let mut row = template_base(Cut, condition, Operand::Constant(tag), before, after);
    row.cut = Some(kind);
    row
}

fn reached(
    incoming: ReachRelationship,
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<TemplateStep, ExecutionError> {
    Ok(template_base(
        OpReached,
        Always,
        Operand::WorkId,
        assembly.triple(
            Operand::ParentWorkId,
            Operand::Constant(u64::from(incoming.operand_ordinal)),
            Operand::Constant(u64::from(incoming.parent_operand_arity)),
        )?,
        assembly.pair(Operand::ContinuationOperation, Operand::ProducerOperation)?,
    ))
}

fn suspend(
    owner: usize,
    child: usize,
    reason: SuspensionReason,
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<TemplateStep, ExecutionError> {
    let tag = match reason {
        SuspensionReason::Child => 1,
        SuspensionReason::Call => 2,
        SuspensionReason::Control => 3,
    };
    let mut row = template_base(
        OpSuspend,
        OnSuccess,
        Operand::WorkId,
        assembly.pair(Operand::ChildWorkId, constant(child))?,
        assembly.pair(constant(owner), constant(tag))?,
    );
    row.child = Some(child);
    row.suspension_reason = Some(reason);
    Ok(row)
}

fn write(
    slot: u16,
    tag: u64,
    condition: EventCondition,
    action: SlotAction,
    payload0: Operand,
    payload1: Operand,
) -> TemplateStep {
    let mut row = template_base(
        SlotWrite,
        condition,
        Operand::Constant(u64::from(slot) | (tag << 16)),
        payload0,
        payload1,
    );
    row.slot_action = Some(action);
    match action {
        SlotAction::Vacate => row.source_slot = Some(slot),
        _ => row.destination_slot = Some(slot),
    }
    row
}

fn reserve(
    slot: u16,
    role: u16,
    subject: u32,
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<TemplateStep, ExecutionError> {
    Ok(write(
        slot,
        1,
        OnSuccess,
        SlotAction::Reserve,
        assembly.triple(
            Operand::NextSlotGeneration(slot),
            Operand::Constant(u64::from(role)),
            Operand::Constant(1),
        )?,
        assembly.pair(
            Operand::Constant(u64::from(subject)),
            Operand::Constant(u64::from(WORD)),
        )?,
    ))
}

fn vacate(slot: u16, condition: EventCondition) -> TemplateStep {
    write(
        slot,
        4,
        condition,
        SlotAction::Vacate,
        Operand::Constant(0),
        Operand::Constant(0),
    )
}

fn copy_result(
    source: u16,
    destination: u16,
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<TemplateStep, ExecutionError> {
    let mut row = template_base(
        SlotTransfer,
        OnCopy,
        Operand::Constant(u64::from(source) | (u64::from(destination) << 16)),
        assembly.pair(
            Operand::SlotGeneration(source),
            Operand::SlotGeneration(destination),
        )?,
        assembly.pair(Operand::ActivationId, Operand::Constant(1))?,
    );
    row.source_slot = Some(source);
    row.destination_slot = Some(destination);
    row.transfer = Some(Transfer::Copy);
    Ok(row)
}

fn complete(
    result: Option<u16>,
    target: CompletionTarget,
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<TemplateStep, ExecutionError> {
    let (disposition, tag, color) = match result {
        Some(color) => (CompletionDisposition::Value, 1, u64::from(color)),
        None => (CompletionDisposition::NoValue, 3, u64::from(NO_OPERATION)),
    };
    let (work, operation) = match target {
        CompletionTarget::ResumeParent { parent_operation } => {
            (Operand::ParentWorkId, parent_operation)
        }
        CompletionTarget::Fresh { relationship } => (Operand::NextWorkId, relationship.operation),
        CompletionTarget::NoSuccessor => (Operand::Constant(u64::from(NO_OPERATION)), NO_OPERATION),
    };
    let mut row = template_base(
        OpComplete,
        OnSuccess,
        Operand::WorkId,
        assembly.pair(Operand::Constant(tag), Operand::Constant(color))?,
        assembly.pair(work, Operand::Constant(u64::from(operation)))?,
    );
    row.completion = Some(Completion {
        disposition,
        result_slot: result,
        target,
    });
    Ok(row)
}

fn exit(path: LifetimePath, operation: usize, kind: LifetimeExitKind) -> LifetimeExit {
    LifetimeExit {
        path,
        operation,
        kind,
    }
}

fn site(
    operation: usize,
    role: SlotRole,
    subject: u32,
    color: u16,
    generation: GenerationRule,
    exits: Vec<LifetimeExit>,
) -> SlotSite {
    SlotSite {
        operation,
        role,
        subject,
        owner_function: FunctionId(2),
        value_kind: SlotValueKind::Range,
        nominal_type: WORD,
        activation: ActivationSource::Current,
        generation,
        color,
        exits,
    }
}

fn facts(
    depth: u8,
    continuation: usize,
    site: SlotSite,
    mut template: Vec<TemplateStep>,
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<OperationFacts, ExecutionError> {
    assembly.work(template.len())?;
    finish_template(&mut template);
    let mut slots = assembly.rows(1)?;
    assembly.work(1)?;
    slots.push(site);
    Ok(OperationFacts {
        fuel_charge: 1,
        structural_depth: depth,
        continuation: Some(continuation),
        slots,
        template,
        responsibility: Responsibility::Generated,
    })
}

fn binding(
    s: &Source,
    colors: Colors,
    reused: bool,
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<OperationFacts, ExecutionError> {
    let row_count = 9 + usize::from(reused);
    let mut rows = assembly.rows(row_count)?;
    assembly.work(row_count)?;
    rows.push(cut(Fuel, Always));
    rows.push(reached(s.binding_reach, assembly)?);
    rows.push(cut(LogicalStorage, Always));
    if reused {
        rows.push(vacate(colors.local, OnSuccess));
    }
    rows.push(suspend(
        s.binding,
        s.call,
        SuspensionReason::Child,
        assembly,
    )?);
    rows.push(cut(LogicalStorage, OnSuccess));
    rows.push(reserve(colors.local, 2, NEXT_SUBJECT, assembly)?);
    rows.push(copy_result(colors.result, colors.local, assembly)?);
    rows.push(vacate(colors.result, OnCopy));
    rows.push(complete(
        None,
        CompletionTarget::Fresh {
            relationship: s.successor,
        },
        assembly,
    )?);
    // The old value crosses the next header and its true-edge selected Let.
    // It retires either at the next successful lookup or at root Return.
    let retired_on_failure = (4..=8).chain(11..=29);
    let mut exits = assembly.rows(26)?;
    assembly.work(2)?;
    exits.push(exit(
        LifetimePath::Normal,
        s.binding,
        LifetimeExitKind::Vacant,
    ));
    exits.push(exit(
        LifetimePath::Normal,
        s.root_return,
        LifetimeExitKind::Vacant,
    ));
    for operation in retired_on_failure {
        assembly.work(1)?;
        exits.push(exit(
            LifetimePath::ConfiguredLimit,
            operation,
            LifetimeExitKind::RetainedAtTerminal,
        ));
    }
    let generation = if reused {
        GenerationRule::NextForSemanticIdentity
    } else {
        GenerationRule::FirstForSemanticIdentity
    };
    facts(
        0,
        s.binding_reach.parent_operation as usize,
        site(
            s.binding,
            SlotRole::Local,
            NEXT_SUBJECT,
            colors.local,
            generation,
            exits,
        ),
        rows,
        assembly,
    )
}

fn initializer(
    s: &Source,
    colors: Colors,
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<OperationFacts, ExecutionError> {
    let mut rows = assembly.rows(6)?;
    assembly.work(6)?;
    rows.push(cut(Fuel, Always));
    rows.push(reached(s.call_reach, assembly)?);
    rows.push(cut(ExpressionDepth, Always));
    rows.push(suspend(
        s.call,
        s.argument,
        SuspensionReason::Child,
        assembly,
    )?);
    rows.push(suspend(s.call, s.callee, SuspensionReason::Call, assembly)?);
    rows.push(complete(
        Some(colors.result),
        CompletionTarget::ResumeParent {
            parent_operation: s.binding as u32,
        },
        assembly,
    )?);
    let mut exits = assembly.rows(2)?;
    assembly.work(2)?;
    exits.push(exit(
        LifetimePath::Normal,
        s.binding,
        LifetimeExitKind::Vacant,
    ));
    exits.push(exit(
        LifetimePath::ConfiguredLimit,
        s.binding,
        LifetimeExitKind::RetainedAtTerminal,
    ));
    facts(
        1,
        s.binding,
        site(
            s.call,
            SlotRole::CallResult,
            s.call as u32,
            colors.result,
            GenerationRule::NextForSemanticIdentity,
            exits,
        ),
        rows,
        assembly,
    )
}

fn argument(
    s: &Source,
    colors: Colors,
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<OperationFacts, ExecutionError> {
    let mut rows = assembly.rows(7)?;
    assembly.work(7)?;
    rows.push(cut(Fuel, Always));
    rows.push(reached(s.arg_reach, assembly)?);
    rows.push(cut(ExpressionDepth, Always));
    rows.push(cut(LogicalStorage, Always));
    rows.push(reserve(colors.argument, 5, s.argument as u32, assembly)?);
    // CopyFieldRead materializes a new scalar. The owner generation is a
    // record and cannot be the source of a scalar SLOT_TRANSFER.
    rows.push(write(
        colors.argument,
        3,
        OnSuccess,
        SlotAction::Available,
        Operand::ValueBits {
            slot: colors.state,
            half: 0,
        },
        Operand::Constant(0),
    ));
    rows.push(complete(
        Some(colors.argument),
        CompletionTarget::ResumeParent {
            parent_operation: s.call as u32,
        },
        assembly,
    )?);
    let mut exits = assembly.rows(2)?;
    assembly.work(2)?;
    exits.push(exit(
        LifetimePath::Normal,
        s.callee,
        LifetimeExitKind::Vacant,
    ));
    exits.push(exit(
        LifetimePath::ConfiguredLimit,
        s.callee,
        LifetimeExitKind::RetainedAtTerminal,
    ));
    facts(
        2,
        s.call,
        site(
            s.argument,
            SlotRole::CallArgument,
            s.argument as u32,
            colors.argument,
            GenerationRule::NextForSemanticIdentity,
            exits,
        ),
        rows,
        assembly,
    )
}

fn append_suffixes(
    suffixes: &mut Vec<LimitSuffix>,
    operation: usize,
    incoming: ReachRelationship,
    rows: &[TemplateStep],
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<(), ExecutionError> {
    let mut storage_ordinal = 0;
    for (index, row) in rows.iter().enumerate() {
        assembly.work(1)?;
        let Some(kind) = row.cut else {
            continue;
        };
        if suffixes.len() == suffixes.capacity() {
            return Err(rejected());
        }
        let mut steps = assembly.rows(3)?;
        assembly.work(3)?;
        let (tag, primary, before, after) = cut_data(kind);
        let ordinal = if kind == LogicalStorage {
            let ordinal = storage_ordinal;
            storage_ordinal += 1;
            Some(ordinal)
        } else {
            None
        };
        let mut stop = template_base(LimitStop, OnFailure, Operand::Constant(tag), before, after);
        stop.cut = Some(kind);
        stop.success_target = ExitTarget::Continue(1);
        stop.failure_target = ExitTarget::LimitUnwind;
        steps.push(stop);
        let mut leave = template_base(
            ActivationLeave,
            OnFailure,
            Operand::ActivationId,
            assembly.pair(
                constant(operation),
                Operand::Constant(u64::from(incoming.parent_operation)),
            )?,
            assembly.pair(
                Operand::Constant(u64::from(NO_OPERATION)),
                Operand::Constant(3),
            )?,
        );
        leave.activation = Operand::Constant(0);
        leave.success_target = ExitTarget::Continue(2);
        leave.failure_target = ExitTarget::LimitUnwind;
        steps.push(leave);
        let mut terminal = template_base(
            Terminal,
            OnFailure,
            Operand::Constant(u64::from(primary)),
            Operand::CurrentFuel,
            Operand::StorageHighWater,
        );
        terminal.success_target = ExitTarget::LimitUnwind;
        terminal.failure_target = ExitTarget::LimitUnwind;
        steps.push(terminal);
        suffixes.push(LimitSuffix {
            operation,
            cut: kind,
            cut_template_index: index,
            storage_ordinal: ordinal,
            primary,
            steps,
        });
    }
    Ok(())
}

fn build(
    s: &Source,
    colors: Colors,
    assembly: &mut TemplateAssembly<'_, '_, '_>,
) -> Result<NextOperations, ExecutionError> {
    let first = binding(s, colors, false, assembly)?;
    let reused = binding(s, colors, true, assembly)?;
    let call = initializer(s, colors, assembly)?;
    let arg = argument(s, colors, assembly)?;
    let mut first_limits = assembly.rows(3)?;
    let mut reused_limits = assembly.rows(3)?;
    let mut common_limits = assembly.rows(5)?;
    append_suffixes(
        &mut first_limits,
        s.binding,
        s.binding_reach,
        &first.template,
        assembly,
    )?;
    append_suffixes(
        &mut reused_limits,
        s.binding,
        s.binding_reach,
        &reused.template,
        assembly,
    )?;
    append_suffixes(
        &mut common_limits,
        s.call,
        s.call_reach,
        &call.template,
        assembly,
    )?;
    append_suffixes(
        &mut common_limits,
        s.argument,
        s.arg_reach,
        &arg.template,
        assembly,
    )?;
    if (first_limits.len(), reused_limits.len(), common_limits.len()) != (3, 3, 5) {
        return Err(rejected());
    }
    Ok(NextOperations {
        binding: BindingTemplates {
            first,
            reused,
            first_limits,
            reused_limits,
        },
        common: [(s.call, call), (s.argument, arg)],
        common_limits,
    })
}

fn lane32(lane: &Operand, first: Operand, second: Operand) -> bool {
    matches!(lane, Operand::Pack32(a, b) if **a == first && **b == second)
}

fn lane3(lane: &Operand, first: Operand, second: u16, third: u16) -> bool {
    matches!(lane, Operand::Pack32_16_16(a, b, c)
        if **a == first
            && **b == Operand::Constant(u64::from(second))
            && **c == Operand::Constant(u64::from(third)))
}

fn require(condition: bool) -> Result<(), ExecutionError> {
    condition.then_some(()).ok_or_else(rejected)
}

fn registration(row: &TemplateStep, color: u16, tag: u16, subject: u32) -> bool {
    row.destination_slot == Some(color)
        && row.slot_action == Some(SlotAction::Reserve)
        && row.subject == Operand::Constant(u64::from(color) | (1 << 16))
        && lane3(&row.payload0, Operand::NextSlotGeneration(color), tag, 1)
        && lane32(
            &row.payload1,
            Operand::Constant(u64::from(subject)),
            Operand::Constant(0),
        )
}

fn vacancy(row: &TemplateStep, color: u16) -> bool {
    row.source_slot == Some(color)
        && row.slot_action == Some(SlotAction::Vacate)
        && row.subject == Operand::Constant(u64::from(color) | (4 << 16))
        && row.payload0 == Operand::Constant(0)
        && row.payload1 == Operand::Constant(0)
}

fn suspension(row: &TemplateStep, owner: usize, child: usize, reason: SuspensionReason) -> bool {
    let tag = if reason == SuspensionReason::Call {
        2
    } else {
        1
    };
    row.child == Some(child)
        && row.suspension_reason == Some(reason)
        && row.subject == Operand::WorkId
        && lane32(&row.payload0, Operand::ChildWorkId, constant(child))
        && lane32(&row.payload1, constant(owner), constant(tag))
}

type Row = (EventKind, EventCondition, Option<CutKind>);
type CallerWork<'a> = super::super::validate::SourceWork<'a>;

fn checked_relationship(
    plan: &NativePlanV1<'_>,
    expected: ReachRelationship,
    work: CallerWork<'_>,
) -> Result<(), ExecutionError> {
    let mut found = false;
    for row in &plan.relationships {
        work(1)?;
        if *row == expected {
            require(!found)?;
            found = true;
        }
    }
    require(found)
}

fn check_template(
    plan: &NativePlanV1<'_>,
    facts: &OperationFacts,
    source: ReachRelationship,
    depth: u8,
    expected: &[Row],
    target: CompletionTarget,
    result: Option<u16>,
    work: CallerWork<'_>,
) -> Result<(), ExecutionError> {
    work(1)?;
    let rows = &facts.template;
    require(
        rows.len() == expected.len()
            && facts.fuel_charge == 1
            && facts.structural_depth == depth
            && facts.continuation == Some(source.parent_operation as usize)
            && facts.responsibility == Responsibility::Generated,
    )?;
    for (index, (row, &(kind, condition, cut))) in rows.iter().zip(expected).enumerate() {
        work(1)?;
        let success = if index + 1 == rows.len() {
            ExitTarget::Return
        } else {
            ExitTarget::Continue(index + 1)
        };
        let failure = match (kind, cut) {
            (Cut, Some(Fuel)) => ExitTarget::Continue(1),
            (Cut | OpReached, _) => ExitTarget::LimitUnwind,
            _ => success,
        };
        require(
            (row.kind, row.condition, row.cut) == (kind, condition, cut)
                && row.activation == Operand::ActivationId
                && row.success_target == success
                && row.failure_target == failure
                && row.growth_component.is_none()
                && row.mask_before == 0
                && row.mask_after == 0
                && row.detail == 0
                && (row.child.is_some(), row.suspension_reason.is_some())
                    == (kind == OpSuspend, kind == OpSuspend)
                && row.completion.is_some() == (kind == OpComplete)
                && row.transfer.is_some() == (kind == SlotTransfer)
                && row.slot_action.is_some() == (kind == SlotWrite),
        )?;
        if let Some(cut) = cut {
            let (tag, _, before, after) = cut_data(cut);
            require(
                row.subject == Operand::Constant(tag)
                    && row.payload0 == before
                    && row.payload1 == after,
            )?;
        }
        match row.slot_action {
            Some(SlotAction::Reserve | SlotAction::Available) => {
                require(row.source_slot.is_none() && row.destination_slot.is_some())?
            }
            Some(SlotAction::Vacate) => {
                require(row.source_slot.is_some() && row.destination_slot.is_none())?
            }
            None if kind == SlotTransfer => {
                require(row.source_slot.is_some() && row.destination_slot.is_some())?
            }
            None => require(row.source_slot.is_none() && row.destination_slot.is_none())?,
            _ => return Err(rejected()),
        }
    }

    // The reached row owns one triple and one pair of leaf operands.
    work(1 + 4 + 3)?;
    let reach = rows.get(1).ok_or_else(rejected)?;
    require(
        reach.subject == Operand::WorkId
            && lane3(
                &reach.payload0,
                Operand::ParentWorkId,
                source.operand_ordinal,
                source.parent_operand_arity,
            )
            && lane32(
                &reach.payload1,
                Operand::ContinuationOperation,
                Operand::ProducerOperation,
            ),
    )?;
    // The source identity and relationships were derived before checking
    // installed rows. Require exact membership and completion linkage here
    // without an unmetered walk over a detached relationship proposal.
    checked_relationship(plan, source, work)?;
    work(1)?;
    require(source.parent_operation != NO_OPERATION && result.map_or(true, |color| color < 16))?;
    let row = rows.last().ok_or_else(rejected)?;
    let completion = row.completion.ok_or_else(rejected)?;
    let (disposition, tag, color) = match result {
        Some(color) => (CompletionDisposition::Value, 1, u64::from(color)),
        None => (CompletionDisposition::NoValue, 3, u64::from(NO_OPERATION)),
    };
    let (next_work, operation) = match target {
        CompletionTarget::Fresh { relationship } => {
            work(1)?;
            require(
                relationship.parent_operation == source.parent_operation
                    && relationship.producer_operation == source.operation
                    && relationship.operand_ordinal == super::NO_OPERAND
                    && relationship.parent_operand_arity == 0,
            )?;
            checked_relationship(plan, relationship, work)?;
            (Operand::NextWorkId, relationship.operation)
        }
        CompletionTarget::ResumeParent { parent_operation } => {
            work(1)?;
            require(parent_operation == source.parent_operation)?;
            (Operand::ParentWorkId, parent_operation)
        }
        CompletionTarget::NoSuccessor => return Err(rejected()),
    };
    work(2 + 3 + 3)?;
    require(
        completion
            == Completion {
                disposition,
                result_slot: result,
                target,
            }
            && row.subject == Operand::WorkId
            && lane32(&row.payload0, constant(tag), Operand::Constant(color))
            && lane32(
                &row.payload1,
                next_work,
                Operand::Constant(u64::from(operation)),
            ),
    )
}

fn check_suffixes(
    rows: &[LimitSuffix],
    expected: &[(usize, usize, usize, CutKind, Option<u16>)],
) -> Result<(), ExecutionError> {
    check_suffixes_paid(rows, expected, &|_| Ok(()))
}

fn check_suffixes_paid(
    rows: &[LimitSuffix],
    expected: &[(usize, usize, usize, CutKind, Option<u16>)],
    work: CallerWork<'_>,
) -> Result<(), ExecutionError> {
    work(1)?;
    require(rows.len() == expected.len())?;
    let mut rows = rows.iter();
    check_suffix_rows(&mut || Ok(rows.next()), expected, work)
}

fn check_suffix_rows<'a>(
    next: &mut impl FnMut() -> Result<Option<&'a LimitSuffix>, ExecutionError>,
    expected: &[(usize, usize, usize, CutKind, Option<u16>)],
    work: CallerWork<'_>,
) -> Result<(), ExecutionError> {
    for &(operation, parent, index, kind, ordinal) in expected {
        work(1)?;
        let suffix = next()?.ok_or_else(rejected)?;
        let (tag, primary, before, after) = cut_data(kind);
        require(
            (
                suffix.operation,
                suffix.cut_template_index,
                suffix.cut,
                suffix.storage_ordinal,
                suffix.primary,
            ) == (operation, index, kind, ordinal, primary),
        )?;
        let [stop, leave, terminal] = suffix.steps.as_slice() else {
            return Err(rejected());
        };
        work(3 + 3 + 3)?;
        require(
            stop.kind == LimitStop
                && stop.cut == Some(kind)
                && stop.activation == Operand::ActivationId
                && stop.subject == Operand::Constant(tag)
                && stop.payload0 == before
                && stop.payload1 == after
                && leave.kind == ActivationLeave
                && leave.cut.is_none()
                && leave.activation == Operand::Constant(0)
                && leave.subject == Operand::ActivationId
                && lane32(&leave.payload0, constant(operation), constant(parent))
                && lane32(
                    &leave.payload1,
                    Operand::Constant(u64::from(NO_OPERATION)),
                    Operand::Constant(3),
                )
                && terminal.kind == Terminal
                && terminal.cut.is_none()
                && terminal.activation == Operand::ActivationId
                && terminal.subject == Operand::Constant(u64::from(primary))
                && terminal.payload0 == Operand::CurrentFuel
                && terminal.payload1 == Operand::StorageHighWater,
        )?;
        for (row, successor) in suffix.steps.iter().zip([
            ExitTarget::Continue(1),
            ExitTarget::Continue(2),
            ExitTarget::LimitUnwind,
        ]) {
            work(1)?;
            require(
                row.condition == OnFailure
                    && row.failure_target == ExitTarget::LimitUnwind
                    && row.success_target == successor
                    && row.child.is_none()
                    && row.suspension_reason.is_none()
                    && row.completion.is_none()
                    && row.source_slot.is_none()
                    && row.destination_slot.is_none()
                    && row.transfer.is_none()
                    && row.slot_action.is_none()
                    && row.mask_before == 0
                    && row.mask_after == 0
                    && row.growth_component.is_none()
                    && row.detail == 0,
            )?;
        }
    }
    work(1)?;
    require(next()?.is_none())
}

fn validate(
    plan: &NativePlanV1<'_>,
    s: &Source,
    colors: Colors,
    proposal: &NextOperations,
) -> Result<(), ExecutionError> {
    let mut suffixes = proposal.common_limits.iter();
    validate_rows(
        plan,
        s,
        colors,
        &proposal.binding,
        proposal.common.each_ref().map(|(id, facts)| (*id, facts)),
        &mut || Ok(suffixes.next()),
        &|_| Ok(()),
    )
}

fn validate_rows<'a>(
    plan: &NativePlanV1<'_>,
    s: &Source,
    colors: Colors,
    binding: &BindingTemplates,
    common: [(usize, &OperationFacts); 2],
    common_suffix: &mut impl FnMut() -> Result<Option<&'a LimitSuffix>, ExecutionError>,
    work: CallerWork<'_>,
) -> Result<(), ExecutionError> {
    const FIRST: [Row; 9] = [
        (Cut, Always, Some(Fuel)),
        (OpReached, Always, None),
        (Cut, Always, Some(LogicalStorage)),
        (OpSuspend, OnSuccess, None),
        (Cut, OnSuccess, Some(LogicalStorage)),
        (SlotWrite, OnSuccess, None),
        (SlotTransfer, OnCopy, None),
        (SlotWrite, OnCopy, None),
        (OpComplete, OnSuccess, None),
    ];
    const REUSED: [Row; 10] = [
        (Cut, Always, Some(Fuel)),
        (OpReached, Always, None),
        (Cut, Always, Some(LogicalStorage)),
        (SlotWrite, OnSuccess, None),
        (OpSuspend, OnSuccess, None),
        (Cut, OnSuccess, Some(LogicalStorage)),
        (SlotWrite, OnSuccess, None),
        (SlotTransfer, OnCopy, None),
        (SlotWrite, OnCopy, None),
        (OpComplete, OnSuccess, None),
    ];
    work(1)?;
    let binding_parent = s.binding_reach.parent_operation as usize;
    let target = CompletionTarget::Fresh {
        relationship: s.successor,
    };
    for (facts, reused) in [(&binding.first, false), (&binding.reused, true)] {
        work(1)?;
        let expected: &[Row] = if reused { &REUSED } else { &FIRST };
        check_template(
            plan,
            facts,
            s.binding_reach,
            0,
            expected,
            target,
            None,
            work,
        )?;
        let child = if reused {
            work(1)?;
            require(vacancy(&facts.template[3], colors.local))?;
            4
        } else {
            3
        };
        let copy = &facts.template[child + 3];
        // The suspension owns two pairs, the reserve a triple and pair,
        // and the transfer two more pairs. Charge their packed operands
        // and the four slot/suspension rows before comparing them.
        work(4 + (3 + 3) + (4 + 3) + (3 + 3))?;
        require(
            suspension(
                &facts.template[child],
                s.binding,
                s.call,
                SuspensionReason::Child,
            ) && registration(&facts.template[child + 2], colors.local, 2, NEXT_SUBJECT)
                && copy.source_slot == Some(colors.result)
                && copy.destination_slot == Some(colors.local)
                && copy.transfer == Some(Transfer::Copy)
                && copy.subject
                    == Operand::Constant(
                        u64::from(colors.result) | (u64::from(colors.local) << 16),
                    )
                && lane32(
                    &copy.payload0,
                    Operand::SlotGeneration(colors.result),
                    Operand::SlotGeneration(colors.local),
                )
                && lane32(&copy.payload1, Operand::ActivationId, Operand::Constant(1))
                && vacancy(&facts.template[child + 4], colors.result),
        )?;
        check_suffixes_paid(
            if reused {
                &binding.reused_limits
            } else {
                &binding.first_limits
            },
            &[
                (s.binding, binding_parent, 0, Fuel, None),
                (s.binding, binding_parent, 2, LogicalStorage, Some(0)),
                (
                    s.binding,
                    binding_parent,
                    child + 1,
                    LogicalStorage,
                    Some(1),
                ),
            ],
            work,
        )?;
    }

    work(1)?;
    let [(call, call_facts), (argument, arg_facts)] = common;
    require((call, argument) == (s.call, s.argument))?;
    check_template(
        plan,
        call_facts,
        s.call_reach,
        1,
        &[
            (Cut, Always, Some(Fuel)),
            (OpReached, Always, None),
            (Cut, Always, Some(ExpressionDepth)),
            (OpSuspend, OnSuccess, None),
            (OpSuspend, OnSuccess, None),
            (OpComplete, OnSuccess, None),
        ],
        CompletionTarget::ResumeParent {
            parent_operation: s.binding as u32,
        },
        Some(colors.result),
        work,
    )?;
    work(2 + 4 * 3)?;
    require(
        suspension(
            &call_facts.template[3],
            s.call,
            s.argument,
            SuspensionReason::Child,
        ) && suspension(
            &call_facts.template[4],
            s.call,
            s.callee,
            SuspensionReason::Call,
        ),
    )?;

    check_template(
        plan,
        arg_facts,
        s.arg_reach,
        2,
        &[
            (Cut, Always, Some(Fuel)),
            (OpReached, Always, None),
            (Cut, Always, Some(ExpressionDepth)),
            (Cut, Always, Some(LogicalStorage)),
            (SlotWrite, OnSuccess, None),
            (SlotWrite, OnSuccess, None),
            (OpComplete, OnSuccess, None),
        ],
        CompletionTarget::ResumeParent {
            parent_operation: s.call as u32,
        },
        Some(colors.argument),
        work,
    )?;
    let available = &arg_facts.template[5];
    work(1)?;
    if available.payload0
        != (Operand::ValueBits {
            slot: colors.state,
            half: 0,
        })
    {
        return Err(ExecutionError::integrity(
            "N1 compute next argument owner field",
        ));
    }
    work(2 + 4 + 3)?;
    require(
        registration(
            &arg_facts.template[4],
            colors.argument,
            5,
            s.argument as u32,
        ) && available.destination_slot == Some(colors.argument)
            && available.slot_action == Some(SlotAction::Available)
            && available.subject == Operand::Constant(u64::from(colors.argument) | (3 << 16))
            && available.payload1 == Operand::Constant(0),
    )?;
    check_suffix_rows(
        common_suffix,
        &[
            (s.call, s.binding, 0, Fuel, None),
            (s.call, s.binding, 2, ExpressionDepth, None),
            (s.argument, s.call, 0, Fuel, None),
            (s.argument, s.call, 2, ExpressionDepth, None),
            (s.argument, s.call, 3, LogicalStorage, Some(0)),
        ],
        work,
    )?;

    let rules = [
        (
            &binding.first,
            s.binding,
            SlotRole::Local,
            NEXT_SUBJECT,
            colors.local,
            GenerationRule::FirstForSemanticIdentity,
        ),
        (
            &binding.reused,
            s.binding,
            SlotRole::Local,
            NEXT_SUBJECT,
            colors.local,
            GenerationRule::NextForSemanticIdentity,
        ),
        (
            call_facts,
            s.call,
            SlotRole::CallResult,
            s.call as u32,
            colors.result,
            GenerationRule::NextForSemanticIdentity,
        ),
        (
            arg_facts,
            s.argument,
            SlotRole::CallArgument,
            s.argument as u32,
            colors.argument,
            GenerationRule::NextForSemanticIdentity,
        ),
    ];
    for (facts, operation, role, subject, color, generation) in rules {
        work(1)?;
        let [slot] = facts.slots.as_slice() else {
            return Err(rejected());
        };
        require(
            slot.operation == operation
                && slot.role == role
                && slot.subject == subject
                && slot.color == color
                && slot.generation == generation
                && slot.activation == ActivationSource::Current
                && slot.owner_function == plan.root
                && slot.value_kind == SlotValueKind::Range
                && slot.nominal_type == WORD,
        )?;
    }
    let normal = LifetimePath::Normal;
    let limit = LifetimePath::ConfiguredLimit;
    let vacant = LifetimeExitKind::Vacant;
    let retained = LifetimeExitKind::RetainedAtTerminal;
    for facts in [&binding.first, &binding.reused] {
        work(3)?;
        let exits = &facts.slots[0].exits;
        require(
            exits.len() == 26
                && exits[0] == exit(normal, s.binding, vacant)
                && exits[1] == exit(normal, s.root_return, vacant),
        )?;
        for (row, operation) in exits[2..].iter().zip((4..=8).chain(11..=29)) {
            work(1)?;
            require(*row == exit(limit, operation, retained))?;
        }
    }
    work(4)?;
    require(
        call_facts.slots[0].exits
            == [
                exit(normal, s.binding, vacant),
                exit(limit, s.binding, retained),
            ]
            && arg_facts.slots[0].exits
                == [
                    exit(normal, s.callee, vacant),
                    exit(limit, s.callee, retained),
                ],
    )
}

/// Compare the installed rows on the existing source, without building an
/// expected proposal or using any geometry from a detached plan.
pub(super) fn check_accounted_facts(
    plan: &NativePlanV1<'_>,
    admitted: &super::super::admit::AdmittedAttempt<'_, '_>,
    source: &super::super::compute_loop_colors::LoopSource,
    budget: &super::super::compute_join_budget::Budget<'_, '_, '_>,
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    budget.require_attempt(attempt)?;
    let work = &|units| budget.work(units);
    let original = admitted.contract();
    attempt.require_executable(original.executable)?;
    work(1)?;
    require(plan.root == attempt.root() && std::ptr::eq(plan.fixture, attempt.fixture()))?;
    let s = source_accounted(plan, original, source, work)?;
    let colors = colors_accounted(&s, source, work)?;
    work(1)?;
    let qualified = plan.qualified_next_let.as_ref().ok_or_else(rejected)?;
    require(
        qualified.operation == s.binding
            && plan
                .operations
                .get(s.binding)
                .ok_or_else(rejected)?
                .facts
                .is_none(),
    )?;
    let installed = |id: usize| -> Result<(usize, &OperationFacts), ExecutionError> {
        work(1)?;
        let facts = plan
            .operations
            .get(id)
            .and_then(|operation| operation.facts.as_ref())
            .ok_or_else(rejected)?;
        Ok((id, facts))
    };
    let mut suffixes = plan.limit_suffixes.iter();
    validate_rows(
        plan,
        &s,
        colors,
        &qualified.templates,
        [installed(s.call)?, installed(s.argument)?],
        &mut || loop {
            work(1)?;
            let Some(suffix) = suffixes.next() else {
                return Ok(None);
            };
            require(suffix.operation != s.binding)?;
            if suffix.operation == s.call || suffix.operation == s.argument {
                return Ok(Some(suffix));
            }
        },
        work,
    )
}

fn check_paths(
    plan: &NativePlanV1<'_>,
    retained: &Contract<'_>,
    s: &Source,
) -> Result<(), ExecutionError> {
    use super::super::{compute_plan, validate};
    use compute_plan::NextLocalTransition::{
        BeforeReturnRetirement, LookupFailed, LookupSucceeded, Publish, StopBeforePublication,
        Vacate,
    };

    let flow = compute_plan::next_local_flow(plan, 100_000).map_err(|_| rejected())?;
    require(
        flow.before_next_lookup_states == 12
            && flow.after_next_reset_states == 4
            && flow.saw_reentry_with_old_generation
            && flow.saw_return_with_generation,
    )?;
    let path = compute_plan::nominal_control_path(plan).map_err(|_| rejected())?;
    validate::compute_nominal_recurrence_from_original(plan, retained, plan.root, &path)?;
    let mut prefix = Vec::new();
    const ACTIVATION: u32 = 1;
    let replay = |steps: &[compute_plan::NextLocalTransition]| {
        compute_plan::check_next_local_path(ACTIVATION, steps).map_err(|_| rejected())
    };
    for iteration in &path {
        // A denied lookup never retires a predecessor. Once its successful
        // lookup and vacancy have passed, a denied publication leaves no
        // LOCAL generation while the separately tracked initializer lives.
        prefix.push(LookupFailed);
        require(replay(&prefix)?.live_generation == iteration.prior_next_generation)?;
        prefix.pop();
        prefix.push(LookupSucceeded);
        if let Some(generation) = iteration.prior_next_generation {
            prefix.push(Vacate {
                activation: ACTIVATION,
                generation,
            });
        }
        prefix.push(StopBeforePublication);
        require(replay(&prefix)?.live_generation.is_none())?;
        prefix.pop();
        prefix.push(Publish {
            activation: ACTIVATION,
            generation: iteration.proposed_next_generation,
        });
    }
    prefix.push(BeforeReturnRetirement);
    require(replay(&prefix)?.live_generation == Some(64))?;

    let geometry = compute_plan::nominal_loop_geometry(plan).map_err(|_| rejected())?;
    let mut rows = geometry
        .rows()
        .iter()
        .filter(|row| [s.binding, s.call, s.argument].contains(&row.operation));
    for occurrence in 1..=64 {
        for (op, ordinal, publication) in [
            (s.binding, 0, Publication::FrameSlot),
            (s.argument, 0, Publication::Value),
            (s.binding, 1, Publication::FrameSlot),
        ] {
            let row = rows.next().ok_or_else(rejected)?;
            let grows = occurrence == 1 && op == s.binding && ordinal == 0;
            require(
                (
                    row.operation,
                    row.occurrence,
                    row.cut_ordinal,
                    row.publication,
                ) == (op, occurrence, ordinal, publication)
                    && row.live_frames_before == 1
                    && row.succeeded
                    && row.retained
                    && row.current_bytes == if grows { 1200 } else { 1264 }
                    && row.prospective_bytes == 1264,
            )?;
            if grows {
                require(
                    row.components.len() == 1
                        && row.components[0].vector == GeometryVector::FrameSlots
                        && row.components[0].instance == 1
                        && row.components[0].grows,
                )?;
            } else {
                require(row.components.iter().all(|component| !component.grows))?;
            }
        }
    }
    require(rows.next().is_none())
}

pub(in crate::execution::native) fn propose(
    plan: &NativePlanV1<'_>,
    retained: &Contract<'_>,
    [state, local, result, argument_color]: [u16; 4],
) -> Result<NextOperations, ExecutionError> {
    let s = source(plan, retained)?;
    // The complete canonical colors are supplied by the independent graph
    // proof. Here the source owner, held-result collision and Copy endpoints
    // also have operation-local obligations.
    require(
        [state, local, result, argument_color]
            .into_iter()
            .all(|color| color < 16)
            && state == 0
            && ![local, result, argument_color].contains(&state)
            && result != argument_color
            && result != local,
    )?;
    let colors = Colors {
        state,
        local,
        result,
        argument: argument_color,
    };
    check_paths(plan, retained, &s)?;
    let proposal = build(&s, colors, &mut TemplateAssembly::Retained)?;
    validate(plan, &s, colors, &proposal)?;
    Ok(proposal)
}

fn build_visits(
    plan: &NativePlanV1<'_>,
    templates: &BindingTemplates,
) -> Result<Vec<BindingVisit>, ExecutionError> {
    let recurrence =
        super::super::compute_plan::nominal_control_path(plan).map_err(|_| rejected())?;
    build_visits_from_recurrence(
        &recurrence,
        templates,
        &mut super::TemplateAssembly::Retained,
    )
}

fn build_visits_from_recurrence(
    recurrence: &[super::super::compute_plan::ComputeIteration],
    templates: &BindingTemplates,
    assembly: &mut super::TemplateAssembly<'_, '_, '_>,
) -> Result<Vec<BindingVisit>, ExecutionError> {
    let mut visits = assembly.rows(recurrence.len())?;
    for step in recurrence {
        assembly.work(1)?;
        let case = if step.prior_next_generation.is_some() {
            Fa8OccurrenceCase::Reused
        } else {
            Fa8OccurrenceCase::First
        };
        let (_, limits) = templates.select(case);
        let [fuel, lookup, publish] = limits else {
            return Err(rejected());
        };
        let before = step
            .prior_next_generation
            .map_or(PriorLocal::Absent, PriorLocal::Available);
        let suspended = step
            .prior_next_generation
            .map_or(PriorLocal::Absent, PriorLocal::Vacant);
        let generation = step.proposed_next_generation;
        let prefix = |cut: &LimitSuffix, prior_local, call_result| FailedPrefix {
            cut_index: cut.cut_template_index,
            prior_local,
            new_local: None,
            call_result,
        };
        visits.push(BindingVisit {
            occurrence: generation,
            case,
            prior_local: step.prior_next_generation,
            new_local: generation,
            call_result: generation,
            child_activation: generation.checked_add(2).ok_or_else(rejected)?,
            failures: [
                prefix(fuel, before, None),
                prefix(lookup, before, None),
                prefix(publish, suspended, Some(generation)),
            ],
        });
    }
    Ok(visits)
}

fn check_initializer_boundary(
    plan: &NativePlanV1<'_>,
    s: &Source,
    hold: super::super::validate::HoldStaticAssociation,
) -> Result<u16, ExecutionError> {
    super::super::validate::validate_hold_static_association(plan, hold)?;
    check_initializer_bridge(plan, s, hold, &|_| Ok(()))
}

fn check_initializer_bridge(
    plan: &NativePlanV1<'_>,
    s: &Source,
    hold: super::super::validate::HoldStaticAssociation,
    work: super::super::validate::SourceWork<'_>,
) -> Result<u16, ExecutionError> {
    work(1)?;
    require(
        hold.caller == plan.root
            && hold.call as usize == s.call
            && hold.entry as usize == s.callee
            && hold.continuation == hold.call
            && hold.arguments == 1,
    )?;
    work(3)?;
    let initializer = plan.operation_facts_at(s.call, 1).ok_or_else(rejected)?;
    let entry = plan.operation_facts_at(s.callee, 1).ok_or_else(rejected)?;
    let returned = plan
        .operation_facts_at(hold.return_operation as usize, 1)
        .ok_or_else(rejected)?;
    work(1)?;
    let [call_result] = initializer.slots.as_slice() else {
        return Err(rejected());
    };
    let color = call_result.color;
    require(
        call_result.operation == s.call
            && call_result.owner_function == hold.caller
            && call_result.subject == hold.call
            && call_result.role == SlotRole::CallResult
            && call_result.activation == ActivationSource::Current
            && call_result.generation == GenerationRule::NextForSemanticIdentity
            && call_result.nominal_type == WORD
            && call_result.value_kind == SlotValueKind::Range,
    )?;
    work(8)?;
    let [_, _, _, storage, enter, param, ..] = entry.template.as_slice() else {
        return Err(rejected());
    };
    // The admitted Entry associates an exclusive hold. It does not reserve
    // the caller's generation. Only the Return-owned publication converts it.
    require(
        storage.cut == Some(LogicalStorage)
            && enter.kind == EventKind::ActivationEnter
            && enter.condition == OnSuccess
            && enter.activation == Operand::ParentActivationId
            && enter.subject == Operand::ActivationId
            && lane32(&enter.payload0, constant(hold.callee.0), constant(s.call))
            && lane3(&enter.payload1, constant(s.call), hold.arguments, color)
            && param.destination_slot != Some(color),
    )?;
    work(8)?;
    let [_, _, _, publication, reserve, copy, retire, _, leave, completion] =
        returned.template.as_slice()
    else {
        return Err(rejected());
    };
    let source_color = copy.source_slot.ok_or_else(rejected)?;
    let [operand] = plan.operations[hold.return_operation as usize]
        .children
        .as_slice()
    else {
        return Err(rejected());
    };
    work(1)?;
    let source = plan.operation_facts_at(*operand, 1).ok_or_else(rejected)?;
    let [source] = source.slots.as_slice() else {
        return Err(rejected());
    };
    work(12)?;
    require(
        publication.cut == Some(LogicalStorage)
            && publication.condition == OnSuccess
            && reserve.kind == SlotWrite
            && reserve.condition == OnSuccess
            && reserve.activation == Operand::ParentActivationId
            && registration(reserve, color, 6, hold.call)
            && copy.kind == SlotTransfer
            && copy.condition == OnCopy
            && copy.activation == Operand::ActivationId
            && copy.destination_slot == Some(color)
            && copy.transfer == Some(Transfer::Copy)
            && source_color != color
            && source.operation == *operand
            && source.owner_function == hold.callee
            && source.role == SlotRole::Expression
            && source.color == source_color
            && source.activation == ActivationSource::Current
            && source.generation == GenerationRule::FirstForSemanticIdentity
            && source.nominal_type == WORD
            && source.value_kind == SlotValueKind::Range
            && lane32(
                &copy.payload0,
                Operand::SlotGeneration(source_color),
                Operand::SlotGeneration(color),
            )
            && lane32(
                &copy.payload1,
                Operand::ParentActivationId,
                Operand::Constant(1),
            )
            && retire.condition == OnSuccess
            && retire.activation == Operand::ActivationId
            && vacancy(retire, source_color)
            && leave.kind == ActivationLeave
            && leave.activation == Operand::ParentActivationId
            && completion.kind == OpComplete
            && initializer.template.last().and_then(|row| row.completion)
                == Some(Completion {
                    disposition: CompletionDisposition::Value,
                    result_slot: Some(color),
                    target: CompletionTarget::ResumeParent {
                        parent_operation: s.binding as u32,
                    },
                }),
    )?;
    Ok(color)
}

fn check_qualification(
    plan: &NativePlanV1<'_>,
    retained: &Contract<'_>,
    s: &Source,
    qualified: &QualifiedNextLet,
) -> Result<(), ExecutionError> {
    use super::super::{compute_plan, validate};
    let shape = compute_plan::structure(plan).map_err(|_| rejected())?;
    let census = compute_plan::occurrence_proposal(plan).map_err(|_| rejected())?;
    let recurrence = compute_plan::nominal_control_path(plan).map_err(|_| rejected())?;
    validate::compute_nominal_recurrence_from_original(plan, retained, plan.root, &recurrence)?;
    let source_count = census.by_operation[s.binding];
    let initialized_activations = census.by_operation[shape.root_entry]
        .checked_add(census.by_operation[shape.seed_entry])
        .ok_or_else(rejected)?;
    require(
        qualified.operation == s.binding
            && qualified.local == NEXT_SUBJECT
            && qualified.parent_activation == 1
            && initialized_activations == 2
            && source_count as usize == qualified.visits.len()
            && source_count as usize == recurrence.len()
            && [s.call, s.callee, qualified.hold.return_operation as usize]
                .into_iter()
                .all(|operation| census.by_operation.get(operation) == Some(&source_count)),
    )?;
    let result_color = check_initializer_boundary(plan, s, qualified.hold)?;
    check_qualified_visits(
        plan,
        s,
        qualified,
        &recurrence,
        initialized_activations,
        result_color,
        &|_| Ok(()),
    )
}

fn check_qualified_visits(
    plan: &NativePlanV1<'_>,
    s: &Source,
    qualified: &QualifiedNextLet,
    recurrence: &[super::super::compute_plan::ComputeIteration],
    initialized_activations: u32,
    result_color: u16,
    work: super::super::validate::SourceWork<'_>,
) -> Result<(), ExecutionError> {
    use Fa8OccurrenceCase::{First, Reused};
    work(1)?;
    require(recurrence.len() == qualified.visits.len())?;
    let mut previous_local = None;
    for (index, (visit, expected_visit)) in qualified.visits.iter().zip(recurrence).enumerate() {
        work(1)?;
        let occurrence = u32::try_from(index)
            .map_err(|_| rejected())?
            .checked_add(1)
            .ok_or_else(rejected)?;
        let case = if previous_local.is_none() {
            First
        } else {
            Reused
        };
        // Parent-local and parent-call-result generation spaces are distinct.
        // Each materializes once per complete iteration. The callee's own
        // returned value still has its first generation in a fresh activation.
        if visit.prior_local != previous_local {
            return Err(ExecutionError::integrity(
                "N1 compute caller prior generation",
            ));
        }
        require(
            visit.occurrence == occurrence
                && visit.case == case
                && expected_visit.prior_next_generation == previous_local
                && visit.new_local == expected_visit.proposed_next_generation
                && visit.new_local == occurrence
                && visit.call_result == occurrence
                && initialized_activations.checked_add(occurrence) == Some(visit.child_activation),
        )?;
        work(1)?;
        let (facts, suffixes) = qualified.templates.select(case);
        let [slot] = facts.slots.as_slice() else {
            return Err(rejected());
        };
        let (vacancy_index, suspend_at, generation_rule) = match case {
            First => (None, 3, GenerationRule::FirstForSemanticIdentity),
            Reused => (Some(3), 4, GenerationRule::NextForSemanticIdentity),
        };
        let [.., publish, reserve, transfer, retire, completed] = facts.template.as_slice() else {
            return Err(rejected());
        };
        let local_color = slot.color;
        let publication_index = suspend_at + 1;
        work(14)?;
        require(
            facts.template.len() == suspend_at + 6
                && local_color != result_color
                && slot.role == SlotRole::Local
                && slot.owner_function == plan.root
                && slot.subject == qualified.local
                && slot.activation == ActivationSource::Current
                && slot.generation == generation_rule
                && slot.nominal_type == WORD
                && slot.value_kind == SlotValueKind::Range
                && slot.operation == s.binding
                && facts.template[2].cut == Some(LogicalStorage)
                && vacancy_index.map_or(true, |at| vacancy(&facts.template[at], local_color))
                && suspension(
                    &facts.template[suspend_at],
                    s.binding,
                    s.call,
                    SuspensionReason::Child,
                )
                && publish.cut == Some(LogicalStorage)
                && registration(reserve, local_color, 2, qualified.local)
                && transfer.kind == SlotTransfer
                && transfer.transfer == Some(Transfer::Copy)
                && transfer.source_slot == Some(result_color)
                && transfer.destination_slot == Some(local_color)
                && lane32(
                    &transfer.payload0,
                    Operand::SlotGeneration(result_color),
                    Operand::SlotGeneration(local_color),
                )
                && vacancy(retire, result_color)
                && completed.kind == OpComplete,
        )?;
        // Reconstruct each exact denied-cut prefix after ordered admission of
        // the earlier events. The denied cut itself creates no generation.
        let before = previous_local.map_or(PriorLocal::Absent, PriorLocal::Available);
        let after_vacancy = previous_local.map_or(PriorLocal::Absent, PriorLocal::Vacant);
        let expected = [
            (0, Fuel, None, before, None),
            (2, LogicalStorage, Some(0), before, None),
            (
                publication_index,
                LogicalStorage,
                Some(1),
                after_vacancy,
                Some(occurrence),
            ),
        ];
        work(1)?;
        require(suffixes.len() == expected.len())?;
        for ((failed, suffix), (at, kind, ordinal, old, result)) in
            visit.failures.iter().zip(suffixes).zip(expected)
        {
            work(1)?;
            require(
                *failed
                    == FailedPrefix {
                        cut_index: at,
                        prior_local: old,
                        new_local: None,
                        call_result: result,
                    }
                    && (
                        suffix.cut_template_index,
                        suffix.cut,
                        suffix.storage_ordinal,
                    ) == (at, kind, ordinal)
                    && facts.template[at].cut == Some(kind)
                    && std::ptr::eq(
                        qualified
                            .suffix_from_visit(visit, at, || work(1))?
                            .ok_or_else(rejected)?,
                        suffix,
                    ),
            )?;
        }
        // The other variant's publication coordinate must never select a suffix.
        let other_publication = if publication_index == 4 { 5 } else { 4 };
        require(
            qualified
                .suffix_from_visit(visit, other_publication, || work(1))?
                .is_none(),
        )?;
        // Each immutable variant descriptor set needs one structural pass.
        // The loop above still checks the selected custody prefix on every visit.
        if index < 2 {
            work(expected.len())?;
            check_suffixes_paid(
                suffixes,
                &expected.map(|(at, kind, ordinal, _, _)| {
                    (
                        s.binding,
                        s.binding_reach.parent_operation as usize,
                        at,
                        kind,
                        ordinal,
                    )
                }),
                work,
            )?;
        }
        previous_local = Some(visit.new_local);
    }
    work(1)?;
    require(previous_local == Some(u32::try_from(recurrence.len()).map_err(|_| rejected())?))
}

pub(in crate::execution::native) fn install(
    plan: &mut NativePlanV1<'_>,
    retained: &Contract<'_>,
    templates: BindingTemplates,
) -> Result<(), ExecutionError> {
    let s = source(plan, retained)?;
    require(
        plan.qualified_next_let.is_none()
            && plan.operations[s.binding].facts.is_none()
            && !plan
                .limit_suffixes
                .iter()
                .any(|suffix| suffix.operation == s.binding),
    )?;
    let visits = build_visits(plan, &templates)?;
    let qualified = QualifiedNextLet {
        operation: s.binding,
        parent_activation: 1,
        local: NEXT_SUBJECT,
        hold: super::super::validate::derive_hold_static_association(plan, s.call)?,
        templates,
        visits,
    };
    check_qualification(plan, retained, &s, &qualified)?;
    plan.qualified_next_let = Some(qualified);
    Ok(())
}

/// Install the dedicated original Let owner in the shared plan. The two
/// variants stay together with their occurrence ledger and cut descriptors.
pub(super) fn install_accounted_qualification(
    plan: &mut NativePlanV1<'_>,
    source: &super::super::compute_loop_colors::LoopSource,
    templates: BindingTemplates,
    assembly: &mut super::TemplateAssembly<'_, '_, '_>,
) -> Result<(), ExecutionError> {
    let super::TemplateAssembly::Accounted { attempt, cleanup } = &*assembly else {
        return Err(rejected());
    };
    attempt.require_executable(plan.executable)?;
    cleanup.require_attempt(attempt)?;
    assembly.work(1)?;
    require(std::ptr::eq(plan.fixture, attempt.fixture()) && plan.root == attempt.root())?;

    let operation = source.shape.next_let;
    assembly.work(1)?;
    require(
        plan.qualified_next_let.is_none()
            && plan
                .operations
                .get(operation)
                .ok_or_else(rejected)?
                .facts
                .is_none(),
    )?;
    for suffix in &plan.limit_suffixes {
        assembly.work(1)?;
        require(suffix.operation != operation)?;
    }
    let visits = build_visits_from_recurrence(&source.iterations, &templates, assembly)?;
    assembly.work(1)?;
    plan.qualified_next_let = Some(QualifiedNextLet {
        operation,
        parent_activation: 1,
        local: NEXT_SUBJECT,
        hold: source.step,
        templates,
        visits,
    });
    Ok(())
}

pub(super) fn second_prior_generation_mut<'a>(
    plan: &'a mut NativePlanV1<'_>,
) -> Result<&'a mut u32, ExecutionError> {
    plan.qualified_next_let
        .as_mut()
        .and_then(|owner| owner.visits.get_mut(1))
        .and_then(|visit| visit.prior_local.as_mut())
        .ok_or_else(rejected)
}

/// Compare the original ordered occurrences with the installed qualified
/// visits. The nominal ledger uses zero-based activations, while slot names
/// in the qualified plan use one-based activations.
fn check_ordered_visits(
    plan: &NativePlanV1<'_>,
    s: &Source,
    source: &super::super::compute_loop_colors::LoopSource,
    qualified: &QualifiedNextLet,
    ordered: &super::super::accounted_occurrences::OrderedNominal,
    work: super::super::validate::SourceWork<'_>,
) -> Result<(), ExecutionError> {
    let returned = source.step.return_operation as usize;
    let operations = [s.binding, s.call, s.argument, s.callee, returned];
    let mut counts = [0_usize; 5];
    let mut last_header = None;
    for (index, row) in ordered.rows.iter().enumerate() {
        work(1)?;
        if row.operation as usize == source.shape.branches[0] {
            last_header = Some(row);
        }
        work(operations.len())?;
        let Some(role) = operations
            .iter()
            .position(|&id| id == row.operation as usize)
        else {
            continue;
        };
        let visit_index = counts[role];
        let visit = qualified.visits.get(visit_index).ok_or_else(rejected)?;
        let iteration = u8::try_from(visit_index).map_err(|_| rejected())?;
        let base = index.checked_sub(role).ok_or_else(rejected)?;
        let occurrence = u32::try_from(index).map_err(|_| rejected())?;
        let base_id = u32::try_from(base).map_err(|_| rejected())?;
        let parent = match role {
            0 => source.root_entry,
            1 => base_id,
            2 | 3 => base_id.checked_add(1).ok_or_else(rejected)?,
            4 => base_id.checked_add(3).ok_or_else(rejected)?,
            _ => return Err(rejected()),
        };
        let activation = if role < 3 {
            qualified.parent_activation.checked_sub(1)
        } else {
            visit.child_activation.checked_sub(1)
        }
        .ok_or_else(rejected)?;
        let site = plan.operations.get(operations[role]).ok_or_else(rejected)?;
        work(1)?;
        require(
            (
                row.request_id,
                row.attempt_id,
                row.root,
                row.executable,
                row.function,
                row.block,
                row.statement,
                row.role,
                row.contract_site,
                row.origin,
            ) == (
                ordered.request_id,
                ordered.attempt_id,
                ordered.root,
                ordered.executable,
                site.function,
                site.block,
                site.statement,
                site.role,
                site.contract_site,
                site.origin,
            ) && row.ordinal == occurrence
                && row.predecessor == occurrence.checked_sub(1)
                && row.lexical_parent == Some(parent)
                && row.activation == activation
                && row.loop_iteration == Some(iteration)
                && row.completed
                && row.selected_successor.is_none(),
        )?;
        work(1)?;
        require(ordered.rows.get(base).map(|owner| owner.operation as usize) == Some(s.binding))?;
        if role == 0 {
            work(1)?;
            let header = last_header.ok_or_else(rejected)?;
            require(
                header.ordinal < occurrence
                    && header.selected_successor == Some(source.body)
                    && header.activation == activation
                    && header.loop_iteration == Some(iteration)
                    && header.completed,
            )?;
        }
        counts[role] += 1;
    }
    for (operation, count) in operations.into_iter().zip(counts) {
        work(1)?;
        require(
            count == qualified.visits.len()
                && source
                    .occurrences
                    .get(operation)
                    .copied()
                    .map(|n| n as usize)
                    == Some(count),
        )?;
    }
    Ok(())
}

/// Check the transfer across the already installed callee Entry using the
/// caller argument's own generation. The callee facts themselves stay owned
/// by Checkpoint Step.
fn check_argument_handoff(
    plan: &NativePlanV1<'_>,
    s: &Source,
    work: super::super::validate::SourceWork<'_>,
) -> Result<(), ExecutionError> {
    work(4)?;
    let argument = plan
        .operation_facts_at(s.argument, 1)
        .ok_or_else(rejected)?;
    let entry = plan.operation_facts_at(s.callee, 1).ok_or_else(rejected)?;
    let [argument] = argument.slots.as_slice() else {
        return Err(rejected());
    };
    let [parameter] = entry.slots.as_slice() else {
        return Err(rejected());
    };
    let [.., registration_row, copy, retire, _] = entry.template.as_slice() else {
        return Err(rejected());
    };
    work(15)?;
    require(
        argument.role == SlotRole::CallArgument
            && argument.subject as usize == s.argument
            && argument.operation == s.argument
            && argument.owner_function == plan.root
            && argument.generation == GenerationRule::NextForSemanticIdentity
            && argument.activation == ActivationSource::Current
            && argument.nominal_type == WORD
            && argument.value_kind == SlotValueKind::Range
            && parameter.role == SlotRole::Parameter
            && parameter.subject == 0
            && parameter.operation == s.callee
            && parameter.owner_function == FunctionId(1)
            && parameter.generation == GenerationRule::FirstForSemanticIdentity
            && parameter.activation == ActivationSource::Current
            && parameter.nominal_type == WORD
            && parameter.value_kind == SlotValueKind::Range
            && argument.color != parameter.color
            && registration_row.condition == OnSuccess
            && registration_row.activation == Operand::ActivationId
            && registration(registration_row, parameter.color, 1, 0)
            && copy.kind == SlotTransfer
            && copy.condition == OnCopy
            && copy.transfer == Some(Transfer::Copy)
            && copy.activation == Operand::ActivationId
            && copy.source_slot == Some(argument.color)
            && copy.destination_slot == Some(parameter.color)
            && lane32(
                &copy.payload0,
                Operand::SlotGeneration(argument.color),
                Operand::SlotGeneration(parameter.color),
            )
            && lane32(&copy.payload1, Operand::ActivationId, Operand::Constant(1))
            && retire.condition == OnCopy
            && retire.activation == Operand::ParentActivationId
            && vacancy(retire, argument.color),
    )
}

/// Check caller visits and transfers from the same admitted executable and
/// original occurrence ledger, without building a second set of callee facts.
pub(super) fn check_accounted_qualification(
    plan: &NativePlanV1<'_>,
    admitted: &super::super::admit::AdmittedAttempt<'_, '_>,
    source: &super::super::compute_loop_colors::LoopSource,
    ordered: &super::super::accounted_occurrences::OrderedNominal,
    budget: &super::super::compute_join_budget::Budget<'_, '_, '_>,
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    budget.require_attempt(attempt)?;
    let work = &|units| budget.work(units);
    work(1)?;
    require(
        (ordered.request_id, ordered.attempt_id, ordered.root)
            == (
                attempt.request_identity(),
                attempt.identity(),
                attempt.root(),
            )
            && std::ptr::eq(ordered.executable, admitted.contract().executable)
            && std::ptr::eq(plan.fixture, attempt.fixture()),
    )?;
    let s = source_accounted(plan, admitted.contract(), source, work)?;
    let qualified = plan.qualified_next_let.as_ref().ok_or_else(rejected)?;
    work(4)?;
    let initialized = source.occurrences[source.shape.root_entry]
        .checked_add(source.occurrences[source.shape.seed_entry])
        .ok_or_else(rejected)?;
    require(
        qualified.operation == s.binding
            && qualified.local == NEXT_SUBJECT
            && qualified.parent_activation == 1
            && qualified.hold == source.step
            && initialized == 2
            && qualified.visits.len() == 64,
    )?;
    let result_color = check_initializer_bridge(plan, &s, source.step, work)?;
    check_argument_handoff(plan, &s, work)?;
    check_qualified_visits(
        plan,
        &s,
        qualified,
        &source.iterations,
        initialized,
        result_color,
        work,
    )?;
    check_ordered_visits(plan, &s, source, qualified, ordered, work)
}

/// Encode every installed source visit and conditional custody state for
/// candidate association. Variant templates and their suffix bodies are
/// encoded separately by the caller. This supplies no replay authority.
pub(in crate::execution::native) fn write_occurrence_binding(
    plan: &NativePlanV1<'_>,
    writer: &mut super::super::canonical::Writer,
) -> Result<(), ExecutionError> {
    fn optional_generation(
        writer: &mut super::super::canonical::Writer,
        generation: Option<u32>,
    ) -> Result<(), ExecutionError> {
        match generation {
            Some(value) => {
                writer.byte(1)?;
                writer.u32(value)
            }
            None => writer.byte(0),
        }
    }

    writer.work(1)?;
    let qualified = plan.qualified_next_let.as_ref().ok_or_else(rejected)?;
    let hold = qualified.hold;
    writer.index(qualified.operation)?;
    writer.u32(qualified.parent_activation)?;
    writer.u32(qualified.local)?;
    writer.index(hold.caller.0)?;
    writer.index(hold.callee.0)?;
    writer.u32(hold.call)?;
    writer.u32(hold.entry)?;
    writer.u32(hold.return_operation)?;
    writer.u32(hold.continuation)?;
    writer.u16(hold.arguments)?;
    writer.index(qualified.visits.len())?;
    for visit in &qualified.visits {
        writer.work(1)?;
        writer.u32(visit.occurrence)?;
        writer.byte(match visit.case {
            Fa8OccurrenceCase::First => 1,
            Fa8OccurrenceCase::Reused => 2,
        })?;
        optional_generation(writer, visit.prior_local)?;
        writer.u32(visit.new_local)?;
        writer.u32(visit.call_result)?;
        writer.u32(visit.child_activation)?;
        for failed in visit.failures {
            writer.work(1)?;
            writer.index(failed.cut_index)?;
            let (state, generation) = match failed.prior_local {
                PriorLocal::Absent => (0, 0),
                PriorLocal::Available(generation) => (1, generation),
                PriorLocal::Vacant(generation) => (2, generation),
            };
            writer.byte(state)?;
            writer.u32(generation)?;
            optional_generation(writer, failed.new_local)?;
            optional_generation(writer, failed.call_result)?;
        }
    }
    Ok(())
}

pub(in crate::execution::native) fn write_occurrence_suffixes(
    plan: &NativePlanV1<'_>,
    writer: &mut super::super::canonical::Writer,
) -> Result<(), ExecutionError> {
    writer.work(1)?;
    let qualified = plan.qualified_next_let.as_ref().ok_or_else(rejected)?;
    for occurrence in [1, 2] {
        writer.work(1)?;
        let visit = qualified.visit(occurrence).ok_or_else(rejected)?;
        let template = &qualified.templates.select(visit.case).0.template;
        let mut cuts = 0;
        for row in template {
            writer.work(1)?;
            cuts += usize::from(row.cut.is_some());
        }
        writer.u32(occurrence)?;
        writer.index(cuts)?;
        for (index, row) in template.iter().enumerate() {
            writer.work(1)?;
            if row.cut.is_some() {
                let suffix = qualified
                    .suffix_from_visit(visit, index, || writer.work(1))?
                    .ok_or_else(rejected)?;
                super::super::canonical::limit_suffix(writer, suffix)?;
            }
        }
    }
    Ok(())
}

#[test]
fn recurrent_next_rejects_stale_generation_wrong_custody_and_inexact_rows() {
    use super::super::{admit, fixture::Fixture};
    let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
    let retained = admit::admit(&fixture, FunctionId(2)).unwrap();
    let plan = super::lower(&fixture, &retained).unwrap();
    let s = source(&plan, &retained).unwrap();
    let colors = Colors {
        state: 0,
        local: 3,
        result: 1,
        argument: 2,
    };

    let controls: [fn(&mut NextOperations); 7] = [
        |p| p.binding.reused.template.swap(2, 3),
        |p| p.binding.reused.template[6].payload0 = pack3(Operand::SlotGeneration(3), 2, 1),
        |p| p.binding.first.template[6].source_slot = Some(2),
        |p| p.common[1].1.template[5].payload0 = Operand::ValueBits { slot: 0, half: 1 },
        |p| {
            p.binding
                .first
                .template
                .push(p.binding.first.template[8].clone())
        },
        |p| {
            p.common[0].1.template.pop();
        },
        |p| p.binding.reused_limits[2].steps[1].payload0 = pack32(constant(8), constant(4)),
    ];
    for corrupt in controls {
        let mut proposal = propose(&plan, &retained, [0, 3, 1, 2]).unwrap();
        corrupt(&mut proposal);
        assert!(validate(&plan, &s, colors, &proposal).is_err());
    }
    assert!(propose(&plan, &retained, [0, 3, 2, 2]).is_err());
}

#[test]
fn compute_next_occurrences_require_exact_selector_generations_and_failed_prefixes() {
    use super::super::{admit, compute_loop_colors, fixture::Fixture};
    let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
    let retained = admit::admit(&fixture, FunctionId(2)).unwrap();
    let mut plan = super::lower(&fixture, &retained).unwrap();
    let colors = compute_loop_colors::colors(&plan, &retained).unwrap();
    let steps = super::compute_step_operations::propose(&plan, &retained, &colors).unwrap();
    let NextOperations {
        binding, common, ..
    } = propose(
        &plan,
        &retained,
        [1, 8, 9, 10].map(|site| colors[site].unwrap()),
    )
    .unwrap();
    for (operation, facts) in common.into_iter().chain(steps.facts) {
        plan.operations[operation].facts = Some(facts);
    }
    install(&mut plan, &retained, binding).unwrap();
    let source = source(&plan, &retained).unwrap();
    assert_eq!(
        plan.next_let_qualification(),
        Some((source.binding, 64, [9, 10], 6))
    );
    assert!(plan.has_operation_facts(source.binding));
    assert!(plan.operation_facts_at(source.binding, 0).is_none());
    assert!(plan.operation_facts_at(source.binding, 65).is_none());
    for occurrence in 1..=64 {
        let expected_cut = if occurrence == 1 { 4 } else { 5 };
        assert!(plan
            .operation_limit_suffix_at(source.binding, occurrence, 0)
            .is_some());
        assert!(plan
            .operation_limit_suffix_at(source.binding, occurrence, 2)
            .is_some());
        assert!(plan
            .operation_limit_suffix_at(source.binding, occurrence, expected_cut)
            .is_some());
        assert!(plan
            .operation_limit_suffix_at(source.binding, occurrence, 9 - expected_cut)
            .is_none());
    }
    let valid = plan.qualified_next_let.as_ref().unwrap();
    let controls: [fn(&mut QualifiedNextLet); 9] = [
        |p| p.visits[1].case = Fa8OccurrenceCase::First,
        |p| p.visits[63].prior_local = Some(62),
        |p| p.visits[63].call_result = 63,
        |p| p.visits[63].child_activation = 65,
        |p| p.templates.reused.template.swap(2, 3),
        |p| p.templates.reused.template.swap(3, 4),
        |p| p.visits[63].failures[2].cut_index = 4,
        |p| p.visits[63].failures[2].prior_local = PriorLocal::Available(63),
        |p| p.visits[63].failures[2].new_local = Some(64),
    ];
    for corrupt in controls {
        let mut proposal = valid.clone();
        corrupt(&mut proposal);
        assert!(check_qualification(&plan, &retained, &source, &proposal).is_err());
    }
}
