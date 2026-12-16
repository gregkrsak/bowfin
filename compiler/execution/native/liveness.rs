//! Deterministic N1 slot coloring primitive. A graph supplied here is not
//! evidence of liveness: it must first be independently derived from original
//! approved MIR, including every admitted path and control variant.

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct ValueSite {
    pub(super) operation: u32,
    pub(super) within_operation: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SiteRole {
    Parameter,
    Local,
    Expression,
    RecordBuild,
    ControlValue,
    CallArgument,
    CallResult,
    ReturnDelivery,
    TrapOperand,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Site {
    pub(super) key: ValueSite,
    pub(super) role: SiteRole,
    pub(super) subject: u32,
}

/// Check one necessary FA7 interference pair from the retained wide-seed
/// call and its original-MIR Return operand. A successful literal generation
/// inside the nonroot activation overlaps its caller's static result hold,
/// which persists until the Return-owned result reserve. This is a static
/// source witness, not proof of a dynamic execution or complete history.
///
/// Only the two named sites are independently identified here. Other sites,
/// all other pairs, stops, lowest-free coloring, sixteen-row fit, full plan
/// validation and the complete work/storage budget remain separate duties.
/// Prerequisite original-MIR and relation walks are not yet metered.
pub(super) fn validate_wide_seed_hold_literal_pair(
    plan: &super::plan::NativePlanV1<'_>,
    retained: &super::super::contract::Contract<'_>,
    sites: &[Site],
    edges: &[(u16, u16)],
) -> Result<(), ()> {
    use super::plan::PlanRole;
    use crate::hir::{ExprKind, ExprType, RangeTypeId};
    use crate::mir::Terminator;
    if plan.root.0 != 6 {
        return Err(());
    }
    super::validate::structural_approval(plan, retained, plan.root).map_err(|_| ())?;
    if sites.len() != 6
        || edges.len() > 15
        || sites.windows(2).any(|pair| pair[0].key >= pair[1].key)
        || edges.windows(2).any(|pair| pair[0] >= pair[1])
        || edges
            .iter()
            .any(|&(left, right)| left >= right || usize::from(right) >= sites.len())
    {
        return Err(());
    }
    let mut calls = plan.operations.iter().enumerate().filter(|(_, operation)|
        operation.function == plan.root && operation.role == PlanRole::Expression
            && matches!(operation.expression.as_ref().map(|value| &value.kind),
                Some(ExprKind::Call { function, arguments }) if function.0 == 5 && arguments.is_empty()));
    let call = calls.next().ok_or(())?.0;
    if calls.next().is_some() {
        return Err(());
    }
    let hold = super::validate::derive_hold_static_association(plan, call).map_err(|_| ())?;
    if hold.caller != plan.root || hold.callee.0 != 5 || hold.arguments != 0 {
        return Err(());
    }
    let ret = plan
        .operations
        .get(usize::try_from(hold.return_operation).map_err(|_| ())?)
        .ok_or(())?;
    let [literal] = ret.children.as_slice() else {
        return Err(());
    };
    let literal_op = plan.operations.get(*literal).ok_or(())?;
    let value = literal_op.expression.as_ref().ok_or(())?;
    let function = plan.executable.function(hold.callee).map_err(|_| ())?;
    if ret.function != hold.callee
        || ret.role != PlanRole::Terminator
        || literal_op.function != hold.callee
        || literal_op.role != PlanRole::Expression
        || value.ty != ExprType::Range(RangeTypeId(2))
        || !matches!(&value.kind, ExprKind::FormedRangeLiteral(n) if *n == i64::MIN)
        || !matches!(function.block(ret.block).terminator(), Terminator::Return { value: original } if original == value)
    {
        return Err(());
    }
    let index = |operation: usize, role: SiteRole| -> Result<u16, ()> {
        let id = u32::try_from(operation).map_err(|_| ())?;
        let mut matches = sites.iter().enumerate().filter(|(_, site)| {
            site.key.operation == id
                && site.key.within_operation == 0
                && site.role == role
                && site.subject == id
        });
        let first = matches.next().ok_or(())?.0;
        if matches.next().is_some() {
            return Err(());
        }
        u16::try_from(first).map_err(|_| ())
    };
    let result = index(call, SiteRole::CallResult)?;
    let operand = index(*literal, SiteRole::Expression)?;
    if result == operand
        || edges
            .binary_search(&(result.min(operand), result.max(operand)))
            .is_err()
    {
        return Err(());
    }
    Ok(())
}

/// Check one further necessary wide interference pair directly from the
/// retained MIR: if the right literal publishes, its generation coexists with
/// the completed left CallResult generation before the eager Binary consumes
/// them. The earlier nonroot static hold has already converted to that actual
/// call-result generation; this is not a second hold or a carrier observation.
/// The 951 failure prefix does not publish the right value. This check does
/// not prove either prefix was executed, graph completeness, trap/delivery
/// lifetimes, colors, sixteen-row fit, or a plan seal. Its source walks and
/// pair lookup remain outside the complete shared validation budget.
pub(super) fn validate_wide_eager_operand_pair(
    plan: &super::plan::NativePlanV1<'_>,
    retained: &super::super::contract::Contract<'_>,
    sites: &[Site],
    edges: &[(u16, u16)],
) -> Result<(), ()> {
    use super::plan::PlanRole;
    use crate::{
        ast::BinaryOp,
        hir::{ExprKind, ExprType, RangeTypeId},
        mir::Terminator,
    };
    if plan.root.0 != 6 {
        return Err(());
    }
    super::validate::structural_approval(plan, retained, plan.root).map_err(|_| ())?;
    super::validate::relationships(plan).map_err(|_| ())?;
    super::validate::edges(plan).map_err(|_| ())?;
    if sites.len() != 6
        || edges.len() > 15
        || sites.windows(2).any(|pair| pair[0].key >= pair[1].key)
        || edges.windows(2).any(|pair| pair[0] >= pair[1])
        || edges
            .iter()
            .any(|&(a, b)| a >= b || usize::from(b) >= sites.len())
    {
        return Err(());
    }
    let root = plan.executable.function(plan.root).map_err(|_| ())?;
    let mut returns = plan
        .operations
        .iter()
        .enumerate()
        .filter(|(_, op)| op.function == plan.root && op.role == PlanRole::Terminator);
    let (return_id, ret) = returns.next().ok_or(())?;
    if returns.next().is_some() {
        return Err(());
    }
    let Terminator::Return { value: original } = root.block(ret.block).terminator() else {
        return Err(());
    };
    let [binary] = ret.children.as_slice() else {
        return Err(());
    };
    let binary_op = plan.operations.get(*binary).ok_or(())?;
    let expression = binary_op.expression.as_ref().ok_or(())?;
    let ExprKind::Binary {
        op: BinaryOp::Subtract,
        left,
        right,
    } = &original.kind
    else {
        return Err(());
    };
    if expression != original
        || expression.ty != ExprType::Range(RangeTypeId(2))
        || binary_op.function != plan.root
        || binary_op.role != PlanRole::Expression
    {
        return Err(());
    }
    let [call, literal] = binary_op.children.as_slice() else {
        return Err(());
    };
    if !matches!(&left.kind, ExprKind::Call { function, arguments } if function.0 == 5 && arguments.is_empty())
        || !matches!(&right.kind, ExprKind::IntegerLiteral(1))
        || plan
            .operations
            .get(*call)
            .and_then(|op| op.expression.as_ref())
            != Some(left.as_ref())
        || plan
            .operations
            .get(*literal)
            .and_then(|op| op.expression.as_ref())
            != Some(right.as_ref())
        || plan
            .operations
            .get(return_id)
            .ok_or(())?
            .children
            .as_slice()
            != [*binary]
    {
        return Err(());
    }
    let hold = super::validate::derive_hold_static_association(plan, *call).map_err(|_| ())?;
    if hold.caller != plan.root || hold.callee.0 != 5 || hold.arguments != 0 {
        return Err(());
    }
    let index = |operation: usize, role: SiteRole| -> Result<u16, ()> {
        let id = u32::try_from(operation).map_err(|_| ())?;
        let mut matches = sites.iter().enumerate().filter(|(_, site)| {
            site.key.operation == id
                && site.key.within_operation == 0
                && site.role == role
                && site.subject == id
        });
        let first = matches.next().ok_or(())?.0;
        if matches.next().is_some() {
            return Err(());
        }
        u16::try_from(first).map_err(|_| ())
    };
    let left_site = index(*call, SiteRole::CallResult)?;
    let right_site = index(*literal, SiteRole::Expression)?;
    if left_site == right_site
        || edges
            .binary_search(&(left_site.min(right_site), left_site.max(right_site)))
            .is_err()
    {
        return Err(());
    }
    Ok(())
}

/// Enumerate the short root's original-MIR static sites, including its
/// structurally admitted but normally skipped RHS and step range-trap site.
/// Enumeration alone proves no interferences, colors, dynamic generations or
/// event schedule and cannot grant emission authority.
pub(super) fn short_sites(plan: &super::plan::NativePlanV1<'_>) -> Result<Vec<Site>, ()> {
    use super::plan::PlanRole;
    use crate::{ast::BinaryOp, hir::ExprKind};
    super::validate::structural(plan).map_err(|_| ())?;
    if plan.root.0 != 4 {
        return Err(());
    }
    let mut sites = Vec::new();
    sites.try_reserve_exact(12).map_err(|_| ())?;
    for (index, operation) in plan.operations.iter().enumerate() {
        let id = u32::try_from(index).map_err(|_| ())?;
        let mut insert = |within_operation, role, subject| -> Result<(), ()> {
            if sites.len() >= 12 {
                return Err(());
            }
            sites.push(Site {
                key: ValueSite {
                    operation: id,
                    within_operation,
                },
                role,
                subject,
            });
            Ok(())
        };
        match operation.role {
            PlanRole::Entry if operation.function.0 == 1 => insert(0, SiteRole::Parameter, 0)?,
            PlanRole::Terminator if operation.function.0 == 4 => {
                insert(0, SiteRole::ReturnDelivery, id)?
            }
            PlanRole::Expression => {
                let expression = operation.expression.as_ref().ok_or(())?;
                let mut parents = plan
                    .operations
                    .iter()
                    .filter(|parent| parent.children.contains(&index));
                let parent = parents.next().ok_or(())?;
                if parents.next().is_some() {
                    return Err(());
                }
                let role = if matches!(&expression.kind, ExprKind::Call { .. }) {
                    SiteRole::CallResult
                } else if matches!(
                    parent.expression.as_ref().map(|e| &e.kind),
                    Some(ExprKind::Binary {
                        op: BinaryOp::And,
                        ..
                    })
                ) && parent.children.first() == Some(&index)
                {
                    SiteRole::ControlValue
                } else if matches!(
                    parent.expression.as_ref().map(|e| &e.kind),
                    Some(ExprKind::Call { .. })
                ) {
                    SiteRole::CallArgument
                } else {
                    SiteRole::Expression
                };
                insert(0, role, id)?;
                if operation.function.0 == 1
                    && matches!(
                        &expression.kind,
                        ExprKind::Binary {
                            op: BinaryOp::Subtract,
                            ..
                        }
                    )
                {
                    insert(1, SiteRole::TrapOperand, id)?;
                }
            }
            _ => (),
        }
    }
    if sites.len() != 12 || sites.windows(2).any(|pair| pair[0].key >= pair[1].key) {
        return Err(());
    }
    Ok(sites)
}

/// Derive the short root's two currently modeled lifetime paths: ordinary
/// false short circuit, and the specified unlawful-RHS control ending in the
/// step range trap. This is a partial graph only; a complete plan validator
/// must independently establish all required paths, slot transitions and
/// terminal chains before it can accept these proposed edges or colors.
pub(super) fn short_partial_interference(
    plan: &super::plan::NativePlanV1<'_>,
) -> Result<(Vec<Site>, Vec<(u16, u16)>), ()> {
    use crate::{ast::BinaryOp, hir::ExprKind};
    let sites = short_sites(plan)?;
    let unique_role = |role| -> Result<usize, ()> {
        let mut matches = sites
            .iter()
            .enumerate()
            .filter(|(_, site)| site.role == role);
        let first = matches.next().ok_or(())?.0;
        if matches.next().is_some() {
            return Err(());
        }
        Ok(first)
    };
    let role_for_operation = |operation: usize, role: SiteRole| -> Result<usize, ()> {
        let mut matches = sites
            .iter()
            .enumerate()
            .filter(|(_, site)| site.key.operation as usize == operation && site.role == role);
        let first = matches.next().ok_or(())?.0;
        if matches.next().is_some() {
            return Err(());
        }
        Ok(first)
    };
    let delivery = unique_role(SiteRole::ReturnDelivery)?;
    let control = unique_role(SiteRole::ControlValue)?;
    let argument = unique_role(SiteRole::CallArgument)?;
    let call_result = unique_role(SiteRole::CallResult)?;
    let parameter = unique_role(SiteRole::Parameter)?;
    let trap = unique_role(SiteRole::TrapOperand)?;
    let mut and_ops = plan.operations.iter().enumerate().filter(|(_, op)| {
        op.function.0 == 4
            && matches!(
                op.expression.as_ref().map(|e| &e.kind),
                Some(ExprKind::Binary {
                    op: BinaryOp::And,
                    ..
                })
            )
    });
    let and_operation = and_ops.next().ok_or(())?.0;
    if and_ops.next().is_some() {
        return Err(());
    }
    let and_value = role_for_operation(and_operation, SiteRole::Expression)?;
    let and_node = plan.operations.get(and_operation).ok_or(())?;
    let equality_operation = *and_node.children.get(1).ok_or(())?;
    let equality_node = plan.operations.get(equality_operation).ok_or(())?;
    if !matches!(
        equality_node.expression.as_ref().map(|expr| &expr.kind),
        Some(ExprKind::Binary {
            op: BinaryOp::Equal,
            ..
        })
    ) || equality_node.children.len() != 2
    {
        return Err(());
    }
    let equality_value = role_for_operation(equality_operation, SiteRole::Expression)?;
    let zero_value = role_for_operation(equality_node.children[1], SiteRole::Expression)?;
    let trap_operation = sites[trap].key.operation as usize;
    let trap_node = plan.operations.get(trap_operation).ok_or(())?;
    let binary_result = role_for_operation(trap_operation, SiteRole::Expression)?;
    let expression = trap_node.expression.as_ref().ok_or(())?;
    let ExprKind::Binary {
        op: BinaryOp::Subtract,
        left,
        right,
    } = &expression.kind
    else {
        return Err(());
    };
    if !matches!(&left.kind, ExprKind::Parameter(id) if id.0 == 0) || trap_node.children.len() != 2
    {
        return Err(());
    }
    let ExprKind::IntegerLiteral(rhs) = &right.kind else {
        return Err(());
    };
    let arg_expr = plan
        .operations
        .get(sites[argument].key.operation as usize)
        .and_then(|op| op.expression.as_ref())
        .ok_or(())?;
    let ExprKind::FormedRangeLiteral(lhs) = &arg_expr.kind else {
        return Err(());
    };
    let computed = i128::from(*lhs).checked_sub(i128::from(*rhs)).ok_or(())?;
    let range = &plan.fixture.executable().program.ranges[0];
    if computed >= i128::from(range.min) && computed <= i128::from(range.max) {
        return Err(());
    }
    let left_value = role_for_operation(trap_node.children[0], SiteRole::Expression)?;
    let right_value = role_for_operation(trap_node.children[1], SiteRole::Expression)?;
    let mut active = [false; 12];
    let mut edges = Vec::<(u16, u16)>::new();
    // Twelve sites have at most 12*11/2 distinct unordered edges.
    edges.try_reserve_exact(66).map_err(|_| ())?;
    fn start(active: &mut [bool], edges: &mut Vec<(u16, u16)>, site: usize) -> Result<(), ()> {
        if *active.get(site).ok_or(())? {
            return Err(());
        }
        for (other, live) in active.iter().enumerate() {
            if *live {
                let a = u16::try_from(site.min(other)).map_err(|_| ())?;
                let b = u16::try_from(site.max(other)).map_err(|_| ())?;
                match edges.binary_search(&(a, b)) {
                    Ok(_) => (),
                    Err(index) if edges.len() < 66 => edges.insert(index, (a, b)),
                    Err(_) => return Err(()),
                }
            }
        }
        active[site] = true;
        Ok(())
    }
    fn finish(active: &mut [bool], site: usize) -> Result<(), ()> {
        let value = active.get_mut(site).ok_or(())?;
        if !*value {
            return Err(());
        }
        *value = false;
        Ok(())
    }
    // Normal false branch: vacate the short-circuit input before reserving its
    // result, then overlap that result with the root delivery destination.
    start(&mut active, &mut edges, control)?;
    finish(&mut active, control)?;
    start(&mut active, &mut edges, and_value)?;
    start(&mut active, &mut edges, delivery)?;
    finish(&mut active, and_value)?;
    finish(&mut active, delivery)?;
    // The explicit fault control starts the RHS; the original step operation
    // traps after its two operands and trap operand coexist with its parameter.
    start(&mut active, &mut edges, control)?;
    finish(&mut active, control)?;
    // The call reserves a physical color for its eventual result while the
    // callee runs. This graph interval is not itself a SLOT_WRITE or a
    // carrier generation: EV2 assigns their reservation/publication to the
    // successful callee Return. The forced callee traps before that Return.
    start(&mut active, &mut edges, argument)?;
    start(&mut active, &mut edges, call_result)?;
    start(&mut active, &mut edges, parameter)?;
    finish(&mut active, argument)?;
    start(&mut active, &mut edges, left_value)?;
    start(&mut active, &mut edges, right_value)?;
    start(&mut active, &mut edges, trap)?;
    finish(&mut active, left_value)?;
    finish(&mut active, right_value)?;
    // End analysis at terminal; these two calls close graph intervals only.
    // They do not describe VACATE events: the trap operand and parameter
    // remain in retained terminal state. Closing call_result here ends only
    // the color interval; no carrier call-result generation was published.
    finish(&mut active, trap)?;
    finish(&mut active, parameter)?;
    finish(&mut active, call_result)?;
    // Preserve the original Step success branch's physical-slot obligations
    // too: Return reserves a distinct call-result destination while the
    // parameter and computed source remain live, then transfers and retires
    // them. The fixed short fault input itself traps; this is liveness for
    // faithful generated code, not a claimed reachable workload outcome.
    start(&mut active, &mut edges, call_result)?;
    start(&mut active, &mut edges, parameter)?;
    start(&mut active, &mut edges, binary_result)?;
    finish(&mut active, binary_result)?;
    finish(&mut active, parameter)?;
    finish(&mut active, call_result)?;
    // If the original equality code receives a successful call result,
    // preserve its source/destination overlap through the outer And as well.
    // The fixed forced-RHS input traps first; this does not claim a new row.
    start(&mut active, &mut edges, call_result)?;
    start(&mut active, &mut edges, zero_value)?;
    finish(&mut active, call_result)?;
    finish(&mut active, zero_value)?;
    start(&mut active, &mut edges, equality_value)?;
    start(&mut active, &mut edges, and_value)?;
    finish(&mut active, equality_value)?;
    finish(&mut active, and_value)?;
    Ok((sites, edges))
}

/// Check the proposed graph for the two modeled short paths using direct
/// pairwise interference rules, independently of the lifetime-start builder.
/// This remains a partial check, not the required complete N1 plan validator.
pub(super) fn validate_short_partial(
    plan: &super::plan::NativePlanV1<'_>,
    sites: &[Site],
    edges: &[(u16, u16)],
    colors: &[u16],
) -> Result<(), ()> {
    use crate::{ast::BinaryOp, hir::ExprKind};
    if short_sites(plan)?.as_slice() != sites || sites.len() != colors.len() {
        return Err(());
    }
    let unique = |role| -> Result<usize, ()> {
        let mut found = sites
            .iter()
            .enumerate()
            .filter(|(_, site)| site.role == role);
        let index = found.next().ok_or(())?.0;
        if found.next().is_some() {
            return Err(());
        }
        Ok(index)
    };
    let delivery = unique(SiteRole::ReturnDelivery)?;
    let argument = unique(SiteRole::CallArgument)?;
    let call_result = unique(SiteRole::CallResult)?;
    let parameter = unique(SiteRole::Parameter)?;
    let trap = unique(SiteRole::TrapOperand)?;
    let mut and_nodes = plan.operations.iter().enumerate().filter(|(_, op)| {
        op.function.0 == 4
            && matches!(
                op.expression.as_ref().map(|e| &e.kind),
                Some(ExprKind::Binary {
                    op: BinaryOp::And,
                    ..
                })
            )
    });
    let and_id = and_nodes.next().ok_or(())?.0;
    if and_nodes.next().is_some() {
        return Err(());
    }
    let and = sites
        .iter()
        .position(|site| site.key.operation as usize == and_id && site.role == SiteRole::Expression)
        .ok_or(())?;
    let and_node = plan.operations.get(and_id).ok_or(())?;
    let equality_id = *and_node.children.get(1).ok_or(())?;
    let equality_node = plan.operations.get(equality_id).ok_or(())?;
    if !matches!(
        equality_node.expression.as_ref().map(|expr| &expr.kind),
        Some(ExprKind::Binary {
            op: BinaryOp::Equal,
            ..
        })
    ) || equality_node.children.len() != 2
    {
        return Err(());
    }
    let equality = sites
        .iter()
        .position(|site| {
            site.key.operation as usize == equality_id && site.role == SiteRole::Expression
        })
        .ok_or(())?;
    let zero = sites
        .iter()
        .position(|site| {
            site.key.operation as usize == equality_node.children[1]
                && site.role == SiteRole::Expression
        })
        .ok_or(())?;
    let trap_id = sites[trap].key.operation as usize;
    let binary_result = sites
        .iter()
        .position(|site| {
            site.key.operation as usize == trap_id && site.role == SiteRole::Expression
        })
        .ok_or(())?;
    let children = &plan.operations.get(trap_id).ok_or(())?.children;
    if children.len() != 2 {
        return Err(());
    }
    let mut operands = [0usize; 2];
    for (output, child) in operands.iter_mut().zip(children) {
        *output = sites
            .iter()
            .position(|site| {
                site.key.operation as usize == *child && site.role == SiteRole::Expression
            })
            .ok_or(())?;
    }
    let mut expected = Vec::new();
    expected.try_reserve_exact(66).map_err(|_| ())?;
    for left in 0..sites.len() {
        for right in left + 1..sites.len() {
            let pair = [left, right];
            let same_pair = |a: usize, b: usize| pair == [a.min(b), a.max(b)];
            let nested = [parameter, call_result, trap, operands[0], operands[1]];
            let interference = same_pair(delivery, and)
                || same_pair(argument, parameter)
                || same_pair(argument, call_result)
                || same_pair(binary_result, parameter)
                || same_pair(binary_result, call_result)
                || same_pair(call_result, zero)
                || same_pair(equality, and)
                || (nested.contains(&left) && nested.contains(&right));
            if interference {
                expected.push((
                    u16::try_from(left).map_err(|_| ())?,
                    u16::try_from(right).map_err(|_| ())?,
                ));
            }
        }
    }
    if expected != edges {
        return Err(());
    }
    // Verify the lowest-free-color rule independently of the producer's
    // greedy color() implementation. Every chosen color must avoid all prior
    // adjacent sites, and each lower color must be occupied by such a site.
    for (index, &chosen) in colors.iter().enumerate() {
        if chosen >= 16 {
            return Err(());
        }
        let adjacent_color = |color: u16| -> bool {
            edges.iter().any(|&(left, right)| {
                usize::from(right) == index && colors.get(usize::from(left)) == Some(&color)
            })
        };
        if adjacent_color(chosen) {
            return Err(());
        }
        for lower in 0..chosen {
            if !adjacent_color(lower) {
                return Err(());
            }
        }
    }
    Ok(())
}

/// Enumerate the `trap` closure's source-level candidate value sites. This
/// deliberately supplies no interference edges or colors: record fields,
/// retained locals, both call transitions and terminal trap lifetimes must
/// all be proven independently before a plan can be sealed.
pub(super) fn trap_sites(plan: &super::plan::NativePlanV1<'_>) -> Result<Vec<Site>, ()> {
    use super::plan::PlanRole;
    use crate::{ast::BinaryOp, hir::ExprKind, mir::Statement};
    let shape = super::plan::trap_structure(plan).map_err(|_| ())?;
    let mut sites = Vec::new();
    sites.try_reserve_exact(64).map_err(|_| ())?;
    for (index, op) in plan.operations.iter().enumerate() {
        let id = u32::try_from(index).map_err(|_| ())?;
        let mut add = |within_operation, role, subject| -> Result<(), ()> {
            if sites.len() >= 64 {
                return Err(());
            }
            sites.push(Site {
                key: ValueSite {
                    operation: id,
                    within_operation,
                },
                role,
                subject,
            });
            Ok(())
        };
        match op.role {
            PlanRole::Entry if index == shape.step_entry => {
                let function = plan
                    .executable
                    .program
                    .function(op.function)
                    .as_ordinary()
                    .ok_or(())?;
                if function.parameters.len() != 1 {
                    return Err(());
                }
                add(
                    0,
                    SiteRole::Parameter,
                    u32::try_from(function.parameters[0].0).map_err(|_| ())?,
                )?;
            }
            PlanRole::Statement if index == shape.initial_let => {
                let function = plan.executable.function(op.function).map_err(|_| ())?;
                let Statement::Let { local, .. } = function
                    .block(op.block)
                    .statements()
                    .get(op.statement)
                    .ok_or(())?
                else {
                    return Err(());
                };
                add(0, SiteRole::Local, u32::try_from(local.0).map_err(|_| ())?)?;
            }
            PlanRole::Terminator if index == shape.root_return => {
                add(0, SiteRole::ReturnDelivery, id)?
            }
            PlanRole::Expression => {
                let expression = op.expression.as_ref().ok_or(())?;
                let mut parents = plan
                    .operations
                    .iter()
                    .filter(|parent| parent.children.contains(&index));
                let parent = parents.next().ok_or(())?;
                if parents.next().is_some() {
                    return Err(());
                }
                let role = if matches!(&expression.kind, ExprKind::RecordConstruct { .. }) {
                    SiteRole::RecordBuild
                } else if matches!(&expression.kind, ExprKind::Call { .. }) {
                    SiteRole::CallResult
                } else if matches!(
                    parent.expression.as_ref().map(|e| &e.kind),
                    Some(ExprKind::Call { .. })
                ) {
                    SiteRole::CallArgument
                } else {
                    SiteRole::Expression
                };
                add(0, role, id)?;
                if index == shape.step_binary {
                    if !matches!(
                        &expression.kind,
                        ExprKind::Binary {
                            op: BinaryOp::Subtract,
                            ..
                        }
                    ) {
                        return Err(());
                    }
                    add(1, SiteRole::TrapOperand, id)?;
                }
            }
            _ => (),
        }
    }
    if sites.windows(2).any(|pair| pair[0].key >= pair[1].key) {
        return Err(());
    }
    for (role, count) in [
        (SiteRole::Parameter, 1),
        (SiteRole::Local, 1),
        (SiteRole::RecordBuild, 1),
        (SiteRole::CallArgument, 1),
        (SiteRole::CallResult, 2),
        (SiteRole::ReturnDelivery, 1),
        (SiteRole::TrapOperand, 1),
    ] {
        if sites.iter().filter(|site| site.role == role).count() != count {
            return Err(());
        }
    }
    Ok(sites)
}

/// Derive only necessary simultaneous-liveness pairs from original `trap`
/// MIR and the specified trap transition. This deliberately omits the
/// record-builder, local, return and activation lifetimes; its result must not
/// be passed to `color` as though it were a complete interference graph.
pub(super) fn trap_operand_interference(
    plan: &super::plan::NativePlanV1<'_>,
) -> Result<(Vec<Site>, Vec<(u16, u16)>), ()> {
    let shape = super::plan::trap_structure(plan).map_err(|_| ())?;
    let sites = trap_sites(plan)?;
    let by_operation = |op: usize, role: SiteRole| -> Result<usize, ()> {
        let mut found = sites
            .iter()
            .enumerate()
            .filter(|(_, site)| site.key.operation as usize == op && site.role == role);
        let index = found.next().map(|(i, _)| i).ok_or(())?;
        if found.next().is_some() {
            return Err(());
        }
        Ok(index)
    };
    let record = plan.operations.get(shape.seed_record).ok_or(())?;
    let binary = plan.operations.get(shape.step_binary).ok_or(())?;
    let [field0, field1] = record.children.as_slice() else {
        return Err(());
    };
    let [left, right] = binary.children.as_slice() else {
        return Err(());
    };
    let field0 = by_operation(*field0, SiteRole::Expression)?;
    let field1 = by_operation(*field1, SiteRole::Expression)?;
    let left = by_operation(*left, SiteRole::Expression)?;
    let right = by_operation(*right, SiteRole::Expression)?;
    let parameter = by_operation(shape.step_entry, SiteRole::Parameter)?;
    let trap = by_operation(shape.step_binary, SiteRole::TrapOperand)?;
    let mut edges = Vec::new();
    edges.try_reserve_exact(7).map_err(|_| ())?;
    for (a, b) in [
        (field0, field1),
        (parameter, left),
        (parameter, right),
        (parameter, trap),
        (left, right),
        (left, trap),
        (right, trap),
    ] {
        if a == b {
            return Err(());
        }
        let edge = (
            u16::try_from(a.min(b)).map_err(|_| ())?,
            u16::try_from(a.max(b)).map_err(|_| ())?,
        );
        if edges.contains(&edge) {
            return Err(());
        }
        edges.push(edge);
    }
    edges.sort_unstable();
    Ok((sites, edges))
}

/// Extend the mandatory trap-path pairs through record construction, the
/// seed result Move, the retained root local, and argument transfer. This is
/// still a subset: success variants, limit paths and all ownership/activation
/// transitions require independent complete proof before selecting colors.
pub(super) fn trap_retained_interference(
    plan: &super::plan::NativePlanV1<'_>,
) -> Result<(Vec<Site>, Vec<(u16, u16)>), ()> {
    let shape = super::plan::trap_structure(plan).map_err(|_| ())?;
    let (sites, mut edges) = trap_operand_interference(plan)?;
    edges.try_reserve_exact(24).map_err(|_| ())?;
    let by_operation = |op: usize, role: SiteRole| -> Result<usize, ()> {
        let mut found = sites
            .iter()
            .enumerate()
            .filter(|(_, site)| site.key.operation as usize == op && site.role == role);
        let index = found.next().map(|(i, _)| i).ok_or(())?;
        if found.next().is_some() {
            return Err(());
        }
        Ok(index)
    };
    let fields = &plan.operations.get(shape.seed_record).ok_or(())?.children;
    let operands = &plan.operations.get(shape.step_binary).ok_or(())?.children;
    let [field0, field1] = fields.as_slice() else {
        return Err(());
    };
    let [left, right] = operands.as_slice() else {
        return Err(());
    };
    let build = by_operation(shape.seed_record, SiteRole::RecordBuild)?;
    let seed_result = by_operation(shape.seed_call, SiteRole::CallResult)?;
    let step_result = by_operation(shape.step_call, SiteRole::CallResult)?;
    let local = by_operation(shape.initial_let, SiteRole::Local)?;
    let assigned = by_operation(shape.assigned_value, SiteRole::Expression)?;
    let argument = by_operation(shape.call_argument, SiteRole::CallArgument)?;
    let parameter = by_operation(shape.step_entry, SiteRole::Parameter)?;
    let trap = by_operation(shape.step_binary, SiteRole::TrapOperand)?;
    let field0 = by_operation(*field0, SiteRole::Expression)?;
    let field1 = by_operation(*field1, SiteRole::Expression)?;
    let left = by_operation(*left, SiteRole::Expression)?;
    let right = by_operation(*right, SiteRole::Expression)?;
    // Each Call reserves a distinct color for its eventual result while the
    // callee runs. These are coloring intervals, not invented SLOT_WRITEs:
    // the trapping step never publishes its call-result generation.
    for (a, b) in [
        (build, field0),
        (build, field1),
        (build, seed_result),
        (seed_result, field0),
        (seed_result, field1),
        (seed_result, local),
        (local, assigned),
        (local, argument),
        (argument, parameter),
        (local, parameter),
        (local, left),
        (local, right),
        (local, trap),
        (step_result, local),
        (step_result, argument),
        (step_result, parameter),
        (step_result, left),
        (step_result, right),
        (step_result, trap),
    ] {
        if a == b {
            return Err(());
        }
        let edge = (
            u16::try_from(a.min(b)).map_err(|_| ())?,
            u16::try_from(a.max(b)).map_err(|_| ())?,
        );
        match edges.binary_search(&edge) {
            Ok(_) => (),
            Err(index) => edges.insert(index, edge),
        }
    }
    validate_trap_required_pairs(plan, &sites, &edges)?;
    Ok((sites, edges))
}

/// Independently check necessary simultaneous-live relationships for the
/// selected original trap closure. This is deliberately not a complete
/// liveness validator: the full normal, limit, transfer and terminal-path
/// proof is still required before any plan seal or coloring authority.
pub(super) fn validate_trap_required_pairs(
    plan: &super::plan::NativePlanV1<'_>,
    sites: &[Site],
    edges: &[(u16, u16)],
) -> Result<(), ()> {
    use super::plan::PlanRole;
    use crate::{
        ast::BinaryOp,
        hir::{ExprKind, FunctionId},
    };
    super::validate::structural(plan).map_err(|_| ())?;
    if plan.root.0 != 3
        || sites.len() > 64
        || edges.len() > 2016
        || sites.windows(2).any(|p| p[0].key >= p[1].key)
        || edges.windows(2).any(|p| p[0] >= p[1])
        || edges
            .iter()
            .any(|&(a, b)| a >= b || usize::from(b) >= sites.len())
    {
        return Err(());
    }
    let unique_op = |predicate: &dyn Fn(&super::plan::PlanOperation) -> bool| -> Result<usize, ()> {
        let mut found = plan
            .operations
            .iter()
            .enumerate()
            .filter(|(_, op)| predicate(op));
        let id = found.next().ok_or(())?.0;
        if found.next().is_some() {
            return Err(());
        }
        Ok(id)
    };
    let record = unique_op(&|op| {
        op.function.0 == 0
            && matches!(
                op.expression.as_ref().map(|e| &e.kind),
                Some(ExprKind::RecordConstruct { .. })
            )
    })?;
    let binary = unique_op(&|op| {
        op.function.0 == 1
            && matches!(
                op.expression.as_ref().map(|e| &e.kind),
                Some(ExprKind::Binary {
                    op: BinaryOp::Subtract,
                    ..
                })
            )
    })?;
    let seed_call = unique_op(&|op| {
        op.function.0 == 3
            && matches!(op.expression.as_ref().map(|e| &e.kind),
        Some(ExprKind::Call { function, .. }) if function.0 == 0)
    })?;
    let step_call = unique_op(&|op| {
        op.function.0 == 3
            && matches!(op.expression.as_ref().map(|e| &e.kind),
        Some(ExprKind::Call { function, .. }) if function.0 == 1)
    })?;
    let step_entry = unique_op(&|op| op.function.0 == 1 && op.role == PlanRole::Entry)?;
    let initial = unique_op(&|op| {
        op.function.0 == 3
            && op.role == PlanRole::Statement
            && op.children.as_slice() == [seed_call]
    })?;
    let assign = unique_op(&|op| {
        op.function.0 == 3 && op.role == PlanRole::Statement && op != &plan.operations[initial]
    })?;
    let assigned = *plan.operations[assign].children.first().ok_or(())?;
    let argument = *plan.operations[step_call].children.first().ok_or(())?;
    let [field0, field1] = plan.operations[record].children.as_slice() else {
        return Err(());
    };
    let [left, right] = plan.operations[binary].children.as_slice() else {
        return Err(());
    };
    let site = |operation: usize, role: SiteRole| -> Result<usize, ()> {
        let mut found = sites
            .iter()
            .enumerate()
            .filter(|(_, s)| s.key.operation as usize == operation && s.role == role);
        let (i, found_site) = found.next().ok_or(())?;
        if found.next().is_some() {
            return Err(());
        }
        let expected_subject = match role {
            SiteRole::Parameter => {
                let f = plan
                    .executable
                    .program
                    .function(FunctionId(1))
                    .as_ordinary()
                    .ok_or(())?;
                if f.parameters.len() != 1 {
                    return Err(());
                }
                u32::try_from(f.parameters[0].0).map_err(|_| ())?
            }
            SiteRole::Local => {
                let op = plan.operations.get(operation).ok_or(())?;
                let f = plan.executable.function(op.function).map_err(|_| ())?;
                let crate::mir::Statement::Let { local, .. } =
                    f.block(op.block).statements().get(op.statement).ok_or(())?
                else {
                    return Err(());
                };
                u32::try_from(local.0).map_err(|_| ())?
            }
            _ => u32::try_from(operation).map_err(|_| ())?,
        };
        let expected_within = if role == SiteRole::TrapOperand { 1 } else { 0 };
        if found_site.subject != expected_subject
            || found_site.key.within_operation != expected_within
        {
            return Err(());
        }
        Ok(i)
    };
    let build = site(record, SiteRole::RecordBuild)?;
    let seed = site(seed_call, SiteRole::CallResult)?;
    let step = site(step_call, SiteRole::CallResult)?;
    let local = site(initial, SiteRole::Local)?;
    let assigned = site(assigned, SiteRole::Expression)?;
    let arg = site(argument, SiteRole::CallArgument)?;
    let parameter = site(step_entry, SiteRole::Parameter)?;
    let trap = site(binary, SiteRole::TrapOperand)?;
    let f0 = site(*field0, SiteRole::Expression)?;
    let f1 = site(*field1, SiteRole::Expression)?;
    let lhs = site(*left, SiteRole::Expression)?;
    let rhs = site(*right, SiteRole::Expression)?;
    for (a, b) in [
        (f0, f1),
        (parameter, lhs),
        (parameter, rhs),
        (parameter, trap),
        (lhs, rhs),
        (lhs, trap),
        (rhs, trap),
        (build, f0),
        (build, f1),
        (build, seed),
        (seed, f0),
        (seed, f1),
        (seed, local),
        (local, assigned),
        (local, arg),
        (arg, parameter),
        (local, parameter),
        (local, lhs),
        (local, rhs),
        (local, trap),
        (step, local),
        (step, arg),
        (step, parameter),
        (step, lhs),
        (step, rhs),
        (step, trap),
    ] {
        if a == b {
            return Err(());
        }
        let edge = (
            u16::try_from(a.min(b)).map_err(|_| ())?,
            u16::try_from(a.max(b)).map_err(|_| ())?,
        );
        if edges.binary_search(&edge).is_err() {
            return Err(());
        }
    }
    Ok(())
}

/// Independently check the complete interference graph for the *nominal*
/// `trap` path only. The 26 required pairs are the simultaneously-live pairs
/// rederived above from the original fixture; requiring exactly that many
/// sorted unique edges excludes both omitted and invented interferences.
/// The two sites without nominal-trap edges (root delivery and the trapping
/// Binary's normal result) are still checked against their original owners.
/// Other paths, dynamic custody and any plan seal remain separate obligations.
pub(super) fn validate_trap_nominal_graph(
    plan: &super::plan::NativePlanV1<'_>,
    sites: &[Site],
    edges: &[(u16, u16)],
) -> Result<(), ()> {
    use super::plan::PlanRole;
    use crate::{ast::BinaryOp, hir::ExprKind};
    if sites.len() != 14 || edges.len() != 26 {
        return Err(());
    }
    validate_trap_required_pairs(plan, sites, edges)?;
    let unique = |predicate: &dyn Fn(&super::plan::PlanOperation) -> bool| -> Result<usize, ()> {
        let mut found = plan
            .operations
            .iter()
            .enumerate()
            .filter(|(_, op)| predicate(op));
        let index = found.next().ok_or(())?.0;
        if found.next().is_some() {
            return Err(());
        }
        Ok(index)
    };
    let root_return = unique(&|op| op.function.0 == 3 && op.role == PlanRole::Terminator)?;
    let binary = unique(&|op| {
        op.function.0 == 1
            && matches!(
                op.expression.as_ref().map(|expr| &expr.kind),
                Some(ExprKind::Binary {
                    op: BinaryOp::Subtract,
                    ..
                })
            )
    })?;
    for (operation, role) in [
        (root_return, SiteRole::ReturnDelivery),
        (binary, SiteRole::Expression),
    ] {
        let mut found = sites
            .iter()
            .filter(|site| site.key.operation as usize == operation && site.role == role);
        let site = found.next().ok_or(())?;
        if found.next().is_some()
            || site.key.within_operation != 0
            || usize::try_from(site.subject).ok() != Some(operation)
        {
            return Err(());
        }
    }
    Ok(())
}

/// Independently check the proposed coloring for the nominal trap graph.
/// The graph check proves only the specific nominal simultaneous lifetimes;
/// this routine establishes neither other paths nor a complete plan seal.
pub(super) fn validate_trap_nominal_coloring(
    plan: &super::plan::NativePlanV1<'_>,
    sites: &[Site],
    edges: &[(u16, u16)],
    colors: &[u16],
) -> Result<(), ()> {
    validate_trap_nominal_graph(plan, sites, edges)?;
    if colors.len() != sites.len() {
        return Err(());
    }
    for (index, &selected) in colors.iter().enumerate() {
        if selected >= 16 {
            return Err(());
        }
        // Independently derive occupied prior-neighbor colors. An adjacent
        // row may not share this color; every lower color must be occupied.
        let occupied = |candidate: u16| -> bool {
            edges.iter().any(|&(left, right)| {
                usize::from(right) == index && colors.get(usize::from(left)) == Some(&candidate)
            })
        };
        if occupied(selected) || (0..selected).any(|candidate| !occupied(candidate)) {
            return Err(());
        }
    }
    Ok(())
}

/// Independently rederive the static semantic-site inventory for the fixed
/// successful `compute` closure from the retained original MIR. This checks
/// neither simultaneous liveness nor loop generations: no returned inventory
/// is a plan seal or permission to emit.
pub(super) fn validate_compute_nominal_sites(
    plan: &super::plan::NativePlanV1<'_>,
    sites: &[Site],
) -> Result<(), ()> {
    super::validate::structural(plan).map_err(|_| ())?;
    validate_compute_sites_from_source(plan, sites, &|_| Ok(())).map_err(|_| ())
}

pub(super) fn validate_compute_sites_from_source(
    plan: &super::plan::NativePlanV1<'_>,
    sites: &[Site],
    work: super::validate::SourceWork<'_>,
) -> Result<(), crate::execution::ExecutionError> {
    use super::{plan::PlanRole, validate};
    use crate::{
        execution::ExecutionError,
        hir::ExprKind,
        mir::{Statement, Terminator},
    };
    let invalid = || ExecutionError::integrity("N1 compute nominal sites");
    work(1)?;
    if plan.root.0 != 2 || plan.operations.len() != 40 || sites.len() != 27 {
        return Err(invalid());
    }
    let mut cursor = 0usize;
    for (index, op) in plan.operations.iter().enumerate() {
        work(1)?;
        let id = u32::try_from(index).map_err(|_| invalid())?;
        let expected = match op.role {
            PlanRole::Entry if op.function.0 == 1 => {
                let function = plan
                    .executable
                    .program
                    .function(op.function)
                    .as_ordinary()
                    .ok_or_else(invalid)?;
                if function.parameters.len() != 1 {
                    return Err(invalid());
                }
                Some((
                    SiteRole::Parameter,
                    u32::try_from(function.parameters[0].0).map_err(|_| invalid())?,
                ))
            }
            PlanRole::Statement => {
                let function = validate::source_function(plan, op.function, work)?;
                match validate::source_block(function, op.block, work)?
                    .statements()
                    .get(op.statement)
                    .ok_or_else(invalid)?
                {
                    Statement::Let { local, .. } => Some((
                        SiteRole::Local,
                        u32::try_from(local.0).map_err(|_| invalid())?,
                    )),
                    Statement::CopyFieldAssign { .. } => None,
                    _ => return Err(invalid()),
                }
            }
            PlanRole::Terminator if op.function == plan.root => {
                let function = validate::source_function(plan, op.function, work)?;
                match validate::source_block(function, op.block, work)?.terminator() {
                    Terminator::Return { .. } => Some((SiteRole::ReturnDelivery, id)),
                    Terminator::Branch { .. } | Terminator::Goto { .. } => None,
                    _ => return Err(invalid()),
                }
            }
            PlanRole::Expression => {
                let expr = op.expression.as_ref().ok_or_else(invalid)?;
                let parent = validate::unique_source_operation(plan, work, |parent| {
                    work(parent.children.len())?;
                    Ok(parent.children.contains(&index))
                })?;
                let parent = &plan.operations[parent];
                let control = if parent.role == PlanRole::Terminator {
                    let function = validate::source_function(plan, parent.function, work)?;
                    matches!(
                        validate::source_block(function, parent.block, work)?.terminator(),
                        Terminator::Branch { .. }
                    )
                } else {
                    false
                };
                let role = if matches!(&expr.kind, ExprKind::RecordConstruct { .. }) {
                    SiteRole::RecordBuild
                } else if matches!(&expr.kind, ExprKind::Call { .. }) {
                    SiteRole::CallResult
                } else if matches!(
                    parent.expression.as_ref().map(|p| &p.kind),
                    Some(ExprKind::Call { .. })
                ) {
                    SiteRole::CallArgument
                } else if control {
                    SiteRole::ControlValue
                } else {
                    SiteRole::Expression
                };
                Some((role, id))
            }
            _ => None,
        };
        if let Some((role, subject)) = expected {
            let expected = Site {
                key: ValueSite {
                    operation: id,
                    within_operation: 0,
                },
                role,
                subject,
            };
            if sites.get(cursor) != Some(&expected) {
                return Err(invalid());
            }
            cursor = cursor.checked_add(1).ok_or_else(invalid)?;
        }
    }
    if cursor != sites.len() {
        return Err(invalid());
    }
    Ok(())
}

/// Check the nominal compute rows against a retained-approved MIR walk that
/// is independent of the proposal builder. This proves only this nominal
/// recurrence; stops, actual generation history, liveness, complete budget
/// accounting, and plan authority remain separate obligations.
pub(super) fn validate_compute_nominal_recurrence(
    plan: &super::plan::NativePlanV1<'_>,
    retained: &super::super::contract::Contract<'_>,
    rows: &[super::compute_plan::ComputeIteration],
) -> Result<(), ()> {
    super::validate::compute_nominal_recurrence_from_original(
        plan,
        retained,
        crate::hir::FunctionId(2),
        rows,
    )
    .map_err(|_| ())?;
    let mut branches = [0_u32; 2];
    for row in rows {
        let index = if row.inner_true { 0 } else { 1 };
        branches[index] = branches[index].checked_add(1).ok_or(())?;
    }
    let last = rows.last().ok_or(())?;
    if (last.after_x, last.after_left) != (140, 0) || branches != [2, 62] {
        return Err(());
    }
    Ok(())
}

/// Static FA8 boundary names only. `LookupSucceeded` is the instant after
/// the cut; for a reused local its next semantic carrier event must be the
/// old-generation vacancy. `AfterOldVacancy` is inapplicable to first use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Fa8NextBoundary {
    BeforeLookup,
    LookupFailed,
    LookupSucceeded,
    AfterOldVacancy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Fa8OldState {
    Available,
    Vacant,
}

/// Proposed predecessor identity and history; this is not a carrier row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Fa8OldNext {
    pub(super) root_activation: u32,
    pub(super) local: u32,
    pub(super) generation: u32,
    pub(super) state: Fa8OldState,
}

/// Abstract supplied facts at the narrow boundary, not observed evidence.
/// The two flags mean work for *this occurrence's* replacement local and
/// initializer call-result, respectively, not a prior generation's history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Fa8NextBoundaryProposal {
    /// One-based occurrence in the 64-row nominal source recurrence.
    pub(super) occurrence: u32,
    pub(super) point: Fa8NextBoundary,
    pub(super) old: Option<Fa8OldNext>,
    pub(super) prior_vacancies: u8,
    /// Events between a successful reused lookup and its old vacancy; zero
    /// when that interval has not yet occurred or no predecessor exists.
    pub(super) intervening_semantic_events: u32,
    pub(super) replacement_started: bool,
    pub(super) initializer_result_started: bool,
}

