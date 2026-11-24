//! Original-MIR inventory for the fixed `compute` closure.
//!
//! This is deliberately only a source-bound *part* of the compute plan: it
//! neither simulates a machine session nor establishes dynamic liveness,
//! storage cuts, event templates, or a `ValidatedPlan`. An emitter must not
//! use this inventory as authority. Those obligations require independent
//! complete expansion and validation before native entry.
use crate::{ast::BinaryOp, hir::{ExprKind, FieldId, FunctionId, LocalId, Place, RecordId}, mir::{Statement, Terminator}};
use super::plan::{NativePlanV1, PlanRole};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ComputeStructure {
    pub(super) root_entry: usize,
    pub(super) seed_entry: usize,
    pub(super) step_entry: usize,
    pub(super) initial_let: usize,
    pub(super) next_let: usize,
    pub(super) seed_call: usize,
    pub(super) step_call: usize,
    pub(super) record_build: usize,
    pub(super) step_subtract: usize,
    pub(super) branches: [usize; 2],
    pub(super) field_assignments: [usize; 3],
    pub(super) root_return: usize,
}

/// Locate an operation by its original function, block, role, and MIR source
/// position. Duplicate matches, missing positions, and out-of-range indexes
/// fail closed. This code never relies on an interpreter or another engine.
fn operation(plan: &NativePlanV1<'_>, function: FunctionId, block: crate::mir::BasicBlockId,
             statement: usize, role: PlanRole) -> Result<usize, ()> {
    let mut matches = plan.operations.iter().enumerate().filter(|(_, op)|
        op.function == function && op.block == block && op.statement == statement && op.role == role);
    let found = matches.next().ok_or(())?.0;
    if matches.next().is_some() { return Err(()); }
    Ok(found)
}
fn entry(plan: &NativePlanV1<'_>, function: FunctionId) -> Result<usize, ()> {
    let mut entries = plan.operations.iter().enumerate().filter(|(_, op)|
        op.function == function && op.role == PlanRole::Entry);
    let found = entries.next().ok_or(())?.0;
    if entries.next().is_some() { return Err(()); }
    Ok(found)
}
fn unique(slot: &mut Option<usize>, value: usize) -> Result<(), ()> {
    if slot.replace(value).is_some() { return Err(()); }
    Ok(())
}

/// Re-derive the closed source structure from the approved executable, then
/// bind every selected producer to the proposed plan operation. This only
/// checks static shape; in particular no count below is a dynamic event count.
pub(super) fn structure(plan: &NativePlanV1<'_>) -> Result<ComputeStructure, ()> {
    super::validate::structural(plan).map_err(|_| ())?;
    if plan.root != FunctionId(2) || plan.functions.len() != 3 ||
        ![0, 1, 2].iter().all(|&id| plan.functions.iter().filter(|f| f.id == FunctionId(id)).count() == 1) {
        return Err(());
    }
    let root = plan.executable.function(FunctionId(2)).map_err(|_| ())?;
    let seed = plan.executable.function(FunctionId(0)).map_err(|_| ())?;
    let step = plan.executable.function(FunctionId(1)).map_err(|_| ())?;
    let mut initial = None; let mut next = None;
    let mut seed_call = None; let mut step_call = None;
    let mut branches = Vec::new(); branches.try_reserve_exact(2).map_err(|_| ())?;
    let mut assigns = Vec::new(); assigns.try_reserve_exact(3).map_err(|_| ())?;
    let mut root_return = None;
    let mut loop_condition = 0; let mut inner_condition = 0;
    let mut direct_x = 0; let mut decremented_x = 0; let mut decremented_left = 0;
    for (block_id, block) in root.blocks() {
        for (index, statement) in block.statements().iter().enumerate() {
            let id = operation(plan, FunctionId(2), block_id, index, PlanRole::Statement)?;
            match statement {
                Statement::Let { initializer, local, .. } => {
                    let ExprKind::Call { function, arguments } = &initializer.kind else { return Err(()) };
                    let call = *plan.operations.get(id).ok_or(())?.children.first().ok_or(())?;
                    if plan.operations.get(id).ok_or(())?.children.len() != 1 ||
                        plan.operations.get(call).and_then(|op| op.expression.as_ref()) != Some(initializer) { return Err(()); }
                    match (function.0, arguments.len()) {
                        (0, 0) if *local == LocalId(0) => {
                            unique(&mut initial, id)?; unique(&mut seed_call, call)?;
                        },
                        (1, 1) if *local == LocalId(1) && matches!(&arguments[0].kind,
                            ExprKind::CopyFieldRead { owner: Place::Local(LocalId(0)),
                                record: RecordId(0), field: FieldId(0) }) => {
                            unique(&mut next, id)?; unique(&mut step_call, call)?;
                        },
                        _ => return Err(()),
                    }
                },
                Statement::CopyFieldAssign { owner: LocalId(0), record: RecordId(0), field, value, .. } => {
                    match (field.0, &value.kind) {
                        (0, ExprKind::Local(LocalId(1))) => direct_x += 1,
                        (0, ExprKind::Binary { op: BinaryOp::Subtract, left, right })
                            if matches!(&left.kind, ExprKind::Local(LocalId(1)))
                                && matches!(&right.kind, ExprKind::IntegerLiteral(1)) => decremented_x += 1,
                        (1, ExprKind::Binary { op: BinaryOp::Subtract, left, right })
                            if matches!(&left.kind, ExprKind::CopyFieldRead { owner: Place::Local(LocalId(0)),
                                record: RecordId(0), field: FieldId(1) })
                                && matches!(&right.kind, ExprKind::IntegerLiteral(1)) => decremented_left += 1,
                        _ => return Err(()),
                    }
                    if assigns.len() == 3 { return Err(()); }
                    assigns.push(id);
                },
                _ => return Err(()),
            }
        }
        let id = operation(plan, FunctionId(2), block_id, block.statements().len(), PlanRole::Terminator)?;
        match block.terminator() {
            Terminator::Branch { condition, .. } => {
                let ExprKind::Binary { op: BinaryOp::LessEqual, left, right } = &condition.kind else { return Err(()) };
                if matches!(&left.kind, ExprKind::IntegerLiteral(1))
                    && matches!(&right.kind, ExprKind::CopyFieldRead { owner: Place::Local(LocalId(0)),
                        record: RecordId(0), field: FieldId(1) }) { loop_condition += 1; }
                else if matches!(&left.kind, ExprKind::Local(LocalId(1)))
                    && matches!(&right.kind, ExprKind::IntegerLiteral(16)) { inner_condition += 1; }
                else { return Err(()); }
                if branches.len() == 2 { return Err(()); }
                branches.push(id);
            },
            Terminator::Return { value } => {
                if !matches!(&value.kind, ExprKind::Local(LocalId(0))) { return Err(()); }
                unique(&mut root_return, id)?;
            },
            Terminator::Goto { .. } => (),
            _ => return Err(()),
        }
    }
    if branches.len() != 2 || assigns.len() != 3 || loop_condition != 1 || inner_condition != 1
        || direct_x != 1 || decremented_x != 1 || decremented_left != 1 { return Err(()); }
    let mut seed_blocks = seed.blocks();
    let (seed_block, seed_body) = seed_blocks.next().ok_or(())?;
    if seed_blocks.next().is_some() || !seed_body.statements().is_empty() { return Err(()); }
    let Terminator::Return { value: seed_value } = seed_body.terminator() else { return Err(()) };
    let ExprKind::RecordConstruct { record: RecordId(0), fields } = &seed_value.kind else { return Err(()) };
    if fields.len() != 2 || fields[0].field != FieldId(1) || fields[1].field != FieldId(0)
        || !matches!(&fields[0].value.kind, ExprKind::FormedRangeLiteral(64)) ||
        !matches!(&fields[1].value.kind, ExprKind::FormedRangeLiteral(10)) { return Err(()); }
    let seed_return = operation(plan, FunctionId(0), seed_block, 0, PlanRole::Terminator)?;
    let record_build = *plan.operations.get(seed_return).ok_or(())?.children.first().ok_or(())?;
    if plan.operations.get(record_build).and_then(|op| op.expression.as_ref()) != Some(seed_value) { return Err(()); }
    let mut step_blocks = step.blocks();
    let (step_block, step_body) = step_blocks.next().ok_or(())?;
    if step_blocks.next().is_some() || !step_body.statements().is_empty() { return Err(()); }
    let Terminator::Return { value: step_value } = step_body.terminator() else { return Err(()) };
    let ExprKind::Binary { op: BinaryOp::Subtract, left, right } = &step_value.kind else { return Err(()) };
    if !matches!(&left.kind, ExprKind::Parameter(_)) || !matches!(&right.kind, ExprKind::IntegerLiteral(-3)) { return Err(()); }
    let step_return = operation(plan, FunctionId(1), step_block, 0, PlanRole::Terminator)?;
    let step_subtract = *plan.operations.get(step_return).ok_or(())?.children.first().ok_or(())?;
    if plan.operations.get(step_subtract).and_then(|op| op.expression.as_ref()) != Some(step_value) { return Err(()); }
    Ok(ComputeStructure { root_entry: entry(plan, FunctionId(2))?, seed_entry: entry(plan, FunctionId(0))?,
        step_entry: entry(plan, FunctionId(1))?, initial_let: initial.ok_or(())?, next_let: next.ok_or(())?,
        seed_call: seed_call.ok_or(())?, step_call: step_call.ok_or(())?, record_build, step_subtract,
        branches: [branches[0], branches[1]], field_assignments: [assigns[0], assigns[1], assigns[2]],
        root_return: root_return.ok_or(())? })
}

/// The original-MIR branch and its two possible contained-work successors.
/// This is a source-level proposal, not an observed Bool or a selected edge.
/// Slot identities, actual condition value, work ordering, and a plan seal
/// require the independent dynamic validators.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ComputeBranchProposal {
    pub(super) operation: usize,
    pub(super) condition: usize,
    pub(super) operand: super::plan::ReachRelationship,
    pub(super) if_true: super::plan::PlanEdge,
    pub(super) if_false: super::plan::PlanEdge,
    pub(super) true_successor: super::plan::ReachRelationship,
    pub(super) false_successor: super::plan::ReachRelationship,
}

