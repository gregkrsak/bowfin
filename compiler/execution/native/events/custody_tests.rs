//! Detached component controls. These do not authenticate a carrier or plan,
//! execute a native product, establish complete replay, or construct a view.

use super::super::super::machine::conformance::{n1::with_test_native_activity, Incomplete};
use super::super::{admit, carrier::N1EventV1, fixture::Fixture, plan};
use super::*;

// This detached helper exists only in this private test module. A real owner
// identity cannot be injected through it or used to create a replay claim.
fn synthetic_claim(
    budget: &SharedReplayBudget,
    identity: super::super::super::machine::conformance::n1::SyntheticReplayIdentity,
) -> Result<ReplayClaim<'_>, Incomplete> {
    if identity.is_owner_scoped() {
        return Err(Incomplete::Authority);
    }
    let mut claim = budget.issue_claim()?;
    claim.attempt =
        Some(super::super::super::machine::conformance::n1::ReplayCorrelation::Synthetic(identity));
    Ok(claim)
}

#[test]
fn different_local_attempt_rejects_already_open_occurrence_without_touching_foreign_claim() {
    with_test_native_activity(|activity| {
        let nonce = activity.nonce();
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("short").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let mut plan = plan::lower(&fixture, &contract).unwrap();
        plan::populate_short_left_literal(&mut plan).unwrap();
        let relationships = short_work_relationships(&plan).unwrap();
        let operation = relationships[3].operation;
        let parent = relationships[2].operation;
        let op = &plan.operations[operation];
        let context = OperandContext {
            work: Some(40),
            parent_work: Some(30),
            activation: Some(1),
            fuel: Some(3),
            attempted_fuel: Some(4),
            continuation_operation: Some(parent as u64),
            producer_operation: Some(parent as u64),
            ..OperandContext::default()
        };
        let guards = StepGuards {
            success: Some(false),
            ..StepGuards::default()
        };
        let cut = N1EventV1 {
            sequence: 0,
            kind: 1,
            function: op.function.0 as u32,
            block: op.block.0 as u32,
            operation: operation as u32,
            activation: 1,
            subject: 1,
            payload0: 3,
            payload1: 4,
        };
        let reached = N1EventV1 {
            sequence: 1,
            kind: 2,
            subject: 40,
            payload0: 30 | (2u64 << 48),
            payload1: (parent as u64) | ((parent as u64) << 32),
            ..cut
        };

        // Paired positive: the very same candidate reached record is valid
        // for a distinct, internally consistent component replay.
        let positive_budget = SharedReplayBudget::new(20_000_000, 20_000_000).unwrap();
        let positive_id = activity
            .fresh_synthetic_replay_attempt(nonce)
            .unwrap()
            .into_identity();
        let positive_claim = synthetic_claim(&positive_budget, positive_id).unwrap();
        let positive_slots = SlotReplay::with_shared(&positive_claim).unwrap();
        let mut positive = OccurrenceReplay::with_shared(&positive_claim).unwrap();
        assert!(positive.begin(&plan, 40, operation));
        assert!(positive.consume(&plan, 40, &cut, &context, &positive_slots, &guards));
        assert!(positive.consume(&plan, 40, &reached, &context, &positive_slots, &guards));
        assert_eq!(positive_claim.failure(), None);

        let receiver_budget = SharedReplayBudget::new(20_000_000, 20_000_000).unwrap();
        let foreign_budget = SharedReplayBudget::new(20_000_000, 20_000_000).unwrap();
        // This synthetic helper bypasses external association, deliberately limiting
        // this to the local component boundary.
        let receiver_id = activity
            .fresh_synthetic_replay_attempt(nonce)
            .unwrap()
            .into_identity();
        let foreign_id = activity
            .fresh_synthetic_replay_attempt(nonce)
            .unwrap()
            .into_identity();
        assert_ne!(receiver_id, foreign_id);
        let receiver_claim = synthetic_claim(&receiver_budget, receiver_id).unwrap();
        let foreign_claim = synthetic_claim(&foreign_budget, foreign_id).unwrap();
        let receiver_slots = SlotReplay::with_shared(&receiver_claim).unwrap();
        let foreign_slots = SlotReplay::with_shared(&foreign_claim).unwrap();
        let mut occurrences = OccurrenceReplay::with_shared(&receiver_claim).unwrap();
        assert!(occurrences.begin(&plan, 40, operation));
        assert!(occurrences.consume(&plan, 40, &cut, &context, &receiver_slots, &guards));
        let position = occurrences.active.get(&40).unwrap().next;
        let foreign_resources = foreign_claim.remaining();

        assert!(!occurrences.consume(&plan, 40, &reached, &context, &foreign_slots, &guards));
        assert_eq!(occurrences.active.get(&40).unwrap().next, position);
        assert_eq!(receiver_claim.failure(), Some(Incomplete::InvalidState));
        assert_eq!(foreign_claim.failure(), None);
        assert_eq!(foreign_claim.remaining(), foreign_resources);
        assert!(!occurrences.consume(&plan, 40, &reached, &context, &receiver_slots, &guards));
        assert_eq!(occurrences.active.get(&40).unwrap().next, position);
        assert_eq!(receiver_claim.failure(), Some(Incomplete::InvalidState));
    });
}