/// Check only the source-bound necessary shape of one FA8 boundary proposal.
/// This does not read a carrier, prove cut reachability, inspect actual work,
/// slot/activation identities, or establish event adjacency. A failed
/// zero-byte lookup is a conditional boundary here, not an asserted reachable
/// native row. No later Let suffix, destination-reserve position, static color,
/// hold, full liveness graph, or plan seal follows from success. The source
/// recurrence walk is bounded to 64 rows but is not yet charged to the shared
/// validation budget.
pub(super) fn validate_fa8_next_boundary_proposal(
    plan: &super::plan::NativePlanV1<'_>,
    retained: &super::super::contract::Contract<'_>,
    rows: &[super::compute_plan::ComputeIteration],
    proposal: Fa8NextBoundaryProposal,
) -> Result<(), ()> {
    validate_compute_nominal_recurrence(plan, retained, rows)?;
    let index = usize::try_from(proposal.occurrence)
        .map_err(|_| ())?
        .checked_sub(1)
        .ok_or(())?;
    let row = rows.get(index).ok_or(())?;
    if index >= 64
        || row.proposed_next_generation != proposal.occurrence
        || proposal.replacement_started
        || proposal.initializer_result_started
        || proposal.intervening_semantic_events != 0
    {
        return Err(());
    }
    let post_vacancy = proposal.point == Fa8NextBoundary::AfterOldVacancy;
    match row.prior_next_generation {
        None => {
            if index != 0 || proposal.old.is_some() || proposal.prior_vacancies != 0 || post_vacancy
            {
                return Err(());
            }
        }
        Some(previous) => {
            let old = proposal.old.ok_or(())?;
            if previous != proposal.occurrence.checked_sub(1).ok_or(())?
                || old.root_activation != 1
                || old.local != 1
                || old.generation != previous
                || old.state
                    != if post_vacancy {
                        Fa8OldState::Vacant
                    } else {
                        Fa8OldState::Available
                    }
                || proposal.prior_vacancies != if post_vacancy { 1 } else { 0 }
            {
                return Err(());
            }
        }
    }
    Ok(())
}