/// Bind the loop and inner compute Branch operations to their actual MIR
/// condition and both possible CFG/FA3 successors. The array is in original
/// block traversal order; it does not prescribe a dynamic execution order.
pub(super) fn branch_operation_proposals(plan: &NativePlanV1<'_>)
    -> Result<[ComputeBranchProposal; 2], ()> {
    use crate::hir::ExprType;
    let shape = structure(plan)?;
    super::validate::edges(plan).map_err(|_| ())?;
    super::validate::relationships(plan).map_err(|_| ())?;
    let root = plan.executable.function(plan.root).map_err(|_| ())?;
    let proposal = |index: usize| -> Result<ComputeBranchProposal, ()> {
        let op = plan.operations.get(index).ok_or(())?;
        if op.function != plan.root || op.role != PlanRole::Terminator { return Err(()); }
        let block = root.block(op.block);
        let Terminator::Branch { condition, then_target, else_target } = block.terminator()
            else { return Err(()); };
        let [child] = op.children.as_slice() else { return Err(()); };
        let child_op = plan.operations.get(*child).ok_or(())?;
        if condition.ty != ExprType::Bool || child_op.expression.as_ref() != Some(condition)
            || child_op.function != op.function || child_op.block != op.block { return Err(()); }
        let operand = super::plan::operand_relationship(plan, index, 0).map_err(|_| ())?;
        if usize::try_from(operand.operation).ok() != Some(*child)
            || !super::plan::relationship_matches(plan, operand) { return Err(()); }
        let if_true = super::plan::selected_branch_edge(plan, op.function, op.block, true).map_err(|_| ())?;
        let if_false = super::plan::selected_branch_edge(plan, op.function, op.block, false).map_err(|_| ())?;
        if if_true.target != *then_target || if_false.target != *else_target
            || if_true.id == if_false.id { return Err(()); }
        let successor = |target| -> Result<super::plan::ReachRelationship, ()> {
            let target_block = root.block(target);
            let role = if target_block.statements().is_empty() { PlanRole::Terminator } else { PlanRole::Statement };
            let next = operation(plan, op.function, target, 0, role)?;
            let relation = super::plan::contained_relationship(plan, shape.root_entry, index, next, Some(target))
                .map_err(|_| ())?;
            if !super::plan::relationship_matches(plan, relation) { return Err(()); }
            Ok(relation)
        };
        Ok(ComputeBranchProposal { operation: index, condition: *child, operand,
            if_true, if_false, true_successor: successor(*then_target)?,
            false_successor: successor(*else_target)? })
    };
    Ok([proposal(shape.branches[0])?, proposal(shape.branches[1])?])
}

/// Propose the source-level value-site inventory for successful `compute`
/// paths. Its output is not a color proof: caller must independently derive
/// lifetimes/interference on all nominal and stop paths before using any slot.
/// A condition, argument, call result, or record constructor is one semantic
/// generation, not both that specialized role and a second expression value.
pub(super) fn successful_value_sites(plan: &NativePlanV1<'_>) -> Result<Vec<super::liveness::Site>, ()> {
    use super::liveness::{Site, SiteRole, ValueSite};
    let shape = structure(plan)?;
    let mut sites = Vec::new(); sites.try_reserve_exact(64).map_err(|_| ())?;
    for (index, op) in plan.operations.iter().enumerate() {
        let operation = u32::try_from(index).map_err(|_| ())?;
        let mut add = |role, subject| -> Result<(), ()> {
            if sites.len() == 64 { return Err(()); }
            sites.push(Site { key: ValueSite { operation, within_operation: 0 }, role, subject });
            Ok(())
        };
        match op.role {
            PlanRole::Entry if index == shape.step_entry => {
                let function = plan.executable.program.function(FunctionId(1)).as_ordinary().ok_or(())?;
                if function.parameters.len() != 1 { return Err(()); }
                add(SiteRole::Parameter, u32::try_from(function.parameters[0].0).map_err(|_| ())?)?;
            },
            PlanRole::Statement if index == shape.initial_let || index == shape.next_let => {
                let function = plan.executable.function(op.function).map_err(|_| ())?;
                let block = function.block(op.block);
                let Statement::Let { local, .. } = block.statements().get(op.statement).ok_or(())? else { return Err(()) };
                add(SiteRole::Local, u32::try_from(local.0).map_err(|_| ())?)?;
            },
            PlanRole::Terminator if index == shape.root_return => add(SiteRole::ReturnDelivery, operation)?,
            PlanRole::Expression => {
                let expression = op.expression.as_ref().ok_or(())?;
                let mut parents = plan.operations.iter().enumerate().filter(|(_, parent)| parent.children.contains(&index));
                let (parent_id, parent) = parents.next().ok_or(())?;
                if parents.next().is_some() { return Err(()); }
                let is_argument = matches!(parent.expression.as_ref().map(|e| &e.kind), Some(ExprKind::Call { .. }));
                let is_control = shape.branches.contains(&parent_id);
                let role = if matches!(&expression.kind, ExprKind::RecordConstruct { .. }) { SiteRole::RecordBuild }
                    else if matches!(&expression.kind, ExprKind::Call { .. }) { SiteRole::CallResult }
                    else if is_argument { SiteRole::CallArgument }
                    else if is_control { SiteRole::ControlValue }
                    else { SiteRole::Expression };
                add(role, operation)?;
            },
            _ => (),
        }
    }
    if sites.windows(2).any(|pair| pair[0].key >= pair[1].key) { return Err(()); }
    for (role, expected) in [(SiteRole::Parameter, 1), (SiteRole::Local, 2),
        (SiteRole::RecordBuild, 1), (SiteRole::CallResult, 2),
        (SiteRole::CallArgument, 1), (SiteRole::ControlValue, 2),
        (SiteRole::ReturnDelivery, 1)] {
        if sites.iter().filter(|site| site.role == role).count() != expected { return Err(()); }
    }
    // This checks the proposal against the original-MIR rewalk; it does not
    // establish interference, stop paths, event replay, or a plan seal.
    super::liveness::validate_compute_nominal_sites(plan, &sites)?;
    Ok(sites)
}

/// Necessary interference imposed by the owner's exclusive call-result hold
/// for the exact compute closure. This is a subset, not a complete graph or
/// permission to select colors. It includes the successful-value sites of
/// both callees and the caller values already live at step entry. It does not
/// enumerate trap operands or establish complete fault and terminal paths.
/// The hold is a static constraint, not a carrier slot transition or a
/// generation.
pub(super) fn compute_call_hold_interference(plan: &NativePlanV1<'_>)
    -> Result<(Vec<super::liveness::Site>, Vec<(u16, u16)>), ()> {
    use super::liveness::SiteRole;
    let shape = structure(plan)?;
    super::validate::relationships(plan).map_err(|_| ())?;
    let sites = successful_value_sites(plan)?;
    let mut edges = Vec::new();
    edges.try_reserve_exact(16).map_err(|_| ())?;
    let site = |operation: usize, role: SiteRole| -> Result<usize, ()> {
        let mut matches = sites.iter().enumerate().filter(|(_, value)|
            value.key.operation as usize == operation && value.role == role);
        let index = matches.next().ok_or(())?.0;
        if matches.next().is_some() { return Err(()); }
        Ok(index)
    };
    let mut add = |first: usize, second: usize| -> Result<(), ()> {
        if first == second { return Err(()); }
        let edge = (u16::try_from(first.min(second)).map_err(|_| ())?,
            u16::try_from(first.max(second)).map_err(|_| ())?);
        match edges.binary_search(&edge) {
            Ok(_) => (),
            Err(index) if edges.len() < 16 => edges.insert(index, edge),
            Err(_) => return Err(()),
        }
        Ok(())
    };
    for (call, entry, function) in [(shape.seed_call, shape.seed_entry, FunctionId(0)),
                                    (shape.step_call, shape.step_entry, FunctionId(1))] {
        let relation = super::plan::contained_relationship(plan, call, call, entry, None)
            .map_err(|_| ())?;
        if !super::plan::relationship_matches(plan, relation) ||
            plan.operations.get(entry).map(|op| op.function) != Some(function) { return Err(()); }
        let result = site(call, SiteRole::CallResult)?;
        let mut callee_sites = 0usize;
        for (index, value) in sites.iter().enumerate() {
            let operation = usize::try_from(value.key.operation).map_err(|_| ())?;
            if plan.operations.get(operation).ok_or(())?.function == function {
                add(result, index)?;
                callee_sites = callee_sites.checked_add(1).ok_or(())?;
            }
        }
        // Original MIR admits only seed's constructor/children and step's
        // parameter, Binary and operands; nested nonroot calls are absent.
        if callee_sites != if function == FunctionId(0) { 3 } else { 4 } { return Err(()); }
    }
    let step_result = site(shape.step_call, SiteRole::CallResult)?;
    let root_local = site(shape.initial_let, SiteRole::Local)?;
    let [argument] = plan.operations.get(shape.step_call).ok_or(())?.children.as_slice()
        else { return Err(()); };
    let argument = site(*argument, SiteRole::CallArgument)?;
    // At step ACTIVATION_ENTER, the owned root record still exists and the
    // Copy argument remains live until the callee receives it. The previous
    // `next` local has already been reset; it is not invented as a live row.
    add(step_result, root_local)?;
    add(step_result, argument)?;
    Ok((sites, edges))
}

/// Reject an overlap in the necessary held-result constraints. This is not an
/// independently sealed graph, complete coloring, or dynamic event replay.
pub(super) fn check_compute_call_hold_colors(plan: &NativePlanV1<'_>, colors: &[u16])
    -> Result<(), ()> {
    let (sites, edges) = compute_call_hold_interference(plan)?;
    if colors.len() != sites.len() || colors.iter().any(|&color| color >= 16) { return Err(()); }
    for (left, right) in edges {
        if colors[usize::from(left)] == colors[usize::from(right)] { return Err(()); }
    }
    Ok(())
}

/// One root-activation local generation, checked without deriving any value
/// from a peer or a predicted iteration count. This component has no path to a
/// validated plan or view: an ordered replay must select the actual reserve
/// and vacancy records, validate their subject/type/slot, and call it at those
/// exact occurrences before its result can contribute to a larger proof.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct NextLocalGeneration {
    activation: u32,
    last: u32,
    live: Option<u32>,
}
impl NextLocalGeneration {
    fn new(activation: u32) -> Result<Self, ()> {
        if activation == 0 || activation == u32::MAX { return Err(()); }
        Ok(Self { activation, last: 0, live: None })
    }
    fn reserve(&mut self, activation: u32, generation: u32) -> Result<(), ()> {
        if activation != self.activation || self.live.is_some() || generation == 0
            || self.last.checked_add(1) != Some(generation) { return Err(()); }
        self.last = generation;
        self.live = Some(generation);
        Ok(())
    }
    fn vacate(&mut self, activation: u32, generation: u32) -> Result<(), ()> {
        if activation != self.activation || self.live != Some(generation) { return Err(()); }
        self.live = None;
        Ok(())
    }
}

/// A bounded abstract replay of the root `next` local, not a carrier event or
/// validated trace. The caller must independently bind each item to its actual
/// cut/slot event, root activation, source occurrence, and terminal chain.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NextLocalTransition {
    LookupSucceeded,
    LookupFailed,
    Vacate { activation: u32, generation: u32 },
    Publish { activation: u32, generation: u32 },
    StopBeforePublication,
    /// Stop at a Ready boundary; the local may be live or not yet created.
    StopAtReady,
    /// Stop at the root Return before its frame-retirement slot events. This
    /// is an abstract prefix, not a completed Return or terminal execution.
    BeforeReturnRetirement,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NextLocalEndKind { LookupFailed, BeforePublication, AtReady, BeforeReturnRetirement }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct NextLocalEnd {
    pub(super) kind: NextLocalEndKind,
    pub(super) last_generation: u32,
    pub(super) live_generation: Option<u32>,
    pub(super) successful_lookups: u32,
}

/// Check generation non-overlap for one supplied abstract root-local path.
/// The 64-lookup bound is the frozen compute loop bound. This does not derive
/// the supplied path, prove branch feasibility, cover other value sites, bind
/// physical colors, or authorize emission; those remain independent duties.
pub(super) fn check_next_local_path(activation: u32, transitions: &[NextLocalTransition])
    -> Result<NextLocalEnd, ()> {
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Phase { Ready, NeedVacancy, NeedPublication }
    if transitions.is_empty() || transitions.len() > 193 { return Err(()); }
    let mut local = NextLocalGeneration::new(activation)?;
    let mut phase = Phase::Ready;
    let mut lookups = 0u32;
    let mut end = None;
    for transition in transitions {
        if end.is_some() { return Err(()); }
        match *transition {
            NextLocalTransition::LookupSucceeded if phase == Phase::Ready => {
                lookups = lookups.checked_add(1).ok_or(())?;
                if lookups > 64 { return Err(()); }
                phase = if local.live.is_some() { Phase::NeedVacancy } else { Phase::NeedPublication };
            },
            NextLocalTransition::LookupFailed if phase == Phase::Ready => {
                // Failure leaves the previous generation, if any, untouched.
                if lookups == 64 { return Err(()); }
                end = Some(NextLocalEndKind::LookupFailed);
            },
            NextLocalTransition::Vacate { activation, generation } if phase == Phase::NeedVacancy => {
                local.vacate(activation, generation)?;
                phase = Phase::NeedPublication;
            },
            NextLocalTransition::Publish { activation, generation } if phase == Phase::NeedPublication => {
                local.reserve(activation, generation)?;
                phase = Phase::Ready;
            },
            NextLocalTransition::StopBeforePublication if phase == Phase::NeedPublication => {
                // Lookup has succeeded, so any former live generation has
                // already been vacated and no successor has been published.
                end = Some(NextLocalEndKind::BeforePublication);
            },
            NextLocalTransition::StopAtReady if phase == Phase::Ready => {
                end = Some(NextLocalEndKind::AtReady);
            },
            NextLocalTransition::BeforeReturnRetirement if phase == Phase::Ready => {
                end = Some(NextLocalEndKind::BeforeReturnRetirement);
            },
            _ => return Err(()),
        }
    }
    Ok(NextLocalEnd { kind: end.ok_or(())?, last_generation: local.last,
        live_generation: local.live, successful_lookups: lookups })
}

/// Necessary source-derived control-flow evidence about the reused `next`
/// local only. `entry_states` records abstract block-entry availability, not
/// observations, slot events, colors, or a complete interference proof.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct NextLocalFlow {
    pub(super) entry_states: [u8; 7],
    /// Availability states at a structural root Return, using the same
    /// root/next bit encoding as `entry_states`. This includes both branch
    /// outcomes, whether or not a particular outcome is feasible for the
    /// frozen scalar values; it is not an observed-return assertion.
    pub(super) return_states: u8,
    /// Structural local-availability states at the reused Let's lookup and
    /// immediately after its reinitialization. A set bit records a possible
    /// prefix, not a claim that a particular limit can select that prefix.
    pub(super) before_next_lookup_states: u8,
    pub(super) after_next_reset_states: u8,
    pub(super) saw_reentry_with_old_generation: bool,
    pub(super) saw_return_with_generation: bool,
    pub(super) explored_states: usize,
    pub(super) work_used: usize,
}

/// Examine the approved expression tree, not a template or peer result. The
/// bound includes every visited plan node. Only the two original root locals
/// are relevant to this component; no result value is synthesized here.
fn available_root_reads(plan: &NativePlanV1<'_>, operation: usize,
    state: (bool, bool), work: &mut usize) -> Result<(), ()> {
    let mut stack = [0usize; 64];
    let mut queued = 1usize;
    stack[0] = operation;
    let mut seen = 0u64;
    while queued != 0 {
        *work = work.checked_sub(1).ok_or(())?;
        queued -= 1;
        let index = stack[queued];
        if index >= plan.operations.len() || index >= 64 || seen & (1u64 << index) != 0 { return Err(()); }
        seen |= 1u64 << index;
        let node = &plan.operations[index];
        if node.function != plan.root { return Err(()); }
        if let Some(expression) = &node.expression {
            let place = match &expression.kind {
                ExprKind::Local(local) => Some(Place::Local(*local)),
                ExprKind::CopyFieldRead { owner, .. } => Some(*owner),
                ExprKind::Call { function, .. } if !matches!(function.0, 0 | 1) => return Err(()),
                _ => None,
            };
            match place {
                Some(Place::Local(LocalId(0))) if !state.0 => return Err(()),
                Some(Place::Local(LocalId(1))) if !state.1 => return Err(()),
                Some(Place::Local(LocalId(id))) if id > 1 => return Err(()),
                Some(Place::Parameter(_)) => return Err(()),
                _ => (),
            }
        }
        for child in node.children.iter().rev() {
            *work = work.checked_sub(1).ok_or(())?;
            if queued == stack.len() { return Err(()); }
            stack[queued] = *child;
            queued += 1;
        }
    }
    Ok(())
}

/// Walk the actual seven-block root CFG to a finite fixed point over local
/// availability. Both outcomes of each original Branch are explored, so no
/// nominal iteration count or backend observation supplies the result.
///
/// At `next` re-entry, a failed lookup leaves its old generation live. After
/// lookup succeeds, reinitialization clears that exact old slot *before* the
/// initializer is scheduled. An initializer/publication stop then leaves it
/// absent; only successful completion can publish its successor. The prior
/// local, when present, remains live through the loop backedge and the false
/// condition, until actual root-return retirement. Exploring a structural
/// return without a prior iteration does not establish its scalar feasibility.
/// These are source/operation rules;
/// this check does not itself observe or emit a VACATE or RESERVE.
///
/// This proves neither other sites' lifetimes nor native replay, every cut's
/// exact geometry, shared-budget accounting, or a plan seal. The caller must
/// account for the prerequisite structural validation separately.
pub(super) fn next_local_flow(plan: &NativePlanV1<'_>, maximum_work: usize)
    -> Result<NextLocalFlow, ()> {
    if maximum_work == 0 || maximum_work > 100_000 || plan.root != FunctionId(2)
        || plan.functions.len() != 3 || plan.operations.len() > 64
        || plan.edges.len() > 32 || plan.relationships.len() > 256 { return Err(()); }
    let root = plan.executable.function(plan.root).map_err(|_| ())?;
    if root.blocks().len() != 7 || root.entry().0 >= 7
        || root.blocks().any(|(_, block)| block.statements().len() > 64)
        || plan.executable.function(FunctionId(0)).map_err(|_| ())?.blocks().len() != 1
        || plan.executable.function(FunctionId(1)).map_err(|_| ())?.blocks().len() != 1 { return Err(()); }
    let shape = structure(plan)?;
    super::validate::edges(plan).map_err(|_| ())?;
    let mut pending = [false; 28];
    let mut visited = [false; 28];
    let mut entry_states = [0u8; 7];
    let mut work = maximum_work;
    let mut explored = 0usize;
    let mut saw_reentry = false;
    let mut saw_final_next = false;
    let mut saw_return = false;
    let mut return_states = 0u8;
    let mut before_next_lookup_states = 0u8;
    let mut after_next_reset_states = 0u8;
    pending[root.entry().0 * 4] = true;
    loop {
        // The fixed pending-array scan is charged even when no state remains.
        work = work.checked_sub(pending.len()).ok_or(())?;
        let Some(index) = pending.iter().position(|queued| *queued) else { break; };
        pending[index] = false;
        if visited[index] { continue; }
        visited[index] = true;
        work = work.checked_sub(1).ok_or(())?;
        explored = explored.checked_add(1).ok_or(())?;
        if explored > 28 { return Err(()); }
        let block_index = index / 4;
        let state_index = index % 4;
        let mut root_live = state_index & 2 != 0;
        let mut next_live = state_index & 1 != 0;
        if next_live && !root_live { return Err(()); }
        entry_states[block_index] |= 1u8 << state_index;
        let block_id = crate::mir::BasicBlockId(block_index);
        let block = root.block(block_id);
        for (position, statement) in block.statements().iter().enumerate() {
            work = work.checked_sub(1).ok_or(())?;
            work = work.checked_sub(plan.operations.len()).ok_or(())?;
            let operation = operation(plan, plan.root, block_id, position, PlanRole::Statement)?;
            match statement {
                Statement::Let { local: LocalId(0), .. } if operation == shape.initial_let => {
                    if root_live || next_live { return Err(()); }
                    available_root_reads(plan, operation, (false, false), &mut work)?;
                    root_live = true;
                },
                Statement::Let { local: LocalId(1), .. } if operation == shape.next_let => {
                    if !root_live { return Err(()); }
                    before_next_lookup_states |= 1u8 << (usize::from(root_live) * 2 + usize::from(next_live));
                    // Failure before successful lookup retains the previous
                    // generation. After lookup its vacancy precedes any new
                    // initializer/reservation, including all later stops.
                    saw_reentry |= next_live;
                    // Fixed-point states carry only live/absent, not runtime
                    // IDs. Normalize the old state to symbolic nonzero IDs;
                    // ordered replay must instead use actual activation and
                    // generation identities from the retained carrier.
                    let mut symbolic = if next_live {
                        NextLocalGeneration { activation: 1, last: 1, live: Some(1) }
                    } else { NextLocalGeneration::new(1)? };
                    if let Some(previous) = symbolic.live { symbolic.vacate(1, previous)?; }
                    next_live = symbolic.live.is_some();
                    after_next_reset_states |= 1u8 << (usize::from(root_live) * 2 + usize::from(next_live));
                    available_root_reads(plan, operation, (root_live, next_live), &mut work)?;
                    // Successful initializer publication is the only edge
                    // continuing in the CFG; all failed prefixes terminate.
                    if next_live { return Err(()); }
                    let successor = symbolic.last.checked_add(1).ok_or(())?;
                    symbolic.reserve(1, successor)?;
                    next_live = symbolic.live.is_some();
                },
                Statement::CopyFieldAssign { owner: LocalId(0), .. } => {
                    if !root_live { return Err(()); }
                    available_root_reads(plan, operation, (root_live, next_live), &mut work)?;
                },
                _ => return Err(()),
            }
        }
        work = work.checked_sub(plan.operations.len()).ok_or(())?;
        let terminator = operation(plan, plan.root, block_id, block.statements().len(), PlanRole::Terminator)?;
        available_root_reads(plan, terminator, (root_live, next_live), &mut work)?;
        let mut enqueue = |target: crate::mir::BasicBlockId| -> Result<(), ()> {
            if target.0 >= 7 { return Err(()); }
            let target_index = target.0 * 4 + usize::from(root_live) * 2 + usize::from(next_live);
            if !visited[target_index] { pending[target_index] = true; }
            Ok(())
        };
        match block.terminator() {
            Terminator::Goto { target } => enqueue(*target)?,
            Terminator::Branch { then_target, else_target, .. } => {
                enqueue(*then_target)?; enqueue(*else_target)?;
            },
            Terminator::Return { .. } if terminator == shape.root_return && root_live => {
                saw_return = true;
                saw_final_next |= next_live;
                let state = usize::from(root_live) * 2 + usize::from(next_live);
                return_states |= 1u8 << state;
            },
            _ => return Err(()),
        }
    }
    if !saw_reentry || !saw_return || !saw_final_next { return Err(()); }
    Ok(NextLocalFlow { entry_states, return_states, before_next_lookup_states, after_next_reset_states,
        saw_reentry_with_old_generation: saw_reentry,
        saw_return_with_generation: saw_final_next, explored_states: explored,
        work_used: maximum_work.checked_sub(work).ok_or(())? })
}

/// A deterministic source-site index proposal for per-activation generation
/// counters. Its key omits the dynamic activation intentionally: generated
/// storage for that index must be scoped to the actual activation, and replay
/// must verify both fresh activation identity and every increment. This table
/// is not a complete liveness/coloring proof or authority to emit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct GenerationSite {
    pub(super) operation: u32,
    pub(super) owner: FunctionId,
    pub(super) subject: u32,
    pub(super) role: super::liveness::SiteRole,
    /// Nominal-path proposal only; proof of all stops and controls remains.
    pub(super) generation: super::plan::GenerationRule,
}

pub(super) fn generation_site_proposal(plan: &NativePlanV1<'_>) -> Result<Vec<GenerationSite>, ()> {
    let sites = successful_value_sites(plan)?;
    let occurrences = occurrence_proposal(plan)?;
    if occurrences.by_operation.len() != plan.operations.len() { return Err(()); }
    if sites.len() > 64 { return Err(()); }
    let mut result = Vec::new();
    result.try_reserve_exact(sites.len()).map_err(|_| ())?;
    for site in sites {
        if site.key.within_operation != 0 { return Err(()); }
        let operation = plan.operations.get(usize::try_from(site.key.operation).map_err(|_| ())?).ok_or(())?;
        let count = *occurrences.by_operation.get(usize::try_from(site.key.operation).map_err(|_| ())?).ok_or(())?;
        if count == 0 { return Err(()); }
        // Root-owned repeated sites share one actual activation across the
        // loop; the callee's repeated static sites instead belong to distinct
        // activation identities, whose freshness replay must independently
        // establish. This is not an all-controls or all-path proof.
        let generation = if operation.function == plan.root && count > 1 {
            super::plan::GenerationRule::NextForSemanticIdentity
        } else { super::plan::GenerationRule::FirstForSemanticIdentity };
        let candidate = GenerationSite { operation: site.key.operation, owner: operation.function,
            subject: site.subject, role: site.role, generation };
        if result.iter().any(|previous: &GenerationSite|
            (previous.owner, previous.subject, previous.role) == (candidate.owner, candidate.subject, candidate.role)) {
            return Err(());
        }
        result.push(candidate);
    }
    Ok(result)
}

/// Derive a necessary subset of interference pairs directly from each eager
/// Binary's two ordered original-MIR operands. Both values are live before a
/// successful binary evaluation; failed cuts may stop earlier. This is not a
/// complete interference graph and must never be used to select colors.
pub(super) fn binary_operand_interference(plan: &NativePlanV1<'_>)
    -> Result<(Vec<super::liveness::Site>, Vec<(u16, u16)>), ()> {
    let sites = successful_value_sites(plan)?;
    let mut edges = Vec::new(); edges.try_reserve_exact(16).map_err(|_| ())?;
    for op in &plan.operations {
        let Some(expression) = op.expression.as_ref() else { continue };
        if !matches!(&expression.kind, ExprKind::Binary { op: BinaryOp::Subtract | BinaryOp::LessEqual, .. }) { continue; }
        if op.children.len() != 2 { return Err(()); }
        let mut pair = [0usize; 2];
        for (result, child) in pair.iter_mut().zip(&op.children) {
            let mut found = sites.iter().enumerate().filter(|(_, site)| site.key.operation as usize == *child);
            *result = found.next().ok_or(())?.0;
            if found.next().is_some() { return Err(()); }
        }
        if pair[0] == pair[1] { return Err(()); }
        let edge = (u16::try_from(pair[0].min(pair[1])).map_err(|_| ())?,
            u16::try_from(pair[0].max(pair[1])).map_err(|_| ())?);
        if edges.contains(&edge) || edges.len() == 16 { return Err(()); }
        edges.push(edge);
    }
    edges.sort_unstable();
    if edges.len() != 5 { return Err(()); }
    Ok((sites, edges))
}

/// Source-bound normal-template *skeletons* only. Missing skeletons and all
/// dynamic payloads, terminal suffixes, slot identities, growth conditions and
/// event counts are deliberately represented as unresolved. No template or
/// plan authority is granted by the presence of a skeleton.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct TemplateCandidate {
    pub(super) operation: usize,
    pub(super) class: super::events::OperationClass,
    pub(super) normal: Option<&'static [super::events::SkeletonStep]>,
    pub(super) ceiling: u32,
}
pub(super) fn template_candidates(plan: &NativePlanV1<'_>) -> Result<Vec<TemplateCandidate>, ()> {
    use super::events::{fixed_normal_skeleton, occurrence_ceiling, operation_class, OperationClass};
    structure(plan)?;
    let mut result = Vec::new();
    result.try_reserve_exact(plan.operations.len()).map_err(|_| ())?;
    for index in 0..plan.operations.len() {
        let class = operation_class(plan, index).ok_or(())?;
        if class == OperationClass::ShortAnd { return Err(()); }
        result.push(TemplateCandidate { operation: index, class,
            normal: fixed_normal_skeleton(class), ceiling: occurrence_ceiling(class) });
    }
    Ok(result)
}

/// Derive the first nine successful logical-storage cuts, ending immediately
/// before the first seed-record field expression runs. This partial prefix is
/// deliberately not installed in a NativePlan: the remaining cuts, failure
/// neighbors, liveness, event order and independent validation are unresolved.
/// This is static geometry bookkeeping, never a Machine or session.
pub(super) fn seed_prefix_geometry(plan: &NativePlanV1<'_>) -> Result<super::geometry::GeometryBook, ()> {
    seed_prefix_with_limit(plan, 1_328)
}
fn seed_prefix_with_limit(plan: &NativePlanV1<'_>, limit: u64) -> Result<super::geometry::GeometryBook, ()> {
    use super::geometry::{GeometryBook, ReserveRequest, VectorKey};
    use super::plan::{GeometryVector, Publication};
    let shape = structure(plan)?;
    let frames = VectorKey { vector: GeometryVector::Frames, instance: 0 };
    let tasks = VectorKey { vector: GeometryVector::Tasks, instance: 0 };
    let root_slots = VectorKey { vector: GeometryVector::FrameSlots, instance: 1 };
    let mut book = GeometryBook::new();
    let mut ordinals = [0_u16; 64];
    fn cut(book: &mut GeometryBook, ordinals: &mut [u16; 64], op: usize,
           key: VectorKey, kind: Publication, limit: u64) -> Result<(), ()> {
        let ordinal = ordinals.get_mut(op).ok_or(())?;
        let current = *ordinal;
        *ordinal = ordinal.checked_add(1).ok_or(())?;
        if !book.reserve(op, 1, current, &[ReserveRequest { key, additional: 1 }], kind, limit)? {
            return Err(());
        }
        Ok(())
    }
    fn push(book: &mut GeometryBook, ordinals: &mut [u16; 64], op: usize,
            tasks: VectorKey, limit: u64) -> Result<(), ()> {
        let state = book.state(tasks);
        if state.length == state.capacity { cut(book, ordinals, op, tasks, Publication::Task, limit)?; }
        book.change_length(tasks, state.length.checked_add(1).ok_or(())?)
    }
    fn pop(book: &mut GeometryBook, tasks: VectorKey) -> Result<(), ()> {
        book.change_length(tasks, book.state(tasks).length.checked_sub(1).ok_or(())?)
    }
    cut(&mut book, &mut ordinals, shape.root_entry, frames, Publication::Frame, limit)?;
    book.change_length(frames, 1)?;
    push(&mut book, &mut ordinals, shape.root_entry, tasks, limit)?;
    pop(&mut book, tasks)?; // root Drive
    push(&mut book, &mut ordinals, shape.initial_let, tasks, limit)?; // next Drive
    cut(&mut book, &mut ordinals, shape.initial_let, root_slots, Publication::FrameSlot, limit)?;
    book.change_length(root_slots, 1)?;
    push(&mut book, &mut ordinals, shape.initial_let, tasks, limit)?; // commit
    push(&mut book, &mut ordinals, shape.initial_let, tasks, limit)?; // call evaluation
    pop(&mut book, tasks)?;
    push(&mut book, &mut ordinals, shape.seed_call, tasks, limit)?; // invoke
    pop(&mut book, tasks)?;
    cut(&mut book, &mut ordinals, shape.seed_entry, frames, Publication::Frame, limit)?;
    book.change_length(frames, 2)?;
    push(&mut book, &mut ordinals, shape.seed_entry, tasks, limit)?;
    pop(&mut book, tasks)?; // seed Drive
    let mut seed_returns = plan.operations.iter().enumerate().filter(|(_, op)|
        op.function == FunctionId(0) && op.role == PlanRole::Terminator && op.children.as_slice() == [shape.record_build]);
    let seed_return = seed_returns.next().ok_or(())?.0;
    if seed_returns.next().is_some() { return Err(()); }
    push(&mut book, &mut ordinals, seed_return, tasks, limit)?; // Return
    push(&mut book, &mut ordinals, seed_return, tasks, limit)?; // record evaluation
    pop(&mut book, tasks)?;
    push(&mut book, &mut ordinals, shape.record_build, tasks, limit)?; // Record
    push(&mut book, &mut ordinals, shape.record_build, tasks, limit)?; // second field
    push(&mut book, &mut ordinals, shape.record_build, tasks, limit)?; // first field
    if book.rows().len() != 9 || book.current() != 1_056 || book.maximum_attempted() != 1_056 {
        return Err(());
    }
    Ok(book)
}

/// Static occurrence proposal derived from the approved CFG and fixed source
/// recurrence. This is not an execution trace: it emits no observation,
/// carrier field, result value, or `ValidatedPlan`, and a separate validator
/// must independently establish the entire ordered sequence and limit paths.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Occurrences {
    pub(super) by_operation: Vec<u32>,
    pub(super) root_blocks: Vec<u32>,
    pub(super) entries: u32,
    pub(super) statements: u32,
    pub(super) terminators: u32,
    pub(super) expressions: u32,
}
pub(super) fn occurrence_proposal(plan: &NativePlanV1<'_>) -> Result<Occurrences, ()> {
    let shape = structure(plan)?;
    let root = plan.executable.function(FunctionId(2)).map_err(|_| ())?;
    if root.blocks().len() != 7 { return Err(()); }
    let mut loop_branch = None; let mut inner_branch = None;
    for id in shape.branches {
        let op = plan.operations.get(id).ok_or(())?;
        let Terminator::Branch { condition, then_target, else_target } = root.block(op.block).terminator() else { return Err(()) };
        let ExprKind::Binary { left, .. } = &condition.kind else { return Err(()) };
        let descriptor = (op.block, *then_target, *else_target);
        if matches!(&left.kind, ExprKind::IntegerLiteral(1)) {
            if loop_branch.replace(descriptor).is_some() { return Err(()); }
        } else if matches!(&left.kind, ExprKind::Local(LocalId(1))) {
            if inner_branch.replace(descriptor).is_some() { return Err(()); }
        } else { return Err(()); }
    }
    let (loop_block, loop_yes, loop_no) = loop_branch.ok_or(())?;
    let (inner_block, inner_yes, inner_no) = inner_branch.ok_or(())?;
    // Closed fixed-input recurrence from the already checked original MIR:
    // seed x=10,left=64; step subtracts -3; above 16 the else subtracts 1.
    // i128 avoids signed-i64 overflow; no candidate result is constructed.
    let mut x = 10_i128; let mut left = 64_i128;
    let mut yes = 0_u32; let mut no = 0_u32;
    for _ in 0..64 {
        if !(1..=64).contains(&left) || !(0..=1000).contains(&x) { return Err(()); }
        let next = x.checked_sub(-3).ok_or(())?;
        if !(0..=1000).contains(&next) { return Err(()); }
        if next <= 16 { yes = yes.checked_add(1).ok_or(())?; x = next; }
        else { no = no.checked_add(1).ok_or(())?; x = next.checked_sub(1).ok_or(())?; }
        left = left.checked_sub(1).ok_or(())?;
    }
    if left != 0 || (yes, no) != (2, 62) { return Err(()); }
    let mut visits = [0_u32; 7];
    // Branch flows are analytical inputs. Propagate only through consecutive
    // unconditional CFG edges and stop at a branch or return. A chain longer
    // than the actual block count is a cycle or ambiguous unsupported graph.
    for (start, amount) in [(root.entry(), 1), (loop_yes, 64), (loop_no, 1),
                             (inner_yes, yes), (inner_no, no)] {
        let mut current = start; let mut finished = false;
        for _ in 0..7 {
            let slot = visits.get_mut(current.0).ok_or(())?;
            *slot = slot.checked_add(amount).ok_or(())?;
            match root.block(current).terminator() {
                Terminator::Goto { target } => current = *target,
                Terminator::Branch { .. } | Terminator::Return { .. } => { finished = true; break; },
                _ => return Err(()),
            }
        }
        if !finished { return Err(()); }
    }
    if visits.get(loop_block.0) != Some(&65) || visits.get(inner_block.0) != Some(&64) { return Err(()); }
    let mut by_operation = Vec::new(); by_operation.try_reserve_exact(plan.operations.len()).map_err(|_| ())?;
    let mut entries = 0_u32; let mut statements = 0_u32;
    let mut terminators = 0_u32; let mut expressions = 0_u32;
    for op in &plan.operations {
        let multiplicity = match (op.function.0, op.role) {
            (2, PlanRole::Entry) => 1,
            (2, _) => *visits.get(op.block.0).ok_or(())?,
            (0, _) => 1,
            (1, _) => 64,
            _ => return Err(()),
        };
        let total = match op.role {
            PlanRole::Entry => &mut entries, PlanRole::Statement => &mut statements,
            PlanRole::Terminator => &mut terminators, PlanRole::Expression => &mut expressions,
        };
        *total = total.checked_add(multiplicity).ok_or(())?;
        by_operation.push(multiplicity);
    }
    if (entries, statements, terminators, expressions) != (66, 193, 324, 1_092) { return Err(()); }
    use super::events::{operation_class, OperationClass as K};
    let mut classes = [0_u32; 16];
    for (index, &count) in by_operation.iter().enumerate() {
        let position = match operation_class(plan, index).ok_or(())? {
            K::EntryZero => 0, K::EntryOne => 1, K::LetRecordMove => 2, K::LetScalar => 3,
            K::FieldAssign => 4, K::Goto => 5, K::Branch => 6, K::RootReturn => 7,
            K::CalleeReturn => 8, K::LiteralOrFieldRead => 9, K::ScalarRead => 10,
            K::RecordMoveRead => 11, K::CallZero => 12, K::CallOne => 13,
            K::EagerBinary => 14, K::RecordConstruct => 15, K::ShortAnd => return Err(()),
        };
        classes[position] = classes[position].checked_add(count).ok_or(())?;
    }
    if classes != [2, 64, 1, 64, 128, 129, 129, 1, 65, 514, 192, 1, 1, 64, 319, 1] {
        return Err(());
    }
    let mut root_blocks = Vec::new();
    root_blocks.try_reserve_exact(visits.len()).map_err(|_| ())?;
    root_blocks.extend_from_slice(&visits);
    Ok(Occurrences { by_operation, root_blocks, entries, statements, terminators, expressions })
}

