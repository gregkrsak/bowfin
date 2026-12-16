//! Host observation envelopes for the lawful FC6 interpreter matrix.
//!
//! Capture describes a retained interpreter Session. Its record count is
//! neither an EV2 event count nor a proof of N1 normalization. The bounds
//! below account for predecessor capture and local validation only.

use super::super::{
    contract,
    machine::conformance::{
        n1::{BindingError, ObservedCutKind, SyntheticCaptureGuard},
        ComparisonLimits, Incomplete, Limits, Session,
    },
    ErrorKind, ExecutionError, ExecutionLimits,
};
use super::{
    admit::{admit_accounted, AdmittedAttempt},
    carrier::NonceIssuer,
    fixture::{Fixture, Request},
    fixture_test::{Boundary, Case, FixtureApproval},
};
use crate::hir::FunctionId;

const ROOTS: [&str; 4] = ["compute", "trap", "short", "wide_trap"];

const MAX_RECORDS: usize = 1_048_576;
const WORK_ALLOWANCE: usize = 100_000_000;
const STORAGE_ALLOWANCE: usize = 268_435_456;

// Session construction extracts the predecessor authority view. Local
// validation reconstructs it twice, one at a time. Its existing 16 MiB
// default preflights the simultaneous pair. The original Contract stays
// live, and each authority extraction may validate it via one temporary
// re-extraction. Reserve that predecessor allowance as well.
const AUTHORITY_STORAGE: usize = 16_777_216;
const AUTHORITY_WORK: usize = 1_000_000;

#[derive(Clone, Copy)]
struct SourceCeilings {
    fuel: usize,
    entries: usize,
    cuts: usize,
    pushes: usize,
    storage: usize,
}

fn ceilings(root: FunctionId) -> Option<SourceCeilings> {
    // EV2 §4 gives the cut and entry census. For each nominal source path,
    // sum scheduled Task pushes including unselected continuations at traps.
    // Entry and Goto add one Drive each. Statements add three pushes.
    // Branch adds two plus one deferred Drive from Select, while Return
    // adds two. Binary/Record add three. Call adds Invoke and any argument.
    // A lawful short circuit schedules its continuation and left operand.
    let (fuel, entries, cuts, pushes, storage) = match root.0 {
        2 => {
            let statements = 193;
            let branches = 129;
            let gotos = 129;
            let returns = 66;
            let binaries = 319;
            let constructors = 1;
            let zero_arg_calls = 1;
            let one_arg_calls = 64;
            let entries = 66;
            let pushes = entries
                + 3 * statements
                + 3 * branches
                + gotos
                + 2 * returns
                + 3 * binaries
                + 3 * constructors
                + zero_arg_calls
                + 2 * one_arg_calls;
            (1_675, entries, 4_258, pushes, 1_328)
        }
        3 => {
            // Entry ×3, Let/field commit ×2, Return ×3, seed/step calls,
            // RecordConstruct and the trapping subtraction.
            (18, 3, 52, 3 + 3 * 2 + 2 * 3 + 1 + 2 + 3 + 3, 1_264)
        }
        4 => (4, 1, 14, 1 + 2 + 2, 544),
        6 => (8, 2, 24, 2 + 2 * 2 + 3 + 1, 952),
        _ => return None,
    };
    Some(SourceCeilings {
        fuel,
        entries,
        cuts,
        pushes,
        storage,
    })
}

#[derive(Clone, Copy, Debug)]
pub(super) struct CaptureFit {
    observation: Limits,
    comparison: ComparisonLimits,
    maximum_cuts: usize,
    maximum_tasks: usize,
}

impl CaptureFit {
    pub(super) fn observation(self) -> Limits {
        self.observation
    }

    pub(super) fn comparison(self) -> ComparisonLimits {
        self.comparison
    }

    pub(super) fn maximum_cuts(self) -> usize {
        self.maximum_cuts
    }

    pub(super) fn maximum_tasks(self) -> usize {
        self.maximum_tasks
    }
}

fn invalid() -> ExecutionError {
    ExecutionError::integrity("N1 interpreter capture-fit scope")
}

