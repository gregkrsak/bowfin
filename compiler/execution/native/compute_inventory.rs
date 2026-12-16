//! Canonical original compute operation inventory and necessary EV2 prefix checks.
//! The source walk provides no storage suffix, dynamic identity, or plan seal.

use super::{
    plan::{
        CutKind, EventCondition, EventKind, EventOperand, ExitTarget, NativePlanV1, OperationFacts,
        PlanRole, TemplateStep,
    },
    validate,
};
use crate::{
    execution::{contract::Contract, ExecutionError},
    hir::{ExprKind, FunctionId, TypedExpr},
    mir::{Statement, Terminator},
};

// FC6 §2.4's closed admission ceilings. The retained compute Contract uses
// every one of these entries; the generic plan capacity is 64.
const OPERATION_COUNT: usize = 3 + 5 + 9 + 23;

#[derive(Clone, Copy)]
struct Prefix {
    role: PlanRole,
    depth: u8,
    operand_ordinal: u16,
    parent_arity: u16,
}

impl Prefix {
    fn non_operand(role: PlanRole) -> Self {
        Self {
            role,
            depth: 0,
            operand_ordinal: u16::MAX,
            parent_arity: 0,
        }
    }
}

fn source_error() -> ExecutionError {
    ExecutionError::integrity("N1 compute source operation inventory")
}

fn prefix_error() -> ExecutionError {
    ExecutionError::integrity("N1 compute EV2 common operation prefix")
}

struct Prefixes {
    rows: [Prefix; OPERATION_COUNT],
    next: usize,
}

impl Prefixes {
    fn add(&mut self, prefix: Prefix) -> Result<(), ExecutionError> {
        *self.rows.get_mut(self.next).ok_or_else(source_error)? = prefix;
        self.next += 1;
        Ok(())
    }

    fn expression(
        &mut self,
        value: &TypedExpr,
        depth: u8,
        operand_ordinal: u16,
        parent_arity: u16,
    ) -> Result<(), ExecutionError> {
        if depth > 4 {
            return Err(source_error());
        }
        self.add(Prefix {
            role: PlanRole::Expression,
            depth,
            operand_ordinal,
            parent_arity,
        })?;
        match &value.kind {
            ExprKind::RecordConstruct { fields, .. } if fields.len() == 2 => {
                self.expression(&fields[0].value, depth + 1, 0, 2)?;
                self.expression(&fields[1].value, depth + 1, 1, 2)?;
            }
            ExprKind::Call { arguments, .. } => match arguments.as_slice() {
                [] => (),
                [argument] => self.expression(argument, depth + 1, 0, 1)?,
                _ => return Err(source_error()),
            },
            ExprKind::Binary { left, right, .. } => {
                self.expression(left, depth + 1, 0, 2)?;
                self.expression(right, depth + 1, 1, 2)?;
            }
            ExprKind::IntegerLiteral(_)
            | ExprKind::FormedRangeLiteral(_)
            | ExprKind::Parameter(_)
            | ExprKind::Local(_)
            | ExprKind::CopyFieldRead { .. } => (),
            _ => return Err(source_error()),
        }
        Ok(())
    }
}

fn source_prefixes(contract: &Contract<'_>) -> Result<[Prefix; OPERATION_COUNT], ExecutionError> {
    if contract.functions() != [FunctionId(2), FunctionId(0), FunctionId(1)]
        || contract.functions().len() + contract.sites().len() != OPERATION_COUNT
    {
        return Err(source_error());
    }
    let mut prefixes = Prefixes {
        rows: [Prefix::non_operand(PlanRole::Entry); OPERATION_COUNT],
        next: 0,
    };
    for &function in contract.functions() {
        prefixes.add(Prefix::non_operand(PlanRole::Entry))?;
        let definition = contract.executable.function(function)?;
        for (_, block) in definition.blocks() {
            for statement in block.statements() {
                let value = match statement {
                    Statement::Let { initializer, .. } => initializer,
                    Statement::CopyFieldAssign { value, .. } => value,
                    _ => return Err(source_error()),
                };
                prefixes.add(Prefix::non_operand(PlanRole::Statement))?;
                prefixes.expression(value, 1, 0, 1)?;
            }
            prefixes.add(Prefix::non_operand(PlanRole::Terminator))?;
            match block.terminator() {
                Terminator::Goto { .. } => (),
                Terminator::Branch { condition, .. } => prefixes.expression(condition, 1, 0, 1)?,
                Terminator::Return { value } => prefixes.expression(value, 1, 0, 1)?,
                _ => return Err(source_error()),
            }
        }
    }
    if prefixes.next != OPERATION_COUNT {
        return Err(source_error());
    }
    Ok(prefixes.rows)
}