/// One source-derived nominal loop iteration. Values and generation numbers
/// are ledger proposals, not observations from an engine or authority to
/// publish a carrier slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ComputeIteration {
    pub(super) before_x: i64,
    pub(super) before_left: i64,
    pub(super) next: i64,
    pub(super) inner_true: bool,
    pub(super) after_x: i64,
    pub(super) after_left: i64,
    pub(super) prior_next_generation: Option<u32>,
    pub(super) proposed_next_generation: u32,
}

/// Derive the successful fixed-input control recurrence from the checked
/// original MIR and its exact CFG. This is an independent, bounded proposal:
/// it neither records actual source witnesses nor proves logical cuts, stop
/// prefixes, any carrier color, actual generation transitions, or a seal.
pub(super) fn nominal_control_path(plan: &NativePlanV1<'_>) -> Result<Vec<ComputeIteration>, ()> {
    use crate::hir::{ExprType, RangeTypeId};
    let shape = structure(plan)?;
    super::validate::edges(plan).map_err(|_| ())?;
    super::validate::relationships(plan).map_err(|_| ())?;
    let root = plan.executable.function(plan.root).map_err(|_| ())?;
    let entry = plan.operations.get(shape.initial_let).ok_or(())?;
    if entry.block != root.entry() { return Err(()); }
    let entry_block = root.block(entry.block);
    if entry.statement != 0 || entry_block.statements().len() != 1 { return Err(()); }
    let Terminator::Goto { target: header_id } = entry_block.terminator() else { return Err(()); };
    let header = root.block(*header_id);
    if !header.statements().is_empty() { return Err(()); }
    let Terminator::Branch { condition: loop_condition, then_target: body_id,
        else_target: return_id } = header.terminator() else { return Err(()); };
    let ExprKind::Binary { op: BinaryOp::LessEqual, left: loop_left, right: loop_right }
        = &loop_condition.kind else { return Err(()); };
    let ExprKind::IntegerLiteral(loop_minimum) = &loop_left.kind else { return Err(()); };
    if !matches!(&loop_right.kind, ExprKind::CopyFieldRead { owner: Place::Local(LocalId(0)),
        record: RecordId(0), field: FieldId(1) }) { return Err(()); }
    let returning = root.block(*return_id);
    if !returning.statements().is_empty()
        || !matches!(returning.terminator(), Terminator::Return { value }
            if matches!(&value.kind, ExprKind::Local(LocalId(0))))
        || plan.operations.get(shape.root_return).ok_or(())?.block != *return_id { return Err(()); }

    let body = root.block(*body_id);
    if body.statements().len() != 1 || plan.operations.get(shape.next_let).ok_or(())?.block != *body_id {
        return Err(());
    }
    let Terminator::Branch { condition: inner_condition, then_target: then_id,
        else_target: else_id } = body.terminator() else { return Err(()); };
    let ExprKind::Binary { op: BinaryOp::LessEqual, left: inner_left, right: inner_right }
        = &inner_condition.kind else { return Err(()); };
    if !matches!(&inner_left.kind, ExprKind::Local(LocalId(1))) { return Err(()); }
    let ExprKind::IntegerLiteral(inner_maximum) = &inner_right.kind else { return Err(()); };
    let then_block = root.block(*then_id);
    let else_block = root.block(*else_id);
    let [Statement::CopyFieldAssign { owner: LocalId(0), record: RecordId(0),
        field: FieldId(0), value: then_value, .. }] = then_block.statements() else { return Err(()); };
    if !matches!(&then_value.kind, ExprKind::Local(LocalId(1))) { return Err(()); }
    let [Statement::CopyFieldAssign { owner: LocalId(0), record: RecordId(0),
        field: FieldId(0), value: else_value, .. }] = else_block.statements() else { return Err(()); };
    let ExprKind::Binary { op: BinaryOp::Subtract, left: else_left, right: else_right }
        = &else_value.kind else { return Err(()); };
    if !matches!(&else_left.kind, ExprKind::Local(LocalId(1))) { return Err(()); }
    let ExprKind::IntegerLiteral(else_decrement) = &else_right.kind else { return Err(()); };
    let (Terminator::Goto { target: join_id }, Terminator::Goto { target: other_join })
        = (then_block.terminator(), else_block.terminator()) else { return Err(()); };
    if join_id != other_join { return Err(()); }
    let join = root.block(*join_id);
    let [Statement::CopyFieldAssign { owner: LocalId(0), record: RecordId(0),
        field: FieldId(1), value: decrement, .. }] = join.statements() else { return Err(()); };
    let ExprKind::Binary { op: BinaryOp::Subtract, left: dec_left, right: dec_right }
        = &decrement.kind else { return Err(()); };
    if !matches!(&dec_left.kind, ExprKind::CopyFieldRead { owner: Place::Local(LocalId(0)),
        record: RecordId(0), field: FieldId(1) }) { return Err(()); }
    let ExprKind::IntegerLiteral(left_decrement) = &dec_right.kind else { return Err(()); };
    if !matches!(join.terminator(), Terminator::Goto { target } if target == header_id) { return Err(()); }

    let record = plan.operations.get(shape.record_build).and_then(|op| op.expression.as_ref()).ok_or(())?;
    let ExprKind::RecordConstruct { fields, .. } = &record.kind else { return Err(()); };
    let [left_field, x_field] = fields.as_slice() else { return Err(()); };
    let (ExprKind::FormedRangeLiteral(initial_left), ExprKind::FormedRangeLiteral(initial_x))
        = (&left_field.value.kind, &x_field.value.kind) else { return Err(()); };
    if left_field.value.ty != ExprType::Range(RangeTypeId(1)) || x_field.value.ty != ExprType::Range(RangeTypeId(0)) {
        return Err(());
    }
    let step = plan.operations.get(shape.step_subtract).and_then(|op| op.expression.as_ref()).ok_or(())?;
    let ExprKind::Binary { op: BinaryOp::Subtract, left: step_left, right: step_right } = &step.kind else { return Err(()); };
    if !matches!(&step_left.kind, ExprKind::Parameter(_)) || step.ty != ExprType::Range(RangeTypeId(0)) {
        return Err(());
    }
    let ExprKind::IntegerLiteral(step_subtrahend) = &step_right.kind else { return Err(()); };
    if else_value.ty != ExprType::Range(RangeTypeId(0)) || decrement.ty != ExprType::Range(RangeTypeId(1)) {
        return Err(());
    }
    let ranges = plan.executable.program.ranges();
    let word = ranges.get(0).filter(|r| r.id == RangeTypeId(0)).ok_or(())?;
    let steps = ranges.get(1).filter(|r| r.id == RangeTypeId(1)).ok_or(())?;
    let checked_range = |n: i128, min: i64, max: i64| -> Result<i64, ()> {
        if n < i128::from(min) || n > i128::from(max) { return Err(()); }
        i64::try_from(n).map_err(|_| ())
    };
    let mut x = checked_range(i128::from(*initial_x), word.min, word.max)?;
    let mut left = checked_range(i128::from(*initial_left), steps.min, steps.max)?;
    let mut rows = Vec::new(); rows.try_reserve_exact(64).map_err(|_| ())?;
    while i128::from(*loop_minimum) <= i128::from(left) {
        if rows.len() >= 64 { return Err(()); }
        let next = checked_range(i128::from(x).checked_sub(i128::from(*step_subtrahend)).ok_or(())?, word.min, word.max)?;
        let inner_true = i128::from(next) <= i128::from(*inner_maximum);
        let new_x = if inner_true { next } else {
            checked_range(i128::from(next).checked_sub(i128::from(*else_decrement)).ok_or(())?, word.min, word.max)?
        };
        let new_left = checked_range(i128::from(left).checked_sub(i128::from(*left_decrement)).ok_or(())?, steps.min, steps.max)?;
        let generation = u32::try_from(rows.len()).map_err(|_| ())?.checked_add(1).ok_or(())?;
        rows.push(ComputeIteration { before_x: x, before_left: left, next, inner_true,
            after_x: new_x, after_left: new_left,
            prior_next_generation: generation.checked_sub(1).filter(|&g| g != 0),
            proposed_next_generation: generation });
        x = new_x; left = new_left;
    }
    Ok(rows)
}

