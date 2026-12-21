//! Engine-neutral comparison primitives for independently validated N1 views.
//!
//! This module does not manufacture a view from an envelope, capture, expected
//! ledger, or a partial replay. There is deliberately no constructor: the two
//! engine-specific validation and projection paths must be completed before a
//! private seal can be issued. A `Fact` is a borrowed normalized relation, not
//! an owned execution payload and not authority to advance either engine.
use super::super::{
    contract,
    machine::conformance::{Comparison, ComparisonLimits, Incomplete},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution) enum FactKind {
    Outcome,
    ActivationEnter,
    ActivationLeave,
    WorkReached,
    WorkSuspend,
    WorkComplete,
    SlotWrite,
    SlotTransfer,
    Cut,
    Origin,
    Branch,
    ShortCircuit,
    ReturnDelivery,
    RangeTrap,
    LimitStop,
    Terminal,
    FinalCensus,
}

/// A semantic slot is identified by its owner and generation, not its carrier
/// array index. `subject` is the canonical local/parameter or operation ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution) struct SlotIdentity {
    pub(in crate::execution) activation: u32,
    pub(in crate::execution) owner_function: u32,
    pub(in crate::execution) role: u16,
    pub(in crate::execution) subject: u32,
    pub(in crate::execution) generation: u32,
    pub(in crate::execution) kind: u16,
    pub(in crate::execution) nominal_type: u32,
}

/// Every field of a projection is explicitly typed: static identities, values,
/// masks, counts, and flags use `Exact`; only the named dynamic identities are
/// eligible for alpha-correspondence. No raw addresses are included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution) enum Atom {
    Exact(u64),
    Activation(u32),
    Work(u32),
    Slot(SlotIdentity),
}

pub(in crate::execution) struct Fact<'a> {
    pub(in crate::execution) kind: FactKind,
    pub(in crate::execution) atoms: &'a [Atom],
}

#[derive(Clone, Copy)]
struct FactOffset {
    kind: FactKind,
    start: usize,
    end: usize,
}

/// Coordinator-owned bounded normalization storage. This stores only flat
/// scalar correspondence facts, not owning runtime payload objects, carriers,
/// sessions, authority, or a validation seal. The engine replayers must
/// construct every row from their own retained evidence and finish all local
/// guards before borrowing these rows into a validated view.
///
/// The caller must first bind a fresh invocation claim and use that *same*
/// claim as the replay. Once
/// `borrow_rows` is called, Rust's borrow rules prevent mutation of this arena
/// for the lifetime of those rows. A fact arena by itself proves nothing.
pub(super) struct NormalizedFactArena<'b, 's> {
    atoms: Vec<Atom>,
    offsets: Vec<FactOffset>,
    maximum_atoms: usize,
    maximum_facts: usize,
    budget: &'b super::events::ReplayClaim<'s>,
}

impl<'b, 's> NormalizedFactArena<'b, 's> {
    pub(super) fn new(
        maximum_facts: usize,
        maximum_atoms: usize,
        limits: ComparisonLimits,
        budget: &'b super::events::ReplayClaim<'s>,
    ) -> Result<Self, Incomplete> {
        // A pre-bind attempt is not allowed to consume the legitimate
        // invocation's later budget or change its sticky failure state.
        if !budget.is_bound() {
            return Err(Incomplete::Authority);
        }
        budget.charge_work(1)?;
        if maximum_facts == 0
            || maximum_facts > limits.records
            || limits.records > 1_048_576
            || maximum_atoms > maximum_facts.checked_mul(11).unwrap_or(usize::MAX)
        {
            budget.fail(Incomplete::Admission);
            return Err(Incomplete::Admission);
        }
        let requested = maximum_atoms
            .checked_mul(std::mem::size_of::<Atom>())
            .and_then(|size| {
                maximum_facts
                    .checked_mul(std::mem::size_of::<FactOffset>())
                    .and_then(|offsets| size.checked_add(offsets))
            })
            .ok_or_else(|| budget.required_charge_overflow())?;
        budget.preflight_storage(requested)?;
        let mut atoms: Vec<Atom> = Vec::new();
        let mut offsets: Vec<FactOffset> = Vec::new();
        if atoms.try_reserve_exact(maximum_atoms).is_err()
            || offsets.try_reserve_exact(maximum_facts).is_err()
        {
            budget.fail(Incomplete::Allocation);
            return Err(Incomplete::Allocation);
        }
        let actual = atoms
            .capacity()
            .checked_mul(std::mem::size_of::<Atom>())
            .and_then(|size| {
                offsets
                    .capacity()
                    .checked_mul(std::mem::size_of::<FactOffset>())
                    .and_then(|other| size.checked_add(other))
            })
            .ok_or_else(|| budget.required_charge_overflow())?;
        budget.charge_storage(actual)?;
        Ok(Self {
            atoms,
            offsets,
            maximum_atoms,
            maximum_facts,
            budget,
        })
    }

    /// Append normalized values only after their individual source records
    /// have been checked. This checks framing, not provenance or completeness.
    pub(super) fn append(&mut self, kind: FactKind, atoms: &[Atom]) -> Result<(), Incomplete> {
        let budget = self.budget;
        budget.charge_work(
            atoms
                .len()
                .checked_add(1)
                .ok_or_else(|| budget.required_charge_overflow())?,
        )?;
        if self.offsets.len() >= self.maximum_facts {
            budget.fail(Incomplete::Records);
            return Err(Incomplete::Records);
        }
        let end = self.atoms.len().checked_add(atoms.len()).ok_or_else(|| {
            budget.fail(Incomplete::Work);
            Incomplete::Work
        })?;
        if end > self.maximum_atoms || !fact_schema(&Fact { kind, atoms }) {
            budget.fail(Incomplete::InvalidState);
            return Err(Incomplete::InvalidState);
        }
        let start = self.atoms.len();
        self.atoms.extend_from_slice(atoms);
        self.offsets.push(FactOffset { kind, start, end });
        Ok(())
    }

    /// Borrow rows from a now-immutable arena. This is not a semantic seal;
    /// only a future complete engine-local replay may construct a view.
    pub(super) fn borrow_rows<'a>(&'a self) -> Result<Vec<Fact<'a>>, Incomplete> {
        let budget = self.budget;
        budget.charge_work(self.offsets.len())?;
        let requested = self
            .offsets
            .len()
            .checked_mul(std::mem::size_of::<Fact<'_>>())
            .ok_or_else(|| budget.required_charge_overflow())?;
        budget.preflight_storage(requested)?;
        let mut rows: Vec<Fact<'a>> = Vec::new();
        if rows.try_reserve_exact(self.offsets.len()).is_err() {
            budget.fail(Incomplete::Allocation);
            return Err(Incomplete::Allocation);
        }
        let actual = rows
            .capacity()
            .checked_mul(std::mem::size_of::<Fact<'_>>())
            .ok_or_else(|| budget.required_charge_overflow())?;
        budget.charge_storage(actual)?;
        for offset in &self.offsets {
            let Some(atoms) = self.atoms.get(offset.start..offset.end) else {
                budget.fail(Incomplete::InvalidState);
                return Err(Incomplete::InvalidState);
            };
            rows.push(Fact {
                kind: offset.kind,
                atoms,
            });
        }
        Ok(rows)
    }
}

/// An observed interpreter Drive/Eval task tied to its independently validated
/// original-plan operation. This is only one component of the N1 adapter;
/// queue, completion, slot and terminal proofs are still required.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct InterpreterOperationBinding {
    pub(super) capture_record: usize,
    pub(super) enqueued_record: usize,
    pub(super) enqueued_by_task_record: Option<usize>,
    pub(super) frame: u64,
    pub(super) activation: u32,
    pub(super) parent_activation: u32,
    pub(super) operation: u32,
    pub(super) expression_depth: Option<u64>,
    pub(super) fuel_cut_record: usize,
    pub(super) fuel_before: u64,
    pub(super) fuel_attempted: u64,
    pub(super) fuel_succeeded: bool,
}
pub(super) struct InterpreterOperationBindings {
    rows: Vec<InterpreterOperationBinding>,
    entries: Vec<InterpreterEntryBinding>,
    work: usize,
    storage: usize,
}
impl InterpreterOperationBindings {
    pub(super) fn rows(&self) -> &[InterpreterOperationBinding] {
        &self.rows
    }
    pub(super) fn entries(&self) -> &[InterpreterEntryBinding] {
        &self.entries
    }
    pub(super) fn resources(&self) -> (usize, usize) {
        (self.work, self.storage)
    }
}

/// An actual function-entry fuel gate. A failed entry can lack a child frame;
/// the later terminal proof must distinguish that case from missing evidence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct InterpreterEntryBinding {
    pub(super) invocation_record: Option<usize>,
    pub(super) invocation_enqueued_record: Option<usize>,
    pub(super) caller_frame: Option<u64>,
    pub(super) caller_activation: u32,
    pub(super) call_operation: Option<u32>,
    pub(super) entry_operation: u32,
    pub(super) child_activation: Option<u32>,
    pub(super) fuel_cut_record: usize,
    pub(super) fuel_before: u64,
    pub(super) fuel_attempted: u64,
    pub(super) fuel_succeeded: bool,
}

/// A same-session, plan-bound fuel stop fragment. This deliberately cannot
/// construct a semantic view: suspension/queue ancestry, slots and the full
/// terminal event chain must still be independently replayed.
pub(super) struct InterpreterFuelStop<'b, 's, 'e, 'i, 'p, 'a> {
    _bound: &'b super::super::machine::conformance::n1::SyntheticBoundCapture<'s, 'e, 'i>,
    _plan: &'p super::plan::ValidatedPlan<'p, 'a>,
    pub(super) operation: u32,
    pub(super) activation: u32,
    pub(super) cut_record: usize,
    pub(super) fuel_before: u64,
    pub(super) fuel_attempted: u64,
    pub(super) work: usize,
    pub(super) storage: usize,
}

/// Same-session, approved-plan-linked FA4 depth facts. This is deliberately
/// not a semantic view: complete queue, slot and terminal replay must still
/// validate before any evidence seal or semantic comparison is possible.
pub(super) struct InterpreterDepths<'b, 's, 'e, 'i, 'p, 'a> {
    _bound: &'b super::super::machine::conformance::n1::SyntheticBoundCapture<'s, 'e, 'i>,
    _plan: &'p super::plan::ValidatedPlan<'p, 'a>,
    pub(super) call_maximum: u32,
    pub(super) expression_maximum: u32,
    /// If a depth cut failed, its same-capture cut and original plan owner.
    pub(super) failed_cut_record: Option<usize>,
    pub(super) failed_operation: Option<u32>,
    pub(super) work: usize,
    pub(super) storage: usize,
}

/// An actual same-session publication attached to its executing task and
/// validated activation. Its scalar is still borrowed from the capture;
/// exact N1 producer and destination-slot identities require full replay.
#[derive(Clone, Copy, Debug)]
pub(super) struct InterpreterPublication {
    pub(super) pending_record: usize,
    pub(super) task_record: usize,
    pub(super) enqueued_record: usize,
    pub(super) enqueued_by_task_record: Option<usize>,
    pub(super) storage_cut_record: usize,
    pub(super) result_record: usize,
    pub(super) activation: u32,
    pub(super) succeeded: bool,
}
pub(super) struct InterpreterPublications<'b, 's, 'e, 'i, 'p, 'a> {
    _bound: &'b super::super::machine::conformance::n1::SyntheticBoundCapture<'s, 'e, 'i>,
    _plan: &'p super::plan::ValidatedPlan<'p, 'a>,
    rows: Vec<InterpreterPublication>,
    work: usize,
    storage: usize,
}
impl InterpreterPublications<'_, '_, '_, '_, '_, '_> {
    pub(super) fn rows(&self) -> &[InterpreterPublication] {
        &self.rows
    }
    pub(super) fn resources(&self) -> (usize, usize) {
        (self.work, self.storage)
    }
}

/// A scalar copied from a same-invocation pre-drain witness. This is private
/// projection scratch, not an authoritative slot or a view-validation seal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ConstructorWitnessScalar {
    field: usize,
    nominal: usize,
    value: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ConstructorPartial {
    mask: u16,
    x: i64,
    left: i64,
}

/// The child occurrences are selected by original MIR ordinal, not by their
/// values. Their actual execution records must follow the constructor's
/// evaluation in written order and precede its subsequently executed Record
/// action. Nested work may appear between these records.
fn constructor_child_execution_order(parent: usize, children: [usize; 2], action: usize) -> bool {
    parent < children[0] && children[0] < children[1] && children[1] < action
}

/// Check each borrowed child against the original MIR and nominal range.
/// Nonliteral expressions still need complete value-producer replay.
fn constructor_witness_matches_mir(
    ranges: &[crate::hir::RangeType],
    expression: &crate::hir::TypedExpr,
    witness: ConstructorWitnessScalar,
) -> bool {
    use super::super::machine::conformance::n1::ObservedOperand;
    use crate::hir::{ExprType, RangeTypeId};
    let ExprType::Range(expected) = expression.ty else {
        return false;
    };
    let Some(range) = ranges.get(expected.0) else {
        return false;
    };
    range.id == expected
        && witness.nominal == expected.0
        && witness.value >= range.min
        && witness.value <= range.max
        && trap_operand_matches_expression(
            expression.ty,
            &expression.kind,
            ObservedOperand::Range(RangeTypeId(witness.nominal), witness.value),
        )
}

/// Form only the two observational builder values. The production caller
/// must obtain both scalars from the actual bound capture, independently bind
/// the original MIR field/type identities, and validate child-generation and
/// vacancy events before a view can be constructed. In particular this helper
/// is not an alternative final-record or fixture-constant witness source.
fn constructor_partials_from_witnesses(
    fields: [(usize, usize); 2],
    witnesses: Option<[ConstructorWitnessScalar; 2]>,
) -> Result<[ConstructorPartial; 2], Incomplete> {
    let witnesses = witnesses.ok_or(Incomplete::InvalidState)?;
    let mut values = [0i64; 2];
    let mut mask = 0u16;
    let mut result = [ConstructorPartial {
        mask: 0,
        x: 0,
        left: 0,
    }; 2];
    for ordinal in 0..2 {
        let (field, nominal) = fields[ordinal];
        let witness = witnesses[ordinal];
        if field >= 2
            || witness.field != field
            || witness.nominal != nominal
            || mask & (1u16 << field) != 0
        {
            return Err(Incomplete::InvalidState);
        }
        values[field] = witness.value;
        mask |= 1u16 << field;
        result[ordinal] = ConstructorPartial {
            mask,
            x: values[0],
            left: values[1],
        };
    }
    if result[0].mask != 2 || result[1].mask != 3 {
        return Err(Incomplete::InvalidState);
    }
    Ok(result)
}

/// Same-session FA6 field-copy evidence. This retains the actual pre-drain
/// child witnesses, not just matching serialized builder bytes. It is one
/// non-sealing component: physical slot/generation correspondence, vacancy
/// ordering, complete capture replay and publication remain separate gates.
pub(super) struct InterpreterConstructorEvidence<'b, 's, 'e, 'i, 'p, 'a> {
    _bound: &'b super::super::machine::conformance::n1::SyntheticBoundCapture<'s, 'e, 'i>,
    _plan: &'p super::plan::ValidatedPlan<'p, 'a>,
    _children:
        [super::super::machine::conformance::n1::ObservedConstructorChild<'b, 's, 'e, 'i>; 2],
    operation: u32,
    activation: u32,
    action_record: usize,
    partials: [ConstructorPartial; 2],
    work: usize,
    storage: usize,
}
impl<'b, 's, 'e, 'i, 'p, 'a> InterpreterConstructorEvidence<'b, 's, 'e, 'i, 'p, 'a> {
    pub(super) fn action_record(&self) -> usize {
        self.action_record
    }
    pub(super) fn children(
        &self,
    ) -> &[super::super::machine::conformance::n1::ObservedConstructorChild<'b, 's, 'e, 'i>; 2]
    {
        &self._children
    }
    pub(super) fn partials(&self) -> [(u16, i64, i64); 2] {
        self.partials
            .map(|partial| (partial.mask, partial.x, partial.left))
    }
}

/// Bind an actual selected Record action to its original-MIR constructor,
/// written child occurrences, pre-drain values and prospective final record.
/// The final record is only a cross-check; the PARTIAL payloads are derived
/// from the two borrowed pre-drain witnesses. Missing witnesses never create
/// this component, even if a final record has matching bytes.
pub(super) fn bind_interpreter_constructor<'b, 's, 'e, 'i, 'p, 'a>(
    bound: &'b super::super::machine::conformance::n1::SyntheticBoundCapture<'s, 'e, 'i>,
    validated: &'p super::plan::ValidatedPlan<'p, 'a>,
    action_record: usize,
    limits: ComparisonLimits,
) -> Result<InterpreterConstructorEvidence<'b, 's, 'e, 'i, 'p, 'a>, Incomplete> {
    use super::super::machine::conformance::n1::{ObservedTaskKind, ObservedValue};
    use crate::hir::{ExprKind, ExprType};
    let operations = bind_interpreter_operations(bound, validated, limits)?;
    let (operation_work, operation_storage) = operations.resources();
    let work = limits
        .work
        .checked_sub(operation_work)
        .filter(|n| *n > 0)
        .ok_or(Incomplete::Work)?;
    let storage = limits
        .storage
        .checked_sub(operation_storage)
        .ok_or(Incomplete::UncoveredState)?;
    let tasks = bound.project_tasks(limits.records, work, storage)?;
    let (task_work, task_storage) = tasks.resources();
    // The returned evidence retains two borrowed witnesses and their partial
    // projections. Account for that fixed-size owner in addition to the
    // independently bounded operation/task projection allocations.
    let used_storage = operation_storage
        .checked_add(task_storage)
        .and_then(|bytes| {
            bytes.checked_add(std::mem::size_of::<
                InterpreterConstructorEvidence<'_, '_, '_, '_, '_, '_>,
            >())
        })
        .ok_or(Incomplete::Work)?;
    if used_storage > limits.storage {
        return Err(Incomplete::UncoveredState);
    }
    let mut work = Work(work.checked_sub(task_work).ok_or(Incomplete::Work)?);
    let mut selected_task = None;
    for task in tasks.rows() {
        work.spend()?;
        if task.record_index == action_record && selected_task.replace(task).is_some() {
            return Err(Incomplete::InvalidState);
        }
    }
    let task = selected_task.ok_or(Incomplete::InvalidState)?;
    let ObservedTaskKind::Record {
        record,
        fields: action_fields,
    } = task.kind
    else {
        return Err(Incomplete::InvalidState);
    };
    let parent_record = task
        .enqueued_by_task_record
        .ok_or(Incomplete::InvalidState)?;
    let mut parent = None;
    for row in operations.rows() {
        work.spend()?;
        if row.capture_record == parent_record && parent.replace(row).is_some() {
            return Err(Incomplete::InvalidState);
        }
    }
    let parent = parent.ok_or(Incomplete::InvalidState)?;
    if !parent.fuel_succeeded
        || parent.frame != task.frame
        || parent.capture_record >= action_record
    {
        return Err(Incomplete::InvalidState);
    }
    let plan = validated.plan();
    let operation = plan
        .operations
        .get(usize::try_from(parent.operation).map_err(|_| Incomplete::InvalidState)?)
        .ok_or(Incomplete::InvalidState)?;
    if operation.function != task.function || operation.block != task.block {
        return Err(Incomplete::InvalidState);
    }
    let expression = operation
        .expression
        .as_ref()
        .ok_or(Incomplete::InvalidState)?;
    let ExprKind::RecordConstruct {
        record: expected_record,
        fields,
    } = &expression.kind
    else {
        return Err(Incomplete::InvalidState);
    };
    if *expected_record != record || fields.len() != 2 || operation.children.len() != 2 {
        return Err(Incomplete::InvalidState);
    }
    let mut expected = [(0usize, 0usize); 2];
    let mut child_records = [0usize; 2];
    for ordinal in 0..2 {
        let field = &fields[ordinal];
        let child_index = operation.children[ordinal];
        let child = plan
            .operations
            .get(child_index)
            .ok_or(Incomplete::InvalidState)?;
        let ExprType::Range(range) = field.value.ty else {
            return Err(Incomplete::InvalidState);
        };
        if action_fields[ordinal].0 != field.field
            || child.expression.as_ref() != Some(&field.value)
            || child.contract_site != Some(action_fields[ordinal].1)
        {
            return Err(Incomplete::InvalidState);
        }
        let child_id = u32::try_from(child_index).map_err(|_| Incomplete::InvalidState)?;
        let mut observed = None;
        for row in operations.rows() {
            work.spend()?;
            if row.operation == child_id
                && row.frame == task.frame
                && row.enqueued_by_task_record == Some(parent.capture_record)
                && row.capture_record < action_record
                && row.fuel_succeeded
                && observed.replace(row).is_some()
            {
                return Err(Incomplete::InvalidState);
            }
        }
        child_records[ordinal] = observed.ok_or(Incomplete::InvalidState)?.capture_record;
        expected[ordinal] = (field.field.0, range.0);
    }
    if !constructor_child_execution_order(parent.capture_record, child_records, action_record) {
        return Err(Incomplete::InvalidState);
    }
    let (children, witness_work) = bound.constructor_children(action_record, work.0)?;
    work.0 = work.0.checked_sub(witness_work).ok_or(Incomplete::Work)?;
    for (ordinal, child) in children.iter().enumerate() {
        if child.action_record != action_record
            || child.frame != task.frame
            || child.record != record
            || child.ordinal != ordinal
            || (child.field.0, child.nominal.0) != expected[ordinal]
            || child.cut_record != children[0].cut_record
            || child.pending_record != children[0].pending_record
        {
            return Err(Incomplete::InvalidState);
        }
    }
    let witnesses = [
        ConstructorWitnessScalar {
            field: children[0].field.0,
            nominal: children[0].nominal.0,
            value: *children[0].value,
        },
        ConstructorWitnessScalar {
            field: children[1].field.0,
            nominal: children[1].nominal.0,
            value: *children[1].value,
        },
    ];
    for (ordinal, witness) in witnesses.iter().copied().enumerate() {
        work.spend()?;
        if !constructor_witness_matches_mir(
            plan.executable.program.ranges(),
            &fields[ordinal].value,
            witness,
        ) {
            return Err(Incomplete::InvalidState);
        }
    }
    let partials = constructor_partials_from_witnesses(expected, Some(witnesses))?;
    let actual = bound.observed_value(children[0].pending_record, work.0)?;
    work.0 = work
        .0
        .checked_sub(bound.projection_index_len())
        .ok_or(Incomplete::Work)?;
    match actual {
        ObservedValue::State {
            first,
            second,
            mask,
        } if mask == 3 && *first == partials[1].x as u64 && *second == partials[1].left as u64 => {
            ()
        }
        _ => return Err(Incomplete::InvalidState),
    }
    Ok(InterpreterConstructorEvidence {
        _bound: bound,
        _plan: validated,
        _children: children,
        operation: parent.operation,
        activation: parent.activation,
        action_record,
        partials,
        work: limits.work.checked_sub(work.0).ok_or(Incomplete::Work)?,
        storage: used_storage,
    })
}