/// Static milestones in a proposed successful compute `step` lifecycle.
/// `EntryAndHold` denotes one activation entry and the simultaneous FA7 hold;
/// it is not an additional carrier event. This is not a complete template.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ComputeStepMilestoneKind {
    ArgumentAvailable,
    EntryAndHold,
    ParameterReserve,
    ParameterCopy,
    ArgumentVacancy,
    LeftAvailable,
    RightAvailable,
    BinaryResultAvailable,
    ReturnResultReserve,
    ReturnResultCopy,
}

/// Proposed static associations, not observed work, activation or slot IDs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ComputeStepMilestone {
    pub(super) kind: ComputeStepMilestoneKind,
    pub(super) operation: usize,
    pub(super) associated: usize,
}

/// Compare selected compute `step` milestone associations and necessary order
/// with retained original MIR. This accepts only a partial-order *proposal*:
/// it does not establish actual event custody, available intervals, a complete
/// template, a graph edge, other operand/retirement order, any `next` suffix
/// ordering, a plan seal or native evidence. Source-structure extraction is
/// shared with the proposal builder; all prerequisite work is uncharged. For
/// example, this partial check does not place argument vacancy before body
/// work or the right operand after parameter transfer. Passing it does not
/// establish that an ordering is executable or locally valid.
pub(super) fn validate_compute_step_hold_milestones(
    plan: &super::plan::NativePlanV1<'_>,
    retained: &super::super::contract::Contract<'_>,
    rows: &[super::compute_plan::ComputeIteration],
    points: &[ComputeStepMilestone],
) -> Result<(), ()> {
    use crate::{
        ast::BinaryOp,
        hir::{ExprKind, ParameterType, RangeTypeId, ValueType},
    };
    use ComputeStepMilestoneKind as K;
    validate_compute_nominal_recurrence(plan, retained, rows)?;
    let shape = super::compute_plan::structure(plan)?;
    let hold =
        super::validate::derive_hold_static_association(plan, shape.step_call).map_err(|_| ())?;
    let ret = usize::try_from(hold.return_operation).map_err(|_| ())?;
    if usize::try_from(hold.entry).ok() != Some(shape.step_entry)
        || hold.caller != plan.root
        || hold.callee.0 != 1
        || hold.arguments != 1
    {
        return Err(());
    }
    let [argument] = plan
        .operations
        .get(shape.step_call)
        .ok_or(())?
        .children
        .as_slice()
    else {
        return Err(());
    };
    let [left, right] = plan
        .operations
        .get(shape.step_subtract)
        .ok_or(())?
        .children
        .as_slice()
    else {
        return Err(());
    };
    let binary = plan
        .operations
        .get(shape.step_subtract)
        .and_then(|op| op.expression.as_ref())
        .ok_or(())?;
    if !matches!(
        &binary.kind,
        ExprKind::Binary {
            op: BinaryOp::Subtract,
            ..
        }
    ) || plan.operations.get(ret).ok_or(())?.children.as_slice() != [shape.step_subtract]
    {
        return Err(());
    }
    let param = plan.executable.program.parameters().first().ok_or(())?;
    if param.id.0 != 0
        || param.function.0 != 1
        || param.ty != ParameterType::Value(ValueType::Range(RangeTypeId(0)))
    {
        return Err(());
    }
    if points.len() != 10 {
        return Err(());
    }
    let mut positions = [None::<usize>; 10];
    for (position, point) in points.iter().enumerate() {
        let (index, operation, associated) = match point.kind {
            K::ArgumentAvailable => (0, *argument, *argument),
            K::EntryAndHold => (1, shape.step_entry, shape.step_call),
            K::ParameterReserve => (2, shape.step_entry, 0),
            K::ParameterCopy => (3, shape.step_entry, *argument),
            K::ArgumentVacancy => (4, shape.step_entry, *argument),
            K::LeftAvailable => (5, *left, *left),
            K::RightAvailable => (6, *right, *right),
            K::BinaryResultAvailable => (7, shape.step_subtract, shape.step_subtract),
            K::ReturnResultReserve => (8, ret, shape.step_call),
            K::ReturnResultCopy => (9, ret, shape.step_subtract),
        };
        if point.operation != operation
            || point.associated != associated
            || positions[index].replace(position).is_some()
        {
            return Err(());
        }
    }
    let [Some(argument_ready), Some(entry), Some(parameter_reserve), Some(parameter_copy), Some(argument_vacancy), Some(left_ready), Some(right_ready), Some(binary_ready), Some(return_reserve), Some(return_copy)] =
        positions
    else {
        return Err(());
    };
    if !(argument_ready < entry
        && entry < parameter_reserve
        && parameter_reserve < parameter_copy
        && parameter_copy < argument_vacancy
        && parameter_copy < left_ready
        && entry < right_ready
        && left_ready < binary_ready
        && right_ready < binary_ready
        && binary_ready < return_reserve
        && return_reserve < return_copy)
    {
        return Err(());
    }
    Ok(())
}

/// Independently walk the selected trap path's source-derived color intervals.
/// A held CallResult color is a future destination, not a manufactured slot
/// write. Closing retained intervals below ends only this static analysis;
/// the root local, callee parameter and trap operand remain retained in the
/// terminal carrier. All-limit/control and event-custody proof remains separate.
pub(super) fn trap_nominal_lifetime_graph(
    plan: &super::plan::NativePlanV1<'_>,
) -> Result<(Vec<Site>, Vec<(u16, u16)>), ()> {
    let shape = super::plan::trap_structure(plan).map_err(|_| ())?;
    let sites = trap_sites(plan)?;
    if sites.len() > 64 {
        return Err(());
    }
    let index = |operation: usize, role: SiteRole| -> Result<usize, ()> {
        let mut rows = sites
            .iter()
            .enumerate()
            .filter(|(_, site)| site.key.operation as usize == operation && site.role == role);
        let result = rows.next().ok_or(())?.0;
        if rows.next().is_some() {
            return Err(());
        }
        Ok(result)
    };
    let [f0, f1] = plan
        .operations
        .get(shape.seed_record)
        .ok_or(())?
        .children
        .as_slice()
    else {
        return Err(());
    };
    let [lhs, rhs] = plan
        .operations
        .get(shape.step_binary)
        .ok_or(())?
        .children
        .as_slice()
    else {
        return Err(());
    };
    let seed = index(shape.seed_call, SiteRole::CallResult)?;
    let f0 = index(*f0, SiteRole::Expression)?;
    let f1 = index(*f1, SiteRole::Expression)?;
    let build = index(shape.seed_record, SiteRole::RecordBuild)?;
    let local = index(shape.initial_let, SiteRole::Local)?;
    let assigned = index(shape.assigned_value, SiteRole::Expression)?;
    let step = index(shape.step_call, SiteRole::CallResult)?;
    let argument = index(shape.call_argument, SiteRole::CallArgument)?;
    let parameter = index(shape.step_entry, SiteRole::Parameter)?;
    let lhs = index(*lhs, SiteRole::Expression)?;
    let rhs = index(*rhs, SiteRole::Expression)?;
    let trap = index(shape.step_binary, SiteRole::TrapOperand)?;
    let mut active = [false; 64];
    let max_edges = sites
        .len()
        .checked_mul(sites.len().saturating_sub(1))
        .ok_or(())?
        / 2;
    let mut edges = Vec::new();
    edges.try_reserve_exact(max_edges).map_err(|_| ())?;
    fn start(
        active: &mut [bool; 64],
        edges: &mut Vec<(u16, u16)>,
        site: usize,
        count: usize,
    ) -> Result<(), ()> {
        if site >= count || active[site] {
            return Err(());
        }
        for (other, &live) in active[..count].iter().enumerate() {
            if !live {
                continue;
            }
            let pair = (
                u16::try_from(site.min(other)).map_err(|_| ())?,
                u16::try_from(site.max(other)).map_err(|_| ())?,
            );
            if let Err(position) = edges.binary_search(&pair) {
                edges.insert(position, pair);
            }
        }
        active[site] = true;
        Ok(())
    }
    fn finish(active: &mut [bool; 64], site: usize, count: usize) -> Result<(), ()> {
        if site >= count || !active[site] {
            return Err(());
        }
        active[site] = false;
        Ok(())
    }
    let n = sites.len();
    start(&mut active, &mut edges, seed, n)?;
    start(&mut active, &mut edges, f0, n)?;
    start(&mut active, &mut edges, f1, n)?;
    start(&mut active, &mut edges, build, n)?;
    finish(&mut active, f0, n)?;
    finish(&mut active, f1, n)?;
    finish(&mut active, build, n)?;
    start(&mut active, &mut edges, local, n)?;
    finish(&mut active, seed, n)?;
    start(&mut active, &mut edges, assigned, n)?;
    finish(&mut active, assigned, n)?;
    // The argument is published before the callee enters. Its generation is
    // still live when entry establishes the exclusive future-result hold.
    start(&mut active, &mut edges, argument, n)?;
    start(&mut active, &mut edges, step, n)?;
    start(&mut active, &mut edges, parameter, n)?;
    finish(&mut active, argument, n)?;
    start(&mut active, &mut edges, lhs, n)?;
    start(&mut active, &mut edges, rhs, n)?;
    start(&mut active, &mut edges, trap, n)?;
    finish(&mut active, lhs, n)?;
    finish(&mut active, rhs, n)?;
    finish(&mut active, trap, n)?;
    finish(&mut active, parameter, n)?;
    finish(&mut active, step, n)?;
    finish(&mut active, local, n)?;
    if active[..n].iter().any(|entry| *entry) {
        return Err(());
    }
    validate_trap_nominal_graph(plan, &sites, &edges)?;
    Ok((sites, edges))
}

/// Extend the nominal trap graph with the five coexistences required by the
/// structurally successful Binary and Return alternatives. The frozen trap
/// input does not execute this alternative; no actual result, delivery, stop,
/// or vacancy follows from this proposal. In particular, validating these
/// pairs is not an all-cut prefix proof or an all-path coloring authority.
pub(super) fn trap_structural_success_interference(
    plan: &super::plan::NativePlanV1<'_>,
) -> Result<(Vec<Site>, Vec<(u16, u16)>), ()> {
    let shape = super::plan::trap_structure(plan).map_err(|_| ())?;
    let (sites, mut edges) = trap_nominal_lifetime_graph(plan)?;
    let site = |operation, role| -> Result<usize, ()> {
        let mut found = sites
            .iter()
            .enumerate()
            .filter(|(_, row)| row.key.operation as usize == operation && row.role == role);
        let index = found.next().ok_or(())?.0;
        if found.next().is_some() {
            return Err(());
        }
        Ok(index)
    };
    let result = site(shape.step_binary, SiteRole::Expression)?;
    let delivery = site(shape.root_return, SiteRole::ReturnDelivery)?;
    let local = site(shape.initial_let, SiteRole::Local)?;
    let held_call = site(shape.step_call, SiteRole::CallResult)?;
    let parameter = site(shape.step_entry, SiteRole::Parameter)?;
    edges.try_reserve_exact(5).map_err(|_| ())?;
    // Binary operands are vacated before result publication. During the
    // nonroot Return's Copy, its result, parameter, root local and held call
    // result coexist. During the root Return's Copy, delivery coexists with
    // that call result and the local until the corresponding retirements.
    for (a, b) in [
        (result, local),
        (result, held_call),
        (result, parameter),
        (delivery, local),
        (delivery, held_call),
    ] {
        if a == b {
            return Err(());
        }
        let edge = (
            u16::try_from(a.min(b)).map_err(|_| ())?,
            u16::try_from(a.max(b)).map_err(|_| ())?,
        );
        let position = edges
            .binary_search(&edge)
            .map_or_else(|position| Ok(position), |_| Err(()))?;
        edges.insert(position, edge);
    }
    validate_trap_structural_success_interference(plan, &sites, &edges)?;
    Ok((sites, edges))
}

/// Check this particular necessary-pair proposal against the original MIR
/// and the independent nominal graph guard. This is deliberately not a proof
/// of every first-failed cut, terminal retention, overlapping generations,
/// canonical colors, or any native plan or execution view.
pub(super) fn validate_trap_structural_success_interference(
    plan: &super::plan::NativePlanV1<'_>,
    sites: &[Site],
    edges: &[(u16, u16)],
) -> Result<(), ()> {
    use super::plan::PlanRole;
    use crate::{ast::BinaryOp, hir::ExprKind};
    super::validate::structural(plan).map_err(|_| ())?;
    if sites.len() != 14
        || edges.len() != 31
        || edges.windows(2).any(|pair| pair[0] >= pair[1])
        || edges
            .iter()
            .any(|&(a, b)| a >= b || usize::from(b) >= sites.len())
    {
        return Err(());
    }
    let unique = |predicate: &dyn Fn(&super::plan::PlanOperation) -> bool| -> Result<usize, ()> {
        let mut found = plan
            .operations
            .iter()
            .enumerate()
            .filter(|(_, op)| predicate(op));
        let index = found.next().ok_or(())?.0;
        if found.next().is_some() {
            return Err(());
        }
        Ok(index)
    };
    let binary = unique(&|op| {
        op.function.0 == 1
            && matches!(
                op.expression.as_ref().map(|expr| &expr.kind),
                Some(ExprKind::Binary {
                    op: BinaryOp::Subtract,
                    ..
                })
            )
    })?;
    let root_return = unique(&|op| op.function == plan.root && op.role == PlanRole::Terminator)?;
    let local = unique(&|op| {
        op.function == plan.root
            && op.role == PlanRole::Statement
            && matches!(
                plan.executable
                    .function(op.function)
                    .ok()
                    .and_then(|function| function.block(op.block).statements().get(op.statement)),
                Some(crate::mir::Statement::Let { .. })
            )
    })?;
    let step = unique(&|op| {
        op.function == plan.root
            && matches!(
        op.expression.as_ref().map(|expr| &expr.kind),
        Some(ExprKind::Call { function, .. }) if function.0 == 1)
    })?;
    let entry = unique(&|op| op.function.0 == 1 && op.role == PlanRole::Entry)?;
    let site = |operation, role| -> Result<u16, ()> {
        let mut found = sites.iter().enumerate().filter(|(_, row)| {
            row.key.operation as usize == operation
                && row.role == role
                && row.key.within_operation == 0
        });
        let index = found.next().ok_or(())?.0;
        if found.next().is_some() {
            return Err(());
        }
        u16::try_from(index).map_err(|_| ())
    };
    let result = site(binary, SiteRole::Expression)?;
    let delivery = site(root_return, SiteRole::ReturnDelivery)?;
    let local = site(local, SiteRole::Local)?;
    let held_call = site(step, SiteRole::CallResult)?;
    let parameter = site(entry, SiteRole::Parameter)?;
    let pair = |a: u16, b: u16| (a.min(b), a.max(b));
    let required = [
        pair(result, local),
        pair(result, held_call),
        pair(result, parameter),
        pair(delivery, local),
        pair(delivery, held_call),
    ];
    if required
        .iter()
        .any(|edge| edge.0 == edge.1 || edges.binary_search(edge).is_err())
        || required
            .iter()
            .enumerate()
            .any(|(i, edge)| required[..i].contains(edge))
    {
        return Err(());
    }
    let mut nominal = Vec::new();
    nominal.try_reserve_exact(26).map_err(|_| ())?;
    nominal.extend(
        edges
            .iter()
            .copied()
            .filter(|edge| !required.contains(edge)),
    );
    validate_trap_nominal_graph(plan, sites, &nominal)
}

/// One possible boundary in a source-derived trap lifetime walk. `held`
/// denotes future call-result colors, not carrier slot reservations. `live`
/// denotes actual abstract semantic generations. These are static hypotheses,
/// not evidence that an event or a configured stop actually occurred.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(super) struct TrapLifetimeBoundary {
    pub(super) held: u16,
    pub(super) live: u16,
    pub(super) seen: u16,
}

/// A bounded candidate lifecycle walk. The trap terminal and the structural
/// success alternative are deliberately kept separate. This does not prove
/// which cuts occur at the boundaries or create a validated plan.
pub(super) struct TrapLifetimePaths {
    pub(super) sites: Vec<Site>,
    pub(super) edges: Vec<(u16, u16)>,
    pub(super) colors: Vec<u16>,
    pub(super) trap: Vec<TrapLifetimeBoundary>,
    pub(super) success: Vec<TrapLifetimeBoundary>,
    pub(super) nominal_cuts: Vec<TrapCutBoundary>,
}

/// A source-derived candidate cut and the lifetime boundary immediately
/// before it. `storage_row` selects the independently checked nominal
/// geometry row, not an observed carrier record or a proof of a failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct TrapCutBoundary {
    pub(super) operation: usize,
    pub(super) kind: super::plan::CutKind,
    pub(super) storage_row: Option<usize>,
    pub(super) retained: TrapLifetimeBoundary,
    /// Builder lifecycle at this candidate cut. This is derived from the
    /// source/FA6 order, not read from an interpreter or carrier.
    pub(super) builder: TrapBuilderCutState,
}

/// Distinguish cuts with identical live-site bits but different builder
/// states. The PARTIAL and AVAILABLE variants both have mask 3; their payload
/// is intentionally not synthesized here. Only actual replay may supply it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TrapBuilderCutState {
    NotReserved,
    PartialMask3,
    AvailableMask3,
    Transferred,
}

/// Source-bound constructor slot actions. These describe FA6 order, not
/// observed events, values, generations, or permission to seal a plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TrapBuilderAction {
    Reserve,
    Partial {
        child: usize,
        field: usize,
        before: u8,
        after: u8,
    },
    Vacate {
        child: usize,
    },
    Available,
    Transfer,
}

/// Independently rederive the required constructor-owned slot subsequence
/// from written MIR initializer order. The builder's field Copy is a PARTIAL
/// write, never a field-copy SLOT_TRANSFER. Dynamic replay must still check
/// actual child/builder identities, activation, generations and payloads.
pub(super) fn validate_trap_builder_actions(
    plan: &super::plan::NativePlanV1<'_>,
    actions: &[TrapBuilderAction],
) -> Result<(), ()> {
    use crate::hir::{ExprKind, ExprType, RangeTypeId};
    let shape = super::plan::trap_structure(plan).map_err(|_| ())?;
    let node = plan.operations.get(shape.seed_record).ok_or(())?;
    let ExprKind::RecordConstruct { fields, .. } = &node.expression.as_ref().ok_or(())?.kind else {
        return Err(());
    };
    let [first, second] = fields.as_slice() else {
        return Err(());
    };
    let [left, x] = node.children.as_slice() else {
        return Err(());
    };
    if first.field.0 != 1
        || second.field.0 != 0
        || first.value.ty != ExprType::Range(RangeTypeId(1))
        || second.value.ty != ExprType::Range(RangeTypeId(0))
        || plan
            .operations
            .get(*left)
            .and_then(|op| op.expression.as_ref())
            != Some(&first.value)
        || plan
            .operations
            .get(*x)
            .and_then(|op| op.expression.as_ref())
            != Some(&second.value)
    {
        return Err(());
    }
    let expected = [
        TrapBuilderAction::Reserve,
        TrapBuilderAction::Partial {
            child: *left,
            field: first.field.0,
            before: 0,
            after: 2,
        },
        TrapBuilderAction::Vacate { child: *left },
        TrapBuilderAction::Partial {
            child: *x,
            field: second.field.0,
            before: 2,
            after: 3,
        },
        TrapBuilderAction::Vacate { child: *x },
        TrapBuilderAction::Available,
    ];
    if actions != expected {
        return Err(());
    }
    Ok(())
}

