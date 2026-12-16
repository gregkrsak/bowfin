//! Relate the frozen short-circuit cut schedule to actual interpreter evidence.
//! This partial projection cannot seal a complete N1 execution view.
use super::super::{
    machine::conformance::{
        n1::{
            ObservedCut, ObservedCutKind, ObservedEnqueue, ObservedOperand, ObservedPrimary,
            ObservedTask, ObservedTaskKind, ObservedValue, SyntheticBoundCapture,
            SyntheticCaptureGuard,
        },
        ComparisonLimits, Incomplete, Limits, Session,
    },
    ExecutionError, ExecutionLimits, RuntimeValue,
};
use super::{
    accounted_machine_next::NextGate,
    accounted_short_cut_ledger::{expected, ShortCut, ShortCutSite},
    admit::{admit_accounted, AdmittedAttempt},
    carrier::NonceIssuer,
    fixture::{Fixture, Request},
};
use crate::{
    hir::{BinaryOp, ExprKind},
    mir::{BasicBlockId, OriginKind, Terminator},
};

fn incomplete() -> ExecutionError {
    ExecutionError::integrity("N1 short interpreter cut evidence")
}

fn tag(kind: OriginKind) -> Result<u32, Incomplete> {
    match kind {
        OriginKind::FunctionBoundary => Ok(1),
        OriginKind::Statement => Ok(2),
        OriginKind::If => Ok(3),
        OriginKind::While => Ok(4),
        _ => Err(Incomplete::UncoveredState),
    }
}

impl ShortCutSite {
    fn machine_task(self) -> Option<usize> {
        use ShortCutSite::*;
        match self {
            EntryFuel | EntryDepth | FrameReserve | RootDriveGrowth => None,
            ReturnFuel | ReturnOperandGrowth => Some(0),
            AndFuel | AndDepth | AndLeftGrowth => Some(1),
            LeftFuel | LeftDepth | LeftPublication => Some(2),
            AndPublication => Some(3),
            ReturnPublication => Some(4),
        }
    }

    fn inventory(self) -> (usize, usize) {
        // Live frames and queued tasks after any selected task was popped.
        // None of the short path's semantic cuts retains a stack operand.
        use ShortCutSite::*;
        match self {
            EntryFuel | EntryDepth | FrameReserve => (0, 0),
            RootDriveGrowth | ReturnFuel | ReturnPublication => (1, 0),
            ReturnOperandGrowth | AndFuel | AndDepth | AndPublication => (1, 1),
            AndLeftGrowth | LeftFuel | LeftDepth | LeftPublication => (1, 2),
        }
    }

    fn publishes(self) -> bool {
        matches!(
            self,
            Self::LeftPublication | Self::AndPublication | Self::ReturnPublication
        )
    }
}

fn check_tasks(
    admitted: &AdmittedAttempt<'_, '_>,
    tasks: &[ObservedTask],
    expected: &[ShortCut; 14],
) -> Result<BasicBlockId, ExecutionError> {
    let contract = admitted.contract();
    let root = contract.entry();
    let attempt = admitted.attempt();
    let function = contract
        .executable
        .function_with_work(root, || attempt.work(1))?;
    let block = function.entry();
    let Terminator::Return { value } = function.block(block).terminator() else {
        return Err(incomplete());
    };
    let ExprKind::Binary {
        op: BinaryOp::And,
        right,
        ..
    } = &value.kind
    else {
        return Err(incomplete());
    };
    let mut right_id = None;
    for &(expression, ordinal) in contract.expressions() {
        attempt.work(1)?;
        if std::ptr::eq(expression, &**right) && right_id.replace(ordinal).is_some() {
            return Err(incomplete());
        }
    }
    let kinds = [
        ObservedTaskKind::Drive,
        ObservedTaskKind::Eval {
            expression: expected[6].owner.contract_site.ok_or_else(incomplete)?,
            depth: 1,
        },
        ObservedTaskKind::Eval {
            expression: expected[9].owner.contract_site.ok_or_else(incomplete)?,
            depth: 2,
        },
        ObservedTaskKind::ShortCircuit {
            operation: BinaryOp::And,
            right_expression: right_id.ok_or_else(incomplete)?,
            depth: 2,
        },
        ObservedTaskKind::Return,
    ];
    let origins = [0, 6, 9, 12, 13];
    let enqueuer = [None, Some(0usize), Some(1), Some(1), Some(0)];
    if tasks.len() > kinds.len() {
        return Err(incomplete());
    }
    for (index, task) in tasks.iter().enumerate() {
        attempt.work(1)?;
        let consumes_bool = index >= 3;
        let actual_operands = [None, consumes_bool.then_some(ObservedOperand::Bool(false))];
        let owner = expected[origins[index]].owner;
        let parent = enqueuer[index].map(|n| tasks[n].record_index);
        if task.kind != kinds[index]
            || task.frame != 0
            || task.function != root
            || task.block != block
            || task.statement != 0
            || task.parent_frame.is_some()
            || task.origin_kind != owner.origin_kind
            || task.origin_span != owner.origin
            || task.expression_span != owner.expression
            || task.operand_count != usize::from(consumes_bool)
            || task.top_operands != actual_operands
            || task.enqueued_record >= task.record_index
            || task.enqueued_by_task_record != parent
            || parent.is_some_and(|p| p >= task.enqueued_record)
            || tasks
                .get(index + 1)
                .is_some_and(|next| task.record_index >= next.record_index)
        {
            return Err(incomplete());
        }
    }
    Ok(block)
}

