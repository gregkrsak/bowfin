//! Candidate-local EV2 operation facts for the two original compute Branches.
//! Neither the selected exit Return nor any native carrier is qualified here.

use super::super::compute_plan::ComputeBranchProposal;
use super::{
    finish_template, pack32, scalar_leaf_template, template_base, ActivationSource, Completion,
    CompletionDisposition, CompletionTarget, CutKind, EventCondition, EventKind, EventOperand,
    ExitTarget, GenerationRule, LifetimeExit, LifetimeExitKind, LifetimePath, LimitSuffix,
    NativePlanV1, OperationFacts, Publication, ReachRelationship, Responsibility, SlotAction,
    SlotRole, SlotSite, SlotValueKind, SuspensionReason, TemplateStep, Transfer, NO_OPERATION,
};
use crate::{
    ast::BinaryOp,
    execution::{contract::Contract, ExecutionError},
    hir::{ExprKind, ExprType, FieldId, FunctionId, LocalId, Place, RangeTypeId, RecordId},
    mir::Terminator,
};
use EventCondition::{Always, OnBranchFalse, OnBranchTrue, OnCopy, OnFailure, OnGrowth, OnSuccess};
use EventKind::{
    ActivationLeave, Branch, Cut, LimitStop, OpComplete, OpReached, OpSuspend, SlotTransfer,
    SlotWrite, Terminal,
};
use EventOperand as O;

const COMPUTE: FunctionId = FunctionId(2);
const RAW: u32 = 0xffff_fffd;
const BOOL: u32 = 0xffff_fffe;

pub(in crate::execution::native) struct BranchOperations {
    pub(in crate::execution::native) facts: [(usize, OperationFacts); 8],
    pub(in crate::execution::native) suffixes: Vec<LimitSuffix>,
}

#[derive(Clone, Copy)]
struct Comparison {
    branch: ComputeBranchProposal,
    operands: [ReachRelationship; 2],
    header: bool,
}

fn error() -> ExecutionError {
    ExecutionError::integrity("N1 compute loop Branch and predicate facts")
}

fn c(value: u64) -> O {
    O::Constant(value)
}

fn id(value: usize) -> O {
    c(value as u64)
}

fn word(value: u32) -> O {
    c(value.into())
}

fn color(value: u16) -> O {
    c(value.into())
}

fn triple(a: O, b: O, d: O) -> O {
    O::Pack32_16_16(Box::new(a), Box::new(b), Box::new(d))
}

fn bits(slot: u16, half: u8) -> O {
    O::ValueBits { slot, half }
}

fn lanes(kind: CutKind) -> (u64, O, O, u32) {
    match kind {
        CutKind::Fuel => (1, O::CurrentFuel, O::AttemptedFuel, 4),
        CutKind::ExpressionDepth => (3, O::PriorExpressionDepth, O::ExpressionDepth, 6),
        CutKind::LogicalStorage => (4, O::CurrentStorage, O::AttemptedStorage, 7),
        CutKind::CallDepth => (2, O::PriorCallDepth, O::CallDepth, 5),
    }
}

fn cut(kind: CutKind, condition: EventCondition) -> TemplateStep {
    let (tag, before, after, _) = lanes(kind);
    let mut row = template_base(Cut, condition, c(tag), before, after);
    row.cut = Some(kind);
    row.growth_component = (condition == OnGrowth).then_some(0);
    row
}

fn reached(relation: ReachRelationship) -> TemplateStep {
    template_base(
        OpReached,
        Always,
        O::WorkId,
        triple(
            O::ParentWorkId,
            color(relation.operand_ordinal),
            color(relation.parent_operand_arity),
        ),
        pack32(O::ContinuationOperation, O::ProducerOperation),
    )
}

fn suspend(operand: ReachRelationship, reason: SuspensionReason) -> TemplateStep {
    let tag = match reason {
        SuspensionReason::Child => 1,
        SuspensionReason::Call => 2,
        SuspensionReason::Control => 3,
    };
    let mut row = template_base(
        OpSuspend,
        OnSuccess,
        O::WorkId,
        pack32(O::ChildWorkId, word(operand.operation)),
        pack32(word(operand.parent_operation), c(tag)),
    );
    row.child = Some(operand.operation as usize);
    row.suspension_reason = Some(reason);
    row
}

