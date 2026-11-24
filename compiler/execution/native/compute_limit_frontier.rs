//! Source-bound fixed-limit partitions for the original compute closure.
//!
//! Each resource's running maximum partitions its admissible nonzero limits.
//! A cut can be a first failure only when its prospective value exceeds that
//! maximum. For a multidimensional configuration, the first failure is the
//! earliest of the four corresponding single-resource boundaries.

use super::{
    accounted_compute_cut_ledger::{ComputeCut, CutSite, CUTS},
    accounted_machine_next::NextGate,
    compute_plan,
    plan::{
        CutKind, EventCondition, EventKind, EventOperand, ExitTarget, LimitSuffix, NativePlanV1,
        PlanRole, Publication, TemplateStep,
    },
    validate,
};
use crate::execution::{contract::Contract, ExecutionError, ExecutionLimits};

const OPERATIONS: usize = 40;
const REACHES: usize = 1_675;
const WINDOWS: usize = 1_690;

fn rejected() -> ExecutionError {
    ExecutionError::integrity("N1 original compute fixed-limit frontier")
}

fn dimensions(kind: NextGate) -> (usize, CutKind, u32) {
    match kind {
        NextGate::Fuel => (0, CutKind::Fuel, 4),
        NextGate::CallDepth => (1, CutKind::CallDepth, 5),
        NextGate::ExpressionDepth => (2, CutKind::ExpressionDepth, 6),
        NextGate::Storage => (3, CutKind::LogicalStorage, 7),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Window {
    pub(super) kind: NextGate,
    pub(super) first: u64,
    pub(super) last: u64,
    pub(super) cut: usize,
}

impl Window {
    pub(super) fn limits(self, limit: u64) -> Result<ExecutionLimits, ExecutionError> {
        if !(self.first..=self.last).contains(&limit) {
            return Err(rejected());
        }
        let mut limits = nominal_limits();
        match self.kind {
            NextGate::Fuel => limits.steps = limit,
            NextGate::CallDepth => {
                limits.call_depth = usize::try_from(limit).map_err(|_| rejected())?
            }
            NextGate::ExpressionDepth => {
                limits.expression_depth = usize::try_from(limit).map_err(|_| rejected())?;
            }
            NextGate::Storage => {
                limits.working_storage = usize::try_from(limit).map_err(|_| rejected())?;
            }
        }
        limits.validate()?;
        Ok(limits)
    }
}

fn nominal_limits() -> ExecutionLimits {
    ExecutionLimits {
        steps: REACHES as u64,
        call_depth: 2,
        expression_depth: 2,
        working_storage: 1_328,
        ..ExecutionLimits::default()
    }
}

fn meter_values(limits: ExecutionLimits) -> [u64; 4] {
    [
        limits.steps,
        limits.call_depth as u64,
        limits.expression_depth as u64,
        limits.working_storage as u64,
    ]
}

pub(super) struct Frontier {
    windows: Vec<Window>,
}

impl Frontier {
    pub(super) fn windows(&self) -> &[Window] {
        &self.windows
    }

    fn first_failure(&self, limits: ExecutionLimits) -> Result<Option<usize>, ExecutionError> {
        limits.validate()?;
        let values = meter_values(limits);
        Ok(self.windows.iter().find_map(|row| {
            (row.first..=row.last)
                .contains(&values[dimensions(row.kind).0])
                .then_some(row.cut)
        }))
    }
}

pub(super) fn derive(cuts: &[ComputeCut]) -> Result<Frontier, ExecutionError> {
    if cuts.len() != CUTS {
        return Err(rejected());
    }
    let mut windows = Vec::new();
    windows.try_reserve_exact(WINDOWS).map_err(|_| rejected())?;
    let mut maxima = [1; 4];
    let mut cut_counts = [0; 4];
    let mut window_counts = [0; 4];
    let admitted = meter_values(ExecutionLimits::MAX);
    for (index, cut) in cuts.iter().enumerate() {
        let (dimension, _, _) = dimensions(cut.kind);
        cut_counts[dimension] += 1;
        let first = maxima[dimension];
        if cut.before > cut.prospective || cut.prospective > admitted[dimension] {
            return Err(rejected());
        }
        if cut.prospective > first {
            if windows.len() == WINDOWS {
                return Err(rejected());
            }
            windows.push(Window {
                kind: cut.kind,
                first,
                last: cut.prospective - 1,
                cut: index,
            });
            maxima[dimension] = cut.prospective;
            window_counts[dimension] += 1;
        }
    }
    if maxima != [1_675, 2, 2, 1_328]
        || cut_counts != [1_675, 66, 1_092, 1_425]
        || window_counts != [1_674, 1, 1, 14]
    {
        return Err(rejected());
    }
    let frontier = Frontier { windows };
    for row in frontier
        .windows
        .iter()
        .filter(|row| row.kind != NextGate::Fuel)
    {
        for cap in [row.first, row.last] {
            if frontier.first_failure(row.limits(cap)?)? != Some(row.cut) {
                return Err(rejected());
            }
        }
    }
    if frontier.first_failure(ExecutionLimits::MAX)?.is_some() {
        return Err(rejected());
    }
    Ok(frontier)
}

fn meter_operands(kind: CutKind) -> (u64, u32, EventOperand, EventOperand) {
    use EventOperand::*;
    match kind {
        CutKind::Fuel => (1, 4, CurrentFuel, AttemptedFuel),
        CutKind::CallDepth => (2, 5, PriorCallDepth, CallDepth),
        CutKind::ExpressionDepth => (3, 6, PriorExpressionDepth, ExpressionDepth),
        CutKind::LogicalStorage => (4, 7, CurrentStorage, AttemptedStorage),
    }
}

fn root_failure_row(
    kind: EventKind,
    activation: EventOperand,
    subject: EventOperand,
    payload0: EventOperand,
    payload1: EventOperand,
    success_target: ExitTarget,
) -> TemplateStep {
    TemplateStep {
        kind,
        condition: EventCondition::OnFailure,
        cut: None,
        child: None,
        suspension_reason: None,
        completion: None,
        source_slot: None,
        destination_slot: None,
        transfer: None,
        slot_action: None,
        mask_before: 0,
        mask_after: 0,
        activation,
        subject,
        payload0,
        payload1,
        growth_component: None,
        success_target,
        failure_target: ExitTarget::LimitUnwind,
        detail: 0,
    }
}

pub(super) fn install_root_suffixes(plan: &mut NativePlanV1<'_>) -> Result<(), ExecutionError> {
    use EventKind::{ActivationLeave, LimitStop, Terminal};
    use EventOperand::{ActivationId, Constant, CurrentFuel, Pack32, StorageHighWater};
    let operation = compute_plan::structure(plan)
        .map_err(|_| rejected())?
        .root_entry;
    let source = plan.operations.get(operation).ok_or_else(rejected)?;
    if source.role != PlanRole::Entry
        || source.function != plan.root
        || plan
            .limit_suffixes
            .iter()
            .any(|suffix| suffix.operation == operation)
    {
        return Err(rejected());
    }
    validate::compute_root_entry_shape(plan)?;
    let root_sites = [
        (0, CutKind::Fuel, None),
        (2, CutKind::CallDepth, None),
        (3, CutKind::LogicalStorage, Some(0)),
        (5, CutKind::LogicalStorage, Some(1)),
    ];
    plan.limit_suffixes
        .try_reserve_exact(root_sites.len())
        .map_err(|_| rejected())?;
    for (index, cut, storage_ordinal) in root_sites {
        let (tag, primary, before, after) = meter_operands(cut);
        let entered = storage_ordinal == Some(1);
        let activation = if entered { ActivationId } else { Constant(0) };
        let mut steps = Vec::new();
        steps
            .try_reserve_exact(if entered { 3 } else { 2 })
            .map_err(|_| rejected())?;
        let mut stop = root_failure_row(
            LimitStop,
            activation.clone(),
            Constant(tag),
            before,
            after,
            ExitTarget::Continue(1),
        );
        stop.cut = Some(cut);
        steps.push(stop);
        if entered {
            let none = u64::from(u32::MAX);
            steps.push(root_failure_row(
                ActivationLeave,
                Constant(0),
                ActivationId,
                Pack32(
                    Box::new(Constant(operation as u64)),
                    Box::new(Constant(none)),
                ),
                Pack32(Box::new(Constant(none)), Box::new(Constant(3))),
                ExitTarget::Continue(2),
            ));
        }
        steps.push(root_failure_row(
            Terminal,
            activation,
            Constant(u64::from(primary)),
            CurrentFuel,
            StorageHighWater,
            ExitTarget::LimitUnwind,
        ));
        plan.limit_suffixes.push(LimitSuffix {
            operation,
            cut,
            cut_template_index: index,
            storage_ordinal,
            primary,
            steps,
        });
    }
    Ok(())
}

#[derive(Clone, Copy, Default)]
struct Visit {
    operation: usize,
    occurrence: u32,
    next_template: usize,
    storage_ordinal: u16,
    queue_growth_remaining: u16,
}

fn next_cut(template: &[TemplateStep], visit: &mut Visit) -> Option<usize> {
    for (index, row) in template.iter().enumerate().skip(visit.next_template) {
        if row.kind != EventKind::Cut {
            continue;
        }
        if row.condition == EventCondition::OnGrowth {
            if visit.queue_growth_remaining == 0 {
                continue;
            }
            visit.queue_growth_remaining -= 1;
        }
        visit.next_template = index + 1;
        return Some(index);
    }
    None
}

fn geometry_site(publication: Publication, role: PlanRole, ordinal: u16) -> CutSite {
    match publication {
        Publication::Frame => CutSite::Frame,
        Publication::Task => CutSite::Queue,
        Publication::FrameSlot if ordinal == 0 => CutSite::LocalLookup,
        Publication::FrameSlot => CutSite::LocalPublication,
        Publication::RecordField | Publication::PublicField => CutSite::RecordFields,
        Publication::Value if role == PlanRole::Terminator => CutSite::ReturnPublication,
        Publication::Value => CutSite::ValuePublication,
        Publication::LookupOnly if role == PlanRole::Expression => CutSite::MoveLookup,
        Publication::LookupOnly => CutSite::FieldLookup,
    }
}

fn bind_cuts(plan: &NativePlanV1<'_>, cuts: &[ComputeCut]) -> Result<(), ExecutionError> {
    let geometry = compute_plan::nominal_complete_geometry(plan).map_err(|_| rejected())?;
    if plan.geometry != geometry.rows() || geometry.rows().len() != 1_425 {
        return Err(rejected());
    }
    let mut storage = geometry.rows().iter();
    let mut growth_by_operation = [0u16; OPERATIONS];
    for row in geometry
        .rows()
        .iter()
        .filter(|row| row.publication == Publication::Task)
    {
        if row.occurrence != 1 || row.components.len() != 1 || !row.components[0].grows {
            return Err(rejected());
        }
        let growth = growth_by_operation
            .get_mut(row.operation)
            .ok_or_else(rejected)?;
        *growth = growth.checked_add(1).ok_or_else(rejected)?;
    }
    if growth_by_operation.iter().sum::<u16>() != 6 {
        return Err(rejected());
    }
    let mut counts = [0u32; OPERATIONS];
    let mut visits = [Visit::default(); REACHES];
    let mut reaches = 0;
    let mut reachable = 0;
    let mut maxima = [1; 4];
    for cut in cuts {
        let operation = usize::try_from(cut.operation).map_err(|_| rejected())?;
        let absolute_visit = usize::try_from(cut.occurrence).map_err(|_| rejected())?;
        let (dimension, kind, primary) = dimensions(cut.kind);
        let owner = plan.operations.get(operation).ok_or_else(rejected)?;
        if kind == CutKind::Fuel {
            if absolute_visit != reaches
                || cut.site != CutSite::Charge
                || cut.before != reaches as u64
                || cut.prospective != cut.before + 1
            {
                return Err(rejected());
            }
            let count = counts.get_mut(operation).ok_or_else(rejected)?;
            *count += 1;
            *visits.get_mut(reaches).ok_or_else(rejected)? = Visit {
                operation,
                occurrence: *count,
                queue_growth_remaining: growth_by_operation[operation],
                ..Visit::default()
            };
            reaches += 1;
        } else if absolute_visit >= reaches {
            return Err(rejected());
        }
        let visit = visits.get_mut(absolute_visit).ok_or_else(rejected)?;
        if visit.operation != operation {
            return Err(rejected());
        }
        let facts = plan
            .operation_facts_at(operation, visit.occurrence)
            .ok_or_else(rejected)?;
        let template_index = next_cut(&facts.template, visit).ok_or_else(rejected)?;
        let row = &facts.template[template_index];
        let (tag, _, before, after) = meter_operands(kind);
        if row.cut != Some(kind)
            || row.subject != EventOperand::Constant(tag)
            || (row.payload0.clone(), row.payload1.clone()) != (before, after)
        {
            return Err(rejected());
        }
        let suffix = plan
            .operation_limit_suffix_at(operation, visit.occurrence, template_index)
            .ok_or_else(rejected)?;
        let ordinal = (kind == CutKind::LogicalStorage).then_some(visit.storage_ordinal);
        let has_optional_storage = facts.template[..template_index].iter().any(|step| {
            step.cut == Some(CutKind::LogicalStorage) && step.condition == EventCondition::OnGrowth
        });
        if suffix.operation != operation
            || suffix.cut != kind
            || suffix.cut_template_index != template_index
            || suffix.primary != primary
            || suffix.storage_ordinal != ordinal
                && !(suffix.storage_ordinal.is_none() && has_optional_storage)
        {
            return Err(rejected());
        }
        if kind == CutKind::LogicalStorage {
            let source = storage.next().ok_or_else(rejected)?;
            if (
                source.operation,
                source.occurrence,
                source.cut_ordinal,
                source.current_bytes,
                source.prospective_bytes,
            ) != (
                operation,
                visit.occurrence,
                visit.storage_ordinal,
                cut.before,
                cut.prospective,
            ) || geometry_site(source.publication, owner.role, visit.storage_ordinal) != cut.site
                || row.growth_component != (source.publication == Publication::Task).then_some(0)
                || !source.succeeded
            {
                return Err(rejected());
            }
            visit.storage_ordinal += 1;
        }
        if cut.prospective > maxima[dimension] {
            maxima[dimension] = cut.prospective;
            reachable += 1;
        }
    }
    if reaches != REACHES || reachable != WINDOWS || storage.next().is_some() {
        return Err(rejected());
    }
    for mut visit in visits {
        let facts = plan
            .operation_facts_at(visit.operation, visit.occurrence)
            .ok_or_else(rejected)?;
        if next_cut(&facts.template, &mut visit).is_some() || visit.queue_growth_remaining != 0 {
            return Err(rejected());
        }
    }
    Ok(())
}

fn check_local_coverage(plan: &NativePlanV1<'_>) -> Result<(), ExecutionError> {
    let shape = compute_plan::structure(plan).map_err(|_| rejected())?;
    let mut ordinary = 0;
    for operation in 0..plan.operations.len() {
        let qualified = operation == shape.next_let;
        let variants = if qualified { 1..=2 } else { 1..=1 };
        for occurrence in variants {
            let facts = plan
                .operation_facts_at(operation, occurrence)
                .ok_or_else(rejected)?;
            for (index, row) in facts.template.iter().enumerate() {
                let suffix = plan.operation_limit_suffix_at(operation, occurrence, index);
                match (row.cut, suffix) {
                    (None, None) if row.kind != EventKind::Cut => (),
                    (Some(cut), Some(suffix)) if row.kind == EventKind::Cut => {
                        if (suffix.operation, suffix.cut_template_index, suffix.cut)
                            != (operation, index, cut)
                        {
                            return Err(rejected());
                        }
                        check_suffix(plan, shape.root_entry, &facts.template, suffix)?;
                        ordinary += usize::from(!qualified);
                    }
                    _ => return Err(rejected()),
                }
            }
        }
    }
    if ordinary != plan.limit_suffixes.len() {
        return Err(rejected());
    }
    Ok(())
}

fn check_suffix(
    plan: &NativePlanV1<'_>,
    root: usize,
    template: &[TemplateStep],
    suffix: &LimitSuffix,
) -> Result<(), ExecutionError> {
    use EventKind::{ActivationLeave, LimitStop, Terminal};
    use EventOperand::{ActivationId, Constant, CurrentFuel, ParentActivationId, StorageHighWater};
    let operation = plan.operations.get(suffix.operation).ok_or_else(rejected)?;
    let has_entered = if operation.role == PlanRole::Entry {
        let activation_enter = template
            .iter()
            .position(|row| row.kind == EventKind::ActivationEnter)
            .ok_or_else(rejected)?;
        suffix.cut_template_index > activation_enter
    } else {
        true
    };
    let in_root = operation.function == plan.root;
    let (activation, leaves) = match (suffix.operation == root, in_root, has_entered) {
        (true, true, false) => (Constant(0), 0),
        (_, true, true) => (ActivationId, 1),
        (false, false, false) => (ParentActivationId, 1),
        (false, false, true) => (ActivationId, 2),
        _ => return Err(rejected()),
    };
    let [first, middle @ .., last] = suffix.steps.as_slice() else {
        return Err(rejected());
    };
    let (tag, primary, before, after) = meter_operands(suffix.cut);
    if suffix.primary != primary
        || middle.len() != leaves
        || (
            first.kind,
            first.cut,
            &first.activation,
            &first.subject,
            &first.payload0,
            &first.payload1,
        ) != (
            LimitStop,
            Some(suffix.cut),
            &activation,
            &Constant(tag),
            &before,
            &after,
        )
        || (
            last.kind,
            last.cut,
            &last.activation,
            &last.subject,
            &last.payload0,
            &last.payload1,
        ) != (
            Terminal,
            None,
            &activation,
            &Constant(u64::from(primary)),
            &CurrentFuel,
            &StorageHighWater,
        )
    {
        return Err(rejected());
    }
    for (index, row) in suffix.steps.iter().enumerate() {
        let success = if index + 1 == suffix.steps.len() {
            ExitTarget::LimitUnwind
        } else {
            ExitTarget::Continue(index + 1)
        };
        if row.condition != EventCondition::OnFailure
            || row.success_target != success
            || row.failure_target != ExitTarget::LimitUnwind
            || row.child.is_some()
            || row.suspension_reason.is_some()
            || row.completion.is_some()
            || row.slot_action.is_some()
            || row.transfer.is_some()
            || row.source_slot.is_some()
            || row.destination_slot.is_some()
            || row.growth_component.is_some()
            || row.mask_before != 0
            || row.mask_after != 0
            || row.detail != 0
        {
            return Err(rejected());
        }
    }
    if middle
        .iter()
        .any(|row| row.kind != ActivationLeave || row.cut.is_some())
    {
        return Err(rejected());
    }
    let shape = |row: &EventOperand, low, high| match row {
        EventOperand::Pack32(a, b) => **a == Constant(low) && **b == Constant(high),
        _ => false,
    };
    let absent = u64::from(u32::MAX);
    for (index, leave) in middle.iter().enumerate() {
        let child_leave = leaves == 2 && index == 0;
        let (parent, subject, function) = if child_leave {
            (ParentActivationId, ActivationId, operation.function)
        } else {
            let subject = if in_root {
                ActivationId
            } else {
                ParentActivationId
            };
            (Constant(0), subject, plan.root)
        };
        let mut cursor = suffix.operation;
        let mut ancestor = absent;
        for _ in 0..plan.operations.len() {
            let mut parents = plan
                .relationships
                .iter()
                .filter(|row| row.operation as usize == cursor)
                .map(|row| row.parent_operation);
            let parent = parents.next().ok_or_else(rejected)?;
            if parents.any(|other| other != parent) {
                return Err(rejected());
            }
            if u64::from(parent) == absent {
                break;
            }
            cursor = parent as usize;
            if plan.operations.get(cursor).ok_or_else(rejected)?.function == function {
                ancestor = u64::from(parent);
                break;
            }
        }
        if leave.activation != parent
            || leave.subject != subject
            || !shape(&leave.payload0, suffix.operation as u64, ancestor)
            || !shape(&leave.payload1, absent, 3)
        {
            return Err(rejected());
        }
    }
    Ok(())
}

pub(super) fn check(
    plan: &NativePlanV1<'_>,
    original: &Contract<'_>,
    cuts: &[ComputeCut],
    controls: bool,
) -> Result<(), ExecutionError> {
    validate::structural_approval(plan, original, original.entry())?;
    let frontier = derive(cuts)?;
    check_local_coverage(plan)?;
    bind_cuts(plan, cuts)?;
    if controls {
        let lookup = frontier
            .windows()
            .iter()
            .find(|row| row.kind == NextGate::Storage && row.last == 1_263)
            .ok_or_else(rejected)?;
        let mut swapped = cuts.to_vec();
        swapped[lookup.cut].site = CutSite::LocalPublication;
        if bind_cuts(plan, &swapped) != Err(rejected()) {
            return Err(rejected());
        }
        let nominal = nominal_limits();
        for (limits, first) in [
            (
                ExecutionLimits {
                    call_depth: 1,
                    working_storage: 1_263,
                    ..nominal
                },
                11,
            ),
            (
                ExecutionLimits {
                    expression_depth: 1,
                    working_storage: 1_199,
                    ..nominal
                },
                20,
            ),
            (
                ExecutionLimits {
                    steps: 1,
                    working_storage: 87,
                    ..nominal
                },
                2,
            ),
        ] {
            if frontier.first_failure(limits)? != Some(first) {
                return Err(rejected());
            }
        }
        for limits in [
            ExecutionLimits {
                steps: 0,
                ..nominal
            },
            ExecutionLimits {
                call_depth: 0,
                ..nominal
            },
            ExecutionLimits {
                expression_depth: 0,
                ..nominal
            },
            ExecutionLimits {
                working_storage: 0,
                ..nominal
            },
        ] {
            if !matches!(
                frontier.first_failure(limits),
                Err(ExecutionError {
                    kind: crate::execution::ErrorKind::ConfiguredLimit(_),
                    ..
                })
            ) {
                return Err(rejected());
            }
        }
        eprintln!("compute fixed-limit frontier: 1,690 classes, 1,674 fuel singleton caps, 14 storage intervals, two depth singletons; all 4,258 selected cut indexes and available suffixes linked");
    }
    Ok(())
}