/// Coverage of this capture's actually selected constructor actions. Each
/// completed field-copy action retains its own same-session witnesses. An
/// action stopped by its first field-storage cut has no field-copy witness;
/// that exception is admitted only from the same capture's failed terminal.
/// This token is not a validated view: complete operation/slot/terminal
/// replay must still consume it before any future view may be sealed.
pub(super) struct InterpreterConstructorCoverage<'b, 's, 'e, 'i, 'p, 'a> {
    _bound: &'b super::super::machine::conformance::n1::SyntheticBoundCapture<'s, 'e, 'i>,
    _plan: &'p super::plan::ValidatedPlan<'p, 'a>,
    rows: Vec<InterpreterConstructorEvidence<'b, 's, 'e, 'i, 'p, 'a>>,
    failed_first_cut: Option<usize>,
    work: usize,
    storage: usize,
}
impl<'b, 's, 'e, 'i, 'p, 'a> InterpreterConstructorCoverage<'b, 's, 'e, 'i, 'p, 'a> {
    pub(super) fn rows(&self) -> &[InterpreterConstructorEvidence<'b, 's, 'e, 'i, 'p, 'a>] {
        &self.rows
    }
    pub(super) fn failed_first_cut(&self) -> Option<usize> {
        self.failed_first_cut
    }
    pub(super) fn resources(&self) -> (usize, usize) {
        (self.work, self.storage)
    }
}

/// Classify the actual selected Record action's first field-storage cut.
/// The caller obtains the task, cuts and terminal independently from the same
/// bound capture. This is a necessary component, not a constructor or view
/// seal; the original-MIR association is checked separately by the caller.
fn constructor_field_cut(
    task: &super::super::machine::conformance::n1::ObservedTask,
    next_task: Option<usize>,
    cuts: &[super::super::machine::conformance::n1::ObservedCut],
    field_bytes: usize,
    terminal_tag: u32,
    terminal_failed: Option<usize>,
    terminal_frame: Option<super::super::machine::conformance::n1::ObservedFinalFrame>,
    work: &mut Work,
) -> Result<Option<usize>, Incomplete> {
    use super::super::machine::conformance::n1::{ObservedCutKind, ObservedTaskKind};
    if !matches!(task.kind, ObservedTaskKind::Record { .. }) || field_bytes == 0 {
        return Err(Incomplete::InvalidState);
    }
    let mut selected = None;
    for cut in cuts {
        work.spend()?;
        if cut.record_index > task.record_index
            && next_task.map_or(true, |end| cut.record_index < end)
        {
            selected = Some(*cut);
            break;
        }
    }
    let first = selected.ok_or(Incomplete::InvalidState)?;
    if first.kind != ObservedCutKind::Storage(field_bytes) {
        return Err(Incomplete::InvalidState);
    }
    let prospective = first
        .actual_storage
        .checked_add(field_bytes)
        .ok_or(Incomplete::InvalidState)?;
    if prospective <= first.limits.working_storage {
        return Ok(None);
    }
    let frame = terminal_frame.ok_or(Incomplete::InvalidState)?;
    if terminal_tag != 7
        || next_task.is_some()
        || terminal_failed != Some(first.record_index)
        || frame.raw_frame != task.frame
        || frame.function != task.function
        || frame.block != task.block
        || frame.statement != task.statement
    {
        return Err(Incomplete::InvalidState);
    }
    Ok(Some(first.record_index))
}

/// Bind every selected Record action to its actual two pre-drain operands.
/// The one possible omitted binding is a terminal failure of that action's
/// first, original-schedule field-storage reservation, before any drain or
/// builder partial. No final-record value can supply a missing witness.
pub(super) fn bind_all_interpreter_constructors<'b, 's, 'e, 'i, 'p, 'a>(
    bound: &'b super::super::machine::conformance::n1::SyntheticBoundCapture<'s, 'e, 'i>,
    validated: &'p super::plan::ValidatedPlan<'p, 'a>,
    limits: ComparisonLimits,
) -> Result<InterpreterConstructorCoverage<'b, 's, 'e, 'i, 'p, 'a>, Incomplete> {
    use super::super::machine::conformance::n1::ObservedTaskKind;
    let contract = bound.contract();
    let plan = validated.plan();
    if !std::ptr::eq(contract.executable, plan.executable) || contract.entry() != plan.root {
        return Err(Incomplete::Authority);
    }
    if limits.records == 0
        || limits.records > 1_048_576
        || limits.nodes == 0
        || limits.nodes > 1_048_576
        || limits.work == 0
        || limits.work > 100_000_000
        || limits.storage > 268_435_456
    {
        return Err(Incomplete::Admission);
    }
    let admitted = bound.comparison_limits();
    if limits.records > admitted.records
        || limits.nodes > admitted.nodes
        || limits.work > admitted.work
        || limits.storage > admitted.storage
    {
        return Err(Incomplete::Admission);
    }
    let (prior_work, prior_storage) = bound.resources();
    let available_work = limits
        .work
        .checked_sub(prior_work)
        .filter(|n| *n > 0)
        .ok_or(Incomplete::Work)?;
    let owner_storage =
        std::mem::size_of::<InterpreterConstructorCoverage<'_, '_, '_, '_, '_, '_>>();
    let available_storage = limits
        .storage
        .checked_sub(prior_storage)
        .and_then(|n| n.checked_sub(owner_storage))
        .ok_or(Incomplete::UncoveredState)?;
    let tasks = bound.project_tasks(limits.records, available_work, available_storage)?;
    let (task_work, task_storage) = tasks.resources();
    let mut work = Work(
        available_work
            .checked_sub(task_work)
            .ok_or(Incomplete::Work)?,
    );
    let remaining = available_storage
        .checked_sub(task_storage)
        .ok_or(Incomplete::UncoveredState)?;
    let cut_work_limit = (work.0 > 0).then_some(work.0).ok_or(Incomplete::Work)?;
    let cuts = bound.project_cuts(limits.records, cut_work_limit, remaining)?;
    let (cut_work, cut_storage) = cuts.resources();
    work.0 = work.0.checked_sub(cut_work).ok_or(Incomplete::Work)?;
    let remaining = remaining
        .checked_sub(cut_storage)
        .ok_or(Incomplete::UncoveredState)?;
    let mut count = 0usize;
    for (index, task) in tasks.rows().iter().enumerate() {
        work.spend()?;
        if index > 0 && tasks.rows()[index - 1].record_index >= task.record_index {
            return Err(Incomplete::InvalidState);
        }
        if matches!(task.kind, ObservedTaskKind::Record { .. }) {
            count = count.checked_add(1).ok_or(Incomplete::Work)?;
        }
    }
    let planned = count
        .checked_mul(std::mem::size_of::<
            InterpreterConstructorEvidence<'_, '_, '_, '_, '_, '_>,
        >())
        .ok_or(Incomplete::Work)?;
    if planned > remaining {
        return Err(Incomplete::UncoveredState);
    }
    let mut rows = Vec::new();
    rows.try_reserve_exact(count)
        .map_err(|_| Incomplete::Allocation)?;
    let row_storage = rows
        .capacity()
        .checked_mul(std::mem::size_of::<
            InterpreterConstructorEvidence<'_, '_, '_, '_, '_, '_>,
        >())
        .ok_or(Incomplete::Work)?;
    let scratch = remaining
        .checked_sub(row_storage)
        .ok_or(Incomplete::UncoveredState)?;
    let terminal_work_limit = (work.0 > 0).then_some(work.0).ok_or(Incomplete::Work)?;
    let terminal = bound.project_terminal(limits.records, terminal_work_limit, scratch)?;
    work.0 = work.0.checked_sub(terminal.work).ok_or(Incomplete::Work)?;
    let terminal_tag = terminal.primary_tag;
    let terminal_failed = terminal.failed_cut;
    let terminal_frame = terminal.final_frame;
    let mut peak_scratch = terminal.storage;
    drop(terminal);
    let mut failed_first_cut = None;
    let bytes = bound.contract().schedule().machine[5]
        .checked_mul(2)
        .ok_or(Incomplete::Work)?;
    for (index, task) in tasks.rows().iter().enumerate() {
        work.spend()?;
        if !matches!(task.kind, ObservedTaskKind::Record { .. }) {
            continue;
        }
        let next = tasks.rows().get(index + 1).map(|item| item.record_index);
        let failed = constructor_field_cut(
            task,
            next,
            cuts.rows(),
            bytes,
            terminal_tag,
            terminal_failed.map(|cut| cut.record_index),
            terminal_frame,
            &mut work,
        )?;
        if let Some(first) = failed {
            if failed_first_cut.replace(first).is_some() {
                return Err(Incomplete::InvalidState);
            }
            // A terminal failure does not waive the original-MIR association:
            // this actual Record task must be the action enqueued by a
            // successful constructor evaluation, with its written children
            // actually reached in order before this first storage cut.
            let nested_work = work
                .0
                .checked_add(prior_work)
                .filter(|_| work.0 > 0)
                .ok_or(Incomplete::Work)?;
            let nested_storage = scratch.checked_add(prior_storage).ok_or(Incomplete::Work)?;
            let nested = ComparisonLimits {
                work: nested_work,
                storage: nested_storage,
                ..limits
            };
            let operations = bind_interpreter_operations(bound, validated, nested)?;
            let (operation_work, operation_storage) = operations.resources();
            work.0 = work
                .0
                .checked_sub(
                    operation_work
                        .checked_sub(prior_work)
                        .ok_or(Incomplete::Work)?,
                )
                .ok_or(Incomplete::Work)?;
            peak_scratch = peak_scratch.max(
                operation_storage
                    .checked_sub(prior_storage)
                    .ok_or(Incomplete::Work)?,
            );
            let parent_record = task
                .enqueued_by_task_record
                .ok_or(Incomplete::InvalidState)?;
            let mut parent = None;
            for candidate in operations.rows() {
                work.spend()?;
                if candidate.capture_record == parent_record && parent.replace(candidate).is_some()
                {
                    return Err(Incomplete::InvalidState);
                }
            }
            let parent = parent.ok_or(Incomplete::InvalidState)?;
            if !parent.fuel_succeeded
                || parent.frame != task.frame
                || parent.capture_record >= task.record_index
            {
                return Err(Incomplete::InvalidState);
            }
            let op = plan
                .operations
                .get(usize::try_from(parent.operation).map_err(|_| Incomplete::InvalidState)?)
                .ok_or(Incomplete::InvalidState)?;
            let Some(crate::hir::TypedExpr {
                kind: crate::hir::ExprKind::RecordConstruct { record, fields },
                ..
            }) = op.expression.as_ref()
            else {
                return Err(Incomplete::InvalidState);
            };
            let ObservedTaskKind::Record {
                record: actual_record,
                fields: actual_fields,
            } = task.kind
            else {
                return Err(Incomplete::InvalidState);
            };
            if op.function != task.function
                || op.block != task.block
                || *record != actual_record
                || fields.len() != 2
                || op.children.len() != 2
            {
                return Err(Incomplete::InvalidState);
            }
            let mut child_records = [0usize; 2];
            for ordinal in 0..2 {
                let child = plan
                    .operations
                    .get(op.children[ordinal])
                    .ok_or(Incomplete::InvalidState)?;
                if actual_fields[ordinal].0 != fields[ordinal].field
                    || child.expression.as_ref() != Some(&fields[ordinal].value)
                    || child.contract_site != Some(actual_fields[ordinal].1)
                {
                    return Err(Incomplete::InvalidState);
                }
                let child_id =
                    u32::try_from(op.children[ordinal]).map_err(|_| Incomplete::InvalidState)?;
                let mut seen = None;
                for candidate in operations.rows() {
                    work.spend()?;
                    if candidate.operation == child_id
                        && candidate.frame == task.frame
                        && candidate.enqueued_by_task_record == Some(parent.capture_record)
                        && candidate.capture_record < task.record_index
                        && candidate.fuel_succeeded
                        && seen.replace(candidate.capture_record).is_some()
                    {
                        return Err(Incomplete::InvalidState);
                    }
                }
                child_records[ordinal] = seen.ok_or(Incomplete::InvalidState)?;
            }
            if !constructor_child_execution_order(
                parent.capture_record,
                child_records,
                task.record_index,
            ) {
                return Err(Incomplete::InvalidState);
            }
            continue;
        }
        // The nested binding rechecks the same prior capture accounting. Add
        // that prior charge back to its limit, then subtract it from its
        // reported usage so it is charged exactly once by this aggregate.
        let nested_work = work
            .0
            .checked_add(prior_work)
            .filter(|_| work.0 > 0)
            .ok_or(Incomplete::Work)?;
        let nested_storage = scratch.checked_add(prior_storage).ok_or(Incomplete::Work)?;
        let nested = ComparisonLimits {
            work: nested_work,
            storage: nested_storage,
            ..limits
        };
        let evidence = bind_interpreter_constructor(bound, validated, task.record_index, nested)?;
        let binding_work = evidence
            .work
            .checked_sub(prior_work)
            .ok_or(Incomplete::Work)?;
        let binding_storage = evidence
            .storage
            .checked_sub(prior_storage)
            .ok_or(Incomplete::Work)?;
        work.0 = work.0.checked_sub(binding_work).ok_or(Incomplete::Work)?;
        peak_scratch = peak_scratch.max(binding_storage);
        rows.push(evidence);
    }
    let storage = prior_storage
        .checked_add(owner_storage)
        .and_then(|n| n.checked_add(task_storage))
        .and_then(|n| n.checked_add(cut_storage))
        .and_then(|n| n.checked_add(row_storage))
        .and_then(|n| n.checked_add(peak_scratch))
        .ok_or(Incomplete::Work)?;
    let failed_count = if failed_first_cut.is_some() { 1 } else { 0 };
    if storage > limits.storage {
        return Err(Incomplete::UncoveredState);
    }
    if rows.len().checked_add(failed_count) != Some(count) {
        return Err(Incomplete::InvalidState);
    }
    Ok(InterpreterConstructorCoverage {
        _bound: bound,
        _plan: validated,
        rows,
        failed_first_cut,
        work: limits.work.checked_sub(work.0).ok_or(Incomplete::Work)?,
        storage,
    })
}

/// Final interpreter slot linked to its actually surviving activation, but
/// not yet to an N1 slot generation or a complete transition history.
#[derive(Clone, Copy, Debug)]
pub(super) struct InterpreterFinalSlot {
    pub(super) activation: u32,
    pub(super) function: crate::hir::FunctionId,
    pub(super) slot: super::super::machine::conformance::n1::ObservedFinalSlot,
}
pub(super) struct InterpreterFinalSlots<'b, 's, 'e, 'i, 'p, 'a> {
    _bound: &'b super::super::machine::conformance::n1::SyntheticBoundCapture<'s, 'e, 'i>,
    _plan: &'p super::plan::ValidatedPlan<'p, 'a>,
    rows: Vec<InterpreterFinalSlot>,
    work: usize,
    storage: usize,
}
impl InterpreterFinalSlots<'_, '_, '_, '_, '_, '_> {
    pub(super) fn rows(&self) -> &[InterpreterFinalSlot] {
        &self.rows
    }
    pub(super) fn resources(&self) -> (usize, usize) {
        (self.work, self.storage)
    }
}

pub(super) fn bind_interpreter_final_slots<'b, 's, 'e, 'i, 'p, 'a>(
    bound: &'b super::super::machine::conformance::n1::SyntheticBoundCapture<'s, 'e, 'i>,
    validated: &'p super::plan::ValidatedPlan<'p, 'a>,
    limits: ComparisonLimits,
) -> Result<InterpreterFinalSlots<'b, 's, 'e, 'i, 'p, 'a>, Incomplete> {
    let operations = bind_interpreter_operations(bound, validated, limits)?;
    let (operation_work, operation_storage) = operations.resources();
    let work = limits
        .work
        .checked_sub(operation_work)
        .filter(|n| *n > 0)
        .ok_or(Incomplete::Work)?;
    let storage = limits
        .storage
        .checked_sub(operation_storage)
        .ok_or(Incomplete::UncoveredState)?;
    let slots = bound.project_final_slots(limits.nodes, work, storage)?;
    let (slot_work, slot_storage) = slots.resources();
    let work = work
        .checked_sub(slot_work)
        .filter(|n| *n > 0)
        .ok_or(Incomplete::Work)?;
    let storage = storage
        .checked_sub(slot_storage)
        .ok_or(Incomplete::UncoveredState)?;
    let activations = bound.project_activations(limits.nodes, work, storage)?;
    let (activation_work, activation_storage) = activations.resources();
    let mut work = Work(work.checked_sub(activation_work).ok_or(Incomplete::Work)?);
    let storage = storage
        .checked_sub(activation_storage)
        .ok_or(Incomplete::UncoveredState)?;
    let needed = slots
        .rows()
        .len()
        .checked_mul(std::mem::size_of::<InterpreterFinalSlot>())
        .ok_or(Incomplete::Work)?;
    if needed > storage {
        return Err(Incomplete::UncoveredState);
    }
    let mut rows: Vec<InterpreterFinalSlot> = Vec::new();
    rows.try_reserve_exact(slots.rows().len())
        .map_err(|_| Incomplete::Allocation)?;
    let rows_storage = rows
        .capacity()
        .checked_mul(std::mem::size_of::<InterpreterFinalSlot>())
        .ok_or(Incomplete::Work)?;
    if rows_storage > storage {
        return Err(Incomplete::UncoveredState);
    }
    for slot in slots.rows() {
        work.spend()?;
        let mut activation = None;
        for candidate in activations.rows() {
            work.spend()?;
            if candidate.raw_frame == slot.frame {
                if activation.replace(candidate).is_some() {
                    return Err(Incomplete::InvalidState);
                }
            }
        }
        let activation = activation.ok_or(Incomplete::InvalidState)?;
        if activation.final_depth.is_none() {
            return Err(Incomplete::InvalidState);
        }
        for prior in &rows {
            work.spend()?;
            if prior.activation == activation.activation && prior.slot.place == slot.place {
                return Err(Incomplete::InvalidState);
            }
        }
        rows.push(InterpreterFinalSlot {
            activation: activation.activation,
            function: activation.function,
            slot: *slot,
        });
    }
    let used_storage = operation_storage
        .checked_add(slot_storage)
        .and_then(|n| n.checked_add(activation_storage))
        .and_then(|n| n.checked_add(rows_storage))
        .ok_or(Incomplete::Work)?;
    Ok(InterpreterFinalSlots {
        _bound: bound,
        _plan: validated,
        rows,
        work: limits.work.checked_sub(work.0).ok_or(Incomplete::Work)?,
        storage: used_storage,
    })
}