#[test]
fn substituted_attempt_identity_rejects_even_when_claim_pointer_is_unchanged() {
    with_test_native_activity(|activity| {
        let nonce = activity.nonce();
        let receiver_id = activity
            .fresh_synthetic_replay_attempt(nonce)
            .unwrap()
            .into_identity();
        let foreign_id = activity
            .fresh_synthetic_replay_attempt(nonce)
            .unwrap()
            .into_identity();
        assert_ne!(receiver_id, foreign_id);
        let receiver_budget = SharedReplayBudget::new(20_000_000, 20_000_000).unwrap();
        let foreign_budget = SharedReplayBudget::new(20_000_000, 20_000_000).unwrap();
        let receiver_claim = synthetic_claim(&receiver_budget, receiver_id).unwrap();
        let foreign_claim = synthetic_claim(&foreign_budget, foreign_id).unwrap();
        let mut slots = SlotReplay::with_shared(&receiver_claim).unwrap();
        let mut receiver = ReplayBudget::new(0, 1000).unwrap();
        receiver.shared = Some(&receiver_claim);
        receiver.attempt = receiver_claim.attempt_identity();
        assert!(receiver.allow_slots_execution(&slots));
        let foreign_resources = foreign_claim.remaining();
        // Test-only identity substitution keeps the slot's borrowed claim
        // unchanged, ensuring pointer equality cannot mask a crossed attempt.
        slots.attempt = Some(
            super::super::super::machine::conformance::n1::ReplayCorrelation::Synthetic(foreign_id),
        );
        assert!(!receiver.allow_slots_execution(&slots));
        assert_eq!(receiver_claim.failure(), Some(Incomplete::InvalidState));
        assert_eq!(foreign_claim.failure(), None);
        assert_eq!(foreign_claim.remaining(), foreign_resources);
        slots.attempt = Some(
            super::super::super::machine::conformance::n1::ReplayCorrelation::Synthetic(
                receiver_id,
            ),
        );
        assert!(!receiver.allow_slots_execution(&slots));
        assert_eq!(receiver_claim.failure(), Some(Incomplete::InvalidState));
    });
}

