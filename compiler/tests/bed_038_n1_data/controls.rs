//! Frozen §7 control expectations, not executed controls or results.
//! Every named guard also requires its own lawful positive control.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Guard {
    SemanticCorrespondence,
    LocalSequence,
    PlanValidation,
    ShortCircuit,
    ChildOrderMask,
    LocalReplay,
    NativeTrap,
    InterpreterPrimary,
    LocalIndependence,
    Evidence,
    Association,
    CoordinatorLimit,
    DepthMaximum,
    GeneratedAdmission,
    NonceIssuer,
    CoordinatorBudget,
    Responsibility,
    TrapOrLocal,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Classification {
    Different,
    MalformedInconclusive,
    Inconclusive,
    RejectBeforeEntry,
    RejectBeforeEmission,
    InvalidLimit,
    GeneratedNoWorkHeader,
    AssociationRejectedUnchanged,
    InvalidBudget,
    ExhaustedInconclusive,
    ResponsibilityFailure,
    TrapOrInconclusive,
    LocalValidityUnchanged,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Control {
    pub id: &'static str,
    pub guard: Guard,
    pub expected: Classification,
    pub requires_paired_positive: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RouteScope {
    Both,
    COnly,
    LlvmOnly,
}

/// The independence result applies only to the fixed invocation. A removed
/// or incorrectly associated peer has a separate comparison/admission result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PeerBoundary {
    ComparisonUnavailable,
    AssociationRejected,
}

impl Control {
    /// General controls must be exercised separately for each native route.
    /// The two narrow-arithmetic mutants belong only to their named route.
    pub fn route_scope(self) -> RouteScope {
        match self.id {
            "c_narrow_arithmetic" => RouteScope::COnly,
            "llvm_narrow_arithmetic" => RouteScope::LlvmOnly,
            _ => RouteScope::Both,
        }
    }

    pub fn peer_boundary(self) -> Option<PeerBoundary> {
        match self.id {
            "fa2_fixed_native_peer_removed"
            | "fa2_fixed_interpreter_peer_removed"
            | "fa4_fixed_local_peer_removed" => Some(PeerBoundary::ComparisonUnavailable),
            "fa2_fixed_native_peer_substituted"
            | "fa2_fixed_interpreter_peer_substituted"
            | "fa4_fixed_local_peer_substituted" => Some(PeerBoundary::AssociationRejected),
            _ => None,
        }
    }
}

use Classification as C;
use Guard as G;
/// Named rows remain distinct even when they share a guard; neither generic
/// rejection nor agreement of both native routes discharges a control.
pub const CONTROLS: &[Control] = &[
    Control {
        id: "consistent_wrong_in_range_value",
        guard: G::SemanticCorrespondence,
        expected: C::Different,
        requires_paired_positive: true,
    },
    // FA5 inventory only: these mutations must each reach the occurrence and
    // terminal-chain guard against both callable native routes. Listing a row
    // does not create a trace or establish that a control was executed.
    Control {
        id: "fa5_trapping_operation_completes",
        guard: G::LocalReplay,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "fa5_abandoned_ancestor_completes",
        guard: G::LocalReplay,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "fa5_lawful_completion_missing",
        guard: G::LocalReplay,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "fa5_count_preserving_completion_swap",
        guard: G::LocalReplay,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "fa5_completion_next_work_redirected",
        guard: G::LocalReplay,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    // FA4 inventory only: each driver must make a discriminating mutation of
    // its actual invocation and reach the named guard, alongside a lawful
    // positive. Merely listing these rows does not execute or satisfy them.
    Control {
        id: "fa4_call_failed_attempt_included",
        guard: G::DepthMaximum,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "fa4_expression_failed_attempt_included",
        guard: G::DepthMaximum,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "fa4_call_success_before_storage_omitted",
        guard: G::DepthMaximum,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "fa4_expression_success_before_storage_omitted",
        guard: G::DepthMaximum,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "fa4_call_updates_expression",
        guard: G::DepthMaximum,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "fa4_expression_updates_call",
        guard: G::DepthMaximum,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "fa4_configured_limit_copied",
        guard: G::DepthMaximum,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "fa4_skipped_structural_depth",
        guard: G::DepthMaximum,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "fa4_maximum_decreases_after_unwind",
        guard: G::DepthMaximum,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "fa4_fabricated_depth_cut",
        guard: G::LocalReplay,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "fa4_missing_depth_cut",
        guard: G::LocalReplay,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "fa4_missing_depth_stop",
        guard: G::LocalReplay,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "fa4_fuel_before_depth_fabricated",
        guard: G::LocalReplay,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "fa4_observation_exhausted_before_depth",
        guard: G::Evidence,
        expected: C::ExhaustedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "fa4_observation_exhausted_at_depth",
        guard: G::Evidence,
        expected: C::ExhaustedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "fa4_observation_exhausted_after_depth",
        guard: G::Evidence,
        expected: C::ExhaustedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "fa4_no_entry_nonzero_maximum",
        guard: G::GeneratedAdmission,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "fa4_fixed_local_peer_changed",
        guard: G::LocalIndependence,
        expected: C::LocalValidityUnchanged,
        requires_paired_positive: true,
    },
    Control {
        id: "fa4_fixed_local_peer_removed",
        guard: G::LocalIndependence,
        expected: C::LocalValidityUnchanged,
        requires_paired_positive: true,
    },
    Control {
        id: "fa4_fixed_local_peer_substituted",
        guard: G::LocalIndependence,
        expected: C::LocalValidityUnchanged,
        requires_paired_positive: true,
    },
    Control {
        id: "fa2_raw_literal_as_wide",
        guard: G::LocalReplay,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "fa2_raw_nominal_wrong_kind",
        guard: G::LocalReplay,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "fa2_raw_nonzero_high_half",
        guard: G::LocalReplay,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "fa2_raw_nonzero_mask",
        guard: G::LocalReplay,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "fa2_formed_range_as_raw",
        guard: G::LocalReplay,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "fa2_raw_uses_forbidden_role",
        guard: G::LocalReplay,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "fa2_native_trap_wrong_range",
        guard: G::NativeTrap,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "fa2_native_trap_header_disagrees",
        guard: G::NativeTrap,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "fa2_native_trap_event_disagrees",
        guard: G::NativeTrap,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "fa2_native_trap_terminal_disagrees",
        guard: G::NativeTrap,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "fa2_native_wide_trap_halves_inconsistent",
        guard: G::NativeTrap,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "fa2_native_raw_slot_rewritten_during_widening",
        guard: G::LocalReplay,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "fa2_interpreter_capture_disagrees_with_own_primary",
        guard: G::InterpreterPrimary,
        expected: C::Inconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "fa2_independently_valid_traps_differ",
        guard: G::SemanticCorrespondence,
        expected: C::Different,
        requires_paired_positive: true,
    },
    Control {
        id: "fa2_fixed_native_peer_changed",
        guard: G::LocalIndependence,
        expected: C::LocalValidityUnchanged,
        requires_paired_positive: true,
    },
    Control {
        id: "fa2_fixed_native_peer_removed",
        guard: G::LocalIndependence,
        expected: C::LocalValidityUnchanged,
        requires_paired_positive: true,
    },
    Control {
        id: "fa2_fixed_native_peer_substituted",
        guard: G::LocalIndependence,
        expected: C::LocalValidityUnchanged,
        requires_paired_positive: true,
    },
    Control {
        id: "fa2_fixed_interpreter_peer_changed",
        guard: G::LocalIndependence,
        expected: C::LocalValidityUnchanged,
        requires_paired_positive: true,
    },
    Control {
        id: "fa2_fixed_interpreter_peer_removed",
        guard: G::LocalIndependence,
        expected: C::LocalValidityUnchanged,
        requires_paired_positive: true,
    },
    Control {
        id: "fa2_fixed_interpreter_peer_substituted",
        guard: G::LocalIndependence,
        expected: C::LocalValidityUnchanged,
        requires_paired_positive: true,
    },
    // FA3 relationship controls. These names describe the required matrix;
    // the driver must actually apply each mutation to its retained evidence
    // and reach the named local guard. Inventory is not execution evidence.
    Control {
        id: "fa3_short_left_wrong_parent",
        guard: G::LocalReplay,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "fa3_short_left_wrong_ordinal",
        guard: G::LocalReplay,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "fa3_short_left_reached_arity_not_parent",
        guard: G::LocalReplay,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "fa3_short_left_wrong_continuation",
        guard: G::LocalReplay,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "fa3_short_left_wrong_producer",
        guard: G::LocalReplay,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "fa3_reached_swapped_packing",
        guard: G::LocalReplay,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "fa3_root_sentinel_mismatch",
        guard: G::LocalReplay,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "fa3_nonoperand_ordinal_or_arity",
        guard: G::LocalReplay,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "fa3_control_producer_as_parent",
        guard: G::LocalReplay,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "fa3_suspend_sentinel_or_reused_child",
        guard: G::LocalReplay,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "fa3_suspend_reached_child_mismatch",
        guard: G::LocalReplay,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "fa3_completion_unpaired_sentinels",
        guard: G::LocalReplay,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "fa3_completion_parent_resume_mismatch",
        guard: G::LocalReplay,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "fa3_completion_fresh_successor_mismatch",
        guard: G::LocalReplay,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "fa3_missing_fresh_successor_reached",
        guard: G::LocalReplay,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "fa3_queue_persistence_mismatch",
        guard: G::LocalReplay,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "fa3_selected_edge_mismatch",
        guard: G::LocalReplay,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "fa3_short_skipped_rhs_fabricated",
        guard: G::ShortCircuit,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "fa3_short_nested_zero_attached_to_and",
        guard: G::ShortCircuit,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "fa3_missing_reached_before_failed_cut",
        guard: G::LocalReplay,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "remove_charge_cut",
        guard: G::LocalSequence,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "move_charge_cut",
        guard: G::LocalSequence,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "duplicate_charge_cut_once",
        guard: G::LocalSequence,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "plan_charge_cut_changed",
        guard: G::PlanValidation,
        expected: C::RejectBeforeEmission,
        requires_paired_positive: true,
    },
    Control {
        id: "short_rhs_executed",
        guard: G::ShortCircuit,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "seed_fields_reordered_mask_1_then_3",
        guard: G::ChildOrderMask,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "invalid_mask",
        guard: G::LocalReplay,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "premature_delivery",
        guard: G::LocalReplay,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "bad_work_edge",
        guard: G::LocalReplay,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "bad_operand_edge",
        guard: G::LocalReplay,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "bad_continuation_edge",
        guard: G::LocalReplay,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "reused_activation",
        guard: G::LocalReplay,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "reused_generation",
        guard: G::LocalReplay,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "slot_event_disagreement",
        guard: G::LocalReplay,
        expected: C::MalformedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "malformed_evidence",
        guard: G::Evidence,
        expected: C::Inconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "truncated_evidence",
        guard: G::Evidence,
        expected: C::Inconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "unsealed_evidence",
        guard: G::Evidence,
        expected: C::Inconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "exhausted_evidence",
        guard: G::Evidence,
        expected: C::ExhaustedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "wrong_root",
        guard: G::Association,
        expected: C::RejectBeforeEntry,
        requires_paired_positive: true,
    },
    Control {
        id: "wrong_closure",
        guard: G::Association,
        expected: C::RejectBeforeEntry,
        requires_paired_positive: true,
    },
    Control {
        id: "wrong_approval",
        guard: G::Association,
        expected: C::RejectBeforeEntry,
        requires_paired_positive: true,
    },
    Control {
        id: "wrong_plan",
        guard: G::Association,
        expected: C::RejectBeforeEntry,
        requires_paired_positive: true,
    },
    Control {
        id: "wrong_product",
        guard: G::Association,
        expected: C::RejectBeforeEntry,
        requires_paired_positive: true,
    },
    Control {
        id: "wrong_fixture",
        guard: G::Association,
        expected: C::RejectBeforeEntry,
        requires_paired_positive: true,
    },
    Control {
        id: "wrong_schedule",
        guard: G::Association,
        expected: C::RejectBeforeEntry,
        requires_paired_positive: true,
    },
    Control {
        id: "zero_call_depth",
        guard: G::CoordinatorLimit,
        expected: C::InvalidLimit,
        requires_paired_positive: true,
    },
    Control {
        id: "zero_fuel",
        guard: G::CoordinatorLimit,
        expected: C::InvalidLimit,
        requires_paired_positive: true,
    },
    Control {
        id: "zero_expression_depth",
        guard: G::CoordinatorLimit,
        expected: C::InvalidLimit,
        requires_paired_positive: true,
    },
    Control {
        id: "zero_storage",
        guard: G::CoordinatorLimit,
        expected: C::InvalidLimit,
        requires_paired_positive: true,
    },
    Control {
        id: "zero_input_nonce",
        guard: G::GeneratedAdmission,
        expected: C::GeneratedNoWorkHeader,
        requires_paired_positive: true,
    },
    Control {
        id: "issuer_reuse",
        guard: G::NonceIssuer,
        expected: C::RejectBeforeEntry,
        requires_paired_positive: true,
    },
    Control {
        id: "issuer_exhaustion",
        guard: G::NonceIssuer,
        expected: C::RejectBeforeEntry,
        requires_paired_positive: true,
    },
    Control {
        id: "nonce_mismatch",
        guard: G::Association,
        expected: C::AssociationRejectedUnchanged,
        requires_paired_positive: true,
    },
    Control {
        id: "carrier_substitution",
        guard: G::Association,
        expected: C::AssociationRejectedUnchanged,
        requires_paired_positive: true,
    },
    Control {
        id: "capture_substitution",
        guard: G::Association,
        expected: C::AssociationRejectedUnchanged,
        requires_paired_positive: true,
    },
    Control {
        id: "crossed_valid_invocations",
        guard: G::Association,
        expected: C::AssociationRejectedUnchanged,
        requires_paired_positive: true,
    },
    Control {
        id: "slot_budget_not_16",
        guard: G::CoordinatorBudget,
        expected: C::InvalidBudget,
        requires_paired_positive: true,
    },
    Control {
        id: "small_event_capacity",
        guard: G::Evidence,
        expected: C::ExhaustedInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "plan_removed_operation",
        guard: G::PlanValidation,
        expected: C::RejectBeforeEmission,
        requires_paired_positive: true,
    },
    Control {
        id: "plan_duplicated_operation",
        guard: G::PlanValidation,
        expected: C::RejectBeforeEmission,
        requires_paired_positive: true,
    },
    Control {
        id: "plan_reordered_operation",
        guard: G::PlanValidation,
        expected: C::RejectBeforeEmission,
        requires_paired_positive: true,
    },
    Control {
        id: "plan_reidentified_operation",
        guard: G::PlanValidation,
        expected: C::RejectBeforeEmission,
        requires_paired_positive: true,
    },
    Control {
        id: "plan_redirected_operation",
        guard: G::PlanValidation,
        expected: C::RejectBeforeEmission,
        requires_paired_positive: true,
    },
    Control {
        id: "plan_unsupported_operation",
        guard: G::PlanValidation,
        expected: C::RejectBeforeEmission,
        requires_paired_positive: true,
    },
    Control {
        id: "dispatcher",
        guard: G::Responsibility,
        expected: C::ResponsibilityFailure,
        requires_paired_positive: true,
    },
    Control {
        id: "unexpected_helper",
        guard: G::Responsibility,
        expected: C::ResponsibilityFailure,
        requires_paired_positive: true,
    },
    Control {
        id: "unexpected_import",
        guard: G::Responsibility,
        expected: C::ResponsibilityFailure,
        requires_paired_positive: true,
    },
    Control {
        id: "unexpected_indirect_call",
        guard: G::Responsibility,
        expected: C::ResponsibilityFailure,
        requires_paired_positive: true,
    },
    Control {
        id: "interpreter_call",
        guard: G::Responsibility,
        expected: C::ResponsibilityFailure,
        requires_paired_positive: true,
    },
    Control {
        id: "plan_cursor",
        guard: G::Responsibility,
        expected: C::ResponsibilityFailure,
        requires_paired_positive: true,
    },
    Control {
        id: "c_narrow_arithmetic",
        guard: G::TrapOrLocal,
        expected: C::TrapOrInconclusive,
        requires_paired_positive: true,
    },
    Control {
        id: "llvm_narrow_arithmetic",
        guard: G::TrapOrLocal,
        expected: C::TrapOrInconclusive,
        requires_paired_positive: true,
    },
];
