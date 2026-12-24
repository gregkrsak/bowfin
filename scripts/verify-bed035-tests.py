#!/usr/bin/env python3
"""Reconcile complete BED-037 profiles and their exact retained predecessor subset.

Historical manifests remain unchanged. Only the named crate doctest identity is
mapped; target inventory also accounts for both zero-test command binaries.
"""
import hashlib
import json
from pathlib import Path
import re
import sys

root = Path(__file__).resolve().parents[1]
baseline = json.loads((root / "docs/engineering/bed-034-predecessors.json").read_text())
def inventory_digest(identities):
    return hashlib.sha256(("\n".join(sorted(identities)) + "\n").encode("utf-8")).hexdigest()


STAGE_N1_ADDITIONS_COUNT = 554
STAGE_N1_ADDITIONS_SHA256 = "97ce4c5b65bb3d202440fe6f277d524cd209551b3bf961f7291821ff47f22cf4"
STAGE_N1_IGNORED_COUNT = 55
STAGE_N1_IGNORED_SHA256 = "18446a714d14fe0dbb02bc612f164c391e1a5c29291d7d90ff0d5ac032add11e"
STAGE_N1_COMPLETE_COUNT = 2816
STAGE_N1_COMPLETE_SHA256 = "4b68b09be80278d9d1773d8274560861146a7af733d701c923b565ea7961c5eb"
STAGE_N2A_ADDITIONS_COUNT = 29
STAGE_N2A_ADDITIONS_SHA256 = "b1f8283f22022803b9c1e289153d7617795cee9eef50f42f47ca887c35d39d6f"
STAGE_N2A_IGNORED_COUNT = 7
STAGE_N2A_IGNORED_SHA256 = "9990b0f31af11e281daa3849c8c845dd11df9a3d26a7980737e8612e74bd10a4"
STAGE_N2A_COMPLETE_COUNT = 2845
STAGE_N2A_COMPLETE_SHA256 = "bfaf4e2b8d972992c3966a5a052da7a9e83ea589565f86ae532d19058a001e75"

# Classified post-Stage-N2A regression controls for Issues #175 and #176.
# Each identity is peeled prior to Stage N2A projection so all predecessor
# manifests and Stage N1/N2A digests remain byte-identical while the complete
# workspace profile is strictly hash-pinned.
ISSUE_175_176_ADDITIONS = {
    "lib.rs::lexer::tests::lexes_unsupported_operator_tokens_with_exact_spans_and_preserves_nested_angle_brackets": "unsupported_operator_lexer_spans",
    "tests/cli.rs::cli_renders_clear_unsupported_operator_diagnostics_in_contracts": "unsupported_operator_cli_diagnostics",
    "tests/cli.rs::strict_require_proof_mode_enforces_at_least_one_proven_body_and_validates_flags": "strict_verify_require_proof_cli",
    "tests/expressions.rs::unsupported_operators_emit_explicit_not_yet_supported_diagnostics_with_exact_spans": "unsupported_operator_parser_diagnostics",
    "tests/expressions.rs::valid_angle_brackets_dereference_negation_and_subtraction_remain_intact": "supported_operator_and_angle_bracket_controls",
}
ISSUE_175_176_ADDITIONS_COUNT = 5
ISSUE_175_176_ADDITIONS_SHA256 = "3fb2a8430140f8245fcd16cde82394927c3b04f61e3bc5abc579f40c8dc75fb8"
ISSUE_175_176_COMPLETE_COUNT = 2850
ISSUE_175_176_COMPLETE_SHA256 = "c6a92b035be73b6e3d8d6f41a4deabac58c09b299db1bdf1a9057abc14b66029"

# Classified post-Stage-N2A regression controls for Issue #178 (+ and += across
# ordinary expressions, ordinary statements, verified contracts, interpreter,
# and Stage N2A native backends). Peeled prior to Issue #175/#176 and Stage N2A
# projection so all historical manifests and predecessor SHA-256 digests stay
# byte-identical while hash-pinning the complete workspace profile.
ISSUE_178_ADDITIONS = {
    "lib.rs::execution::native_v2::differential_tests::addition_and_compound_assign_emit_valid_deterministic_llvm_ir_and_c17_and_reject_forged_plans": "stage_n2a_addition_emission_and_plan_validation",
    "lib.rs::verify::tests::replenishment_proofs_match_exhaustive_execution_on_small_domains": "replenishment_affine_vertex_exhaustive_crosscheck",
    "tests/cli.rs::cli_verifies_replenishment_contracts_and_runs_ordinary_addition_with_range_traps": "addition_and_replenishment_cli",
    "tests/expressions.rs::addition_and_compound_addition_type_ownership_and_precedence_rules": "addition_and_compound_assign_frontend_typing",
    "tests/expressions.rs::verified_replenishment_proves_sound_contracts_and_rejects_counterexamples": "verified_replenishment_proofs_and_counterexamples",
}
ISSUE_178_ADDITIONS_COUNT = 5
ISSUE_178_ADDITIONS_SHA256 = "cf13bdf8bb19c53786bd5a8feb2ba199e762fcb557368df2a975d59525511211"
ISSUE_178_COMPLETE_COUNT = 2855
ISSUE_178_COMPLETE_SHA256 = "953419d54b394ac7d35172bf0c5edb87e355b9df8dfcea5b798ee7aba849c1d4"