/// Detached per-occurrence counter used by the proposed compute geometry.
/// The book retains each actual row; these counters do not validate events.
struct ComputeGeometryWalk {
    book: super::geometry::GeometryBook,
    occurrence: [u32; 64],
    ordinal: [u16; 64],
}
impl ComputeGeometryWalk {
    fn new(book: super::geometry::GeometryBook) -> Result<Self, ()> {
        let mut occurrence = [0u32; 64];
        let mut ordinal = [0u16; 64];
        for row in book.rows() {
            let current = occurrence.get_mut(row.operation).ok_or(())?;
            let next = ordinal.get_mut(row.operation).ok_or(())?;
            if row.occurrence != *current {
                if current.checked_add(1) != Some(row.occurrence) { return Err(()); }
                *current = row.occurrence;
                *next = 0;
            }
            if row.cut_ordinal != *next || !row.succeeded { return Err(()); }
            *next = next.checked_add(1).ok_or(())?;
        }
        Ok(Self { book, occurrence, ordinal })
    }
    fn begin(&mut self, op: usize) -> Result<(), ()> {
        let count = self.occurrence.get_mut(op).ok_or(())?;
        *count = count.checked_add(1).ok_or(())?;
        *self.ordinal.get_mut(op).ok_or(())? = 0;
        Ok(())
    }
    fn cut(&mut self, op: usize, requests: &[super::geometry::ReserveRequest],
        publication: super::plan::Publication) -> Result<(), ()> {
        let occurrence = *self.occurrence.get(op).ok_or(())?;
        if occurrence == 0 { return Err(()); }
        let ordinal = self.ordinal.get_mut(op).ok_or(())?;
        let current = *ordinal;
        *ordinal = ordinal.checked_add(1).ok_or(())?;
        if !self.book.reserve(op, occurrence, current, requests, publication, 1_328)? { return Err(()); }
        Ok(())
    }
    fn pop(&mut self, key: super::geometry::VectorKey) -> Result<(), ()> {
        self.book.change_length(key, self.book.state(key).length.checked_sub(1).ok_or(())?)
    }
    fn push(&mut self, key: super::geometry::VectorKey) -> Result<(), ()> {
        let state = self.book.state(key);
        if state.length >= state.capacity { return Err(()); }
        self.book.change_length(key, state.length.checked_add(1).ok_or(())?)
    }
    fn publish(&mut self, op: usize, values: super::geometry::VectorKey) -> Result<(), ()> {
        use super::geometry::ReserveRequest;
        use super::plan::Publication;
        self.begin(op)?;
        let before = self.book.state(values).length;
        self.cut(op, &[ReserveRequest { key: values, additional: 1 }], Publication::Value)?;
        self.book.change_length(values, before.checked_add(1).ok_or(())?)
    }
}