#[test]
fn substituted_open_cursor_poison_is_receiver_local_and_sticky() {
    use super::super::plan::ExitTarget;
    with_test_native_activity(|activity| {
        let nonce = activity.nonce();
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("short").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let mut plan = plan::lower(&fixture, &contract).unwrap();
        plan::populate_short_left_literal(&mut plan).unwrap();
        let relationships = short_work_relationships(&plan).unwrap();
        let operation = relationships[3].operation;
        let parent = relationships[2].operation;
        let op = &plan.operations[operation];
        let context = OperandContext {
            work: Some(40),
            parent_work: Some(30),
            activation: Some(1),
            fuel: Some(3),
            attempted_fuel: Some(4),
            continuation_operation: Some(parent as u64),
            producer_operation: Some(parent as u64),
            ..OperandContext::default()
        };
        let guards = StepGuards {
            success: Some(false),
            ..StepGuards::default()
        };
        let cut = N1EventV1 {
            sequence: 0,
            kind: 1,
            function: op.function.0 as u32,
            block: op.block.0 as u32,
            operation: operation as u32,
            activation: 1,
            subject: 1,
            payload0: 3,
            payload1: 4,
        };
        let reached = N1EventV1 {
            sequence: 1,
            kind: 2,
            subject: 40,
            payload0: 30 | (2u64 << 48),
            payload1: (parent as u64) | ((parent as u64) << 32),
            ..cut
        };
        // Component-level positive: the same plan-derived failed-fuel path
        // reaches its own limit exit before removing the matching cursor.
        let positive_budget = SharedReplayBudget::new(20_000_000, 20_000_000).unwrap();
        let positive_id = activity
            .fresh_synthetic_replay_attempt(nonce)
            .unwrap()
            .into_identity();
        let positive_claim = synthetic_claim(&positive_budget, positive_id).unwrap();
        let positive_slots = SlotReplay::with_shared(&positive_claim).unwrap();
        let mut positive = OccurrenceReplay::with_shared(&positive_claim).unwrap();
        assert!(positive.begin(&plan, 40, operation));
        assert!(positive.consume(&plan, 40, &cut, &context, &positive_slots, &guards));
        assert!(positive.consume(&plan, 40, &reached, &context, &positive_slots, &guards));
        assert!(positive.finish_stopped(40, ExitTarget::LimitUnwind));
        assert_eq!(positive_claim.failure(), None);
        for action in 0..4 {
            let receiver_budget = SharedReplayBudget::new(20_000_000, 20_000_000).unwrap();
            let foreign_budget = SharedReplayBudget::new(20_000_000, 20_000_000).unwrap();
            let receiver_id = activity
                .fresh_synthetic_replay_attempt(nonce)
                .unwrap()
                .into_identity();
            let foreign_id = activity
                .fresh_synthetic_replay_attempt(nonce)
                .unwrap()
                .into_identity();
            let receiver_claim = synthetic_claim(&receiver_budget, receiver_id).unwrap();
            let foreign_claim = synthetic_claim(&foreign_budget, foreign_id).unwrap();
            let receiver_slots = SlotReplay::with_shared(&receiver_claim).unwrap();
            let foreign_slots = SlotReplay::with_shared(&foreign_claim).unwrap();
            let mut receiver = OccurrenceReplay::with_shared(&receiver_claim).unwrap();
            let mut foreign = OccurrenceReplay::with_shared(&foreign_claim).unwrap();
            assert!(receiver.begin(&plan, 40, operation));
            assert!(foreign.begin(&plan, 40, operation));
            assert!(receiver.consume(&plan, 40, &cut, &context, &receiver_slots, &guards));
            assert!(foreign.consume(&plan, 40, &cut, &context, &foreign_slots, &guards));
            if action == 3 {
                assert!(foreign.consume(&plan, 40, &reached, &context, &foreign_slots, &guards));
            }
            std::mem::swap(
                receiver.active.get_mut(&40).unwrap(),
                foreign.active.get_mut(&40).unwrap(),
            );
            let next = receiver.active.get(&40).unwrap().next;
            let foreign_remaining = foreign_claim.remaining();
            match action {
                0 => assert!(!receiver.consume(
                    &plan,
                    40,
                    &reached,
                    &context,
                    &receiver_slots,
                    &guards
                )),
                1 => assert!(!receiver.skip_disabled(&plan, 40, &guards)),
                2 => assert!(!receiver.finish(&plan, 40)),
                _ => assert!(!receiver.finish_stopped(40, ExitTarget::LimitUnwind)),
            }
            assert_eq!(receiver.active.get(&40).unwrap().next, next);
            assert_eq!(receiver_claim.failure(), Some(Incomplete::InvalidState));
            assert_eq!(foreign_claim.failure(), None);
            assert_eq!(foreign_claim.remaining(), foreign_remaining);
            // Restoring the receiver's original cursor cannot clear the fault.
            std::mem::swap(
                receiver.active.get_mut(&40).unwrap(),
                foreign.active.get_mut(&40).unwrap(),
            );
            assert!(!receiver.consume(&plan, 40, &reached, &context, &receiver_slots, &guards));
            assert_eq!(receiver_claim.failure(), Some(Incomplete::InvalidState));
        }
    });
}

