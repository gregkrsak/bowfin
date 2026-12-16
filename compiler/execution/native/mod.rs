//! Private BED-038 Stage N1 construction lifecycle.
//!
//! The ordinary library compiles the retained fixture and its accounting owner.
//! Structural admission, partial plan construction and replay remain test-only.
#![cfg_attr(
    test,
    allow(
        dead_code,
        clippy::borrow_deref_ref,
        clippy::collapsible_if,
        clippy::comparison_chain,
        clippy::const_is_empty,
        clippy::drop_non_drop,
        clippy::field_reassign_with_default,
        clippy::format_collect,
        clippy::get_first,
        clippy::if_same_then_else,
        clippy::int_plus_one,
        clippy::large_enum_variant,
        clippy::manual_range_patterns,
        clippy::match_like_matches_macro,
        clippy::needless_borrows_for_generic_args,
        clippy::needless_lifetimes,
        clippy::needless_option_as_deref,
        clippy::needless_range_loop,
        clippy::needless_return,
        clippy::redundant_closure,
        clippy::too_many_arguments,
        clippy::type_complexity,
        clippy::unnecessary_filter_map,
        clippy::unused_unit,
    )
)]
mod fixture;
mod sha256;

#[cfg(test)]
mod accounted_census;
#[cfg(test)]
mod accounted_compute_cut_ledger;
#[cfg(test)]
mod accounted_compute_cut_oracle;
#[cfg(test)]
mod accounted_core_check;
#[cfg(test)]
mod accounted_facts;
#[cfg(test)]
mod accounted_fault_view;
#[cfg(test)]
mod accounted_first_scalar_commit;
#[cfg(test)]
mod accounted_machine_callee;
#[cfg(test)]
mod accounted_machine_callee_check;
#[cfg(test)]
mod accounted_machine_callee_cuts;
#[cfg(test)]
mod accounted_machine_commit;
#[cfg(test)]
mod accounted_machine_commit_check;
#[cfg(test)]
mod accounted_machine_cuts;
#[cfg(test)]
mod accounted_machine_cuts_check;
#[cfg(test)]
mod accounted_machine_first_backedge;
#[cfg(test)]
mod accounted_machine_first_backedge_check;
#[cfg(test)]
mod accounted_machine_first_next;
#[cfg(test)]
mod accounted_machine_follow;
#[cfg(test)]
mod accounted_machine_follow_check;
#[cfg(test)]
mod accounted_machine_follow_cuts;
#[cfg(test)]
mod accounted_machine_follow_cuts_check;
#[cfg(test)]
mod accounted_machine_loop_entry;
#[cfg(test)]
mod accounted_machine_next;
#[cfg(test)]
mod accounted_machine_next_check;
#[cfg(test)]
mod accounted_machine_next_cuts;
#[cfg(test)]
mod accounted_machine_next_cuts_check;
#[cfg(test)]
mod accounted_machine_post_commit_cuts;
#[cfg(test)]
mod accounted_machine_prefix;
#[cfg(test)]
mod accounted_machine_prefix_check;
#[cfg(test)]
mod accounted_machine_reuse_cuts;
#[cfg(test)]
mod accounted_machine_reused_next;
#[cfg(test)]
mod accounted_machine_scalar_commit;
#[cfg(test)]
mod accounted_machine_step_body;
#[cfg(test)]
mod accounted_machine_step_body_check;
#[cfg(test)]
mod accounted_machine_step_entry;
#[cfg(test)]
mod accounted_machine_step_entry_check;
#[cfg(test)]
mod accounted_machine_step_entry_cuts;
#[cfg(test)]
mod accounted_machine_trap;
#[cfg(test)]
mod accounted_machine_trap_check;
#[cfg(test)]
mod accounted_occurrences;
#[cfg(test)]
mod accounted_relations;
#[cfg(test)]
mod accounted_short_cut_ledger;
#[cfg(test)]
mod accounted_step_return_suffix;
#[cfg(test)]
mod accounted_trap_cut_ledger;
#[cfg(test)]
mod accounted_trap_live_cuts;
#[cfg(test)]
mod accounted_wide_cut_ledger;
#[cfg(test)]
mod admit;
#[cfg(test)]
use fixture::run_accounted_slice;
#[cfg(test)]
pub(in crate::execution) use fixture::{Attempt, CleanupScope};
#[cfg(test)]
mod admission;
#[cfg(test)]
mod c;
#[cfg(test)]
mod canonical;
#[cfg(test)]
pub(super) mod carrier;
#[cfg(test)]
mod compute_candidate_binding;
#[cfg(test)]
mod compute_event_fit;
#[cfg(test)]
mod compute_inventory;
#[cfg(test)]
mod compute_join_budget;
#[cfg(test)]
mod compute_join_stops;
#[cfg(test)]
mod compute_join_transcript;
#[cfg(test)]
mod compute_joined_evidence;
#[cfg(test)]
mod compute_limit_frontier;
#[cfg(test)]
mod compute_loop_colors;
#[cfg(test)]
mod compute_loop_geometry_evidence;
#[cfg(test)]
mod compute_plan;
#[cfg(test)]
mod compute_return_evidence;
#[cfg(test)]
mod compute_slot_payloads;
#[cfg(test)]
mod compute_slot_replay;
#[cfg(test)]
mod compute_state_lifetime;
#[cfg(test)]
mod compute_storage_frontiers;
#[cfg(test)]
mod compute_work_evidence;
#[cfg(test)]
mod dictionary_plan_compare;
#[cfg(test)]
mod dictionary_plan_controls;
#[cfg(test)]
mod dictionary_plan_decode;
#[cfg(test)]
mod dictionary_plan_encode;
#[cfg(test)]
mod dictionary_plan_maxima;
#[cfg(test)]
mod dictionary_plan_validate;
#[cfg(test)]
mod dictionary_plan_validation_controls;
#[cfg(test)]
pub(super) mod events;
#[cfg(test)]
mod fixture_test;
#[cfg(test)]
mod geometry;
#[cfg(test)]
mod interpreter_capture_fit;
#[cfg(test)]
mod interpreter_next_custody;
#[cfg(test)]
mod interpreter_ordered_cuts;
#[cfg(test)]
mod interpreter_short_cuts;
#[cfg(test)]
mod joined_characterization;
#[cfg(test)]
mod liveness;
#[cfg(test)]
mod llvm;
#[cfg(test)]
mod plan;
#[cfg(test)]
mod product;
#[cfg(test)]
mod short;
#[cfg(test)]
pub(crate) mod test_gate;
#[cfg(test)]
mod trap_plan;
#[cfg(test)]
mod trap_plan_codec;
#[cfg(test)]
mod trap_plan_compare;
#[cfg(test)]
mod trap_plan_lifecycle;
#[cfg(test)]
mod trap_plan_paths;
#[cfg(test)]
mod trap_plan_static;
#[cfg(test)]
mod validate;
#[cfg(test)]
pub(super) mod view;
#[cfg(test)]
mod wide;