/// Build a necessary structural lifetime proposal from the original MIR.
///
/// Each transition is bounded and rejects a second activation of the same
/// static site along either path. A held call-result color becomes a live
/// destination only on actual return publication. The trapping terminal
/// retains its local, parameter and trap operand; the successful structural
/// alternative retains only its delivery. This function does not insert a
/// terminal vacancy, infer an actual successful run, or claim that a static
/// boundary is a reachable failed cut. A separate all-cut proof must bind
/// those boundaries to original-MIR control, cut order and terminal suffixes
/// before these colors can authorize a plan.
pub(super) fn trap_lifetime_paths_proposal(
    plan: &super::plan::NativePlanV1<'_>,
) -> Result<TrapLifetimePaths, ()> {
    let shape = super::plan::trap_structure(plan).map_err(|_| ())?;
    super::validate::relationships(plan).map_err(|_| ())?;
    super::validate::edges(plan).map_err(|_| ())?;
    let sites = trap_sites(plan)?;
    if sites.len() != 14 {
        return Err(());
    }
    let index = |operation: usize, role: SiteRole| -> Result<u16, ()> {
        let mut found = sites
            .iter()
            .enumerate()
            .filter(|(_, site)| site.key.operation as usize == operation && site.role == role);
        let index = found.next().ok_or(())?.0;
        if found.next().is_some() {
            return Err(());
        }
        let index = u32::try_from(index).map_err(|_| ())?;
        1u16.checked_shl(index).ok_or(())
    };
    let [field0, field1] = plan
        .operations
        .get(shape.seed_record)
        .ok_or(())?
        .children
        .as_slice()
    else {
        return Err(());
    };
    let [left, right] = plan
        .operations
        .get(shape.step_binary)
        .ok_or(())?
        .children
        .as_slice()
    else {
        return Err(());
    };
    let seed = index(shape.seed_call, SiteRole::CallResult)?;
    let f0 = index(*field0, SiteRole::Expression)?;
    let f1 = index(*field1, SiteRole::Expression)?;
    let builder = index(shape.seed_record, SiteRole::RecordBuild)?;
    let local = index(shape.initial_let, SiteRole::Local)?;
    let assigned = index(shape.assigned_value, SiteRole::Expression)?;
    let step = index(shape.step_call, SiteRole::CallResult)?;
    let argument = index(shape.call_argument, SiteRole::CallArgument)?;
    let parameter = index(shape.step_entry, SiteRole::Parameter)?;
    let lhs = index(*left, SiteRole::Expression)?;
    let rhs = index(*right, SiteRole::Expression)?;
    let trap_operand = index(shape.step_binary, SiteRole::TrapOperand)?;
    let result = index(shape.step_binary, SiteRole::Expression)?;
    let delivery = index(shape.root_return, SiteRole::ReturnDelivery)?;

    // The source's written initializer order determines the FA6 field-copy
    // subsequence. This is a static check: the values and generations remain
    // obligations of the actual interpreter/native local replay.
    let builder_actions = [
        TrapBuilderAction::Reserve,
        TrapBuilderAction::Partial {
            child: *field0,
            field: 1,
            before: 0,
            after: 2,
        },
        TrapBuilderAction::Vacate { child: *field0 },
        TrapBuilderAction::Partial {
            child: *field1,
            field: 0,
            before: 2,
            after: 3,
        },
        TrapBuilderAction::Vacate { child: *field1 },
        TrapBuilderAction::Available,
    ];
    validate_trap_builder_actions(plan, &builder_actions)?;

    #[derive(Clone, Copy)]
    // Materialize represents the destination RESERVE after its successful
    // publication cut; the held color does not itself publish AVAILABLE.
    enum Action {
        Hold(u16),
        Start(u16),
        Materialize(u16),
        End(u16),
        Abandon(u16),
    }
    fn apply(state: &mut TrapLifetimeBoundary, action: Action) -> Result<(), ()> {
        let bit = match action {
            Action::Hold(bit)
            | Action::Start(bit)
            | Action::Materialize(bit)
            | Action::End(bit)
            | Action::Abandon(bit) => bit,
        };
        if bit.count_ones() != 1
            || state.held & state.live != 0
            || (state.held | state.live) & !state.seen != 0
        {
            return Err(());
        }
        match action {
            Action::Hold(_) if state.seen & bit == 0 => {
                state.held |= bit;
                state.seen |= bit;
            }
            Action::Start(_) if state.seen & bit == 0 => {
                state.live |= bit;
                state.seen |= bit;
            }
            Action::Materialize(_) if state.held & bit != 0 && state.live & bit == 0 => {
                state.held &= !bit;
                state.live |= bit;
            }
            Action::End(_) if state.live & bit != 0 => state.live &= !bit,
            // A terminal activation leave releases the static hold only; it
            // is not a vacancy or any other carrier transition.
            Action::Abandon(_) if state.held & bit != 0 => state.held &= !bit,
            _ => return Err(()),
        }
        Ok(())
    }
    fn advance(
        rows: &mut Vec<TrapLifetimeBoundary>,
        state: &mut TrapLifetimeBoundary,
        actions: &[Action],
    ) -> Result<(), ()> {
        for &action in actions {
            apply(state, action)?;
            if rows.len() >= 32 {
                return Err(());
            }
            rows.push(*state);
        }
        Ok(())
    }
    let mut common = Vec::new();
    common.try_reserve_exact(32).map_err(|_| ())?;
    let mut state = TrapLifetimeBoundary::default();
    common.push(state);
    advance(
        &mut common,
        &mut state,
        &[
            Action::Hold(seed),
            Action::Start(f0),
            Action::Start(f1),
            Action::Start(builder),
            Action::End(f0),
            Action::End(f1),
            Action::Materialize(seed),
            Action::End(builder),
            Action::Start(local),
            Action::End(seed),
            Action::Start(assigned),
            Action::End(assigned),
            Action::Start(argument),
            Action::Hold(step),
            Action::Start(parameter),
            Action::End(argument),
            Action::Start(lhs),
            Action::Start(rhs),
        ],
    )?;
    let mut trap = Vec::new();
    trap.try_reserve_exact(32).map_err(|_| ())?;
    trap.extend_from_slice(&common);
    let mut trap_state = state;
    advance(
        &mut trap,
        &mut trap_state,
        &[
            Action::Start(trap_operand),
            Action::End(rhs),
            Action::End(lhs),
            Action::Abandon(step),
        ],
    )?;
    if trap_state.held != 0 || trap_state.live != (local | parameter | trap_operand) {
        return Err(());
    }
    let mut success = common;
    let mut success_state = state;
    advance(
        &mut success,
        &mut success_state,
        &[
            Action::End(rhs),
            Action::End(lhs),
            Action::Start(result),
            Action::Materialize(step),
            Action::End(result),
            Action::End(parameter),
            Action::Start(delivery),
            Action::End(step),
            Action::End(local),
        ],
    )?;
    if success_state.held != 0 || success_state.live != delivery {
        return Err(());
    }

    // Bind every nominal cut, including the six exact Task-growth cuts, to
    // its source-derived pre-transition lifetime state. Configured failure
    // retains this state; this proposal does not fabricate the LIMIT_STOP or
    // assert that an arbitrary cut can fail under a particular limit.
    use super::plan::CutKind;
    let (book, reaches_trap) = super::geometry::trap_neighbors(plan, 1264)?;
    super::validate::trap_neighbors(plan, 1264, &book, reaches_trap).map_err(|_| ())?;
    if !reaches_trap || book.rows().len() != 21 {
        return Err(());
    }
    let mut nominal_cuts = Vec::new();
    nominal_cuts.try_reserve_exact(52).map_err(|_| ())?;
    let mut push = |operation: usize,
                    kind: CutKind,
                    boundary: usize,
                    storage_row: Option<usize>|
     -> Result<(), ()> {
        let retained = *trap.get(boundary).ok_or(())?;
        if let Some(index) = storage_row {
            let row = book.rows().get(index).ok_or(())?;
            if kind != CutKind::LogicalStorage || row.operation != operation || !row.succeeded {
                return Err(());
            }
        } else if kind == CutKind::LogicalStorage {
            return Err(());
        }
        if nominal_cuts.len() >= 52 {
            return Err(());
        }
        let builder_state = if retained.seen & builder == 0 {
            TrapBuilderCutState::NotReserved
        } else if retained.live & builder == 0 {
            TrapBuilderCutState::Transferred
        } else if operation == shape.seed_record && storage_row == Some(12) {
            if retained.live & (f0 | f1) != 0 {
                return Err(());
            }
            TrapBuilderCutState::PartialMask3
        } else if operation == shape.seed_return && storage_row == Some(13) {
            if retained.live & (f0 | f1) != 0 {
                return Err(());
            }
            TrapBuilderCutState::AvailableMask3
        } else {
            return Err(());
        };
        nominal_cuts.push(TrapCutBoundary {
            operation,
            kind,
            storage_row,
            retained,
            builder: builder_state,
        });
        Ok(())
    };
    macro_rules! f {
        ($op:expr,$state:expr) => {
            push($op, CutKind::Fuel, $state, None)?
        };
    }
    macro_rules! c {
        ($op:expr,$state:expr) => {
            push($op, CutKind::CallDepth, $state, None)?
        };
    }
    macro_rules! e {
        ($op:expr,$state:expr) => {
            push($op, CutKind::ExpressionDepth, $state, None)?
        };
    }
    macro_rules! s {
        ($op:expr,$state:expr,$row:expr) => {
            push($op, CutKind::LogicalStorage, $state, Some($row))?
        };
    }
    f!(shape.root_entry, 0);
    c!(shape.root_entry, 0);
    s!(shape.root_entry, 0, 0);
    s!(shape.root_entry, 0, 1);
    f!(shape.initial_let, 0);
    s!(shape.initial_let, 0, 2);
    s!(shape.initial_let, 0, 3);
    s!(shape.initial_let, 0, 4);
    f!(shape.seed_call, 0);
    e!(shape.seed_call, 0);
    // Entry fuel, depth, and frame cuts occur before ACTIVATION_ENTER and
    // therefore before the associated call-result hold exists.
    f!(shape.seed_entry, 0);
    c!(shape.seed_entry, 0);
    s!(shape.seed_entry, 0, 5);
    f!(shape.seed_return, 1);
    s!(shape.seed_return, 1, 6);
    f!(shape.seed_record, 1);
    e!(shape.seed_record, 1);
    s!(shape.seed_record, 1, 7);
    s!(shape.seed_record, 1, 8);
    f!(*field0, 1);
    e!(*field0, 1);
    s!(*field0, 1, 9);
    f!(*field1, 2);
    e!(*field1, 2);
    s!(*field1, 2, 10);
    s!(shape.seed_record, 3, 11);
    s!(shape.seed_record, 6, 12);
    s!(shape.seed_return, 6, 13);
    s!(shape.initial_let, 8, 14);
    f!(shape.assignment, 10);
    f!(shape.assigned_value, 10);
    e!(shape.assigned_value, 10);
    s!(shape.assigned_value, 10, 15);
    s!(shape.assignment, 11, 16);
    f!(shape.root_return, 12);
    f!(shape.step_call, 12);
    e!(shape.step_call, 12);
    f!(shape.call_argument, 12);
    e!(shape.call_argument, 12);
    s!(shape.call_argument, 12, 17);
    f!(shape.step_entry, 13);
    c!(shape.step_entry, 13);
    s!(shape.step_entry, 13, 18);
    f!(shape.step_return, 16);
    f!(shape.step_binary, 16);
    e!(shape.step_binary, 16);
    f!(*left, 16);
    e!(*left, 16);
    s!(*left, 16, 19);
    f!(*right, 17);
    e!(*right, 17);
    s!(*right, 17, 20);
    if nominal_cuts.len() != 52
        || nominal_cuts
            .iter()
            .filter(|cut| cut.kind == CutKind::Fuel)
            .count()
            != 18
        || nominal_cuts
            .iter()
            .filter(|cut| cut.kind == CutKind::CallDepth)
            .count()
            != 3
        || nominal_cuts
            .iter()
            .filter(|cut| cut.kind == CutKind::ExpressionDepth)
            .count()
            != 10
        || nominal_cuts
            .iter()
            .filter(|cut| cut.kind == CutKind::LogicalStorage)
            .count()
            != 21
    {
        return Err(());
    }

    // Interference is derived from the states of each separate path. A first
    // failed cut retains the corresponding pre-transition state; stop and
    // activation-leave records add no slot write or new coexistence edge.
    // That suffix property and exact cut placement require separate proof.
    let mut edges = Vec::new();
    edges.try_reserve_exact(91).map_err(|_| ())?;
    for row in trap.iter().chain(&success) {
        let active = row.held | row.live;
        for left in 0..sites.len() {
            if active & (1u16 << left) == 0 {
                continue;
            }
            for right in left + 1..sites.len() {
                if active & (1u16 << right) == 0 {
                    continue;
                }
                let edge = (
                    u16::try_from(left).map_err(|_| ())?,
                    u16::try_from(right).map_err(|_| ())?,
                );
                if let Err(position) = edges.binary_search(&edge) {
                    edges.insert(position, edge);
                }
            }
        }
    }
    validate_trap_structural_success_interference(plan, &sites, &edges)?;
    let mut keys = Vec::new();
    keys.try_reserve_exact(sites.len()).map_err(|_| ())?;
    keys.extend(sites.iter().map(|site| site.key));
    let colors = color(&keys, &edges)?;
    validate_trap_structural_colors(plan, &sites, &edges, &colors)?;
    Ok(TrapLifetimePaths {
        sites,
        edges,
        colors,
        trap,
        success,
        nominal_cuts,
    })
}

/// Independent check of the candidate graph's lowest-free coloring. This
/// cannot establish graph completeness, every failed-cut suffix, or a seal.
pub(super) fn validate_trap_structural_colors(
    plan: &super::plan::NativePlanV1<'_>,
    sites: &[Site],
    edges: &[(u16, u16)],
    colors: &[u16],
) -> Result<(), ()> {
    validate_trap_structural_success_interference(plan, sites, edges)?;
    if colors.len() != sites.len() {
        return Err(());
    }
    for (index, &selected) in colors.iter().enumerate() {
        if selected >= 16 {
            return Err(());
        }
        let occupied = |candidate: u16| -> bool {
            edges.iter().any(|&(left, right)| {
                usize::from(right) == index && colors.get(usize::from(left)) == Some(&candidate)
            })
        };
        if occupied(selected) || (0..selected).any(|candidate| !occupied(candidate)) {
            return Err(());
        }
    }
    Ok(())
}

/// Check only whether already populated slot-site descriptors agree with a
/// supplied, source-bound trap coloring. This is a compatibility diagnostic:
/// it does not validate the graph, operation templates, lifecycle exits, cut
/// prefixes, or event operands, and cannot authorize a plan or native entry.
pub(super) fn trap_fragment_colors_match(
    plan: &super::plan::NativePlanV1<'_>,
    sites: &[Site],
    colors: &[u16],
) -> Result<usize, ()> {
    use super::plan::SlotRole;
    if sites != trap_sites(plan)?
        || colors.len() != sites.len()
        || colors.iter().any(|&color| color >= 16)
    {
        return Err(());
    }
    let mut checked = 0usize;
    for (operation, node) in plan.operations.iter().enumerate() {
        let Some(facts) = node.facts.as_ref() else {
            continue;
        };
        for slot in &facts.slots {
            let role = match slot.role {
                SlotRole::Parameter => SiteRole::Parameter,
                SlotRole::Local => SiteRole::Local,
                SlotRole::Expression => SiteRole::Expression,
                SlotRole::RecordBuild => SiteRole::RecordBuild,
                SlotRole::CallArgument => SiteRole::CallArgument,
                SlotRole::CallResult => SiteRole::CallResult,
                SlotRole::ReturnDelivery => SiteRole::ReturnDelivery,
                SlotRole::TrapOperand => SiteRole::TrapOperand,
                SlotRole::ControlValue => SiteRole::ControlValue,
            };
            if slot.operation != operation || slot.owner_function != node.function {
                return Err(());
            }
            let mut matches = sites.iter().zip(colors).filter(|(site, _)| {
                site.key.operation as usize == operation
                    && site.role == role
                    && site.subject == slot.subject
            });
            let (_, color) = matches.next().ok_or(())?;
            if matches.next().is_some() || *color != slot.color {
                return Err(());
            }
            checked = checked.checked_add(1).ok_or(())?;
        }
    }
    if checked == 0 {
        return Err(());
    }
    Ok(checked)
}

/// Negative-control graph omitting the mandatory exclusive future-result
/// holds. Its coloring must not be used by a plan or replay validator. A hold
/// is not a carrier RESERVE, but it still interferes with live generations.
pub(super) fn trap_live_only_colors_proposal(
    plan: &super::plan::NativePlanV1<'_>,
) -> Result<(Vec<Site>, Vec<(u16, u16)>, Vec<u16>), ()> {
    let paths = trap_lifetime_paths_proposal(plan)?;
    let mut edges = Vec::new();
    edges.try_reserve_exact(91).map_err(|_| ())?;
    for row in paths.trap.iter().chain(&paths.success) {
        if row.held & row.live != 0 || (row.held | row.live) & !row.seen != 0 {
            return Err(());
        }
        for left in 0..paths.sites.len() {
            if row.live & (1u16 << left) == 0 {
                continue;
            }
            for right in left + 1..paths.sites.len() {
                if row.live & (1u16 << right) == 0 {
                    continue;
                }
                let edge = (
                    u16::try_from(left).map_err(|_| ())?,
                    u16::try_from(right).map_err(|_| ())?,
                );
                if let Err(position) = edges.binary_search(&edge) {
                    edges.insert(position, edge);
                }
            }
        }
    }
    let mut keys = Vec::new();
    keys.try_reserve_exact(paths.sites.len()).map_err(|_| ())?;
    keys.extend(paths.sites.iter().map(|site| site.key));
    let colors = color(&keys, &edges)?;
    Ok((paths.sites, edges, colors))
}

/// Static candidate for the ancestry of one first-failed cut. Operations are
/// ordered from the stopped item outward; leaves are ordered innermost first.
/// These are not actual events, work IDs, activation IDs, or a replay seal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct TrapStopShape {
    pub(super) cut_index: usize,
    pub(super) stopped_operation: usize,
    pub(super) open_ancestors: Vec<usize>,
    pub(super) leaves: Vec<(u32, Option<usize>)>,
    pub(super) retained: TrapLifetimeBoundary,
    pub(super) builder: TrapBuilderCutState,
}

/// Derive stop ancestry for the candidate nominal-prefix cuts. The exact
/// linear closure and its unique static parent relations come from approved
/// MIR/FA3, not an observed trapping execution. In particular, an entry's
/// fuel, depth, and frame cut precede its `ACTIVATION_ENTER`; the root's
/// later Drive-growth cut follows it. This proposal neither establishes that
/// each candidate cut can be the first failure under admissible limits nor
/// validates event operands, actual state, or a complete terminal suffix.
pub(super) fn trap_stop_shapes_proposal(
    plan: &super::plan::NativePlanV1<'_>,
) -> Result<Vec<TrapStopShape>, ()> {
    use super::plan::CutKind;
    let shape = super::plan::trap_structure(plan).map_err(|_| ())?;
    super::validate::relationships(plan).map_err(|_| ())?;
    let paths = trap_lifetime_paths_proposal(plan)?;
    let mut rows = Vec::new();
    rows.try_reserve_exact(paths.nominal_cuts.len())
        .map_err(|_| ())?;
    for (cut_index, cut) in paths.nominal_cuts.iter().enumerate() {
        let mut ancestors = Vec::new();
        ancestors
            .try_reserve_exact(plan.operations.len())
            .map_err(|_| ())?;
        let mut current = cut.operation;
        loop {
            let id = u32::try_from(current).map_err(|_| ())?;
            let mut matching = plan.relationships.iter().filter(|row| row.operation == id);
            let relation = matching.next().ok_or(())?;
            if matching.next().is_some() {
                return Err(());
            }
            if relation.parent_operation == u32::MAX {
                if current != shape.root_entry {
                    return Err(());
                }
                break;
            }
            let parent = usize::try_from(relation.parent_operation).map_err(|_| ())?;
            if parent == cut.operation
                || ancestors.contains(&parent)
                || parent >= plan.operations.len()
            {
                return Err(());
            }
            ancestors.push(parent);
            current = parent;
        }
        let node = plan.operations.get(cut.operation).ok_or(())?;
        let root_live = cut.operation != shape.root_entry
            || (cut.kind == CutKind::LogicalStorage && cut.storage_row == Some(1));
        let callee_live = node.function != plan.root
            && cut.operation != shape.seed_entry
            && cut.operation != shape.step_entry;
        if !root_live && callee_live {
            return Err(());
        }
        let mut leaves = Vec::new();
        leaves.try_reserve_exact(2).map_err(|_| ())?;
        if callee_live {
            let ancestor = ancestors
                .iter()
                .copied()
                .find(|&index| plan.operations[index].function == node.function);
            leaves.push((u32::try_from(node.function.0).map_err(|_| ())?, ancestor));
        }
        if root_live {
            let ancestor = ancestors
                .iter()
                .copied()
                .find(|&index| plan.operations[index].function == plan.root);
            leaves.push((u32::try_from(plan.root.0).map_err(|_| ())?, ancestor));
        }
        rows.push(TrapStopShape {
            cut_index,
            stopped_operation: cut.operation,
            open_ancestors: ancestors,
            leaves,
            retained: cut.retained,
            builder: cut.builder,
        });
    }
    if rows.len() != 52 {
        return Err(());
    }
    Ok(rows)
}

/// A candidate nonzero one-dimensional limit that would first reject the
/// indicated cut, assuming the preceding candidate cuts are the approved
/// execution prefix and all other limits are sufficiently high.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct TrapFirstFailure {
    pub(super) cut_index: usize,
    pub(super) kind: super::plan::CutKind,
    pub(super) limit: u64,
    pub(super) attempted: u64,
    pub(super) prior_maximum: u64,
}

/// Identify potential first-failure boundaries, not actual executions. The
/// preceding occurrences and storage sequence are the detached proposals;
/// their independent original-MIR and dynamic-replay proof remains required.
/// The first fuel charge cannot fail with a valid nonzero limit, and a later
/// depth/storage request can fail first only when its attempted value exceeds
/// every earlier request of the same kind.
pub(super) fn trap_first_failures_proposal(
    plan: &super::plan::NativePlanV1<'_>,
) -> Result<Vec<TrapFirstFailure>, ()> {
    use super::plan::{CutKind, PlanRole};
    let paths = trap_lifetime_paths_proposal(plan)?;
    let stops = trap_stop_shapes_proposal(plan)?;
    let (book, reaches_trap) = super::geometry::trap_neighbors(plan, 1_264)?;
    super::validate::trap_neighbors(plan, 1_264, &book, reaches_trap).map_err(|_| ())?;
    if !reaches_trap || stops.len() != paths.nominal_cuts.len() {
        return Err(());
    }
    let mut maxima = [0_u64; 4];
    let mut fuel = 0_u64;
    let mut proposals = Vec::new();
    proposals
        .try_reserve_exact(paths.nominal_cuts.len())
        .map_err(|_| ())?;
    for (index, (cut, stop)) in paths.nominal_cuts.iter().zip(&stops).enumerate() {
        if stop.cut_index != index || stop.stopped_operation != cut.operation {
            return Err(());
        }
        let node = plan.operations.get(cut.operation).ok_or(())?;
        let (which, attempted) = match cut.kind {
            CutKind::Fuel => {
                fuel = fuel.checked_add(1).ok_or(())?;
                (0, fuel)
            }
            CutKind::CallDepth => {
                if node.role != PlanRole::Entry {
                    return Err(());
                }
                (1, if node.function == plan.root { 1 } else { 2 })
            }
            CutKind::ExpressionDepth => {
                if node.role != PlanRole::Expression {
                    return Err(());
                }
                let mut depth = 1_u64;
                for &ancestor in &stop.open_ancestors {
                    let parent = plan.operations.get(ancestor).ok_or(())?;
                    if parent.function != node.function || parent.role != PlanRole::Expression {
                        break;
                    }
                    depth = depth.checked_add(1).ok_or(())?;
                }
                (2, depth)
            }
            CutKind::LogicalStorage => {
                let row = book.rows().get(cut.storage_row.ok_or(())?).ok_or(())?;
                if row.operation != cut.operation || !row.succeeded {
                    return Err(());
                }
                (3, row.prospective_bytes)
            }
        };
        let prior_maximum = maxima[which];
        if attempted > prior_maximum && attempted > 1 {
            proposals.push(TrapFirstFailure {
                cut_index: index,
                kind: cut.kind,
                limit: attempted - 1,
                attempted,
                prior_maximum,
            });
        }
        maxima[which] = prior_maximum.max(attempted);
    }
    if fuel != 18 {
        return Err(());
    }
    Ok(proposals)
}

/// Semantic shape only; actual work/activation identities and terminal
/// accounting must be bound by independent replay before acceptance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum TrapStopEvent {
    LimitStop {
        kind: super::plan::CutKind,
        current: u64,
        attempted: u64,
    },
    ActivationLeave {
        function: u32,
        stopped_operation: usize,
        ancestor: Option<usize>,
    },
    Terminal,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct TrapStopSuffixShape {
    pub(super) cut_index: usize,
    pub(super) events: Vec<TrapStopEvent>,
    /// Static state after all activation leaves. Dropping a hold here does
    /// not emit an event or change the live carrier generations.
    pub(super) terminal_retained: TrapLifetimeBoundary,
}

/// Propose the limit suffix for every modeled one-dimensional first failure.
/// No slot action occurs in this suffix. The static function and ancestor
/// identities here are not dynamic activation IDs or emitted event payloads.
pub(super) fn trap_stop_suffixes_proposal(
    plan: &super::plan::NativePlanV1<'_>,
) -> Result<Vec<TrapStopSuffixShape>, ()> {
    use super::plan::CutKind;
    let paths = trap_lifetime_paths_proposal(plan)?;
    let stops = trap_stop_shapes_proposal(plan)?;
    let failures = trap_first_failures_proposal(plan)?;
    let (book, reached) = super::geometry::trap_neighbors(plan, 1_264)?;
    super::validate::trap_neighbors(plan, 1_264, &book, reached).map_err(|_| ())?;
    if !reached {
        return Err(());
    }
    let shape = super::plan::trap_structure(plan).map_err(|_| ())?;
    let hold_bit = |operation: usize| -> Result<u16, ()> {
        let index = paths
            .sites
            .iter()
            .position(|site| {
                site.key.operation as usize == operation && site.role == SiteRole::CallResult
            })
            .ok_or(())?;
        1u16.checked_shl(u32::try_from(index).map_err(|_| ())?)
            .ok_or(())
    };
    let seed_hold = hold_bit(shape.seed_call)?;
    let step_hold = hold_bit(shape.step_call)?;
    let mut suffixes = Vec::new();
    suffixes.try_reserve_exact(failures.len()).map_err(|_| ())?;
    for failure in &failures {
        let cut = paths.nominal_cuts.get(failure.cut_index).ok_or(())?;
        let stop = stops.get(failure.cut_index).ok_or(())?;
        if cut.kind != failure.kind || stop.stopped_operation != cut.operation {
            return Err(());
        }
        let current = match cut.kind {
            CutKind::Fuel | CutKind::CallDepth | CutKind::ExpressionDepth => {
                failure.attempted.checked_sub(1).ok_or(())?
            }
            CutKind::LogicalStorage => {
                let row = book.rows().get(cut.storage_row.ok_or(())?).ok_or(())?;
                if row.operation != cut.operation || row.prospective_bytes != failure.attempted {
                    return Err(());
                }
                row.current_bytes
            }
        };
        let mut events = Vec::new();
        events.try_reserve_exact(4).map_err(|_| ())?;
        events.push(TrapStopEvent::LimitStop {
            kind: cut.kind,
            current,
            attempted: failure.attempted,
        });
        let mut terminal_retained = stop.retained;
        for &(function, ancestor) in &stop.leaves {
            events.push(TrapStopEvent::ActivationLeave {
                function,
                stopped_operation: cut.operation,
                ancestor,
            });
            let callee_hold = if usize::try_from(function).map_err(|_| ())?
                == plan.operations[shape.seed_entry].function.0
            {
                seed_hold
            } else if usize::try_from(function).map_err(|_| ())?
                == plan.operations[shape.step_entry].function.0
            {
                step_hold
            } else if usize::try_from(function).map_err(|_| ())? == plan.root.0 {
                0
            } else {
                return Err(());
            };
            if callee_hold != 0 {
                if terminal_retained.held & callee_hold == 0 {
                    return Err(());
                }
                terminal_retained.held &= !callee_hold;
            }
        }
        if terminal_retained.held != 0 {
            return Err(());
        }
        events.push(TrapStopEvent::Terminal);
        if events.len() > 4 {
            return Err(());
        }
        suffixes.push(TrapStopSuffixShape {
            cut_index: failure.cut_index,
            events,
            terminal_retained,
        });
    }
    Ok(suffixes)
}