fn vacate(slot: u16) -> TemplateStep {
    let mut row = template_base(
        SlotWrite,
        OnSuccess,
        c(u64::from(slot) | (4 << 16)),
        c(0),
        c(0),
    );
    row.source_slot = Some(slot);
    row.slot_action = Some(SlotAction::Vacate);
    row
}

fn check_vacancy(row: &TemplateStep, source: u16) -> Result<(), ExecutionError> {
    if row.kind != SlotWrite
        || row.condition != OnSuccess
        || row.slot_action != Some(SlotAction::Vacate)
        || row.source_slot != Some(source)
        || row.destination_slot.is_some()
        || row.transfer.is_some()
        || row.subject != c(u64::from(source) | (4 << 16))
        || row.payload0 != c(0)
        || row.payload1 != c(0)
    {
        return Err(ExecutionError::integrity("N1 Branch vacancy encoding"));
    }
    Ok(())
}

fn available(slot: u16, value: O) -> TemplateStep {
    let mut row = template_base(
        SlotWrite,
        OnSuccess,
        c(u64::from(slot) | (3 << 16)),
        value,
        c(0),
    );
    row.destination_slot = Some(slot);
    row.slot_action = Some(SlotAction::Available);
    row
}

fn resume(slot: u16, parent: usize) -> TemplateStep {
    let mut row = template_base(
        OpComplete,
        OnSuccess,
        O::WorkId,
        pack32(c(1), color(slot)),
        pack32(O::ParentWorkId, id(parent)),
    );
    row.completion = Some(Completion {
        disposition: CompletionDisposition::Value,
        result_slot: Some(slot),
        target: CompletionTarget::ResumeParent {
            parent_operation: parent as u32,
        },
    });
    row
}

fn successor(relationship: ReachRelationship, outcome: EventCondition) -> TemplateStep {
    let mut row = template_base(
        OpComplete,
        outcome,
        O::WorkId,
        pack32(c(2), word(NO_OPERATION)),
        pack32(O::NextWorkId, word(relationship.operation)),
    );
    row.completion = Some(Completion {
        disposition: CompletionDisposition::Control,
        result_slot: None,
        target: CompletionTarget::Fresh { relationship },
    });
    row
}

fn fact(
    continuation: usize,
    depth: u8,
    slots: Vec<SlotSite>,
    mut template: Vec<TemplateStep>,
) -> OperationFacts {
    finish_template(&mut template);
    OperationFacts {
        fuel_charge: 1,
        structural_depth: depth,
        continuation: Some(continuation),
        slots,
        template,
        responsibility: Responsibility::Generated,
    }
}

fn get(colors: &[Option<u16>; 40], operation: usize) -> Result<u16, ExecutionError> {
    colors
        .get(operation)
        .copied()
        .flatten()
        .filter(|&color| color < 16)
        .ok_or_else(error)
}

/// Re-walk the retained MIR after validating the proposed exact Branch CFG
/// edges. A header false edge resumes Entry-owned work at the original Return.
/// That Return and its reading/delivery facts belong to the next increment.
fn source(
    plan: &NativePlanV1<'_>,
    retained: &Contract<'_>,
) -> Result<[Comparison; 2], ExecutionError> {
    use super::super::{compute_plan, validate};
    let branches = compute_plan::branch_operation_proposals(plan).map_err(|_| error())?;
    validate::compute_branch_proposals_from_original(plan, retained, COMPUTE, &branches)?;
    let root = retained.executable.function(COMPUTE)?;
    let mut proposals = Vec::with_capacity(2);
    for branch in branches {
        let op = &plan.operations[branch.operation];
        let Terminator::Branch { condition, .. } = root.block(op.block).terminator() else {
            return Err(error());
        };
        let ExprKind::Binary {
            op: BinaryOp::LessEqual,
            left,
            right,
        } = &condition.kind
        else {
            return Err(error());
        };
        let header = match (&left.kind, left.ty, &right.kind, right.ty) {
            (
                ExprKind::IntegerLiteral(1),
                ExprType::IntegerLiteral,
                ExprKind::CopyFieldRead {
                    owner: Place::Local(LocalId(0)),
                    record: RecordId(0),
                    field: FieldId(1),
                },
                ExprType::Range(RangeTypeId(1)),
            ) => true,
            (
                ExprKind::Local(LocalId(1)),
                ExprType::Range(RangeTypeId(0)),
                ExprKind::IntegerLiteral(16),
                ExprType::IntegerLiteral,
            ) => false,
            _ => return Err(error()),
        };
        if header {
            let edge = branch.false_successor;
            let target = root.block(branch.if_false.target);
            if edge.operation != 15
                || edge.selected_target != Some(branch.if_false.target)
                || edge.parent_operation != 0
                || edge.continuation_operation != 0
                || edge.producer_operation != branch.operation as u32
                || !target.statements().is_empty()
                || !matches!(target.terminator(), Terminator::Return { value }
                    if value.ty == ExprType::Record(RecordId(0))
                        && matches!(value.kind, ExprKind::Local(LocalId(0))))
            {
                return Err(error());
            }
        }
        let operands = [
            super::operand_relationship(plan, branch.condition, 0)?,
            super::operand_relationship(plan, branch.condition, 1)?,
        ];
        for (ordinal, (relation, expression)) in operands.iter().zip([left, right]).enumerate() {
            if relation.parent_operation != branch.condition as u32
                || relation.operand_ordinal as usize != ordinal
                || relation.parent_operand_arity != 2
                || plan.operations[relation.operation as usize]
                    .expression
                    .as_ref()
                    != Some(expression)
            {
                return Err(error());
            }
        }
        proposals.push(Comparison {
            branch,
            operands,
            header,
        });
    }
    proposals.try_into().map_err(|_| error())
}