/// Propose every successful loop cut after the first checked loop condition,
/// ending with the last (false) loop condition and a queued root Return.
/// This does not validate itself independently, enumerate other semantic
/// limits, model carrier events or generations, or authorize plan sealing.
pub(super) fn nominal_loop_geometry(plan: &NativePlanV1<'_>) -> Result<super::geometry::GeometryBook, ()> {
    use super::geometry::{ReserveRequest, VectorKey};
    use super::plan::{GeometryVector, Publication};
    let shape = structure(plan)?;
    let path = nominal_control_path(plan)?;
    let root = plan.executable.function(plan.root).map_err(|_| ())?;
    let entry = plan.operations.get(shape.initial_let).ok_or(())?;
    let Terminator::Goto { target: header_id } = root.block(entry.block).terminator() else { return Err(()); };
    let header = root.block(*header_id);
    let Terminator::Branch { then_target: body_id, .. } = header.terminator() else { return Err(()); };
    let body = root.block(*body_id);
    let Terminator::Branch { then_target: then_id, else_target: else_id, .. } = body.terminator()
        else { return Err(()); };
    let Terminator::Goto { target: join_id } = root.block(*then_id).terminator() else { return Err(()); };
    let then_assign = operation(plan, plan.root, *then_id, 0, PlanRole::Statement)?;
    let else_assign = operation(plan, plan.root, *else_id, 0, PlanRole::Statement)?;
    let decrement = operation(plan, plan.root, *join_id, 0, PlanRole::Statement)?;
    let inner_branch = operation(plan, plan.root, *body_id, body.statements().len(), PlanRole::Terminator)?;
    let loop_branch = operation(plan, plan.root, *header_id, header.statements().len(), PlanRole::Terminator)?;
    let unary_child = |id: usize| -> Result<usize, ()> {
        let [child] = plan.operations.get(id).ok_or(())?.children.as_slice() else { return Err(()); };
        Ok(*child)
    };
    let binary_children = |id: usize| -> Result<(usize, usize), ()> {
        let [left, right] = plan.operations.get(id).ok_or(())?.children.as_slice() else { return Err(()); };
        Ok((*left, *right))
    };
    let argument = unary_child(shape.step_call)?;
    let step_binary = shape.step_subtract;
    let (step_left, step_right) = binary_children(step_binary)?;
    let mut returns = plan.operations.iter().enumerate().filter(|(_, op)| op.function == FunctionId(1)
        && op.role == PlanRole::Terminator && op.children.as_slice() == [step_binary]);
    let step_return = returns.next().ok_or(())?.0;
    if returns.next().is_some() { return Err(()); }
    let inner_binary = unary_child(inner_branch)?;
    let (inner_left, inner_right) = binary_children(inner_binary)?;
    let loop_binary = unary_child(loop_branch)?;
    let (loop_left, loop_right) = binary_children(loop_binary)?;
    let then_rhs = unary_child(then_assign)?;
    let else_binary = unary_child(else_assign)?;
    let (else_left, else_right) = binary_children(else_binary)?;
    let decrement_binary = unary_child(decrement)?;
    let (decrement_left, decrement_right) = binary_children(decrement_binary)?;
    let tasks = VectorKey { vector: GeometryVector::Tasks, instance: 0 };
    let values = VectorKey { vector: GeometryVector::Values, instance: 0 };
    let frames = VectorKey { vector: GeometryVector::Frames, instance: 0 };
    let root_slots = VectorKey { vector: GeometryVector::FrameSlots, instance: 1 };
    let mut walk = ComputeGeometryWalk::new(first_loop_condition_geometry(plan)?)?;
    if walk.book.rows().len() != 18 || walk.book.state(tasks).length != 1 || walk.book.state(values).length != 0 {
        return Err(());
    }
    // Each static expression has one storage publication per occurrence.
    // Queue growth after the existing seed prefix is rejected, as EV2 fixes.
    fn binary(w: &mut ComputeGeometryWalk, tasks: VectorKey, values: VectorKey,
        op: usize, left: usize, right: usize) -> Result<(), ()> {
        w.pop(tasks)?; w.push(tasks)?; w.push(tasks)?; w.push(tasks)?;
        w.pop(tasks)?; w.publish(left, values)?;
        w.pop(tasks)?; w.publish(right, values)?;
        w.pop(tasks)?; w.pop(values)?; w.pop(values)?; w.publish(op, values)
    }
    fn condition(w: &mut ComputeGeometryWalk, tasks: VectorKey, values: VectorKey,
        binary_op: usize, left: usize, right: usize) -> Result<(), ()> {
        w.pop(tasks)?; w.push(tasks)?; w.push(tasks)?;
        binary(w, tasks, values, binary_op, left, right)?;
        w.pop(tasks)?; w.pop(values)?; w.push(tasks)
    }
    for (index, iteration) in path.iter().enumerate() {
        let step_slots = VectorKey { vector: GeometryVector::FrameSlots,
            instance: u32::try_from(index).map_err(|_| ())?.checked_add(3).ok_or(())? };
        // Let lookup, argument, nested entry and exact return publication.
        walk.pop(tasks)?; walk.push(tasks)?;
        walk.begin(shape.next_let)?;
        if index == 0 {
            walk.cut(shape.next_let, &[ReserveRequest { key: root_slots, additional: 1 }], Publication::FrameSlot)?;
            walk.book.change_length(root_slots, 2)?;
        } else { walk.cut(shape.next_let, &[], Publication::FrameSlot)?; }
        walk.push(tasks)?; walk.push(tasks)?;
        walk.pop(tasks)?; walk.push(tasks)?; walk.push(tasks)?;
        walk.pop(tasks)?; walk.publish(argument, values)?;
        walk.pop(tasks)?;
        walk.begin(shape.step_entry)?;
        walk.cut(shape.step_entry, &[ReserveRequest { key: frames, additional: 1 },
            ReserveRequest { key: step_slots, additional: 1 }], Publication::Frame)?;
        walk.book.change_length(frames, 2)?; walk.book.change_length(step_slots, 1)?; walk.pop(values)?;
        walk.push(tasks)?; walk.pop(tasks)?;
        walk.push(tasks)?; walk.push(tasks)?;
        binary(&mut walk, tasks, values, step_binary, step_left, step_right)?;
        walk.pop(tasks)?; walk.pop(values)?; walk.publish(step_return, values)?;
        walk.book.drop_vector(step_slots)?; walk.book.change_length(frames, 1)?;
        walk.pop(tasks)?; walk.pop(values)?; walk.cut(shape.next_let, &[], Publication::FrameSlot)?;

        condition(&mut walk, tasks, values, inner_binary, inner_left, inner_right)?;
        let assignment = if iteration.inner_true { then_assign } else { else_assign };
        walk.pop(tasks)?; walk.push(tasks)?; walk.push(tasks)?; walk.push(tasks)?;
        if iteration.inner_true { walk.pop(tasks)?; walk.publish(then_rhs, values)?; }
        else { binary(&mut walk, tasks, values, else_binary, else_left, else_right)?; }
        walk.pop(tasks)?; walk.pop(values)?;
        walk.begin(assignment)?; walk.cut(assignment, &[], Publication::LookupOnly)?;
        // Arm Goto, joined field assignment, then loop-back Goto.
        walk.pop(tasks)?; walk.push(tasks)?;
        walk.pop(tasks)?; walk.push(tasks)?; walk.push(tasks)?; walk.push(tasks)?;
        binary(&mut walk, tasks, values, decrement_binary, decrement_left, decrement_right)?;
        walk.pop(tasks)?; walk.pop(values)?;
        walk.begin(decrement)?; walk.cut(decrement, &[], Publication::LookupOnly)?;
        walk.pop(tasks)?; walk.push(tasks)?;
        condition(&mut walk, tasks, values, loop_binary, loop_left, loop_right)?;
    }
    if walk.book.rows().len() != 1_422 || walk.book.current() != 1_264 || walk.book.maximum_attempted() != 1_328
        || walk.book.state(tasks).length != 1 || walk.book.state(values).length != 0
        || walk.book.state(frames).length != 1 { return Err(()); }
    Ok(walk.book)
}

/// Extend the nominal loop proposal through the root record-Move lookup,
/// operand publication, and Return publication, then retire the root frame's
/// logical slot vector. This is still a source-level geometry proposal: it
/// neither proves slot VACATE/MOVE events nor validates any stop suffix.
pub(super) fn nominal_complete_geometry(plan: &NativePlanV1<'_>)
    -> Result<super::geometry::GeometryBook, ()> {
    use crate::hir::ExprType;
    use super::geometry::{ReserveRequest, VectorKey};
    use super::plan::Publication;
    use super::plan::GeometryVector;
    let shape = structure(plan)?;
    let ret = plan.operations.get(shape.root_return).ok_or(())?;
    let [operand] = ret.children.as_slice() else { return Err(()); };
    let expression = plan.operations.get(*operand).and_then(|op| op.expression.as_ref()).ok_or(())?;
    if !matches!(&expression.kind, ExprKind::Local(LocalId(0)))
        || expression.ty != ExprType::Record(RecordId(0)) { return Err(()); }
    let tasks = VectorKey { vector: GeometryVector::Tasks, instance: 0 };
    let values = VectorKey { vector: GeometryVector::Values, instance: 0 };
    let frames = VectorKey { vector: GeometryVector::Frames, instance: 0 };
    let root_slots = VectorKey { vector: GeometryVector::FrameSlots, instance: 1 };
    let fields = VectorKey { vector: GeometryVector::PublicFields, instance: 1 };
    let mut walk = ComputeGeometryWalk::new(nominal_loop_geometry(plan)?)?;
    if walk.book.rows().len() != 1_422 || walk.book.state(tasks).length != 1
        || walk.book.state(values).length != 0 || walk.book.state(frames).length != 1
        || walk.book.state(root_slots).length != 2 || walk.book.state(fields).length != 2 {
        return Err(());
    }
    // The queued Drive schedules Return and its operand. The Move's existing
    // slot lookup happens while the record is still counted in the root slot.
    walk.pop(tasks)?;
    walk.push(tasks)?; walk.push(tasks)?;
    walk.pop(tasks)?;
    walk.begin(*operand)?;
    walk.cut(*operand, &[], Publication::LookupOnly)?;
    // Moving the public record out of the slot temporarily removes its
    // payload from Machine::storage; value publication charges it again.
    walk.book.drop_vector(fields)?;
    walk.cut(*operand, &[ReserveRequest { key: fields, additional: 2 },
        ReserveRequest { key: values, additional: 1 }], Publication::Value)?;
    walk.book.change_length(fields, 2)?; walk.book.change_length(values, 1)?;
    // Return pops the operand before publishing it back to the value vector.
    walk.pop(tasks)?; walk.pop(values)?; walk.book.drop_vector(fields)?;
    walk.begin(shape.root_return)?;
    walk.cut(shape.root_return, &[ReserveRequest { key: fields, additional: 2 },
        ReserveRequest { key: values, additional: 1 }], Publication::Value)?;
    walk.book.change_length(fields, 2)?; walk.book.change_length(values, 1)?;
    walk.book.drop_vector(root_slots)?; walk.book.change_length(frames, 0)?;
    if walk.book.rows().len() != 1_425 || walk.book.current() != 1_136 || walk.book.maximum_attempted() != 1_328
        || walk.book.state(tasks).length != 0 || walk.book.state(values).length != 1
        || walk.book.state(frames).length != 0 { return Err(()); }
    Ok(walk.book)
}

/// A storage-only prefix proposal with all non-storage controls held nominal.
/// It does not encode the LIMIT_STOP or activation-leave events, and does
/// not validate actual native/interpreter state or derive a liveness color.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ComputeStoragePrefix {
    Failed { preceding_cuts: usize, cut: super::plan::GeometryCut, maximum_attempted: u64 },
    Completed { cuts: usize, maximum_attempted: u64 },
}