# Classified post-Stage-N2A regression controls for Issue #177 (non-zero floor
# preconditions in requires and nominal subrange declarations with domain-family
# operator typing across frontend, verifier, interpreter, and Stage N2A).
# Peeled prior to Issue #178, Issues #175/#176, and Stage N2A projection so all
# historical manifests and predecessor SHA-256 digests stay byte-identical while
# hash-pinning the complete workspace test inventory.
ISSUE_177_ADDITIONS = {
    "lib.rs::execution::native_v2::differential_tests::nominal_subranges_emit_valid_deterministic_llvm_ir_and_c17_and_match_three_way_execution": "stage_n2a_nominal_subrange_emission_and_three_way_parity",
    "lib.rs::verify::tests::floor_depletion_proofs_match_exhaustive_execution_on_small_domains": "floor_depletion_affine_vertex_exhaustive_crosscheck",
    "tests/cli.rs::cli_verifies_nonzero_floors_and_nominal_subranges_and_runs_ordinary_subrange_arithmetic": "nonzero_floors_and_nominal_subranges_cli",
    "tests/expressions.rs::nominal_subrange_declarations_domain_typing_and_fail_closed_boundaries": "nominal_subrange_frontend_declarations_and_typing",
    "tests/expressions.rs::verified_nonzero_floors_and_subrange_amounts_prove_sound_contracts_and_report_counterexamples": "verified_nonzero_floors_and_subrange_amounts",
}
ISSUE_177_ADDITIONS_COUNT = 5
ISSUE_177_ADDITIONS_SHA256 = "c8f6437944ee441cd6d465cf23deca96185056fc516773adb7b66ad9d25ec32d"
ISSUE_177_COMPLETE_COUNT = 2860
ISSUE_177_COMPLETE_SHA256 = "e9d55d1d1736b821c49586cd07c37518ed3cac4e71328236d3a78764c59eb2cd"

# Classified post-Stage-N2A regression controls for Issue #179 (multi-field
# records in verified state, top-level && contract conjunctions, automatic frame
# preservation, coupled multi-field sum invariants, and multi-field verification
# harness bindings). Peeled prior to Issue #177, Issue #178, Issues #175/#176,
# and Stage N2A projection so all historical manifests and predecessor SHA-256
# digests stay byte-identical while hash-pinning the complete workspace inventory.
ISSUE_179_ADDITIONS = {
    "lib.rs::verify::tests::multifield_coupled_proofs_match_exhaustive_execution_on_small_domains": "multifield_coupled_exact_integer_exhaustive_crosscheck",
    "tests/cli.rs::cli_verifies_multifield_raid10_contracts_and_reports_field_qualified_counterexamples": "multifield_raid10_verified_cli",
    "tests/expressions.rs::verified_multifield_counterexamples_and_fail_closed_boundaries": "verified_multifield_counterexamples_and_boundaries",
    "tests/expressions.rs::verified_multifield_raid10_coupled_invariants_and_frame_preservation": "verified_multifield_raid10_coupled_invariants",
}
ISSUE_179_ADDITIONS_COUNT = 4
ISSUE_179_ADDITIONS_SHA256 = "2fad6759d026d74fc743c45eebd4a0541b9a61a1e3cde9c9123b92aa06334c35"
ISSUE_179_COMPLETE_COUNT = 2864
ISSUE_179_COMPLETE_SHA256 = "45caf29a59a62d3a80d48187d056f7956cc135ea9c9ec0e87eeae1a6f373d13b"

# Classified post-Stage-N2A regression control for Issue #193 (removal of raw
# Markdown backticks from all emitted C17 comment sites and plain-English C17
# comment emission across Stage N2A). Peeled prior to Issue #179, Issue #177,
# Issue #178, Issues #175/#176, and Stage N2A projection so all historical
# manifests and predecessor SHA-256 digests stay byte-identical while
# hash-pinning the complete workspace test inventory.
ISSUE_193_ADDITIONS = {
    "lib.rs::execution::native_v2::differential_tests::emitted_c17_comments_are_plain_english_and_contain_zero_backticks": "c17_comment_plain_english_and_zero_backtick_emission",
}
ISSUE_193_ADDITIONS_COUNT = 1
ISSUE_193_ADDITIONS_SHA256 = "11f89f19f451d61970720ecca2db2bbd15880390ca309b907296cca987c59786"
ISSUE_193_COMPLETE_COUNT = 2865
ISSUE_193_COMPLETE_SHA256 = "3e9a7eedba33cd7dcc609501cb6eecca657b752a2004679ccedffee5c29bf2fa"

