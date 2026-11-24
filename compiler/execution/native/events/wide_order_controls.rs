//! Synthetic ABI-row controls for one source-bound ordering check.

use super::super::{
    admit,
    carrier::{N1EventV1, N1InputV1, ABI_VERSION, EVENT_CAPACITY, INPUT_MAGIC, SLOT_CAPACITY},
    fixture::Fixture,
    plan::{
        lower, populate_wide_proposal, wide_reach_proposal, CutKind, EventKind, NativePlanV1,
        SlotAction, TemplateStep,
    },
};
use super::{
    framing_is_bounded, template_item_matches, wide_event_order_shape, wide_prefix_from_geometry,
};
use crate::execution::machine::conformance::Incomplete;

fn input(storage_limit: u64) -> N1InputV1 {
    let input = N1InputV1 {
        magic: INPUT_MAGIC,
        version: ABI_VERSION,
        input_bytes: 64,
        root: 6,
        slot_budget: SLOT_CAPACITY as u32,
        event_budget: EVENT_CAPACITY as u32,
        reserved: 0,
        fuel_limit: 8,
        storage_limit,
        call_depth_limit: 2,
        expression_depth_limit: 2,
        run_nonce: 1,
    };
    assert!(input.admit().is_ok());
    input
}

// Populate the static lanes from proposed operation-local templates. Dynamic
// work, activation, generation and value lanes are outside this order check.
fn row(plan: &NativePlanV1<'_>, operation: usize, step: &TemplateStep) -> N1EventV1 {
    use EventKind::*;
    let (kind, subject) = match step.kind {
        Cut | LimitStop => (
            if step.kind == Cut { 1 } else { 13 },
            match step.cut.unwrap() {
                CutKind::Fuel => 1,
                CutKind::CallDepth => 2,
                CutKind::ExpressionDepth => 3,
                CutKind::LogicalStorage => 4,
            },
        ),
        OpReached => (2, 0),
        OpSuspend => (3, 0),
        OpComplete => (4, 0),
        ActivationEnter => (5, 0),
        ActivationLeave => (6, 0),
        SlotWrite => {
            let slot = step.destination_slot.or(step.source_slot).unwrap();
            let action = match step.slot_action.unwrap() {
                SlotAction::Reserve => 1,
                SlotAction::Partial => 2,
                SlotAction::Available | SlotAction::InPlaceMutation => 3,
                SlotAction::Vacate => 4,
            };
            (7, u32::from(slot) | (action << 16))
        }
        SlotTransfer => (
            8,
            u32::from(step.source_slot.unwrap())
                | (u32::from(step.destination_slot.unwrap()) << 16),
        ),
        RangeTrap => (12, 0),
        Terminal => (14, 0),
        _ => panic!("unexpected wide template kind: {:?}", step.kind),
    };
    let owner = &plan.operations[operation];
    N1EventV1 {
        sequence: 0,
        kind,
        function: owner.function.0 as u32,
        block: owner.block.0 as u32,
        operation: operation as u32,
        activation: 0,
        subject,
        payload0: 0,
        payload1: 0,
    }
}

fn renumber(events: &mut [N1EventV1]) {
    for (sequence, event) in events.iter_mut().enumerate() {
        event.sequence = sequence as u64;
    }
}

fn synthetic_rows(plan: &NativePlanV1<'_>, limit: u64) -> Vec<N1EventV1> {
    let [entry, ret, binary, call, seed_entry, seed_ret, formed, right] = wide_reach_proposal(plan)
        .unwrap()
        .map(|site| site.operation as usize);
    let prediction = wide_prefix_from_geometry(plan, limit).unwrap();
    assert_eq!(
        (prediction.binary_operation, prediction.right_operation),
        (binary, right)
    );
    let mut events = Vec::with_capacity(59);
    let mut append = |operation: usize, indices: std::ops::Range<usize>| {
        let template = &plan.operations[operation].facts.as_ref().unwrap().template;
        for index in indices {
            let mut event = row(plan, operation, &template[index]);
            if operation == right && template[index].cut == Some(CutKind::LogicalStorage) {
                (event.payload0, event.payload1) = (prediction.before, prediction.attempted);
            }
            assert!(template_item_matches(plan, operation, index, &event));
            events.push(event);
        }
    };
    // Suspend the root subtraction for its left call. Finish the callee and
    // the call before suspending for the subtraction's original right child.
    for (operation, indices) in [
        (entry, 0..6),
        (ret, 0..4),
        (binary, 0..6),
        (call, 0..4),
        (seed_entry, 0..5),
        (seed_ret, 0..4),
        (formed, 0..7),
        (seed_ret, 4..10),
        (seed_entry, 5..6),
        (call, 4..5),
        (binary, 6..7),
    ] {
        append(operation, indices);
    }
    if prediction.right_published {
        append(right, 0..7);
        append(binary, 7..14);
    } else {
        append(right, 0..4);
        let suffix = plan
            .limit_suffixes
            .iter()
            .find(|suffix| {
                suffix.operation == right
                    && suffix.cut == CutKind::LogicalStorage
                    && suffix.cut_template_index == 3
                    && suffix.storage_ordinal == Some(0)
            })
            .unwrap();
        assert_eq!(suffix.primary, 7);
        for step in &suffix.steps {
            let mut event = row(plan, right, step);
            if step.kind == EventKind::LimitStop {
                (event.payload0, event.payload1) = (prediction.before, prediction.attempted);
            }
            events.push(event);
        }
    }
    renumber(&mut events);
    events
}