/// Bind every actually observed publication to the latest executing task,
/// same-frame activation, and that publication's own retained storage cut.
/// A failed reserve remains a failed publication, not a successful slot.
pub(super) fn bind_interpreter_publications<'b, 's, 'e, 'i, 'p, 'a>(
    bound: &'b super::super::machine::conformance::n1::SyntheticBoundCapture<'s, 'e, 'i>,
    validated: &'p super::plan::ValidatedPlan<'p, 'a>,
    limits: ComparisonLimits,
) -> Result<InterpreterPublications<'b, 's, 'e, 'i, 'p, 'a>, Incomplete> {
    use super::super::machine::conformance::n1::ObservedCutKind;
    let operations = bind_interpreter_operations(bound, validated, limits)?;
    let (operation_work, operation_storage) = operations.resources();
    let work = limits
        .work
        .checked_sub(operation_work)
        .filter(|n| *n > 0)
        .ok_or(Incomplete::Work)?;
    let storage = limits
        .storage
        .checked_sub(operation_storage)
        .ok_or(Incomplete::UncoveredState)?;
    let publications = bound.project_publications(limits.records, work, storage)?;
    let (publication_work, publication_storage) = publications.resources();
    let work = work
        .checked_sub(publication_work)
        .filter(|n| *n > 0)
        .ok_or(Incomplete::Work)?;
    let storage = storage
        .checked_sub(publication_storage)
        .ok_or(Incomplete::UncoveredState)?;
    let tasks = bound.project_tasks(limits.records, work, storage)?;
    let (task_work, task_storage) = tasks.resources();
    let work = work
        .checked_sub(task_work)
        .filter(|n| *n > 0)
        .ok_or(Incomplete::Work)?;
    let storage = storage
        .checked_sub(task_storage)
        .ok_or(Incomplete::UncoveredState)?;
    let activations = bound.project_activations(limits.nodes, work, storage)?;
    let (activation_work, activation_storage) = activations.resources();
    let work = work
        .checked_sub(activation_work)
        .filter(|n| *n > 0)
        .ok_or(Incomplete::Work)?;
    let storage = storage
        .checked_sub(activation_storage)
        .ok_or(Incomplete::UncoveredState)?;
    let cuts = bound.project_cuts(limits.records, work, storage)?;
    let (cut_work, cut_storage) = cuts.resources();
    let mut work = Work(work.checked_sub(cut_work).ok_or(Incomplete::Work)?);
    let storage = storage
        .checked_sub(cut_storage)
        .ok_or(Incomplete::UncoveredState)?;
    let needed = publications
        .rows()
        .len()
        .checked_mul(std::mem::size_of::<InterpreterPublication>())
        .ok_or(Incomplete::Work)?;
    if needed > storage {
        return Err(Incomplete::UncoveredState);
    }
    let mut rows = Vec::new();
    rows.try_reserve_exact(publications.rows().len())
        .map_err(|_| Incomplete::Allocation)?;
    let rows_storage = rows
        .capacity()
        .checked_mul(std::mem::size_of::<InterpreterPublication>())
        .ok_or(Incomplete::Work)?;
    if rows_storage > storage {
        return Err(Incomplete::UncoveredState);
    }
    for publication in publications.rows() {
        work.spend()?;
        let mut task = None;
        for candidate in tasks.rows() {
            work.spend()?;
            if candidate.record_index < publication.pending_record {
                task = Some(candidate);
            }
        }
        let task = task.ok_or(Incomplete::InvalidState)?;
        if task.frame != publication.frame {
            return Err(Incomplete::InvalidState);
        }
        let mut activation = None;
        for candidate in activations.rows() {
            work.spend()?;
            if candidate.raw_frame == publication.frame {
                if activation.replace(candidate).is_some() {
                    return Err(Incomplete::InvalidState);
                }
            }
        }
        let activation = activation.ok_or(Incomplete::InvalidState)?;
        if activation.function != task.function || activation.first_record > task.record_index {
            return Err(Incomplete::InvalidState);
        }
        let mut selected_cut = None;
        for cut in cuts.rows() {
            work.spend()?;
            if cut.record_index == publication.storage_cut_record {
                if selected_cut.replace(cut).is_some() {
                    return Err(Incomplete::InvalidState);
                }
            }
        }
        let cut = selected_cut.ok_or(Incomplete::InvalidState)?;
        let ObservedCutKind::Storage(bytes) = cut.kind else {
            return Err(Incomplete::InvalidState);
        };
        let affordable = cut
            .actual_storage
            .checked_add(bytes)
            .is_some_and(|value| value <= cut.limits.working_storage);
        // Physical allocation may still fail after an affordable logical cut;
        // that cannot make an unaffordable reserve succeed.
        if publication.succeeded && !affordable {
            return Err(Incomplete::InvalidState);
        }
        let scalar_budget = (work.0 > 0).then_some(work.0).ok_or(Incomplete::Work)?;
        let _actual = bound.observed_value(publication.pending_record, scalar_budget)?;
        // observed_value scans at most the retained local index. Charge the
        // whole conservative bound rather than grant free repeated scans.
        let scalar_cost = bound.projection_index_len();
        work.0 = work.0.checked_sub(scalar_cost).ok_or(Incomplete::Work)?;
        rows.push(InterpreterPublication {
            pending_record: publication.pending_record,
            task_record: task.record_index,
            enqueued_record: task.enqueued_record,
            enqueued_by_task_record: task.enqueued_by_task_record,
            storage_cut_record: publication.storage_cut_record,
            result_record: publication.result_record,
            activation: activation.activation,
            succeeded: publication.succeeded,
        });
    }
    let used_storage = operation_storage
        .checked_add(publication_storage)
        .and_then(|n| n.checked_add(task_storage))
        .and_then(|n| n.checked_add(activation_storage))
        .and_then(|n| n.checked_add(cut_storage))
        .and_then(|n| n.checked_add(rows_storage))
        .ok_or(Incomplete::Work)?;
    Ok(InterpreterPublications {
        _bound: bound,
        _plan: validated,
        rows,
        work: limits.work.checked_sub(work.0).ok_or(Incomplete::Work)?,
        storage: used_storage,
    })
}

/// Bind every actual predecessor depth cut to the unique selected work's own
/// fuel observation in this session and fold only successful gates. This
/// checks a necessary component of FA4 independently of any peer or ledger;
/// it is not the complete N1 replay, an expected-state reconstruction or a
/// validated-view constructor.
pub(super) fn bind_interpreter_depths<'b, 's, 'e, 'i, 'p, 'a>(
    bound: &'b super::super::machine::conformance::n1::SyntheticBoundCapture<'s, 'e, 'i>,
    validated: &'p super::plan::ValidatedPlan<'p, 'a>,
    limits: ComparisonLimits,
) -> Result<InterpreterDepths<'b, 's, 'e, 'i, 'p, 'a>, Incomplete> {
    use super::super::machine::conformance::n1::ObservedCutKind;
    let operations = bind_interpreter_operations(bound, validated, limits)?;
    let (operation_work, operation_storage) = operations.resources();
    let available_work = limits
        .work
        .checked_sub(operation_work)
        .filter(|n| *n > 0)
        .ok_or(Incomplete::Work)?;
    let available_storage = limits
        .storage
        .checked_sub(operation_storage)
        .ok_or(Incomplete::UncoveredState)?;
    let cuts = bound.project_cuts(limits.records, available_work, available_storage)?;
    let (cut_work, cut_storage) = cuts.resources();
    let remaining_work = available_work
        .checked_sub(cut_work)
        .filter(|n| *n > 0)
        .ok_or(Incomplete::Work)?;
    let remaining_storage = available_storage
        .checked_sub(cut_storage)
        .ok_or(Incomplete::UncoveredState)?;
    let terminal = bound.project_terminal(limits.records, remaining_work, remaining_storage)?;
    let mut work = Work(
        remaining_work
            .checked_sub(terminal.work)
            .ok_or(Incomplete::Work)?,
    );
    // 1 = call, 2 = expression; the second component carries the expression
    // depth fixed by that actual selected task. The fuel cut remains borrowed
    // from the same capture until its own depth observation is matched.
    let mut pending: Option<(
        u8,
        u64,
        &super::super::machine::conformance::n1::ObservedCut,
        u64,
        u32,
    )> = None;
    let (mut call_maximum, mut expression_maximum) = (0u32, 0u32);
    let mut failed_depth = None;
    // Both binding streams were built in capture order. Merge them with the
    // actual cut stream instead of repeatedly scanning all completed work.
    // Each cursor is consumed exactly once and therefore cannot silently
    // reuse a fuel cut or leave an out-of-order binding unaccounted for.
    let (mut entry_cursor, mut operation_cursor) = (0usize, 0usize);
    for cut in cuts.rows() {
        work.spend()?;
        match cut.kind {
            ObservedCutKind::Fuel => {
                if pending.is_some() {
                    return Err(Incomplete::InvalidState);
                }
                let mut owner: Option<(u8, u64, u64, bool, u32)> = None;
                work.spend()?;
                if let Some(entry) = operations.entries().get(entry_cursor) {
                    if entry.fuel_cut_record < cut.record_index {
                        return Err(Incomplete::InvalidState);
                    }
                    if entry.fuel_cut_record == cut.record_index {
                        if owner
                            .replace((
                                1,
                                0,
                                entry.fuel_attempted,
                                entry.fuel_succeeded,
                                entry.entry_operation,
                            ))
                            .is_some()
                            || entry.fuel_before != cut.fuel_observed
                        {
                            return Err(Incomplete::InvalidState);
                        }
                        entry_cursor = entry_cursor.checked_add(1).ok_or(Incomplete::Work)?;
                    }
                }
                work.spend()?;
                if let Some(operation) = operations.rows().get(operation_cursor) {
                    if operation.fuel_cut_record < cut.record_index {
                        return Err(Incomplete::InvalidState);
                    }
                    if operation.fuel_cut_record == cut.record_index {
                        let (kind, depth) = operation
                            .expression_depth
                            .map_or((0, 0), |depth| (2, depth));
                        if owner
                            .replace((
                                kind,
                                depth,
                                operation.fuel_attempted,
                                operation.fuel_succeeded,
                                operation.operation,
                            ))
                            .is_some()
                            || operation.fuel_before != cut.fuel_observed
                        {
                            return Err(Incomplete::InvalidState);
                        }
                        operation_cursor =
                            operation_cursor.checked_add(1).ok_or(Incomplete::Work)?;
                    }
                }
                let (kind, depth, attempted, succeeded, operation) =
                    owner.ok_or(Incomplete::InvalidState)?;
                if succeeded && kind != 0 {
                    pending = Some((kind, depth, cut, attempted, operation));
                }
            }
            ObservedCutKind::Depth | ObservedCutKind::ExpressionDepth(_) => {
                let (kind, expression_depth, fuel, attempted_fuel, operation) =
                    pending.take().ok_or(Incomplete::InvalidState)?;
                if cut.record_index <= fuel.record_index
                    || cut.fuel_observed != attempted_fuel
                    || cut.frame_count != fuel.frame_count
                    || cut.origin != fuel.origin
                    || cut.origin_tag != fuel.origin_tag
                    || cut.expression != fuel.expression
                    || cut.limits != fuel.limits
                {
                    return Err(Incomplete::InvalidState);
                }
                match (kind, cut.kind) {
                    (1, ObservedCutKind::Depth) => {
                        let attempted = cut
                            .frame_count
                            .checked_add(1)
                            .ok_or(Incomplete::InvalidState)?;
                        let value =
                            u32::try_from(attempted).map_err(|_| Incomplete::InvalidState)?;
                        if attempted <= cut.limits.call_depth {
                            call_maximum = call_maximum.max(value);
                        } else if failed_depth
                            .replace((cut.record_index, operation))
                            .is_some()
                        {
                            return Err(Incomplete::InvalidState);
                        }
                    }
                    (2, ObservedCutKind::ExpressionDepth(actual)) => {
                        if actual == 0 || u64::try_from(actual).ok() != Some(expression_depth) {
                            return Err(Incomplete::InvalidState);
                        }
                        let value = u32::try_from(actual).map_err(|_| Incomplete::InvalidState)?;
                        if actual <= cut.limits.expression_depth {
                            expression_maximum = expression_maximum.max(value);
                        } else if failed_depth
                            .replace((cut.record_index, operation))
                            .is_some()
                        {
                            return Err(Incomplete::InvalidState);
                        }
                    }
                    _ => return Err(Incomplete::InvalidState),
                }
            }
            ObservedCutKind::Start
            | ObservedCutKind::Storage(_)
            | ObservedCutKind::Transition
            | ObservedCutKind::Final
                if pending.is_some() =>
            {
                return Err(Incomplete::InvalidState)
            }
            _ => (),
        }
    }
    if pending.is_some()
        || entry_cursor != operations.entries().len()
        || operation_cursor != operations.rows().len()
        || call_maximum != terminal.successful_call_depth_max
        || expression_maximum != terminal.successful_expression_depth_max
    {
        return Err(Incomplete::InvalidState);
    }
    match (terminal.primary_tag, terminal.failed_cut, failed_depth) {
        (5 | 6, Some(cut), Some((record, _))) if cut.record_index == record => (),
        (5 | 6, _, _) => return Err(Incomplete::InvalidState),
        (_, _, None) => (),
        _ => return Err(Incomplete::InvalidState),
    }
    let storage = operation_storage
        .checked_add(cut_storage)
        .and_then(|n| n.checked_add(terminal.storage))
        .ok_or(Incomplete::Work)?;
    Ok(InterpreterDepths {
        _bound: bound,
        _plan: validated,
        call_maximum,
        expression_maximum,
        failed_cut_record: failed_depth.map(|(record, _)| record),
        failed_operation: failed_depth.map(|(_, operation)| operation),
        work: limits.work.checked_sub(work.0).ok_or(Incomplete::Work)?,
        storage,
    })
}

/// Bind the actual failed fuel cut to exactly one actual reached operation or
/// call entry from the same borrowed predecessor capture and validated plan.
/// No peer, ledger or caller-supplied observation is used as authority.
pub(super) fn bind_interpreter_fuel_stop<'b, 's, 'e, 'i, 'p, 'a>(
    bound: &'b super::super::machine::conformance::n1::SyntheticBoundCapture<'s, 'e, 'i>,
    validated: &'p super::plan::ValidatedPlan<'p, 'a>,
    limits: ComparisonLimits,
) -> Result<InterpreterFuelStop<'b, 's, 'e, 'i, 'p, 'a>, Incomplete> {
    let operations = bind_interpreter_operations(bound, validated, limits)?;
    let (operation_work, operation_storage) = operations.resources();
    let available_work = limits
        .work
        .checked_sub(operation_work)
        .filter(|n| *n > 0)
        .ok_or(Incomplete::Work)?;
    let available_storage = limits
        .storage
        .checked_sub(operation_storage)
        .ok_or(Incomplete::UncoveredState)?;
    let terminal = bound.project_terminal(limits.records, available_work, available_storage)?;
    if terminal.primary_tag != 4 {
        return Err(Incomplete::InvalidState);
    }
    let failed = terminal.failed_cut.ok_or(Incomplete::InvalidState)?;
    if failed.kind != super::super::machine::conformance::n1::ObservedCutKind::Fuel {
        return Err(Incomplete::InvalidState);
    }
    let mut work = available_work
        .checked_sub(terminal.work)
        .ok_or(Incomplete::Work)?;
    let mut selected = None;
    for row in operations.rows() {
        work = work.checked_sub(1).ok_or(Incomplete::Work)?;
        if row.fuel_cut_record == failed.record_index && !row.fuel_succeeded {
            if selected
                .replace((
                    row.operation,
                    row.activation,
                    row.fuel_before,
                    row.fuel_attempted,
                ))
                .is_some()
            {
                return Err(Incomplete::InvalidState);
            }
        }
        if row.capture_record > failed.record_index {
            return Err(Incomplete::InvalidState);
        }
    }
    for entry in operations.entries() {
        work = work.checked_sub(1).ok_or(Incomplete::Work)?;
        if entry.fuel_cut_record == failed.record_index && !entry.fuel_succeeded {
            if selected
                .replace((
                    entry.entry_operation,
                    entry.caller_activation,
                    entry.fuel_before,
                    entry.fuel_attempted,
                ))
                .is_some()
            {
                return Err(Incomplete::InvalidState);
            }
        }
        if entry
            .invocation_record
            .is_some_and(|record| record > failed.record_index)
        {
            return Err(Incomplete::InvalidState);
        }
    }
    let (operation, activation, before, attempted) = selected.ok_or(Incomplete::InvalidState)?;
    if before != failed.fuel_observed || attempted <= failed.limits.steps {
        return Err(Incomplete::InvalidState);
    }
    let storage = operation_storage
        .checked_add(terminal.storage)
        .ok_or(Incomplete::Work)?;
    Ok(InterpreterFuelStop {
        _bound: bound,
        _plan: validated,
        operation,
        activation,
        cut_record: failed.record_index,
        fuel_before: before,
        fuel_attempted: attempted,
        work: limits.work.checked_sub(work).ok_or(Incomplete::Work)?,
        storage,
    })
}

/// Same-session arithmetic fragment, retained independently of every peer.
/// It is not a complete trap slot, suspension-chain or terminal proof.
pub(super) struct InterpreterTrapOperands<'b, 's, 'e, 'i, 'p, 'a> {
    _bound: &'b super::super::machine::conformance::n1::SyntheticBoundCapture<'s, 'e, 'i>,
    _plan: &'p super::plan::ValidatedPlan<'p, 'a>,
    pub(super) operation: u32,
    pub(super) activation: u32,
    pub(super) task_record: usize,
    pub(super) left: super::super::machine::conformance::n1::ObservedOperand,
    pub(super) right: super::super::machine::conformance::n1::ObservedOperand,
    pub(super) range: u32,
    pub(super) computed: i128,
    pub(super) work: usize,
    pub(super) storage: usize,
}

/// Check only the representation and original-MIR scalar identity of one
/// observed arithmetic operand. Range bounds and the operand's complete
/// lifecycle are separate same-invocation validation obligations.
fn trap_operand_matches_expression(
    ty: crate::hir::ExprType,
    expression: &crate::hir::ExprKind,
    operand: super::super::machine::conformance::n1::ObservedOperand,
) -> bool {
    use super::super::machine::conformance::n1::ObservedOperand;
    use crate::hir::{ExprKind, ExprType};
    match (ty, expression, operand) {
        (
            ExprType::IntegerLiteral,
            ExprKind::IntegerLiteral(expected),
            ObservedOperand::Raw(actual),
        ) => *expected == actual,
        (
            ExprType::Range(expected),
            ExprKind::FormedRangeLiteral(value),
            ObservedOperand::Range(actual, observed),
        ) => expected == actual && *value == observed,
        (ExprType::Range(expected), _, ObservedOperand::Range(actual, _)) => expected == actual,
        _ => false,
    }
}