/// Independently check the detached trap cut list against the admitted MIR
/// sites, the EV2 cut owners, and FA6's builder custody order. This explicit
/// path model does not call the cut-list producer. Its color holds are static
/// reservations, not carrier writes; dynamic values, generations, actual
/// events, first-failure feasibility and terminal replay remain unproved.
pub(super) fn validate_trap_cut_prefix_proposal(
    plan: &super::plan::NativePlanV1<'_>,
    cuts: &[TrapCutBoundary],
) -> Result<(), ()> {
    use super::plan::CutKind;
    let shape = super::plan::trap_structure(plan).map_err(|_| ())?;
    super::validate::relationships(plan).map_err(|_| ())?;
    super::validate::edges(plan).map_err(|_| ())?;
    let sites = trap_sites(plan)?;
    let bit = |operation: usize, role: SiteRole| -> Result<u16, ()> {
        let mut matching = sites
            .iter()
            .enumerate()
            .filter(|(_, site)| site.key.operation as usize == operation && site.role == role);
        let index = matching.next().ok_or(())?.0;
        if matching.next().is_some() {
            return Err(());
        }
        1u16.checked_shl(u32::try_from(index).map_err(|_| ())?)
            .ok_or(())
    };
    let [first, second] = plan
        .operations
        .get(shape.seed_record)
        .ok_or(())?
        .children
        .as_slice()
    else {
        return Err(());
    };
    let [left, right] = plan
        .operations
        .get(shape.step_binary)
        .ok_or(())?
        .children
        .as_slice()
    else {
        return Err(());
    };
    let seed = bit(shape.seed_call, SiteRole::CallResult)?;
    let first_bit = bit(*first, SiteRole::Expression)?;
    let second_bit = bit(*second, SiteRole::Expression)?;
    let builder = bit(shape.seed_record, SiteRole::RecordBuild)?;
    let local = bit(shape.initial_let, SiteRole::Local)?;
    let assigned = bit(shape.assigned_value, SiteRole::Expression)?;
    let step = bit(shape.step_call, SiteRole::CallResult)?;
    let argument = bit(shape.call_argument, SiteRole::CallArgument)?;
    let parameter = bit(shape.step_entry, SiteRole::Parameter)?;
    let lhs = bit(*left, SiteRole::Expression)?;
    let before_builder = seed | first_bit | second_bit;
    let after_builder = before_builder | builder;
    let after_local = after_builder | local;
    let after_assignment = after_local | assigned;
    let after_argument = after_assignment | argument;
    let after_call = after_argument | step;
    let after_parameter = after_call | parameter;
    let after_lhs = after_parameter | lhs;
    let state = |held, live, seen| TrapLifetimeBoundary { held, live, seen };
    let initial = state(0, 0, 0);
    let seed_held = state(seed, 0, seed);
    let first_live = state(seed, first_bit, seed | first_bit);
    let both_live = state(seed, first_bit | second_bit, before_builder);
    let builder_live = state(seed, builder, after_builder);
    let seed_live = state(0, seed, after_builder);
    let local_live = state(0, local, after_local);
    let rhs_live = state(0, local | assigned, after_assignment);
    let assigned_done = state(0, local, after_assignment);
    let argument_live = state(0, local | argument, after_argument);
    let parameter_live = state(step, local | parameter, after_parameter);
    let lhs_live = state(step, local | parameter | lhs, after_lhs);
    let (book, reached) = super::geometry::trap_neighbors(plan, 1_264)?;
    super::validate::trap_neighbors(plan, 1_264, &book, reached).map_err(|_| ())?;
    if !reached {
        return Err(());
    }
    let mut index = 0usize;
    let mut expect = |operation, kind, storage_row, retained, builder_state| -> Result<(), ()> {
        let row = cuts.get(index).ok_or(())?;
        if row.operation != operation
            || row.kind != kind
            || row.storage_row != storage_row
            || row.retained != retained
            || row.builder != builder_state
        {
            return Err(());
        }
        if let Some(storage_index) = storage_row {
            let storage = book.rows().get(storage_index).ok_or(())?;
            if kind != CutKind::LogicalStorage
                || storage.operation != operation
                || !storage.succeeded
            {
                return Err(());
            }
        } else if kind == CutKind::LogicalStorage {
            return Err(());
        }
        index = index.checked_add(1).ok_or(())?;
        Ok(())
    };
    use TrapBuilderCutState::{
        AvailableMask3 as A, NotReserved as N, PartialMask3 as P, Transferred as T,
    };
    macro_rules! f {
        ($op:expr,$state:expr,$b:expr) => {
            expect($op, CutKind::Fuel, None, $state, $b)?
        };
    }
    macro_rules! c {
        ($op:expr,$state:expr,$b:expr) => {
            expect($op, CutKind::CallDepth, None, $state, $b)?
        };
    }
    macro_rules! e {
        ($op:expr,$state:expr,$b:expr) => {
            expect($op, CutKind::ExpressionDepth, None, $state, $b)?
        };
    }
    macro_rules! s {
        ($op:expr,$state:expr,$b:expr,$row:expr) => {
            expect($op, CutKind::LogicalStorage, Some($row), $state, $b)?
        };
    }
    f!(shape.root_entry, initial, N);
    c!(shape.root_entry, initial, N);
    s!(shape.root_entry, initial, N, 0);
    s!(shape.root_entry, initial, N, 1);
    f!(shape.initial_let, initial, N);
    s!(shape.initial_let, initial, N, 2);
    s!(shape.initial_let, initial, N, 3);
    s!(shape.initial_let, initial, N, 4);
    f!(shape.seed_call, initial, N);
    e!(shape.seed_call, initial, N);
    f!(shape.seed_entry, initial, N);
    c!(shape.seed_entry, initial, N);
    s!(shape.seed_entry, initial, N, 5);
    f!(shape.seed_return, seed_held, N);
    s!(shape.seed_return, seed_held, N, 6);
    f!(shape.seed_record, seed_held, N);
    e!(shape.seed_record, seed_held, N);
    s!(shape.seed_record, seed_held, N, 7);
    s!(shape.seed_record, seed_held, N, 8);
    f!(*first, seed_held, N);
    e!(*first, seed_held, N);
    s!(*first, seed_held, N, 9);
    f!(*second, first_live, N);
    e!(*second, first_live, N);
    s!(*second, first_live, N, 10);
    s!(shape.seed_record, both_live, N, 11);
    s!(shape.seed_record, builder_live, P, 12);
    s!(shape.seed_return, builder_live, A, 13);
    s!(shape.initial_let, seed_live, T, 14);
    f!(shape.assignment, local_live, T);
    f!(shape.assigned_value, local_live, T);
    e!(shape.assigned_value, local_live, T);
    s!(shape.assigned_value, local_live, T, 15);
    s!(shape.assignment, rhs_live, T, 16);
    f!(shape.root_return, assigned_done, T);
    f!(shape.step_call, assigned_done, T);
    e!(shape.step_call, assigned_done, T);
    f!(shape.call_argument, assigned_done, T);
    e!(shape.call_argument, assigned_done, T);
    s!(shape.call_argument, assigned_done, T, 17);
    f!(shape.step_entry, argument_live, T);
    c!(shape.step_entry, argument_live, T);
    s!(shape.step_entry, argument_live, T, 18);
    f!(shape.step_return, parameter_live, T);
    f!(shape.step_binary, parameter_live, T);
    e!(shape.step_binary, parameter_live, T);
    f!(*left, parameter_live, T);
    e!(*left, parameter_live, T);
    s!(*left, parameter_live, T, 19);
    f!(*right, lhs_live, T);
    e!(*right, lhs_live, T);
    s!(*right, lhs_live, T, 20);
    if index != cuts.len() || index != 52 {
        return Err(());
    }
    Ok(())
}

/// Necessary interference checks at the 52 independently checked nominal
/// trap cut prefixes. A static hold occupies its future color even though it
/// has not created a carrier generation. This does not establish graph
/// completeness at non-cut boundaries or on other paths, dynamic generations,
/// sixteen-row fit, a budget proof, or a plan seal.
///
/// The bounded graph scan below visits at most 52 * (14 * 13 / 2) prefix
/// pairs and, for each of 14 sites, at most 16 * 91 coloring-edge probes.
/// The preceding source/geometry validation and these checks still need to be
/// charged to the shared plan-validation budget before authorization.
pub(super) fn validate_trap_cut_interference(
    plan: &super::plan::NativePlanV1<'_>,
    cuts: &[TrapCutBoundary],
    edges: &[(u16, u16)],
    colors: &[u16],
) -> Result<(), ()> {
    validate_trap_cut_prefix_proposal(plan, cuts)?;
    let sites = trap_sites(plan)?;
    if sites.len() != 14
        || colors.len() != sites.len()
        || edges.len() > 91
        || edges.windows(2).any(|pair| pair[0] >= pair[1])
    {
        return Err(());
    }
    for &(left, right) in edges {
        if left >= right || usize::from(right) >= sites.len() {
            return Err(());
        }
    }
    if colors.iter().any(|&value| value >= 16) {
        return Err(());
    }
    for cut in cuts {
        let row = cut.retained;
        let valid_bits = (1u16 << sites.len()) - 1;
        if row.held & row.live != 0
            || (row.held | row.live) & !row.seen != 0
            || row.seen & !valid_bits != 0
        {
            return Err(());
        }
        let active = row.held | row.live;
        for left in 0..sites.len() {
            if active & (1u16 << left) == 0 {
                continue;
            }
            for right in left + 1..sites.len() {
                if active & (1u16 << right) == 0 {
                    continue;
                }
                let pair = (
                    u16::try_from(left).map_err(|_| ())?,
                    u16::try_from(right).map_err(|_| ())?,
                );
                if edges.binary_search(&pair).is_err() || colors[left] == colors[right] {
                    return Err(());
                }
            }
        }
    }
    // Recheck lowest-free selection over the supplied graph without trusting
    // the proposal's color() result. Graph completeness is a separate proof.
    for (index, &chosen) in colors.iter().enumerate() {
        let occupied = |color: u16| {
            edges.iter().any(|&(left, right)| {
                usize::from(right) == index && colors[usize::from(left)] == color
            })
        };
        if occupied(chosen) || (0..chosen).any(|color| !occupied(color)) {
            return Err(());
        }
    }
    Ok(())
}

/// Check candidate suffixes without inventing a slot transition in a terminal
/// chain. This independently checks the cut-prefix table and reconstructs the
/// required suffix shape instead of comparing with the suffix producer. It
/// does not establish cut reachability, validate encoded event operands,
/// independently prove dynamic ancestry, or seal the plan.
pub(super) fn validate_trap_stop_suffix_shapes(
    plan: &super::plan::NativePlanV1<'_>,
    suffixes: &[TrapStopSuffixShape],
) -> Result<(), ()> {
    use super::plan::CutKind;
    let paths = trap_lifetime_paths_proposal(plan)?;
    validate_trap_cut_prefix_proposal(plan, &paths.nominal_cuts)?;
    let stops = trap_stop_shapes_proposal(plan)?;
    let failures = trap_first_failures_proposal(plan)?;
    let (book, reached) = super::geometry::trap_neighbors(plan, 1_264)?;
    super::validate::trap_neighbors(plan, 1_264, &book, reached).map_err(|_| ())?;
    if !reached || suffixes.len() != failures.len() {
        return Err(());
    }
    let shape = super::plan::trap_structure(plan).map_err(|_| ())?;
    for (suffix, failure) in suffixes.iter().zip(&failures) {
        if suffix.cut_index != failure.cut_index {
            return Err(());
        }
        let cut = paths.nominal_cuts.get(suffix.cut_index).ok_or(())?;
        let stop = stops.get(suffix.cut_index).ok_or(())?;
        if cut.kind != failure.kind
            || stop.stopped_operation != cut.operation
            || suffix.events.len() != stop.leaves.len().checked_add(2).ok_or(())?
        {
            return Err(());
        }
        let current = match cut.kind {
            CutKind::Fuel | CutKind::CallDepth | CutKind::ExpressionDepth => {
                failure.attempted.checked_sub(1).ok_or(())?
            }
            CutKind::LogicalStorage => {
                let row = book.rows().get(cut.storage_row.ok_or(())?).ok_or(())?;
                if row.operation != cut.operation || row.prospective_bytes != failure.attempted {
                    return Err(());
                }
                row.current_bytes
            }
        };
        if suffix.events.first()
            != Some(&TrapStopEvent::LimitStop {
                kind: cut.kind,
                current,
                attempted: failure.attempted,
            })
            || suffix.events.last() != Some(&TrapStopEvent::Terminal)
        {
            return Err(());
        }
        let mut expected_terminal = stop.retained;
        for (event, &(function, ancestor)) in suffix.events[1..suffix.events.len() - 1]
            .iter()
            .zip(&stop.leaves)
        {
            if event
                != &(TrapStopEvent::ActivationLeave {
                    function,
                    stopped_operation: cut.operation,
                    ancestor,
                })
            {
                return Err(());
            }
            let function = usize::try_from(function).map_err(|_| ())?;
            let call = if function == plan.operations[shape.seed_entry].function.0 {
                Some(shape.seed_call)
            } else if function == plan.operations[shape.step_entry].function.0 {
                Some(shape.step_call)
            } else if function == plan.root.0 {
                None
            } else {
                return Err(());
            };
            if let Some(call) = call {
                let index = paths
                    .sites
                    .iter()
                    .position(|site| {
                        site.key.operation as usize == call && site.role == SiteRole::CallResult
                    })
                    .ok_or(())?;
                let bit = 1u16
                    .checked_shl(u32::try_from(index).map_err(|_| ())?)
                    .ok_or(())?;
                if expected_terminal.held & bit == 0 {
                    return Err(());
                }
                expected_terminal.held &= !bit;
            }
        }
        if expected_terminal.held != 0 || suffix.terminal_retained != expected_terminal {
            return Err(());
        }
        if !paths.trap.contains(&stop.retained) || stop.retained.held & stop.retained.live != 0 {
            return Err(());
        }
        let active = stop.retained.held | stop.retained.live;
        for left in 0..paths.sites.len() {
            if active & (1u16 << left) == 0 {
                continue;
            }
            for right in left + 1..paths.sites.len() {
                if active & (1u16 << right) != 0 && paths.colors[left] == paths.colors[right] {
                    return Err(());
                }
            }
        }
    }
    Ok(())
}

/// A bounded coloring of the two currently modeled short lifetimes. This is
/// deliberately not a `ValidatedPlan`: event, payload, projection, complete
/// limit and responsibility proofs must still independently pass.
pub(super) struct ShortLiveness<'p, 'a> {
    plan: &'p super::plan::NativePlanV1<'a>,
    sites: Vec<Site>,
    colors: Vec<u16>,
}
impl<'p, 'a> ShortLiveness<'p, 'a> {
    pub(super) fn plan(&self) -> &'p super::plan::NativePlanV1<'a> {
        self.plan
    }
    pub(super) fn sites(&self) -> &[Site] {
        &self.sites
    }
    pub(super) fn colors(&self) -> &[u16] {
        &self.colors
    }
}
pub(super) fn validate_short_liveness<'p, 'a>(
    plan: &'p super::plan::NativePlanV1<'a>,
) -> Result<ShortLiveness<'p, 'a>, ()> {
    use super::geometry::{short_trace, ShortLimits, ShortOutcome};
    let (sites, edges) = short_partial_interference(plan)?;
    let mut keys = Vec::new();
    keys.try_reserve_exact(sites.len()).map_err(|_| ())?;
    keys.extend(sites.iter().map(|site| site.key));
    let colors = color(&keys, &edges)?;
    validate_short_partial(plan, &sites, &edges, &colors)?;
    let nominal = ShortLimits {
        fuel: 4,
        call_depth: 2,
        expression_depth: 2,
        storage: 544,
    };
    let (upper, outcome, fuel) = short_trace(plan, nominal)?;
    if outcome != ShortOutcome::ReturnedFalse
        || fuel != 4
        || upper.current() != 544
        || upper.rows().len() != 7
    {
        return Err(());
    }
    let (lower, outcome, _) = short_trace(
        plan,
        ShortLimits {
            storage: 543,
            ..nominal
        },
    )?;
    let last = lower.rows().last().ok_or(())?;
    if !matches!(outcome, ShortOutcome::StorageLimit { .. })
        || last.current_bytes != 496
        || last.prospective_bytes != 544
        || last.succeeded
    {
        return Err(());
    }
    let (_, outcome, fuel) = short_trace(plan, ShortLimits { fuel: 3, ..nominal })?;
    if !matches!(outcome, ShortOutcome::FuelLimit { .. }) || fuel != 3 {
        return Err(());
    }
    let (_, outcome, fuel) = short_trace(
        plan,
        ShortLimits {
            expression_depth: 1,
            ..nominal
        },
    )?;
    if !matches!(outcome, ShortOutcome::ExpressionDepthLimit { .. }) || fuel != 4 {
        return Err(());
    }
    for call_depth in [1, 2] {
        let (_, outcome, _) = short_trace(
            plan,
            ShortLimits {
                call_depth,
                ..nominal
            },
        )?;
        if outcome != ShortOutcome::ReturnedFalse {
            return Err(());
        }
    }
    for invalid in [
        ShortLimits { fuel: 0, ..nominal },
        ShortLimits {
            call_depth: 0,
            ..nominal
        },
        ShortLimits {
            expression_depth: 0,
            ..nominal
        },
        ShortLimits {
            storage: 0,
            ..nominal
        },
    ] {
        if short_trace(plan, invalid).is_ok() {
            return Err(());
        }
    }
    Ok(ShortLiveness {
        plan,
        sites,
        colors,
    })
}

/// Enumerate exactly the wide-trap closure's static semantic value sites.
/// A designated CallResult color before return is not a carrier generation.
pub(super) fn wide_sites(plan: &super::plan::NativePlanV1<'_>) -> Result<Vec<Site>, ()> {
    use super::plan::PlanRole;
    use crate::{ast::BinaryOp, hir::ExprKind};
    super::validate::structural(plan).map_err(|_| ())?;
    if plan.root.0 != 6 {
        return Err(());
    }
    let mut sites = Vec::new();
    sites.try_reserve_exact(6).map_err(|_| ())?;
    for (index, operation) in plan.operations.iter().enumerate() {
        let id = u32::try_from(index).map_err(|_| ())?;
        let mut insert = |within_operation, role, subject| -> Result<(), ()> {
            if sites.len() >= 6 {
                return Err(());
            }
            sites.push(Site {
                key: ValueSite {
                    operation: id,
                    within_operation,
                },
                role,
                subject,
            });
            Ok(())
        };
        match operation.role {
            PlanRole::Terminator if operation.function.0 == 6 => {
                insert(0, SiteRole::ReturnDelivery, id)?
            }
            PlanRole::Expression => {
                let expression = operation.expression.as_ref().ok_or(())?;
                let role = if matches!(&expression.kind, ExprKind::Call { .. }) {
                    SiteRole::CallResult
                } else {
                    SiteRole::Expression
                };
                insert(0, role, id)?;
                if operation.function.0 == 6
                    && matches!(
                        &expression.kind,
                        ExprKind::Binary {
                            op: BinaryOp::Subtract,
                            ..
                        }
                    )
                {
                    insert(1, SiteRole::TrapOperand, id)?;
                }
            }
            _ => (),
        }
    }
    if sites.len() != 6 || sites.windows(2).any(|pair| pair[0].key >= pair[1].key) {
        return Err(());
    }
    Ok(sites)
}

/// Propose exact pairs simultaneously needed by the nominal wide trap and
/// the generated success branch. The caller must independently verify every
/// pair from the approved MIR and EV2 lifecycle; this is not a plan seal.
pub(super) fn wide_interference(
    plan: &super::plan::NativePlanV1<'_>,
) -> Result<(Vec<Site>, Vec<(u16, u16)>), ()> {
    use crate::{ast::BinaryOp, hir::ExprKind};
    let sites = wide_sites(plan)?;
    let unique = |role| -> Result<usize, ()> {
        let mut found = sites
            .iter()
            .enumerate()
            .filter(|(_, site)| site.role == role);
        let index = found.next().ok_or(())?.0;
        if found.next().is_some() {
            return Err(());
        }
        Ok(index)
    };
    let delivery = unique(SiteRole::ReturnDelivery)?;
    let result = sites
        .iter()
        .position(|site| {
            site.role == SiteRole::Expression
                && matches!(
                    plan.operations
                        .get(site.key.operation as usize)
                        .and_then(|op| op.expression.as_ref())
                        .map(|e| &e.kind),
                    Some(ExprKind::Binary {
                        op: BinaryOp::Subtract,
                        ..
                    })
                )
        })
        .ok_or(())?;
    let trap = unique(SiteRole::TrapOperand)?;
    let call = unique(SiteRole::CallResult)?;
    let binary = plan
        .operations
        .get(sites[result].key.operation as usize)
        .ok_or(())?;
    if binary.children.len() != 2 || binary.children[0] != sites[call].key.operation as usize {
        return Err(());
    }
    let right = sites
        .iter()
        .position(|site| {
            site.role == SiteRole::Expression && site.key.operation as usize == binary.children[1]
        })
        .ok_or(())?;
    let seed = sites
        .iter()
        .position(|site| {
            site.role == SiteRole::Expression
                && plan
                    .operations
                    .get(site.key.operation as usize)
                    .is_some_and(|op| op.function.0 == 5)
        })
        .ok_or(())?;
    let mut edges = Vec::new();
    edges.try_reserve_exact(15).map_err(|_| ())?;
    for a in 0..sites.len() {
        for b in a + 1..sites.len() {
            let pair = [a, b];
            let same = |x: usize, y: usize| pair == [x.min(y), x.max(y)];
            if same(delivery, result)
                || same(trap, call)
                || same(trap, right)
                || same(call, right)
                || same(call, seed)
            {
                edges.push((
                    u16::try_from(a).map_err(|_| ())?,
                    u16::try_from(b).map_err(|_| ())?,
                ));
            }
        }
    }
    Ok((sites, edges))
}

/// Independent event-independent pair check for the wide candidate. It does
/// not verify all limit paths or create a whole NativePlanV1 proof.
pub(super) fn validate_wide_partial(
    plan: &super::plan::NativePlanV1<'_>,
    sites: &[Site],
    edges: &[(u16, u16)],
    colors: &[u16],
) -> Result<(), ()> {
    let retained = super::admit::admit(plan.fixture, plan.root).map_err(|_| ())?;
    validate_wide_partial_retained(plan, &retained, sites, edges, colors)
}