fn incomplete(stage: &'static str, reason: Incomplete) -> ExecutionError {
    let kind = match reason {
        Incomplete::Admission | Incomplete::Lineage | Incomplete::UncoveredState => {
            ErrorKind::ConfiguredLimit("N1 interpreter observation storage or scope")
        }
        Incomplete::Allocation => ErrorKind::Host("N1 interpreter observation allocation"),
        Incomplete::Records => ErrorKind::ConfiguredLimit("N1 interpreter observation records"),
        Incomplete::Work => ErrorKind::ConfiguredLimit("N1 interpreter observation work"),
        _ => ErrorKind::Integrity(stage),
    };
    ExecutionError::new(kind, super::super::START)
}

fn envelope(
    schedule: contract::Schedule,
    source: SourceCeilings,
    limits: ExecutionLimits,
    expressions: usize,
) -> Option<CaptureFit> {
    let [frame_bytes, task_bytes, value_bytes, slot_bytes, _, field_bytes, ..] = schedule.machine;
    if [
        frame_bytes,
        task_bytes,
        value_bytes,
        slot_bytes,
        field_bytes,
    ] != [88, 136, 48, 64, 24]
        || limits.steps == 0
        || usize::try_from(limits.steps).ok()? > source.fuel
        || limits.working_storage == 0
        || limits.working_storage > source.storage
        || !(1..=2).contains(&limits.call_depth)
        || !(1..=2).contains(&limits.expression_depth)
        || expressions > 23
    {
        return None;
    }

    // Every legal stop is a prefix of its root's nominal Machine actions.
    // An action's transition snapshot is emitted on success or failure.
    // Start and Final add two snapshots. Each failed semantic cut replaces
    // the successful prefix cut at that position and enters no new action.
    // The nominal ceiling covers every descriptor. A lower fuel prefix also
    // has at most four pushes and eight cuts per successfully charged
    // operation, plus the single failing fuel cut. Deferred Select and
    // Return work stays attributed to its already charged terminator.
    let fuel = usize::try_from(limits.steps).ok()?;
    let maximum_tasks = source.pushes.min(fuel.checked_mul(4)?);
    let maximum_semantic_cuts = source.cuts.min(fuel.checked_mul(8)?.checked_add(1)?);
    let snapshots = maximum_semantic_cuts
        .checked_add(maximum_tasks)?
        .checked_add(2)?;

    // Machine::observe uses six framing rows. A frame writes three rows, an
    // ordinary scalar operand or slot writes two, and a two-field record
    // operand or slot writes seven. Each typed component's observations
    // cost no more than a task's 10 rows per 136 logical bytes. For records
    // the denominator includes both public-field cells. Check the ratios
    // against the sealed schedule, rather than learning a bound from data.
    let task_rows = 10usize;
    let shapes = [
        (3, frame_bytes),
        (2, value_bytes),
        (2, slot_bytes),
        (7, value_bytes.checked_add(2 * field_bytes)?),
        (7, slot_bytes.checked_add(2 * field_bytes)?),
    ];
    for (rows, bytes) in shapes {
        if rows * task_bytes > bytes * task_rows {
            return None;
        }
    }
    let storage_rows = limits.working_storage.checked_mul(task_rows)? / task_bytes;

    // Outside snapshots, each queue push is two sentinels plus a task
    // descriptor, each selection is one Executing row plus a descriptor.
    // The additionally recorded ordinary hooks use at most 16 rows per
    // action. The largest action drains two constructor operands (six),
    // writes two builder rows and attempts publication (up to five).
    // Root marker, final pop and two-field delivery take at most 12 rows.
    let records = snapshots
        .checked_mul(storage_rows.checked_add(6)?)?
        .checked_add(maximum_tasks.checked_mul(12 + 11 + 16)?)?
        .checked_add(12)?;
    if records > MAX_RECORDS {
        return None;
    }

    // Each push costs one unit. Extra observation visits include the
    // checked storage traversal precharge, frame inventory and block
    // selection, scalar/record visits, and expression-address lookup.
    // A descriptor looks up at most two expressions and checks two fields.
    let task_lookup = expressions.checked_mul(2)?.checked_add(2)?;
    let extra_snapshot = storage_rows
        .checked_mul(4)?
        .checked_add(1)?
        .checked_add(limits.call_depth * (1 + 9))?
        .checked_add(5 * (limits.working_storage / value_bytes))?
        .checked_add((1 + task_lookup) * (limits.working_storage / task_bytes))?;
    let observation_work = expressions
        .checked_add(records)?
        .checked_add(extra_snapshot.checked_mul(snapshots)?)?
        .checked_add(2 * task_lookup * maximum_tasks)?
        .checked_add(4)?;
    let observation_storage = records
        .checked_mul(schedule.observation[0])?
        .checked_add(schedule.observation[1])?
        .checked_add(expressions.checked_mul(schedule.extraction[2])?)?;

    // Observation and its retained validation overlap. Tighten comparison
    // admission by the full observation reservation and existing predecessor
    // authority/extraction budgets. Later checked projections must debit
    // from this same comparison account after the local token.
    let extraction = contract::Limits::default();
    let comparison_work = WORK_ALLOWANCE
        .checked_sub(observation_work)?
        .checked_sub(3 * AUTHORITY_WORK)?
        .checked_sub(4 * extraction.work)?;
    let comparison_storage = STORAGE_ALLOWANCE
        .checked_sub(observation_storage)?
        .checked_sub(AUTHORITY_STORAGE)?
        .checked_sub(extraction.storage)?;
    // Persistent ordinary validation nodes are activation identities. The
    // remaining transient snapshot and queue tables have no more members
    // than the maximum number of rows constituting one snapshot.
    let nodes = source.entries.checked_add(storage_rows)?.checked_add(6)?;
    Some(CaptureFit {
        observation: Limits {
            records,
            work: observation_work,
            storage: observation_storage,
            // Scalar fields of the admitted two-field public record add
            // one nested value level even with one live activation.
            lineage: limits.call_depth.max(2),
        },
        comparison: ComparisonLimits {
            records,
            nodes,
            work: comparison_work,
            storage: comparison_storage,
        },
        maximum_cuts: snapshots,
        maximum_tasks,
    })
}