/// Recompute one actual predecessor subtraction trap from the two scalar
/// operands in its immediately preceding validated machine snapshot. The
/// pending action and error belong to the same capture; a peer never enters
/// this validation. Slot generations and terminal ancestry remain separate.
pub(super) fn bind_interpreter_subtraction_trap<'b, 's, 'e, 'i, 'p, 'a>(
    bound: &'b super::super::machine::conformance::n1::SyntheticBoundCapture<'s, 'e, 'i>,
    validated: &'p super::plan::ValidatedPlan<'p, 'a>,
    limits: ComparisonLimits,
) -> Result<InterpreterTrapOperands<'b, 's, 'e, 'i, 'p, 'a>, Incomplete> {
    use super::super::machine::conformance::n1::{
        ObservedOperand, ObservedPrimary, ObservedTaskKind,
    };
    let operations = bind_interpreter_operations(bound, validated, limits)?;
    let (operation_work, operation_storage) = operations.resources();
    let available_work = limits
        .work
        .checked_sub(operation_work)
        .filter(|n| *n > 0)
        .ok_or(Incomplete::Work)?;
    let available_storage = limits
        .storage
        .checked_sub(operation_storage)
        .ok_or(Incomplete::UncoveredState)?;
    let terminal = bound.project_terminal(limits.records, available_work, available_storage)?;
    if terminal.primary_tag != 3 {
        return Err(Incomplete::InvalidState);
    }
    let remaining_work = available_work
        .checked_sub(terminal.work)
        .filter(|n| *n > 0)
        .ok_or(Incomplete::Work)?;
    // Terminal cut scratch has been released; the task projection's peak is
    // compared independently with the same remaining storage allowance.
    let tasks = bound.project_tasks(limits.records, remaining_work, available_storage)?;
    let (task_work, task_storage) = tasks.resources();
    let mut work = remaining_work
        .checked_sub(task_work)
        .ok_or(Incomplete::Work)?;
    let task = tasks.rows().last().ok_or(Incomplete::InvalidState)?;
    let ObservedTaskKind::Binary {
        operation: crate::ast::BinaryOp::Subtract,
        ty: crate::hir::ExprType::Range(task_range),
    } = task.kind
    else {
        return Err(Incomplete::InvalidState);
    };
    let error = match bound.observed_primary()? {
        ObservedPrimary::RangeTrap(error) => error,
        _ => return Err(Incomplete::InvalidState),
    };
    let super::super::ErrorKind::RangeTrap { ty, computed, .. } = &error.kind else {
        return Err(Incomplete::InvalidState);
    };
    if task_range != *ty
        || task.operand_count < 2
        || task.record_index >= terminal.final_cut.record_index
    {
        return Err(Incomplete::InvalidState);
    }
    let [Some(left), Some(right)] = task.top_operands else {
        return Err(Incomplete::InvalidState);
    };
    let numeric = |operand| -> Option<i64> {
        match operand {
            ObservedOperand::Raw(value) => Some(value),
            ObservedOperand::Range(id, value) => {
                let range = validated.plan().executable.program.ranges().get(id.0)?;
                (range.id == id && value >= range.min && value <= range.max).then_some(value)
            }
            _ => None,
        }
    };
    let actual = i128::from(numeric(left).ok_or(Incomplete::InvalidState)?)
        - i128::from(numeric(right).ok_or(Incomplete::InvalidState)?);
    if actual != *computed {
        return Err(Incomplete::InvalidState);
    }
    let mut selected = None;
    for row in operations.rows() {
        work = work.checked_sub(1).ok_or(Incomplete::Work)?;
        let Some(op) = validated.plan().operations.get(row.operation as usize) else {
            return Err(Incomplete::InvalidState);
        };
        let Some(expr) = op.expression.as_ref() else {
            continue;
        };
        if row.frame == task.frame
            && op.function == task.function
            && op.block == task.block
            && row.capture_record < task.record_index
            && row.fuel_succeeded
            && Some(expr.span) == error.expression
            && expr.ty == crate::hir::ExprType::Range(*ty)
            && matches!(
                &expr.kind,
                crate::hir::ExprKind::Binary {
                    op: crate::ast::BinaryOp::Subtract,
                    ..
                }
            )
        {
            if selected.map_or(true, |prior: &InterpreterOperationBinding| {
                prior.capture_record < row.capture_record
            }) {
                selected = Some(row);
            }
        }
    }
    let selected = selected.ok_or(Incomplete::InvalidState)?;
    let expression = validated
        .plan()
        .operations
        .get(selected.operation as usize)
        .and_then(|op| op.expression.as_ref())
        .ok_or(Incomplete::InvalidState)?;
    let crate::hir::ExprKind::Binary {
        op: crate::ast::BinaryOp::Subtract,
        left: expected_left,
        right: expected_right,
    } = &expression.kind
    else {
        return Err(Incomplete::InvalidState);
    };
    if !trap_operand_matches_expression(expected_left.ty, &expected_left.kind, left)
        || !trap_operand_matches_expression(expected_right.ty, &expected_right.kind, right)
    {
        return Err(Incomplete::InvalidState);
    }
    let peak = terminal.storage.max(task_storage);
    let storage = operation_storage
        .checked_add(peak)
        .ok_or(Incomplete::Work)?;
    Ok(InterpreterTrapOperands {
        _bound: bound,
        _plan: validated,
        operation: selected.operation,
        activation: selected.activation,
        task_record: task.record_index,
        left,
        right,
        range: u32::try_from(ty.0).map_err(|_| Incomplete::InvalidState)?,
        computed: actual,
        work: limits.work.checked_sub(work).ok_or(Incomplete::Work)?,
        storage,
    })
}

fn next_observed_fuel<'a>(
    cuts: &'a [super::super::machine::conformance::n1::ObservedCut],
    cursor: &mut usize,
    after: Option<usize>,
    before: usize,
    work: &mut Work,
) -> Result<&'a super::super::machine::conformance::n1::ObservedCut, Incomplete> {
    use super::super::machine::conformance::n1::ObservedCutKind;
    while *cursor < cuts.len() && after.is_some_and(|index| cuts[*cursor].record_index <= index) {
        work.spend()?;
        *cursor += 1;
    }
    let mut selected = None;
    while *cursor < cuts.len() && cuts[*cursor].record_index < before {
        work.spend()?;
        let cut = &cuts[*cursor];
        if cut.kind == ObservedCutKind::Fuel && selected.replace(cut).is_some() {
            return Err(Incomplete::InvalidState);
        }
        *cursor += 1;
    }
    selected.ok_or(Incomplete::InvalidState)
}

fn fuel_attempt(
    cut: &super::super::machine::conformance::n1::ObservedCut,
    fuel_unit: u64,
) -> Result<(u64, bool), Incomplete> {
    if fuel_unit == 0 {
        return Err(Incomplete::InvalidState);
    }
    let attempted = cut
        .fuel_observed
        .checked_add(fuel_unit)
        .ok_or(Incomplete::InvalidState)?;
    if cut.terminal || cut.fuel_observed > cut.limits.steps {
        return Err(Incomplete::InvalidState);
    }
    Ok((attempted, attempted <= cut.limits.steps))
}

/// Check a selected task's retained fuel-cut origin against its enclosing
/// original MIR, rather than treating an expression's contract-site span as
/// the machine's origin span. The expression and its origin are distinct.
fn operation_fuel_origin(
    cut: &super::super::machine::conformance::n1::ObservedCut,
    block: &super::plan::PlanBlock,
    operation: &super::plan::PlanOperation,
    expression: Option<crate::lexer::Span>,
) -> Result<(), Incomplete> {
    use crate::mir::{OriginKind, Statement};
    let origin = if let Some(statement) = block.statements.get(operation.statement) {
        let span = match statement {
            Statement::BindResult { pattern_origin, .. } => *pattern_origin,
            Statement::CallNoValue { span, .. }
            | Statement::CopyReferenceFieldAssign { span, .. }
            | Statement::CopyFieldAssign { span, .. }
            | Statement::Assign { span, .. }
            | Statement::ReplaceOwned { span, .. }
            | Statement::Let { span, .. }
            | Statement::DerefAssign { span, .. } => *span,
        };
        crate::mir::Origin {
            span,
            kind: OriginKind::Statement,
        }
    } else if operation.statement == block.statements.len() {
        block.origin
    } else {
        return Err(Incomplete::InvalidState);
    };
    let tag = match origin.kind {
        OriginKind::FunctionBoundary => 1,
        OriginKind::Statement => 2,
        OriginKind::If => 3,
        OriginKind::While => 4,
        _ => return Err(Incomplete::InvalidState),
    };
    if cut.origin != origin.span || cut.origin_tag != tag || cut.expression != expression {
        return Err(Incomplete::InvalidState);
    }
    Ok(())
}

fn selected_task_fuel_origin(
    task: &super::super::machine::conformance::n1::ObservedTask,
    cut: &super::super::machine::conformance::n1::ObservedCut,
) -> Result<(), Incomplete> {
    use crate::mir::OriginKind;
    let tag = match task.origin_kind {
        OriginKind::FunctionBoundary => 1,
        OriginKind::Statement => 2,
        OriginKind::If => 3,
        OriginKind::While => 4,
        _ => return Err(Incomplete::InvalidState),
    };
    if task.origin_span != cut.origin
        || tag != cut.origin_tag
        || task.expression_span != cut.expression
    {
        return Err(Incomplete::InvalidState);
    }
    Ok(())
}