# Classified post-Issue-#193 test inventory reconciliation for Issue #198
# (retirement of the legacy klyxr compatibility binary target and compiler
# compat_main.rs entrypoint, making bowfin the sole shipped CLI executable).
# Retiring compat_main.rs removes only the 25 target-duplicated instances of
# lint_reporting::tests::* previously compiled a third time into compat_main.rs
# via include!("main.rs") (all 25 unit tests remain active in both lib.rs and
# main.rs), reduces the Cargo target count from 40 to 39, and renames 8 CLI
# integration tests one-to-one so no active test name falsely claims a second
# executable or retained compatibility alias. The live 39-target profile is
# strictly hash-pinned before reconstructing the exact historical projection so
# every predecessor SHA-256 digest and immutable historical manifest stays
# byte-identical.
ISSUE_198_RETIRED_TARGET = "compat_main.rs"
ISSUE_198_RETIRED_COMPAT_IDENTITIES = frozenset({
    "compat_main.rs::lint_reporting::tests::allocator_accepting_only_exact_demand_succeeds_under_large_ceiling",
    "compat_main.rs::lint_reporting::tests::allow_leaves_every_reporter_fault_and_writer_unused",
    "compat_main.rs::lint_reporting::tests::decimal_expansion_handles_usize_boundary_without_format_allocation",
    "compat_main.rs::lint_reporting::tests::denial_is_policy_error_and_never_a_verification_diagnostic",
    "compat_main.rs::lint_reporting::tests::denial_of_commented_source_has_no_finding",
    "compat_main.rs::lint_reporting::tests::emergency_success_cannot_turn_limit_failure_into_warning",
    "compat_main.rs::lint_reporting::tests::emergency_writer_failure_is_a_distinct_host_reporting_failure",
    "compat_main.rs::lint_reporting::tests::empty_and_commented_units_leave_reporter_and_writer_unused",
    "compat_main.rs::lint_reporting::tests::error_after_partial_prefix_never_completes_a_warning",
    "compat_main.rs::lint_reporting::tests::exact_sufficient_record_ceiling_succeeds",
    "compat_main.rs::lint_reporting::tests::failure_at_final_lf_is_not_complete_delivery",
    "compat_main.rs::lint_reporting::tests::fixed_layout_and_emergency_reserves_are_explicit",
    "compat_main.rs::lint_reporting::tests::flush_failure_after_full_record_still_blocks_continuation",
    "compat_main.rs::lint_reporting::tests::increasing_ceiling_never_increases_the_requested_payload",
    "compat_main.rs::lint_reporting::tests::interrupted_error_is_not_retried_indefinitely",
    "compat_main.rs::lint_reporting::tests::one_byte_insufficient_ceiling_fails_before_allocation",
    "compat_main.rs::lint_reporting::tests::overlong_path_sizing_stops_before_remaining_path_and_allocation",
    "compat_main.rs::lint_reporting::tests::path_escaping_and_utf8_are_exact_and_accounted",
    "compat_main.rs::lint_reporting::tests::positive_short_writes_complete_all_bytes_and_one_flush",
    "compat_main.rs::lint_reporting::tests::real_record_allocation_failure_is_host_reporting_failure",
    "compat_main.rs::lint_reporting::tests::rendering_failure_is_not_successful_warning_delivery",
    "compat_main.rs::lint_reporting::tests::sizing_rendering_mismatch_is_rejected_before_normal_output",
    "compat_main.rs::lint_reporting::tests::structured_exit_statuses_retain_host_and_limit_distinction",
    "compat_main.rs::lint_reporting::tests::warning_record_matches_independent_bytes_and_location",
    "compat_main.rs::lint_reporting::tests::zero_write_fails_normal_and_single_emergency_without_retry",
})
ISSUE_198_RETIRED_COUNT = 25
ISSUE_198_RETIRED_SHA256 = "3c79beac7a1f23cc10ece8f92fbf17671bf43a0c45fd6daa5640d86a2f5ac0a5"
ISSUE_198_IDENTITY_MIGRATIONS = {
    "tests/commentless_source.rs::default_and_explicit_levels_cover_both_executables_and_static_ordinary_commands":
    "tests/commentless_source.rs::default_and_explicit_levels_cover_static_and_ordinary_commands",
    "tests/commentless_source.rs::selected_run_and_audit_enforce_levels_on_both_executables":
    "tests/commentless_source.rs::selected_run_and_audit_enforce_levels_on_canonical_executable",
    "tests/execution_cli.rs::stage_n2a_cli_build_emit_llvm_and_emit_c_offline_and_klyxr_parity":
    "tests/execution_cli.rs::stage_n2a_cli_build_emit_llvm_and_emit_c_offline",
    "tests/source_extension.rs::m3_legacy_and_canonical_paths_preserve_both_commands":
    "tests/source_extension.rs::m3_legacy_and_canonical_paths_preserve_command_outcomes",
    "tests/toolchain_identity.rs::m2_actual_output_byte_neighbors_are_command_independent":
    "tests/toolchain_identity.rs::m2_actual_output_byte_neighbors_are_exact",
    "tests/toolchain_identity.rs::m2_cargo_metadata_selects_canonical_and_retains_alias":
    "tests/toolchain_identity.rs::m2_cargo_metadata_selects_sole_canonical_bowfin_binary",
    "tests/toolchain_identity.rs::m2_normal_check_verify_and_run_streams_are_identical":
    "tests/toolchain_identity.rs::m2_normal_check_verify_and_run_streams_are_exact",
    "tests/toolchain_identity.rs::m2_version_and_usage_identify_canonical_and_compatibility_commands":
    "tests/toolchain_identity.rs::m2_version_and_usage_identify_canonical_bowfin_command",
}
ISSUE_198_MIGRATIONS_COUNT = 8
ISSUE_198_MIGRATIONS_SHA256 = "bd3642ed9873cea956bde885f7f5914ef952a02badd6bfd7dd1b00f37b0326e3"
ISSUE_198_EXPECTED_TARGETS = 39
ISSUE_198_COMPLETE_COUNT = 2840
ISSUE_198_COMPLETE_SHA256 = "f4d16e319ea74ec20cc24ec00dce337fd06806598df25951add51a3acd9077e0"

