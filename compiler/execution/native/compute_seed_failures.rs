//! First configured stops on the original compute/seed initialization interval.
//!
//! The stopped Sessions expose actual tasks, cuts and retained frames/local
//! state. They do not materialize the corresponding EV2 limit suffix.

use super::*;
use crate::execution::{
    machine::conformance::n1::ObservedActivation,
    native::{
        compute_plan,
        plan::{self, GeometryCut, Publication},
    },
};

struct SourcePath {
    root: Owner,
    binding: Owner,
    call: Owner,
    entry: Owner,
    ret: Owner,
    record: Owner,
    children: [Owner; 2],
    next: Owner,
    place: Place,
    value: FinalSlotValue,
    written_values: [Option<ObservedOperand>; 2],
}

impl SourcePath {
    fn derive(original: &Original<'_, '_, '_>) -> Result<Self, ExecutionError> {
        let retained = original.admitted.contract();
        let executable = retained.executable;
        let compute = retained.entry();
        let function = executable.function(compute)?;
        let source = original.body(compute, function.entry())?;
        let [Statement::Let {
            local, initializer, ..
        }] = source.statements()
        else {
            return Err(mismatch());
        };
        let ExprKind::Call {
            function: callee,
            arguments,
        } = &initializer.kind
        else {
            return Err(mismatch());
        };
        let ExprType::Record(record_id) = initializer.ty else {
            return Err(mismatch());
        };
        let declaration = executable.function(*callee)?;
        let body = original.body(*callee, declaration.entry())?;
        let Terminator::Return { value } = body.terminator() else {
            return Err(mismatch());
        };
        let ExprKind::RecordConstruct { record, fields } = &value.kind else {
            return Err(mismatch());
        };
        let [first, second] = fields.as_slice() else {
            return Err(mismatch());
        };
        let (ExprKind::FormedRangeLiteral(left), ExprKind::FormedRangeLiteral(x)) =
            (&first.value.kind, &second.value.kind)
        else {
            return Err(mismatch());
        };
        let (ExprType::Range(left_type), ExprType::Range(x_type)) =
            (first.value.ty, second.value.ty)
        else {
            return Err(mismatch());
        };
        if executable.entry("seed")? != *callee
            || record_id != *record
            || !arguments.is_empty()
            || !body.statements().is_empty()
            || !matches!(source.terminator(), Terminator::Goto { .. })
        {
            return Err(mismatch());
        }

        let source_site = |at, block, statement, role, occurrence| {
            original.work(retained.sites().len())?;
            let site = retained
                .sites()
                .iter()
                .find(|site| {
                    (site.function, site.block, site.statement, site.role)
                        == (at, block, statement, role)
                })
                .ok_or_else(mismatch)?;
            original.site(*site, occurrence)
        };
        let expression = |expression, occurrence| {
            let ordinal = original.expression_ordinal(expression)?;
            original.site(original.ordinal(ordinal)?, occurrence)
        };
        let seed_path = Self {
            root: original.entry(compute, 0)?,
            binding: source_site(compute, function.entry(), 0, Role::Statement, 1)?,
            call: expression(initializer, 2)?,
            entry: original.entry(*callee, 3)?,
            ret: source_site(*callee, declaration.entry(), 0, Role::Terminator, 4)?,
            record: expression(value, 5)?,
            children: [expression(&first.value, 6)?, expression(&second.value, 7)?],
            next: source_site(compute, function.entry(), 1, Role::Terminator, 8)?,
            place: Place::Local(*local),
            value: FinalSlotValue::State(record_id, *x, *left),
            written_values: [
                Some(ObservedOperand::Range(left_type, *left)),
                Some(ObservedOperand::Range(x_type, *x)),
            ],
        };
        // Check both canonical fields before converting written order to the
        // fixed x/left register order used by the final-slot projection.
        if (first.field.0, second.field.0) != (1, 0) {
            return Err(mismatch());
        }
        Ok(seed_path)
    }