fn build(
    plan: &NativePlanV1<'_>,
    comparison: Comparison,
    colors: &[Option<u16>; 40],
) -> Result<[(usize, OperationFacts); 4], ExecutionError> {
    let Comparison {
        branch,
        operands,
        header,
    } = comparison;
    let [left, right] = operands.map(|row| row.operation as usize);
    let predicate = branch.condition;
    let slot = get(colors, predicate)?;
    let left_slot = get(colors, left)?;
    let right_slot = get(colors, right)?;
    let branch_op = branch.operation;
    let entry = branch.true_successor.parent_operation as usize;
    let branch_reach = plan
        .relationships
        .iter()
        .copied()
        .find(|row| row.operation as usize == branch_op && row.parent_operation as usize == entry)
        .ok_or_else(error)?;
    let mut branch_fact = fact(
        entry,
        0,
        vec![],
        vec![
            cut(CutKind::Fuel, Always),
            reached(branch_reach),
            cut(CutKind::LogicalStorage, OnGrowth),
            suspend(branch.operand, SuspensionReason::Control),
            vacate(slot),
            template_base(
                Branch,
                OnSuccess,
                O::SelectedEdge,
                bits(slot, 0),
                O::SelectedBlock,
            ),
            successor(branch.true_successor, OnBranchTrue),
            successor(branch.false_successor, OnBranchFalse),
        ],
    );
    // Each selected completion leaves this local template. Skipping the
    // inapplicable true row reaches the false alternative in serialized order.
    branch_fact.template[6].success_target = ExitTarget::Return;

    let mut reserve = template_base(
        SlotWrite,
        OnSuccess,
        c(u64::from(slot) | (1 << 16)),
        triple(O::NextSlotGeneration(slot), c(9), c(1)),
        pack32(id(predicate), word(BOOL)),
    );
    reserve.destination_slot = Some(slot);
    reserve.slot_action = Some(SlotAction::Reserve);
    let predicate_fact = fact(
        branch_op,
        1,
        vec![SlotSite {
            operation: predicate,
            role: SlotRole::ControlValue,
            subject: predicate as u32,
            owner_function: COMPUTE,
            value_kind: SlotValueKind::Bool,
            nominal_type: BOOL,
            activation: ActivationSource::Current,
            generation: GenerationRule::NextForSemanticIdentity,
            color: slot,
            exits: vec![LifetimeExit {
                path: LifetimePath::Normal,
                operation: branch_op,
                kind: LifetimeExitKind::Vacant,
            }],
        }],
        vec![
            cut(CutKind::Fuel, Always),
            reached(branch.operand),
            cut(CutKind::ExpressionDepth, Always),
            cut(CutKind::LogicalStorage, OnGrowth),
            cut(CutKind::LogicalStorage, OnGrowth),
            suspend(operands[0], SuspensionReason::Child),
            suspend(operands[1], SuspensionReason::Child),
            vacate(right_slot),
            vacate(left_slot),
            cut(CutKind::LogicalStorage, OnSuccess),
            reserve,
            available(slot, O::ComputedLow),
            resume(slot, branch_op),
        ],
    );
    let leaf = |operation, slot, nominal, literal, source_slot| {
        let mut facts = scalar_leaf_template(
            plan,
            operation,
            SlotRole::Expression,
            slot,
            nominal,
            2,
            predicate,
            predicate,
            LifetimePath::Normal,
            literal,
            source_slot,
        )?;
        facts.slots[0].generation = GenerationRule::NextForSemanticIdentity;
        Ok::<_, ExecutionError>(facts)
    };
    let (mut left_fact, right_fact) = if header {
        let mut field = leaf(right, right_slot, 1, Some(0), None)?;
        // The retained State is the source of the second field payload.
        // This publishes an expression copy, without moving the record.
        field.template[5].payload0 = bits(get(colors, 1)?, 1);
        (leaf(left, left_slot, RAW, Some(1), None)?, field)
    } else {
        (
            leaf(left, left_slot, 0, None, Some(get(colors, 8)?))?,
            leaf(right, right_slot, RAW, Some(16), None)?,
        )
    };
    left_fact.slots[0].exits.push(LifetimeExit {
        path: LifetimePath::ConfiguredLimit,
        operation: right,
        kind: LifetimeExitKind::RetainedAtTerminal,
    });
    Ok([
        (branch_op, branch_fact),
        (predicate, predicate_fact),
        (left, left_fact),
        (right, right_fact),
    ])
}