# Classified post-Issue-#198 test inventory reconciliation for BED-038 Stage
# N2B-1 (resource-free Result, match, BindResult, or-return propagation, and
# ReplaceOwned across BowfinAbiV2 v3, Restricted C17, and Direct LLVM IR).
# Stage N2B-1 promotes three repository examples into the positive native
# corpus (31 -> 34 eligible examples), renames four active corpus/admission
# controls and one toolchain-backed ignored corpus control one-to-one so every
# test identifier reflects its live 34-example and positive N2B-1 semantics,
# and adds five classified active controls plus one toolchain-backed ignored
# step-by-step fuel-sweep control. The live 39-target Stage N2B-1 inventory is
# verified and hash-pinned before projecting back to the exact Issue #198
# baseline so every predecessor SHA-256 digest remains byte-identical.
STAGE_N2B1_ADDITIONS = {
    "lib.rs::execution::native_v2::abi::tests::result_abi_layout_matches_sysv_amd64_alignment_and_enforces_4096_byte_ceiling": "stage_n2b1_abi_v3_result_layout_and_4096_byte_ceiling",
    "lib.rs::execution::native_v2::differential_tests::stage_n2b1_results_propagation_and_replace_owned_emit_valid_ir_and_c17_and_match_three_way": "stage_n2b1_emission_canonical_render_and_three_way_parity",
    "lib.rs::execution::native_v2::tests::stage_n2b1_admission_enforces_result_depth_and_4096_byte_abi_layout_ceilings": "stage_n2b1_admission_result_depth_and_layout_ceilings",
    "lib.rs::execution::native_v2::tests::stage_n2b1_validator_rejects_adversarial_result_cleanup_temp_region_and_replace_owned_mutations": "stage_n2b1_two_pass_validator_adversarial_mutations",
    "tests/execution_cli.rs::stage_n2b1_cli_build_emit_llvm_and_emit_c_for_results_and_owned_replacement": "stage_n2b1_cli_offline_llvm_and_c17_emission",
}
STAGE_N2B1_ADDITIONS_COUNT = 5
STAGE_N2B1_ADDITIONS_SHA256 = "af40310d1a4086861e6ff51518a12b6b21b7bcc282a30c2eab898024e3d762ea"
STAGE_N2B1_IGNORED_ADDITIONS = {
    "lib.rs::execution::native_v2::differential_tests::three_way_stage_n2b1_nested_results_propagation_replace_owned_and_fuel_cut_matrix": "stage_n2b1_three_way_step_by_step_fuel_cut_matrix",
}
STAGE_N2B1_IGNORED_ADDITIONS_COUNT = 1
STAGE_N2B1_IGNORED_ADDITIONS_SHA256 = "056072e82294b802801c65b1d085378909654ab99a28ce071493a41466bbf805"
STAGE_N2B1_IDENTITY_MIGRATIONS = {
    "lib.rs::execution::native_v2::differential_tests::emitters_consume_validated_plan_and_are_deterministic_across_all_4_n1_roots_and_31_examples":
    "lib.rs::execution::native_v2::differential_tests::emitters_consume_validated_plan_and_are_deterministic_across_all_4_n1_roots_and_34_examples",
    "lib.rs::execution::native_v2::tests::all_31_eligible_examples_admit_lower_and_validate_with_complete_filesystem_census":
    "lib.rs::execution::native_v2::tests::all_34_eligible_examples_admit_lower_and_validate_with_complete_filesystem_census",
    "lib.rs::execution::native_v2::tests::negative_owned_replacement_example_fails_closed_with_replace_owned":
    "lib.rs::execution::native_v2::tests::positive_owned_replacement_example_admits_lowers_and_validates_while_resource_replacement_fails_closed",
    "lib.rs::execution::native_v2::tests::negative_result_examples_fail_closed_with_result_reasons":
    "lib.rs::execution::native_v2::tests::positive_result_examples_admit_lower_and_validate_while_resource_results_fail_closed",
}
STAGE_N2B1_MIGRATIONS_COUNT = 4
STAGE_N2B1_MIGRATIONS_SHA256 = "6e489451037995dabd05052efd2e52493e5ebf1e0fc2976334b166f09198b72d"
STAGE_N2B1_IGNORED_MIGRATIONS = {
    "lib.rs::execution::native_v2::differential_tests::three_way_all_31_eligible_examples_default_exact_and_n_minus_1_fuel":
    "lib.rs::execution::native_v2::differential_tests::three_way_all_34_eligible_examples_default_exact_and_n_minus_1_fuel",
}
STAGE_N2B1_IGNORED_MIGRATIONS_COUNT = 1
STAGE_N2B1_IGNORED_MIGRATIONS_SHA256 = "9aeb4bd6427ae3447ceaf96751fb1908059bc9478bbbc25229a99084e1f8f88e"
STAGE_N2B1_LIVE_IGNORED_COUNT = 8
STAGE_N2B1_LIVE_IGNORED_SHA256 = "b3db78cb5c88b1363a117b46ae7a1b61810b2a9abae19681a581e8740ed9bf32"
STAGE_N2B1_COMPLETE_COUNT = 2845
STAGE_N2B1_COMPLETE_SHA256 = "1b06dd303939fea763e5a0a0e2fa4e2e960fd62e044c98478cb676368830ef3f"

