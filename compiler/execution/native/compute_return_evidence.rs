//! Detached EV2 normal Return chronology for the original compute closure.
//!
//! The rows name semantic slots and links. Canonical physical colors and
//! actual work, activation, and slot replay require the full carrier proof.
//! This module installs no OperationFacts.

use super::super::contract::Contract;
use super::super::{ExecutionError, RuntimeValue};
use super::accounted_compute_cut_ledger::{ComputeCut, CutSite};
use super::accounted_machine_next::NextGate;
use super::compute_plan;
use super::interpreter_ordered_cuts::NominalFixtureObservation;
use super::plan::{self, NativePlanV1, Publication, ReachRelationship, SlotRole};
use crate::hir::{FieldId, FunctionId, RangeTypeId, RecordId};
use crate::lexer::Span;
use crate::mir::Origin;

const ROOT: FunctionId = FunctionId(2);

fn source_error() -> ExecutionError {
    ExecutionError::integrity("N1 compute Return source and geometry")
}

fn cut_error() -> ExecutionError {
    ExecutionError::integrity("N1 compute Return cut ownership and order")
}

fn delivery_error() -> ExecutionError {
    ExecutionError::integrity("N1 compute Return typed delivery")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Slot {
    operation: usize,
    role: SlotRole,
    subject: usize,
    generation: u32,
    nominal: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Transition {
    Fuel,
    Reached(ReachRelationship),
    SuspendChild(ReachRelationship),
    Depth,
    Lookup(Slot),
    Publish,
    Reserve(Slot),
    Move {
        source: Slot,
        destination: Slot,
    },
    Retire(Slot),
    Leave {
        activation: u32,
        parent: u32,
        result: Slot,
    },
    Deliver {
        result: Slot,
        payload: [i64; 2],
        mask: u16,
    },
    ValueComplete {
        result: Slot,
        resume: usize,
    },
    EntryComplete,
    Terminal {
        primary: u8,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Row {
    owner: usize,
    transition: Transition,
}

pub(super) struct NominalReturn {
    entry: usize,
    returned: usize,
    operand: usize,
    return_edge: ReachRelationship,
    operand_edge: ReachRelationship,
    state: Slot,
    next: Slot,
    pending: Slot,
    delivery: Slot,
    origin: Origin,
    expression: Span,
    payload: [i64; 2],
    storage_cuts: [(u64, u64); 3],
    final_storage: u64,
    peak_storage: u64,
}

impl NominalReturn {
    pub(super) fn derive(
        plan: &NativePlanV1<'_>,
        retained: &Contract<'_>,
    ) -> Result<Self, ExecutionError> {
        let prefix = plan::propose_compute_root_return_prefix(plan, retained)?;
        let shape = compute_plan::structure(plan).map_err(|_| source_error())?;
        let (returned, operand) = (prefix.operation(), prefix.operand());
        let exit = plan.operations[returned].block;
        let return_edge = plan::contained_relationship(
            plan,
            shape.root_entry,
            prefix.producer(),
            returned,
            Some(exit),
        )?;
        let operand_edge = plan::operand_relationship(plan, returned, 0)?;
        if !plan::relationship_matches(plan, return_edge)
            || !plan::relationship_matches(plan, operand_edge)
            || usize::try_from(operand_edge.operation).ok() != Some(operand)
            || operand_edge.operand_ordinal != 0
            || operand_edge.parent_operand_arity != 1
        {
            return Err(source_error());
        }
        let origin = retained.executable.origin(ROOT, exit)?;
        let expression = plan.operations[operand]
            .expression
            .as_ref()
            .ok_or_else(source_error)?
            .span;
        let iterations = compute_plan::nominal_control_path(plan).map_err(|_| source_error())?;
        super::liveness::validate_compute_nominal_recurrence(plan, retained, &iterations)
            .map_err(|_| source_error())?;
        let final_iteration = iterations.last().ok_or_else(source_error)?;
        let state = Slot {
            operation: shape.initial_let,
            role: SlotRole::Local,
            subject: 0,
            generation: 1,
            nominal: 0x8000_0000,
        };
        let next = Slot {
            operation: shape.next_let,
            role: SlotRole::Local,
            subject: 1,
            generation: final_iteration.proposed_next_generation,
            nominal: 0,
        };
        let pending = Slot {
            operation: operand,
            role: SlotRole::Expression,
            subject: operand,
            ..state
        };
        let delivery = Slot {
            operation: returned,
            role: SlotRole::ReturnDelivery,
            subject: returned,
            ..state
        };
        let geometry = compute_plan::nominal_complete_geometry(plan).map_err(|_| source_error())?;
        let tail = geometry.rows().last_chunk::<3>().ok_or_else(source_error)?;
        let mut storage_cuts = [(0, 0); 3];
        for (index, (cut, expected)) in tail
            .iter()
            .zip([
                (operand, 0, Publication::LookupOnly),
                (operand, 1, Publication::Value),
                (returned, 0, Publication::Value),
            ])
            .enumerate()
        {
            if (cut.operation, cut.cut_ordinal, cut.publication) != expected
                || !cut.succeeded
                || cut.occurrence != 1
            {
                return Err(source_error());
            }
            storage_cuts[index] = (cut.current_bytes, cut.prospective_bytes);
        }
        // Geometry ends just before consumption of the published result.
        // Both record fields cease to be charged on final delivery.
        let field_bytes =
            u64::try_from(retained.schedule().machine[5]).map_err(|_| source_error())?;
        let final_storage = field_bytes
            .checked_mul(2)
            .and_then(|bytes| geometry.current().checked_sub(bytes))
            .ok_or_else(source_error)?;
        Ok(Self {
            entry: shape.root_entry,
            returned,
            operand,
            return_edge,
            operand_edge,
            state,
            next,
            pending,
            delivery,
            origin,
            expression,
            payload: [final_iteration.after_x, final_iteration.after_left],
            storage_cuts,
            final_storage,
            peak_storage: geometry.maximum_attempted(),
        })
    }

    fn nominal_rows(&self) -> [Row; 20] {
        use Transition::*;
        let ret = |transition| Row {
            owner: self.returned,
            transition,
        };
        let operand = |transition| Row {
            owner: self.operand,
            transition,
        };
        // Nominal suspension does not grow the Task vector. The detached
        // static prefix separately retains the conditional growth case.
        [
            ret(Fuel),
            ret(Reached(self.return_edge)),
            ret(SuspendChild(self.operand_edge)),
            operand(Fuel),
            operand(Reached(self.operand_edge)),
            operand(Depth),
            operand(Lookup(self.state)),
            operand(Publish),
            operand(Reserve(self.pending)),
            operand(Move {
                source: self.state,
                destination: self.pending,
            }),
            operand(ValueComplete {
                result: self.pending,
                resume: self.returned,
            }),
            ret(Publish),
            ret(Reserve(self.delivery)),
            ret(Move {
                source: self.pending,
                destination: self.delivery,
            }),
            ret(Retire(self.next)),
            ret(Leave {
                activation: 1,
                parent: 0,
                result: self.delivery,
            }),
            ret(Deliver {
                result: self.delivery,
                payload: self.payload,
                mask: 0b11,
            }),
            ret(ValueComplete {
                result: self.delivery,
                resume: self.entry,
            }),
            Row {
                owner: self.entry,
                transition: EntryComplete,
            },
            ret(Terminal { primary: 2 }),
        ]
    }

    #[cfg(test)]
    fn check_nominal(&self, proposed: &[Row]) -> Result<(), usize> {
        let expected = self.nominal_rows();
        proposed
            .iter()
            .zip(&expected)
            .position(|(row, original)| row != original)
            .or_else(|| {
                (proposed.len() != expected.len()).then_some(proposed.len().min(expected.len()))
            })
            .map_or(Ok(()), Err)
    }
}

/// Verify the source links, fixed nominal storage progression and typed
/// semantic slot chronology. There is no installed OperationFacts entry.
pub(super) fn check(
    plan: &NativePlanV1<'_>,
    retained: &Contract<'_>,
) -> Result<(), ExecutionError> {
    let source = NominalReturn::derive(plan, retained)?;
    let rows = source.nominal_rows();
    if source.storage_cuts != [(1264, 1264), (1216, 1264), (1216, 1264)]
        || source.final_storage != 1088
        || source.peak_storage != 1328
        || source.next.generation != 64
        || source.payload != [140, 0]
        || rows
            .iter()
            .filter(|row| row.owner == source.returned)
            .count()
            != 11
        || rows
            .iter()
            .filter(|row| row.owner == source.operand)
            .count()
            != 8
    {
        return Err(source_error());
    }
    Ok(())
}

/// Compare the checked diagnostic cut suffix and independently validated
/// ordinary delivery with retained source and geometry. Ordinary Capture
/// exposes neither carrier slots nor OP_COMPLETE records.
pub(super) fn check_diagnostic_tail(
    source: &NominalReturn,
    cuts: &[ComputeCut],
    ordinary: &NominalFixtureObservation,
) -> Result<(), ExecutionError> {
    let returned = u32::try_from(source.returned).map_err(|_| source_error())?;
    let operand = u32::try_from(source.operand).map_err(|_| source_error())?;
    let expected = [
        (
            returned,
            NextGate::Fuel,
            CutSite::Charge,
            (1673, 1674),
            None,
        ),
        (
            operand,
            NextGate::Fuel,
            CutSite::Charge,
            (1674, 1675),
            Some(source.expression),
        ),
        (
            operand,
            NextGate::ExpressionDepth,
            CutSite::Depth,
            (0, 1),
            Some(source.expression),
        ),
        (
            operand,
            NextGate::Storage,
            CutSite::MoveLookup,
            source.storage_cuts[0],
            Some(source.expression),
        ),
        (
            operand,
            NextGate::Storage,
            CutSite::ValuePublication,
            source.storage_cuts[1],
            Some(source.expression),
        ),
        (
            returned,
            NextGate::Storage,
            CutSite::ReturnPublication,
            source.storage_cuts[2],
            None,
        ),
    ];
    let suffix = cuts.last_chunk::<6>().ok_or_else(cut_error)?;
    for (cut, (owner, kind, site, (before, prospective), expression)) in suffix.iter().zip(expected)
    {
        let occurrence = if owner == returned { 1673 } else { 1674 };
        if (
            cut.operation,
            cut.kind,
            cut.site,
            cut.before,
            cut.prospective,
            cut.expression,
        ) != (owner, kind, site, before, prospective, expression)
            || cut.origin != source.origin
            || cut.occurrence != occurrence
        {
            return Err(cut_error());
        }
    }
    if cuts[..cuts.len() - suffix.len()]
        .iter()
        .any(|cut| cut.operation == returned || cut.operation == operand)
    {
        return Err(cut_error());
    }
    let Ok(RuntimeValue::Record { record, fields }) = &ordinary.outcome else {
        return Err(delivery_error());
    };
    if *record != RecordId(0) || fields.len() != 2 {
        return Err(delivery_error());
    }
    for (i, (id, field)) in fields.iter().enumerate() {
        let index = 1 - i;
        if *id != FieldId(index)
            || field.ty != RangeTypeId(index)
            || field.value != source.payload[index]
        {
            return Err(delivery_error());
        }
    }
    if ordinary.fuel != 1675
        || ordinary.storage as u64 != source.final_storage
        || ordinary.peak_storage as u64 != source.peak_storage
        || (ordinary.frames, ordinary.pending_tasks, ordinary.values) != (0, 0, 0)
        || ordinary.retained_state.is_some()
    {
        return Err(delivery_error());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::execution::native::{admit, fixture::Fixture};

    #[test]
    fn compute_slice_return_rejects_wrong_generation_cut_and_terminal_delivery_order() {
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let retained = admit::admit(&fixture, ROOT).unwrap();
        let plan = plan::lower(&fixture, &retained).unwrap();
        let source = NominalReturn::derive(&plan, &retained).unwrap();
        check(&plan, &retained).unwrap();
        let original = source.nominal_rows();
        assert!(source.check_nominal(&original).is_ok());

        let mut stale = original;
        stale[14].transition = Transition::Retire(Slot {
            generation: 63,
            ..source.next
        });
        assert_eq!(source.check_nominal(&stale), Err(14));
        let mut wrong_cut_owner = original;
        wrong_cut_owner[11].owner = source.operand;
        assert_eq!(source.check_nominal(&wrong_cut_owner), Err(11));
        let mut post_move_vacancy = original.to_vec();
        post_move_vacancy.insert(
            10,
            Row {
                owner: source.operand,
                transition: Transition::Retire(source.state),
            },
        );
        assert_eq!(source.check_nominal(&post_move_vacancy), Err(10));
        let mut wrong_delivery = original;
        wrong_delivery[16].transition = Transition::Deliver {
            result: source.pending,
            payload: source.payload,
            mask: 0b11,
        };
        assert_eq!(source.check_nominal(&wrong_delivery), Err(16));
        let mut premature_terminal = original;
        premature_terminal.swap(18, 19);
        assert_eq!(source.check_nominal(&premature_terminal), Err(18));
        let mut absent_completion = original.to_vec();
        absent_completion.remove(17);
        assert_eq!(source.check_nominal(&absent_completion), Err(17));
        let mut wrong_resume = original;
        wrong_resume[17].transition = Transition::ValueComplete {
            result: source.delivery,
            resume: source.operand,
        };
        assert_eq!(source.check_nominal(&wrong_resume), Err(17));
    }
}
