//! Source-bound interpreter custody for the recurrent compute local. A
//! generation here is an original dynamic Let publication, with no color
//! or physical carrier-row identity.

use super::super::{
    contract::Role,
    machine::conformance::n1::{
        LocalAction, LocalState, LocalWitness, ObservedCut, ObservedCutKind, ObservedLocalSlot,
        ObservedOperand, ObservedPublication, ObservedTask, ObservedTaskKind,
        SyntheticBoundCapture,
    },
    ExecutionError,
};
use super::{
    accounted_compute_cut_ledger::{ComputeCut, CutSite, CUTS},
    admit::AdmittedAttempt,
    fixture::Attempt,
};
use crate::{
    hir::{ExprKind, ExprType, FunctionId, LocalId, Place, RangeTypeId},
    lexer::Span,
    mir::{BasicBlockId, Statement, Terminator},
};

const ROOT: FunctionId = FunctionId(2);
const NOMINAL_GENERATIONS: u8 = 64;
const NOMINAL_READS: u16 = 128;
// One physical allocation and one frame retirement. Each generation has
// one reinitialization, one publication and no more than two scalar reads.
const MAX_WITNESSES: usize = 2 + 4 * NOMINAL_GENERATIONS as usize;

type Evidence<'a> = (
    &'a [ObservedCut],
    &'a [ObservedTask],
    &'a [ObservedPublication],
);

fn mismatch() -> ExecutionError {
    ExecutionError::integrity("N1 interpreter next generation custody")
}

fn require(attempt: &Attempt<'_>, condition: bool) -> Result<(), ExecutionError> {
    attempt.work(1)?;
    if condition {
        Ok(())
    } else {
        Err(mismatch())
    }
}

#[derive(Clone, Copy)]
struct Location {
    block: BasicBlockId,
    statement: usize,
    span: Span,
}

struct Original {
    local: LocalId,
    ty: RangeTypeId,
    let_site: Location,
    return_site: Location,
    reads: [Option<(Span, usize)>; 3],
}

impl Original {
    fn derive(admitted: &AdmittedAttempt<'_, '_>) -> Result<Self, ExecutionError> {
        let attempt = admitted.attempt();
        let contract = admitted.contract();
        let executable = contract.executable;
        let original = executable.function_with_work(ROOT, || attempt.work(1))?;
        let mut next = None;
        let mut returned = None;
        for (block, body) in original.blocks() {
            attempt.work(1)?;
            for (statement, item) in body.statements().iter().enumerate() {
                attempt.work(1)?;
                let Statement::Let {
                    local,
                    initializer,
                    span,
                } = item
                else {
                    continue;
                };
                let ExprType::Range(ty) = initializer.ty else {
                    continue;
                };
                let ExprKind::Call {
                    function,
                    arguments,
                } = &initializer.kind
                else {
                    return Err(mismatch());
                };
                let [argument] = arguments.as_slice() else {
                    return Err(mismatch());
                };
                let ExprKind::CopyFieldRead {
                    owner: Place::Local(owner),
                    ..
                } = argument.kind
                else {
                    return Err(mismatch());
                };
                require(attempt, *function != ROOT && *local != owner)?;
                let location = Location {
                    block,
                    statement,
                    span: *span,
                };
                require(
                    attempt,
                    next.replace((*local, ty, owner, location)).is_none(),
                )?;
            }
            if let Terminator::Return { value } = body.terminator() {
                let ExprKind::Local(record) = value.kind else {
                    return Err(mismatch());
                };
                require(attempt, matches!(value.ty, ExprType::Record(_)))?;
                let span = executable
                    .origin_with_work(ROOT, block, || attempt.work(1))?
                    .span;
                let location = Location {
                    block,
                    statement: body.statements().len(),
                    span,
                };
                require(attempt, returned.replace((record, location)).is_none())?;
            }
        }
        let (local, ty, owner, let_site) = next.ok_or_else(mismatch)?;
        let (returned_local, return_site) = returned.ok_or_else(mismatch)?;
        require(attempt, owner == returned_local)?;
        let mut reads = [None; 3];
        let mut count = 0usize;
        for &(expression, ordinal) in contract.expressions() {
            attempt.work(1)?;
            if expression.kind != ExprKind::Local(local) {
                continue;
            }
            let site = contract.sites().get(ordinal).ok_or_else(mismatch)?;
            if site.function == ROOT {
                require(
                    attempt,
                    expression.ty == ExprType::Range(ty)
                        && site.role == Role::Expression
                        && site.origin == expression.span
                        && site.ordinal == ordinal,
                )?;
                *reads.get_mut(count).ok_or_else(mismatch)? = Some((expression.span, ordinal));
                count += 1;
            }
        }
        require(attempt, count == reads.len())?;
        Ok(Self {
            local,
            ty,
            let_site,
            return_site,
            reads,
        })
    }