    fn reached(&self) -> [Owner; 9] {
        [
            self.root,
            self.binding,
            self.call,
            self.entry,
            self.ret,
            self.record,
            self.children[0],
            self.children[1],
            self.next,
        ]
    }

    fn storage_sites(&self) -> [(Owner, Publication, CutSite); 15] {
        use CutSite as C;
        use Publication as P;
        [
            (self.root, P::Frame, C::Frame),
            (self.root, P::Task, C::Queue),
            (self.binding, P::FrameSlot, C::LocalLookup),
            (self.binding, P::Task, C::Queue),
            (self.binding, P::Task, C::Queue),
            (self.entry, P::Frame, C::Frame),
            (self.ret, P::Task, C::Queue),
            (self.record, P::Task, C::Queue),
            (self.record, P::Task, C::Queue),
            (self.children[0], P::Value, C::ValuePublication),
            (self.children[1], P::Value, C::ValuePublication),
            (self.record, P::PublicField, C::RecordFields),
            (self.record, P::Value, C::ValuePublication),
            (self.ret, P::Value, C::ReturnPublication),
            (self.binding, P::FrameSlot, C::LocalPublication),
        ]
    }
}

#[derive(Clone, Copy)]
struct Stop {
    owner: Owner,
    kind: NextGate,
    site: CutSite,
    before: u64,
    prospective: u64,
    tag: u32,
}

impl Stop {
    fn matches(self, cut: ComputeCut) -> bool {
        cut == ComputeCut {
            operation: self.owner.operation,
            occurrence: self.owner.occurrence,
            kind: self.kind,
            site: self.site,
            origin: self.owner.origin,
            expression: self.owner.expression,
            before: self.before,
            prospective: self.prospective,
        }
    }
}

struct Probe {
    limits: ExecutionLimits,
    stop: Stop,
}

fn derive_probes(
    source: &SourcePath,
    storage: &[GeometryCut],
    rows: &[ComputeCut],
    unit: u64,
) -> Result<Vec<Probe>, ExecutionError> {
    let last = source.next.occurrence;
    if unit != 1 {
        return Err(mismatch());
    }
    let geometry_cap = storage
        .iter()
        .map(|cut| cut.prospective_bytes)
        .max()
        .ok_or_else(mismatch)?;
    let limits = ExecutionLimits {
        steps: u64::from(last),
        call_depth: 2,
        expression_depth: 2,
        working_storage: usize::try_from(geometry_cap).map_err(|_| mismatch())?,
        ..ExecutionLimits::default()
    };
    let mut probes = Vec::new();
    probes.try_reserve_exact(22).map_err(|_| mismatch())?;
    for owner in source.reached().into_iter().skip(1) {
        let fuel = u64::from(owner.occurrence);
        probes.push(Probe {
            limits: ExecutionLimits {
                steps: fuel,
                ..limits
            },
            stop: Stop {
                owner,
                kind: NextGate::Fuel,
                site: CutSite::Charge,
                before: fuel,
                prospective: fuel + unit,
                tag: 4,
            },
        });
    }
    for (owner, kind, tag, limits) in [
        (
            source.entry,
            NextGate::CallDepth,
            5,
            ExecutionLimits {
                call_depth: 1,
                ..limits
            },
        ),
        (
            source.children[0],
            NextGate::ExpressionDepth,
            6,
            ExecutionLimits {
                expression_depth: 1,
                ..limits
            },
        ),
    ] {
        probes.push(Probe {
            limits,
            stop: Stop {
                owner,
                kind,
                site: CutSite::Depth,
                before: 1,
                prospective: 2,
                tag,
            },
        });
    }

    let sites = source.storage_sites();
    if storage.len() != sites.len() {
        return Err(mismatch());
    }
    let diagnostic = rows.iter().filter(|row| row.kind == NextGate::Storage);
    let mut high = 0;
    for ((cut, (owner, publication, site)), diagnostic) in storage.iter().zip(sites).zip(diagnostic)
    {
        let stop = Stop {
            owner,
            kind: NextGate::Storage,
            site,
            before: cut.current_bytes,
            prospective: cut.prospective_bytes,
            tag: 7,
        };
        if usize::try_from(owner.operation).ok() != Some(cut.operation)
            || cut.publication != publication
            || !stop.matches(*diagnostic)
        {
            return Err(mismatch());
        }
        if stop.prospective > high {
            high = stop.prospective;
            probes.push(Probe {
                limits: ExecutionLimits {
                    working_storage: usize::try_from(high - 1).map_err(|_| mismatch())?,
                    ..limits
                },
                stop,
            });
        }
    }
    // Four operations/phases request 1,200. At a fixed 1,199 limit only
    // the first request can fail, before a built record or return exists.
    let [fields, record, ret, binding] = &storage[11..] else {
        return Err(mismatch());
    };
    if probes.len() != 22
        || high != 1_200
        || [fields, record, ret, binding]
            .iter()
            .any(|cut| (cut.current_bytes, cut.prospective_bytes) != (1_152, 1_200))
        || probes.last().map(|probe| probe.stop.site) != Some(CutSite::RecordFields)
    {
        return Err(mismatch());
    }
    Ok(probes)
}