/// Reconstruct the wide occupancy graph from source-bound lifecycle
/// intervals. This is a necessary precondition, not all-cut accounting,
/// replay, physical carrier history, or complete plan validation.
pub(super) fn validate_wide_partial_retained(
    plan: &super::plan::NativePlanV1<'_>,
    retained: &super::super::contract::Contract<'_>,
    sites: &[Site],
    edges: &[(u16, u16)],
    colors: &[u16],
) -> Result<(), ()> {
    use super::plan::PlanRole;
    use crate::{ast::BinaryOp, hir::ExprKind};
    super::validate::structural_approval(plan, retained, crate::hir::FunctionId(6))
        .map_err(|_| ())?;
    let contract = retained;
    if plan.root.0 != 6 || sites.len() != colors.len() {
        return Err(());
    }
    let mut expected_sites = Vec::new();
    expected_sites.try_reserve_exact(6).map_err(|_| ())?;
    for (operation, op) in plan.operations.iter().enumerate() {
        let id = u32::try_from(operation).map_err(|_| ())?;
        if op.function == plan.root && op.role == PlanRole::Terminator {
            expected_sites.push(Site {
                key: ValueSite {
                    operation: id,
                    within_operation: 0,
                },
                role: SiteRole::ReturnDelivery,
                subject: id,
            });
        }
        if op.role != PlanRole::Expression {
            continue;
        }
        let ordinal = op.contract_site.ok_or(())?;
        let mut expressions = contract
            .expressions()
            .iter()
            .filter(|(_, site)| *site == ordinal);
        let original = expressions.next().ok_or(())?.0;
        if expressions.next().is_some() {
            return Err(());
        }
        let role = if matches!(&original.kind, ExprKind::Call { .. }) {
            SiteRole::CallResult
        } else {
            SiteRole::Expression
        };
        if expected_sites.len() >= 6 {
            return Err(());
        }
        expected_sites.push(Site {
            key: ValueSite {
                operation: id,
                within_operation: 0,
            },
            role,
            subject: id,
        });
        if op.function == plan.root
            && matches!(
                &original.kind,
                ExprKind::Binary {
                    op: BinaryOp::Subtract,
                    ..
                }
            )
        {
            if expected_sites.len() >= 6 {
                return Err(());
            }
            expected_sites.push(Site {
                key: ValueSite {
                    operation: id,
                    within_operation: 1,
                },
                role: SiteRole::TrapOperand,
                subject: id,
            });
        }
    }
    if expected_sites.len() != 6 || expected_sites.as_slice() != sites {
        return Err(());
    }
    let mut roots = plan.operations.iter().enumerate().filter(|(_, op)| {
        op.function.0 == 6
            && matches!(
                op.expression.as_ref().map(|e| &e.kind),
                Some(ExprKind::Binary {
                    op: BinaryOp::Subtract,
                    ..
                })
            )
    });
    let binary_id = roots.next().map(|(i, _)| i).ok_or(())?;
    if roots.next().is_some() {
        return Err(());
    }
    let binary = plan.operations.get(binary_id).ok_or(())?;
    if binary.children.len() != 2 {
        return Err(());
    }
    let index = |operation: usize, role: SiteRole| -> Result<usize, ()> {
        let mut found = sites
            .iter()
            .enumerate()
            .filter(|(_, site)| site.key.operation as usize == operation && site.role == role);
        let first = found.next().map(|(i, _)| i).ok_or(())?;
        if found.next().is_some() {
            return Err(());
        }
        Ok(first)
    };
    let delivery = sites
        .iter()
        .position(|site| site.role == SiteRole::ReturnDelivery)
        .ok_or(())?;
    let result = index(binary_id, SiteRole::Expression)?;
    let trap = index(binary_id, SiteRole::TrapOperand)?;
    let call = index(binary.children[0], SiteRole::CallResult)?;
    let right = index(binary.children[1], SiteRole::Expression)?;
    let seed = sites
        .iter()
        .position(|site| {
            site.role == SiteRole::Expression
                && plan
                    .operations
                    .get(site.key.operation as usize)
                    .is_some_and(|op| op.function.0 == 5)
        })
        .ok_or(())?;
    // FA7-R1 and the source-bound EV2 ownership establish the two operand
    // intervals and the held CallResult interval independently of the
    // candidate's proposed graph. Neither check creates carrier history.
    validate_wide_seed_hold_literal_pair(plan, retained, sites, edges)?;
    validate_wide_eager_operand_pair(plan, retained, sites, edges)?;
    fn acquire(active: &mut [bool; 6], pairs: &mut [[bool; 6]; 6], value: usize) -> Result<(), ()> {
        if value >= active.len() || active[value] {
            return Err(());
        }
        for other in 0..active.len() {
            if active[other] {
                pairs[value.min(other)][value.max(other)] = true;
            }
        }
        active[value] = true;
        Ok(())
    }
    fn release(active: &mut [bool; 6], value: usize) -> Result<(), ()> {
        let live = active.get_mut(value).ok_or(())?;
        if !*live {
            return Err(());
        }
        *live = false;
        Ok(())
    }
    let mut pairs = [[false; 6]; 6];
    let mut active = [false; 6];
    // Seed entry starts the exclusive hold before its literal is published.
    acquire(&mut active, &mut pairs, call)?;
    acquire(&mut active, &mut pairs, seed)?;
    // Return converts the hold into its call-result generation without a
    // gap. The copied literal remains live until its own vacancy.
    release(&mut active, seed)?;
    acquire(&mut active, &mut pairs, right)?;
    // A trapping binary retains its mathematical operand while the two
    // input generations remain live, then retires the two inputs.
    let mut trap_path = active;
    acquire(&mut trap_path, &mut pairs, trap)?;
    release(&mut trap_path, right)?;
    release(&mut trap_path, call)?;
    if trap_path
        .iter()
        .enumerate()
        .any(|(i, &live)| live != (i == trap))
    {
        return Err(());
    }
    // The structurally admitted successful branch retires operands before
    // publishing its result, which overlaps the root delivery generation.
    release(&mut active, right)?;
    release(&mut active, call)?;
    acquire(&mut active, &mut pairs, result)?;
    acquire(&mut active, &mut pairs, delivery)?;
    release(&mut active, result)?;
    if active
        .iter()
        .enumerate()
        .any(|(i, &live)| live != (i == delivery))
    {
        return Err(());
    }
    let mut cursor = 0;
    for (a, row) in pairs.iter().enumerate() {
        for (b, &overlap) in row.iter().enumerate().skip(a + 1) {
            if overlap {
                if edges.get(cursor)
                    != Some(&(
                        u16::try_from(a).map_err(|_| ())?,
                        u16::try_from(b).map_err(|_| ())?,
                    ))
                {
                    return Err(());
                }
                cursor += 1;
            }
        }
    }
    if cursor != edges.len() {
        return Err(());
    }
    // Check minimum color independently of the producer's color() routine.
    for (index, &chosen) in colors.iter().enumerate() {
        if chosen >= 16 {
            return Err(());
        }
        let adjacent_color = |color: u16| -> bool {
            edges.iter().any(|&(left, right)| {
                usize::from(right) == index && colors.get(usize::from(left)) == Some(&color)
            })
        };
        if adjacent_color(chosen) {
            return Err(());
        }
        for lower in 0..chosen {
            if !adjacent_color(lower) {
                return Err(());
            }
        }
    }
    Ok(())
}

pub(super) struct WideLiveness<'p, 'a> {
    plan: &'p super::plan::NativePlanV1<'a>,
    sites: Vec<Site>,
    colors: Vec<u16>,
}
impl<'p, 'a> WideLiveness<'p, 'a> {
    pub(super) fn plan(&self) -> &'p super::plan::NativePlanV1<'a> {
        self.plan
    }
    pub(super) fn sites(&self) -> &[Site] {
        &self.sites
    }
    pub(super) fn colors(&self) -> &[u16] {
        &self.colors
    }
}
pub(super) fn validate_wide_liveness<'p, 'a>(
    plan: &'p super::plan::NativePlanV1<'a>,
) -> Result<WideLiveness<'p, 'a>, ()> {
    let (sites, edges) = wide_interference(plan)?;
    let mut keys = Vec::new();
    keys.try_reserve_exact(sites.len()).map_err(|_| ())?;
    keys.extend(sites.iter().map(|site| site.key));
    let colors = color(&keys, &edges)?;
    validate_wide_partial(plan, &sites, &edges, &colors)?;
    let (lower, lower_published) = super::geometry::wide_neighbors(plan, 951)?;
    let (upper, upper_published) = super::geometry::wide_neighbors(plan, 952)?;
    if lower_published
        || !upper_published
        || lower.current() != 904
        || upper.current() != 952
        || lower.rows().len() != 10
        || upper.rows().len() != 10
    {
        return Err(());
    }
    Ok(WideLiveness {
        plan,
        sites,
        colors,
    })
}

/// A static cut prefix from the source-proposed wide schedule. The fields
/// describe the proposed hold and slot transitions before a cut, not actual carrier
/// bytes, authenticated history, or evidence that the cut was reached.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct WideHoldCutPrefix {
    operation: usize,
    template_index: usize,
    call_hold_active: bool,
    call_published: bool,
    prior_slot_transitions: usize,
}

/// Check the source-proposed nominal wide slot intervals. The hold begins at
/// the successful callee ACTIVATION_ENTER, not when the Call suspends. A
/// failed entry cut therefore cannot create a hold or a slot generation.
/// Actual row bytes and history, slot generations, transfers, terminal
/// ancestry and native evidence still require independent ordered replay.
/// This routine cannot seal a plan.
fn wide_hold_cut_prefixes(
    plan: &super::plan::NativePlanV1<'_>,
) -> Result<Vec<WideHoldCutPrefix>, ()> {
    use super::plan::{EventKind, SlotAction};
    super::validate::wide_slot_site_records(plan).map_err(|_| ())?;
    super::validate::wide_slot_template_bindings(plan).map_err(|_| ())?;
    super::validate::wide_all_limit_suffixes(plan).map_err(|_| ())?;
    let proof = validate_wide_liveness(plan)?;
    let reach = super::plan::wide_reach_proposal(plan).map_err(|_| ())?;
    let [_, _, binary, call, seed_entry, seed_ret, seed_value, rhs] =
        reach.map(|row| row.operation as usize);
    let color = |operation: usize, role: SiteRole| -> Result<u16, ()> {
        let mut matches = proof
            .sites()
            .iter()
            .zip(proof.colors())
            .filter(|(site, _)| site.key.operation as usize == operation && site.role == role);
        let value = *matches.next().ok_or(())?.1;
        if matches.next().is_some() || value >= 16 {
            return Err(());
        }
        Ok(value)
    };
    let call_color = color(call, SiteRole::CallResult)?;
    let seed_color = color(seed_value, SiteRole::Expression)?;
    let rhs_color = color(rhs, SiteRole::Expression)?;
    let trap_color = color(binary, SiteRole::TrapOperand)?;
    let order = super::geometry::wide_nominal_template_order(plan)?;
    let mut held = [None::<u8>; 16];
    let mut call_hold_active = false;
    let mut call_hold_started = false;
    let mut call_published = false;
    let mut slot_transitions = 0_usize;
    let mut cuts = Vec::new();
    cuts.try_reserve_exact(24).map_err(|_| ())?;
    for occurrence in order {
        let step = plan
            .operations
            .get(occurrence.operation)
            .ok_or(())?
            .facts
            .as_ref()
            .ok_or(())?
            .template
            .get(occurrence.template_index)
            .ok_or(())?;
        if step.kind == EventKind::Cut {
            let cut = step.cut.ok_or(())?;
            let mut suffixes = plan.limit_suffixes.iter().filter(|suffix| {
                suffix.operation == occurrence.operation
                    && suffix.cut_template_index == occurrence.template_index
                    && suffix.cut == cut
            });
            let suffix = suffixes.next().ok_or(())?;
            if suffixes.next().is_some()
                || suffix.steps.iter().any(|part| {
                    part.kind == EventKind::SlotWrite
                        || part.kind == EventKind::SlotTransfer
                        || part.source_slot.is_some()
                        || part.destination_slot.is_some()
                })
            {
                return Err(());
            }
            // This is the prefix *before* the cut. Its suffix cannot create
            // a carrier generation; dynamic abandonment still needs replay.
            if cuts.len() >= 24 {
                return Err(());
            }
            cuts.push(WideHoldCutPrefix {
                operation: occurrence.operation,
                template_index: occurrence.template_index,
                call_hold_active,
                call_published,
                prior_slot_transitions: slot_transitions,
            });
        }
        let position = (occurrence.operation, occurrence.template_index);
        if position == (call, 3) {
            if step.kind != EventKind::OpSuspend || call_hold_started || call_published {
                return Err(());
            }
        }
        if position == (seed_entry, 4) {
            if step.kind != EventKind::ActivationEnter
                || call_hold_started
                || call_published
                || held.iter().any(Option::is_some)
                || slot_transitions != 0
            {
                return Err(());
            }
            // This is static occupancy only: no carrier RESERVE or generation
            // is created. A real replay must verify the untouched all-zero row.
            held[usize::from(call_color)] = Some(1);
            call_hold_started = true;
            call_hold_active = true;
        }
        if matches!(step.kind, EventKind::SlotWrite | EventKind::SlotTransfer) {
            slot_transitions = slot_transitions.checked_add(1).ok_or(())?;
        }
        if step.kind != EventKind::SlotWrite {
            continue;
        }
        let (slot, expected_action, identity, remove) = if position == (seed_value, 4) {
            (seed_color, SlotAction::Reserve, 2, false)
        } else if position == (seed_value, 5) {
            (seed_color, SlotAction::Available, 2, false)
        } else if position == (seed_ret, 5) {
            (call_color, SlotAction::Reserve, 1, false)
        } else if position == (seed_ret, 7) {
            (seed_color, SlotAction::Vacate, 2, true)
        } else if position == (rhs, 4) {
            (rhs_color, SlotAction::Reserve, 3, false)
        } else if position == (rhs, 5) {
            (rhs_color, SlotAction::Available, 3, false)
        } else if position == (binary, 7) {
            (trap_color, SlotAction::Reserve, 4, false)
        } else if position == (binary, 8) {
            (trap_color, SlotAction::Available, 4, false)
        } else if position == (binary, 9) {
            (rhs_color, SlotAction::Vacate, 3, true)
        } else if position == (binary, 10) {
            (call_color, SlotAction::Vacate, 1, true)
        } else {
            return Err(());
        };
        if step.slot_action != Some(expected_action) {
            return Err(());
        }
        let encoded = if remove {
            step.source_slot
        } else {
            step.destination_slot
        };
        if encoded != Some(slot) {
            return Err(());
        }
        let state = held.get_mut(usize::from(slot)).ok_or(())?;
        match expected_action {
            SlotAction::Reserve if identity != 1 => {
                if state.is_some() {
                    return Err(());
                }
                *state = Some(identity);
            }
            SlotAction::Reserve => {
                if *state != Some(identity) || !call_hold_active || call_published {
                    return Err(());
                }
                // The Return-owned RESERVE converts the static hold to its
                // real result generation. Replaying the row remains separate.
                call_hold_active = false;
                call_published = true;
            }
            SlotAction::Available => {
                if *state != Some(identity) {
                    return Err(());
                }
            }
            SlotAction::Vacate => {
                if *state != Some(identity) {
                    return Err(());
                }
                *state = None;
            }
            _ => return Err(()),
        }
    }
    if cuts.len() != 24
        || !call_hold_started
        || call_hold_active
        || !call_published
        || held[usize::from(trap_color)] != Some(4)
        || held.iter().filter(|entry| entry.is_some()).count() != 1
    {
        return Err(());
    }
    Ok(cuts)
}

pub(super) fn wide_nominal_slot_intervals(plan: &super::plan::NativePlanV1<'_>) -> Result<(), ()> {
    wide_hold_cut_prefixes(plan).map(|_| ())
}

/// Color a checked interference graph in canonical operation/site order using
/// the lowest available carrier row. Edges are normalized `(smaller,larger)`
/// pairs and must be sorted strictly with no duplicates. This routine cannot
/// prove the completeness of those edges or mint a validated plan.
pub(super) fn color(sites: &[ValueSite], edges: &[(u16, u16)]) -> Result<Vec<u16>, ()> {
    if sites.len() > 256 {
        return Err(());
    }
    let mut colors = Vec::new();
    colors.try_reserve_exact(sites.len()).map_err(|_| ())?;
    colors.resize(sites.len(), 0);
    color_into(sites, edges, &mut colors, &|_| Ok(())).map_err(|_| ())?;
    Ok(colors)
}