#[test]
fn matching_and_foreign_cursor_at_disabled_growth_step() {
    with_test_native_activity(|activity| {
        let nonce = activity.nonce();
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("short").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let mut plan = plan::lower(&fixture, &contract).unwrap();
        plan::populate_short_and(&mut plan).unwrap();
        let relationships = short_work_relationships(&plan).unwrap();
        let operation = relationships[2].operation;
        let parent = relationships[1].operation;
        let op = &plan.operations[operation];
        let context = OperandContext {
            work: Some(40),
            parent_work: Some(30),
            activation: Some(1),
            fuel: Some(2),
            attempted_fuel: Some(3),
            prior_expression_depth: Some(0),
            expression_depth: Some(1),
            continuation_operation: Some(parent as u64),
            producer_operation: Some(parent as u64),
            ..OperandContext::default()
        };
        let guards = StepGuards {
            success: Some(true),
            growth: Some(false),
            ..StepGuards::default()
        };
        let fuel = N1EventV1 {
            sequence: 0,
            kind: 1,
            function: op.function.0 as u32,
            block: op.block.0 as u32,
            operation: operation as u32,
            activation: 1,
            subject: 1,
            payload0: 2,
            payload1: 3,
        };
        let reached = N1EventV1 {
            sequence: 1,
            kind: 2,
            subject: 40,
            payload0: 30 | (1u64 << 48),
            payload1: (parent as u64) | ((parent as u64) << 32),
            ..fuel
        };
        let depth = N1EventV1 {
            sequence: 2,
            kind: 1,
            subject: 3,
            payload0: 0,
            payload1: 1,
            ..fuel
        };
        for crossed in [false, true] {
            let receiver_budget = SharedReplayBudget::new(20_000_000, 20_000_000).unwrap();
            let foreign_budget = SharedReplayBudget::new(20_000_000, 20_000_000).unwrap();
            let receiver_id = activity
                .fresh_synthetic_replay_attempt(nonce)
                .unwrap()
                .into_identity();
            let foreign_id = activity
                .fresh_synthetic_replay_attempt(nonce)
                .unwrap()
                .into_identity();
            let receiver_claim = synthetic_claim(&receiver_budget, receiver_id).unwrap();
            let foreign_claim = synthetic_claim(&foreign_budget, foreign_id).unwrap();
            let receiver_slots = SlotReplay::with_shared(&receiver_claim).unwrap();
            let foreign_slots = SlotReplay::with_shared(&foreign_claim).unwrap();
            let mut receiver = OccurrenceReplay::with_shared(&receiver_claim).unwrap();
            let mut foreign = OccurrenceReplay::with_shared(&foreign_claim).unwrap();
            assert!(receiver.begin(&plan, 40, operation));
            assert!(foreign.begin(&plan, 40, operation));
            for event in [&fuel, &reached, &depth] {
                assert!(receiver.consume(&plan, 40, event, &context, &receiver_slots, &guards));
                assert!(foreign.consume(&plan, 40, event, &context, &foreign_slots, &guards));
            }
            if crossed {
                std::mem::swap(
                    receiver.active.get_mut(&40).unwrap(),
                    foreign.active.get_mut(&40).unwrap(),
                );
            }
            let before = receiver.active.get(&40).unwrap().next;
            let foreign_remaining = foreign_claim.remaining();
            assert_eq!(receiver.skip_disabled(&plan, 40, &guards), !crossed);
            assert_eq!(
                receiver.active.get(&40).unwrap().next,
                if crossed { before } else { before + 1 }
            );
            assert_eq!(
                receiver_claim.failure(),
                crossed.then_some(Incomplete::InvalidState)
            );
            assert_eq!(foreign_claim.failure(), None);
            assert_eq!(foreign_claim.remaining(), foreign_remaining);
        }
    });
}