# Classified post-Stage-N2B-1 test inventory reconciliation for BED-038 Stage
# N2B-2a (BowfinAbiV2 v4, fixed-capacity retained native Sensor custody,
# sensor-demo host bindings, explicit effects, TrustedCall, and 34 -> 38
# positive repository example promotion across Restricted C17 and Direct LLVM IR).
# Stage N2B-2a promotes explicit_effects.bow, trusted_sensor.bow,
# sensor_finish.bow, and sentinel.bow into the positive native corpus (34 -> 38
# eligible examples), renames four active corpus/admission controls and one
# toolchain-backed ignored corpus control one-to-one so every test identifier
# reflects its live 38-example and positive N2B-2a semantics, and adds five
# classified active controls plus one toolchain-backed ignored Sentinel/custody
# step-by-step fuel-sweep control. The live 39-target Stage N2B-2a inventory is
# verified and hash-pinned before projecting back to the exact Stage N2B-1
# baseline so every predecessor SHA-256 digest remains byte-identical.
STAGE_N2B2A_ADDITIONS = {
    "lib.rs::execution::native_v2::abi::tests::abi_v4_handle_grants_scenario_and_binding_encodings_round_trip": "stage_n2b2a_abi_v4_handle_grants_scenario_and_binding_encodings",
    "lib.rs::execution::native_v2::admit::tests::stage_n2b2a_admits_sensor_demo_and_rejects_forged_release_mut_ref_and_deref": "stage_n2b2a_admission_sensor_demo_and_fail_closed_boundaries",
    "lib.rs::execution::native_v2::differential_tests::stage_n2b2a_custody_sensor_demo_and_sentinel_emit_valid_ir_and_c17_and_match_three_way": "stage_n2b2a_emission_custody_and_three_way_parity",
    "lib.rs::execution::native_v2::tests::stage_n2b2a_validator_rejects_adversarial_custody_trusted_call_and_cleanup_mutations": "stage_n2b2a_two_pass_validator_adversarial_custody_mutations",
    "tests/execution_cli.rs::stage_n2b2a_cli_build_emit_llvm_and_emit_c_for_effects_sensor_demo_and_sentinel": "stage_n2b2a_cli_offline_llvm_and_c17_emission",
}
STAGE_N2B2A_ADDITIONS_COUNT = 5
STAGE_N2B2A_ADDITIONS_SHA256 = "f05fa1286c9ecbb79b9f78e1100126bef4a73e7b8d880512f5d965ba9e83aac7"
STAGE_N2B2A_IGNORED_ADDITIONS = {
    "lib.rs::execution::native_v2::differential_tests::three_way_stage_n2b2a_sentinel_scenarios_custody_relay_multi_finish_and_fuel_cut_matrix": "stage_n2b2a_three_way_sentinel_custody_fuel_cut_matrix",
}
STAGE_N2B2A_IGNORED_ADDITIONS_COUNT = 1
STAGE_N2B2A_IGNORED_ADDITIONS_SHA256 = "406921a14c40e318993b8c20a047711446f49cd52dd94741d4cae373b3e6ff6a"
STAGE_N2B2A_IDENTITY_MIGRATIONS = {
    "lib.rs::execution::native_v2::differential_tests::emitters_consume_validated_plan_and_are_deterministic_across_all_4_n1_roots_and_34_examples":
    "lib.rs::execution::native_v2::differential_tests::emitters_consume_validated_plan_and_are_deterministic_across_all_4_n1_roots_and_38_examples",
    "lib.rs::execution::native_v2::tests::all_34_eligible_examples_admit_lower_and_validate_with_complete_filesystem_census":
    "lib.rs::execution::native_v2::tests::all_38_eligible_examples_admit_lower_and_validate_with_complete_filesystem_census",
    "lib.rs::execution::native_v2::tests::negative_effectful_and_resource_sensor_examples_fail_closed":
    "lib.rs::execution::native_v2::tests::positive_effectful_and_sensor_demo_examples_admit_while_unapproved_resources_fail_closed",
    "lib.rs::execution::native_v2::tests::positive_result_examples_admit_lower_and_validate_while_resource_results_fail_closed":
    "lib.rs::execution::native_v2::tests::positive_result_and_resource_result_examples_admit_lower_and_validate_while_root_resource_egress_fails_closed",
}
STAGE_N2B2A_MIGRATIONS_COUNT = 4
STAGE_N2B2A_MIGRATIONS_SHA256 = "9fccd580666892b27a8281155356f09e19883ce3bb02c0a43819c4a9bd6db813"
STAGE_N2B2A_IGNORED_MIGRATIONS = {
    "lib.rs::execution::native_v2::differential_tests::three_way_all_34_eligible_examples_default_exact_and_n_minus_1_fuel":
    "lib.rs::execution::native_v2::differential_tests::three_way_all_38_eligible_examples_default_exact_and_n_minus_1_fuel",
}
STAGE_N2B2A_IGNORED_MIGRATIONS_COUNT = 1
STAGE_N2B2A_IGNORED_MIGRATIONS_SHA256 = "c70a92f3d94df8d0645d8aa14b1fcb2f8f3411b365ecf9271f8341ab5f305dfd"
STAGE_N2B2A_LIVE_IGNORED_COUNT = 9
STAGE_N2B2A_LIVE_IGNORED_SHA256 = "ec2de878094e5a53ac071eca3a6e3ad60f0eb9abcf4a4fc10919e865298cf9e3"
STAGE_N2B2A_COMPLETE_COUNT = 2850
STAGE_N2B2A_COMPLETE_SHA256 = "097570e2e9c88a290c541371c2790d00106cdc78483d6b8a6a97435d1f9022ef"