    fn read(&self, span: Option<Span>) -> Option<usize> {
        let span = span?;
        self.reads
            .iter()
            .flatten()
            .find_map(|(candidate, ordinal)| (*candidate == span).then_some(*ordinal))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Generation {
    Empty,
    /// The physical local exists but this Let has published no generation.
    Pending(u32),
    Live {
        publication: u32,
        value: i64,
    },
    Retired,
}

struct Custody<'a> {
    witnesses: std::slice::Iter<'a, LocalWitness>,
    latest: Option<usize>,
    state: Generation,
    publications: u8,
    vacancies: u8,
    reads: u16,
}

impl Custody<'_> {
    fn physical(&self, ty: RangeTypeId) -> LocalState {
        match self.state {
            Generation::Empty | Generation::Retired => LocalState::Absent,
            Generation::Pending(_) => LocalState::Uninitialized,
            Generation::Live { value, .. } => LocalState::Scalar(ty, value),
        }
    }

    fn take(
        &mut self,
        attempt: &Attempt<'_>,
        task: &ObservedTask,
        action: LocalAction,
        (before, after): (LocalState, LocalState),
    ) -> Result<LocalWitness, ExecutionError> {
        let next = *self.witnesses.next().ok_or_else(mismatch)?;
        require(
            attempt,
            next.executing == task.record_index
                && next.index > next.executing
                && self.latest.map_or(true, |previous| previous < next.index)
                && (next.action, next.before, next.after) == (action, before, after),
        )?;
        self.latest = Some(next.index);
        Ok(next)
    }
}