fn execution_limits(case: Case) -> Result<ExecutionLimits, ExecutionError> {
    Ok(ExecutionLimits {
        steps: case.controls.fuel,
        call_depth: usize::try_from(case.controls.call_depth).map_err(|_| invalid())?,
        expression_depth: usize::try_from(case.controls.expression_depth).map_err(|_| invalid())?,
        working_storage: usize::try_from(case.controls.logical_storage).map_err(|_| invalid())?,
        ..ExecutionLimits::default()
    })
}

pub(super) fn advice(
    admitted: &AdmittedAttempt<'_, '_>,
    case: Case,
) -> Result<CaptureFit, ExecutionError> {
    let contract = admitted.contract();
    let attempt = admitted.attempt();
    // Reject a cross-root proposal before spending this attempt.
    if case.boundary != Boundary::Semantic
        || contract.executable.entry(case.root).ok() != Some(contract.entry())
    {
        return Err(invalid());
    }
    attempt.require_executable(contract.executable)?;
    let rows = FixtureApproval::case_rows(case.root).ok_or_else(invalid)?;
    attempt.work(rows.len())?;
    if !rows.contains(&case) && case != FixtureApproval::fa4_wide_storage_case() {
        return Err(attempt.fail(invalid()));
    }
    let source = ceilings(contract.entry()).ok_or_else(invalid)?;
    envelope(
        contract.schedule(),
        source,
        execution_limits(case)?,
        contract.expressions().len(),
    )
    .ok_or_else(|| attempt.fail(invalid()))
}

fn expected_primary(case: Case) -> Option<u32> {
    if case.delivery_expected() {
        Some(2)
    } else if case.expected_trap().is_some() {
        Some(3)
    } else {
        match case.dimension {
            "fuel" => Some(4),
            "call_depth" => Some(5),
            "expression_depth" => Some(6),
            "storage" | "storage_control" => Some(7),
            _ => None,
        }
    }
}

fn binding(error: BindingError) -> ExecutionError {
    match error {
        BindingError::Incomplete(reason) => incomplete("N1 capture-fit local validation", reason),
        BindingError::AssociationRejected => {
            ExecutionError::integrity("N1 capture-fit observation association")
        }
    }
}