# Classified post-Stage-N2B-2a regression controls for Issue #207 (friendly
# no-arguments welcome screen, Goldfish --version / -V header, complete
# --help / -h / help and subcommand --help / -h CLI reference synchronized
# against compiler/main.rs flags, and fail-closed trailing-argument and
# unknown-command diagnostics). Peeled prior to Stage N2B-2a projection so all
# predecessor manifests and SHA-256 digests remain byte-identical while
# hash-pinning the complete live workspace test inventory.
ISSUE_207_ADDITIONS = {
    "tests/cli.rs::issue_207_subcommand_help_trailing_arguments_and_unknown_commands_fail_closed": "cli_subcommand_help_and_fail_closed_boundaries",
    "tests/toolchain_identity.rs::issue_207_help_reference_covers_every_main_flag_command_and_exit_code": "cli_full_help_reference_and_flag_sync",
    "tests/toolchain_identity.rs::issue_207_no_args_welcome_banner_and_version_codename_are_exact": "cli_welcome_banner_and_goldfish_version",
}
ISSUE_207_ADDITIONS_COUNT = 3
ISSUE_207_ADDITIONS_SHA256 = "99deee8e69d81a1c4b39c4ad62e4fceaa8d85797272fea74ddf69af7eb352997"
ISSUE_207_COMPLETE_COUNT = 2853
ISSUE_207_COMPLETE_SHA256 = "67fca0c95e3559f7db7cbf4a2be11865a13abe9478b7151e707f09f97caefc4e"

# Classified post-Issue-#207 test inventory reconciliation for BED-038 Stage
# N2B-2b (in-process dlopen shared-object session boundary, fail-closed ABI and
# module association handshake, engine-neutral borrowed ActualCustodyView
# projection, and full Issue #117 Section 5.2 and Section 6 3-way Native
# Sentinel 0 fault and step-by-step fuel-cut conformance matrix). Peeled prior
# to Issue #207 and Stage N2B-2a projection so every predecessor manifest and
# SHA-256 digest remains byte-identical while hash-pinning the complete live
# 39-target active and toolchain-backed ignored workspace profiles.
STAGE_N2B2B_ADDITIONS = {
    "lib.rs::execution::native_v2::session::tests::runtime_handshake_verification_fails_closed_on_abi_or_layout_drift": "stage_n2b2b_runtime_handshake_abi_and_layout_guards",
    "lib.rs::execution::native_v2::session::tests::sha256_digest_matches_standard_fips_180_4_vectors": "stage_n2b2b_fips_180_4_sha256_provenance_vectors",
    "lib.rs::execution::native_v2::stage_n2b2b_tests::actual_custody_view_conservation_rejects_corrupt_slots_holders_and_phases": "stage_n2b2b_actual_custody_view_conservation_invariants",
    "lib.rs::execution::native_v2::stage_n2b2b_tests::interpreter_multi_sensor_slot_reuse_sorts_live_sensors_by_identity": "stage_n2b2b_interpreter_multi_sensor_slot_reuse_identity_order",
    "lib.rs::execution::native_v2::stage_n2b2b_tests::interpreter_session_projects_read_only_actual_custody_view_across_lifecycle": "stage_n2b2b_interpreter_actual_custody_view_projection",
    "lib.rs::execution::native_v2::stage_n2b2b_tests::native_session_loader_fails_closed_on_missing_corrupt_invalid_limits_or_tampered_profile": "stage_n2b2b_dlopen_loader_offline_fail_closed_controls",
}
STAGE_N2B2B_ADDITIONS_COUNT = 6
STAGE_N2B2B_ADDITIONS_SHA256 = "173268904cde40ce5aa2ddc38c21385c8d1662ccdcf48fc19d69c42031469eb2"
STAGE_N2B2B_IGNORED_ADDITIONS = {
    "lib.rs::execution::native_v2::stage_n2b2b_tests::stage_n2b2b_case_a_acquisition_no_ownership_gap_and_open_receipt_cut": "stage_n2b2b_case_a_open_custody_and_receipt_cut",
    "lib.rs::execution::native_v2::stage_n2b2b_tests::stage_n2b2b_case_b_borrowed_read_preserves_owner_across_aliases_and_helpers": "stage_n2b2b_case_b_borrowed_read_non_consuming_custody",
    "lib.rs::execution::native_v2::stage_n2b2b_tests::stage_n2b2b_case_c_completion_partial_prefix_and_combined_sentinel_errors": "stage_n2b2b_case_c_partial_prefix_and_combined_sentinel_faults",
    "lib.rs::execution::native_v2::stage_n2b2b_tests::stage_n2b2b_case_d_successful_release_followed_by_publication_cut": "stage_n2b2b_case_d_post_release_publication_cut",
    "lib.rs::execution::native_v2::stage_n2b2b_tests::stage_n2b2b_case_e_release_failure_retains_sensor_and_protected_outcome": "stage_n2b2b_case_e_release_failure_retained_custody",
    "lib.rs::execution::native_v2::stage_n2b2b_tests::stage_n2b2b_case_f_valid_completion_release_delivery_and_sentinel_controls": "stage_n2b2b_case_f_full_scenario_three_way_dlopen_controls",
    "lib.rs::execution::native_v2::stage_n2b2b_tests::stage_n2b2b_case_g_relay_ownership_discrimination_and_temporary_cuts": "stage_n2b2b_case_g_relay_ownership_discrimination",
    "lib.rs::execution::native_v2::stage_n2b2b_tests::stage_n2b2b_cases_h_and_i_repeated_terminal_advances_and_exhaustive_phase_and_fuel_sweeps": "stage_n2b2b_cases_h_and_i_terminal_idempotence_and_fuel_sweeps",
    "lib.rs::execution::native_v2::stage_n2b2b_tests::stage_n2b2b_dlopen_handshake_association_and_dual_dso_isolation_controls": "stage_n2b2b_dlopen_handshake_association_and_dso_isolation",
    "lib.rs::execution::native_v2::stage_n2b2b_tests::stage_n2b2b_multi_sensor_slot_reuse_out_of_order_identity_fuel_sweep": "stage_n2b2b_multi_sensor_slot_reuse_three_way_fuel_sweep",
    "lib.rs::execution::native_v2::stage_n2b2b_tests::stage_n2b2b_same_path_shared_object_rebuild_and_overwrite_isolation": "stage_n2b2b_same_path_shared_object_rebuild_and_overwrite_isolation",
}
STAGE_N2B2B_IGNORED_ADDITIONS_COUNT = 11
STAGE_N2B2B_IGNORED_ADDITIONS_SHA256 = "245300c6047628585445c1326bc28c1f0422a0f184775539fd77f34212086a4f"
STAGE_N2B2B_LIVE_IGNORED_COUNT = 20
STAGE_N2B2B_LIVE_IGNORED_SHA256 = "40daba8689c84baba887063adbc3d4cc5407c436f275c9da583357b045cf18db"
STAGE_N2B2B_COMPLETE_COUNT = 2859
STAGE_N2B2B_COMPLETE_SHA256 = "1e3a063eb77a5b6f7ecf48421cadcc15eff4a363a544cd4747dc560a0f3e0959"