/// Inside a validated full cut prefix this owns the predecessor relation of
/// each scalar read, the exact old-local vacancy and the root retirement.
/// Commit consumes the previously checked selected initializer operand;
/// the physical operand pop is not the semantic Copy-source vacancy.
fn check_rows(
    admitted: &AdmittedAttempt<'_, '_>,
    original: &Original,
    frame: u64,
    expected: &[ComputeCut],
    (cuts, tasks, values): Evidence<'_>,
    observed: &ObservedLocalSlot,
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    let mut custody = Custody {
        witnesses: observed.rows.iter(),
        latest: None,
        state: Generation::Empty,
        publications: 0,
        vacancies: 0,
        reads: 0,
    };
    let mut semantic = 0;
    let mut failed = false;
    let mut task_index = 0usize;
    for (index, actual) in cuts.iter().enumerate() {
        attempt.work(1)?;
        let (delta, limit, before) = match actual.kind {
            ObservedCutKind::Fuel => (1u64, actual.limits.steps, actual.fuel_observed),
            ObservedCutKind::Depth => (
                1,
                actual.limits.call_depth as u64,
                actual.frame_count as u64,
            ),
            ObservedCutKind::ExpressionDepth(depth) => {
                (depth as u64, actual.limits.expression_depth as u64, 0)
            }
            ObservedCutKind::Storage(bytes) => (
                bytes as u64,
                actual.limits.working_storage as u64,
                actual.actual_storage as u64,
            ),
            _ => continue,
        };
        require(attempt, !failed)?;
        let row = expected.get(semantic).ok_or_else(mismatch)?;
        semantic += 1;
        let passed = before.checked_add(delta).ok_or_else(mismatch)? <= limit;
        failed = !passed;
        while tasks
            .get(task_index)
            .is_some_and(|task| task.record_index < actual.record_index)
        {
            attempt.work(1)?;
            task_index += 1;
        }

        let let_owned = row.origin.span == original.let_site.span && row.expression.is_none();
        let returned = row.origin.span == original.return_site.span && row.expression.is_none();
        let read = if row.site == CutSite::ValuePublication {
            original.read(row.expression)
        } else {
            None
        };
        let known = let_owned
            && matches!(row.site, CutSite::LocalLookup | CutSite::LocalPublication)
            || returned && row.site == CutSite::ReturnPublication
            || read.is_some();
        if !known {
            continue;
        }
        require(attempt, matches!(actual.kind, ObservedCutKind::Storage(_)))?;
        let task = task_index
            .checked_sub(1)
            .and_then(|pos| tasks.get(pos))
            .ok_or_else(mismatch)?;
        require(
            attempt,
            task.frame == frame && task.function == ROOT && task.parent_frame.is_none(),
        )?;
        let next_cut = cuts.get(index + 1).ok_or_else(mismatch)?.record_index;
        if let Some(expression) = read {
            // The read itself precedes the potentially failing value reserve.
            require(
                attempt,
                matches!(task.kind, ObservedTaskKind::Eval { expression: actual, .. } if actual == expression),
            )?;
            let state = custody.physical(original.ty);
            require(attempt, matches!(state, LocalState::Scalar(..)))?;
            let witness = custody.take(attempt, task, LocalAction::Read, (state, state))?;
            require(
                attempt,
                witness.index < actual.record_index && witness.storage.is_none(),
            )?;
            custody.reads = custody.reads.checked_add(1).ok_or_else(mismatch)?;
            continue;
        }
        if !passed {
            continue;
        }
        match row.site {
            CutSite::LocalLookup => {
                let location = original.let_site;
                require(
                    attempt,
                    task.kind == ObservedTaskKind::Drive
                        && task.block == location.block
                        && task.statement == location.statement,
                )?;
                // Before the lookup there is either no physical slot yet or
                // exactly the previous published generation. No replacement
                // generation exists at this boundary.
                let previous = match custody.state {
                    Generation::Empty => {
                        require(
                            attempt,
                            custody.publications == 0
                                && delta == admitted.contract().schedule().machine[3] as u64,
                        )?;
                        let allocate = custody.take(
                            attempt,
                            task,
                            LocalAction::Allocate,
                            (LocalState::Absent, LocalState::Uninitialized),
                        )?;
                        let (cut, end) = allocate.storage.ok_or_else(mismatch)?;
                        require(
                            attempt,
                            cut == actual.record_index
                                && end.checked_add(1) == Some(allocate.index),
                        )?;
                        LocalState::Uninitialized
                    }
                    Generation::Live { publication, value } => {
                        require(attempt, delta == 0 && publication < row.occurrence)?;
                        custody.vacancies =
                            custody.vacancies.checked_add(1).ok_or_else(mismatch)?;
                        LocalState::Scalar(original.ty, value)
                    }
                    _ => return Err(mismatch()),
                };
                let vacate = custody.take(
                    attempt,
                    task,
                    LocalAction::Reinitialize,
                    (previous, LocalState::Uninitialized),
                )?;
                let (cut, end) = vacate.storage.ok_or_else(mismatch)?;
                let offset = if matches!(previous, LocalState::Uninitialized) {
                    4
                } else {
                    1
                };
                require(
                    attempt,
                    cut == actual.record_index
                        && end.checked_add(offset) == Some(vacate.index)
                        && vacate.index < next_cut,
                )?;
                custody.state = Generation::Pending(row.occurrence);
            }
            CutSite::LocalPublication => {
                let location = original.let_site;
                require(
                    attempt,
                    custody.state == Generation::Pending(row.occurrence)
                        && task.block == location.block
                        && task.statement
                            == location.statement.checked_add(1).ok_or_else(mismatch)?
                        && task.origin_span == location.span
                        && task.kind
                            == (ObservedTaskKind::Commit {
                                frame,
                                place: Place::Local(original.local),
                                field: None,
                            })
                        && task.operand_count == 1
                        && delta == 0,
                )?;
                let Some(ObservedOperand::Range(ty, value)) = task.top_operands[1] else {
                    return Err(mismatch());
                };
                require(attempt, ty == original.ty)?;
                let publish = custody.take(
                    attempt,
                    task,
                    LocalAction::Publish,
                    (LocalState::Uninitialized, LocalState::Scalar(ty, value)),
                )?;
                let (cut, end) = publish.storage.ok_or_else(mismatch)?;
                require(
                    attempt,
                    cut == actual.record_index
                        && end.checked_add(1) == Some(publish.index)
                        && publish.index < next_cut,
                )?;
                custody.state = Generation::Live {
                    publication: row.occurrence,
                    value,
                };
                custody.publications = custody.publications.checked_add(1).ok_or_else(mismatch)?;
            }
            CutSite::ReturnPublication => {
                let source = original.return_site;
                require(
                    attempt,
                    task.kind == ObservedTaskKind::Return
                        && task.block == source.block
                        && task.statement == source.statement
                        && task.origin_span == source.span
                        && matches!(custody.state, Generation::Live { .. })
                        && custody.publications == NOMINAL_GENERATIONS
                        && custody.vacancies.checked_add(1) == Some(custody.publications),
                )?;
                let retire = custody.take(
                    attempt,
                    task,
                    LocalAction::Retire(ROOT),
                    (LocalState::Absent, LocalState::Absent),
                )?;
                let (cut, end) = retire.storage.ok_or_else(mismatch)?;
                attempt.work(2 + (usize::BITS - values.len().leading_zeros()) as usize)?;
                let result = values
                    .binary_search_by_key(&actual.record_index, |row| row.storage_cut_record)
                    .map_err(|_| mismatch())?;
                let publication = values[result];
                require(
                    attempt,
                    cut == actual.record_index
                        && publication.succeeded
                        && publication.frame == frame
                        && end < publication.result_record
                        && publication.result_record < retire.index
                        && retire.index < next_cut,
                )?;
                custody.state = Generation::Retired;
            }
            _ => return Err(mismatch()),
        }
    }
    let final_cut = cuts.last().ok_or_else(mismatch)?;
    require(
        attempt,
        custody.witnesses.next().is_none()
            && final_cut.kind == ObservedCutKind::Final
            && custody.publications <= NOMINAL_GENERATIONS
            && custody.reads <= NOMINAL_READS
            && final_cut.terminal == failed
            && observed.final_frame == (custody.state != Generation::Retired)
            && observed.final_slot == custody.physical(original.ty),
    )?;
    if failed {
        require(attempt, custody.state != Generation::Retired)
    } else {
        require(
            attempt,
            semantic == CUTS
                && custody.state == Generation::Retired
                && custody.publications == NOMINAL_GENERATIONS
                && custody.vacancies == NOMINAL_GENERATIONS - 1
                && custody.reads == NOMINAL_READS,
        )
    }
}