#[test]
fn evidence_integration_wide_951_952_order_rejects_first_event_disagreement() {
    let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
    let root = fixture.executable().entry("wide_trap").unwrap();
    let retained = admit::admit(&fixture, root).unwrap();
    let mut plan = lower(&fixture, &retained).unwrap();
    populate_wide_proposal(&mut plan).unwrap();
    let [_, ret, binary, call, seed_entry, seed_ret, formed, right] = wide_reach_proposal(&plan)
        .unwrap()
        .map(|owner| owner.operation);
    let rejected_order = |input: &N1InputV1, events: &mut [N1EventV1], control| {
        renumber(events);
        assert!(framing_is_bounded(events, EVENT_CAPACITY), "{control}");
        assert!(
            matches!(
                wide_event_order_shape(&plan, input, events),
                Err(Incomplete::InvalidState)
            ),
            "{control}"
        );
    };
    for (limit, event_count, binary_count, terminal_owner) in
        [(951, 52, 7, right), (952, 59, 14, binary)]
    {
        let input = input(limit);
        let events = synthetic_rows(&plan, limit);
        let path = wide_event_order_shape(&plan, &input, &events).unwrap();
        assert_eq!(path.count, event_count);
        assert!(framing_is_bounded(&events, EVENT_CAPACITY));
        assert_eq!(
            events.iter().filter(|row| row.operation == binary).count(),
            binary_count
        );
        let mut completing = vec![formed, seed_ret, seed_entry, call];
        if limit == 952 {
            completing.push(right);
        }
        assert_eq!(
            events
                .iter()
                .filter(|row| row.kind == 4)
                .map(|row| row.operation)
                .collect::<Vec<_>>(),
            completing
        );
        let cut = events
            .iter()
            .position(|row| row.operation == right && row.kind == 1 && row.subject == 4)
            .unwrap();
        assert_eq!((events[cut].payload0, events[cut].payload1), (904, 952));
        assert_eq!(path.template[cut], 3);
        if limit == 951 {
            assert_eq!(events[cut + 1].kind, 13);
            assert_eq!(path.template[cut + 1], u16::MAX);
        } else {
            assert_eq!(events[cut + 1].kind, 7);
            assert_eq!(path.template[cut + 1], 4);
        }
        let terminal = events.len() - 1;
        assert_eq!(
            (events[terminal].kind, events[terminal].operation),
            (14, terminal_owner)
        );
        let suspend = events
            .iter()
            .rposition(|row| row.operation == binary && row.kind == 3)
            .unwrap();
        let mut changed = events.clone();
        changed.remove(suspend);
        rejected_order(&input, &mut changed, "omit the right-operand suspension");
        let mut changed = events.clone();
        changed.insert(suspend, changed[suspend]);
        rejected_order(
            &input,
            &mut changed,
            "duplicate the right-operand suspension",
        );
        let mut changed = events.clone();
        changed.swap(suspend, suspend + 2);
        rejected_order(
            &input,
            &mut changed,
            "suspend after reaching the right operand",
        );
        let mut changed = events.clone();
        changed[suspend].operation = right;
        rejected_order(
            &input,
            &mut changed,
            "attribute the right-operand suspension to the child",
        );
        let mut changed = events.clone();
        changed.swap(terminal - 1, terminal);
        rejected_order(
            &input,
            &mut changed,
            "report terminal before activation leave",
        );
        let mut changed = events.clone();
        let completion = changed.iter_mut().rfind(|row| row.kind == 4).unwrap();
        completion.operation = binary;
        rejected_order(
            &input,
            &mut changed,
            "substitute Binary completion while preserving the count",
        );
        if limit == 952 {
            let trap_reserve = events
                .iter()
                .position(|row| row.operation == binary && row.kind == 7)
                .unwrap();
            assert_eq!(
                (
                    events[trap_reserve + 1].kind,
                    events[trap_reserve + 1].operation
                ),
                (7, binary)
            );
            let mut changed = events.clone();
            changed.swap(trap_reserve, trap_reserve + 1);
            rejected_order(
                &input,
                &mut changed,
                "publish the trap operand before reservation with identical kind and owner",
            );
            let normal = events.iter().rposition(|row| row.kind == 4).unwrap();
            let mut changed = events.clone();
            changed.remove(normal);
            rejected_order(
                &input,
                &mut changed,
                "omit the normally completed right operand",
            );
            for (owner, control) in [
                (binary, "complete the trapping Binary"),
                (ret, "complete the abandoned root Return"),
            ] {
                let mut changed = events.clone();
                let mut unexpected = events[terminal];
                unexpected.kind = 4;
                unexpected.operation = owner;
                changed.insert(terminal - 1, unexpected);
                rejected_order(&input, &mut changed, control);
            }
        }
        assert_eq!(
            wide_event_order_shape(&plan, &input, &events)
                .unwrap()
                .count,
            event_count
        );
    }
    rejected_order(
        &input(951),
        &mut synthetic_rows(&plan, 952),
        "cross the 952 rows with the 951 limits",
    );
    rejected_order(
        &input(952),
        &mut synthetic_rows(&plan, 951),
        "cross the 951 rows with the 952 limits",
    );
}