fn check_nominal_enqueues(
    enqueues: &[ObservedEnqueue],
    tasks: &[ObservedTask],
) -> Result<(), Incomplete> {
    let [_, _, _, _, _] = tasks else {
        return Err(Incomplete::InvalidState);
    };
    let [_, _, _, _, _] = enqueues else {
        return Err(Incomplete::InvalidState);
    };
    // Entry pushes Drive, Return pushes its continuation and operand, and
    // And pushes the short-circuit continuation and left Eval. The right
    // expression survives only as metadata in the continuation.
    for (queued, selected) in enqueues
        .iter()
        .zip([0, 4, 1, 3, 2].map(|index| tasks[index]))
    {
        let expected = ObservedEnqueue {
            record_index: selected.enqueued_record,
            enqueued_by_task_record: selected.enqueued_by_task_record,
            frame: selected.frame,
            kind: selected.kind,
            origin_kind: selected.origin_kind,
            origin_span: selected.origin_span,
            expression_span: selected.expression_span,
        };
        if *queued != expected {
            return Err(Incomplete::InvalidState);
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct CutWitness {
    site: ShortCutSite,
    capture_record: usize,
    task_record: Option<usize>,
    succeeded: bool,
}

struct CutInventory {
    rows: [Option<CutWitness>; 14],
    count: usize,
    fuel: u64,
    storage: u64,
    storage_high: u64,
    failure: Option<(usize, u32)>,
}

fn check_cuts(
    expected: &[ShortCut; 14],
    cuts: &[ObservedCut],
    tasks: &[ObservedTask],
    limits: ExecutionLimits,
) -> Result<CutInventory, Incomplete> {
    if cuts.len() < 2
        || cuts[0].kind != ObservedCutKind::Start
        || cuts[cuts.len() - 1].kind != ObservedCutKind::Final
    {
        return Err(Incomplete::InvalidState);
    }
    let mut output = CutInventory {
        rows: [None; 14],
        count: 0,
        fuel: 0,
        storage: 0,
        storage_high: 0,
        failure: None,
    };
    let mut current = None;
    let mut next = 0;
    for (index, cut) in cuts.iter().enumerate() {
        if cut.limits != limits || (index != 0 && cuts[index - 1].record_index >= cut.record_index)
        {
            return Err(Incomplete::InvalidState);
        }
        match cut.kind {
            ObservedCutKind::Start if index == 0 => continue,
            ObservedCutKind::Final if index + 1 == cuts.len() => continue,
            ObservedCutKind::Start | ObservedCutKind::Final => {
                return Err(Incomplete::InvalidState)
            }
            _ => (),
        }
        if let Some(task) = tasks
            .get(next)
            .filter(|task| task.record_index < cut.record_index)
        {
            if current.is_some() {
                return Err(Incomplete::InvalidState);
            }
            current = Some((next, task.record_index));
            next += 1;
        }
        if cut.kind == ObservedCutKind::Transition {
            if current.take().is_none() {
                return Err(Incomplete::InvalidState);
            }
            continue;
        }
        let row = expected.get(output.count).ok_or(Incomplete::InvalidState)?;
        let (frames, queued) = row.site.inventory();
        if output.failure.is_some()
            || row.site.machine_task() != current.map(|(index, _)| index)
            || cut.frame_count != frames
            || cut.task_count != queued
            || cut.value_count != 0
            || cut.terminal
            || cut.fuel_observed != output.fuel
            || cut.actual_storage as u64 != output.storage
            || cut.origin != row.owner.origin
            || cut.origin_tag != tag(row.owner.origin_kind)?
            || cut.expression != row.owner.expression
        {
            return Err(Incomplete::InvalidState);
        }
        let (succeeded, failure) = match (row.kind, cut.kind) {
            (NextGate::Fuel, ObservedCutKind::Fuel) if row.before == output.fuel => {
                (row.prospective <= limits.steps, 4)
            }
            (NextGate::CallDepth, ObservedCutKind::Depth) if row.before == frames as u64 => {
                (row.prospective <= limits.call_depth as u64, 5)
            }
            (NextGate::ExpressionDepth, ObservedCutKind::ExpressionDepth(depth))
                if row.prospective == depth as u64 =>
            {
                (row.prospective <= limits.expression_depth as u64, 6)
            }
            (NextGate::Storage, ObservedCutKind::Storage(bytes))
                if row.before == cut.actual_storage as u64
                    && row.before.checked_add(bytes as u64) == Some(row.prospective) =>
            {
                (row.prospective <= limits.working_storage as u64, 7)
            }
            _ => return Err(Incomplete::InvalidState),
        };
        if succeeded && row.kind == NextGate::Fuel {
            output.fuel = row.prospective;
        }
        if row.kind == NextGate::Storage {
            output.storage_high = output.storage_high.max(row.prospective);
            if succeeded {
                output.storage = row.prospective;
            }
        }
        if !succeeded {
            output.failure = Some((cut.record_index, failure));
        }
        output.rows[output.count] = Some(CutWitness {
            site: row.site,
            capture_record: cut.record_index,
            task_record: current.map(|(_, record)| record),
            succeeded,
        });
        output.count += 1;
    }
    let last = output
        .rows
        .iter()
        .flatten()
        .last()
        .ok_or(Incomplete::InvalidState)?;
    if (output.failure.is_none() && output.count != expected.len())
        || next != tasks.len()
        || current.is_some()
        || last.site.machine_task().map_or(0, |index| index + 1) != tasks.len()
    {
        return Err(Incomplete::InvalidState);
    }
    Ok(output)
}

struct LocalBudget {
    work: usize,
    storage: usize,
}

impl LocalBudget {
    fn charge(&mut self, resources: (usize, usize)) -> Result<(), Incomplete> {
        self.work = self.work.checked_sub(resources.0).ok_or(Incomplete::Work)?;
        self.storage = self
            .storage
            .checked_sub(resources.1)
            .ok_or(Incomplete::UncoveredState)?;
        Ok(())
    }
}

fn check_binding(
    admitted: &AdmittedAttempt<'_, '_>,
    bound: &SyntheticBoundCapture<'_, '_, '_>,
) -> Result<(), Incomplete> {
    // Keep the actual capture tied to the object issued for this attempt.
    if std::ptr::eq(admitted.contract(), bound.contract()) {
        Ok(())
    } else {
        Err(Incomplete::Authority)
    }
}

fn check_bound(
    admitted: &AdmittedAttempt<'_, '_>,
    bound: &SyntheticBoundCapture<'_, '_, '_>,
    requested: ExecutionLimits,
    expected: &[ShortCut; 14],
) -> Result<CheckedShort, ExecutionError> {
    check_binding(admitted, bound).map_err(|_| incomplete())?;
    let attempt = admitted.attempt();
    let compare = bound.comparison_limits();
    let mut budget = LocalBudget {
        work: compare.work,
        storage: compare.storage,
    };
    let take = |resource: Incomplete| match resource {
        Incomplete::Work => ExecutionError::integrity("N1 short interpreter projection work"),
        Incomplete::Records => ExecutionError::integrity("N1 short interpreter projection records"),
        Incomplete::UncoveredState => {
            ExecutionError::integrity("N1 short interpreter projection storage or state")
        }
        _ => incomplete(),
    };
    let result = (|| {
        budget.charge(bound.resources()).map_err(take)?;
        // Start, 14 EV2 cuts, up to five transitions and Final.
        let maximum_cuts = compare.records.min(21);
        let cuts = bound
            .project_cuts(maximum_cuts, budget.work, budget.storage)
            .map_err(take)?;
        budget.charge(cuts.resources()).map_err(take)?;
        let tasks = bound
            .project_tasks(compare.records.min(5), budget.work, budget.storage)
            .map_err(take)?;
        budget.charge(tasks.resources()).map_err(take)?;
        let block = check_tasks(admitted, tasks.rows(), expected)?;
        let publications = bound
            .project_publications(compare.records.min(3), budget.work, budget.storage)
            .map_err(take)?;
        budget.charge(publications.resources()).map_err(take)?;
        budget
            .charge((21 + 5 + 3, std::mem::size_of::<CutInventory>()))
            .map_err(take)?;
        let checked = check_cuts(expected, cuts.rows(), tasks.rows(), requested).map_err(take)?;
        let mut actual = publications.rows().iter();
        for witness in checked
            .rows
            .iter()
            .flatten()
            .filter(|row| row.site.publishes())
        {
            let publication = actual.next().ok_or_else(incomplete)?;
            if publication.frame != 0
                || publication.storage_cut_record != witness.capture_record
                || publication.succeeded != witness.succeeded
                || !witness
                    .task_record
                    .is_some_and(|task| task < publication.pending_record)
                || publication.result_record <= witness.capture_record
            {
                return Err(incomplete());
            }
            let work = bound.projection_index_len();
            budget.charge((work, 0)).map_err(take)?;
            if !matches!(bound.observed_value(publication.pending_record, work).map_err(take)?,
                ObservedValue::Bool(bits) if *bits == 0)
            {
                return Err(incomplete());
            }
        }
        if actual.next().is_some() {
            return Err(incomplete());
        }
        let terminal = bound
            .project_terminal(maximum_cuts, budget.work, budget.storage)
            .map_err(take)?;
        budget
            .charge((terminal.work, terminal.storage))
            .map_err(take)?;
        let (failure, primary) = checked
            .failure
            .map_or((None, 2), |(record, kind)| (Some(record), kind));
        if terminal.primary_tag != primary
            || terminal.failed_cut.map(|cut| cut.record_index) != failure
            || terminal.final_cut.fuel_observed != checked.fuel
            || terminal.final_cut.actual_storage as u64 != checked.storage
            || terminal.attempted_storage_high as u64 != checked.storage_high
        {
            return Err(incomplete());
        }
        if failure.is_none() {
            let enqueues = bound
                .project_enqueues(compare.records.min(5), budget.work, budget.storage)
                .map_err(take)?;
            budget.charge(enqueues.resources()).map_err(take)?;
            budget.charge((5, 0)).map_err(take)?;
            check_nominal_enqueues(enqueues.rows(), tasks.rows()).map_err(take)?;
            let ObservedPrimary::Returned(RuntimeValue::Bool(value)) =
                bound.observed_primary().map_err(take)?
            else {
                return Err(incomplete());
            };
            if terminal.final_frame.is_some() || *value {
                return Err(incomplete());
            }
            return Ok(CheckedShort::Returned(NominalShort {
                value: *value,
                selected_tasks: tasks.rows().len(),
                enqueued_tasks: enqueues.rows().len(),
                cuts: checked.count,
                fuel: terminal.final_cut.fuel_observed,
                final_storage: terminal.final_cut.actual_storage,
                peak_storage: terminal.attempted_storage_high,
                call_depth: terminal.successful_call_depth_max,
                expression_depth: terminal.successful_expression_depth_max,
            }));
        }
        if !terminal.final_frame.is_some_and(|frame| {
            frame.raw_frame == 0
                && frame.function == admitted.contract().entry()
                && frame.block == block
                && frame.statement == 0
                && frame.parent_frame.is_none()
        }) {
            // Each selected frozen stop occurs inside the root frame.
            return Err(incomplete());
        }
        Ok(CheckedShort::Stopped(primary))
    })();
    result.map_err(|error| attempt.fail(error))
}

const NOMINAL_FUEL: u64 = 4;
const CONSTRUCTION_WORK: usize = 100_000;

// The lawful short path has one frame, no frame slots, at most one
// operand and three queued tasks. Twenty-one snapshots use at most
// 21 * (6 + 3 + 7 + 10 * 3) = 966 records. Five pushes, five selections,
// three publications, the slot-transition markers and delivery remain
// below 2,048 even accounting for the test-only origin records. The four
// limited paths are prefixes or the same trace at a lower call depth.
const SHORT_CAPTURE_RECORDS: usize = 2_048;

fn observation_limits() -> Limits {
    Limits {
        records: SHORT_CAPTURE_RECORDS,
        work: 1_000_000,
        storage: 524_288,
        lineage: 4,
    }
}

fn comparison_limits() -> ComparisonLimits {
    ComparisonLimits {
        records: SHORT_CAPTURE_RECORDS,
        nodes: 256,
        work: 1_000_000,
        storage: 1_048_576,
    }
}

fn extraction_storage() -> usize {
    // The inherited extraction policy preallocates three vectors and
    // repeats extraction for independent validation while the first
    // Contract stays live. Use the policy's existing checked envelope.
    super::super::contract::Limits::default().storage
}

fn nominal() -> ExecutionLimits {
    ExecutionLimits {
        steps: NOMINAL_FUEL,
        call_depth: 2,
        expression_depth: 2,
        working_storage: 544,
        ..ExecutionLimits::default()
    }
}

/// Same-attempt observations for the nominal covered short path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct NominalShort {
    pub(super) value: bool,
    pub(super) selected_tasks: usize,
    pub(super) enqueued_tasks: usize,
    pub(super) cuts: usize,
    pub(super) fuel: u64,
    pub(super) final_storage: usize,
    pub(super) peak_storage: usize,
    pub(super) call_depth: u32,
    pub(super) expression_depth: u32,
}

enum CheckedShort {
    Returned(NominalShort),
    Stopped(u32),
}

fn run_case(
    admitted: &AdmittedAttempt<'_, '_>,
    expected: &[ShortCut; 14],
    limits: ExecutionLimits,
    issuer: &NonceIssuer,
) -> Result<CheckedShort, ExecutionError> {
    let compare = comparison_limits();
    let issued = issuer.issue_synthetic().map_err(|_| incomplete())?;
    let nonce = issued.value();
    let guard =
        SyntheticCaptureGuard::arm_synthetic(issued, compare.work).map_err(|_| incomplete())?;
    let mut session = Session::new(admitted.contract(), limits, observation_limits())?;
    let _ = session.advance();
    let bound = guard
        .validate(&session, admitted.contract(), nonce, compare)
        .map_err(|_| incomplete())?;
    check_bound(admitted, &bound, limits, expected)
}

/// Reconcile the diagnostic cuts and an ordinary capture on one admission.
pub(super) fn check_nominal(
    admitted: &AdmittedAttempt<'_, '_>,
    diagnostic: &[ShortCut],
) -> Result<NominalShort, ExecutionError> {
    let attempt = admitted.attempt();
    let result = (|| {
        let expected = expected(admitted)?;
        attempt.work(expected.len())?;
        if diagnostic != &expected[..] {
            return Err(incomplete());
        }
        let issuer = NonceIssuer::new(1).map_err(|_| incomplete())?;
        match run_case(admitted, &expected, nominal(), &issuer)? {
            CheckedShort::Returned(observed) => Ok(observed),
            CheckedShort::Stopped(_) => Err(incomplete()),
        }
    })();
    result.map_err(|error| attempt.fail(error))
}

/// Exercise the ordinary interpreter and existing local capture validator at
/// the five specified short-circuit limits. Each Session borrows the exact
/// retained Contract for its separately issued attempt.
pub(super) fn check() -> Result<(), ExecutionError> {
    let fixture = Fixture::prepare(Fixture::frozen_bytes())?;
    let root = fixture.executable().entry("short")?;
    let request = Request::new(fixture, root)?;
    let nominal = nominal();
    let cases = [
        (nominal, 2),
        (
            ExecutionLimits {
                steps: 3,
                ..nominal
            },
            4,
        ),
        (
            ExecutionLimits {
                expression_depth: 1,
                ..nominal
            },
            6,
        ),
        (
            ExecutionLimits {
                working_storage: 543,
                ..nominal
            },
            7,
        ),
        (
            ExecutionLimits {
                call_depth: 1,
                ..nominal
            },
            2,
        ),
    ];
    let issuer = NonceIssuer::new(cases.len()).map_err(|_| incomplete())?;
    for (limits, primary) in cases {
        let attempt = request.begin_attempt(CONSTRUCTION_WORK, extraction_storage())?;
        let result = (|| {
            let admitted = admit_accounted(&attempt)?;
            let expected = expected(&admitted)?;
            let tag = match run_case(&admitted, &expected, limits, &issuer)? {
                CheckedShort::Returned(_) => 2,
                CheckedShort::Stopped(tag) => tag,
            };
            if tag != primary {
                return Err(incomplete());
            }
            Ok(())
        })();
        result.map_err(|error| attempt.fail(error))?;
        attempt.finish_closed()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hir::FunctionId;

    #[test]
    fn fixture_roots_short_checks_original_delivery_and_first_stops() {
        check().unwrap();

        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("short").unwrap();
        let request = Request::new(fixture, root).unwrap();
        let attempt = request
            .begin_attempt(CONSTRUCTION_WORK, extraction_storage())
            .unwrap();
        let admitted = admit_accounted(&attempt).unwrap();
        let original = expected(&admitted).unwrap();
        let observed = check_nominal(&admitted, &original).unwrap();
        assert_eq!(
            observed,
            NominalShort {
                value: false,
                selected_tasks: 5,
                enqueued_tasks: 5,
                cuts: 14,
                fuel: 4,
                final_storage: 544,
                peak_storage: 544,
                call_depth: 1,
                expression_depth: 2,
            }
        );
        drop(admitted);
        attempt.finish_closed().unwrap();
        eprintln!("short ordinary capture: {observed:?}, no right-hand expression enqueued");
    }

    #[test]
    fn fixture_roots_short_rejects_right_eval_in_enqueue_projection() {
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("short").unwrap();
        let request = Request::new(fixture, root).unwrap();
        let attempt = request
            .begin_attempt(CONSTRUCTION_WORK, extraction_storage())
            .unwrap();
        let admitted = admit_accounted(&attempt).unwrap();
        let limits = nominal();
        {
            let contract = admitted.contract();
            let definition = contract.executable.function(root).unwrap();
            let Terminator::Return { value } = definition.block(definition.entry()).terminator()
            else {
                panic!("missing original short Return");
            };
            let ExprKind::Binary {
                op: BinaryOp::And,
                right,
                ..
            } = &value.kind
            else {
                panic!("missing original short And");
            };
            let right_expression = contract
                .expressions()
                .iter()
                .find_map(|&(expr, ordinal)| std::ptr::eq(expr, right.as_ref()).then_some(ordinal))
                .unwrap();

            let compare = comparison_limits();
            let issuer = NonceIssuer::new(1).unwrap();
            let issued = issuer.issue_synthetic().unwrap();
            let nonce = issued.value();
            let guard = SyntheticCaptureGuard::arm_synthetic(issued, compare.work).unwrap();
            let mut session = Session::new(contract, limits, observation_limits()).unwrap();
            assert!(session.advance().is_ok());
            let bound = guard.validate(&session, contract, nonce, compare).unwrap();
            let original = expected(&admitted).unwrap();
            assert!(matches!(
                check_bound(&admitted, &bound, limits, &original),
                Ok(CheckedShort::Returned(NominalShort { value: false, .. }))
            ));
            let tasks = bound
                .project_tasks(5, compare.work, compare.storage)
                .unwrap();
            let pushes = bound
                .project_enqueues(5, compare.work, compare.storage)
                .unwrap();
            let mut altered = pushes.rows().to_vec();
            let ObservedTaskKind::Eval { depth, .. } = altered[4].kind else {
                panic!("the fifth push enqueues the left child");
            };
            altered[4].kind = ObservedTaskKind::Eval {
                expression: right_expression,
                depth,
            };
            altered[4].expression_span = Some(right.span);
            // Keep all task selections and the false result intact. Even
            // with correct canonical RHS coordinates and identical enqueue
            // count and ancestry, this is forbidden work.
            assert!(matches!(
                check_nominal_enqueues(&altered, tasks.rows()),
                Err(Incomplete::InvalidState)
            ));
        }
        drop(admitted);
        attempt.finish_closed().unwrap();
    }

    #[test]
    fn short_interpreter_resolves_nominal_and_first_stops_from_actual_sessions() {
        check().unwrap();
    }

    #[test]
    fn short_interpreter_cut_projection_rejects_corrupt_observations() {
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let request = Request::new(fixture, FunctionId(4)).unwrap();
        let attempt = request
            .begin_attempt(CONSTRUCTION_WORK, extraction_storage())
            .unwrap();
        let admitted = admit_accounted(&attempt).unwrap();
        let expectation = expected(&admitted).unwrap();
        let limits = nominal();
        let compare = comparison_limits();
        let issuer = NonceIssuer::new(1).unwrap();
        let issued = issuer.issue_synthetic().unwrap();
        let nonce = issued.value();
        let guard = SyntheticCaptureGuard::arm_synthetic(issued, compare.work).unwrap();
        let mut session = Session::new(admitted.contract(), limits, observation_limits()).unwrap();
        assert!(session.advance().is_ok());
        let actual = guard
            .validate(&session, admitted.contract(), nonce, compare)
            .unwrap();
        check_bound(&admitted, &actual, limits, &expectation).unwrap();
        let cuts = actual
            .project_cuts(21, compare.work, compare.storage)
            .unwrap();
        let tasks = actual
            .project_tasks(5, compare.work, compare.storage)
            .unwrap();
        let rejects = |rows: &[ObservedCut]| {
            assert!(matches!(
                check_cuts(&expectation, rows, tasks.rows(), limits),
                Err(Incomplete::InvalidState)
            ));
        };
        let zeros: Vec<_> = cuts
            .rows()
            .iter()
            .enumerate()
            .filter_map(|(i, row)| (row.kind == ObservedCutKind::Storage(0)).then_some(i))
            .collect();
        let [and, ret] = zeros[..] else {
            panic!("expected separate zero-byte publications");
        };

        let mut changed = cuts.rows().to_vec();
        changed.remove(and);
        rejects(&changed);
        let mut changed = cuts.rows().to_vec();
        let mut separately_indexed = changed[and];
        separately_indexed.record_index += 1;
        changed.insert(and + 1, separately_indexed);
        rejects(&changed);
        let mut changed = cuts.rows().to_vec();
        let and_record = changed[and].record_index;
        let ret_record = changed[ret].record_index;
        changed.swap(and, ret);
        changed[and].record_index = and_record;
        changed[ret].record_index = ret_record;
        rejects(&changed);
        let mut changed = cuts.rows().to_vec();
        changed[and].task_count = changed[ret].task_count;
        rejects(&changed);
        let mut changed = tasks.rows().to_vec();
        changed[3].enqueued_by_task_record = Some(changed[0].record_index);
        assert!(check_tasks(&admitted, &changed, &expectation).is_err());
        assert!(matches!(
            actual.project_cuts(20, compare.work, compare.storage),
            Err(Incomplete::Records)
        ));

        let separate = Request::new(
            Fixture::prepare(Fixture::frozen_bytes()).unwrap(),
            FunctionId(4),
        )
        .unwrap();
        let other_attempt = separate
            .begin_attempt(CONSTRUCTION_WORK, extraction_storage())
            .unwrap();
        let other = admit_accounted(&other_attempt).unwrap();
        assert!(matches!(
            check_binding(&other, &actual),
            Err(Incomplete::Authority)
        ));
    }
}