fn plain_prefix_row(
    row: &TemplateStep,
    kind: EventKind,
    cut: Option<CutKind>,
    activation: &EventOperand,
    next: usize,
    on_failure: ExitTarget,
) -> bool {
    row.kind == kind
        && row.cut == cut
        && row.condition == EventCondition::Always
        && &row.activation == activation
        && row.success_target == ExitTarget::Continue(next)
        && row.failure_target == on_failure
        && row.child.is_none()
        && row.suspension_reason.is_none()
        && row.completion.is_none()
        && row.source_slot.is_none()
        && row.destination_slot.is_none()
        && row.transfer.is_none()
        && row.slot_action.is_none()
        && row.growth_component.is_none()
        && row.mask_before == 0
        && row.mask_after == 0
        && row.detail == 0
}

fn check_prefix(
    expected: Prefix,
    facts: &OperationFacts,
    fuel: u64,
    activation: &EventOperand,
) -> Result<(), ExecutionError> {
    use EventOperand as O;

    if u64::from(facts.fuel_charge) != fuel
        || facts.structural_depth != expected.depth
        || facts.template.len() > super::carrier::EVENT_CAPACITY
    {
        return Err(prefix_error());
    }
    let [fuel_row, reached, rest @ ..] = facts.template.as_slice() else {
        return Err(prefix_error());
    };
    let fuel_matches = plain_prefix_row(
        fuel_row,
        EventKind::Cut,
        Some(CutKind::Fuel),
        activation,
        1,
        ExitTarget::Continue(1),
    ) && fuel_row.subject == O::Constant(1)
        && fuel_row.payload0 == O::CurrentFuel
        && fuel_row.payload1 == O::AttemptedFuel;
    let reached_matches = plain_prefix_row(
        reached,
        EventKind::OpReached,
        None,
        activation,
        2,
        ExitTarget::LimitUnwind,
    ) && reached.subject == O::WorkId
        && matches!(&reached.payload0, O::Pack32_16_16(parent, ordinal, arity)
            if **parent == O::ParentWorkId
                && **ordinal == O::Constant(u64::from(expected.operand_ordinal))
                && **arity == O::Constant(u64::from(expected.parent_arity)))
        && matches!(&reached.payload1, O::Pack32(continuation, producer)
            if **continuation == O::ContinuationOperation && **producer == O::ProducerOperation);
    if !fuel_matches || !reached_matches {
        return Err(prefix_error());
    }

    let depth = match expected.role {
        PlanRole::Entry => Some((CutKind::CallDepth, 2, O::PriorCallDepth, O::CallDepth)),
        PlanRole::Expression => Some((
            CutKind::ExpressionDepth,
            3,
            O::PriorExpressionDepth,
            O::ExpressionDepth,
        )),
        PlanRole::Statement | PlanRole::Terminator => None,
    };
    let remaining = if let Some((cut, subject, before, after)) = depth {
        let [row, remaining @ ..] = rest else {
            return Err(prefix_error());
        };
        if !plain_prefix_row(
            row,
            EventKind::Cut,
            Some(cut),
            activation,
            3,
            ExitTarget::LimitUnwind,
        ) || row.subject != O::Constant(subject)
            || row.payload0 != before
            || row.payload1 != after
        {
            return Err(prefix_error());
        }
        remaining
    } else {
        rest
    };
    if remaining.iter().any(|row| {
        row.kind == EventKind::OpReached
            || matches!(
                row.cut,
                Some(CutKind::Fuel | CutKind::CallDepth | CutKind::ExpressionDepth)
            )
    }) {
        return Err(prefix_error());
    }
    Ok(())
}

/// Validate original operation correspondence and FA3 static relationships
/// before checking each available candidate template's common prefix. The
/// retained MIR derives expected charges, depth and written operand ordinals
/// even at operations with no installed template. Absence remains the gate's
/// separate obligation.
pub(super) fn check(
    plan: &NativePlanV1<'_>,
    retained: &Contract<'_>,
) -> Result<(), ExecutionError> {
    use EventOperand as O;

    validate::structural_approval(plan, retained, FunctionId(2))?;
    validate::relationships(plan)?;
    validate::edges(plan)?;
    let prefixes = source_prefixes(retained)?;
    let fuel = retained.schema().fuel_unit();
    if plan.operations.len() != prefixes.len()
        || plan.relationships.len() != 42
        || plan.edges.len() != 8
    {
        return Err(source_error());
    }
    for ((index, operation), expected) in plan.operations.iter().enumerate().zip(prefixes) {
        if operation.role != expected.role {
            return Err(source_error());
        }
        if let Some(facts) = plan.operation_facts_at(index, 1) {
            let activation = match expected.role {
                PlanRole::Entry if operation.function == plan.root => O::Constant(0),
                PlanRole::Entry => O::ParentActivationId,
                _ => O::ActivationId,
            };
            check_prefix(expected, facts, fuel, &activation)?;
            if plan
                .next_let_qualification()
                .is_some_and(|(operation, ..)| operation == index)
            {
                let reused = plan.operation_facts_at(index, 2).ok_or_else(prefix_error)?;
                check_prefix(expected, reused, fuel, &activation)?;
            }
        }
    }
    Ok(())
}