fn reject_projection_substitution(
    original: &Original<'_, '_, '_>,
    rows: Ledger<'_>,
    source: &SourcePath,
    limits: ExecutionLimits,
    projection: Projection<'_>,
    failed: usize,
    enqueues: &[ObservedEnqueue],
    owners: &[Owner],
    budget: &mut ProjectionBudget,
) -> Result<(), ExecutionError> {
    let mut altered = budget.buffer(projection.cuts.len() + 1)?;
    let mut altered_owners = budget.buffer(projection.tasks.len())?;
    altered.extend_from_slice(projection.cuts);
    let cut = altered
        .iter_mut()
        .find(|cut| cut.record_index == failed)
        .ok_or_else(mismatch)?;
    // Keep the same 1152→1200 operands and substitute the later Let's
    // source lanes. Unlike numeric storage matching, this must reject.
    cut.origin = source.binding.origin.span;
    cut.origin_tag = tag(source.binding.origin.kind)?;
    cut.expression = None;
    if reconcile(
        original,
        rows,
        Projection {
            cuts: &altered,
            ..projection
        },
        limits,
        &mut altered_owners,
    )
    .err()
        != Some(mismatch())
    {
        return Err(mismatch());
    }
    altered.clear();
    altered.extend_from_slice(projection.cuts);
    let mut final_row = altered.pop().ok_or_else(mismatch)?;
    if final_row.kind != ObservedCutKind::Final
        || reconcile(
            original,
            rows,
            Projection {
                cuts: &altered,
                ..projection
            },
            limits,
            &mut altered_owners,
        )
        .err()
            != Some(mismatch())
    {
        return Err(mismatch());
    }
    altered.push(final_row);
    final_row.record_index = final_row.record_index.checked_add(1).ok_or_else(mismatch)?;
    altered.push(final_row);
    if reconcile(
        original,
        rows,
        Projection {
            cuts: &altered,
            ..projection
        },
        limits,
        &mut altered_owners,
    )
    .err()
        != Some(mismatch())
    {
        return Err(mismatch());
    }

    let mut pushes = budget.buffer(enqueues.len())?;
    pushes.extend_from_slice(enqueues);
    let final_task = projection.tasks.last().ok_or_else(mismatch)?;
    let enqueue = pushes
        .iter_mut()
        .find(|push| push.record_index == final_task.enqueued_record)
        .ok_or_else(mismatch)?;
    enqueue.enqueued_by_task_record =
        Some(projection.tasks.first().ok_or_else(mismatch)?.record_index);
    if queue_custody::validate(
        original,
        projection.cuts,
        projection.tasks,
        owners,
        &pushes,
        Some(failed),
    ) != Err(queue_custody::invalid())
    {
        return Err(mismatch());
    }
    Ok(())
}