fn make_suffix(
    operation: usize,
    ancestor: usize,
    index: usize,
    kind: CutKind,
    storage_ordinal: Option<u16>,
) -> LimitSuffix {
    let (tag, before, after, primary) = lanes(kind);
    let mut stop = template_base(LimitStop, OnFailure, c(tag), before, after);
    stop.cut = Some(kind);
    let mut leave = template_base(
        ActivationLeave,
        OnFailure,
        O::ActivationId,
        pack32(id(operation), id(ancestor)),
        pack32(word(NO_OPERATION), c(3)),
    );
    leave.activation = c(0);
    let terminal = template_base(
        Terminal,
        OnFailure,
        word(primary),
        O::CurrentFuel,
        O::StorageHighWater,
    );
    let mut steps = vec![stop, leave, terminal];
    for (index, row) in steps.iter_mut().enumerate() {
        row.success_target = if index == 2 {
            ExitTarget::LimitUnwind
        } else {
            ExitTarget::Continue(index + 1)
        };
        row.failure_target = ExitTarget::LimitUnwind;
    }
    LimitSuffix {
        operation,
        cut: kind,
        cut_template_index: index,
        storage_ordinal,
        primary,
        steps,
    }
}

fn suffixes(facts: &[(usize, OperationFacts); 8]) -> Result<Vec<LimitSuffix>, ExecutionError> {
    let mut result = Vec::with_capacity(26);
    for (operation, facts) in facts {
        let ancestor = facts.continuation.ok_or_else(error)?;
        let mut ordinal = Some(0_u16);
        for (index, step) in facts.template.iter().enumerate() {
            let Some(kind) = step.cut else {
                continue;
            };
            let storage_ordinal = if kind == CutKind::LogicalStorage {
                let at = ordinal;
                ordinal = if step.condition == OnGrowth {
                    None
                } else {
                    ordinal.map(|n| n + 1)
                };
                at
            } else {
                None
            };
            result.push(make_suffix(
                *operation,
                ancestor,
                index,
                kind,
                storage_ordinal,
            ));
        }
    }
    Ok(result)
}

fn check_geometry(
    plan: &NativePlanV1<'_>,
    retained: &Contract<'_>,
    comparisons: &[Comparison; 2],
) -> Result<(), ExecutionError> {
    use super::super::{compute_plan, validate};
    let recurrence = compute_plan::nominal_control_path(plan).map_err(|_| error())?;
    validate::compute_nominal_recurrence_from_original(plan, retained, COMPUTE, &recurrence)?;
    let book = compute_plan::nominal_loop_geometry(plan).map_err(|_| error())?;
    for comparison in comparisons {
        let expected = if comparison.header { 65 } else { 64 };
        if book
            .rows()
            .iter()
            .any(|row| row.operation == comparison.branch.operation)
        {
            return Err(error());
        }
        for operation in [
            comparison.branch.condition,
            comparison.operands[0].operation as usize,
            comparison.operands[1].operation as usize,
        ] {
            let mut count = 0;
            for row in book.rows().iter().filter(|row| row.operation == operation) {
                count += 1;
                if row.publication != Publication::Value
                    || row.occurrence != count
                    || row.cut_ordinal != 0
                    || !row.succeeded
                {
                    return Err(error());
                }
            }
            if count != expected {
                return Err(error());
            }
        }
    }
    Ok(())
}