pub(super) fn color_into(
    sites: &[ValueSite],
    edges: &[(u16, u16)],
    colors: &mut [u16],
    work: super::validate::SourceWork<'_>,
) -> Result<(), crate::execution::ExecutionError> {
    let invalid = || crate::execution::ExecutionError::integrity("N1 canonical slot coloring");
    if sites.len() > 256 || colors.len() != sites.len() {
        return Err(invalid());
    }
    work(sites.len().saturating_sub(1) + edges.len().saturating_sub(1))?;
    if sites.windows(2).any(|pair| pair[0] >= pair[1])
        || edges.windows(2).any(|pair| pair[0] >= pair[1])
    {
        return Err(invalid());
    }
    for &(left, right) in edges {
        work(1)?;
        if left >= right || usize::from(right) >= sites.len() {
            return Err(invalid());
        }
    }
    for index in 0..colors.len() {
        work(17)?;
        let mut unavailable = [false; 16];
        for &(left, right) in edges {
            work(1)?;
            if usize::from(right) == index {
                let previous = usize::from(left);
                let color = *colors.get(previous).ok_or_else(invalid)?;
                *unavailable
                    .get_mut(usize::from(color))
                    .ok_or_else(invalid)? = true;
            }
        }
        work(unavailable.len())?;
        let selected = unavailable
            .iter()
            .position(|used| !used)
            .ok_or_else(invalid)?;
        colors[index] = u16::try_from(selected).map_err(|_| invalid())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_retained_lifecycle_rejects_each_missing_or_extra_interference() {
        use super::super::{admit, fixture::Fixture, plan};
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("wide_trap").unwrap();
        let retained = admit::admit(&fixture, root).unwrap();
        let candidate = plan::lower(&fixture, &retained).unwrap();
        let (sites, edges) = wide_interference(&candidate).unwrap();
        let keys: Vec<_> = sites.iter().map(|site| site.key).collect();
        let colors = color(&keys, &edges).unwrap();
        assert!(
            validate_wide_partial_retained(&candidate, &retained, &sites, &edges, &colors).is_ok()
        );
        for index in 0..edges.len() {
            let mut changed = edges.clone();
            changed.remove(index);
            let changed_colors = color(&keys, &changed).unwrap();
            assert!(validate_wide_partial_retained(
                &candidate,
                &retained,
                &sites,
                &changed,
                &changed_colors
            )
            .is_err());
        }
        for a in 0..sites.len() {
            for b in a + 1..sites.len() {
                let pair = (a as u16, b as u16);
                if edges.binary_search(&pair).is_ok() {
                    continue;
                }
                let mut changed = edges.clone();
                changed.insert(changed.binary_search(&pair).unwrap_err(), pair);
                let changed_colors = color(&keys, &changed).unwrap();
                assert!(validate_wide_partial_retained(
                    &candidate,
                    &retained,
                    &sites,
                    &changed,
                    &changed_colors
                )
                .is_err());
            }
        }
        let mut changed_colors = colors.clone();
        changed_colors[0] = 15;
        assert!(validate_wide_partial_retained(
            &candidate,
            &retained,
            &sites,
            &edges,
            &changed_colors
        )
        .is_err());
        let other = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let other_approval = admit::admit(&other, root).unwrap();
        assert!(validate_wide_partial_retained(
            &candidate,
            &other_approval,
            &sites,
            &edges,
            &colors
        )
        .is_err());
    }

    #[test]
    fn wide_seed_literal_requires_its_retained_call_result_hold_edge() {
        use super::super::{admit, fixture::Fixture, plan, validate};
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("wide_trap").unwrap();
        let retained = admit::admit(&fixture, root).unwrap();
        let candidate = plan::lower(&fixture, &retained).unwrap();
        let sites = wide_sites(&candidate).unwrap();
        let call = sites
            .iter()
            .position(|site| site.role == SiteRole::CallResult)
            .unwrap();
        let call_operation = sites[call].key.operation as usize;
        let hold = validate::derive_hold_static_association(&candidate, call_operation).unwrap();
        let ret = usize::try_from(hold.return_operation).unwrap();
        let [literal] = candidate.operations[ret].children.as_slice() else {
            panic!("seed return")
        };
        let operand = sites
            .iter()
            .position(|site| {
                site.key.operation as usize == *literal && site.role == SiteRole::Expression
            })
            .unwrap();
        let edge = (
            u16::try_from(call.min(operand)).unwrap(),
            u16::try_from(call.max(operand)).unwrap(),
        );
        assert!(
            validate_wide_seed_hold_literal_pair(&candidate, &retained, &sites, &[edge]).is_ok()
        );
        assert!(validate_wide_seed_hold_literal_pair(&candidate, &retained, &sites, &[]).is_err());
        assert!(validate_wide_seed_hold_literal_pair(
            &candidate,
            &retained,
            &sites,
            &[(edge.1, edge.0)]
        )
        .is_err());
        assert!(
            validate_wide_seed_hold_literal_pair(&candidate, &retained, &sites, &[edge, edge])
                .is_err()
        );
        let mut wrong_site = sites.clone();
        wrong_site[operand].subject ^= 1;
        assert!(
            validate_wide_seed_hold_literal_pair(&candidate, &retained, &wrong_site, &[edge])
                .is_err()
        );
        let mut wrong_site = sites.clone();
        wrong_site[call].role = SiteRole::Expression;
        assert!(
            validate_wide_seed_hold_literal_pair(&candidate, &retained, &wrong_site, &[edge])
                .is_err()
        );
        let other_fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let other_root = other_fixture.executable().entry("wide_trap").unwrap();
        let other = admit::admit(&other_fixture, other_root).unwrap();
        assert!(!retained.same_approval(&other));
        assert!(validate_wide_seed_hold_literal_pair(&candidate, &other, &sites, &[edge]).is_err());
        assert!(
            validate_wide_seed_hold_literal_pair(&candidate, &retained, &sites, &[edge]).is_ok()
        );
    }

    #[test]
    fn wide_eager_binary_requires_completed_call_and_published_rhs_pair() {
        use super::super::{admit, fixture::Fixture, plan};
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("wide_trap").unwrap();
        let retained = admit::admit(&fixture, root).unwrap();
        let mut candidate = plan::lower(&fixture, &retained).unwrap();
        let sites = wide_sites(&candidate).unwrap();
        let root_return = candidate
            .operations
            .iter()
            .position(|op| op.function == root && op.role == plan::PlanRole::Terminator)
            .unwrap();
        let binary = candidate.operations[root_return].children[0];
        let [call, rhs] = candidate.operations[binary].children.as_slice() else {
            panic!("binary")
        };
        let (call, rhs) = (*call, *rhs);
        let a = sites
            .iter()
            .position(|site| {
                site.key.operation as usize == call && site.role == SiteRole::CallResult
            })
            .unwrap();
        let b = sites
            .iter()
            .position(|site| {
                site.key.operation as usize == rhs && site.role == SiteRole::Expression
            })
            .unwrap();
        let edge = (
            u16::try_from(a.min(b)).unwrap(),
            u16::try_from(a.max(b)).unwrap(),
        );
        assert!(validate_wide_eager_operand_pair(&candidate, &retained, &sites, &[edge]).is_ok());
        assert!(validate_wide_eager_operand_pair(&candidate, &retained, &sites, &[]).is_err());
        assert!(validate_wide_eager_operand_pair(
            &candidate,
            &retained,
            &sites,
            &[(edge.1, edge.0)]
        )
        .is_err());
        let mut changed_site = sites.clone();
        changed_site[b].subject ^= 1;
        assert!(
            validate_wide_eager_operand_pair(&candidate, &retained, &changed_site, &[edge])
                .is_err()
        );
        candidate.operations[binary].children.swap(0, 1);
        assert!(validate_wide_eager_operand_pair(&candidate, &retained, &sites, &[edge]).is_err());
        candidate.operations[binary].children.swap(0, 1);
        let other_fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let other_root = other_fixture.executable().entry("wide_trap").unwrap();
        let other = admit::admit(&other_fixture, other_root).unwrap();
        assert!(!retained.same_approval(&other));
        assert!(validate_wide_eager_operand_pair(&candidate, &other, &sites, &[edge]).is_err());
        assert!(validate_wide_eager_operand_pair(&candidate, &retained, &sites, &[edge]).is_ok());
    }

    #[test]
    fn compute_step_hold_milestones_bind_source_and_required_partial_order() {
        use super::super::{admit, compute_plan, fixture::Fixture, plan, validate};
        use ComputeStepMilestoneKind as K;
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("compute").unwrap();
        let retained = admit::admit(&fixture, root).unwrap();
        let candidate = plan::lower(&fixture, &retained).unwrap();
        let rows = compute_plan::nominal_control_path(&candidate).unwrap();
        let shape = compute_plan::structure(&candidate).unwrap();
        let association =
            validate::derive_hold_static_association(&candidate, shape.step_call).unwrap();
        let ret = usize::try_from(association.return_operation).unwrap();
        let [argument] = candidate.operations[shape.step_call].children.as_slice() else {
            panic!("argument")
        };
        let [left, right] = candidate.operations[shape.step_subtract]
            .children
            .as_slice()
        else {
            panic!("binary")
        };
        let point = |kind, operation, associated| ComputeStepMilestone {
            kind,
            operation,
            associated,
        };
        let mut points = vec![
            point(K::ArgumentAvailable, *argument, *argument),
            point(K::EntryAndHold, shape.step_entry, shape.step_call),
            point(K::ParameterReserve, shape.step_entry, 0),
            point(K::ParameterCopy, shape.step_entry, *argument),
            point(K::ArgumentVacancy, shape.step_entry, *argument),
            point(K::LeftAvailable, *left, *left),
            point(K::RightAvailable, *right, *right),
            point(
                K::BinaryResultAvailable,
                shape.step_subtract,
                shape.step_subtract,
            ),
            point(K::ReturnResultReserve, ret, shape.step_call),
            point(K::ReturnResultCopy, ret, shape.step_subtract),
        ];
        assert!(
            validate_compute_step_hold_milestones(&candidate, &retained, &rows, &points).is_ok()
        );
        points.swap(1, 3);
        assert!(
            validate_compute_step_hold_milestones(&candidate, &retained, &rows, &points).is_err()
        );
        points.swap(1, 3);
        points[3].associated = *right;
        assert!(
            validate_compute_step_hold_milestones(&candidate, &retained, &rows, &points).is_err()
        );
        points[3].associated = *argument;
        points[8].operation = shape.step_entry;
        assert!(
            validate_compute_step_hold_milestones(&candidate, &retained, &rows, &points).is_err()
        );
        points[8].operation = ret;
        let omitted = points.pop().unwrap();
        assert!(
            validate_compute_step_hold_milestones(&candidate, &retained, &rows, &points).is_err()
        );
        points.push(omitted);
        let duplicate = points[1];
        points[0] = duplicate;
        assert!(
            validate_compute_step_hold_milestones(&candidate, &retained, &rows, &points).is_err()
        );
        points[0] = point(K::ArgumentAvailable, *argument, *argument);
        assert!(
            validate_compute_step_hold_milestones(&candidate, &retained, &rows, &points).is_ok()
        );
    }

    #[test]
    fn fa8_source_boundaries_distinguish_old_next_from_initializer_state() {
        use super::super::{admit, compute_plan, fixture::Fixture, plan};
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("compute").unwrap();
        let retained = admit::admit(&fixture, root).unwrap();
        let candidate = plan::lower(&fixture, &retained).unwrap();
        let rows = compute_plan::nominal_control_path(&candidate).unwrap();
        let first = Fa8NextBoundaryProposal {
            occurrence: 1,
            point: Fa8NextBoundary::BeforeLookup,
            old: None,
            prior_vacancies: 0,
            intervening_semantic_events: 0,
            replacement_started: false,
            initializer_result_started: false,
        };
        for point in [
            Fa8NextBoundary::BeforeLookup,
            Fa8NextBoundary::LookupFailed,
            Fa8NextBoundary::LookupSucceeded,
        ] {
            assert!(validate_fa8_next_boundary_proposal(
                &candidate,
                &retained,
                &rows,
                Fa8NextBoundaryProposal { point, ..first }
            )
            .is_ok());
        }
        assert!(validate_fa8_next_boundary_proposal(
            &candidate,
            &retained,
            &rows,
            Fa8NextBoundaryProposal {
                point: Fa8NextBoundary::AfterOldVacancy,
                ..first
            }
        )
        .is_err());
        let mut bad = first;
        bad.old = Some(Fa8OldNext {
            root_activation: 1,
            local: 1,
            generation: 1,
            state: Fa8OldState::Available,
        });
        assert!(validate_fa8_next_boundary_proposal(&candidate, &retained, &rows, bad).is_err());
        assert!(validate_fa8_next_boundary_proposal(
            &candidate,
            &retained,
            &rows,
            Fa8NextBoundaryProposal {
                occurrence: 0,
                ..first
            }
        )
        .is_err());
        assert!(validate_fa8_next_boundary_proposal(
            &candidate,
            &retained,
            &rows,
            Fa8NextBoundaryProposal {
                occurrence: 65,
                ..first
            }
        )
        .is_err());
        let second = Fa8NextBoundaryProposal {
            occurrence: 2,
            point: Fa8NextBoundary::LookupSucceeded,
            old: Some(Fa8OldNext {
                root_activation: 1,
                local: 1,
                generation: 1,
                state: Fa8OldState::Available,
            }),
            ..first
        };
        for point in [
            Fa8NextBoundary::BeforeLookup,
            Fa8NextBoundary::LookupFailed,
            Fa8NextBoundary::LookupSucceeded,
        ] {
            assert!(validate_fa8_next_boundary_proposal(
                &candidate,
                &retained,
                &rows,
                Fa8NextBoundaryProposal { point, ..second }
            )
            .is_ok());
        }
        for occurrence in 2..=64 {
            let before = Fa8NextBoundaryProposal {
                occurrence,
                old: Some(Fa8OldNext {
                    root_activation: 1,
                    local: 1,
                    generation: occurrence - 1,
                    state: Fa8OldState::Available,
                }),
                ..first
            };
            for point in [
                Fa8NextBoundary::BeforeLookup,
                Fa8NextBoundary::LookupFailed,
                Fa8NextBoundary::LookupSucceeded,
            ] {
                let boundary = Fa8NextBoundaryProposal { point, ..before };
                assert!(validate_fa8_next_boundary_proposal(
                    &candidate, &retained, &rows, boundary
                )
                .is_ok());
                let mut wrong = boundary;
                wrong.prior_vacancies = 1;
                assert!(
                    validate_fa8_next_boundary_proposal(&candidate, &retained, &rows, wrong)
                        .is_err()
                );
            }
            let after = Fa8NextBoundaryProposal {
                occurrence,
                point: Fa8NextBoundary::AfterOldVacancy,
                old: Some(Fa8OldNext {
                    root_activation: 1,
                    local: 1,
                    generation: occurrence - 1,
                    state: Fa8OldState::Vacant,
                }),
                prior_vacancies: 1,
                ..first
            };
            assert!(
                validate_fa8_next_boundary_proposal(&candidate, &retained, &rows, after).is_ok()
            );
        }
        let after = Fa8NextBoundaryProposal {
            point: Fa8NextBoundary::AfterOldVacancy,
            old: Some(Fa8OldNext {
                state: Fa8OldState::Vacant,
                ..second.old.unwrap()
            }),
            prior_vacancies: 1,
            ..second
        };
        let mut bad = after;
        bad.old.as_mut().unwrap().state = Fa8OldState::Available;
        assert!(validate_fa8_next_boundary_proposal(&candidate, &retained, &rows, bad).is_err());
        let mut bad = after;
        bad.old.as_mut().unwrap().generation = 2;
        assert!(validate_fa8_next_boundary_proposal(&candidate, &retained, &rows, bad).is_err());
        let mut bad = after;
        bad.old.as_mut().unwrap().local = 0;
        assert!(validate_fa8_next_boundary_proposal(&candidate, &retained, &rows, bad).is_err());
        let mut bad = after;
        bad.old.as_mut().unwrap().root_activation = 2;
        assert!(validate_fa8_next_boundary_proposal(&candidate, &retained, &rows, bad).is_err());
        let mut bad = after;
        bad.prior_vacancies = 2;
        assert!(validate_fa8_next_boundary_proposal(&candidate, &retained, &rows, bad).is_err());
        let mut bad = after;
        bad.intervening_semantic_events = 1;
        assert!(validate_fa8_next_boundary_proposal(&candidate, &retained, &rows, bad).is_err());
        let mut bad = second;
        bad.replacement_started = true;
        assert!(validate_fa8_next_boundary_proposal(&candidate, &retained, &rows, bad).is_err());
        let mut bad = second;
        bad.initializer_result_started = true;
        assert!(validate_fa8_next_boundary_proposal(&candidate, &retained, &rows, bad).is_err());
        assert!(validate_fa8_next_boundary_proposal(&candidate, &retained, &rows, after).is_ok());
    }

    #[test]
    fn compute_nominal_recurrence_rechecks_all_rows_and_generations_from_source() {
        use super::super::{admit, compute_plan, fixture::Fixture, plan};
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("compute").unwrap();
        let retained = admit::admit(&fixture, root).unwrap();
        let candidate = plan::lower(&fixture, &retained).unwrap();
        let rows = compute_plan::nominal_control_path(&candidate).unwrap();
        assert_eq!(rows.len(), 64);
        assert!(validate_compute_nominal_recurrence(&candidate, &retained, &rows).is_ok());
        use compute_plan::ComputeIteration;
        assert_eq!(
            rows[0],
            ComputeIteration {
                before_x: 10,
                before_left: 64,
                next: 13,
                inner_true: true,
                after_x: 13,
                after_left: 63,
                prior_next_generation: None,
                proposed_next_generation: 1
            }
        );
        assert_eq!(
            rows[1],
            ComputeIteration {
                before_x: 13,
                before_left: 63,
                next: 16,
                inner_true: true,
                after_x: 16,
                after_left: 62,
                prior_next_generation: Some(1),
                proposed_next_generation: 2
            }
        );
        assert_eq!(
            rows[2],
            ComputeIteration {
                before_x: 16,
                before_left: 62,
                next: 19,
                inner_true: false,
                after_x: 18,
                after_left: 61,
                prior_next_generation: Some(2),
                proposed_next_generation: 3
            }
        );
        assert_eq!(
            rows[63],
            ComputeIteration {
                before_x: 138,
                before_left: 1,
                next: 141,
                inner_true: false,
                after_x: 140,
                after_left: 0,
                prior_next_generation: Some(63),
                proposed_next_generation: 64
            }
        );
        let other_fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let other_root = other_fixture.executable().entry("compute").unwrap();
        let other_approval = admit::admit(&other_fixture, other_root).unwrap();
        assert!(!retained.same_approval(&other_approval));
        assert!(validate_compute_nominal_recurrence(&candidate, &other_approval, &rows).is_err());
        let short_root = fixture.executable().entry("short").unwrap();
        let wrong_root = admit::admit(&fixture, short_root).unwrap();
        assert!(retained.same_approval(&wrong_root));
        assert!(validate_compute_nominal_recurrence(&candidate, &wrong_root, &rows).is_err());
        let mut wrong = rows.clone();
        wrong[31].after_left += 1;
        assert!(validate_compute_nominal_recurrence(&candidate, &retained, &wrong).is_err());
        let mut wrong = rows.clone();
        wrong[1].inner_true = !wrong[1].inner_true;
        assert!(validate_compute_nominal_recurrence(&candidate, &retained, &wrong).is_err());
        let mut wrong = rows.clone();
        wrong[63].prior_next_generation = Some(62);
        assert!(validate_compute_nominal_recurrence(&candidate, &retained, &wrong).is_err());
        let mut wrong = rows.clone();
        wrong.swap(30, 31);
        assert!(validate_compute_nominal_recurrence(&candidate, &retained, &wrong).is_err());
        let mut wrong = rows.clone();
        wrong.pop();
        assert!(validate_compute_nominal_recurrence(&candidate, &retained, &wrong).is_err());
        // A correct row table cannot excuse a plan whose source operand link
        // has been changed after lowering.
        let mut crossed = plan::lower(&fixture, &retained).unwrap();
        let statement = crossed
            .operations
            .iter_mut()
            .find(|op| op.function == root && op.role == super::super::plan::PlanRole::Statement)
            .unwrap();
        statement.children.clear();
        assert!(validate_compute_nominal_recurrence(&crossed, &retained, &rows).is_err());
        assert!(validate_compute_nominal_recurrence(&candidate, &retained, &rows).is_ok());
    }

    #[test]
    fn compute_recurrence_rejects_corrupted_candidate_cfg_and_relationships() {
        use super::super::{admit, compute_plan, fixture::Fixture, plan};
        use crate::mir::BasicBlockId;

        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("compute").unwrap();
        let retained = admit::admit(&fixture, root).unwrap();
        let mut candidate = plan::lower(&fixture, &retained).unwrap();
        let rows = compute_plan::nominal_control_path(&candidate).unwrap();
        assert!(validate_compute_nominal_recurrence(&candidate, &retained, &rows).is_ok());

        let function = candidate
            .functions
            .iter()
            .position(|f| f.id == root)
            .unwrap();
        for index in 0..candidate.functions[function].blocks.len() {
            let block = candidate.functions[function].blocks[index].clone();
            candidate.functions[function].blocks.remove(index);
            assert!(
                validate_compute_nominal_recurrence(&candidate, &retained, &rows).is_err(),
                "missing block {index}"
            );
            candidate.functions[function]
                .blocks
                .insert(index, block.clone());
            candidate.functions[function]
                .blocks
                .insert(index, block.clone());
            assert!(
                validate_compute_nominal_recurrence(&candidate, &retained, &rows).is_err(),
                "duplicate block {index}"
            );
            candidate.functions[function].blocks.remove(index);
            candidate.functions[function].blocks[index].id = BasicBlockId((block.id.0 + 1) % 7);
            assert!(
                validate_compute_nominal_recurrence(&candidate, &retained, &rows).is_err(),
                "aliased block {index}"
            );
            candidate.functions[function].blocks[index] = block.clone();
            candidate.functions[function].blocks[index]
                .origin
                .span
                .start ^= 1;
            assert!(
                validate_compute_nominal_recurrence(&candidate, &retained, &rows).is_err(),
                "changed block origin {index}"
            );
            candidate.functions[function].blocks[index] = block.clone();
            let alternative = candidate.functions[function]
                .blocks
                .iter()
                .find(|other| other.terminator != block.terminator)
                .unwrap()
                .terminator
                .clone();
            candidate.functions[function].blocks[index].terminator = alternative;
            assert!(
                validate_compute_nominal_recurrence(&candidate, &retained, &rows).is_err(),
                "redirected block {index}"
            );
            candidate.functions[function].blocks[index] = block.clone();
            if candidate.functions[function].blocks[index]
                .statements
                .is_empty()
            {
                let statement = candidate.functions[function]
                    .blocks
                    .iter()
                    .find_map(|other| other.statements.first())
                    .unwrap()
                    .clone();
                candidate.functions[function].blocks[index]
                    .statements
                    .push(statement);
            } else {
                candidate.functions[function].blocks[index]
                    .statements
                    .remove(0);
            }
            assert!(
                validate_compute_nominal_recurrence(&candidate, &retained, &rows).is_err(),
                "changed block statements {index}"
            );
            candidate.functions[function].blocks[index] = block;
        }

        for index in 0..candidate.edges.len() {
            let edge = candidate.edges[index];
            candidate.edges.remove(index);
            assert!(
                validate_compute_nominal_recurrence(&candidate, &retained, &rows).is_err(),
                "missing edge {index}"
            );
            candidate.edges.insert(index, edge);
            candidate.edges.insert(index, edge);
            assert!(
                validate_compute_nominal_recurrence(&candidate, &retained, &rows).is_err(),
                "duplicate edge {index}"
            );
            candidate.edges.remove(index);
            for field in 0..5 {
                let mut changed = edge;
                match field {
                    0 => changed.id ^= 1,
                    1 => changed.function.0 ^= 1,
                    2 => changed.source = BasicBlockId((edge.source.0 + 1) % 7),
                    3 => changed.target = BasicBlockId((edge.target.0 + 1) % 7),
                    _ => {
                        changed.kind = match edge.kind {
                            plan::EdgeKind::Goto => plan::EdgeKind::BranchTrue,
                            plan::EdgeKind::BranchTrue | plan::EdgeKind::BranchFalse => {
                                plan::EdgeKind::Goto
                            }
                        }
                    }
                }
                candidate.edges[index] = changed;
                assert!(
                    validate_compute_nominal_recurrence(&candidate, &retained, &rows).is_err(),
                    "edge {index}, field {field}"
                );
                candidate.edges[index] = edge;
            }
        }

        for index in 0..candidate.relationships.len() {
            let relation = candidate.relationships[index];
            candidate.relationships.remove(index);
            assert!(
                validate_compute_nominal_recurrence(&candidate, &retained, &rows).is_err(),
                "missing relationship {index}"
            );
            candidate.relationships.insert(index, relation);
            candidate.relationships.insert(index, relation);
            assert!(
                validate_compute_nominal_recurrence(&candidate, &retained, &rows).is_err(),
                "duplicate relationship {index}"
            );
            candidate.relationships.remove(index);
            for field in 0..7 {
                let mut changed = relation;
                match field {
                    0 => changed.operation ^= 1,
                    1 => changed.parent_operation ^= 1,
                    2 => changed.operand_ordinal ^= 1,
                    3 => changed.parent_operand_arity ^= 1,
                    4 => changed.continuation_operation ^= 1,
                    5 => changed.producer_operation ^= 1,
                    _ => {
                        changed.selected_target = match relation.selected_target {
                            Some(target) => Some(BasicBlockId((target.0 + 1) % 7)),
                            None => Some(BasicBlockId(0)),
                        }
                    }
                }
                candidate.relationships[index] = changed;
                assert!(
                    validate_compute_nominal_recurrence(&candidate, &retained, &rows).is_err(),
                    "relationship {index}, field {field}"
                );
                candidate.relationships[index] = relation;
            }
        }
        assert!(validate_compute_nominal_recurrence(&candidate, &retained, &rows).is_ok());
    }

    #[test]
    fn lowest_free_color_respects_canonical_interference() {
        let sites = [
            ValueSite {
                operation: 1,
                within_operation: 0,
            },
            ValueSite {
                operation: 2,
                within_operation: 0,
            },
            ValueSite {
                operation: 3,
                within_operation: 0,
            },
        ];
        assert_eq!(color(&sites, &[(0, 1)]).unwrap(), vec![0, 1, 0]);
        assert!(color(&sites, &[(1, 0)]).is_err());
        assert!(color(&sites, &[(0, 1), (0, 1)]).is_err());
    }
    #[test]
    fn short_inventory_includes_structurally_skipped_rhs_and_trap() {
        use super::super::{admit, fixture::Fixture, plan};
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("short").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let plan = plan::lower(&fixture, &contract).unwrap();
        let sites = short_sites(&plan).unwrap();
        assert_eq!(sites.len(), 12);
        for role in [
            SiteRole::ReturnDelivery,
            SiteRole::ControlValue,
            SiteRole::CallArgument,
            SiteRole::CallResult,
            SiteRole::Parameter,
            SiteRole::TrapOperand,
        ] {
            assert_eq!(sites.iter().filter(|site| site.role == role).count(), 1);
        }
        let (sites, edges) = short_partial_interference(&plan).unwrap();
        let keys: Vec<_> = sites.iter().map(|site| site.key).collect();
        let colors = color(&keys, &edges).unwrap();
        assert_eq!(&colors[..3], &[0, 1, 0]);
        validate_short_partial(&plan, &sites, &edges, &colors).unwrap();
        let mut missing = edges.clone();
        missing.pop();
        assert!(validate_short_partial(&plan, &sites, &missing, &colors).is_err());
        let mut wrong_colors = colors.clone();
        wrong_colors[0] = 1;
        assert!(validate_short_partial(&plan, &sites, &edges, &wrong_colors).is_err());
        let proof = validate_short_liveness(&plan).unwrap();
        assert_eq!(&proof.colors()[..3], &[0, 1, 0]);
        assert_eq!(proof.sites().len(), 12);
    }
    #[test]
    fn nominal_trap_graph_rejects_missing_extra_and_misidentified_sites() {
        use super::super::{admit, fixture::Fixture, plan};
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("trap").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let plan = plan::lower(&fixture, &contract).unwrap();
        let (sites, edges) = trap_nominal_lifetime_graph(&plan).unwrap();
        assert_eq!((sites.len(), edges.len()), (14, 26));
        assert!(validate_trap_nominal_graph(&plan, &sites, &edges).is_ok());
        let keys: Vec<_> = sites.iter().map(|site| site.key).collect();
        let colors = color(&keys, &edges).unwrap();
        assert!(validate_trap_nominal_coloring(&plan, &sites, &edges, &colors).is_ok());
        let mut nonminimal = colors.clone();
        nonminimal[0] = 1;
        assert!(validate_trap_nominal_coloring(&plan, &sites, &edges, &nonminimal).is_err());
        let (left, right) = edges[0];
        let mut collision = colors.clone();
        collision[usize::from(right)] = colors[usize::from(left)];
        assert!(validate_trap_nominal_coloring(&plan, &sites, &edges, &collision).is_err());
        let mut out_of_range = colors.clone();
        out_of_range[0] = 16;
        assert!(validate_trap_nominal_coloring(&plan, &sites, &edges, &out_of_range).is_err());
        assert!(
            validate_trap_nominal_coloring(&plan, &sites, &edges, &colors[..colors.len() - 1])
                .is_err()
        );

        let mut missing = edges.clone();
        missing.pop();
        assert!(validate_trap_nominal_graph(&plan, &sites, &missing).is_err());
        let extra = (0..sites.len())
            .flat_map(|a| (a + 1..sites.len()).map(move |b| (a, b)))
            .map(|(a, b)| (u16::try_from(a).unwrap(), u16::try_from(b).unwrap()))
            .find(|pair| edges.binary_search(pair).is_err())
            .unwrap();
        let mut added = edges.clone();
        added.insert(added.binary_search(&extra).unwrap_err(), extra);
        assert!(validate_trap_nominal_graph(&plan, &sites, &added).is_err());
        let mut wrong_delivery = sites.clone();
        wrong_delivery
            .iter_mut()
            .find(|site| site.role == SiteRole::ReturnDelivery)
            .unwrap()
            .subject ^= 1;
        assert!(validate_trap_nominal_graph(&plan, &wrong_delivery, &edges).is_err());
        let trap_operation = sites
            .iter()
            .find(|site| site.role == SiteRole::TrapOperand)
            .unwrap()
            .key
            .operation;
        let mut wrong_result = sites.clone();
        wrong_result
            .iter_mut()
            .find(|site| site.role == SiteRole::Expression && site.key.operation == trap_operation)
            .unwrap()
            .subject ^= 1;
        assert!(validate_trap_nominal_graph(&plan, &wrong_result, &edges).is_err());
    }
    #[test]
    fn structural_success_pairs_are_required_but_do_not_seal_trap_liveness() {
        use super::super::{admit, fixture::Fixture, plan};
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("trap").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let plan = plan::lower(&fixture, &contract).unwrap();
        let (sites, edges) = trap_structural_success_interference(&plan).unwrap();
        let (_, nominal) = trap_nominal_lifetime_graph(&plan).unwrap();
        assert_eq!((sites.len(), nominal.len(), edges.len()), (14, 26, 31));
        assert!(validate_trap_structural_success_interference(&plan, &sites, &edges).is_ok());
        let added: Vec<_> = edges
            .iter()
            .copied()
            .filter(|edge| nominal.binary_search(edge).is_err())
            .collect();
        assert_eq!(added.len(), 5);
        for edge in added {
            let mut missing = edges.clone();
            missing.remove(missing.binary_search(&edge).unwrap());
            assert!(
                validate_trap_structural_success_interference(&plan, &sites, &missing).is_err()
            );
        }
        let mut wrong = sites.clone();
        wrong
            .iter_mut()
            .find(|site| site.role == SiteRole::ReturnDelivery)
            .unwrap()
            .subject ^= 1;
        assert!(validate_trap_structural_success_interference(&plan, &wrong, &edges).is_err());
        // The proposal has no plan seal and must not be mistaken for
        // complete cut-prefix, generation, or terminal-retention proof.
    }
    #[test]
    fn trap_fragment_color_diagnostic_rejects_mixed_colorings() {
        use super::super::{admit, fixture::Fixture, plan};
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("trap").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let mut plan = plan::lower(&fixture, &contract).unwrap();
        let (sites, nominal_edges) = trap_nominal_lifetime_graph(&plan).unwrap();
        let keys: Vec<_> = sites.iter().map(|site| site.key).collect();
        let nominal = color(&keys, &nominal_edges).unwrap();
        let (_, structural_edges) = trap_structural_success_interference(&plan).unwrap();
        let structural = color(&keys, &structural_edges).unwrap();
        // No slot facts is not a positive compatibility result.
        assert!(trap_fragment_colors_match(&plan, &sites, &nominal).is_err());
        plan::populate_trap_nominal_fragments(&mut plan).unwrap();
        assert!(trap_fragment_colors_match(&plan, &sites, &structural).unwrap() > 0);
        let shape = plan::trap_structure(&plan).unwrap();
        let call = sites
            .iter()
            .position(|site| {
                site.key.operation as usize == shape.step_call && site.role == SiteRole::CallResult
            })
            .unwrap();
        assert_ne!(nominal[call], structural[call]);
        assert!(trap_fragment_colors_match(&plan, &sites, &nominal).is_err());
        let mut corrupt = structural.clone();
        corrupt[call] = 16;
        assert!(trap_fragment_colors_match(&plan, &sites, &corrupt).is_err());
    }
    #[test]
    fn trap_live_only_proposal_distinguishes_future_index_from_live_slot() {
        use super::super::{admit, fixture::Fixture, plan};
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("trap").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let plan = plan::lower(&fixture, &contract).unwrap();
        let shape = plan::trap_structure(&plan).unwrap();
        let [first, second] = plan.operations[shape.seed_record].children.as_slice() else {
            panic!("constructor arity")
        };
        let (sites, edges, colors) = trap_live_only_colors_proposal(&plan).unwrap();
        let find = |operation, role| {
            sites
                .iter()
                .position(|site| site.key.operation as usize == operation && site.role == role)
                .unwrap()
        };
        let seed = find(shape.seed_call, SiteRole::CallResult);
        let builder = find(shape.seed_record, SiteRole::RecordBuild);
        let first = find(*first, SiteRole::Expression);
        let second = find(*second, SiteRole::Expression);
        let edge = |a: usize, b: usize| {
            (
                u16::try_from(a.min(b)).unwrap(),
                u16::try_from(a.max(b)).unwrap(),
            )
        };
        assert!(seed < builder && builder < first && first < second);
        assert!(!edges.contains(&edge(seed, first)));
        assert!(edges.contains(&edge(builder, first)) && edges.contains(&edge(first, second)));
        assert!(edges.contains(&edge(seed, builder)));
        assert_eq!((colors[seed], colors[builder], colors[first]), (1, 0, 1));
        let (_, held_edges) = trap_structural_success_interference(&plan).unwrap();
        assert!(held_edges.contains(&edge(seed, first)));
        // The deliberately invalid live-only coloring permits a child to
        // overlap the held index and must fail the held-color guard.
        assert!(validate_trap_structural_colors(&plan, &sites, &held_edges, &colors).is_err());
        assert_eq!(edges.len(), 25);
    }
    #[test]
    fn trap_stop_shapes_distinguish_pre_entry_and_live_activations() {
        use super::super::{admit, fixture::Fixture, plan};
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("trap").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let plan = plan::lower(&fixture, &contract).unwrap();
        let shape = plan::trap_structure(&plan).unwrap();
        let paths = trap_lifetime_paths_proposal(&plan).unwrap();
        let stops = trap_stop_shapes_proposal(&plan).unwrap();
        assert_eq!(stops.len(), paths.nominal_cuts.len());
        let at_storage = |row| {
            let index = paths
                .nominal_cuts
                .iter()
                .position(|cut| cut.storage_row == Some(row))
                .unwrap();
            &stops[index]
        };
        assert!(at_storage(0).leaves.is_empty());
        assert_eq!(at_storage(1).leaves, vec![(3, None)]);
        assert_eq!(at_storage(18).leaves, vec![(3, Some(shape.step_call))]);
        let binary = paths
            .nominal_cuts
            .iter()
            .position(|cut| cut.operation == shape.step_binary && cut.kind == plan::CutKind::Fuel)
            .unwrap();
        assert_eq!(
            stops[binary].open_ancestors,
            vec![
                shape.step_return,
                shape.step_entry,
                shape.step_call,
                shape.root_return,
                shape.root_entry
            ]
        );
        assert_eq!(
            stops[binary].leaves,
            vec![(1, Some(shape.step_return)), (3, Some(shape.step_call))]
        );
        assert_eq!(at_storage(12).builder, TrapBuilderCutState::PartialMask3);
        assert_eq!(at_storage(13).builder, TrapBuilderCutState::AvailableMask3);
        for (stop, cut) in stops.iter().zip(&paths.nominal_cuts) {
            assert_eq!(stop.retained, cut.retained);
            assert_eq!(stop.builder, cut.builder);
        }
    }
    #[test]
    fn trap_first_failure_candidates_respect_nonzero_limits_and_prior_cuts() {
        use super::super::{admit, fixture::Fixture, plan};
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("trap").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let plan = plan::lower(&fixture, &contract).unwrap();
        let shape = plan::trap_structure(&plan).unwrap();
        let paths = trap_lifetime_paths_proposal(&plan).unwrap();
        let failures = trap_first_failures_proposal(&plan).unwrap();
        for candidate in &failures {
            assert!(candidate.limit > 0 && candidate.prior_maximum <= candidate.limit);
            assert_eq!(candidate.attempted, candidate.limit + 1);
            assert_eq!(paths.nominal_cuts[candidate.cut_index].kind, candidate.kind);
        }
        let for_kind = |kind| failures.iter().filter(move |row| row.kind == kind).count();
        assert_eq!(for_kind(plan::CutKind::Fuel), 17);
        assert_eq!(for_kind(plan::CutKind::CallDepth), 1);
        assert_eq!(for_kind(plan::CutKind::ExpressionDepth), 1);
        assert_eq!(for_kind(plan::CutKind::LogicalStorage), 13);
        let call = failures
            .iter()
            .find(|row| row.kind == plan::CutKind::CallDepth)
            .unwrap();
        assert_eq!(
            (call.limit, paths.nominal_cuts[call.cut_index].operation),
            (1, shape.seed_entry)
        );
        let storage = failures
            .iter()
            .find(|row| row.kind == plan::CutKind::LogicalStorage && row.limit == 1_263)
            .unwrap();
        assert_eq!(
            paths.nominal_cuts[storage.cut_index].operation,
            shape.step_entry
        );
        let [first_field, _] = plan.operations[shape.seed_record].children.as_slice() else {
            panic!("constructor arity")
        };
        let depth = failures
            .iter()
            .find(|row| row.kind == plan::CutKind::ExpressionDepth)
            .unwrap();
        assert_eq!(
            (depth.limit, paths.nominal_cuts[depth.cut_index].operation),
            (1, *first_field)
        );
        let fuel = failures
            .iter()
            .find(|row| row.kind == plan::CutKind::Fuel && row.limit == 17)
            .unwrap();
        let [_, right] = plan.operations[shape.step_binary].children.as_slice() else {
            panic!("binary arity")
        };
        assert_eq!(paths.nominal_cuts[fuel.cut_index].operation, *right);
    }
    #[test]
    fn trap_stop_suffix_shapes_preserve_retained_state_and_leave_order() {
        use super::super::{admit, fixture::Fixture, plan};
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("trap").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let plan = plan::lower(&fixture, &contract).unwrap();
        let shape = plan::trap_structure(&plan).unwrap();
        let failures = trap_first_failures_proposal(&plan).unwrap();
        let suffixes = trap_stop_suffixes_proposal(&plan).unwrap();
        assert_eq!(suffixes.len(), failures.len());
        validate_trap_stop_suffix_shapes(&plan, &suffixes).unwrap();
        let index_for = |kind, limit| {
            failures
                .iter()
                .position(|row| row.kind == kind && row.limit == limit)
                .unwrap()
        };
        let root = index_for(plan::CutKind::LogicalStorage, 87);
        assert_eq!(
            suffixes[root].events,
            vec![
                TrapStopEvent::LimitStop {
                    kind: plan::CutKind::LogicalStorage,
                    current: 0,
                    attempted: 88
                },
                TrapStopEvent::Terminal
            ]
        );
        let frame = index_for(plan::CutKind::LogicalStorage, 1_263);
        assert_eq!(
            suffixes[frame].events,
            vec![
                TrapStopEvent::LimitStop {
                    kind: plan::CutKind::LogicalStorage,
                    current: 1_200,
                    attempted: 1_264
                },
                TrapStopEvent::ActivationLeave {
                    function: 3,
                    stopped_operation: shape.step_entry,
                    ancestor: Some(shape.step_call)
                },
                TrapStopEvent::Terminal
            ]
        );
        let fuel = index_for(plan::CutKind::Fuel, 17);
        assert_eq!(suffixes[fuel].events.len(), 4);
        let paths = trap_lifetime_paths_proposal(&plan).unwrap();
        let retained = paths.nominal_cuts[failures[fuel].cut_index].retained;
        assert_ne!(retained.held, 0);
        assert_eq!(suffixes[fuel].terminal_retained.held, 0);
        assert_eq!(suffixes[fuel].terminal_retained.live, retained.live);
        assert_eq!(suffixes[fuel].terminal_retained.seen, retained.seen);
        let mut fabricated = suffixes.clone();
        fabricated[fuel].terminal_retained.live ^= retained.held;
        assert!(validate_trap_stop_suffix_shapes(&plan, &fabricated).is_err());
        let mut swapped = suffixes.clone();
        swapped[fuel].events.swap(1, 2);
        assert!(validate_trap_stop_suffix_shapes(&plan, &swapped).is_err());
        let mut missing = suffixes.clone();
        missing[frame].events.remove(1);
        assert!(validate_trap_stop_suffix_shapes(&plan, &missing).is_err());
        let mut changed = suffixes.clone();
        changed[root].events[0] = TrapStopEvent::LimitStop {
            kind: plan::CutKind::Fuel,
            current: 0,
            attempted: 88,
        };
        assert!(validate_trap_stop_suffix_shapes(&plan, &changed).is_err());
    }
    #[test]
    fn independent_trap_cut_prefix_check_rejects_order_and_state_changes() {
        use super::super::{admit, fixture::Fixture, plan};
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("trap").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let plan = plan::lower(&fixture, &contract).unwrap();
        let paths = trap_lifetime_paths_proposal(&plan).unwrap();
        validate_trap_cut_prefix_proposal(&plan, &paths.nominal_cuts).unwrap();
        let mut swapped = paths.nominal_cuts.clone();
        swapped.swap(0, 1);
        assert!(validate_trap_cut_prefix_proposal(&plan, &swapped).is_err());
        let mut missing = paths.nominal_cuts.clone();
        missing.pop();
        assert!(validate_trap_cut_prefix_proposal(&plan, &missing).is_err());
        let partial = paths
            .nominal_cuts
            .iter()
            .position(|cut| cut.storage_row == Some(12))
            .unwrap();
        let mut wrong_builder = paths.nominal_cuts.clone();
        wrong_builder[partial].builder = TrapBuilderCutState::AvailableMask3;
        assert!(validate_trap_cut_prefix_proposal(&plan, &wrong_builder).is_err());
        let mut wrong_live = paths.nominal_cuts.clone();
        wrong_live[partial].retained.live = 0;
        assert!(validate_trap_cut_prefix_proposal(&plan, &wrong_live).is_err());
        let mut wrong_hold = paths.nominal_cuts.clone();
        wrong_hold[partial].retained.held = 0;
        assert!(validate_trap_cut_prefix_proposal(&plan, &wrong_hold).is_err());
    }

    #[test]
    fn trap_cut_interference_includes_static_hold_against_live_children() {
        use super::super::{admit, fixture::Fixture, plan};
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("trap").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let plan = plan::lower(&fixture, &contract).unwrap();
        let paths = trap_lifetime_paths_proposal(&plan).unwrap();
        assert!(validate_trap_cut_prefix_proposal(&plan, &paths.nominal_cuts).is_ok());
        assert!(validate_trap_cut_interference(
            &plan,
            &paths.nominal_cuts,
            &paths.edges,
            &paths.colors
        )
        .is_ok());
        let prefix = paths
            .nominal_cuts
            .iter()
            .find(|cut| cut.storage_row == Some(11))
            .unwrap()
            .retained;
        assert_eq!(prefix.held.count_ones(), 1);
        assert_eq!(prefix.live.count_ones(), 2);
        let held = prefix.held.trailing_zeros() as usize;
        let live = prefix.live.trailing_zeros() as usize;
        let pair = (held.min(live) as u16, held.max(live) as u16);
        let mut missing = paths.edges.clone();
        let position = missing.binary_search(&pair).unwrap();
        missing.remove(position);
        assert!(validate_trap_cut_interference(
            &plan,
            &paths.nominal_cuts,
            &missing,
            &paths.colors
        )
        .is_err());
        let mut collision = paths.colors.clone();
        collision[live] = collision[held];
        assert!(validate_trap_cut_interference(
            &plan,
            &paths.nominal_cuts,
            &paths.edges,
            &collision
        )
        .is_err());
        // Raise the first site's color without colliding with any neighbor;
        // color zero is still free there, so this reaches the lowest-free rule
        // rather than failing the pairwise held/live conflict check.
        assert_eq!(paths.colors[0], 0);
        let replacement = (1u16..16)
            .find(|&color| {
                paths.edges.iter().all(|&(left, right)| {
                    (left != 0 || paths.colors[usize::from(right)] != color)
                        && (right != 0 || paths.colors[usize::from(left)] != color)
                })
            })
            .unwrap();
        let mut nonminimum = paths.colors.clone();
        nonminimum[0] = replacement;
        assert!(paths
            .edges
            .iter()
            .all(|&(left, right)| nonminimum[usize::from(left)] != nonminimum[usize::from(right)]));
        assert!(validate_trap_cut_interference(
            &plan,
            &paths.nominal_cuts,
            &paths.edges,
            &nonminimum
        )
        .is_err());
        assert!(validate_trap_cut_interference(
            &plan,
            &paths.nominal_cuts,
            &paths.edges,
            &paths.colors
        )
        .is_ok());
    }

    #[test]
    fn trap_candidate_cut_prefixes_retain_distinct_source_bound_lifetimes() {
        use super::super::{admit, fixture::Fixture, plan};
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("trap").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let plan = plan::lower(&fixture, &contract).unwrap();
        let shape = plan::trap_structure(&plan).unwrap();
        let paths = trap_lifetime_paths_proposal(&plan).unwrap();
        assert_eq!(
            (
                paths.sites.len(),
                paths.edges.len(),
                paths.nominal_cuts.len()
            ),
            (14, 31, 52)
        );
        let bit = |operation: usize, role: SiteRole| -> u16 {
            let index = paths
                .sites
                .iter()
                .position(|site| site.key.operation as usize == operation && site.role == role)
                .unwrap();
            1u16 << index
        };
        let [first, second] = plan.operations[shape.seed_record].children.as_slice() else {
            panic!("constructor children")
        };
        let f0 = bit(*first, SiteRole::Expression);
        let f1 = bit(*second, SiteRole::Expression);
        let build = bit(shape.seed_record, SiteRole::RecordBuild);
        let seed = bit(shape.seed_call, SiteRole::CallResult);
        let local = bit(shape.initial_let, SiteRole::Local);
        let argument = bit(shape.call_argument, SiteRole::CallArgument);
        let step = bit(shape.step_call, SiteRole::CallResult);
        let parameter = bit(shape.step_entry, SiteRole::Parameter);
        let trap = bit(shape.step_binary, SiteRole::TrapOperand);
        let result = bit(shape.step_binary, SiteRole::Expression);
        let delivery = bit(shape.root_return, SiteRole::ReturnDelivery);
        let at = |row: usize| {
            paths
                .nominal_cuts
                .iter()
                .find(|cut| cut.storage_row == Some(row))
                .unwrap()
                .retained
        };
        // A failed field-buffer cut retains both actual children and no
        // builder; its color hold is not a carrier destination.
        assert_eq!((at(11).held, at(11).live), (seed, f0 | f1));
        // Once both child copies have committed, publication may fail while
        // the partial builder remains live and the children are already vacant.
        assert_eq!((at(12).held, at(12).live), (seed, build));
        let builder_at = |row: usize| {
            paths
                .nominal_cuts
                .iter()
                .find(|cut| cut.storage_row == Some(row))
                .unwrap()
                .builder
        };
        // The live bits alone cannot distinguish these three boundaries.
        assert_eq!(builder_at(11), TrapBuilderCutState::NotReserved);
        assert_eq!(at(12), at(13));
        assert_eq!(builder_at(12), TrapBuilderCutState::PartialMask3);
        assert_eq!(builder_at(13), TrapBuilderCutState::AvailableMask3);
        assert_eq!(builder_at(14), TrapBuilderCutState::Transferred);
        // Entry fuel/depth/frame cuts precede ACTIVATION_ENTER: a failing
        // entry cannot create the callee's static hold.
        assert_eq!(at(5).held, 0);
        assert_eq!(at(6).held, seed);
        assert_eq!((at(17).held, at(17).live), (0, local));
        assert_eq!((at(18).held, at(18).live), (0, local | argument));
        assert_eq!((at(19).held, at(19).live), (step, local | parameter));
        let terminal = *paths.trap.last().unwrap();
        assert_eq!(
            (terminal.held, terminal.live),
            (0, local | parameter | trap)
        );
        assert_eq!((terminal.seen & result, terminal.seen & delivery), (0, 0));
        // The final static transition abandons the step hold and does not
        // reserve, vacate, transfer, or otherwise change a carrier slot.
        let before_leave = paths.trap[paths.trap.len() - 2];
        assert_eq!(before_leave.held, step);
        assert_eq!(before_leave.live, terminal.live);
        assert_eq!(before_leave.seen, terminal.seen);
        // Successful Return alone converts the hold into the designated
        // call-result generation, while its source remains live.
        assert!(paths.success.windows(2).any(|pair| pair[0].held & step != 0
            && pair[0].live & step == 0
            && pair[1].held & step == 0
            && pair[1].live & step != 0));
        let successful = *paths.success.last().unwrap();
        assert_eq!((successful.held, successful.live), (0, delivery));
        assert_eq!(successful.seen & trap, 0);
        for rows in [&paths.trap, &paths.success] {
            assert!(rows
                .iter()
                .all(|row| row.held & row.live == 0 && (row.held | row.live) & !row.seen == 0));
            assert!(rows
                .windows(2)
                .all(|pair| pair[0].seen & !pair[1].seen == 0));
        }
        assert!(
            validate_trap_structural_colors(&plan, &paths.sites, &paths.edges, &paths.colors)
                .is_ok()
        );
        let mut nonminimal = paths.colors.clone();
        nonminimal[0] = 1;
        assert!(
            validate_trap_structural_colors(&plan, &paths.sites, &paths.edges, &nonminimal)
                .is_err()
        );
        let (left, right) = paths.edges[0];
        let mut collision = paths.colors.clone();
        collision[usize::from(right)] = paths.colors[usize::from(left)];
        assert!(
            validate_trap_structural_colors(&plan, &paths.sites, &paths.edges, &collision).is_err()
        );
        assert!(validate_trap_structural_colors(
            &plan,
            &paths.sites,
            &paths.edges,
            &paths.colors[..paths.colors.len() - 1]
        )
        .is_err());
    }

    #[test]
    fn trap_builder_source_actions_reject_swaps_masks_and_transfers() {
        use super::super::{admit, fixture::Fixture, plan};
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("trap").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let plan = plan::lower(&fixture, &contract).unwrap();
        let shape = plan::trap_structure(&plan).unwrap();
        let [left, x] = plan.operations[shape.seed_record].children.as_slice() else {
            panic!("constructor children")
        };
        let original = [
            TrapBuilderAction::Reserve,
            TrapBuilderAction::Partial {
                child: *left,
                field: 1,
                before: 0,
                after: 2,
            },
            TrapBuilderAction::Vacate { child: *left },
            TrapBuilderAction::Partial {
                child: *x,
                field: 0,
                before: 2,
                after: 3,
            },
            TrapBuilderAction::Vacate { child: *x },
            TrapBuilderAction::Available,
        ];
        assert!(validate_trap_builder_actions(&plan, &original).is_ok());
        let mut changed = original;
        changed.swap(1, 2);
        assert!(validate_trap_builder_actions(&plan, &changed).is_err());
        changed = original;
        changed.swap(3, 4);
        assert!(validate_trap_builder_actions(&plan, &changed).is_err());
        changed = original;
        changed[1] = TrapBuilderAction::Partial {
            child: *x,
            field: 1,
            before: 0,
            after: 2,
        };
        assert!(validate_trap_builder_actions(&plan, &changed).is_err());
        changed = original;
        changed[3] = TrapBuilderAction::Partial {
            child: *x,
            field: 0,
            before: 2,
            after: 2,
        };
        assert!(validate_trap_builder_actions(&plan, &changed).is_err());
        changed = original;
        changed[2] = TrapBuilderAction::Transfer;
        assert!(validate_trap_builder_actions(&plan, &changed).is_err());
        assert!(validate_trap_builder_actions(&plan, &original[..5]).is_err());
    }
    #[test]
    fn compute_nominal_sites_rederive_roles_subjects_and_order() {
        use super::super::{admit, compute_plan, fixture::Fixture, plan};
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("compute").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let plan = plan::lower(&fixture, &contract).unwrap();
        let sites = compute_plan::successful_value_sites(&plan).unwrap();
        assert_eq!(sites.len(), 27);
        assert!(validate_compute_nominal_sites(&plan, &sites).is_ok());
        let mut missing = sites.clone();
        missing.pop();
        assert!(validate_compute_nominal_sites(&plan, &missing).is_err());
        let mut extra = sites.clone();
        extra.push(sites[0]);
        assert!(validate_compute_nominal_sites(&plan, &extra).is_err());
        let mut wrong_role = sites.clone();
        wrong_role
            .iter_mut()
            .find(|site| site.role == SiteRole::ControlValue)
            .unwrap()
            .role = SiteRole::Expression;
        assert!(validate_compute_nominal_sites(&plan, &wrong_role).is_err());
        let mut wrong_subject = sites.clone();
        wrong_subject
            .iter_mut()
            .find(|site| site.role == SiteRole::Local)
            .unwrap()
            .subject ^= 1;
        assert!(validate_compute_nominal_sites(&plan, &wrong_subject).is_err());
        let mut wrong_order = sites.clone();
        wrong_order.swap(0, 1);
        assert!(validate_compute_nominal_sites(&plan, &wrong_order).is_err());
        let mut wrong_generation_site = sites.clone();
        wrong_generation_site[0].key.within_operation = 1;
        assert!(validate_compute_nominal_sites(&plan, &wrong_generation_site).is_err());
    }
    #[test]
    fn wide_original_site_and_independent_color_guards_reject_mutations() {
        use super::super::{admit, fixture::Fixture, plan};
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("wide_trap").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let mut plan = plan::lower(&fixture, &contract).unwrap();
        let (sites, edges) = wide_interference(&plan).unwrap();
        let keys: Vec<_> = sites.iter().map(|site| site.key).collect();
        let colors = color(&keys, &edges).unwrap();
        assert!(validate_wide_partial(&plan, &sites, &edges, &colors).is_ok());
        let mut bad_subject = sites.clone();
        bad_subject[0].subject ^= 1;
        assert!(validate_wide_partial(&plan, &bad_subject, &edges, &colors).is_err());
        let mut bad_index = sites.clone();
        bad_index
            .iter_mut()
            .find(|site| site.role == SiteRole::TrapOperand)
            .unwrap()
            .key
            .within_operation = 2;
        assert!(validate_wide_partial(&plan, &bad_index, &edges, &colors).is_err());
        let mut missing_edge = edges.clone();
        missing_edge.pop();
        assert!(validate_wide_partial(&plan, &sites, &missing_edge, &colors).is_err());
        let mut nonminimal = colors.clone();
        nonminimal[0] = 1;
        assert!(validate_wide_partial(&plan, &sites, &edges, &nonminimal).is_err());
        plan::populate_wide_proposal(&mut plan).unwrap();
        assert!(wide_nominal_slot_intervals(&plan).is_ok());
    }

    #[test]
    fn wide_call_hold_starts_at_entry_after_failed_cut_prefixes() {
        use super::super::plan::EventKind;
        use super::super::{admit, fixture::Fixture, plan};
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("wide_trap").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let mut candidate = plan::lower(&fixture, &contract).unwrap();
        plan::populate_wide_proposal(&mut candidate).unwrap();
        let reach = plan::wide_reach_proposal(&candidate).unwrap();
        let [_, _, _, call, seed_entry, seed_return, seed_value, rhs] =
            reach.map(|row| row.operation as usize);
        let cuts = wide_hold_cut_prefixes(&candidate).unwrap();
        assert_eq!(cuts.len(), 24);
        let entry_cuts: Vec<_> = cuts
            .iter()
            .filter(|cut| cut.operation == seed_entry)
            .collect();
        assert_eq!(entry_cuts.len(), 3);
        assert!(entry_cuts.iter().all(|cut| !cut.call_hold_active
            && !cut.call_published
            && cut.prior_slot_transitions == 0));
        let entry = candidate.operations[seed_entry].facts.as_ref().unwrap();
        assert_eq!(entry.template[4].kind, EventKind::ActivationEnter);
        assert!(entry
            .template
            .iter()
            .all(|step| !matches!(step.kind, EventKind::SlotWrite | EventKind::SlotTransfer)));
        assert!(cuts
            .iter()
            .filter(|cut| cut.operation == seed_value || cut.operation == seed_return)
            .all(|cut| cut.call_hold_active && !cut.call_published));
        assert!(cuts
            .iter()
            .filter(|cut| cut.operation == rhs)
            .all(|cut| !cut.call_hold_active && cut.call_published));

        // These mutations must fail the earlier source-template shape guard;
        // they do not isolate the later transition counter.
        candidate.operations[seed_entry]
            .facts
            .as_mut()
            .unwrap()
            .template[4]
            .kind = EventKind::SlotWrite;
        assert!(wide_hold_cut_prefixes(&candidate).is_err());
        candidate.operations[seed_entry]
            .facts
            .as_mut()
            .unwrap()
            .template[4]
            .kind = EventKind::ActivationEnter;
        candidate.operations[call].facts.as_mut().unwrap().template[3].kind =
            EventKind::SlotTransfer;
        assert!(wide_hold_cut_prefixes(&candidate).is_err());
    }
}