/// Connect selected predecessor Drive/Eval actions to the original plan.
/// Actual frame and cursor come from the retained capture, not the ledger or
/// a peer. This cannot create a view until all other actions, queue edges,
/// cuts, values, association and terminal facts have independently validated.
pub(super) fn bind_interpreter_operations(
    bound: &super::super::machine::conformance::n1::SyntheticBoundCapture<'_, '_, '_>,
    validated: &super::plan::ValidatedPlan<'_, '_>,
    limits: ComparisonLimits,
) -> Result<InterpreterOperationBindings, Incomplete> {
    use super::super::machine::conformance::n1::ObservedTaskKind;
    let plan = validated.plan();
    let contract = bound.contract();
    if !std::ptr::eq(contract.executable, plan.executable) || contract.entry() != plan.root {
        return Err(Incomplete::Authority);
    }
    if limits.records == 0
        || limits.records > 1_048_576
        || limits.nodes == 0
        || limits.nodes > 1_048_576
        || limits.work == 0
        || limits.work > 100_000_000
        || limits.storage > 268_435_456
    {
        return Err(Incomplete::Admission);
    }
    let admitted = bound.comparison_limits();
    if limits.records > admitted.records
        || limits.nodes > admitted.nodes
        || limits.work > admitted.work
        || limits.storage > admitted.storage
    {
        return Err(Incomplete::Admission);
    }
    let (prior_work, prior_storage) = bound.resources();
    let available_work = limits
        .work
        .checked_sub(prior_work)
        .filter(|work| *work > 0)
        .ok_or(Incomplete::Work)?;
    let available_storage = limits
        .storage
        .checked_sub(prior_storage)
        .ok_or(Incomplete::UncoveredState)?;
    let activations = bound.project_activations(limits.nodes, available_work, available_storage)?;
    let (activation_work, activation_storage) = activations.resources();
    let task_work_limit = available_work
        .checked_sub(activation_work)
        .filter(|work| *work > 0)
        .ok_or(Incomplete::Work)?;
    let task_storage_limit = available_storage
        .checked_sub(activation_storage)
        .ok_or(Incomplete::UncoveredState)?;
    let tasks = bound.project_tasks(limits.records, task_work_limit, task_storage_limit)?;
    let (task_work, task_storage) = tasks.resources();
    let cut_work_limit = task_work_limit
        .checked_sub(task_work)
        .filter(|work| *work > 0)
        .ok_or(Incomplete::Work)?;
    let cut_storage_limit = task_storage_limit
        .checked_sub(task_storage)
        .ok_or(Incomplete::UncoveredState)?;
    let cuts = bound.project_cuts(limits.records, cut_work_limit, cut_storage_limit)?;
    let (cut_work, cut_storage) = cuts.resources();
    let mut work = Work(
        cut_work_limit
            .checked_sub(cut_work)
            .ok_or(Incomplete::Work)?,
    );
    let available = cut_storage_limit
        .checked_sub(cut_storage)
        .ok_or(Incomplete::UncoveredState)?;
    let mut count = 0usize;
    let mut entry_count = 1usize;
    for task in tasks.rows() {
        work.spend()?;
        if matches!(
            task.kind,
            ObservedTaskKind::Drive | ObservedTaskKind::Eval { .. }
        ) {
            count = count.checked_add(1).ok_or(Incomplete::Work)?;
        }
        if matches!(task.kind, ObservedTaskKind::Invoke { .. }) {
            entry_count = entry_count.checked_add(1).ok_or(Incomplete::Work)?;
        }
    }
    let minimum = count
        .checked_mul(std::mem::size_of::<InterpreterOperationBinding>())
        .and_then(|size| {
            entry_count
                .checked_mul(std::mem::size_of::<InterpreterEntryBinding>())
                .and_then(|entries| size.checked_add(entries))
        })
        .ok_or(Incomplete::Work)?;
    if minimum > available {
        return Err(Incomplete::UncoveredState);
    }
    let mut rows = Vec::new();
    rows.try_reserve_exact(count)
        .map_err(|_| Incomplete::Allocation)?;
    let mut entries = Vec::new();
    entries
        .try_reserve_exact(entry_count)
        .map_err(|_| Incomplete::Allocation)?;
    let row_storage = rows
        .capacity()
        .checked_mul(std::mem::size_of::<InterpreterOperationBinding>())
        .and_then(|size| {
            entries
                .capacity()
                .checked_mul(std::mem::size_of::<InterpreterEntryBinding>())
                .and_then(|entry_bytes| size.checked_add(entry_bytes))
        })
        .ok_or(Incomplete::Work)?;
    if row_storage > available {
        return Err(Incomplete::UncoveredState);
    }
    let mut cut_cursor = 0usize;
    let first_task = tasks
        .rows()
        .first()
        .map_or(usize::MAX, |task| task.record_index);
    let root_cut = next_observed_fuel(cuts.rows(), &mut cut_cursor, None, first_task, &mut work)?;
    let (root_attempted, root_succeeded) = fuel_attempt(root_cut, contract.schema().fuel_unit())?;
    // A zero execution limit belongs to the coordinator's pre-entry reject;
    // even a retained predecessor capture cannot turn it into N1 evidence.
    if root_cut.limits.steps == 0
        || root_cut.limits.working_storage == 0
        || root_cut.limits.call_depth == 0
        || root_cut.limits.expression_depth == 0
        || !root_succeeded
        || root_cut.origin_tag != 1
        || root_cut.origin != plan.executable.program.function(plan.root).span()
    {
        return Err(Incomplete::InvalidState);
    }
    let mut root_entry = None;
    for (index, operation) in plan.operations.iter().enumerate() {
        work.spend()?;
        if operation.function == plan.root && operation.role == super::plan::PlanRole::Entry {
            if root_entry.replace(index).is_some() {
                return Err(Incomplete::InvalidState);
            }
        }
    }
    let mut root_activation = None;
    for activation in activations.rows() {
        work.spend()?;
        if activation.parent_frame.is_none() {
            if root_activation.replace(activation).is_some() {
                return Err(Incomplete::InvalidState);
            }
        }
    }
    if first_task != usize::MAX && root_activation.is_none() {
        return Err(Incomplete::InvalidState);
    }
    if let Some(activation) = root_activation {
        if activation.function != plan.root
            || activation.activation != 1
            || activation.first_record <= root_cut.record_index
            || activation.first_record >= first_task
        {
            return Err(Incomplete::InvalidState);
        }
    }
    entries.push(InterpreterEntryBinding {
        invocation_record: None,
        invocation_enqueued_record: None,
        caller_frame: None,
        caller_activation: 0,
        call_operation: None,
        entry_operation: u32::try_from(root_entry.ok_or(Incomplete::InvalidState)?)
            .map_err(|_| Incomplete::InvalidState)?,
        child_activation: root_activation.map(|activation| activation.activation),
        fuel_cut_record: root_cut.record_index,
        fuel_before: root_cut.fuel_observed,
        fuel_attempted: root_attempted,
        fuel_succeeded: root_succeeded,
    });
    for (task_index, task) in tasks.rows().iter().enumerate() {
        work.spend()?;
        let next_record = tasks
            .rows()
            .get(task_index + 1)
            .map_or(usize::MAX, |next| next.record_index);
        if let ObservedTaskKind::Invoke {
            function: callee,
            arguments,
            callsite,
        } = task.kind
        {
            let mut call = None;
            let mut entry = None;
            for (index, operation) in plan.operations.iter().enumerate() {
                work.spend()?;
                if operation.function == callee && operation.role == super::plan::PlanRole::Entry {
                    if entry.replace(index).is_some() {
                        return Err(Incomplete::InvalidState);
                    }
                }
                if operation.function == task.function && operation.block == task.block {
                    if let Some(expression) = operation.expression.as_ref() {
                        if expression.span == callsite
                            && matches!(&expression.kind,
                            crate::hir::ExprKind::Call { function, arguments: actual }
                                if *function == callee && actual.len() as u64 == arguments)
                        {
                            if call.replace((index, operation)).is_some() {
                                return Err(Incomplete::InvalidState);
                            }
                        }
                    }
                }
            }
            let (call, call_operation) = call.ok_or(Incomplete::InvalidState)?;
            let entry = entry.ok_or(Incomplete::InvalidState)?;
            let mut block = None;
            for function in &plan.functions {
                work.spend()?;
                if function.id != task.function {
                    continue;
                }
                for candidate in &function.blocks {
                    work.spend()?;
                    if candidate.id == task.block && block.replace(candidate).is_some() {
                        return Err(Incomplete::InvalidState);
                    }
                }
            }
            let block = block.ok_or(Incomplete::InvalidState)?;
            let expected_cursor = if call_operation.statement < block.statements.len() {
                call_operation
                    .statement
                    .checked_add(1)
                    .ok_or(Incomplete::Work)?
            } else if call_operation.statement == block.statements.len() {
                call_operation.statement
            } else {
                return Err(Incomplete::InvalidState);
            };
            if expected_cursor != task.statement {
                return Err(Incomplete::InvalidState);
            }
            let call_id = u32::try_from(call).map_err(|_| Incomplete::InvalidState)?;
            let entry_id = u32::try_from(entry).map_err(|_| Incomplete::InvalidState)?;
            let mut relationship = None;
            for relation in &plan.relationships {
                work.spend()?;
                if relation.operation == entry_id
                    && relation.parent_operation == call_id
                    && relation.producer_operation == call_id
                    && relation.operand_ordinal == u16::MAX
                {
                    if relationship.replace(*relation).is_some() {
                        return Err(Incomplete::InvalidState);
                    }
                }
            }
            // `validated` binds the independently checked relationship table;
            // check the particular call-entry fields while charging the scan
            // above rather than performing an uncharged second table walk.
            let relationship = relationship.ok_or(Incomplete::InvalidState)?;
            if relationship.parent_operand_arity != 0
                || relationship.continuation_operation != call_id
                || relationship.selected_target.is_some()
            {
                return Err(Incomplete::InvalidState);
            }
            let fuel_cut = next_observed_fuel(
                cuts.rows(),
                &mut cut_cursor,
                Some(task.record_index),
                next_record,
                &mut work,
            )?;
            operation_fuel_origin(fuel_cut, block, call_operation, Some(callsite))?;
            selected_task_fuel_origin(task, fuel_cut)?;
            let (fuel_attempted, fuel_succeeded) =
                fuel_attempt(fuel_cut, contract.schema().fuel_unit())?;
            let mut caller = None;
            let mut child = None;
            for activation in activations.rows() {
                work.spend()?;
                if activation.raw_frame == task.frame {
                    if caller.replace(activation).is_some() {
                        return Err(Incomplete::InvalidState);
                    }
                }
                if activation.parent_frame == Some(task.frame)
                    && activation.function == callee
                    && activation.first_record > task.record_index
                    && activation.first_record < next_record
                {
                    if child.replace(activation).is_some() {
                        return Err(Incomplete::InvalidState);
                    }
                }
            }
            let caller = caller.ok_or(Incomplete::InvalidState)?;
            if caller.function != task.function
                || caller.first_record > task.record_index
                || (!fuel_succeeded && child.is_some())
            {
                return Err(Incomplete::InvalidState);
            }
            entries.push(InterpreterEntryBinding {
                invocation_record: Some(task.record_index),
                invocation_enqueued_record: Some(task.enqueued_record),
                caller_frame: Some(task.frame),
                caller_activation: caller.activation,
                call_operation: Some(call_id),
                entry_operation: entry_id,
                child_activation: child.map(|activation| activation.activation),
                fuel_cut_record: fuel_cut.record_index,
                fuel_before: fuel_cut.fuel_observed,
                fuel_attempted,
                fuel_succeeded,
            });
            continue;
        }
        let selected_task = match task.kind {
            ObservedTaskKind::Drive => None,
            ObservedTaskKind::Eval { expression, depth } => Some((expression, depth)),
            _ => continue,
        };
        let mut block = None;
        for function in &plan.functions {
            work.spend()?;
            if function.id != task.function {
                continue;
            }
            for candidate in &function.blocks {
                work.spend()?;
                if candidate.id == task.block && block.replace(candidate).is_some() {
                    return Err(Incomplete::InvalidState);
                }
            }
        }
        let block = block.ok_or(Incomplete::InvalidState)?;
        let mut selected = None;
        for (index, operation) in plan.operations.iter().enumerate() {
            work.spend()?;
            let matches = match selected_task {
                Some((expression, _)) => {
                    operation.role == super::plan::PlanRole::Expression
                        && operation.contract_site == Some(expression)
                }
                None => {
                    operation.statement == task.statement
                        && operation.role
                            == (if task.statement < block.statements.len() {
                                super::plan::PlanRole::Statement
                            } else {
                                super::plan::PlanRole::Terminator
                            })
                }
            };
            if matches && operation.function == task.function && operation.block == task.block {
                if selected.replace((index, operation)).is_some() {
                    return Err(Incomplete::InvalidState);
                }
            }
        }
        let (index, operation) = selected.ok_or(Incomplete::InvalidState)?;
        let cursor = if operation.statement < block.statements.len() {
            operation.statement.checked_add(1).ok_or(Incomplete::Work)?
        } else if operation.statement == block.statements.len() {
            operation.statement
        } else {
            return Err(Incomplete::InvalidState);
        };
        let facts = operation.facts.as_ref().ok_or(Incomplete::InvalidState)?;
        let expression_depth = match selected_task {
            Some((_, depth))
                if cursor == task.statement && u64::from(facts.structural_depth) == depth =>
            {
                Some(depth)
            }
            None if operation.statement == task.statement && facts.structural_depth == 0 => None,
            _ => return Err(Incomplete::InvalidState),
        };
        let mut frame = None;
        let mut parent = None;
        for observed in activations.rows() {
            work.spend()?;
            if observed.raw_frame == task.frame {
                if frame.replace(observed).is_some() {
                    return Err(Incomplete::InvalidState);
                }
            }
            if task.parent_frame == Some(observed.raw_frame) {
                if parent.replace(observed).is_some() {
                    return Err(Incomplete::InvalidState);
                }
            }
        }
        let frame = frame.ok_or(Incomplete::InvalidState)?;
        if frame.first_record > task.record_index
            || frame.function != task.function
            || frame.parent_frame != task.parent_frame
        {
            return Err(Incomplete::InvalidState);
        }
        let parent_activation = match (task.parent_frame, parent) {
            (None, None) => 0,
            (Some(_), Some(parent)) if parent.first_record < frame.first_record => {
                parent.activation
            }
            _ => return Err(Incomplete::InvalidState),
        };
        let fuel_cut = next_observed_fuel(
            cuts.rows(),
            &mut cut_cursor,
            Some(task.record_index),
            next_record,
            &mut work,
        )?;
        let observed_expression = match selected_task {
            Some(_) => Some(
                operation
                    .expression
                    .as_ref()
                    .ok_or(Incomplete::InvalidState)?
                    .span,
            ),
            None => None,
        };
        operation_fuel_origin(fuel_cut, block, operation, observed_expression)?;
        if selected_task.is_some() {
            selected_task_fuel_origin(task, fuel_cut)?;
        }
        let (fuel_attempted, fuel_succeeded) =
            fuel_attempt(fuel_cut, contract.schema().fuel_unit())?;
        rows.push(InterpreterOperationBinding {
            capture_record: task.record_index,
            enqueued_record: task.enqueued_record,
            enqueued_by_task_record: task.enqueued_by_task_record,
            frame: task.frame,
            activation: frame.activation,
            parent_activation,
            operation: u32::try_from(index).map_err(|_| Incomplete::InvalidState)?,
            expression_depth,
            fuel_cut_record: fuel_cut.record_index,
            fuel_before: fuel_cut.fuel_observed,
            fuel_attempted,
            fuel_succeeded,
        });
    }
    let used_work = limits.work.checked_sub(work.0).ok_or(Incomplete::Work)?;
    let storage = prior_storage
        .checked_add(activation_storage)
        .and_then(|size| size.checked_add(task_storage))
        .and_then(|size| size.checked_add(cut_storage))
        .and_then(|size| size.checked_add(row_storage))
        .ok_or(Incomplete::Work)?;
    Ok(InterpreterOperationBindings {
        rows,
        entries,
        work: used_work,
        storage,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution) struct ControlledLimits {
    pub(in crate::execution) fuel: u64,
    pub(in crate::execution) storage: u64,
    pub(in crate::execution) call_depth: u32,
    pub(in crate::execution) expression_depth: u32,
}

/// The only possible seal is owned here. The actual interpreter and native
/// constructors have not yet been implemented; neither a synthetic capture,
/// BED-035 validation token, N1 envelope nor partial slot replay may create
/// this seal. The only construction below belongs to the private test module.
struct Seal;
pub(in crate::execution) struct ValidatedExecutionView<'a, 'e> {
    contract: &'a contract::Contract<'e>,
    root: u32,
    fixture_sha256: [u8; 32],
    plan_sha256: [u8; 32],
    contract_sha256: [u8; 32],
    schedule: [u64; 8],
    limits: ControlledLimits,
    // Each engine validates its own product identity and nonzero nonce; neither
    // the product hash nor nonce is an equality requirement between engines.
    product_sha256: [u8; 32],
    nonce: u64,
    facts: &'a [Fact<'a>],
    _seal: Seal,
}

impl<'a, 'e> ValidatedExecutionView<'a, 'e> {
    /// Read-only access is possible only after an engine-specific validator
    /// has issued this view. It provides no way to create or alter a seal.
    pub(in crate::execution) fn facts(&self) -> &[Fact<'a>] {
        self.facts
    }
    pub(in crate::execution) fn root(&self) -> u32 {
        self.root
    }
    pub(in crate::execution) fn limits(&self) -> ControlledLimits {
        self.limits
    }
    /// Check the original approval instance and entry; hashes do not substitute
    /// for the retained authority. This grants no view-construction access.
    pub(in crate::execution) fn matches_contract(&self, expected: &contract::Contract<'_>) -> bool {
        self.root_matches_contract()
            && self.contract.same_approval(expected)
            && self.contract.entry() == expected.entry()
    }

    fn root_matches_contract(&self) -> bool {
        u32::try_from(self.contract.entry().0).ok() == Some(self.root)
    }
}

/// Check the arithmetic fragment of one native trap against that invocation's
/// carrier. The caller must obtain `left` and `right` from the actual replayed
/// producer slots and prove their ordering and custody separately. This
/// necessary check is not a replay proof and cannot construct a view.
pub(super) fn native_subtraction_trap_matches(
    plan: &super::plan::ValidatedPlan<'_, '_>,
    carrier: &super::carrier::N1CarrierV1,
    event_index: usize,
    left: i64,
    right: i64,
) -> bool {
    if !super::events::native_trap_fragments_consistent(plan, carrier, event_index) {
        return false;
    }
    let (low, high) = subtract_halves(left, right);
    carrier.header.trap_lo == low && carrier.header.trap_hi == high
}

fn subtract_halves(left: i64, right: i64) -> (u64, u64) {
    let bits = (i128::from(left) - i128::from(right)) as u128;
    (bits as u64, (bits >> 64) as u64)
}

struct Work(usize);
impl Work {
    fn spend(&mut self) -> Result<(), Incomplete> {
        self.0 = self.0.checked_sub(1).ok_or(Incomplete::Work)?;
        Ok(())
    }
}

/// Bounded injective correspondence; a reference can precede an introduction
/// in a suspension record. Local validation proves the introduction and exact
/// event ordering; this table only checks the cross-engine correspondence.
struct Pairs {
    pairs: Vec<(u32, u32)>,
    max: usize,
}
impl Pairs {
    fn new(max: usize) -> Result<Self, Incomplete> {
        let mut pairs = Vec::new();
        pairs
            .try_reserve_exact(max)
            .map_err(|_| Incomplete::Allocation)?;
        Ok(Self { pairs, max })
    }
    fn relate(&mut self, a: u32, b: u32, work: &mut Work) -> Result<bool, Incomplete> {
        // Zero denotes no activation/work, never an ordinary dynamic identity.
        if a == 0 || b == 0 {
            return Ok(a == b);
        }
        for &(left, right) in &self.pairs {
            work.spend()?;
            if left == a || right == b {
                return Ok(left == a && right == b);
            }
        }
        if self.pairs.len() == self.max {
            return Err(Incomplete::UncoveredState);
        }
        self.pairs.push((a, b));
        Ok(true)
    }
}

fn same_atom(
    a: Atom,
    b: Atom,
    activation: &mut Pairs,
    work_ids: &mut Pairs,
    budget: &mut Work,
) -> Result<bool, Incomplete> {
    budget.spend()?;
    match (a, b) {
        (Atom::Exact(x), Atom::Exact(y)) => Ok(x == y),
        (Atom::Activation(x), Atom::Activation(y)) => activation.relate(x, y, budget),
        // FA3 reserves zero for NO_WORK. NONE32 belongs to operation IDs and
        // must not be silently repurposed as a work-ID sentinel.
        (Atom::Work(x), Atom::Work(y)) => work_ids.relate(x, y, budget),
        (Atom::Slot(x), Atom::Slot(y)) => {
            if x.owner_function != y.owner_function
                || x.role != y.role
                || x.subject != y.subject
                || x.generation != y.generation
                || x.kind != y.kind
                || x.nominal_type != y.nominal_type
            {
                return Ok(false);
            }
            activation.relate(x.activation, y.activation, budget)
        }
        _ => Ok(false),
    }
}

/// Necessary identity constraints, independent of either peer. The local
/// replay additionally proves the slot's origin, generation and transitions.
fn slot_identity_is_well_formed(slot: SlotIdentity) -> bool {
    if slot.activation == 0
        || slot.generation == 0
        || !(1..=9).contains(&slot.role)
        || (slot.role == 8) != (slot.kind == 4)
    {
        return false;
    }
    match slot.kind {
        1 => slot.nominal_type == 0xffff_fffe,
        2 => slot.nominal_type <= 2 || (slot.role == 3 && slot.nominal_type == 0xffff_fffd),
        3 => slot.nominal_type == 0x8000_0000,
        4 => slot.nominal_type <= 2,
        _ => false,
    }
}

fn slot_identity(observation: super::events::SlotObservation) -> Result<SlotIdentity, Incomplete> {
    let slot = SlotIdentity {
        activation: observation.activation,
        owner_function: observation.owner,
        role: observation.role,
        subject: observation.subject,
        generation: observation.generation,
        kind: observation.kind,
        nominal_type: observation.nominal,
    };
    if !slot_identity_is_well_formed(slot) {
        return Err(Incomplete::InvalidState);
    }
    Ok(slot)
}

/// Project the scalar fields of one locally observed native range trap.
/// The caller must obtain `slot` from its own carrier-bound slot replay, and
/// separately prove the selected operation, checked range, arithmetic,
/// association, ordering and terminal ancestry. This fragment creates no
/// validation seal and never consumes evidence from another invocation.
pub(super) fn native_trap_event_atoms(
    event: &super::carrier::N1EventV1,
    slot_index: u16,
    slot: super::events::SlotObservation,
) -> Result<[Atom; 7], Incomplete> {
    if usize::from(slot_index) >= super::carrier::SLOT_CAPACITY
        || event.kind != 12
        || event.subject != u32::from(slot_index)
        || event.function != slot.owner
        || event.operation != slot.subject
        || event.activation != slot.activation
        || slot.role != 8
        || slot.state != 3
        || slot.kind != 4
        || slot.mask != 0
        || event.payload0 != slot.payload0
        || event.payload1 != slot.payload1
    {
        return Err(Incomplete::InvalidState);
    }
    // Retain the native slot's validity as a local obligation. A native-only
    // slot identity is not fabricated in the interpreter's trap observation.
    slot_identity(slot)?;
    trap_event_atoms(
        event.function,
        event.block,
        event.operation,
        event.activation,
        slot.nominal,
        slot.payload0,
        slot.payload1,
    )
}

/// Project a same-session predecessor trap fragment using its own validated
/// original operation, checked range and computed mathematical value. This
/// does not prove full capture/slot/terminal replay or issue a view seal.
pub(super) fn interpreter_trap_event_atoms(
    trap: &InterpreterTrapOperands<'_, '_, '_, '_, '_, '_>,
) -> Result<[Atom; 7], Incomplete> {
    use crate::{
        ast::BinaryOp,
        hir::{ExprKind, ExprType},
    };
    let op = trap
        ._plan
        .plan()
        .operations
        .get(usize::try_from(trap.operation).map_err(|_| Incomplete::InvalidState)?)
        .ok_or(Incomplete::InvalidState)?;
    let expr = op.expression.as_ref().ok_or(Incomplete::InvalidState)?;
    let ExprType::Range(range) = expr.ty else {
        return Err(Incomplete::InvalidState);
    };
    if u32::try_from(range.0).ok() != Some(trap.range)
        || !matches!(
            &expr.kind,
            ExprKind::Binary {
                op: BinaryOp::Subtract,
                ..
            }
        )
    {
        return Err(Incomplete::InvalidState);
    }
    let bits = trap.computed as u128;
    trap_event_atoms(
        u32::try_from(op.function.0).map_err(|_| Incomplete::InvalidState)?,
        u32::try_from(op.block.0).map_err(|_| Incomplete::InvalidState)?,
        trap.operation,
        trap.activation,
        trap.range,
        bits as u64,
        (bits >> 64) as u64,
    )
}

/// Common semantic fields only; local validators separately prove their own
/// source evidence, slot lifecycle and terminal history before comparison.
fn trap_event_atoms(
    function: u32,
    block: u32,
    operation: u32,
    activation: u32,
    range: u32,
    low: u64,
    high: u64,
) -> Result<[Atom; 7], Incomplete> {
    use Atom::{Activation, Exact};
    if activation == 0 || range > 2 {
        return Err(Incomplete::InvalidState);
    }
    Ok([
        Exact(u64::from(function)),
        Exact(u64::from(block)),
        Exact(u64::from(operation)),
        Activation(activation),
        Exact(u64::from(range)),
        Exact(low),
        Exact(high),
    ])
}

/// Normalize one actually replayed slot write. This builds comparison metadata
/// only: a caller must independently bind the transition to its original
/// carrier event and prove the complete plan/queue/cut/terminal history before
/// any view can be sealed.
fn slot_write_atoms(
    event: &super::carrier::N1EventV1,
    transition: &super::events::SlotTransition,
) -> Result<[Atom; 9], Incomplete> {
    use Atom::{Activation, Exact, Slot};
    let slot = (event.subject & 0xffff) as u16;
    let action = event.subject >> 16;
    if event.kind != 7
        || event.sequence != transition.sequence
        || transition.source.is_some()
        || transition.destination != slot
        || !(1..=4).contains(&action)
    {
        return Err(Incomplete::InvalidState);
    }
    let after = transition.destination_after;
    let expected_state = match action {
        1 => 1,
        2 => 2,
        3 => 3,
        4 => 5,
        _ => unreachable!(),
    };
    if after.state != expected_state {
        return Err(Incomplete::InvalidState);
    }
    match action {
        1 if event.payload0
            != (u64::from(after.generation) | (u64::from(after.role) << 32) | (1u64 << 48))
            || event.payload1 != (u64::from(after.subject) | (u64::from(after.nominal) << 32)) =>
        {
            return Err(Incomplete::InvalidState)
        }
        2 | 3 if event.payload0 != after.payload0 || event.payload1 != after.payload1 => {
            return Err(Incomplete::InvalidState)
        }
        4 if event.payload0 != 0 || event.payload1 != 0 => return Err(Incomplete::InvalidState),
        _ => (),
    }
    Ok([
        Exact(u64::from(event.function)),
        Exact(u64::from(event.block)),
        Exact(u64::from(event.operation)),
        Activation(event.activation),
        Slot(slot_identity(after)?),
        Exact(u64::from(action)),
        Exact(u64::from(after.mask)),
        Exact(after.payload0),
        Exact(after.payload1),
    ])
}

/// Normalize one transfer using both semantic identities, not physical carrier
/// indices. The source-before and destination-after facts came from the same
/// slot replay; this routine does not itself confer a validation seal.
fn slot_transfer_atoms(
    event: &super::carrier::N1EventV1,
    transition: &super::events::SlotTransition,
) -> Result<[Atom; 8], Incomplete> {
    use Atom::{Activation, Exact, Slot};
    let source = (event.subject & 0xffff) as u16;
    let destination = (event.subject >> 16) as u16;
    if event.kind != 8
        || event.sequence != transition.sequence
        || source == destination
        || transition.source != Some(source)
        || transition.destination != destination
    {
        return Err(Incomplete::InvalidState);
    }
    let before = transition.source_before.ok_or(Incomplete::InvalidState)?;
    let source_after = transition.source_after.ok_or(Incomplete::InvalidState)?;
    let destination_before = transition.destination_before;
    let after = transition.destination_after;
    let kind = (event.payload1 >> 32) as u32;
    if !(1..=2).contains(&kind)
        || event.payload1 as u32 != after.activation
        || event.payload0 as u32 != before.generation
        || (event.payload0 >> 32) as u32 != after.generation
        || before.state != 3
        || source_after.state != (if kind == 1 { 3 } else { 4 })
        || destination_before.state != 1
        || after.state != 3
        || slot_identity(before)? != slot_identity(source_after)?
        || slot_identity(destination_before)? != slot_identity(after)?
        || (
            before.kind,
            before.nominal,
            before.mask,
            before.payload0,
            before.payload1,
        ) != (
            after.kind,
            after.nominal,
            after.mask,
            after.payload0,
            after.payload1,
        )
        || (before.mask, before.payload0, before.payload1)
            != (
                source_after.mask,
                source_after.payload0,
                source_after.payload1,
            )
    {
        return Err(Incomplete::InvalidState);
    }
    Ok([
        Exact(u64::from(event.function)),
        Exact(u64::from(event.block)),
        Exact(u64::from(event.operation)),
        Activation(event.activation),
        Slot(slot_identity(before)?),
        Slot(slot_identity(after)?),
        Activation(after.activation),
        Exact(u64::from(kind)),
    ])
}

/// Check the canonical event prefixes and fixed atom classes before attempting
/// correspondence. The independently validated projection must also prove
/// completeness and exact values; shape alone never creates a seal.
fn fact_schema(fact: &Fact<'_>) -> bool {
    use Atom::{Activation, Exact, Slot, Work};
    // The largest closed N1 schema is the 11-atom final-census header.
    // Check this before iterating over any caller-provided slice.
    if fact.atoms.len() > 11 {
        return false;
    }
    if fact
        .atoms
        .iter()
        .any(|atom| matches!(atom, Slot(identity) if !slot_identity_is_well_formed(*identity)))
    {
        return false;
    }
    let [Exact(_), Exact(_), Exact(_), Activation(_), rest @ ..] = fact.atoms else {
        return false;
    };
    match fact.kind {
        FactKind::Cut | FactKind::LimitStop => matches!(rest, [Exact(1..=4), Exact(_), Exact(_)]),
        FactKind::Branch | FactKind::ShortCircuit => {
            matches!(rest, [Exact(_), Exact(0..=1), Exact(_)])
        }
        FactKind::Terminal => matches!(rest, [Exact(2..=7), Exact(_), Exact(_)]),
        FactKind::WorkReached => matches!(
            rest,
            [Work(1..), Work(_), Exact(_), Exact(_), Exact(_), Exact(_)]
        ),
        FactKind::WorkSuspend => matches!(
            rest,
            [Work(1..), Work(1..), Exact(_), Exact(_), Exact(1..=3)]
        ),
        FactKind::WorkComplete => matches!(
            rest,
            [
                Work(1..),
                Exact(1..=4),
                Slot(_) | Exact(0),
                Work(_),
                Exact(_)
            ]
        ),
        FactKind::ActivationEnter => matches!(
            rest,
            [
                Activation(_),
                Exact(_),
                Exact(_),
                Exact(_),
                Exact(_),
                Slot(_) | Exact(0)
            ]
        ),
        FactKind::ActivationLeave => matches!(
            rest,
            [
                Activation(_),
                Exact(_),
                Exact(_),
                Exact(_),
                Slot(_) | Exact(0)
            ]
        ),
        FactKind::SlotWrite => {
            matches!(rest, [Slot(_), Exact(1..=4), Exact(_), Exact(_), Exact(_)])
        }
        FactKind::SlotTransfer => matches!(rest, [Slot(_), Slot(_), Activation(_), Exact(1..=2)]),
        FactKind::ReturnDelivery => matches!(rest, [Slot(_), Exact(_), Exact(_), Exact(_)]),
        FactKind::RangeTrap => matches!(rest, [Exact(0..=2), Exact(_), Exact(_)]),
        // These are normalized projection rows, not additional carrier events.
        // Outcome: primary, delivery slot or none, checked-range identity,
        // signed trap low/high. Local validation establishes applicability.
        FactKind::Outcome => matches!(
            rest,
            [
                Exact(2..=7),
                Slot(_) | Exact(0),
                Exact(_),
                Exact(_),
                Exact(_)
            ]
        ),
        // Origin: fixed ABI origin tag and its approved source span.
        FactKind::Origin => matches!(rest, [Exact(1..=4), Exact(_), Exact(_), Exact(_), Exact(_)]),
        // Final census header: 0, frames, values, fuel, storage high-water,
        // call-depth and expression-depth maxima. Slot rows: 1, semantic
        // slot, state, initialized-field mask, value halves. Their count,
        // ordering and correspondence to actual final state are local proofs.
        FactKind::FinalCensus => matches!(
            rest,
            [
                Exact(0),
                Exact(_),
                Exact(_),
                Exact(_),
                Exact(_),
                Exact(_),
                Exact(_)
            ] | [Exact(1), Slot(_), Exact(_), Exact(_), Exact(_), Exact(_)]
        ),
    }
}

/// Compare complete, independently sealed projections only. Association and
/// resource-budget failures are inconclusive; a mismatch in already locally
/// valid semantic facts is Different. Nonce equality is intentionally absent.
pub(in crate::execution) fn compare_views(
    a: &ValidatedExecutionView<'_, '_>,
    b: &ValidatedExecutionView<'_, '_>,
    limits: ComparisonLimits,
) -> Comparison {
    match compare_inner(a, b, limits) {
        Ok(value) => value,
        Err(reason) => Comparison::Inconclusive(reason),
    }
}

fn compare_inner(
    a: &ValidatedExecutionView<'_, '_>,
    b: &ValidatedExecutionView<'_, '_>,
    limits: ComparisonLimits,
) -> Result<Comparison, Incomplete> {
    // Preserve BED-035's admission envelope.  A caller-controlled limit is
    // not a license to allocate unbounded scratch or perform unbounded work.
    if limits.records == 0
        || limits.records > 1_048_576
        || limits.nodes == 0
        || limits.nodes > 1_048_576
        || limits.work == 0
        || limits.work > 100_000_000
        || limits.storage > 268_435_456
    {
        return Err(Incomplete::Admission);
    }
    // FC6 canonical plans include backend identity. Each seal must establish
    // its own plan/product binding; LLVM and C plan digests need not match.
    if !a.matches_contract(b.contract)
        || !b.root_matches_contract()
        || a.fixture_sha256 != b.fixture_sha256
        || a.contract_sha256 != b.contract_sha256
        || a.schedule != b.schedule
        || a.nonce == 0
        || b.nonce == 0
    {
        return Err(Incomplete::Authority);
    }
    if a.limits != b.limits {
        return Err(Incomplete::Admission);
    }
    if a.facts.is_empty() || b.facts.is_empty() {
        return Err(Incomplete::InvalidState);
    }
    if a.facts.len() > limits.records || b.facts.len() > limits.records {
        return Err(Incomplete::Records);
    }
    let bytes = limits
        .nodes
        .checked_mul(std::mem::size_of::<(u32, u32)>())
        .and_then(|n| n.checked_mul(2))
        .ok_or(Incomplete::Work)?;
    if bytes > limits.storage {
        return Err(Incomplete::UncoveredState);
    }
    let mut activation = Pairs::new(limits.nodes)?;
    let mut work_ids = Pairs::new(limits.nodes)?;
    let actual = activation
        .pairs
        .capacity()
        .checked_add(work_ids.pairs.capacity())
        .and_then(|n| n.checked_mul(std::mem::size_of::<(u32, u32)>()))
        .ok_or(Incomplete::Work)?;
    if actual > limits.storage {
        return Err(Incomplete::UncoveredState);
    }
    let mut budget = Work(limits.work);
    for fact in a.facts.iter().chain(b.facts.iter()) {
        budget.spend()?;
        if fact.atoms.len() > 11 {
            return Err(Incomplete::InvalidState);
        }
        for _ in fact.atoms {
            budget.spend()?;
        }
        if !fact_schema(fact) {
            return Err(Incomplete::InvalidState);
        }
    }
    for (index, (left, right)) in a.facts.iter().zip(b.facts).enumerate() {
        budget.spend()?;
        if left.kind != right.kind || left.atoms.len() != right.atoms.len() {
            return Ok(Comparison::Different { record: index });
        }
        for (&x, &y) in left.atoms.iter().zip(right.atoms) {
            if !same_atom(x, y, &mut activation, &mut work_ids, &mut budget)? {
                return Ok(Comparison::Different { record: index });
            }
        }
    }
    if a.facts.len() != b.facts.len() {
        return Ok(Comparison::Different {
            record: a.facts.len().min(b.facts.len()),
        });
    }
    Ok(Comparison::Equal)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constructor_field_cut_uses_actual_capture_at_failure_boundary() {
        use super::super::{admit, carrier::NonceIssuer, fixture::Fixture};
        use crate::execution::{
            machine::conformance::n1::{ObservedCutKind, ObservedTaskKind, SyntheticCaptureGuard},
            machine::conformance::{Limits, Session},
            ExecutionLimits,
        };
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("trap").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let issuer = NonceIssuer::new(2).unwrap();
        for (storage, expected_failure) in [(1199, true), (1264, false)] {
            let issued = issuer.issue_synthetic().unwrap();
            let nonce = issued.value();
            let guard =
                SyntheticCaptureGuard::arm_synthetic(issued, ComparisonLimits::default().work)
                    .unwrap();
            let mut limits = ExecutionLimits::default();
            limits.working_storage = storage;
            let mut session = Session::new(
                &contract,
                limits,
                Limits {
                    records: 262_144,
                    work: 10_000_000,
                    storage: 67_108_864,
                    lineage: 128,
                },
            )
            .unwrap();
            assert!(session.advance().is_err()); // storage failure or the actual range trap
            let bound = guard
                .validate(&session, &contract, nonce, ComparisonLimits::default())
                .unwrap();
            let tasks = bound.project_tasks(4096, 10_000_000, 67_108_864).unwrap();
            let cuts = bound.project_cuts(4096, 10_000_000, 67_108_864).unwrap();
            let terminal = bound
                .project_terminal(4096, 10_000_000, 67_108_864)
                .unwrap();
            let (index, task) = tasks
                .rows()
                .iter()
                .enumerate()
                .find(|(_, task)| matches!(task.kind, ObservedTaskKind::Record { .. }))
                .unwrap();
            let next = tasks.rows().get(index + 1).map(|task| task.record_index);
            let bytes = contract.schedule().machine[5] * 2;
            let mut work = Work(10_000_000);
            let failure = constructor_field_cut(
                task,
                next,
                cuts.rows(),
                bytes,
                terminal.primary_tag,
                terminal.failed_cut.map(|cut| cut.record_index),
                terminal.final_frame,
                &mut work,
            )
            .unwrap();
            assert_eq!(failure.is_some(), expected_failure);
            if let Some(failed) = failure {
                let actual = cuts
                    .rows()
                    .iter()
                    .find(|cut| cut.record_index == failed)
                    .unwrap();
                assert_eq!(actual.kind, ObservedCutKind::Storage(48));
                assert_eq!(actual.actual_storage, 1152);
                assert_eq!(terminal.primary_tag, 7);
                assert!(matches!(
                    bound.constructor_children(task.record_index, 10_000_000),
                    Err(Incomplete::InvalidState)
                ));
                // A matching value elsewhere cannot turn an altered terminal
                // association into an authenticated failed-first-cut case.
                let mut work = Work(10_000_000);
                assert!(matches!(
                    constructor_field_cut(
                        task,
                        next,
                        cuts.rows(),
                        bytes,
                        terminal.primary_tag,
                        Some(failed + 1),
                        terminal.final_frame,
                        &mut work
                    ),
                    Err(Incomplete::InvalidState)
                ));
                let mut work = Work(10_000_000);
                assert!(matches!(
                    constructor_field_cut(
                        task,
                        next,
                        cuts.rows(),
                        bytes,
                        3,
                        Some(failed),
                        terminal.final_frame,
                        &mut work
                    ),
                    Err(Incomplete::InvalidState)
                ));
                let mut work = Work(10_000_000);
                assert!(matches!(
                    constructor_field_cut(
                        task,
                        Some(failed + 1),
                        cuts.rows(),
                        bytes,
                        terminal.primary_tag,
                        Some(failed),
                        terminal.final_frame,
                        &mut work
                    ),
                    Err(Incomplete::InvalidState)
                ));
                let mut work = Work(10_000_000);
                assert!(matches!(
                    constructor_field_cut(
                        task,
                        next,
                        cuts.rows(),
                        bytes,
                        terminal.primary_tag,
                        Some(failed),
                        None,
                        &mut work
                    ),
                    Err(Incomplete::InvalidState)
                ));
                let mut work = Work(10_000_000);
                assert!(matches!(
                    constructor_field_cut(
                        task,
                        next,
                        cuts.rows(),
                        bytes + 1,
                        terminal.primary_tag,
                        Some(failed),
                        terminal.final_frame,
                        &mut work
                    ),
                    Err(Incomplete::InvalidState)
                ));
            } else {
                let (children, _) = bound
                    .constructor_children(task.record_index, 10_000_000)
                    .unwrap();
                assert_eq!((*children[0].value, *children[1].value), (64, 10));
            }
        }
    }

    #[test]
    fn constructor_children_must_have_actual_written_execution_order() {
        // Indices identify actual capture occurrences, independently of
        // whether two values or final record bytes happen to be equal.
        assert!(constructor_child_execution_order(3, [7, 12], 20));
        assert!(!constructor_child_execution_order(3, [12, 7], 20));
        assert!(!constructor_child_execution_order(3, [7, 7], 20));
        assert!(!constructor_child_execution_order(3, [2, 7], 20));
        assert!(!constructor_child_execution_order(3, [7, 20], 20));
    }

    #[test]
    fn constructor_projection_requires_both_child_witnesses() {
        // Component-only controls: these fabricated rows are not an actual
        // Session capture and do not create a valid view.
        let fields = [(1, 1), (0, 0)];
        let left = ConstructorWitnessScalar {
            field: 1,
            nominal: 1,
            value: 64,
        };
        let x = ConstructorWitnessScalar {
            field: 0,
            nominal: 0,
            value: 10,
        };
        assert!(matches!(
            constructor_partials_from_witnesses(fields, None),
            Err(Incomplete::InvalidState)
        ));
        assert_eq!(
            constructor_partials_from_witnesses(fields, Some([left, x])).unwrap(),
            [
                ConstructorPartial {
                    mask: 2,
                    x: 0,
                    left: 64
                },
                ConstructorPartial {
                    mask: 3,
                    x: 10,
                    left: 64
                },
            ]
        );
        assert!(matches!(
            constructor_partials_from_witnesses(fields, Some([x, left])),
            Err(Incomplete::InvalidState)
        ));
        assert!(matches!(
            constructor_partials_from_witnesses(
                fields,
                Some([ConstructorWitnessScalar { nominal: 0, ..left }, x,])
            ),
            Err(Incomplete::InvalidState)
        ));
        let changed = ConstructorWitnessScalar { value: 63, ..left };
        assert_eq!(
            constructor_partials_from_witnesses(fields, Some([changed, x])).unwrap(),
            [
                ConstructorPartial {
                    mask: 2,
                    x: 0,
                    left: 63
                },
                ConstructorPartial {
                    mask: 3,
                    x: 10,
                    left: 63
                },
            ]
        );
    }

    #[test]
    fn constructor_witness_checks_original_literal_and_nominal_bounds() {
        use crate::hir::{
            DeclarationOrigin, ExprKind, ExprType, LocalId, RangeType, RangeTypeId, TypedExpr,
        };
        let span = crate::lexer::Span {
            line: 1,
            column: 1,
            start: 0,
            end: 1,
        };
        let ranges = [RangeType {
            id: RangeTypeId(0),
            name: "bounded".into(),
            min: -3,
            max: 7,
            parent: None,
            origin: DeclarationOrigin::Source(span),
        }];
        let literal = TypedExpr {
            kind: ExprKind::FormedRangeLiteral(7),
            ty: ExprType::Range(RangeTypeId(0)),
            span,
        };
        let good = ConstructorWitnessScalar {
            field: 0,
            nominal: 0,
            value: 7,
        };
        assert!(constructor_witness_matches_mir(&ranges, &literal, good));
        assert!(!constructor_witness_matches_mir(
            &ranges,
            &literal,
            ConstructorWitnessScalar { value: 6, ..good }
        ));
        assert!(!constructor_witness_matches_mir(
            &ranges,
            &literal,
            ConstructorWitnessScalar { nominal: 1, ..good }
        ));
        assert!(!constructor_witness_matches_mir(&[], &literal, good));
        let local = TypedExpr {
            kind: ExprKind::Local(LocalId(0)),
            ..literal
        };
        assert!(constructor_witness_matches_mir(
            &ranges,
            &local,
            ConstructorWitnessScalar { value: -3, ..good }
        ));
        assert!(!constructor_witness_matches_mir(
            &ranges,
            &local,
            ConstructorWitnessScalar { value: -4, ..good }
        ));
        assert!(!constructor_witness_matches_mir(
            &ranges,
            &local,
            ConstructorWitnessScalar { value: 8, ..good }
        ));
        let mismatched_id = [RangeType {
            id: RangeTypeId(1),
            ..ranges[0].clone()
        }];
        assert!(!constructor_witness_matches_mir(
            &mismatched_id,
            &local,
            good
        ));
    }

    #[test]
    fn normalized_arena_borrows_bounded_rows_and_peer_budget_is_independent() {
        let limits = ComparisonLimits::default();
        let first_budget = super::super::events::SharedReplayBudget::new(1_000, 65_536).unwrap();
        let second_budget = super::super::events::SharedReplayBudget::new(1_000, 65_536).unwrap();
        let first_claim = first_budget.claim_invocation().unwrap();
        let second_claim = second_budget.claim_invocation().unwrap();
        let unbound = first_claim.remaining();
        assert!(matches!(
            NormalizedFactArena::new(1, 7, limits, &first_claim),
            Err(Incomplete::Authority)
        ));
        assert_eq!(first_claim.remaining(), unbound);
        assert_eq!(first_claim.failure(), None);
        first_claim.bind_replay().unwrap();
        second_claim.bind_replay().unwrap();
        let mut first = NormalizedFactArena::new(1, 7, limits, &first_claim).unwrap();
        let mut second = NormalizedFactArena::new(1, 7, limits, &second_claim).unwrap();
        let terminal = [
            Atom::Exact(0),
            Atom::Exact(0),
            Atom::Exact(0),
            Atom::Activation(1),
            Atom::Exact(2),
            Atom::Exact(0),
            Atom::Exact(0),
        ];
        first.append(FactKind::Terminal, &terminal).unwrap();
        let before = first_claim.remaining();
        assert!(matches!(
            second.append(FactKind::Terminal, &terminal[..6]),
            Err(Incomplete::InvalidState)
        ));
        assert_eq!(second_claim.failure(), Some(Incomplete::InvalidState));
        assert_eq!(first_claim.remaining(), before);
        drop(second);
        let borrowed = first.borrow_rows().unwrap();
        assert_eq!(borrowed.len(), 1);
        assert_eq!(borrowed[0].kind, FactKind::Terminal);
        assert_eq!(borrowed[0].atoms, &terminal);
        // Framing is not a semantic replay and does not create a view seal.
    }

    #[test]
    fn arena_shortage_latches_owner_without_spending_storage() {
        let budget = super::super::events::SharedReplayBudget::new(10, 1).unwrap();
        {
            let claim = budget.claim_invocation().unwrap();
            claim.bind_replay().unwrap();
            assert!(matches!(
                NormalizedFactArena::new(1, 1, ComparisonLimits::default(), &claim),
                Err(Incomplete::UncoveredState)
            ));
            assert_eq!(claim.remaining(), (9, 1));
        }
        assert!(matches!(
            budget.claim_invocation(),
            Err(Incomplete::UncoveredState)
        ));
    }

    #[test]
    fn borrowed_row_shortage_latches_owner() {
        let budget = super::super::events::SharedReplayBudget::new(100, 65536).unwrap();
        {
            let claim = budget.claim_invocation().unwrap();
            claim.bind_replay().unwrap();
            let mut arena =
                NormalizedFactArena::new(1, 7, ComparisonLimits::default(), &claim).unwrap();
            let terminal = [
                Atom::Exact(0),
                Atom::Exact(0),
                Atom::Exact(0),
                Atom::Activation(1),
                Atom::Exact(2),
                Atom::Exact(0),
                Atom::Exact(0),
            ];
            arena.append(FactKind::Terminal, &terminal).unwrap();
            claim.charge_storage(claim.remaining().1).unwrap();
            assert!(matches!(
                arena.borrow_rows(),
                Err(Incomplete::UncoveredState)
            ));
            assert_eq!(claim.remaining().1, 0);
        }
        assert!(matches!(
            budget.claim_invocation(),
            Err(Incomplete::UncoveredState)
        ));
    }

    #[test]
    fn signed_operands_widen_before_native_trap_subtraction() {
        assert_eq!(subtract_halves(999, -3), (1002, 0));
        assert_eq!(subtract_halves(i64::MIN, 1), (i64::MAX as u64, u64::MAX));
        assert_eq!(subtract_halves(i64::MAX, -1), (1_u64 << 63, 0));
    }

    #[test]
    fn interpreter_trap_operands_keep_original_literal_and_range_identity() {
        use super::super::super::machine::conformance::n1::ObservedOperand;
        use crate::hir::{ExprKind, ExprType, LocalId, RangeTypeId};
        let raw_literal = ExprKind::IntegerLiteral(-3);
        assert!(trap_operand_matches_expression(
            ExprType::IntegerLiteral,
            &raw_literal,
            ObservedOperand::Raw(-3)
        ));
        assert!(!trap_operand_matches_expression(
            ExprType::IntegerLiteral,
            &raw_literal,
            ObservedOperand::Raw(-2)
        ));
        assert!(!trap_operand_matches_expression(
            ExprType::IntegerLiteral,
            &raw_literal,
            ObservedOperand::Range(RangeTypeId(0), -3)
        ));
        assert!(!trap_operand_matches_expression(
            ExprType::IntegerLiteral,
            &ExprKind::BoolLiteral(false),
            ObservedOperand::Raw(-3)
        ));

        let formed = ExprKind::FormedRangeLiteral(7);
        assert!(trap_operand_matches_expression(
            ExprType::Range(RangeTypeId(0)),
            &formed,
            ObservedOperand::Range(RangeTypeId(0), 7)
        ));
        assert!(!trap_operand_matches_expression(
            ExprType::Range(RangeTypeId(0)),
            &formed,
            ObservedOperand::Range(RangeTypeId(0), 8)
        ));
        assert!(!trap_operand_matches_expression(
            ExprType::Range(RangeTypeId(0)),
            &formed,
            ObservedOperand::Range(RangeTypeId(1), 7)
        ));
        assert!(!trap_operand_matches_expression(
            ExprType::Range(RangeTypeId(0)),
            &formed,
            ObservedOperand::Raw(7)
        ));
        let local = ExprKind::Local(LocalId(0));
        assert!(trap_operand_matches_expression(
            ExprType::Range(RangeTypeId(0)),
            &local,
            ObservedOperand::Range(RangeTypeId(0), 7)
        ));
        assert!(trap_operand_matches_expression(
            ExprType::Range(RangeTypeId(0)),
            &local,
            ObservedOperand::Range(RangeTypeId(0), 8)
        ));
    }

    #[test]
    fn normalized_outcome_origin_and_census_shapes_are_closed() {
        use Atom::{Activation, Exact, Slot};
        let slot = SlotIdentity {
            activation: 1,
            owner_function: 2,
            role: 1,
            subject: 0,
            generation: 1,
            kind: 2,
            nominal_type: 0,
        };
        let outcome = [
            Exact(2),
            Exact(0),
            Exact(1),
            Activation(1),
            Exact(3),
            Exact(0),
            Exact(0),
            Exact(1002),
            Exact(0),
        ];
        let origin = [
            Exact(2),
            Exact(0),
            Exact(1),
            Activation(1),
            Exact(2),
            Exact(8),
            Exact(5),
            Exact(257),
            Exact(290),
        ];
        let census = [
            Exact(2),
            Exact(0),
            Exact(1),
            Activation(1),
            Exact(0),
            Exact(0),
            Exact(1),
            Exact(18),
            Exact(1264),
            Exact(2),
            Exact(2),
        ];
        let final_slot = [
            Exact(2),
            Exact(0),
            Exact(1),
            Activation(1),
            Exact(1),
            Slot(slot),
            Exact(3),
            Exact(0),
            Exact(1002),
            Exact(0),
        ];
        assert!(fact_schema(&Fact {
            kind: FactKind::Outcome,
            atoms: &outcome
        }));
        assert!(fact_schema(&Fact {
            kind: FactKind::Origin,
            atoms: &origin
        }));
        assert!(fact_schema(&Fact {
            kind: FactKind::FinalCensus,
            atoms: &census
        }));
        assert!(fact_schema(&Fact {
            kind: FactKind::FinalCensus,
            atoms: &final_slot
        }));
        let invalid_origin = [
            Exact(2),
            Exact(0),
            Exact(1),
            Activation(1),
            Exact(5),
            Exact(8),
            Exact(5),
            Exact(257),
            Exact(290),
        ];
        assert!(!fact_schema(&Fact {
            kind: FactKind::Origin,
            atoms: &invalid_origin
        }));
        assert!(!fact_schema(&Fact {
            kind: FactKind::FinalCensus,
            atoms: &origin
        }));
    }

    fn test_view<'a, 'e>(
        contract: &'a contract::Contract<'e>,
        facts: &'a [Fact<'a>],
        nonce: u64,
        product_sha256: [u8; 32],
    ) -> ValidatedExecutionView<'a, 'e> {
        ValidatedExecutionView {
            contract,
            root: 0,
            fixture_sha256: [1; 32],
            plan_sha256: [2; 32],
            contract_sha256: [3; 32],
            schedule: [0; 8],
            limits: ControlledLimits {
                fuel: 1,
                storage: 1,
                call_depth: 1,
                expression_depth: 1,
            },
            product_sha256,
            nonce,
            facts,
            _seal: Seal,
        }
    }

    #[test]
    fn evidence_integration_view_rejects_equal_foreign_root_tags_and_approvals() {
        use super::super::fixture_test::FixtureApproval;
        let fixture = FixtureApproval::prepare(FixtureApproval::frozen_bytes()).unwrap();
        let other = FixtureApproval::prepare(FixtureApproval::frozen_bytes()).unwrap();
        let contract = fixture.contract("short").unwrap();
        let foreign = other.contract("short").unwrap();
        let atoms = [
            Atom::Exact(4),
            Atom::Exact(0),
            Atom::Exact(1),
            Atom::Activation(1),
            Atom::Exact(2),
            Atom::Exact(4),
            Atom::Exact(544),
        ];
        let facts = [Fact {
            kind: FactKind::Terminal,
            atoms: &atoms,
        }];
        // Synthetic seals isolate authority checks. No engine produced these
        // rows and this test grants no execution or association authority.
        let mut left = test_view(&contract, &facts, 1, [4; 32]);
        let mut right = test_view(&contract, &facts, 2, [5; 32]);
        let mut foreign_view = test_view(&foreign, &facts, 3, [6; 32]);
        left.root = 4;
        right.root = 4;
        foreign_view.root = 4;
        let limits = ComparisonLimits::default();
        assert!(left.matches_contract(&contract));
        assert_eq!(compare_views(&left, &right, limits), Comparison::Equal);
        assert!(!foreign_view.matches_contract(&contract));
        assert_eq!(
            compare_views(&left, &foreign_view, limits),
            Comparison::Inconclusive(Incomplete::Authority)
        );
        // Both fabricated views still agree on their metadata and facts, but
        // root 5 does not match either retained Contract's short entry.
        left.root = 5;
        right.root = 5;
        assert!(!left.matches_contract(&contract));
        assert_eq!(
            compare_views(&left, &right, limits),
            Comparison::Inconclusive(Incomplete::Authority)
        );
    }

    #[test]
    fn evidence_integration_view_rejects_malformed_tags_before_correspondence() {
        use crate::execution::{prepare_execution, AdmissionLimits};
        use Atom::{Activation, Exact, Work};
        let executable =
            prepare_execution("fn demo()->bool{return true;}", AdmissionLimits::default()).unwrap();
        let contract = contract::Contract::extract(
            &executable,
            executable.entry("demo").unwrap(),
            contract::Limits::default(),
        )
        .unwrap();
        let cases: &[(FactKind, &[Atom], usize, Atom)] = &[
            (
                FactKind::Cut,
                &[Exact(4), Exact(904), Exact(952)],
                0,
                Exact(5),
            ),
            (
                FactKind::LimitStop,
                &[Exact(4), Exact(904), Exact(952)],
                0,
                Exact(0),
            ),
            (
                FactKind::Branch,
                &[Exact(1), Exact(0), Exact(2)],
                1,
                Exact(2),
            ),
            (
                FactKind::ShortCircuit,
                &[Exact(3), Exact(0), Exact(1)],
                1,
                Exact(2),
            ),
            (
                FactKind::Terminal,
                &[Exact(7), Exact(8), Exact(952)],
                0,
                Exact(1),
            ),
            (
                FactKind::WorkReached,
                &[Work(1), Work(0), Exact(0), Exact(0), Exact(0), Exact(0)],
                0,
                Work(0),
            ),
            (
                FactKind::WorkSuspend,
                &[Work(1), Work(2), Exact(2), Exact(1), Exact(1)],
                4,
                Exact(4),
            ),
            (
                FactKind::WorkComplete,
                &[Work(2), Exact(2), Exact(0), Work(1), Exact(1)],
                1,
                Exact(0),
            ),
        ];
        let limits = ComparisonLimits::default();
        for &(kind, atoms, index, replacement) in cases {
            let mut row = [Exact(0), Exact(0), Exact(0), Activation(1)].to_vec();
            row.extend_from_slice(atoms);
            assert!(fact_schema(&Fact { kind, atoms: &row }), "{kind:?}");
            row[4 + index] = replacement;
            let facts = [Fact { kind, atoms: &row }];
            let left = test_view(&contract, &facts, 1, [4; 32]);
            let right = test_view(&contract, &facts, 2, [5; 32]);
            assert_eq!(
                compare_views(&left, &right, limits),
                Comparison::Inconclusive(Incomplete::InvalidState),
                "{kind:?}"
            );
        }
    }

    #[test]
    fn dynamic_mapping_is_injective_and_zero_stays_anchored() {
        let mut map = Pairs::new(4).unwrap();
        let mut work = Work(100);
        assert_eq!(map.relate(0, 0, &mut work), Ok(true));
        assert_eq!(map.relate(0, 1, &mut work), Ok(false));
        assert_eq!(map.relate(7, 11, &mut work), Ok(true));
        assert_eq!(map.relate(7, 11, &mut work), Ok(true));
        assert_eq!(map.relate(7, 12, &mut work), Ok(false));
        assert_eq!(map.relate(8, 11, &mut work), Ok(false));
    }

    #[test]
    fn slot_correspondence_preserves_static_identity_and_generation() {
        let mut activations = Pairs::new(4).unwrap();
        let mut work_ids = Pairs::new(4).unwrap();
        let mut work = Work(100);
        let slot = SlotIdentity {
            activation: 1,
            owner_function: 2,
            role: 2,
            subject: 3,
            generation: 1,
            kind: 3,
            nominal_type: 0x8000_0000,
        };
        let peer = SlotIdentity {
            activation: 9,
            ..slot
        };
        assert_eq!(
            same_atom(
                Atom::Slot(slot),
                Atom::Slot(peer),
                &mut activations,
                &mut work_ids,
                &mut work
            ),
            Ok(true)
        );
        let changed = SlotIdentity {
            generation: 2,
            ..peer
        };
        assert_eq!(
            same_atom(
                Atom::Slot(slot),
                Atom::Slot(changed),
                &mut activations,
                &mut work_ids,
                &mut work
            ),
            Ok(false)
        );
    }

    #[test]
    fn fact_slot_identity_guards_reject_invalid_pairings() {
        let normal = SlotIdentity {
            activation: 1,
            owner_function: 4,
            role: 3,
            subject: 2,
            generation: 1,
            kind: 2,
            nominal_type: 0xffff_fffd,
        };
        assert!(slot_identity_is_well_formed(normal));
        for invalid in [
            SlotIdentity {
                activation: 0,
                ..normal
            },
            SlotIdentity {
                generation: 0,
                ..normal
            },
            SlotIdentity { role: 0, ..normal },
            SlotIdentity { role: 5, ..normal },
            SlotIdentity { kind: 4, ..normal },
            SlotIdentity {
                kind: 1,
                nominal_type: 0,
                ..normal
            },
        ] {
            assert!(!slot_identity_is_well_formed(invalid));
        }
        assert!(slot_identity_is_well_formed(SlotIdentity {
            role: 8,
            kind: 4,
            nominal_type: 2,
            ..normal
        }));
    }

    #[test]
    fn replayed_slot_write_normalization_preserves_actual_bits() {
        use super::super::{
            carrier::N1EventV1,
            events::{SlotObservation, SlotTransition},
        };
        let before = SlotObservation {
            owner: 4,
            subject: 3,
            role: 3,
            state: 1,
            kind: 1,
            mask: 0,
            nominal: 0xffff_fffe,
            activation: 1,
            generation: 1,
            payload0: 0,
            payload1: 0,
        };
        let after = SlotObservation {
            state: 3,
            payload0: 1,
            ..before
        };
        let transition = SlotTransition {
            sequence: 2,
            source: None,
            destination: 5,
            source_before: None,
            source_after: None,
            destination_before: before,
            destination_after: after,
        };
        let event = N1EventV1 {
            sequence: 2,
            kind: 7,
            function: 4,
            block: 0,
            operation: 3,
            activation: 1,
            subject: 5 | (3 << 16),
            payload0: 1,
            payload1: 0,
        };
        let atoms = slot_write_atoms(&event, &transition).unwrap();
        assert!(fact_schema(&Fact {
            kind: FactKind::SlotWrite,
            atoms: &atoms
        }));
        assert_eq!(
            &atoms[5..],
            &[
                Atom::Exact(3),
                Atom::Exact(0),
                Atom::Exact(1),
                Atom::Exact(0)
            ]
        );
        let wrong = N1EventV1 {
            payload0: 0,
            ..event
        };
        assert!(matches!(
            slot_write_atoms(&wrong, &transition),
            Err(Incomplete::InvalidState)
        ));
    }

    #[test]
    fn native_trap_projection_uses_own_slot_and_both_signed_halves() {
        use super::super::{carrier::N1EventV1, events::SlotObservation};
        let slot = SlotObservation {
            owner: 6,
            subject: 2,
            role: 8,
            state: 3,
            kind: 4,
            mask: 0,
            nominal: 2,
            activation: 1,
            generation: 1,
            payload0: i64::MAX as u64,
            payload1: u64::MAX,
        };
        let event = N1EventV1 {
            sequence: 41,
            kind: 12,
            function: 6,
            block: 0,
            operation: 2,
            activation: 1,
            subject: 3,
            payload0: slot.payload0,
            payload1: slot.payload1,
        };
        let atoms = native_trap_event_atoms(&event, 3, slot).unwrap();
        assert!(fact_schema(&Fact {
            kind: FactKind::RangeTrap,
            atoms: &atoms
        }));
        assert_eq!(atoms[4], Atom::Exact(2));
        assert_eq!(
            atoms[5..],
            [Atom::Exact(i64::MAX as u64), Atom::Exact(u64::MAX)]
        );
        // This checks the common fact framing only, not an interpreter run.
        assert_eq!(
            atoms,
            trap_event_atoms(6, 0, 2, 1, 2, i64::MAX as u64, u64::MAX).unwrap()
        );
        assert!(trap_event_atoms(6, 0, 2, 1, 3, 0, 0).is_err());
        for altered in [
            N1EventV1 {
                subject: 4,
                ..event
            },
            N1EventV1 {
                function: 5,
                ..event
            },
            N1EventV1 {
                operation: 3,
                ..event
            },
            N1EventV1 {
                activation: 2,
                ..event
            },
            N1EventV1 {
                payload0: 0,
                ..event
            },
            N1EventV1 {
                payload1: 0,
                ..event
            },
        ] {
            assert!(matches!(
                native_trap_event_atoms(&altered, 3, slot),
                Err(Incomplete::InvalidState)
            ));
        }
        for altered in [
            SlotObservation { role: 3, ..slot },
            SlotObservation { state: 1, ..slot },
            SlotObservation { kind: 2, ..slot },
            SlotObservation {
                nominal: 0xffff_fffd,
                ..slot
            },
            SlotObservation { mask: 1, ..slot },
            SlotObservation {
                generation: 0,
                ..slot
            },
        ] {
            assert!(matches!(
                native_trap_event_atoms(&event, 3, altered),
                Err(Incomplete::InvalidState)
            ));
        }
        assert!(matches!(
            native_trap_event_atoms(
                &N1EventV1 {
                    subject: 16,
                    ..event
                },
                16,
                slot
            ),
            Err(Incomplete::InvalidState)
        ));
    }

    #[test]
    fn replayed_move_normalization_preserves_both_slot_identities() {
        use super::super::{
            carrier::N1EventV1,
            events::{SlotObservation, SlotTransition},
        };
        let source = SlotObservation {
            owner: 1,
            subject: 3,
            role: 3,
            state: 3,
            kind: 2,
            mask: 0,
            nominal: 0,
            activation: 2,
            generation: 4,
            payload0: 7,
            payload1: 0,
        };
        let moved = SlotObservation { state: 4, ..source };
        let reserved = SlotObservation {
            owner: 1,
            subject: 0,
            role: 1,
            state: 1,
            kind: 2,
            mask: 0,
            nominal: 0,
            activation: 2,
            generation: 1,
            payload0: 0,
            payload1: 0,
        };
        let destination = SlotObservation {
            state: 3,
            payload0: 7,
            ..reserved
        };
        let transition = SlotTransition {
            sequence: 3,
            source: Some(5),
            destination: 6,
            source_before: Some(source),
            source_after: Some(moved),
            destination_before: reserved,
            destination_after: destination,
        };
        let event = N1EventV1 {
            sequence: 3,
            kind: 8,
            function: 1,
            block: 0,
            operation: 3,
            activation: 2,
            subject: 5 | (6 << 16),
            payload0: 4 | (1u64 << 32),
            payload1: 2 | (2u64 << 32),
        };
        let atoms = slot_transfer_atoms(&event, &transition).unwrap();
        assert!(fact_schema(&Fact {
            kind: FactKind::SlotTransfer,
            atoms: &atoms
        }));
        let wrong = N1EventV1 {
            payload1: 2 | (1u64 << 32),
            ..event
        };
        assert!(matches!(
            slot_transfer_atoms(&wrong, &transition),
            Err(Incomplete::InvalidState)
        ));
    }

    #[test]
    fn no_work_is_anchored_without_repurposing_operation_sentinel() {
        let mut activations = Pairs::new(4).unwrap();
        let mut work_ids = Pairs::new(4).unwrap();
        let mut budget = Work(100);
        assert_eq!(
            same_atom(
                Atom::Work(0),
                Atom::Work(0),
                &mut activations,
                &mut work_ids,
                &mut budget
            ),
            Ok(true)
        );
        assert_eq!(
            same_atom(
                Atom::Work(0),
                Atom::Work(7),
                &mut activations,
                &mut work_ids,
                &mut budget
            ),
            Ok(false)
        );
        assert_eq!(
            same_atom(
                Atom::Work(u32::MAX),
                Atom::Work(7),
                &mut activations,
                &mut work_ids,
                &mut budget
            ),
            Ok(true)
        );
    }

    #[test]
    fn comparison_keeps_values_exact_but_never_equates_invocation_nonces() {
        use crate::execution::{prepare_execution, AdmissionLimits};
        let executable =
            prepare_execution("fn demo()->bool{return true;}", AdmissionLimits::default()).unwrap();
        let contract = contract::Contract::extract(
            &executable,
            executable.entry("demo").unwrap(),
            contract::Limits::default(),
        )
        .unwrap();
        let slot = SlotIdentity {
            activation: 1,
            owner_function: 0,
            role: 7,
            subject: 3,
            generation: 1,
            kind: 1,
            nominal_type: 0xffff_fffe,
        };
        let peer = SlotIdentity {
            activation: 9,
            ..slot
        };
        let left_atoms = [
            Atom::Exact(0),
            Atom::Exact(0),
            Atom::Exact(3),
            Atom::Activation(1),
            Atom::Slot(slot),
            Atom::Exact(1),
            Atom::Exact(0),
            Atom::Exact(0),
        ];
        let right_atoms = [
            Atom::Exact(0),
            Atom::Exact(0),
            Atom::Exact(3),
            Atom::Activation(9),
            Atom::Slot(peer),
            Atom::Exact(1),
            Atom::Exact(0),
            Atom::Exact(0),
        ];
        let wrong_atoms = [
            Atom::Exact(0),
            Atom::Exact(0),
            Atom::Exact(3),
            Atom::Activation(9),
            Atom::Slot(peer),
            Atom::Exact(0),
            Atom::Exact(0),
            Atom::Exact(0),
        ];
        let left_facts = [Fact {
            kind: FactKind::ReturnDelivery,
            atoms: &left_atoms,
        }];
        let right_facts = [Fact {
            kind: FactKind::ReturnDelivery,
            atoms: &right_atoms,
        }];
        let wrong_facts = [Fact {
            kind: FactKind::ReturnDelivery,
            atoms: &wrong_atoms,
        }];
        // Test-only construction exercises correspondence; it is not an
        // engine-specific proof or a production view-construction path.
        let left = test_view(&contract, &left_facts, 1, [4; 32]);
        let mut right = test_view(&contract, &right_facts, 2, [5; 32]);
        // Backend-specific plan associations are local proof obligations,
        // not a cross-engine requirement for identical canonical bytes.
        right.plan_sha256 = [7; 32];
        let wrong = test_view(&contract, &wrong_facts, 3, [5; 32]);
        assert_eq!(
            compare_views(&left, &right, ComparisonLimits::default()),
            Comparison::Equal
        );
        assert_eq!(
            compare_views(&left, &wrong, ComparisonLimits::default()),
            Comparison::Different { record: 0 }
        );
        assert_eq!(
            compare_views(
                &left,
                &right,
                ComparisonLimits {
                    nodes: 0,
                    ..ComparisonLimits::default()
                }
            ),
            Comparison::Inconclusive(Incomplete::Admission)
        );
        assert_eq!(
            compare_views(
                &left,
                &right,
                ComparisonLimits {
                    work: 100_000_001,
                    ..ComparisonLimits::default()
                }
            ),
            Comparison::Inconclusive(Incomplete::Admission)
        );
        let malformed_atoms = [Atom::Exact(1)];
        let malformed_facts = [Fact {
            kind: FactKind::ReturnDelivery,
            atoms: &malformed_atoms,
        }];
        let malformed = test_view(&contract, &malformed_facts, 4, [6; 32]);
        assert_eq!(
            compare_views(&left, &malformed, ComparisonLimits::default()),
            Comparison::Inconclusive(Incomplete::InvalidState)
        );
    }

    #[test]
    fn independent_ledger_checks_outcome_and_retained_delivery() {
        use super::super::fixture_test::{
            compare_outcome_and_retained_state_with_ledger, Boundary, FixtureApproval,
        };
        use Atom::{Activation, Exact, Slot};
        let fixture = FixtureApproval::prepare(FixtureApproval::frozen_bytes()).unwrap();
        let contract = fixture.contract("short").unwrap();
        let case = FixtureApproval::case_rows("short")
            .unwrap()
            .into_iter()
            .find(|case| {
                case.boundary == Boundary::Semantic
                    && case.dimension == "fuel"
                    && case.controls.fuel == 4
            })
            .unwrap();
        let slot = SlotIdentity {
            activation: 1,
            owner_function: 4,
            role: 7,
            subject: 3,
            generation: 1,
            kind: 1,
            nominal_type: 0xffff_fffe,
        };
        let outcome = [
            Exact(4),
            Exact(0),
            Exact(3),
            Activation(1),
            Exact(2),
            Slot(slot),
            Exact(0),
            Exact(0),
            Exact(0),
        ];
        let delivered = [
            Exact(4),
            Exact(0),
            Exact(3),
            Activation(1),
            Exact(1),
            Slot(slot),
            Exact(3),
            Exact(0),
            Exact(0),
            Exact(0),
        ];
        let wrong_delivery = [
            Exact(4),
            Exact(0),
            Exact(3),
            Activation(1),
            Exact(1),
            Slot(slot),
            Exact(3),
            Exact(0),
            Exact(1),
            Exact(0),
        ];
        let bad_mask = [
            Exact(4),
            Exact(0),
            Exact(3),
            Activation(1),
            Exact(1),
            Slot(slot),
            Exact(3),
            Exact(1),
            Exact(0),
            Exact(0),
        ];
        let absent_delivery = [
            Exact(4),
            Exact(0),
            Exact(3),
            Activation(1),
            Exact(2),
            Exact(0),
            Exact(0),
            Exact(0),
            Exact(0),
        ];
        let facts = [
            Fact {
                kind: FactKind::Outcome,
                atoms: &outcome,
            },
            Fact {
                kind: FactKind::FinalCensus,
                atoms: &delivered,
            },
        ];
        let wrong_facts = [
            Fact {
                kind: FactKind::Outcome,
                atoms: &outcome,
            },
            Fact {
                kind: FactKind::FinalCensus,
                atoms: &wrong_delivery,
            },
        ];
        let duplicate = [
            Fact {
                kind: FactKind::Outcome,
                atoms: &outcome,
            },
            Fact {
                kind: FactKind::Outcome,
                atoms: &outcome,
            },
            Fact {
                kind: FactKind::FinalCensus,
                atoms: &delivered,
            },
        ];
        let missing = [Fact {
            kind: FactKind::FinalCensus,
            atoms: &delivered,
        }];
        let malformed_mask = [
            Fact {
                kind: FactKind::Outcome,
                atoms: &outcome,
            },
            Fact {
                kind: FactKind::FinalCensus,
                atoms: &bad_mask,
            },
        ];
        let malformed_delivery = [
            Fact {
                kind: FactKind::Outcome,
                atoms: &absent_delivery,
            },
            Fact {
                kind: FactKind::FinalCensus,
                atoms: &delivered,
            },
        ];
        fn configure<'a, 'e>(
            mut view: ValidatedExecutionView<'a, 'e>,
            case: super::super::fixture_test::Case,
        ) -> ValidatedExecutionView<'a, 'e> {
            view.root = 4;
            view.limits = ControlledLimits {
                fuel: case.controls.fuel,
                storage: case.controls.logical_storage,
                call_depth: case.controls.call_depth,
                expression_depth: case.controls.expression_depth,
            };
            view
        }
        // Test-only fabricated seals exercise just the ledger consumer; they
        // never constitute native or interpreter local-validity evidence.
        let good = configure(test_view(&contract, &facts, 1, [4; 32]), case);
        let wrong = configure(test_view(&contract, &wrong_facts, 2, [5; 32]), case);
        let duplicated = configure(test_view(&contract, &duplicate, 3, [6; 32]), case);
        let absent = configure(test_view(&contract, &missing, 4, [7; 32]), case);
        let mask = configure(test_view(&contract, &malformed_mask, 5, [8; 32]), case);
        let no_delivery = configure(test_view(&contract, &malformed_delivery, 6, [9; 32]), case);
        let limits = ComparisonLimits::default();
        assert_eq!(
            compare_outcome_and_retained_state_with_ledger(
                &fixture, &contract, case, &good, limits
            ),
            Ok(true)
        );
        assert_eq!(
            compare_outcome_and_retained_state_with_ledger(
                &fixture, &contract, case, &wrong, limits
            ),
            Ok(false)
        );
        assert_eq!(
            compare_outcome_and_retained_state_with_ledger(
                &fixture,
                &contract,
                case,
                &duplicated,
                limits
            ),
            Err(Incomplete::InvalidState)
        );
        assert_eq!(
            compare_outcome_and_retained_state_with_ledger(
                &fixture, &contract, case, &absent, limits
            ),
            Err(Incomplete::InvalidState)
        );
        assert_eq!(
            compare_outcome_and_retained_state_with_ledger(
                &fixture, &contract, case, &mask, limits
            ),
            Err(Incomplete::InvalidState)
        );
        assert_eq!(
            compare_outcome_and_retained_state_with_ledger(
                &fixture,
                &contract,
                case,
                &no_delivery,
                limits
            ),
            Err(Incomplete::InvalidState)
        );
        let mut substituted_case = case;
        substituted_case.controls.logical_storage += 1;
        assert_eq!(
            compare_outcome_and_retained_state_with_ledger(
                &fixture,
                &contract,
                substituted_case,
                &good,
                limits
            ),
            Err(Incomplete::Authority)
        );
        assert_eq!(
            compare_views(&good, &wrong, limits),
            Comparison::Different { record: 1 }
        );
    }

    #[test]
    fn independent_limit_ledger_rejects_missing_or_mismatched_stop() {
        use super::super::fixture_test::{
            check_limit_cut_against_ledger, compare_outcome_and_retained_state_with_ledger,
            Boundary, FixtureApproval,
        };
        use Atom::{Activation, Exact};
        let fixture = FixtureApproval::prepare(FixtureApproval::frozen_bytes()).unwrap();
        let contract = fixture.contract("short").unwrap();
        let case = FixtureApproval::case_rows("short")
            .unwrap()
            .into_iter()
            .find(|case| {
                case.boundary == Boundary::Semantic
                    && case.dimension == "fuel"
                    && case.controls.fuel == 3
            })
            .unwrap();
        let outcome = [
            Exact(4),
            Exact(0),
            Exact(3),
            Activation(1),
            Exact(4),
            Exact(0),
            Exact(0),
            Exact(0),
            Exact(0),
        ];
        let cut = [
            Exact(4),
            Exact(0),
            Exact(3),
            Activation(1),
            Exact(1),
            Exact(3),
            Exact(4),
        ];
        let stop = [
            Exact(4),
            Exact(0),
            Exact(3),
            Activation(1),
            Exact(1),
            Exact(3),
            Exact(4),
        ];
        let wrong_stop = [
            Exact(4),
            Exact(0),
            Exact(3),
            Activation(2),
            Exact(1),
            Exact(3),
            Exact(4),
        ];
        let facts = [
            Fact {
                kind: FactKind::Outcome,
                atoms: &outcome,
            },
            Fact {
                kind: FactKind::Cut,
                atoms: &cut,
            },
            Fact {
                kind: FactKind::LimitStop,
                atoms: &stop,
            },
        ];
        let wrong = [
            Fact {
                kind: FactKind::Outcome,
                atoms: &outcome,
            },
            Fact {
                kind: FactKind::Cut,
                atoms: &cut,
            },
            Fact {
                kind: FactKind::LimitStop,
                atoms: &wrong_stop,
            },
        ];
        let missing = [
            Fact {
                kind: FactKind::Outcome,
                atoms: &outcome,
            },
            Fact {
                kind: FactKind::Cut,
                atoms: &cut,
            },
        ];
        fn configure<'a, 'e>(
            mut view: ValidatedExecutionView<'a, 'e>,
            case: super::super::fixture_test::Case,
        ) -> ValidatedExecutionView<'a, 'e> {
            view.root = 4;
            view.limits = ControlledLimits {
                fuel: case.controls.fuel,
                storage: case.controls.logical_storage,
                call_depth: case.controls.call_depth,
                expression_depth: case.controls.expression_depth,
            };
            view
        }
        // Fabricated seals are limited to testing this partial ledger consumer.
        let good = configure(test_view(&contract, &facts, 1, [4; 32]), case);
        let mismatch = configure(test_view(&contract, &wrong, 2, [5; 32]), case);
        let absent = configure(test_view(&contract, &missing, 3, [6; 32]), case);
        let limits = ComparisonLimits::default();
        assert_eq!(
            compare_outcome_and_retained_state_with_ledger(
                &fixture, &contract, case, &good, limits
            ),
            Ok(true)
        );
        assert_eq!(
            check_limit_cut_against_ledger(&fixture, &contract, case, &good, limits),
            Ok(())
        );
        assert_eq!(
            check_limit_cut_against_ledger(&fixture, &contract, case, &mismatch, limits),
            Err(Incomplete::InvalidState)
        );
        assert_eq!(
            check_limit_cut_against_ledger(&fixture, &contract, case, &absent, limits),
            Err(Incomplete::InvalidState)
        );
    }

    #[test]
    fn independent_wide_storage_ledger_preserves_951_neighbor() {
        use super::super::fixture_test::{
            check_limit_cut_against_ledger, Boundary, FixtureApproval,
        };
        use Atom::{Activation, Exact};
        let fixture = FixtureApproval::prepare(FixtureApproval::frozen_bytes()).unwrap();
        let contract = fixture.contract("wide_trap").unwrap();
        let case = FixtureApproval::case_rows("wide_trap")
            .unwrap()
            .into_iter()
            .find(|case| {
                case.boundary == Boundary::Semantic
                    && case.dimension == "storage"
                    && case.controls.logical_storage == 951
            })
            .unwrap();
        let correct = [
            Exact(6),
            Exact(0),
            Exact(5),
            Activation(1),
            Exact(4),
            Exact(904),
            Exact(952),
        ];
        let wrong_before = [
            Exact(6),
            Exact(0),
            Exact(5),
            Activation(1),
            Exact(4),
            Exact(903),
            Exact(952),
        ];
        let wrong_after = [
            Exact(6),
            Exact(0),
            Exact(5),
            Activation(1),
            Exact(4),
            Exact(904),
            Exact(953),
        ];
        let wrong_activation = [
            Exact(6),
            Exact(0),
            Exact(5),
            Activation(2),
            Exact(4),
            Exact(904),
            Exact(952),
        ];
        let facts = [
            Fact {
                kind: FactKind::Cut,
                atoms: &correct,
            },
            Fact {
                kind: FactKind::LimitStop,
                atoms: &correct,
            },
        ];
        let before = [
            Fact {
                kind: FactKind::Cut,
                atoms: &wrong_before,
            },
            Fact {
                kind: FactKind::LimitStop,
                atoms: &wrong_before,
            },
        ];
        let after = [
            Fact {
                kind: FactKind::Cut,
                atoms: &wrong_after,
            },
            Fact {
                kind: FactKind::LimitStop,
                atoms: &wrong_after,
            },
        ];
        let activation = [
            Fact {
                kind: FactKind::Cut,
                atoms: &correct,
            },
            Fact {
                kind: FactKind::LimitStop,
                atoms: &wrong_activation,
            },
        ];
        fn configure<'a, 'e>(
            mut view: ValidatedExecutionView<'a, 'e>,
            case: super::super::fixture_test::Case,
        ) -> ValidatedExecutionView<'a, 'e> {
            view.root = 6;
            view.limits = ControlledLimits {
                fuel: case.controls.fuel,
                storage: case.controls.logical_storage,
                call_depth: case.controls.call_depth,
                expression_depth: case.controls.expression_depth,
            };
            view
        }
        // No engine-local validation is inferred from these test-only seals.
        let good = configure(test_view(&contract, &facts, 1, [4; 32]), case);
        let bad_before = configure(test_view(&contract, &before, 2, [5; 32]), case);
        let bad_after = configure(test_view(&contract, &after, 3, [6; 32]), case);
        let bad_activation = configure(test_view(&contract, &activation, 4, [7; 32]), case);
        let limits = ComparisonLimits::default();
        assert_eq!(
            check_limit_cut_against_ledger(&fixture, &contract, case, &good, limits),
            Ok(())
        );
        for view in [&bad_before, &bad_after, &bad_activation] {
            assert_eq!(
                check_limit_cut_against_ledger(&fixture, &contract, case, view, limits),
                Err(Incomplete::InvalidState)
            );
        }
    }

    #[test]
    fn independent_origin_ledger_rejects_wrong_or_absent_spans() {
        use super::super::fixture_test::{check_origins_against_ledger, Boundary, FixtureApproval};
        use Atom::{Activation, Exact};
        let fixture = FixtureApproval::prepare(FixtureApproval::frozen_bytes()).unwrap();
        let contract = fixture.contract("short").unwrap();
        let case = FixtureApproval::case_rows("short")
            .unwrap()
            .into_iter()
            .find(|case| {
                case.boundary == Boundary::Semantic
                    && case.dimension == "fuel"
                    && case.controls.fuel == 4
            })
            .unwrap();
        let function = [
            Exact(4),
            Exact(0),
            Exact(0),
            Activation(1),
            Exact(1),
            Exact(31),
            Exact(1),
            Exact(753),
            Exact(819),
        ];
        let statement = [
            Exact(4),
            Exact(0),
            Exact(1),
            Activation(1),
            Exact(2),
            Exact(32),
            Exact(5),
            Exact(784),
            Exact(817),
        ];
        let wrong = [
            Exact(4),
            Exact(0),
            Exact(1),
            Activation(1),
            Exact(2),
            Exact(33),
            Exact(5),
            Exact(784),
            Exact(817),
        ];
        let no_origin = [
            Exact(4),
            Exact(0),
            Exact(3),
            Activation(1),
            Exact(1),
            Exact(3),
            Exact(4),
        ];
        let facts = [
            Fact {
                kind: FactKind::Origin,
                atoms: &function,
            },
            Fact {
                kind: FactKind::Origin,
                atoms: &statement,
            },
        ];
        let incorrect = [
            Fact {
                kind: FactKind::Origin,
                atoms: &function,
            },
            Fact {
                kind: FactKind::Origin,
                atoms: &wrong,
            },
        ];
        let missing = [Fact {
            kind: FactKind::Cut,
            atoms: &no_origin,
        }];
        fn configure<'a, 'e>(
            mut view: ValidatedExecutionView<'a, 'e>,
            case: super::super::fixture_test::Case,
        ) -> ValidatedExecutionView<'a, 'e> {
            view.root = 4;
            view.limits = ControlledLimits {
                fuel: case.controls.fuel,
                storage: case.controls.logical_storage,
                call_depth: case.controls.call_depth,
                expression_depth: case.controls.expression_depth,
            };
            view
        }
        // Test-only fabricated seals test the independent origin lookup, not
        // the existence of a complete engine-specific validated view.
        let good = configure(test_view(&contract, &facts, 1, [4; 32]), case);
        let bad = configure(test_view(&contract, &incorrect, 2, [5; 32]), case);
        let absent = configure(test_view(&contract, &missing, 3, [6; 32]), case);
        let limits = ComparisonLimits::default();
        assert_eq!(
            check_origins_against_ledger(&fixture, &contract, case, &good, limits),
            Ok(())
        );
        assert_eq!(
            check_origins_against_ledger(&fixture, &contract, case, &bad, limits),
            Err(Incomplete::InvalidState)
        );
        assert_eq!(
            check_origins_against_ledger(&fixture, &contract, case, &absent, limits),
            Err(Incomplete::InvalidState)
        );
    }

    #[test]
    fn independent_nominal_census_checks_counts_and_accounting() {
        use super::super::fixture_test::{
            compare_nominal_census_with_ledger, Boundary, FixtureApproval,
        };
        use Atom::{Activation, Exact, Slot, Work};
        let fixture = FixtureApproval::prepare(FixtureApproval::frozen_bytes()).unwrap();
        let contract = fixture.contract("short").unwrap();
        let case = FixtureApproval::case_rows("short")
            .unwrap()
            .into_iter()
            .find(|case| {
                case.boundary == Boundary::Semantic
                    && case.dimension == "fuel"
                    && case.controls.fuel == 4
            })
            .unwrap();
        let slot = SlotIdentity {
            activation: 1,
            owner_function: 4,
            role: 3,
            subject: 3,
            generation: 1,
            kind: 1,
            nominal_type: 0xffff_fffe,
        };
        let reached = [
            Exact(4),
            Exact(0),
            Exact(0),
            Activation(1),
            Work(1),
            Work(0),
            Exact(u16::MAX as u64),
            Exact(0),
            Exact(u32::MAX as u64),
            Exact(u32::MAX as u64),
        ];
        let cut = [
            Exact(4),
            Exact(0),
            Exact(0),
            Activation(1),
            Exact(1),
            Exact(0),
            Exact(1),
        ];
        let reserve = [
            Exact(4),
            Exact(0),
            Exact(3),
            Activation(1),
            Slot(slot),
            Exact(1),
            Exact(0),
            Exact(0),
            Exact(0),
        ];
        let accounting = [
            Exact(4),
            Exact(0),
            Exact(0),
            Activation(1),
            Exact(0),
            Exact(0),
            Exact(1),
            Exact(4),
            Exact(544),
            Exact(1),
            Exact(2),
        ];
        let wrong_accounting = [
            Exact(4),
            Exact(0),
            Exact(0),
            Activation(1),
            Exact(0),
            Exact(0),
            Exact(1),
            Exact(4),
            Exact(543),
            Exact(1),
            Exact(2),
        ];
        fn build<'a>(
            reached: &'a [Atom],
            cut: &'a [Atom],
            reserve: &'a [Atom],
            accounting: &'a [Atom],
            cut_count: usize,
        ) -> Vec<Fact<'a>> {
            let mut facts = Vec::new();
            for _ in 0..4 {
                facts.push(Fact {
                    kind: FactKind::WorkReached,
                    atoms: reached,
                });
            }
            for _ in 0..cut_count {
                facts.push(Fact {
                    kind: FactKind::Cut,
                    atoms: cut,
                });
            }
            for _ in 0..3 {
                facts.push(Fact {
                    kind: FactKind::SlotWrite,
                    atoms: reserve,
                });
            }
            facts.push(Fact {
                kind: FactKind::FinalCensus,
                atoms: accounting,
            });
            facts
        }
        let facts = build(&reached, &cut, &reserve, &accounting, 14);
        let wrong_count = build(&reached, &cut, &reserve, &accounting, 13);
        let wrong_total = build(&reached, &cut, &reserve, &wrong_accounting, 14);
        fn configure<'a, 'e>(
            mut view: ValidatedExecutionView<'a, 'e>,
            case: super::super::fixture_test::Case,
        ) -> ValidatedExecutionView<'a, 'e> {
            view.root = 4;
            view.limits = ControlledLimits {
                fuel: case.controls.fuel,
                storage: case.controls.logical_storage,
                call_depth: case.controls.call_depth,
                expression_depth: case.controls.expression_depth,
            };
            view
        }
        // Reused synthetic rows deliberately do not establish valid chronology;
        // the test exercises only this partial independent census consumer.
        let good = configure(test_view(&contract, &facts, 1, [4; 32]), case);
        let bad_count = configure(test_view(&contract, &wrong_count, 2, [5; 32]), case);
        let bad_total = configure(test_view(&contract, &wrong_total, 3, [6; 32]), case);
        let limits = ComparisonLimits::default();
        assert_eq!(
            compare_nominal_census_with_ledger(&fixture, &contract, case, &good, limits),
            Ok(true)
        );
        assert_eq!(
            compare_nominal_census_with_ledger(&fixture, &contract, case, &bad_count, limits),
            Ok(false)
        );
        assert_eq!(
            compare_nominal_census_with_ledger(&fixture, &contract, case, &bad_total, limits),
            Ok(false)
        );
    }

    #[test]
    fn independently_sealed_trap_facts_compare_after_local_validation() {
        use crate::execution::{prepare_execution, AdmissionLimits};
        let executable =
            prepare_execution("fn demo()->bool{return true;}", AdmissionLimits::default()).unwrap();
        let contract = contract::Contract::extract(
            &executable,
            executable.entry("demo").unwrap(),
            contract::Limits::default(),
        )
        .unwrap();
        let left_atoms = [
            Atom::Exact(0),
            Atom::Exact(0),
            Atom::Exact(3),
            Atom::Activation(1),
            Atom::Exact(0),
            Atom::Exact(1002),
            Atom::Exact(0),
        ];
        let matching_atoms = [
            Atom::Exact(0),
            Atom::Exact(0),
            Atom::Exact(3),
            Atom::Activation(9),
            Atom::Exact(0),
            Atom::Exact(1002),
            Atom::Exact(0),
        ];
        let different_atoms = [
            Atom::Exact(0),
            Atom::Exact(0),
            Atom::Exact(3),
            Atom::Activation(9),
            Atom::Exact(0),
            Atom::Exact(1003),
            Atom::Exact(0),
        ];
        let wrong_range_atoms = [
            Atom::Exact(0),
            Atom::Exact(0),
            Atom::Exact(3),
            Atom::Activation(9),
            Atom::Exact(1),
            Atom::Exact(1002),
            Atom::Exact(0),
        ];
        let left_facts = [Fact {
            kind: FactKind::RangeTrap,
            atoms: &left_atoms,
        }];
        let matching_facts = [Fact {
            kind: FactKind::RangeTrap,
            atoms: &matching_atoms,
        }];
        let different_facts = [Fact {
            kind: FactKind::RangeTrap,
            atoms: &different_atoms,
        }];
        let wrong_range_facts = [Fact {
            kind: FactKind::RangeTrap,
            atoms: &wrong_range_atoms,
        }];
        // These fabricated test-only seals exercise the comparator in isolation.
        // They do not claim that a 1003 trace or changed range identity passes
        // either engine's local guards for the selected approved plan.
        let left = test_view(&contract, &left_facts, 1, [4; 32]);
        let matching = test_view(&contract, &matching_facts, 2, [5; 32]);
        let different = test_view(&contract, &different_facts, 3, [6; 32]);
        let wrong_range = test_view(&contract, &wrong_range_facts, 4, [7; 32]);
        assert_eq!(
            compare_views(&left, &matching, ComparisonLimits::default()),
            Comparison::Equal
        );
        assert_eq!(
            compare_views(&left, &different, ComparisonLimits::default()),
            Comparison::Different { record: 0 }
        );
        assert_eq!(
            compare_views(&different, &left, ComparisonLimits::default()),
            Comparison::Different { record: 0 }
        );
        assert_eq!(
            compare_views(&left, &wrong_range, ComparisonLimits::default()),
            Comparison::Different { record: 0 }
        );
    }

    #[test]
    fn raw_and_canonical_range_identities_remain_distinct() {
        let mut activations = Pairs::new(4).unwrap();
        let mut work_ids = Pairs::new(4).unwrap();
        let mut budget = Work(100);
        let raw = SlotIdentity {
            activation: 1,
            owner_function: 6,
            role: 3,
            subject: 7,
            generation: 1,
            kind: 2,
            nominal_type: 0xffff_fffd,
        };
        let corresponding = SlotIdentity {
            activation: 9,
            ..raw
        };
        assert_eq!(
            same_atom(
                Atom::Slot(raw),
                Atom::Slot(corresponding),
                &mut activations,
                &mut work_ids,
                &mut budget
            ),
            Ok(true)
        );
        let canonical_range = SlotIdentity {
            nominal_type: 2,
            ..corresponding
        };
        assert_eq!(
            same_atom(
                Atom::Slot(raw),
                Atom::Slot(canonical_range),
                &mut activations,
                &mut work_ids,
                &mut budget
            ),
            Ok(false)
        );
    }

    #[test]
    fn widened_trap_high_half_is_part_of_semantic_correspondence() {
        use crate::execution::{prepare_execution, AdmissionLimits};
        let executable =
            prepare_execution("fn demo()->bool{return true;}", AdmissionLimits::default()).unwrap();
        let contract = contract::Contract::extract(
            &executable,
            executable.entry("demo").unwrap(),
            contract::Limits::default(),
        )
        .unwrap();
        let low = i64::MAX as u64;
        let left_atoms = [
            Atom::Exact(0),
            Atom::Exact(0),
            Atom::Exact(3),
            Atom::Activation(1),
            Atom::Exact(2),
            Atom::Exact(low),
            Atom::Exact(u64::MAX),
        ];
        let right_atoms = [
            Atom::Exact(0),
            Atom::Exact(0),
            Atom::Exact(3),
            Atom::Activation(9),
            Atom::Exact(2),
            Atom::Exact(low),
            Atom::Exact(u64::MAX),
        ];
        let wrong_atoms = [
            Atom::Exact(0),
            Atom::Exact(0),
            Atom::Exact(3),
            Atom::Activation(9),
            Atom::Exact(2),
            Atom::Exact(low),
            Atom::Exact(0),
        ];
        let left_facts = [Fact {
            kind: FactKind::RangeTrap,
            atoms: &left_atoms,
        }];
        let right_facts = [Fact {
            kind: FactKind::RangeTrap,
            atoms: &right_atoms,
        }];
        let wrong_facts = [Fact {
            kind: FactKind::RangeTrap,
            atoms: &wrong_atoms,
        }];
        // Mock seals test only the comparator; they are never engine validity proof.
        let left = test_view(&contract, &left_facts, 1, [4; 32]);
        let right = test_view(&contract, &right_facts, 2, [5; 32]);
        let wrong = test_view(&contract, &wrong_facts, 3, [6; 32]);
        assert_eq!(
            compare_views(&left, &right, ComparisonLimits::default()),
            Comparison::Equal
        );
        assert_eq!(
            compare_views(&left, &wrong, ComparisonLimits::default()),
            Comparison::Different { record: 0 }
        );
    }
}