fn check_case(
    admitted: &AdmittedAttempt<'_, '_>,
    case: Case,
    issuer: &NonceIssuer,
) -> Result<(), ExecutionError> {
    let fit = advice(admitted, case)?;
    let limits = execution_limits(case)?;
    let comparison = fit.comparison();
    let issued = issuer.issue_synthetic().map_err(|_| invalid())?;
    let nonce = issued.value();
    let guard = SyntheticCaptureGuard::arm_synthetic(issued, comparison.work).map_err(binding)?;
    let mut session = Session::new(admitted.contract(), limits, fit.observation())?;
    let _ = session.advance();
    session
        .completeness()
        .map_err(|reason| incomplete("N1 capture-fit completeness", reason))?;
    let bound = guard
        .validate(&session, admitted.contract(), nonce, comparison)
        .map_err(binding)?;
    let (prior_work, retained_storage) = bound.resources();
    let remaining = comparison
        .work
        .checked_sub(prior_work)
        .ok_or_else(invalid)?;
    let scratch = comparison
        .storage
        .checked_sub(retained_storage)
        .ok_or_else(invalid)?;
    let terminal = bound
        .project_terminal(fit.maximum_cuts(), remaining, scratch)
        .map_err(|reason| incomplete("N1 capture-fit terminal projection", reason))?;
    if Some(terminal.primary_tag) != expected_primary(case) {
        return Err(invalid());
    }
    if matches!(case.root, "short" | "wide_trap") {
        let work = remaining.checked_sub(terminal.work).ok_or_else(invalid)?;
        let storage = scratch.checked_sub(terminal.storage).ok_or_else(invalid)?;
        super::interpreter_ordered_cuts::check_short_wide_capture(
            admitted,
            &bound,
            fit,
            &terminal,
            (work, storage),
            (case.dimension == "expression_depth" && case.controls.expression_depth == 1)
                || (case.root == "wide_trap"
                    && case.dimension == "fuel"
                    && case.controls.fuel == 7),
        )?;
    }
    if case == FixtureApproval::fa4_wide_storage_case() {
        let cut = terminal.failed_cut.ok_or_else(invalid)?;
        if cut.kind != ObservedCutKind::Storage(88) || cut.actual_storage != 632 {
            return Err(invalid());
        }
    }
    if let Some(expectation) = case.focused_depth_expectation() {
        if (
            terminal.successful_call_depth_max,
            terminal.successful_expression_depth_max,
        ) != (expectation.call, expectation.expression)
        {
            return Err(invalid());
        }
    }
    Ok(())
}