# Classified post-Stage-N2B-2b test inventory reconciliation for Issue #186
# Slice 1 (#186a: opt-in linear record must-consume custody, structural closure,
# zero-cleanup MIR/execution invariants, plain-English dual-span diagnostics,
# and 3-way native differential parity). Peeled prior to Stage N2B-2b projection
# so every predecessor manifest and SHA-256 digest stays byte-identical while
# hash-pinning the complete live 39-target active and ignored inventories.
ISSUE_186A_ADDITIONS = {
    "lib.rs::execution::native_v2::differential_tests::issue_186a_linear_records_emit_deterministic_zero_cleanup_ir_and_c17": "issue_186a_linear_zero_cleanup_native_emission",
    "lib.rs::hir::resources::tests::linear_records_and_leaves_enforce_structural_closure_and_suppress_implicit_cleanup_and_replacement": "issue_186a_hir_structural_closure_and_mir_guards",
    "tests/cli.rs::issue_186a_cli_checks_and_runs_linear_records_and_renders_plain_english_diagnostics": "issue_186a_cli_check_run_and_zero_backtick_diagnostics",
    "tests/ownership.rs::linear_must_consume_positive_transfers_borrows_copy_fields_and_control_flow": "issue_186a_ownership_positive_must_consume_paths",
    "tests/ownership.rs::linear_must_consume_rejects_all_unconsumed_divergent_loop_overwrite_and_wrapper_paths": "issue_186a_ownership_negative_must_consume_and_closure_matrix",
    "tests/ownership.rs::linear_source_record_fields_reject_nested_records_with_accurate_plain_english_guidance": "issue_186a_source_record_field_range_only_guidance",
}
ISSUE_186A_ADDITIONS_COUNT = 6
ISSUE_186A_ADDITIONS_SHA256 = "f716ebf4df8a3d69a4e822cc2198835d773ebc56bd3d845d4f7e59a9d758502f"
ISSUE_186A_IGNORED_ADDITIONS = {
    "lib.rs::execution::native_v2::differential_tests::three_way_issue_186a_linear_must_consume_custody_and_fuel_sweep": "issue_186a_three_way_linear_custody_and_fuel_sweep",
}
ISSUE_186A_IGNORED_ADDITIONS_COUNT = 1
ISSUE_186A_IGNORED_ADDITIONS_SHA256 = "362f8dcd80936c490661c6cd7a532e9d2ff26ba550018a93be502856e3b99f32"
ISSUE_186A_LIVE_IGNORED_COUNT = 21
ISSUE_186A_LIVE_IGNORED_SHA256 = "5bc22ef0054a7f4532533738743feb3c05aac774eb3e1d0759b1906fa6a2b5c4"
ISSUE_186A_COMPLETE_COUNT = 2865
ISSUE_186A_COMPLETE_SHA256 = "3e33ff03f0956113be6396d4af241a952a1b6b944043770f5196011dae96c0a7"