fn skeleton(
    rows: &[TemplateStep],
) -> Result<Vec<super::super::events::SkeletonStep>, ExecutionError> {
    use super::super::events::SkeletonStep as S;
    let mut result = Vec::with_capacity(rows.len());
    for row in rows {
        let kind = match (
            row.kind,
            row.cut,
            row.slot_action,
            row.transfer,
            row.condition,
        ) {
            (Cut, Some(CutKind::Fuel), None, None, Always) => S::Fuel,
            (OpReached, None, None, None, Always) => S::Reached,
            (Cut, Some(CutKind::ExpressionDepth), None, None, Always) => S::ExpressionDepth,
            (Cut, Some(CutKind::LogicalStorage), None, None, OnGrowth) => S::OptionalTaskGrowth,
            (Cut, Some(CutKind::LogicalStorage), None, None, Always | OnSuccess) => S::Storage,
            (OpSuspend, None, None, None, OnSuccess) => S::Suspend,
            (SlotWrite, None, Some(SlotAction::Vacate), None, OnSuccess) => S::Vacate,
            (SlotWrite, None, Some(SlotAction::Reserve), None, OnSuccess) => S::Reserve,
            (SlotWrite, None, Some(SlotAction::Available), None, OnSuccess) => S::Available,
            (SlotTransfer, None, None, Some(Transfer::Copy), OnCopy) => S::CopyTransfer,
            (Branch, None, None, None, OnSuccess) => S::Branch,
            (OpComplete, None, None, None, OnSuccess | OnBranchTrue | OnBranchFalse) => S::Complete,
            _ => return Err(error()),
        };
        result.push(kind);
    }
    Ok(result)
}