fn check_retained_frames(
    source: &SourcePath,
    successful_cuts: &[ComputeCut],
    activations: &[ObservedActivation],
    terminal: &ObservedTerminal<'_, '_, '_, '_>,
    completed: bool,
) -> Result<(), ExecutionError> {
    let entered = |owner: Owner| {
        successful_cuts.iter().any(|cut| {
            cut.operation == owner.operation
                && cut.kind == NextGate::Storage
                && cut.site == CutSite::Frame
        })
    };
    let root = entered(source.root);
    let seed = entered(source.entry);
    let live = usize::from(root) + usize::from(seed && !completed);
    if activations.len() != usize::from(root) + usize::from(seed)
        || terminal.final_cut.frame_count != live
    {
        return Err(mismatch());
    }
    let [root, rest @ ..] = activations else {
        return Ok(());
    };
    if Source::Entry(root.function) != source.root.source
        || (root.raw_frame, root.parent_frame, root.final_depth) != (0, None, Some(1))
    {
        return Err(mismatch());
    }
    if let [seed] = rest {
        if Source::Entry(seed.function) != source.entry.source
            || seed.raw_frame == root.raw_frame
            || seed.parent_frame != Some(root.raw_frame)
            || seed.first_record <= root.first_record
            || seed.final_depth != (!completed).then_some(2)
        {
            return Err(mismatch());
        }
    }
    Ok(())
}