#[test]
fn compute_evidence_slice_inventory_rejects_source_and_common_prefix_substitutions() {
    use super::{admit, fixture::Fixture, plan};

    let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
    let root = fixture.executable().entry("compute").unwrap();
    let retained = admit::admit(&fixture, root).unwrap();
    let mut candidate = plan::lower(&fixture, &retained).unwrap();
    plan::populate_compute_root_entry(&mut candidate).unwrap();
    check(&candidate, &retained).unwrap();
    let prefixes = source_prefixes(&retained).unwrap();
    assert_eq!(retained.sites().len(), 37);
    assert_eq!(
        [
            PlanRole::Entry,
            PlanRole::Statement,
            PlanRole::Terminator,
            PlanRole::Expression
        ]
        .map(|role| prefixes.iter().filter(|row| row.role == role).count()),
        [3, 5, 9, 23]
    );

    eprintln!("compute source inventory begin");
    eprintln!("operation\tfunction\tblock\tstatement\trole\tcontract_site\torigin_kind\tstart\tend\ttype\tdepth\toperand_ordinal\tparent_arity");
    for (index, (operation, prefix)) in candidate.operations.iter().zip(prefixes).enumerate() {
        eprintln!(
            "{index}\t{}\t{}\t{}\t{:?}\t{:?}\t{:?}\t{}\t{}\t{:?}\t{}\t{}\t{}",
            operation.function.0,
            operation.block.0,
            operation.statement,
            operation.role,
            operation.contract_site,
            operation.origin_kind,
            operation.origin.start,
            operation.origin.end,
            operation.expression.as_ref().map(|value| value.ty),
            prefix.depth,
            prefix.operand_ordinal,
            prefix.parent_arity
        );
    }
    eprintln!("compute source inventory end");
    eprintln!("compute source relationships begin");
    eprintln!(
        "operation\tparent\toperand_ordinal\tparent_arity\tcontinuation\tproducer\tselected_target"
    );
    for row in &candidate.relationships {
        eprintln!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{:?}",
            row.operation,
            row.parent_operation,
            row.operand_ordinal,
            row.parent_operand_arity,
            row.continuation_operation,
            row.producer_operation,
            row.selected_target
        );
    }
    eprintln!("compute source relationships end");

    let initial_call = candidate.operations[1].children[0];
    let callee_relation = candidate
        .relationships
        .iter()
        .position(|row| row.producer_operation as usize == initial_call)
        .unwrap();
    let original = candidate.relationships[callee_relation];
    candidate.relationships[callee_relation].operand_ordinal = 0;
    assert_eq!(
        check(&candidate, &retained).unwrap_err(),
        ExecutionError::integrity("N1 plan correspondence")
    );
    candidate.relationships[callee_relation] = original;
    check(&candidate, &retained).unwrap();

    let seed_build = candidate
        .operations
        .iter()
        .position(|operation| {
            matches!(
                operation.expression.as_ref().map(|expr| &expr.kind),
                Some(ExprKind::RecordConstruct { .. })
            )
        })
        .unwrap();
    candidate.operations[seed_build].children.swap(0, 1);
    assert_eq!(
        check(&candidate, &retained).unwrap_err(),
        ExecutionError::integrity("N1 plan correspondence")
    );
    candidate.operations[seed_build].children.swap(0, 1);
    check(&candidate, &retained).unwrap();

    let backedge = candidate
        .edges
        .iter()
        .find(|edge| edge.source.0 > edge.target.0)
        .unwrap();
    let producer = candidate
        .operations
        .iter()
        .position(|operation| {
            operation.function == root
                && operation.block == backedge.source
                && operation.role == PlanRole::Terminator
        })
        .unwrap();
    let next = candidate
        .relationships
        .iter()
        .position(|row| {
            row.producer_operation as usize == producer
                && row.selected_target == Some(backedge.target)
        })
        .unwrap();
    let original = candidate.relationships[next];
    candidate.relationships[next].producer_operation = original.parent_operation;
    assert_eq!(
        check(&candidate, &retained).unwrap_err(),
        ExecutionError::integrity("N1 plan correspondence")
    );
    candidate.relationships[next] = original;

    let shape = super::compute_plan::structure(&candidate).unwrap();
    let owned_operand = candidate.operations[shape.root_return].children[0];
    let value = candidate.operations[owned_operand]
        .expression
        .as_mut()
        .unwrap();
    assert!(matches!(
        value.kind,
        ExprKind::Local(crate::hir::LocalId(0))
    ));
    value.kind = ExprKind::Local(crate::hir::LocalId(1));
    assert_eq!(
        check(&candidate, &retained).unwrap_err(),
        ExecutionError::integrity("N1 plan correspondence")
    );
    candidate.operations[owned_operand]
        .expression
        .as_mut()
        .unwrap()
        .kind = ExprKind::Local(crate::hir::LocalId(0));

    let facts = candidate.operations[0].facts.as_mut().unwrap();
    let original = facts.template[0].failure_target;
    facts.template[0].failure_target = ExitTarget::LimitUnwind;
    assert_eq!(check(&candidate, &retained).unwrap_err(), prefix_error());
    candidate.operations[0].facts.as_mut().unwrap().template[0].failure_target = original;
    check(&candidate, &retained).unwrap();
}