fn check_comparison(
    comparison: Comparison,
    facts: &[(usize, OperationFacts)],
    colors: &[Option<u16>; 40],
) -> Result<(), ExecutionError> {
    use super::super::events::{fixed_normal_skeleton, OperationClass};
    let Comparison {
        branch,
        operands,
        header,
    } = comparison;
    let [(branch_op, control), (predicate_op, predicate), (left_op, left), (right_op, right)] =
        facts
    else {
        return Err(error());
    };
    if (*branch_op, *predicate_op, *left_op as u32, *right_op as u32)
        != (
            branch.operation,
            branch.condition,
            operands[0].operation,
            operands[1].operation,
        )
        || !control.slots.is_empty()
        || control.template.len() != 8
    {
        return Err(error());
    }
    let predicate_slot = get(colors, *predicate_op)?;
    let left_slot = get(colors, *left_op)?;
    let right_slot = get(colors, *right_op)?;
    let cases = [
        (
            control,
            OperationClass::Branch,
            branch.true_successor.parent_operation as usize,
            0,
        ),
        (predicate, OperationClass::EagerBinary, *branch_op, 1),
        (
            left,
            if header {
                OperationClass::LiteralOrFieldRead
            } else {
                OperationClass::ScalarRead
            },
            *predicate_op,
            2,
        ),
        (right, OperationClass::LiteralOrFieldRead, *predicate_op, 2),
    ];
    for (facts, class, parent, depth) in cases {
        let checked = if depth == 0 {
            &facts.template[..7]
        } else {
            &facts.template
        };
        if skeleton(checked)?.as_slice() != fixed_normal_skeleton(class).ok_or_else(error)?
            || facts.continuation != Some(parent)
            || facts.structural_depth != depth
            || facts.fuel_charge != 1
            || facts.responsibility != Responsibility::Generated
        {
            return Err(error());
        }
        for (index, row) in facts.template.iter().enumerate() {
            let next = if index + 1 == facts.template.len() {
                ExitTarget::Return
            } else {
                ExitTarget::Continue(index + 1)
            };
            let success = if row.kind == OpComplete {
                ExitTarget::Return
            } else {
                next
            };
            let failure = if index == 1 || (index != 0 && row.kind == Cut) {
                ExitTarget::LimitUnwind
            } else {
                next
            };
            if row.activation != O::ActivationId
                || row.success_target != success
                || row.failure_target != failure
                || row.growth_component != (row.condition == OnGrowth).then_some(0)
            {
                return Err(error());
            }
            if let Some(kind) = row.cut {
                let (tag, before, after, _) = lanes(kind);
                if (row.subject.clone(), &row.payload0, &row.payload1) != (c(tag), &before, &after)
                {
                    return Err(error());
                }
            }
        }
    }

    let branch_rows = &control.template;
    check_vacancy(&branch_rows[4], predicate_slot)?;
    if branch_rows[5].subject != O::SelectedEdge
        || branch_rows[5].payload0 != bits(predicate_slot, 0)
        || branch_rows[5].payload1 != O::SelectedBlock
    {
        return Err(error());
    }
    for (row, selected, condition) in [
        (&branch_rows[6], branch.true_successor, OnBranchTrue),
        (&branch_rows[7], branch.false_successor, OnBranchFalse),
    ] {
        if row.kind != OpComplete
            || row.condition != condition
            || row.subject != O::WorkId
            || row.completion
                != Some(Completion {
                    disposition: CompletionDisposition::Control,
                    result_slot: None,
                    target: CompletionTarget::Fresh {
                        relationship: selected,
                    },
                })
            || row.payload0 != pack32(c(2), word(NO_OPERATION))
            || row.payload1 != pack32(O::NextWorkId, word(selected.operation))
        {
            return Err(error());
        }
    }
    for (row, child, tag, reason) in [
        (
            &branch_rows[3],
            branch.operand,
            3,
            SuspensionReason::Control,
        ),
        (
            &predicate.template[5],
            operands[0],
            1,
            SuspensionReason::Child,
        ),
        (
            &predicate.template[6],
            operands[1],
            1,
            SuspensionReason::Child,
        ),
    ] {
        if row.child != Some(child.operation as usize)
            || row.suspension_reason != Some(reason)
            || row.subject != O::WorkId
            || row.payload0 != pack32(O::ChildWorkId, word(child.operation))
            || row.payload1 != pack32(word(child.parent_operation), c(tag))
        {
            return Err(error());
        }
    }
    check_vacancy(&predicate.template[7], right_slot)?;
    check_vacancy(&predicate.template[8], left_slot)?;
    if left_slot == right_slot || predicate.template[11].payload0 != O::ComputedLow {
        return Err(error());
    }
    if header {
        if left.template[5].payload0 != c(1)
            || right.template[5].payload0 != bits(get(colors, 1)?, 1)
        {
            return Err(error());
        }
    } else {
        let next_slot = get(colors, 8)?;
        let copied = &left.template[5];
        if copied.source_slot != Some(next_slot)
            || copied.destination_slot != Some(left_slot)
            || copied.payload0 != pack32(O::SlotGeneration(next_slot), O::SlotGeneration(left_slot))
            || copied.payload1 != pack32(O::ActivationId, c(1))
            || right.template[5].payload0 != c(16)
        {
            return Err(error());
        }
    }
    for (op, fact, slot, nominal, kind, role, role_tag, parent, reserve_index, retained) in [
        (
            *predicate_op,
            predicate,
            predicate_slot,
            BOOL,
            SlotValueKind::Bool,
            SlotRole::ControlValue,
            9,
            *branch_op,
            10,
            None,
        ),
        (
            *left_op,
            left,
            left_slot,
            if header { RAW } else { 0 },
            SlotValueKind::Range,
            SlotRole::Expression,
            3,
            *predicate_op,
            4,
            Some(*right_op),
        ),
        (
            *right_op,
            right,
            right_slot,
            if header { 1 } else { RAW },
            SlotValueKind::Range,
            SlotRole::Expression,
            3,
            *predicate_op,
            4,
            None,
        ),
    ] {
        let [site] = fact.slots.as_slice() else {
            return Err(error());
        };
        let reserve = &fact.template[reserve_index];
        let publication = &fact.template[reserve_index + 1];
        let completed = &fact.template[reserve_index + 2];
        let normal = LifetimeExit {
            path: LifetimePath::Normal,
            operation: parent,
            kind: LifetimeExitKind::Vacant,
        };
        let retained = retained.map(|operation| LifetimeExit {
            path: LifetimePath::ConfiguredLimit,
            operation,
            kind: LifetimeExitKind::RetainedAtTerminal,
        });
        if site.operation != op
            || site.subject != op as u32
            || site.owner_function != COMPUTE
            || site.activation != ActivationSource::Current
            || site.generation != GenerationRule::NextForSemanticIdentity
            || site.color != slot
            || site.role != role
            || site.value_kind != kind
            || site.nominal_type != nominal
            || site.exits.len() != 1 + usize::from(retained.is_some())
            || site.exits[0] != normal
            || site.exits.get(1) != retained.as_ref()
            || reserve.destination_slot != Some(slot)
            || reserve.subject != c(u64::from(slot) | (1 << 16))
            || reserve.payload0 != triple(O::NextSlotGeneration(slot), c(role_tag), c(1))
            || reserve.payload1 != pack32(id(op), word(nominal))
            || publication.destination_slot != Some(slot)
            || (publication.kind == SlotWrite
                && (publication.subject != c(u64::from(slot) | (3 << 16))
                    || publication.payload1 != c(0)))
            || completed.condition != OnSuccess
            || completed.subject != O::WorkId
            || completed.payload0 != pack32(c(1), color(slot))
            || completed.payload1 != pack32(O::ParentWorkId, id(parent))
            || completed.completion
                != Some(Completion {
                    disposition: CompletionDisposition::Value,
                    result_slot: Some(slot),
                    target: CompletionTarget::ResumeParent {
                        parent_operation: parent as u32,
                    },
                })
        {
            return Err(error());
        }
    }
    Ok(())
}