#[test]
fn matching_and_foreign_cursor_at_normal_completion() {
    with_test_native_activity(|activity| {
        let nonce = activity.nonce();
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let root = fixture.executable().entry("short").unwrap();
        let contract = admit::admit(&fixture, root).unwrap();
        let mut plan = plan::lower(&fixture, &contract).unwrap();
        plan::populate_short_left_literal(&mut plan).unwrap();
        let relationships = short_work_relationships(&plan).unwrap();
        let operation = relationships[3].operation;
        let parent = relationships[2].operation;
        let op = &plan.operations[operation];
        let color = op.facts.as_ref().unwrap().slots[0].color;
        let mut context = OperandContext {
            work: Some(40),
            parent_work: Some(30),
            activation: Some(1),
            fuel: Some(3),
            attempted_fuel: Some(4),
            prior_expression_depth: Some(1),
            expression_depth: Some(2),
            storage: Some(400),
            attempted_storage: Some(448),
            continuation_operation: Some(parent as u64),
            producer_operation: Some(parent as u64),
            ..OperandContext::default()
        };
        context.next_slot_generation[usize::from(color)] = Some(1);
        let guards = StepGuards {
            success: Some(true),
            ..StepGuards::default()
        };
        let fuel = N1EventV1 {
            sequence: 0,
            kind: 1,
            function: op.function.0 as u32,
            block: op.block.0 as u32,
            operation: operation as u32,
            activation: 1,
            subject: 1,
            payload0: 3,
            payload1: 4,
        };
        let reached = N1EventV1 {
            sequence: 1,
            kind: 2,
            subject: 40,
            payload0: 30 | (2u64 << 48),
            payload1: (parent as u64) | ((parent as u64) << 32),
            ..fuel
        };
        let depth = N1EventV1 {
            sequence: 2,
            kind: 1,
            subject: 3,
            payload0: 1,
            payload1: 2,
            ..fuel
        };
        let storage = N1EventV1 {
            sequence: 3,
            kind: 1,
            subject: 4,
            payload0: 400,
            payload1: 448,
            ..fuel
        };
        let reserve = N1EventV1 {
            sequence: 4,
            kind: 7,
            subject: u32::from(color) | (1 << 16),
            payload0: 1 | (9u64 << 32) | (1u64 << 48),
            payload1: (operation as u64) | (0xffff_fffeu64 << 32),
            ..fuel
        };
        let available = N1EventV1 {
            sequence: 5,
            kind: 7,
            subject: u32::from(color) | (3 << 16),
            payload0: 0,
            payload1: 0,
            ..fuel
        };
        let complete = N1EventV1 {
            sequence: 6,
            kind: 4,
            subject: 40,
            payload0: 1 | (u64::from(color) << 32),
            payload1: 30 | ((parent as u64) << 32),
            ..fuel
        };
        for crossed in [false, true] {
            let receiver_budget = SharedReplayBudget::new(20_000_000, 20_000_000).unwrap();
            let foreign_budget = SharedReplayBudget::new(20_000_000, 20_000_000).unwrap();
            let receiver_id = activity
                .fresh_synthetic_replay_attempt(nonce)
                .unwrap()
                .into_identity();
            let foreign_id = activity
                .fresh_synthetic_replay_attempt(nonce)
                .unwrap()
                .into_identity();
            let receiver_claim = synthetic_claim(&receiver_budget, receiver_id).unwrap();
            let foreign_claim = synthetic_claim(&foreign_budget, foreign_id).unwrap();
            let receiver_slots = SlotReplay::with_shared(&receiver_claim).unwrap();
            let foreign_slots = SlotReplay::with_shared(&foreign_claim).unwrap();
            let mut receiver = OccurrenceReplay::with_shared(&receiver_claim).unwrap();
            let mut foreign = OccurrenceReplay::with_shared(&foreign_claim).unwrap();
            assert!(receiver.begin(&plan, 40, operation));
            assert!(foreign.begin(&plan, 40, operation));
            for event in [
                &fuel, &reached, &depth, &storage, &reserve, &available, &complete,
            ] {
                assert!(receiver.consume(&plan, 40, event, &context, &receiver_slots, &guards));
                assert!(foreign.consume(&plan, 40, event, &context, &foreign_slots, &guards));
            }
            if crossed {
                std::mem::swap(
                    receiver.active.get_mut(&40).unwrap(),
                    foreign.active.get_mut(&40).unwrap(),
                );
            }
            let foreign_remaining = foreign_claim.remaining();
            assert_eq!(receiver.finish(&plan, 40), !crossed);
            assert_eq!(
                receiver_claim.failure(),
                crossed.then_some(Incomplete::InvalidState)
            );
            assert_eq!(foreign_claim.failure(), None);
            assert_eq!(foreign_claim.remaining(), foreign_remaining);
            assert_eq!(receiver.active.get(&40).is_some(), crossed);
        }
    });
}