/// Exercise actual predecessor capture and its bounded validation for the
/// 36 lawful FC6 matrix rows. The 16 zero-limit rows are checked pre-entry.
/// The four carrier event-exhaustion rows require separate native evidence.
pub(super) fn check() -> Result<(), ExecutionError> {
    let construction = contract::Limits::default();
    let mut lawful = 0usize;
    let mut preentry = 0usize;
    for root in ROOTS {
        let fixture = Fixture::prepare(Fixture::frozen_bytes())?;
        let id = fixture.executable().entry(root)?;
        let request = Request::new(fixture, id)?;
        let cases = FixtureApproval::case_rows(root).ok_or_else(invalid)?;
        let issuer = NonceIssuer::new(cases.len()).map_err(|_| invalid())?;
        for case in cases {
            match case.boundary {
                Boundary::PreEntry => {
                    if execution_limits(case)?.validate().is_ok() {
                        return Err(invalid());
                    }
                    preentry += 1;
                }
                Boundary::Semantic => {
                    let attempt = request.begin_attempt(construction.work, construction.storage)?;
                    {
                        let admitted = admit_accounted(&attempt)?;
                        check_case(&admitted, case, &issuer).map_err(|error| {
                            eprintln!(
                                "N1 capture-fit case {} {} {:?}: {:?}",
                                case.root, case.dimension, case.controls, error.kind
                            );
                            attempt.fail(error)
                        })?;
                    }
                    attempt.finish_closed()?;
                    lawful += 1;
                }
                Boundary::EvidenceExhausted => (),
            }
        }
        if root == "wide_trap" {
            let attempt = request.begin_attempt(construction.work, construction.storage)?;
            {
                let admitted = admit_accounted(&attempt)?;
                check_case(&admitted, FixtureApproval::fa4_wide_storage_case(), &issuer)
                    .map_err(|error| attempt.fail(error))?;
            }
            attempt.finish_closed()?;
        }
    }
    if (lawful, preentry) != (36, 16) {
        return Err(invalid());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interpreter_capture_fit_covers_all_lawful_matrix_rows() {
        check().unwrap();
    }

    #[test]
    fn interpreter_capture_endpoints_and_wrong_scope_are_distinct() {
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("compute").unwrap();
        let request = Request::new(fixture, root).unwrap();
        let construction = contract::Limits::default();
        let attempt = request
            .begin_attempt(construction.work, construction.storage)
            .unwrap();
        let admitted = admit_accounted(&attempt).unwrap();
        let cases = FixtureApproval::case_rows("compute").unwrap();
        let nominal = *cases
            .iter()
            .find(|case| case.dimension == "fuel" && case.controls.fuel == 1_675)
            .unwrap();
        let fit = advice(&admitted, nominal).unwrap();
        assert_eq!(fit.maximum_cuts(), 6_642);
        assert_eq!(fit.maximum_tasks(), 2_382);
        assert!(fit.observation().records > 524_288);
        assert!(
            fit.observation().storage
                + fit.comparison().storage
                + AUTHORITY_STORAGE
                + construction.storage
                == STORAGE_ALLOWANCE
        );
        assert!(advice(&admitted, cases[0]).is_err());
        let wrong_root = FixtureApproval::case_rows("short").unwrap();
        assert!(advice(
            &admitted,
            *wrong_root
                .iter()
                .find(|case| case.dimension == "fuel")
                .unwrap(),
        )
        .is_err());
        assert!(advice(&admitted, nominal).is_ok());
        drop(admitted);
        attempt.finish_closed().unwrap();
    }

    #[test]
    fn interpreter_capture_exhaustion_keeps_primary_without_a_local_token() {
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let request = Request::new(fixture, FunctionId(4)).unwrap();
        let construction = contract::Limits::default();
        let attempt = request
            .begin_attempt(construction.work, construction.storage)
            .unwrap();
        let admitted = admit_accounted(&attempt).unwrap();
        let case = FixtureApproval::case_rows("short")
            .unwrap()
            .into_iter()
            .find(|case| case.dimension == "fuel" && case.controls.fuel == 4)
            .unwrap();
        let fit = advice(&admitted, case).unwrap();
        let comparison = fit.comparison();
        let issuer = NonceIssuer::new(2).unwrap();
        let real_records = {
            let issued = issuer.issue_synthetic().unwrap();
            let nonce = issued.value();
            let guard = SyntheticCaptureGuard::arm_synthetic(issued, comparison.work).unwrap();
            let mut session = Session::new(
                admitted.contract(),
                execution_limits(case).unwrap(),
                fit.observation(),
            )
            .unwrap();
            assert_eq!(
                session.advance().unwrap(),
                &super::super::super::ExecutionResult::Value(
                    super::super::super::RuntimeValue::Bool(false)
                )
            );
            assert!(guard
                .validate(&session, admitted.contract(), nonce, comparison)
                .is_ok());
            session.record_count()
        };
        let issued = issuer.issue_synthetic().unwrap();
        let nonce = issued.value();
        let guard = SyntheticCaptureGuard::arm_synthetic(issued, comparison.work).unwrap();
        let mut low = fit.observation();
        low.records = real_records.checked_sub(1).unwrap();
        let mut session =
            Session::new(admitted.contract(), execution_limits(case).unwrap(), low).unwrap();
        assert_eq!(
            session.advance().unwrap(),
            &super::super::super::ExecutionResult::Value(super::super::super::RuntimeValue::Bool(
                false
            ))
        );
        assert_eq!(session.completeness(), Err(Incomplete::Records));
        assert!(matches!(
            guard.validate(&session, admitted.contract(), nonce, comparison),
            Err(BindingError::Incomplete(Incomplete::Records))
        ));
        drop(session);
        drop(admitted);
        attempt.finish_closed().unwrap();
    }
}