# Classified post-Issue-#186a CLI regression control for Issue #219 (dedicated
# --help-profiles reference for sensor-demo fixture flags, normalized
# <file.bow>-first Usage synopses across all five primary subcommands, and
# order-independent check and verify flag parsing). Peeled prior to Issue #186a
# projection so every predecessor manifest and SHA-256 digest stays
# byte-identical while hash-pinning the complete live 39-target inventory.
ISSUE_219_ADDITIONS = {
    "tests/cli.rs::issue_219_help_profiles_normalized_usage_and_order_independent_flags": "issue_219_cli_help_profiles_and_normalized_usage",
}
ISSUE_219_ADDITIONS_COUNT = 1
ISSUE_219_ADDITIONS_SHA256 = "35dd147044114d5873a2222f4fb21d42d4cc521c8af41cd5ba682c2e2205bc56"
ISSUE_219_COMPLETE_COUNT = 2866
ISSUE_219_COMPLETE_SHA256 = "207cafacbbd8408f9197430b06d536a48fc224ccb787a2543690ac02d8b9414a"

# Classified post-Issue-#219 CLI regression control for Issue #222 (user-facing
# Stage N2B-2 wording across bowfin --help and all bowfin build diagnostic
# paths). Peeled prior to Issue #219 projection so every predecessor manifest
# and SHA-256 digest stays byte-identical while hash-pinning the complete live
# 39-target workspace inventory.
ISSUE_222_ADDITIONS = {
    "tests/cli.rs::issue_222_cli_help_and_native_build_diagnostics_report_stage_n2b2": "issue_222_cli_stage_n2b2_help_and_diagnostics",
}
ISSUE_222_ADDITIONS_COUNT = 1
ISSUE_222_ADDITIONS_SHA256 = "dfb39ce2f1db52f8ebb4312bd35a6a79b9a6b79f00ad67f3677b639dd525ab1d"
ISSUE_222_COMPLETE_COUNT = 2867
ISSUE_222_COMPLETE_SHA256 = "7987d4db84a0c89bc4bee96fde5fc64ac5ec87bdcf54170ff086c00560bd4eb9"

# Classified post-Issue-#222 regression and 3-way native differential controls
# for Issue #186 Slice 2 (#186b, completing Issue #186): LSEC Part A static
# on error compensation, exit-edge LIFO borrow/availability verification,
# static de-arming on consumption, statically pruned per-site LIFO MIR
# error_target blocks, arming-time mutability/move/intra-call aliasing validation,
# and explicit record destructuring elimination lowered to Let + CopyFieldRead
# with zero backend changes. Peeled prior to Issue #222 projection so every
# predecessor manifest and SHA-256 digest stays byte-identical while hash-pinning
# the complete live 39-target workspace inventory.
ISSUE_186B_ADDITIONS = {
    "lib.rs::execution::native_v2::differential_tests::issue_186b_lsec_on_error_emits_deduplicated_lifo_error_blocks_and_deterministic_code": "issue_186b_lsec_on_error_emission_and_pruned_per_site_lifo_mir",
    "tests/cli.rs::cli_runs_lsec_on_error_compensations_and_renders_plain_english_diagnostics": "issue_186b_lsec_on_error_cli",
    "tests/ownership.rs::explicit_record_destructuring_discharges_linear_custody_and_enforces_field_and_ownership_rules": "issue_186b_explicit_record_destructuring_linear_elimination",
    "tests/ownership.rs::lsec_on_error_positive_lifo_cuts_loop_scoping_and_identifier_noncollision": "issue_186b_lsec_on_error_positive_lifo_and_noncollision",
    "tests/ownership.rs::lsec_on_error_rejects_exit_edge_loan_and_move_conflicts_duplicates_and_branch_mismatches": "issue_186b_lsec_on_error_exit_edge_and_branch_rejections",
    "tests/ownership.rs::lsec_on_error_rejects_happy_path_drops_l2_call_violations_and_effect_gaps": "issue_186b_lsec_on_error_l1_l2_and_effects_rejections",
    "tests/ownership.rs::lsec_on_error_validates_arming_time_mutability_moves_and_intra_call_aliasing_without_freezing_l3_borrows": "issue_186b_lsec_on_error_arming_time_validation_and_l3_transient_borrows",
}
ISSUE_186B_ADDITIONS_COUNT = 7
ISSUE_186B_ADDITIONS_SHA256 = "dce29db97b9e898779e2a03f38b01e11357729f680f3acf60f69edb224e0ae5c"
ISSUE_186B_IGNORED_ADDITIONS = {
    "lib.rs::execution::native_v2::differential_tests::three_way_issue_186b_lsec_on_error_lifo_cuts_and_fuel_sweep": "issue_186b_three_way_lsec_on_error_lifo_and_fuel_sweep",
}
ISSUE_186B_IGNORED_ADDITIONS_COUNT = 1
ISSUE_186B_IGNORED_ADDITIONS_SHA256 = "110238decf1ba30bed6bfde79015cba7de43f0849ec70d2f03125d8b3a3d4714"
ISSUE_186B_LIVE_IGNORED_COUNT = 22
ISSUE_186B_LIVE_IGNORED_SHA256 = "b601c2e02a83f7e291238a37d494a6b0a44519fdf656337891aa92614e4"[0:56] + "715a92614e4" if False else "b601c2e02a83f7e291238a37d494a6b0a44519fdf656337891a0b715a92614e4"