fn rejects_mutations(
    admitted: &AdmittedAttempt<'_, '_>,
    original: &Original,
    frame: u64,
    expected: &[ComputeCut],
    evidence: Evidence<'_>,
    observed: &mut ObservedLocalSlot,
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    let mut equal_reads = None;
    let mut previous_read: Option<(usize, LocalWitness)> = None;
    let mut reuse = None;
    for (index, &event) in observed.rows.iter().enumerate() {
        attempt.work(1)?;
        if event.action == LocalAction::Reinitialize
            && matches!(event.before, LocalState::Scalar(..))
        {
            reuse.get_or_insert(index);
        }
        if event.action == LocalAction::Read {
            if let Some((first, earlier)) = previous_read {
                if earlier.before == event.before && earlier.executing != event.executing {
                    equal_reads.get_or_insert((first, index));
                }
            }
            previous_read = Some((index, event));
        }
    }
    let (first, second) = equal_reads.ok_or_else(mismatch)?;
    let reuse = reuse.ok_or_else(mismatch)?;
    let must_reject = |projection: &ObservedLocalSlot| {
        let result = check_rows(admitted, original, frame, expected, evidence, projection);
        require(attempt, result == Err(mismatch()))
    };

    // Keep positions and values fixed while exchanging two work identities.
    let earlier = observed.rows[first];
    let later = observed.rows[second];
    observed.rows[first].executing = later.executing;
    observed.rows[second].executing = earlier.executing;
    must_reject(observed)?;
    observed.rows[first] = earlier;
    observed.rows[second] = later;

    // The same old generation and payload at a later raw-record position
    // cannot substitute for the immediate post-lookup vacancy.
    let vacancy = observed.rows[reuse];
    observed.rows[reuse].index = vacancy.index.checked_add(1).ok_or_else(mismatch)?;
    must_reject(observed)?;
    observed.rows[reuse] = vacancy;

    // Dropping the terminal retirement row cannot turn generation 64 into
    // a reuse vacancy or excuse the missing end of its lifetime.
    let retirement = observed.rows.pop().ok_or_else(mismatch)?;
    require(attempt, retirement.action == LocalAction::Retire(ROOT))?;
    must_reject(observed)?;
    observed.rows.push(retirement);

    observed.final_frame = true;
    must_reject(observed)?;
    observed.final_frame = false;
    check_rows(admitted, original, frame, expected, evidence, observed)
}

/// Use only the already independently reconciled original-MIR cut prefix
/// and physical observations bound to this exact interpreter Session. This
/// validation names logical publications; it has no carrier or plan seal.
pub(super) fn check(
    admitted: &AdmittedAttempt<'_, '_>,
    bound: &SyntheticBoundCapture<'_, '_, '_>,
    expected: &[ComputeCut],
    evidence: Evidence<'_>,
    resources: (usize, usize),
    controls: bool,
) -> Result<(usize, usize), ExecutionError> {
    let attempt = admitted.attempt();
    require(
        attempt,
        std::ptr::eq(admitted.contract(), bound.contract())
            && admitted.contract().entry() == ROOT
            && expected.len() == CUTS,
    )?;
    let original = Original::derive(admitted)?;
    let Some(entry) = evidence.1.first() else {
        return Err(mismatch());
    };
    require(
        attempt,
        entry.function == ROOT
            && entry.parent_frame.is_none()
            && entry.kind == ObservedTaskKind::Drive
            && entry.enqueued_by_task_record.is_none(),
    )?;
    let mut observed = bound
        .project_local_slot(entry.frame, original.local, MAX_WITNESSES, resources)
        .map_err(|_| mismatch())?;
    check_rows(
        admitted,
        &original,
        entry.frame,
        expected,
        evidence,
        &observed,
    )?;
    if controls {
        rejects_mutations(
            admitted,
            &original,
            entry.frame,
            expected,
            evidence,
            &mut observed,
        )?;
    }
    Ok((observed.work, observed.storage))
}