/// Select the first failed cut by walking the complete successful nominal
/// geometry in order. Before that cut the vectors necessarily equal the
/// successful proposal; at failure the prospective reservation is rejected
/// and no component or pending publication is committed. Its correctness is
/// conditional on independent verification of the nominal ledger and on all
/// other limits being held at their specified nominal settings.
pub(super) fn storage_limit_prefix(plan: &NativePlanV1<'_>, limit: u64)
    -> Result<ComputeStoragePrefix, ()> {
    if limit == 0 { return Err(()); }
    let book = nominal_complete_geometry(plan)?;
    let mut maximum = 0u64;
    for (index, row) in book.rows().iter().enumerate() {
        maximum = maximum.max(row.prospective_bytes);
        if row.prospective_bytes > limit {
            let mut rejected = row.clone();
            rejected.limit = limit;
            rejected.succeeded = false;
            rejected.retained = false;
            return Ok(ComputeStoragePrefix::Failed { preceding_cuts: index,
                cut: rejected, maximum_attempted: maximum });
        }
    }
    Ok(ComputeStoragePrefix::Completed { cuts: book.rows().len(), maximum_attempted: maximum })
}

/// Extend the independently proposed seed prefix through record publication,
/// callee return, and the initial local commit. The resulting State remains
/// owned by the root. This only covers the first fifteen nominal storage cuts;
/// no loop or configured-limit occurrence is asserted or authorized.
pub(super) fn seed_initialization_geometry(plan: &NativePlanV1<'_>) -> Result<super::geometry::GeometryBook, ()> {
    seed_initialization_with_limit(plan, 1_328)
}
fn seed_initialization_with_limit(plan: &NativePlanV1<'_>, limit: u64) -> Result<super::geometry::GeometryBook, ()> {
    use super::geometry::{ReserveRequest, VectorKey};
    use super::plan::{GeometryVector, Publication};
    let shape = structure(plan)?;
    let mut book = seed_prefix_with_limit(plan, limit)?;
    let tasks = VectorKey { vector: GeometryVector::Tasks, instance: 0 };
    let frames = VectorKey { vector: GeometryVector::Frames, instance: 0 };
    let values = VectorKey { vector: GeometryVector::Values, instance: 0 };
    let record_fields = VectorKey { vector: GeometryVector::PublicFields, instance: 1 };
    let mut ordinals = [0_u16; 64];
    for row in book.rows() {
        let slot = ordinals.get_mut(row.operation).ok_or(())?;
        if *slot != row.cut_ordinal { return Err(()); }
        *slot = slot.checked_add(1).ok_or(())?;
    }
    macro_rules! reserve {
        ($op:expr, $requests:expr, $publication:expr) => {{
            let op = $op;
            let ordinal = ordinals.get_mut(op).ok_or(())?;
            let current = *ordinal; *ordinal = ordinal.checked_add(1).ok_or(())?;
            if !book.reserve(op, 1, current, $requests, $publication, limit)? { return Err(()); }
        }};
    }
    macro_rules! pop {
        ($key:expr) => {{ let key = $key;
            book.change_length(key, book.state(key).length.checked_sub(1).ok_or(())?)?;
        }};
    }
    let fields = &plan.operations.get(shape.record_build).ok_or(())?.children;
    let [first, second] = fields.as_slice() else { return Err(()) };
    let seed_return = plan.operations.iter().position(|op| op.function == FunctionId(0)
        && op.role == PlanRole::Terminator && op.children.as_slice() == [shape.record_build]).ok_or(())?;
    for &field in [first, second] {
        pop!(tasks);
        let before = book.state(values).length;
        reserve!(field, &[ReserveRequest { key: values, additional: 1 }], Publication::Value);
        book.change_length(values, before.checked_add(1).ok_or(())?)?;
    }
    pop!(tasks); // Record action
    let ordinal = ordinals.get_mut(shape.record_build).ok_or(())?;
    let current = *ordinal; *ordinal = ordinal.checked_add(1).ok_or(())?;
    if !book.reserve_staged(shape.record_build, 1, current,
        &[ReserveRequest { key: record_fields, additional: 2 }], Publication::PublicField, limit)? { return Err(()); }
    pop!(values); pop!(values);
    reserve!(shape.record_build, &[ReserveRequest { key: record_fields, additional: 2 },
        ReserveRequest { key: values, additional: 1 }], Publication::Value);
    book.change_length(record_fields, 2)?; book.change_length(values, 1)?;
    pop!(tasks); pop!(values); book.drop_vector(record_fields)?;
    reserve!(seed_return, &[ReserveRequest { key: record_fields, additional: 2 },
        ReserveRequest { key: values, additional: 1 }], Publication::Value);
    book.change_length(record_fields, 2)?; book.change_length(values, 1)?;
    book.change_length(frames, 1)?;
    pop!(tasks); pop!(values); book.drop_vector(record_fields)?;
    reserve!(shape.initial_let, &[ReserveRequest { key: record_fields, additional: 2 }], Publication::FrameSlot);
    book.change_length(record_fields, 2)?;
    if book.rows().len() != 15 || book.current() != 1_200 || book.maximum_attempted() != 1_200 {
        return Err(());
    }
    Ok(book)
}

/// Continue the proposed nominal initialization only as far as the first
/// successful loop condition. No step frame is entered here. This models the
/// original CFG's entry Goto and eager comparison queue, not an event trace.
pub(super) fn first_loop_condition_geometry(plan: &NativePlanV1<'_>) -> Result<super::geometry::GeometryBook, ()> {
    first_loop_condition_with_limit(plan, 1_328)
}
fn first_loop_condition_with_limit(plan: &NativePlanV1<'_>, limit: u64) -> Result<super::geometry::GeometryBook, ()> {
    use super::geometry::{ReserveRequest, VectorKey};
    use super::plan::{GeometryVector, Publication};
    let shape = structure(plan)?;
    let mut book = seed_initialization_with_limit(plan, limit)?;
    let tasks = VectorKey { vector: GeometryVector::Tasks, instance: 0 };
    let values = VectorKey { vector: GeometryVector::Values, instance: 0 };
    let root = plan.executable.function(FunctionId(2)).map_err(|_| ())?;
    let start_block = plan.operations.get(shape.initial_let).ok_or(())?.block;
    let Terminator::Goto { target } = root.block(start_block).terminator() else { return Err(()) };
    let mut branch = None;
    for index in shape.branches {
        let op = plan.operations.get(index).ok_or(())?;
        let Terminator::Branch { condition, .. } = root.block(op.block).terminator() else { return Err(()) };
        if matches!(&condition.kind, ExprKind::Binary { op: BinaryOp::LessEqual, left, .. }
            if matches!(&left.kind, ExprKind::IntegerLiteral(1))) {
            if branch.replace(index).is_some() { return Err(()); }
        }
    }
    let branch = branch.ok_or(())?;
    if plan.operations[branch].block != *target { return Err(()); }
    let [binary] = plan.operations[branch].children.as_slice() else { return Err(()) };
    let [left, right] = plan.operations[*binary].children.as_slice() else { return Err(()) };
    let mut ordinals = [0_u16; 64];
    for row in book.rows() {
        let slot = ordinals.get_mut(row.operation).ok_or(())?;
        if *slot != row.cut_ordinal { return Err(()); }
        *slot = slot.checked_add(1).ok_or(())?;
    }
    fn pop(book: &mut super::geometry::GeometryBook, key: VectorKey) -> Result<(), ()> {
        book.change_length(key, book.state(key).length.checked_sub(1).ok_or(())?)
    }
    fn push(book: &mut super::geometry::GeometryBook, key: VectorKey) -> Result<(), ()> {
        let old = book.state(key);
        // The fixed seed prefix already retained the capacity for this queue.
        if old.length >= old.capacity { return Err(()); }
        book.change_length(key, old.length.checked_add(1).ok_or(())?)
    }
    fn publish(book: &mut super::geometry::GeometryBook, ordinals: &mut [u16; 64],
        operation: usize, values: VectorKey, limit: u64) -> Result<(), ()> {
        let before = book.state(values).length;
        let ordinal = ordinals.get_mut(operation).ok_or(())?;
        let n = *ordinal; *ordinal = ordinal.checked_add(1).ok_or(())?;
        if !book.reserve(operation, 1, n, &[ReserveRequest { key: values, additional: 1 }],
            Publication::Value, limit)? { return Err(()); }
        book.change_length(values, before.checked_add(1).ok_or(())?)
    }
    pop(&mut book, tasks)?; push(&mut book, tasks)?; // root entry Goto
    pop(&mut book, tasks)?; push(&mut book, tasks)?; push(&mut book, tasks)?; // Select, condition
    pop(&mut book, tasks)?; push(&mut book, tasks)?; push(&mut book, tasks)?; push(&mut book, tasks)?;
    pop(&mut book, tasks)?; publish(&mut book, &mut ordinals, *left, values, limit)?;
    pop(&mut book, tasks)?; publish(&mut book, &mut ordinals, *right, values, limit)?;
    pop(&mut book, tasks)?; pop(&mut book, values)?; pop(&mut book, values)?;
    publish(&mut book, &mut ordinals, *binary, values, limit)?;
    pop(&mut book, tasks)?; pop(&mut book, values)?; push(&mut book, tasks)?; // true successor Drive
    if book.rows().len() != 18 || book.current() != 1_200 || book.maximum_attempted() != 1_200 {
        return Err(());
    }
    Ok(book)
}

/// Model only the fixed 1327/1328 first-step-entry storage neighbors. The
/// failed 1327 branch leaves the root local `(10,64)` owned before entry;
/// the 1328 branch records successful frame/parameter reservation but does
/// not execute or predict any step result. Neither branch seals a plan.
pub(super) fn first_step_entry_neighbors(plan: &NativePlanV1<'_>, limit: u64)
    -> Result<(super::geometry::GeometryBook, bool), ()> {
    use super::geometry::{ReserveRequest, VectorKey};
    use super::plan::{GeometryVector, Publication};
    if limit != 1_327 && limit != 1_328 { return Err(()); }
    let shape = structure(plan)?;
    let mut book = first_loop_condition_with_limit(plan, limit)?;
    let tasks = VectorKey { vector: GeometryVector::Tasks, instance: 0 };
    let values = VectorKey { vector: GeometryVector::Values, instance: 0 };
    let frames = VectorKey { vector: GeometryVector::Frames, instance: 0 };
    let root_slots = VectorKey { vector: GeometryVector::FrameSlots, instance: 1 };
    let step_slots = VectorKey { vector: GeometryVector::FrameSlots, instance: 3 };
    let [argument] = plan.operations.get(shape.step_call).ok_or(())?.children.as_slice() else { return Err(()) };
    let mut ordinals = [0_u16; 64];
    for row in book.rows() {
        let slot = ordinals.get_mut(row.operation).ok_or(())?;
        if *slot != row.cut_ordinal { return Err(()); }
        *slot = slot.checked_add(1).ok_or(())?;
    }
    fn pop(book: &mut super::geometry::GeometryBook, key: VectorKey) -> Result<(), ()> {
        book.change_length(key, book.state(key).length.checked_sub(1).ok_or(())?)
    }
    fn push(book: &mut super::geometry::GeometryBook, key: VectorKey) -> Result<(), ()> {
        let old = book.state(key);
        if old.length >= old.capacity { return Err(()); }
        book.change_length(key, old.length.checked_add(1).ok_or(())?)
    }
    fn cut(book: &mut super::geometry::GeometryBook, ordinals: &mut [u16; 64], op: usize,
        requests: &[ReserveRequest], kind: Publication, limit: u64) -> Result<bool, ()> {
        let ordinal = ordinals.get_mut(op).ok_or(())?; let n = *ordinal;
        *ordinal = ordinal.checked_add(1).ok_or(())?;
        book.reserve(op, 1, n, requests, kind, limit)
    }
    pop(&mut book, tasks)?; push(&mut book, tasks)?; // next Drive
    if !cut(&mut book, &mut ordinals, shape.next_let,
        &[ReserveRequest { key: root_slots, additional: 1 }], Publication::FrameSlot, limit)? { return Err(()); }
    book.change_length(root_slots, 2)?;
    push(&mut book, tasks)?; push(&mut book, tasks)?; // commit, call evaluation
    pop(&mut book, tasks)?; push(&mut book, tasks)?; push(&mut book, tasks)?; // invoke, argument
    pop(&mut book, tasks)?;
    if !cut(&mut book, &mut ordinals, *argument,
        &[ReserveRequest { key: values, additional: 1 }], Publication::Value, limit)? { return Err(()); }
    book.change_length(values, 1)?;
    pop(&mut book, tasks)?;
    let entered = cut(&mut book, &mut ordinals, shape.step_entry,
        &[ReserveRequest { key: frames, additional: 1 }, ReserveRequest { key: step_slots, additional: 1 }],
        Publication::Frame, limit)?;
    if entered {
        book.change_length(frames, 2)?; book.change_length(step_slots, 1)?; pop(&mut book, values)?;
    }
    let last = book.rows().last().ok_or(())?;
    if last.current_bytes != 1_264 || last.prospective_bytes != 1_328 || entered != (limit == 1_328) {
        return Err(());
    }
    Ok((book, entered))
}

/// Extend the 1328 proposal through the first successful `step` return and
/// the pending scalar-local commit. The step operands and result are not
/// reconstructed here; only predecessor storage transitions are proposed.
pub(super) fn first_step_return_geometry(plan: &NativePlanV1<'_>) -> Result<super::geometry::GeometryBook, ()> {
    use super::geometry::{ReserveRequest, VectorKey};
    use super::plan::{GeometryVector, Publication};
    let shape = structure(plan)?;
    let (mut book, entered) = first_step_entry_neighbors(plan, 1_328)?;
    if !entered { return Err(()); }
    let tasks = VectorKey { vector: GeometryVector::Tasks, instance: 0 };
    let values = VectorKey { vector: GeometryVector::Values, instance: 0 };
    let frames = VectorKey { vector: GeometryVector::Frames, instance: 0 };
    let step_slots = VectorKey { vector: GeometryVector::FrameSlots, instance: 3 };
    let mut returns = plan.operations.iter().enumerate().filter(|(_, op)|
        op.function == FunctionId(1) && op.role == PlanRole::Terminator && op.children.as_slice() == [shape.step_subtract]);
    let step_return = returns.next().ok_or(())?.0;
    if returns.next().is_some() { return Err(()); }
    let [left, right] = plan.operations[shape.step_subtract].children.as_slice() else { return Err(()) };
    let mut ordinals = [0_u16; 64];
    for row in book.rows() {
        let slot = ordinals.get_mut(row.operation).ok_or(())?;
        if *slot != row.cut_ordinal { return Err(()); }
        *slot = slot.checked_add(1).ok_or(())?;
    }
    fn pop(book: &mut super::geometry::GeometryBook, key: VectorKey) -> Result<(), ()> {
        book.change_length(key, book.state(key).length.checked_sub(1).ok_or(())?)
    }
    fn push(book: &mut super::geometry::GeometryBook, key: VectorKey) -> Result<(), ()> {
        let old = book.state(key);
        if old.length >= old.capacity { return Err(()); }
        book.change_length(key, old.length.checked_add(1).ok_or(())?)
    }
    fn cut(book: &mut super::geometry::GeometryBook, ordinals: &mut [u16; 64], op: usize,
        requests: &[ReserveRequest], kind: Publication) -> Result<(), ()> {
        let ordinal = ordinals.get_mut(op).ok_or(())?; let n = *ordinal;
        *ordinal = ordinal.checked_add(1).ok_or(())?;
        if !book.reserve(op, 1, n, requests, kind, 1_328)? { return Err(()); }
        Ok(())
    }
    fn scalar(book: &mut super::geometry::GeometryBook, ordinals: &mut [u16; 64],
        op: usize, values: VectorKey) -> Result<(), ()> {
        let old = book.state(values).length;
        cut(book, ordinals, op, &[ReserveRequest { key: values, additional: 1 }], Publication::Value)?;
        book.change_length(values, old.checked_add(1).ok_or(())?)
    }
    push(&mut book, tasks)?; pop(&mut book, tasks)?; // step Drive
    push(&mut book, tasks)?; push(&mut book, tasks)?; // Return and Binary evaluation
    pop(&mut book, tasks)?; push(&mut book, tasks)?; push(&mut book, tasks)?; push(&mut book, tasks)?;
    pop(&mut book, tasks)?; scalar(&mut book, &mut ordinals, *left, values)?;
    pop(&mut book, tasks)?; scalar(&mut book, &mut ordinals, *right, values)?;
    pop(&mut book, tasks)?; pop(&mut book, values)?; pop(&mut book, values)?;
    scalar(&mut book, &mut ordinals, shape.step_subtract, values)?;
    pop(&mut book, tasks)?; pop(&mut book, values)?; scalar(&mut book, &mut ordinals, step_return, values)?;
    book.drop_vector(step_slots)?; book.change_length(frames, 1)?;
    pop(&mut book, tasks)?; pop(&mut book, values)?;
    cut(&mut book, &mut ordinals, shape.next_let, &[], Publication::FrameSlot)?;
    if book.rows().len() != 26 || book.current() != 1_264 || book.maximum_attempted() != 1_328 {
        return Err(());
    }
    Ok(book)
}

/// Extend the first-inner-condition geometry along the original true edge,
/// through the scalar RHS and the in-place field-assignment lookup. This is a
/// conditional source-derived proposal: it neither proves that edge was
/// selected nor emits a slot transition. Later operations, other branches,
/// failed prefixes, dynamic generations, and independent replay remain open.
pub(super) fn first_true_assignment_geometry(plan: &NativePlanV1<'_>)
    -> Result<super::geometry::GeometryBook, ()> {
    use super::geometry::{ReserveRequest, VectorKey};
    use super::plan::{GeometryVector, Publication};
    let shape = structure(plan)?;
    super::validate::edges(plan).map_err(|_| ())?;
    super::validate::relationships(plan).map_err(|_| ())?;
    let root = plan.executable.function(plan.root).map_err(|_| ())?;
    let next = plan.operations.get(shape.next_let).ok_or(())?;
    let Terminator::Branch { condition, then_target, .. } = root.block(next.block).terminator()
        else { return Err(()); };
    if !matches!(&condition.kind, ExprKind::Binary { op: BinaryOp::LessEqual, left, right }
        if matches!(&left.kind, ExprKind::Local(LocalId(1)))
            && matches!(&right.kind, ExprKind::IntegerLiteral(16))) { return Err(()); }
    let target = root.block(*then_target);
    let Some(Statement::CopyFieldAssign { owner: LocalId(0), record: RecordId(0),
        field: FieldId(0), value, .. }) = target.statements().first() else { return Err(()); };
    if !matches!(&value.kind, ExprKind::Local(LocalId(1))) { return Err(()); }
    let assignment = operation(plan, plan.root, *then_target, 0, PlanRole::Statement)?;
    if !shape.field_assignments.contains(&assignment) { return Err(()); }
    let [rhs] = plan.operations.get(assignment).ok_or(())?.children.as_slice() else { return Err(()); };
    if plan.operations.get(*rhs).and_then(|op| op.expression.as_ref()) != Some(value) { return Err(()); }

    let mut book = super::geometry::compute_first_inner_condition_geometry(plan)?;
    let tasks = VectorKey { vector: GeometryVector::Tasks, instance: 0 };
    let values = VectorKey { vector: GeometryVector::Values, instance: 0 };
    let frames = VectorKey { vector: GeometryVector::Frames, instance: 0 };
    if book.rows().len() != 29 || book.state(tasks).length != 1 || book.state(values).length != 0
        || book.state(frames).length != 1 { return Err(()); }
    let mut ordinals = [0u16; 64];
    for row in book.rows() {
        if row.occurrence != 1 { return Err(()); }
        let ordinal = ordinals.get_mut(row.operation).ok_or(())?;
        if *ordinal != row.cut_ordinal { return Err(()); }
        *ordinal = ordinal.checked_add(1).ok_or(())?;
    }
    fn pop(book: &mut super::geometry::GeometryBook, key: VectorKey) -> Result<(), ()> {
        book.change_length(key, book.state(key).length.checked_sub(1).ok_or(())?)
    }
    fn push(book: &mut super::geometry::GeometryBook, key: VectorKey) -> Result<(), ()> {
        let state = book.state(key);
        // EV2 requires no further Task growth on this path.
        if state.length >= state.capacity { return Err(()); }
        book.change_length(key, state.length.checked_add(1).ok_or(())?)
    }
    fn cut(book: &mut super::geometry::GeometryBook, ordinals: &mut [u16; 64],
        op: usize, requests: &[ReserveRequest], publication: Publication) -> Result<(), ()> {
        let ordinal = ordinals.get_mut(op).ok_or(())?;
        let current = *ordinal;
        *ordinal = ordinal.checked_add(1).ok_or(())?;
        if !book.reserve(op, 1, current, requests, publication, 1_328)? { return Err(()); }
        Ok(())
    }
    // Drive schedules its successor, Commit, and RHS, in that order. The
    // local read publishes first; Commit then pops the RHS and looks up the
    // existing owner. The two slots remain semantically distinct; the
    // geometry ledger does not create or transfer either one.
    pop(&mut book, tasks)?;
    push(&mut book, tasks)?;
    push(&mut book, tasks)?;
    push(&mut book, tasks)?;
    pop(&mut book, tasks)?;
    cut(&mut book, &mut ordinals, *rhs,
        &[ReserveRequest { key: values, additional: 1 }], Publication::Value)?;
    book.change_length(values, 1)?;
    pop(&mut book, tasks)?;
    pop(&mut book, values)?;
    cut(&mut book, &mut ordinals, assignment, &[], Publication::LookupOnly)?;
    if book.rows().len() != 31 || book.current() != 1_264 || book.maximum_attempted() != 1_328
        || book.state(tasks).length != 1 || book.state(values).length != 0 { return Err(()); }
    Ok(book)
}

/// Conditional geometry of the original inner false arm starting from the
/// first-condition prefix. The frozen scalar execution does not establish
/// this as a feasible first iteration; this is a structural alternative,
/// not a trace or a proof of later false-arm occurrences.
pub(super) fn first_false_assignment_geometry(plan: &NativePlanV1<'_>)
    -> Result<super::geometry::GeometryBook, ()> {
    use super::geometry::{ReserveRequest, VectorKey};
    use super::plan::{GeometryVector, Publication};
    let shape = structure(plan)?;
    super::validate::edges(plan).map_err(|_| ())?;
    super::validate::relationships(plan).map_err(|_| ())?;
    let root = plan.executable.function(plan.root).map_err(|_| ())?;
    let next = plan.operations.get(shape.next_let).ok_or(())?;
    let Terminator::Branch { condition, else_target, .. } = root.block(next.block).terminator()
        else { return Err(()); };
    if !matches!(&condition.kind, ExprKind::Binary { op: BinaryOp::LessEqual, left, right }
        if matches!(&left.kind, ExprKind::Local(LocalId(1)))
            && matches!(&right.kind, ExprKind::IntegerLiteral(16))) { return Err(()); }
    let target = root.block(*else_target);
    let Some(Statement::CopyFieldAssign { owner: LocalId(0), record: RecordId(0),
        field: FieldId(0), value, .. }) = target.statements().first() else { return Err(()); };
    if !matches!(&value.kind, ExprKind::Binary { op: BinaryOp::Subtract, left, right }
        if matches!(&left.kind, ExprKind::Local(LocalId(1)))
            && matches!(&right.kind, ExprKind::IntegerLiteral(1))) { return Err(()); }
    let assignment = operation(plan, plan.root, *else_target, 0, PlanRole::Statement)?;
    if !shape.field_assignments.contains(&assignment) { return Err(()); }
    let [binary] = plan.operations.get(assignment).ok_or(())?.children.as_slice() else { return Err(()); };
    let binary_op = plan.operations.get(*binary).ok_or(())?;
    if binary_op.expression.as_ref() != Some(value) { return Err(()); }
    let [left, right] = binary_op.children.as_slice() else { return Err(()); };
    let mut book = super::geometry::compute_first_inner_condition_geometry(plan)?;
    let tasks = VectorKey { vector: GeometryVector::Tasks, instance: 0 };
    let values = VectorKey { vector: GeometryVector::Values, instance: 0 };
    if book.rows().len() != 29 || book.state(tasks).length != 1 || book.state(values).length != 0 {
        return Err(());
    }
    let mut ordinals = [0u16; 64];
    for row in book.rows() {
        if row.occurrence != 1 { return Err(()); }
        let ordinal = ordinals.get_mut(row.operation).ok_or(())?;
        if *ordinal != row.cut_ordinal { return Err(()); }
        *ordinal = ordinal.checked_add(1).ok_or(())?;
    }
    fn pop(book: &mut super::geometry::GeometryBook, key: VectorKey) -> Result<(), ()> {
        book.change_length(key, book.state(key).length.checked_sub(1).ok_or(())?)
    }
    fn push(book: &mut super::geometry::GeometryBook, key: VectorKey) -> Result<(), ()> {
        let state = book.state(key);
        if state.length >= state.capacity { return Err(()); }
        book.change_length(key, state.length.checked_add(1).ok_or(())?)
    }
    fn cut(book: &mut super::geometry::GeometryBook, ordinals: &mut [u16; 64],
        op: usize, requests: &[ReserveRequest], publication: Publication) -> Result<(), ()> {
        let ordinal = ordinals.get_mut(op).ok_or(())?;
        let current = *ordinal;
        *ordinal = ordinal.checked_add(1).ok_or(())?;
        if !book.reserve(op, 1, current, requests, publication, 1_328)? { return Err(()); }
        Ok(())
    }
    fn publish(book: &mut super::geometry::GeometryBook, ordinals: &mut [u16; 64],
        op: usize, values: VectorKey) -> Result<(), ()> {
        let old = book.state(values).length;
        cut(book, ordinals, op, &[ReserveRequest { key: values, additional: 1 }], Publication::Value)?;
        book.change_length(values, old.checked_add(1).ok_or(())?)
    }
    // The assignment's Drive schedules Drive, Commit, and the eager RHS.
    // Binary evaluates left before right, then commits to the owner lookup.
    pop(&mut book, tasks)?;
    push(&mut book, tasks)?; push(&mut book, tasks)?; push(&mut book, tasks)?;
    pop(&mut book, tasks)?;
    push(&mut book, tasks)?; push(&mut book, tasks)?; push(&mut book, tasks)?;
    pop(&mut book, tasks)?; publish(&mut book, &mut ordinals, *left, values)?;
    pop(&mut book, tasks)?; publish(&mut book, &mut ordinals, *right, values)?;
    pop(&mut book, tasks)?; pop(&mut book, values)?; pop(&mut book, values)?;
    publish(&mut book, &mut ordinals, *binary, values)?;
    pop(&mut book, tasks)?; pop(&mut book, values)?;
    cut(&mut book, &mut ordinals, assignment, &[], Publication::LookupOnly)?;
    if book.rows().len() != 33 || book.current() != 1_264 || book.maximum_attempted() != 1_328
        || book.state(tasks).length != 1 || book.state(values).length != 0 { return Err(()); }
    Ok(book)
}

/// Continue the conditional first true-arm proposal through the shared
/// `state.left = state.left - 1` assignment. This proves no branch selection,
/// slot lifecycle, later iteration, limit suffix, or validated plan.
pub(super) fn first_true_decrement_geometry(plan: &NativePlanV1<'_>)
    -> Result<super::geometry::GeometryBook, ()> {
    use super::geometry::{ReserveRequest, VectorKey};
    use super::plan::{GeometryVector, Publication};
    let shape = structure(plan)?;
    super::validate::edges(plan).map_err(|_| ())?;
    super::validate::relationships(plan).map_err(|_| ())?;
    let root = plan.executable.function(plan.root).map_err(|_| ())?;
    let next = plan.operations.get(shape.next_let).ok_or(())?;
    let Terminator::Branch { then_target, .. } = root.block(next.block).terminator()
        else { return Err(()); };
    let then_block = root.block(*then_target);
    if then_block.statements().len() != 1 { return Err(()); }
    let Terminator::Goto { target } = then_block.terminator() else { return Err(()); };
    operation(plan, plan.root, *then_target, 1, PlanRole::Terminator)?;
    let destination = root.block(*target);
    let Some(Statement::CopyFieldAssign { owner: LocalId(0), record: RecordId(0),
        field: FieldId(1), value, .. }) = destination.statements().first() else { return Err(()); };
    if !matches!(&value.kind, ExprKind::Binary { op: BinaryOp::Subtract, left, right }
        if matches!(&left.kind, ExprKind::CopyFieldRead { owner: Place::Local(LocalId(0)),
            record: RecordId(0), field: FieldId(1) })
            && matches!(&right.kind, ExprKind::IntegerLiteral(1))) { return Err(()); }
    let assignment = operation(plan, plan.root, *target, 0, PlanRole::Statement)?;
    if !shape.field_assignments.contains(&assignment) { return Err(()); }
    let [binary] = plan.operations.get(assignment).ok_or(())?.children.as_slice() else { return Err(()); };
    let binary_op = plan.operations.get(*binary).ok_or(())?;
    if binary_op.expression.as_ref() != Some(value) { return Err(()); }
    let [left, right] = binary_op.children.as_slice() else { return Err(()); };

    let mut book = first_true_assignment_geometry(plan)?;
    let tasks = VectorKey { vector: GeometryVector::Tasks, instance: 0 };
    let values = VectorKey { vector: GeometryVector::Values, instance: 0 };
    if book.rows().len() != 31 || book.state(tasks).length != 1 || book.state(values).length != 0 {
        return Err(());
    }
    let mut ordinals = [0u16; 64];
    for row in book.rows() {
        if row.occurrence != 1 { return Err(()); }
        let ordinal = ordinals.get_mut(row.operation).ok_or(())?;
        if *ordinal != row.cut_ordinal { return Err(()); }
        *ordinal = ordinal.checked_add(1).ok_or(())?;
    }
    fn pop(book: &mut super::geometry::GeometryBook, key: VectorKey) -> Result<(), ()> {
        book.change_length(key, book.state(key).length.checked_sub(1).ok_or(())?)
    }
    fn push(book: &mut super::geometry::GeometryBook, key: VectorKey) -> Result<(), ()> {
        let state = book.state(key);
        if state.length >= state.capacity { return Err(()); }
        book.change_length(key, state.length.checked_add(1).ok_or(())?)
    }
    fn cut(book: &mut super::geometry::GeometryBook, ordinals: &mut [u16; 64],
        op: usize, requests: &[ReserveRequest], publication: Publication) -> Result<(), ()> {
        let ordinal = ordinals.get_mut(op).ok_or(())?;
        let current = *ordinal;
        *ordinal = ordinal.checked_add(1).ok_or(())?;
        if !book.reserve(op, 1, current, requests, publication, 1_328)? { return Err(()); }
        Ok(())
    }
    fn publish(book: &mut super::geometry::GeometryBook, ordinals: &mut [u16; 64],
        op: usize, values: VectorKey) -> Result<(), ()> {
        let old = book.state(values).length;
        cut(book, ordinals, op, &[ReserveRequest { key: values, additional: 1 }], Publication::Value)?;
        book.change_length(values, old.checked_add(1).ok_or(())?)
    }
    // True-arm Goto schedules its successor. The joined assignment schedules
    // Drive, Commit, and the Binary; the Binary schedules its own action and
    // right/left operands, then publishes after consuming those operands.
    pop(&mut book, tasks)?; push(&mut book, tasks)?;
    pop(&mut book, tasks)?;
    push(&mut book, tasks)?; push(&mut book, tasks)?; push(&mut book, tasks)?;
    pop(&mut book, tasks)?;
    push(&mut book, tasks)?; push(&mut book, tasks)?; push(&mut book, tasks)?;
    pop(&mut book, tasks)?; publish(&mut book, &mut ordinals, *left, values)?;
    pop(&mut book, tasks)?; publish(&mut book, &mut ordinals, *right, values)?;
    pop(&mut book, tasks)?; pop(&mut book, values)?; pop(&mut book, values)?;
    publish(&mut book, &mut ordinals, *binary, values)?;
    pop(&mut book, tasks)?; pop(&mut book, values)?;
    cut(&mut book, &mut ordinals, assignment, &[], Publication::LookupOnly)?;
    if book.rows().len() != 35 || book.current() != 1_264 || book.maximum_attempted() != 1_328
        || book.state(tasks).length != 1 || book.state(values).length != 0 { return Err(()); }
    Ok(book)
}

#[cfg(test)]
mod next_local_flow_tests {
    use super::*;
    use super::super::{admit, fixture::Fixture, plan};

    #[test]
    fn root_next_generation_survives_backedge_and_final_condition() {
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("compute").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let mut candidate = plan::lower(&fixture, &contract).unwrap();
        let flow = next_local_flow(&candidate, 100_000).unwrap();
        assert!(flow.saw_reentry_with_old_generation && flow.saw_return_with_generation);
        // Both are structural CFG possibilities. The scalar proof must
        // separately exclude the zero-iteration return for frozen compute.
        assert_eq!(flow.return_states & ((1u8 << 2) | (1u8 << 3)), (1u8 << 2) | (1u8 << 3));
        assert_eq!(flow.before_next_lookup_states, (1u8 << 2) | (1u8 << 3));
        assert_eq!(flow.after_next_reset_states, 1u8 << 2);
        assert!(flow.explored_states <= 28 && flow.work_used > 0 && flow.work_used <= 100_000);
        // The same source block can be reached first before `next` exists
        // and later with its previous generation still live on the backedge.
        assert!(flow.entry_states.iter().any(|states| *states & (1u8 << 2) != 0 && *states & (1u8 << 3) != 0));
        assert!(next_local_flow(&candidate, 1).is_err());
        let shape = structure(&candidate).unwrap();
        let original = candidate.operations[shape.next_let].children.clone();
        candidate.operations[shape.next_let].children.clear();
        assert!(next_local_flow(&candidate, 100_000).is_err());
        candidate.operations[shape.next_let].children = original;
        assert!(next_local_flow(&candidate, 100_000).is_ok());
    }

    #[test]
    fn next_generation_cannot_overlap_or_vacate_another_occurrence() {
        let mut local = NextLocalGeneration::new(7).unwrap();
        assert!(local.reserve(7, 1).is_ok());
        let before_lookup = local;
        assert!(local.reserve(7, 2).is_err());
        assert!(local.vacate(7, 2).is_err());
        assert!(local.vacate(8, 1).is_err());
        // A failed lookup or failed vacancy changes nothing: the old value
        // remains the actual terminal prefix, not a fabricated vacant row.
        assert_eq!(local, before_lookup);
        assert!(local.vacate(7, 1).is_ok());
        let after_vacancy = local;
        assert_eq!(after_vacancy.live, None);
        // A stopped initializer leaves this state; a later successful
        // occurrence may only publish the exact next generation.
        assert!(local.reserve(7, 3).is_err());
        assert!(local.reserve(7, 2).is_ok());
        assert!(local.vacate(7, 1).is_err());
        assert!(local.vacate(7, 2).is_ok());
        assert!(NextLocalGeneration::new(0).is_err());
        assert!(NextLocalGeneration::new(u32::MAX).is_err());
    }

    #[test]
    fn next_generation_path_distinguishes_every_lookup_and_initializer_stop() {
        use NextLocalTransition as T;
        let activation = 7;
        let before_first = check_next_local_path(activation, &[T::StopAtReady]).unwrap();
        assert_eq!(before_first.kind, NextLocalEndKind::AtReady);
        assert_eq!(before_first.live_generation, None);
        let mut prefix = Vec::new();
        for generation in 1..=64 {
            let previous = generation - 1;
            let mut failed_lookup = prefix.clone();
            failed_lookup.push(T::LookupFailed);
            let stopped = check_next_local_path(activation, &failed_lookup).unwrap();
            assert_eq!(stopped.kind, NextLocalEndKind::LookupFailed);
            assert_eq!(stopped.last_generation, previous);
            assert_eq!(stopped.live_generation, if previous == 0 { None } else { Some(previous) });

            let mut stopped_initializer = prefix.clone();
            stopped_initializer.push(T::LookupSucceeded);
            if previous != 0 {
                stopped_initializer.push(T::Vacate { activation, generation: previous });
            }
            stopped_initializer.push(T::StopBeforePublication);
            let stopped = check_next_local_path(activation, &stopped_initializer).unwrap();
            assert_eq!(stopped.kind, NextLocalEndKind::BeforePublication);
            assert_eq!(stopped.last_generation, previous);
            assert_eq!(stopped.live_generation, None);

            prefix.push(T::LookupSucceeded);
            if previous != 0 { prefix.push(T::Vacate { activation, generation: previous }); }
            prefix.push(T::Publish { activation, generation });
        }
        let mut before_retirement = prefix.clone();
        before_retirement.push(T::BeforeReturnRetirement);
        let end = check_next_local_path(activation, &before_retirement).unwrap();
        assert_eq!(end.kind, NextLocalEndKind::BeforeReturnRetirement);
        assert_eq!((end.last_generation, end.live_generation, end.successful_lookups), (64, Some(64), 64));
        // The accepted prefix still has a live local: it cannot represent a
        // completed Return, whose separate retirement requires its vacancy.
        before_retirement.push(T::Vacate { activation, generation: 64 });
        assert!(check_next_local_path(activation, &before_retirement).is_err());
        let mut too_many = prefix;
        too_many.push(T::LookupSucceeded);
        assert!(check_next_local_path(activation, &too_many).is_err());

        let first = [T::LookupSucceeded, T::Publish { activation, generation: 1 }];
        let mut ready_after_first = first.to_vec();
        ready_after_first.push(T::StopAtReady);
        assert_eq!(check_next_local_path(activation, &ready_after_first).unwrap().live_generation, Some(1));
        let mut missing_vacancy = first.to_vec();
        missing_vacancy.extend([T::LookupSucceeded, T::Publish { activation, generation: 2 }, T::BeforeReturnRetirement]);
        assert!(check_next_local_path(activation, &missing_vacancy).is_err());
        let mut stale = first.to_vec();
        stale.extend([T::LookupSucceeded, T::Vacate { activation, generation: 2 }, T::StopBeforePublication]);
        assert!(check_next_local_path(activation, &stale).is_err());
        let mut wrong_activation = first.to_vec();
        wrong_activation.extend([T::LookupSucceeded, T::Vacate { activation: 8, generation: 1 }, T::StopBeforePublication]);
        assert!(check_next_local_path(activation, &wrong_activation).is_err());
        let mut skipped_generation = first.to_vec();
        skipped_generation.extend([T::LookupSucceeded, T::Vacate { activation, generation: 1 },
            T::Publish { activation, generation: 3 }, T::BeforeReturnRetirement]);
        assert!(check_next_local_path(activation, &skipped_generation).is_err());
        assert!(check_next_local_path(activation, &[T::LookupFailed, T::BeforeReturnRetirement]).is_err());
        assert!(check_next_local_path(activation, &[T::LookupSucceeded]).is_err());
    }
}

#[cfg(test)]
mod branch_proposal_tests {
    use super::*;
    use super::super::{admit, fixture::Fixture, plan};

    #[test]
    fn compute_result_holds_reject_callee_and_live_caller_overlap() {
        use super::super::liveness::{self, SiteRole};
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("compute").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let mut candidate = plan::lower(&fixture, &contract).unwrap();
        let shape = structure(&candidate).unwrap();
        let (sites, edges) = compute_call_hold_interference(&candidate).unwrap();
        assert_eq!(edges.len(), 9);
        let keys: Vec<_> = sites.iter().map(|site| site.key).collect();
        let colors = liveness::color(&keys, &edges).unwrap();
        assert!(check_compute_call_hold_colors(&candidate, &colors).is_ok());
        let find = |operation, role| sites.iter().position(|site|
            site.key.operation as usize == operation && site.role == role).unwrap();
        let seed = find(shape.seed_call, SiteRole::CallResult);
        let first_child = candidate.operations[shape.record_build].children[0];
        let first_child = find(first_child, SiteRole::Expression);
        let mut illegal = colors.clone(); illegal[first_child] = illegal[seed];
        assert!(check_compute_call_hold_colors(&candidate, &illegal).is_err());
        let step = find(shape.step_call, SiteRole::CallResult);
        let parameter = find(shape.step_entry, SiteRole::Parameter);
        let mut illegal = colors.clone(); illegal[parameter] = illegal[step];
        assert!(check_compute_call_hold_colors(&candidate, &illegal).is_err());
        let root_local = find(shape.initial_let, SiteRole::Local);
        let mut illegal = colors.clone(); illegal[root_local] = illegal[step];
        assert!(check_compute_call_hold_colors(&candidate, &illegal).is_err());
        assert!(check_compute_call_hold_colors(&candidate, &colors[..colors.len()-1]).is_err());
        let relation = plan::contained_relationship(&candidate, shape.step_call,
            shape.step_call, shape.step_entry, None).unwrap();
        let index = candidate.relationships.iter().position(|row| *row == relation).unwrap();
        candidate.relationships[index].producer_operation ^= 1;
        assert!(compute_call_hold_interference(&candidate).is_err());
    }

    #[test]
    fn nominal_control_recurrence_follows_checked_mir_edges_and_ranges() {
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("compute").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let mut candidate = plan::lower(&fixture, &contract).unwrap();
        let rows = nominal_control_path(&candidate).unwrap();
        assert_eq!(rows.len(), 64);
        assert_eq!((rows[0].before_x, rows[0].before_left, rows[0].next, rows[0].inner_true), (10, 64, 13, true));
        assert_eq!((rows[1].next, rows[1].inner_true), (16, true));
        assert_eq!((rows[2].next, rows[2].inner_true), (19, false));
        assert_eq!(rows.iter().filter(|row| row.inner_true).count(), 2);
        for (index, row) in rows.iter().enumerate() {
            let generation = u32::try_from(index + 1).unwrap();
            assert_eq!(row.proposed_next_generation, generation);
            assert_eq!(row.prior_next_generation, generation.checked_sub(1).filter(|&g| g != 0));
            if let Some(next) = rows.get(index + 1) {
                assert_eq!((row.after_x, row.after_left), (next.before_x, next.before_left));
            }
        }
        let last = rows.last().unwrap();
        assert_eq!((last.after_x, last.after_left), (140, 0));
        let edge = candidate.edges[0];
        candidate.edges[0].id ^= 1;
        assert!(nominal_control_path(&candidate).is_err());
        candidate.edges[0] = edge;
        assert!(nominal_control_path(&candidate).is_ok());
    }

    #[test]
    fn nominal_loop_geometry_tracks_all_step_occurrences_and_prior_prefix() {
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("compute").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let candidate = plan::lower(&fixture, &contract).unwrap();
        let shape = structure(&candidate).unwrap();
        let proposal = nominal_loop_geometry(&candidate).unwrap();
        let early = first_true_decrement_geometry(&candidate).unwrap();
        assert_eq!(&proposal.rows()[..early.rows().len()], early.rows());
        assert_eq!(proposal.rows().len(), 1_422);
        let entries: Vec<_> = proposal.rows().iter().filter(|row| row.operation == shape.step_entry).collect();
        assert_eq!(entries.len(), 64);
        for (index, row) in entries.iter().enumerate() {
            assert_eq!(row.occurrence, u32::try_from(index + 1).unwrap());
            assert_eq!(row.cut_ordinal, 0);
            assert!(row.succeeded);
            assert_eq!((row.current_bytes, row.prospective_bytes), (1_264, 1_328));
            assert!(row.components.iter().any(|component|
                component.vector == super::super::plan::GeometryVector::FrameSlots
                    && component.instance == u32::try_from(index + 3).unwrap()));
        }
        let next_cuts: Vec<_> = proposal.rows().iter().filter(|row| row.operation == shape.next_let).collect();
        assert_eq!(next_cuts.len(), 128);
        for (index, pair) in next_cuts.chunks_exact(2).enumerate() {
            assert_eq!((pair[0].occurrence, pair[0].cut_ordinal), (u32::try_from(index + 1).unwrap(), 0));
            assert_eq!((pair[1].occurrence, pair[1].cut_ordinal), (u32::try_from(index + 1).unwrap(), 1));
        }
    }

    #[test]
    fn nominal_return_geometry_binds_three_cuts_and_frame_retirement() {
        use super::super::plan::Publication;
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("compute").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let candidate = plan::lower(&fixture, &contract).unwrap();
        let shape = structure(&candidate).unwrap();
        let operand = candidate.operations[shape.root_return].children[0];
        let prior = nominal_loop_geometry(&candidate).unwrap();
        let full = nominal_complete_geometry(&candidate).unwrap();
        assert_eq!(&full.rows()[..prior.rows().len()], prior.rows());
        assert_eq!(full.rows().len(), 1_425);
        assert_eq!(full.rows()[1_422..].iter().map(|row| (row.operation, row.occurrence, row.cut_ordinal, row.publication,
            row.current_bytes, row.prospective_bytes)).collect::<Vec<_>>(), vec![
            (operand, 1, 0, Publication::LookupOnly, 1_264, 1_264),
            (operand, 1, 1, Publication::Value, 1_216, 1_264),
            (shape.root_return, 1, 0, Publication::Value, 1_216, 1_264),
        ]);
        assert_eq!((full.current(), full.maximum_attempted()), (1_136, 1_328));
    }

    #[test]
    fn storage_prefix_rejects_first_prospective_high_water_without_publication() {
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("compute").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let candidate = plan::lower(&fixture, &contract).unwrap();
        let shape = structure(&candidate).unwrap();
        let ComputeStoragePrefix::Failed { preceding_cuts, cut, maximum_attempted } =
            storage_limit_prefix(&candidate, 1_327).unwrap() else { panic!("expected failed entry cut"); };
        assert_eq!(preceding_cuts, 20);
        assert_eq!((cut.operation, cut.occurrence, cut.cut_ordinal), (shape.step_entry, 1, 0));
        assert_eq!((cut.current_bytes, cut.prospective_bytes, cut.limit, maximum_attempted),
            (1_264, 1_328, 1_327, 1_328));
        assert!(!cut.succeeded && !cut.retained);
        assert!(matches!(storage_limit_prefix(&candidate, 1_328).unwrap(),
            ComputeStoragePrefix::Completed { cuts: 1_425, maximum_attempted: 1_328 }));
        let ComputeStoragePrefix::Failed { preceding_cuts, cut, .. } =
            storage_limit_prefix(&candidate, 1).unwrap() else { panic!("expected root failure"); };
        assert_eq!(preceding_cuts, 0);
        assert_eq!(cut.operation, shape.root_entry);
        assert!(!cut.succeeded && !cut.retained);
        assert!(storage_limit_prefix(&candidate, 0).is_err());
    }

    #[test]
    fn first_true_assignment_geometry_binds_rhs_and_owner_lookup() {
        use super::super::plan::Publication;
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("compute").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let mut candidate = plan::lower(&fixture, &contract).unwrap();
        let shape = structure(&candidate).unwrap();
        let function = candidate.executable.function(root).unwrap();
        let next = &candidate.operations[shape.next_let];
        let Terminator::Branch { then_target, .. } = function.block(next.block).terminator() else {
            panic!("expected inner branch");
        };
        let assignment = operation(&candidate, root, *then_target, 0, PlanRole::Statement).unwrap();
        let rhs = candidate.operations[assignment].children[0];
        let book = first_true_assignment_geometry(&candidate).unwrap();
        assert_eq!(book.rows().len(), 31);
        assert_eq!((book.rows()[29].operation, book.rows()[29].publication), (rhs, Publication::Value));
        assert_eq!((book.rows()[30].operation, book.rows()[30].publication), (assignment, Publication::LookupOnly));
        assert!(book.rows()[29..].iter().all(|row|
            row.succeeded && row.current_bytes == 1_264 && row.prospective_bytes == 1_264));
        let original = candidate.operations[assignment].children.clone();
        candidate.operations[assignment].children.clear();
        assert!(first_true_assignment_geometry(&candidate).is_err());
        candidate.operations[assignment].children = original;
        assert!(first_true_assignment_geometry(&candidate).is_ok());
    }

    #[test]
    fn first_false_assignment_geometry_binds_eager_operands_and_owner_lookup() {
        use super::super::plan::Publication;
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("compute").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let mut candidate = plan::lower(&fixture, &contract).unwrap();
        let shape = structure(&candidate).unwrap();
        let function = candidate.executable.function(root).unwrap();
        let next = &candidate.operations[shape.next_let];
        let Terminator::Branch { else_target, .. } = function.block(next.block).terminator() else {
            panic!("expected inner branch");
        };
        let assignment = operation(&candidate, root, *else_target, 0, PlanRole::Statement).unwrap();
        let binary = candidate.operations[assignment].children[0];
        let operands = candidate.operations[binary].children.clone();
        let [left, right] = operands.as_slice() else { panic!("expected binary operands"); };
        let book = first_false_assignment_geometry(&candidate).unwrap();
        assert_eq!(book.rows().len(), 33);
        assert_eq!(book.rows()[29..].iter().map(|row| (row.operation, row.publication))
            .collect::<Vec<_>>(), vec![(*left, Publication::Value), (*right, Publication::Value),
                (binary, Publication::Value), (assignment, Publication::LookupOnly)]);
        assert!(book.rows()[29..].iter().all(|row|
            row.succeeded && row.current_bytes == 1_264 && row.prospective_bytes == 1_264));
        candidate.operations[binary].children.swap(0, 1);
        assert!(first_false_assignment_geometry(&candidate).is_err());
        candidate.operations[binary].children = operands;
        assert!(first_false_assignment_geometry(&candidate).is_ok());
    }

    #[test]
    fn first_true_decrement_geometry_binds_eager_operands_and_lookup() {
        use super::super::plan::Publication;
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("compute").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let mut candidate = plan::lower(&fixture, &contract).unwrap();
        let shape = structure(&candidate).unwrap();
        let function = candidate.executable.function(root).unwrap();
        let next = &candidate.operations[shape.next_let];
        let Terminator::Branch { then_target, .. } = function.block(next.block).terminator() else {
            panic!("expected inner branch");
        };
        let Terminator::Goto { target } = function.block(*then_target).terminator() else {
            panic!("expected true-arm goto");
        };
        let assignment = operation(&candidate, root, *target, 0, PlanRole::Statement).unwrap();
        let binary = candidate.operations[assignment].children[0];
        let operands = candidate.operations[binary].children.clone();
        let [left, right] = operands.as_slice() else { panic!("expected binary operands"); };
        let book = first_true_decrement_geometry(&candidate).unwrap();
        assert_eq!(book.rows().len(), 35);
        assert_eq!(book.rows()[31..].iter().map(|row| (row.operation, row.publication))
            .collect::<Vec<_>>(), vec![(*left, Publication::Value), (*right, Publication::Value),
                (binary, Publication::Value), (assignment, Publication::LookupOnly)]);
        assert!(book.rows()[31..].iter().all(|row|
            row.succeeded && row.current_bytes == 1_264 && row.prospective_bytes == 1_264));
        candidate.operations[binary].children.swap(0, 1);
        assert!(first_true_decrement_geometry(&candidate).is_err());
        candidate.operations[binary].children = operands;
        assert!(first_true_decrement_geometry(&candidate).is_ok());
    }

    #[test]
    fn compute_branch_proposals_bind_condition_edges_and_successors() {
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("compute").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let mut candidate = plan::lower(&fixture, &contract).unwrap();
        let proposals = branch_operation_proposals(&candidate).unwrap();
        assert_ne!(proposals[0].operation, proposals[1].operation);
        for proposal in proposals {
            assert_eq!(proposal.operand.operation as usize, proposal.condition);
            assert_eq!(proposal.true_successor.selected_target, Some(proposal.if_true.target));
            assert_eq!(proposal.false_successor.selected_target, Some(proposal.if_false.target));
            assert_ne!(proposal.if_true.id, proposal.if_false.id);
            assert!(plan::relationship_matches(&candidate, proposal.true_successor));
            assert!(plan::relationship_matches(&candidate, proposal.false_successor));
        }

        let edge = candidate.edges[0];
        candidate.edges[0].id ^= 1;
        assert!(branch_operation_proposals(&candidate).is_err());
        candidate.edges[0] = edge;
        let relation = candidate.relationships.iter().position(|row| *row == proposals[0].true_successor).unwrap();
        let original = candidate.relationships[relation];
        candidate.relationships[relation].producer_operation ^= 1;
        assert!(branch_operation_proposals(&candidate).is_err());
        candidate.relationships[relation] = original;
        let condition = proposals[0].condition;
        let original_children = candidate.operations[proposals[0].operation].children.clone();
        candidate.operations[proposals[0].operation].children.clear();
        assert!(branch_operation_proposals(&candidate).is_err());
        candidate.operations[proposals[0].operation].children = original_children;
        assert_eq!(branch_operation_proposals(&candidate).unwrap()[0].condition, condition);
    }
}