fn check_suffixes(
    comparisons: &[Comparison; 2],
    proposed: &[LimitSuffix],
) -> Result<(), ExecutionError> {
    use CutKind::{ExpressionDepth as Depth, Fuel, LogicalStorage as Storage};
    let mut rows = proposed.iter();
    for Comparison {
        branch, operands, ..
    } in comparisons
    {
        type FailedCut = (usize, CutKind, Option<u16>);
        let branch_cuts: &[FailedCut] = &[(0, Fuel, None), (2, Storage, Some(0))];
        let predicate_cuts: &[FailedCut] = &[
            (0, Fuel, None),
            (2, Depth, None),
            (3, Storage, Some(0)),
            (4, Storage, None),
            (9, Storage, None),
        ];
        let leaf_cuts: &[FailedCut] = &[(0, Fuel, None), (2, Depth, None), (3, Storage, Some(0))];
        for (operation, parent, cuts) in [
            (
                branch.operation,
                branch.true_successor.parent_operation as usize,
                branch_cuts,
            ),
            (branch.condition, branch.operation, predicate_cuts),
            (operands[0].operation as usize, branch.condition, leaf_cuts),
            (operands[1].operation as usize, branch.condition, leaf_cuts),
        ] {
            for &(index, kind, ordinal) in cuts {
                let found = rows.next().ok_or_else(error)?;
                if found.operation != operation
                    || found.cut != kind
                    || found.cut_template_index != index
                    || found.storage_ordinal != ordinal
                {
                    return Err(error());
                }
                let (tag, before, after, primary) = lanes(kind);
                let [stop, leave, terminal] = found.steps.as_slice() else {
                    return Err(error());
                };
                if found.primary != primary
                    || stop.kind != LimitStop
                    || stop.cut != Some(kind)
                    || stop.activation != O::ActivationId
                    || stop.subject != c(tag)
                    || stop.payload0 != before
                    || stop.payload1 != after
                    || leave.kind != ActivationLeave
                    || leave.activation != c(0)
                    || leave.subject != O::ActivationId
                    || leave.payload0 != pack32(id(operation), id(parent))
                    || leave.payload1 != pack32(word(NO_OPERATION), c(3))
                    || terminal.kind != Terminal
                    || terminal.activation != O::ActivationId
                    || terminal.subject != word(primary)
                    || terminal.payload0 != O::CurrentFuel
                    || terminal.payload1 != O::StorageHighWater
                {
                    return Err(error());
                }
                for (offset, row) in found.steps.iter().enumerate() {
                    let success = if offset == 2 {
                        ExitTarget::LimitUnwind
                    } else {
                        ExitTarget::Continue(offset + 1)
                    };
                    if row.condition != OnFailure
                        || row.success_target != success
                        || row.failure_target != ExitTarget::LimitUnwind
                    {
                        return Err(error());
                    }
                }
            }
        }
    }
    if rows.next().is_some() {
        return Err(error());
    }
    Ok(())
}

pub(in crate::execution::native) fn propose(
    plan: &NativePlanV1<'_>,
    retained: &Contract<'_>,
    colors: &[Option<u16>; 40],
) -> Result<BranchOperations, ExecutionError> {
    let comparisons = source(plan, retained)?;
    check_geometry(plan, retained, &comparisons)?;
    let [a, b] = comparisons;
    let [a0, a1, a2, a3] = build(plan, a, colors)?;
    let [b0, b1, b2, b3] = build(plan, b, colors)?;
    let facts = [a0, a1, a2, a3, b0, b1, b2, b3];
    let suffixes = suffixes(&facts)?;
    check(comparisons, &facts, &suffixes, colors)?;
    Ok(BranchOperations { facts, suffixes })
}