pub(super) fn check(
    original: &Original<'_, '_, '_>,
    expected: &[ComputeCut],
    nominal_case: Case,
    controls: bool,
) -> Result<(), ExecutionError> {
    let attempt = original.admitted.attempt();
    let work_before = attempt.remaining().0;
    let source = SourcePath::derive(original)?;
    let retained = original.admitted.contract();
    let plan = plan::lower(original.admitted.attempt().fixture(), retained)?;
    let geometry = compute_plan::seed_initialization_geometry(&plan).map_err(|_| mismatch())?;
    let probes = derive_probes(
        &source,
        geometry.rows(),
        expected,
        retained.schema().fuel_unit(),
    )?;
    let fit = interpreter_capture_fit::advice(original.admitted, nominal_case)?;
    let compare = fit.comparison();
    let issuer = NonceIssuer::new(probes.len()).map_err(|_| mismatch())?;
    let ledger = Ledger::Compute(expected);
    for Probe { limits, stop } in probes {
        let issued = issuer.issue_synthetic().map_err(|_| mismatch())?;
        let nonce = issued.value();
        let guard =
            SyntheticCaptureGuard::arm_synthetic(issued, compare.work).map_err(|_| mismatch())?;
        let mut session = Session::new(retained, limits, fit.observation())?;
        let _ = session.advance();
        let bound = guard
            .validate(&session, retained, nonce, compare)
            .map_err(|_| mismatch())?;
        let mut budget = ProjectionBudget {
            work: compare.work,
            storage: compare.storage,
        };
        budget.charge(bound.resources())?;
        let cuts = bound
            .project_cuts(fit.maximum_cuts(), budget.work, budget.storage)
            .map_err(|_| mismatch())?;
        budget.charge(cuts.resources())?;
        let tasks = bound
            .project_tasks(fit.maximum_tasks(), budget.work, budget.storage)
            .map_err(|_| mismatch())?;
        budget.charge(tasks.resources())?;
        let publications = bound
            .project_publications(PUBLICATIONS, budget.work, budget.storage)
            .map_err(|_| mismatch())?;
        budget.charge(publications.resources())?;
        let projection = Projection {
            cuts: cuts.rows(),
            tasks: tasks.rows(),
            publications: publications.rows(),
        };
        let mut owners = budget.buffer(tasks.rows().len())?;
        let prefix = reconcile(original, ledger, projection, limits, &mut owners)?;
        let (failed, failure_tag) = prefix.failure.ok_or_else(mismatch)?;
        let index = prefix.semantic_cuts.checked_sub(1).ok_or_else(mismatch)?;
        if failure_tag != stop.tag || !expected.get(index).is_some_and(|row| stop.matches(*row)) {
            return Err(mismatch());
        }
        if let Some(owner) = owners.last() {
            if *owner != stop.owner {
                return Err(mismatch());
            }
        } else if stop.owner != source.root {
            return Err(mismatch());
        }
        let enqueues = bound
            .project_enqueues(fit.maximum_tasks(), budget.work, budget.storage)
            .map_err(|_| mismatch())?;
        budget.charge(enqueues.resources())?;
        budget.charge((0, queue_custody::SCRATCH_BYTES))?;
        queue_custody::validate(
            original,
            projection.cuts,
            projection.tasks,
            &owners,
            enqueues.rows(),
            Some(failed),
        )?;
        let terminal = bound
            .project_terminal(fit.maximum_cuts(), budget.work, budget.storage)
            .map_err(|_| mismatch())?;
        budget.charge((terminal.work, terminal.storage))?;
        if terminal.primary_tag != stop.tag
            || terminal.failed_cut.map(|row| row.record_index) != Some(failed)
            || terminal.final_cut.fuel_observed != prefix.fuel
            || !terminal.final_cut.terminal
            || u64::try_from(terminal.attempted_storage_high).ok() != Some(prefix.storage_high)
            || (stop.kind == NextGate::Storage
                && u64::try_from(terminal.final_cut.actual_storage).ok() != Some(stop.before))
            || projection
                .publications
                .iter()
                .any(|row| row.pending_record > failed)
        {
            return Err(mismatch());
        }
        let completed = stop.owner == source.next;
        let activations = bound
            .project_activations(2, budget.work, budget.storage)
            .map_err(|_| mismatch())?;
        budget.charge(activations.resources())?;
        check_retained_frames(
            &source,
            &expected[..index],
            activations.rows(),
            &terminal,
            completed,
        )?;
        let slots = bound
            .project_final_slots(1, budget.work, budget.storage)
            .map_err(|_| mismatch())?;
        budget.charge(slots.resources())?;
        match slots.rows() {
            [slot]
                if slot.frame == 0
                    && slot.place == source.place
                    && (slot.state, slot.value)
                        == if completed {
                            (1, source.value)
                        } else {
                            (0, FinalSlotValue::None)
                        } => {}
            [] if !completed && index <= 5 => {}
            _ => return Err(mismatch()),
        }
        if stop.site == CutSite::RecordFields {
            let record = tasks.rows().last().ok_or_else(mismatch)?;
            if !matches!(record.kind, ObservedTaskKind::Record { .. })
                || record.top_operands != source.written_values
                || terminal.final_cut.frame_count != 2
                || terminal.final_cut.value_count != 2
                || terminal.successful_call_depth_max != 2
                || terminal.successful_expression_depth_max != 2
            {
                return Err(mismatch());
            }
        }
        if (stop.kind == NextGate::CallDepth && terminal.successful_call_depth_max != 1)
            || (stop.kind == NextGate::ExpressionDepth
                && terminal.successful_expression_depth_max != 1)
            || (completed
                && (terminal.final_cut.frame_count != 1 || terminal.final_cut.value_count != 0))
        {
            return Err(mismatch());
        }
        if controls && stop.site == CutSite::RecordFields {
            reject_projection_substitution(
                original,
                ledger,
                &source,
                limits,
                projection,
                failed,
                enqueues.rows(),
                &owners,
                &mut budget,
            )?;
        }
        if controls {
            eprintln!(
                "seed custody ordinary: {:?} {:?} operation {} {} -> {}, retained {} bytes / {} frames; local bound: {completed}",
                stop.kind, stop.site, stop.owner.operation, stop.before, stop.prospective,
                terminal.final_cut.actual_storage, terminal.final_cut.frame_count,
            );
        }
    }
    if controls {
        let work = work_before
            .checked_sub(attempt.remaining().0)
            .ok_or_else(mismatch)?;
        eprintln!(
            "seed custody ordinary: first-stop validation charged {work} construction-work units"
        );
    }
    Ok(())
}