fn check(
    comparisons: [Comparison; 2],
    facts: &[(usize, OperationFacts); 8],
    suffixes: &[LimitSuffix],
    colors: &[Option<u16>; 40],
) -> Result<(), ExecutionError> {
    for (comparison, facts) in comparisons.into_iter().zip(facts.chunks_exact(4)) {
        check_comparison(comparison, facts, colors)?;
    }
    check_suffixes(&comparisons, suffixes)
}

#[cfg(test)]
fn reject_controls(
    plan: &NativePlanV1<'_>,
    retained: &Contract<'_>,
    colors: &[Option<u16>; 40],
) -> Result<(), ExecutionError> {
    let original = propose(plan, retained, colors)?;
    let source = source(plan, retained)?;
    let rejected = |facts, suffixes| {
        check(source, facts, suffixes, colors)
            .is_err()
            .then_some(())
            .ok_or_else(error)
    };

    let mut facts = original.facts.clone();
    // Retain a valid false-condition event but try to queue the true successor.
    facts[0].1.template[7].completion = facts[0].1.template[6].completion;
    facts[0].1.template[7].payload1 = facts[0].1.template[6].payload1.clone();
    rejected(&facts, &original.suffixes)?;

    let mut facts = original.facts.clone();
    // Preserve the same retained State and source slot, but read x instead of left.
    facts[3].1.template[5].payload0 = bits(get(colors, 1)?, 0);
    rejected(&facts, &original.suffixes)?;

    let mut facts = original.facts.clone();
    // Preserve both operand rows and identities but reverse the ownership release.
    facts[1].1.template.swap(7, 8);
    finish_template(&mut facts[1].1.template);
    rejected(&facts, &original.suffixes)?;

    let mut facts = original.facts.clone();
    facts[6].1.slots[0].generation = GenerationRule::FirstForSemanticIdentity;
    rejected(&facts, &original.suffixes)?;

    let mut suffixes = original.suffixes.clone();
    suffixes[9].steps[1].payload0 = pack32(id(7), id(4));
    rejected(&original.facts, &suffixes)?;

    check(source, &original.facts, &original.suffixes, colors)
}

#[test]
fn compute_cl_m01_rejects_each_nonzero_branch_vacancy_payload() {
    use super::super::{admit, compute_loop_colors, fixture::Fixture};
    let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
    let root = fixture.executable().entry("compute").unwrap();
    let retained = admit::admit(&fixture, root).unwrap();
    let plan = super::lower(&fixture, &retained).unwrap();
    let colors = compute_loop_colors::colors(&plan, &retained).unwrap();
    let original = propose(&plan, &retained, &colors).unwrap();
    let comparisons = source(&plan, &retained).unwrap();
    for (operation, row) in [(0, 4), (1, 7), (1, 8), (4, 4), (5, 7), (5, 8)] {
        for high in [false, true] {
            let mut facts = original.facts.clone();
            let row = &mut facts[operation].1.template[row];
            let payload = if high {
                &mut row.payload1
            } else {
                &mut row.payload0
            };
            assert_eq!(*payload, c(0));
            *payload = c(1);
            assert_eq!(
                check(comparisons, &facts, &original.suffixes, &colors),
                Err(ExecutionError::integrity("N1 Branch vacancy encoding")),
            );
        }
    }
    check(comparisons, &original.facts, &original.suffixes, &colors).unwrap();
}

#[test]
fn compute_loop_branch_facts_reject_wrong_exit_operand_custody_and_stop() {
    use super::super::{admit, compute_loop_colors, fixture::Fixture};
    let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
    let root = fixture.executable().entry("compute").unwrap();
    let retained = admit::admit(&fixture, root).unwrap();
    let plan = super::lower(&fixture, &retained).unwrap();
    let colors = compute_loop_colors::colors(&plan, &retained).unwrap();
    let checked = propose(&plan, &retained, &colors).unwrap();
    assert_eq!(
        checked.facts.map(|(operation, _)| operation),
        [4, 5, 6, 7, 11, 12, 13, 14]
    );
    assert_eq!(checked.suffixes.len(), 26);
    reject_controls(&plan, &retained, &colors).unwrap();
}
