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
baseline = json.loads((root / "docs/engineering/bed-034-predecessors.json").read_text(encoding="utf-8"))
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
ISSUE_186B_LIVE_IGNORED_SHA256 = "b601c2e02a83f7e291238a37d494a6b0a44519fdf656337891a0b715a92614e4"
ISSUE_186B_COMPLETE_COUNT = 2874
ISSUE_186B_COMPLETE_SHA256 = "09c8abaaf02b0a25031bc52f0cabed0005437357e3b413d4b1d244efb4e9f81f"

# Classified post-Issue-#186b coverage-audit and dark-path regression controls
# for Issue #226 (line/region/function llvm-cov audit closing unexercised safety,
# linear parameter LSEC, branch-divergence, block-local companion escape,
# bounded outcome witness, MIR cleanup/temporaries/effect validation, multi-field
# verifier contract/polytope/counterexample/harness, CompareBoolEq, short-circuit
# diamond, Result temporary region, resource-bearing Result<Sensor, SensorError>
# local/parameter cleanup, and in-process dlopen session root paths). Peeled
# prior to Issue #186b projection so every predecessor manifest and SHA-256
# digest remains byte-identical while hash-pinning the complete live 39-target
# active and toolchain-backed ignored workspace inventories.
ISSUE_226_ADDITIONS = {
    "lib.rs::effects::issue_226_coverage_tests::issue_226_clause_arity_resource_custody_and_nested_release_origin_budget": "issue_226_effects_clause_arity_resource_custody_and_release_origin_budget",
    "lib.rs::execution::native_v2::custody_view::issue_226_coverage_tests::issue_226_bool_eq_short_circuit_resource_results_and_temp_regions_emit_valid_code": "issue_226_native_v2_bool_eq_temp_regions_and_resource_result_emission",
    "lib.rs::execution::native_v2::custody_view::issue_226_coverage_tests::issue_226_native_v2_display_abi_admit_custody_and_emitter_fail_closed_guards": "issue_226_native_v2_abi_admit_custody_and_emitter_fail_closed_guards",
    "lib.rs::mir::cleanup::issue_226_coverage_tests::issue_226_mir_cleanup_temporaries_and_effect_validation_guards": "issue_226_mir_cleanup_temporaries_and_effect_validation_guards",
    "lib.rs::ownership::outcomes::issue_226_coverage_tests::issue_226_outcome_witness_limits_and_malformed_hir_guards_fail_closed": "issue_226_ownership_outcome_witness_limits_and_hir_guards",
    "lib.rs::verify::issue_226_coverage_tests::issue_226_verifier_hir_integrity_and_harness_overflow_guards_fail_closed": "issue_226_verifier_hir_integrity_and_harness_overflow_guards",
    "tests/regressions.rs::issue_226_ownership_linear_parameter_lsec_branch_divergence_and_transfer_diagnostics": "issue_226_ownership_linear_parameter_lsec_branch_divergence_and_transfers",
    "tests/regressions.rs::issue_226_verifier_clause_forms_counterexamples_and_harness_diagnostics": "issue_226_verifier_multifield_clauses_polytope_and_harness_diagnostics",
}
ISSUE_226_ADDITIONS_COUNT = 8
ISSUE_226_ADDITIONS_SHA256 = "bac54aa42cb54999ebdefef047bfdf0cf4285d683202e0481aaa9ffa91b58cfa"
ISSUE_226_IGNORED_ADDITIONS = {
    "lib.rs::execution::native_v2::custody_view::issue_226_coverage_tests::three_way_issue_226_bool_eq_temp_regions_resource_results_and_session_roots": "issue_226_three_way_bool_eq_temp_regions_resource_results_and_session_roots",
}
ISSUE_226_IGNORED_ADDITIONS_COUNT = 1
ISSUE_226_IGNORED_ADDITIONS_SHA256 = "72fa86aafbea6acaa57713b9dc8c25d6ee55fb4c773548f2082e51c260195a74"
ISSUE_226_LIVE_IGNORED_COUNT = 23
ISSUE_226_LIVE_IGNORED_SHA256 = "019d59255cc6b6e50d4ed5ce981130a25475f96a14911813a2615468506e9cef"
ISSUE_226_COMPLETE_COUNT = 2882
ISSUE_226_COMPLETE_SHA256 = "a4efec5f9f98dc2ce5656e2b441eb602a0df8259c8175f2042cfbcc3b246012e"

# Classified post-Issue-#226 regression controls for Issues #233 and #234
# (fail-closed 64-level combined block-recursion and expression-nesting depth
# cap in parse_source and compile_source on 2 MiB worker stacks while keeping
# bounded prepare_execution limits 24 and 32 unchanged, maximum-accepted 64-cap
# full-pipeline 2 MiB boundary verification, and zero Markdown backtick bytes
# across all frontend, verifier, and execution diagnostic strings). Peeled prior
# to Issue #226 projection so every predecessor manifest and SHA-256 digest
# stays byte-identical while hash-pinning the complete live 39-target inventory.
ISSUE_233_234_ADDITIONS = {
    "tests/cli.rs::issue_233_and_234_cli_deep_nesting_and_all_phase_diagnostics_contain_zero_backticks": "issue_233_234_cli_deep_nesting_and_zero_backtick_phase_diagnostics",
    "tests/regressions.rs::issue_233_combined_block_and_expression_depth_boundary_fits_2mib_worker_stack": "issue_233_combined_block_and_expression_depth_boundary_2mib_stack_envelope",
    "tests/regressions.rs::issue_233_unbounded_parser_recursion_and_expression_depth_cap_fails_closed": "issue_233_unbounded_parser_recursion_and_expression_depth_cap_2mib_stack_guard",
}
ISSUE_233_234_ADDITIONS_COUNT = 3
ISSUE_233_234_ADDITIONS_SHA256 = "b71cbc839b297e592bdbca36c3cd5c7529a8d22b2076651e7858ac1039756399"
ISSUE_233_234_COMPLETE_COUNT = 2885
ISSUE_233_234_COMPLETE_SHA256 = "8b4a41824efa2d3b3c46769b5b80245c2a33b7237c9475c77cd5042827980a20"

# Classified post-Issues-#233/#234 two-tier fuzzing controls for Issue #228
# (zero-dependency SplitMix64 Tier 1 frontend crash, determinism, and
# zero-backtick diagnostic fuzzer in new integration target tests/frontend_fuzz.rs,
# raising the live Cargo target count from 39 to 40, plus Tier 2 offline and
# toolchain-backed 3-way native shared-object differential fuzzer controls under
# execution::native_v2::differential_fuzz_tests). Peeled prior to Issues #233/#234
# projection so every predecessor manifest, target count, and SHA-256 digest
# stays byte-identical while hash-pinning the complete live 40-target active and
# 24-test Stage N2 ignored workspace inventories.
ISSUE_228_NEW_TARGET = "tests/frontend_fuzz.rs"
ISSUE_228_EXPECTED_TARGETS = 40
ISSUE_228_ADDITIONS = {
    "lib.rs::execution::native_v2::differential_fuzz_tests::tier2_offline_skeleton_families_admit_emit_zero_backticks_and_reject_mutations": "issue_228_tier2_offline_skeleton_families_emission_and_negative_mutations",
    "tests/frontend_fuzz.rs::tier1_frontend_boundary_and_adversarial_input_fuzz_invariants": "issue_228_tier1_frontend_boundary_and_adversarial_fuzz",
    "tests/frontend_fuzz.rs::tier1_frontend_examples_corpus_splicing_and_truncation_fuzz_invariants": "issue_228_tier1_frontend_examples_corpus_mutation_fuzz",
    "tests/frontend_fuzz.rs::tier1_frontend_grammar_and_semantic_mutation_fuzz_invariants": "issue_228_tier1_frontend_grammar_and_semantic_mutation_fuzz",
    "tests/frontend_fuzz.rs::tier1_prng_seed_and_env_configuration_are_deterministic": "issue_228_tier1_splitmix64_prng_and_env_controls",
}
ISSUE_228_ADDITIONS_COUNT = 5
ISSUE_228_ADDITIONS_SHA256 = "d8b76cda64afb6d6dd242c9fe201f1041b659ce3c70f4c297bbf79364cabed91"
ISSUE_228_IGNORED_ADDITIONS = {
    "lib.rs::execution::native_v2::differential_fuzz_tests::three_way_tier2_differential_fuzzer_across_all_four_skeleton_families": "issue_228_tier2_three_way_native_shared_object_differential_fuzzer",
}
ISSUE_228_IGNORED_ADDITIONS_COUNT = 1
ISSUE_228_IGNORED_ADDITIONS_SHA256 = "0f8aab83cf0c92597e7af2b7b7139483203e57d151eba9982928b74986da05c5"
ISSUE_228_LIVE_IGNORED_COUNT = 24
ISSUE_228_LIVE_IGNORED_SHA256 = "feeb724226b3a9459874cb3b087def75f88e6d3193389931a0c46069377826f9"
ISSUE_228_COMPLETE_COUNT = 2890
ISSUE_228_COMPLETE_SHA256 = "68415522c87fe58941b707ae61f5a012d6ad4ed18d3d31e8d428bb1cbf3bab9f"

# Classified post-Issue-#228 multi-target native codegen controls for Issue #255
# Phase 1 (closed NativeTarget and ObjectFormat descriptors, offline Win64
# x86_64-pc-windows-gnu Direct LLVM IR and Restricted C17 emission with ELF-only
# .note.GNU-stack and .previous gating, fail-closed PeCoff linking and session
# loading boundaries, and authentic LLVM 18 opt/llc/llvm-nm Win64 datalayout and
# Sentinel COFF object symbol verification). Peeled prior to Issue #228
# projection so every predecessor manifest, target count, and SHA-256 digest
# stays byte-identical while hash-pinning the complete live 40-target active and
# 25-test Stage N2 ignored workspace inventories.
ISSUE_255_P1_ADDITIONS = {
    "lib.rs::execution::native_v2::abi::tests::native_target_and_object_format_descriptors_and_host_resolution": "issue_255_p1_native_target_and_object_format_descriptors",
    "lib.rs::execution::native_v2::driver::tests::win64_driver_offline_emission_succeeds_and_pecoff_linking_and_sessions_fail_closed": "issue_255_p1_win64_driver_offline_emission_and_pecoff_fail_closed",
    "lib.rs::execution::native_v2::tests::win64_target_lowers_validates_emits_offline_llvm_and_c17_and_preserves_linux_byte_identity": "issue_255_p1_win64_plan_validate_emit_and_linux_byte_identity",
}
ISSUE_255_P1_ADDITIONS_COUNT = 3
ISSUE_255_P1_ADDITIONS_SHA256 = "47fcdd635ab0e0b771cfa459298173cb6e9e2004d9001d9b3de4f5831c80413d"
ISSUE_255_P1_IGNORED_ADDITIONS = {
    "lib.rs::execution::native_v2::driver::tests::win64_llvm18_synthesized_datalayout_and_sentinel_coff_object_symbols_match_phase1_contract": "issue_255_p1_win64_llvm18_datalayout_and_sentinel_coff_symbols",
}
ISSUE_255_P1_IGNORED_ADDITIONS_COUNT = 1
ISSUE_255_P1_IGNORED_ADDITIONS_SHA256 = "738909758860d79b2793abeed22808adb4d4cda625ef3d940a51ffca0a78deed"
ISSUE_255_P1_LIVE_IGNORED_COUNT = 25
ISSUE_255_P1_LIVE_IGNORED_SHA256 = "a73cac02d936b1f12f28e58a50763f6197252f6496bf03ed7b4791a0fe212bd2"
ISSUE_255_P1_COMPLETE_COUNT = 2893
ISSUE_255_P1_COMPLETE_SHA256 = "2fcc1d608e20994d2fb796a0fcb1b312a2001dcb72a2c8b9fc3e7c2d0d78673e"

# Classified post-Issue-#255-Phase-1 multi-target native codegen controls for
# Issue #255 Phase 2 (Windows PE-COFF standalone executable linking with DEP,
# ASLR, and High-Entropy VA hardening, rustc sysroot llc[.exe] discovery and
# gcc[.exe] -x c -E -dM - target macro authenticity verification, pure-Rust
# PE32+ executable and AMD64 COFF object binary auditors, and CLI --target
# selection with cross-target offline emission and fail-closed cross-OS
# linking). Peeled prior to Issue #255 Phase 1 projection so every predecessor
# manifest, target count, and SHA-256 digest stays byte-identical while
# hash-pinning the complete live 40-target active and 25-test Stage N2 ignored
# workspace inventories across both Linux and Windows runners.
ISSUE_255_P2_ADDITIONS = {
    "lib.rs::execution::native_v2::driver::tests::pecoff_production_executable_driver_audits_coff_and_pe_before_output_write": "issue_255_p2_production_driver_pecoff_object_and_exe_audit_gate",
    "lib.rs::execution::native_v2::driver::tests::phase2_sysroot_llc_paths_and_gcc_target_macro_authenticity_guards": "issue_255_p2_sysroot_llc_and_gcc_target_macro_authenticity",
    "lib.rs::execution::native_v2::pe_audit::tests::pe_coff_auditors_reject_section_boundary_spill_delay_imports_bad_headers_and_coff_overlap": "issue_255_p2_pe_coff_section_window_delay_import_header_and_coff_bounds",
    "lib.rs::execution::native_v2::pe_audit::tests::pe_coff_executable_and_coff_object_auditors_enforce_hardening_and_import_allowlists": "issue_255_p2_pe_coff_executable_and_coff_object_auditors",
    "tests/execution_cli.rs::issue_255_phase2_cli_target_flag_cross_emit_fail_closed_link_and_option_cap": "issue_255_p2_cli_target_flag_cross_emit_and_option_cap",
}
ISSUE_255_P2_ADDITIONS_COUNT = 5
ISSUE_255_P2_ADDITIONS_SHA256 = "5dd7ab46e8f9786820eea4d9a8fd7e2dedc5b99dfd6c7c0c27d49209759c8c76"
ISSUE_255_P2_LIVE_IGNORED_COUNT = 25
ISSUE_255_P2_LIVE_IGNORED_SHA256 = "a73cac02d936b1f12f28e58a50763f6197252f6496bf03ed7b4791a0fe212bd2"
ISSUE_255_P2_COMPLETE_COUNT = 2898
ISSUE_255_P2_COMPLETE_SHA256 = "edd55b58bf79c8e865ac9181ae0ab0c1f897b24f343538f50b5d886dc2629d94"

# Classified post-Issue-#255-Phase-2 multi-target native codegen controls for
# Issue #255 Phase 3 (Windows PE-COFF .dll shared-object linking with lockstep
# dllexport across bowfin_v2_module_meta and all 8 BowfinAbiV2 session runtime
# symbols, pure-Rust PE32+ DLL hardening, OS-only DLL import, and 9-export
# Export Directory verification wired into production compile_prepared_shared_object
# and pre-LoadLibraryW session validation, default <stem>.dll output derivation,
# and LoadLibraryW/GetProcAddress/FreeLibrary session unmap-before-scratch-delete
# drop ordering). Peeled prior to Issue #255 Phase 2 projection so every
# predecessor manifest, target count, and SHA-256 digest stays byte-identical
# while hash-pinning the complete live 40-target active and 25-test Stage N2
# ignored workspace inventories across both Linux and Windows runners.
ISSUE_255_P3_ADDITIONS = {
    "lib.rs::execution::native_v2::driver::tests::pecoff_production_shared_object_driver_audits_coff_and_dll_before_output_write": "issue_255_p3_production_driver_pecoff_object_and_dll_audit_gate",
    "lib.rs::execution::native_v2::pe_audit::tests::pe_coff_dll_auditor_enforces_hardening_os_imports_and_export_directory_contract": "issue_255_p3_pe_coff_dll_hardening_imports_and_exports_auditor",
    "lib.rs::execution::native_v2::session::tests::pecoff_session_container_gate_and_unmap_before_scratch_cleanup_drop_order": "issue_255_p3_session_pecoff_preload_gate_and_drop_order",
    "main.rs::tests::derive_default_build_output_formats_target_executables_and_shared_objects": "issue_255_p3_cli_default_build_output_target_derivation",
}
ISSUE_255_P3_ADDITIONS_COUNT = 4
ISSUE_255_P3_ADDITIONS_SHA256 = "3a205f28cb7e24bbc0559f3d3e32dde4eedbbdc67762fd5c9c34e954b47ec781"
ISSUE_255_P3_LIVE_IGNORED_COUNT = 25
ISSUE_255_P3_LIVE_IGNORED_SHA256 = "a73cac02d936b1f12f28e58a50763f6197252f6496bf03ed7b4791a0fe212bd2"
ISSUE_255_P3_COMPLETE_COUNT = 2902
ISSUE_255_P3_COMPLETE_SHA256 = "becc41bff15299200a805fbeeedc21291c47663f94e6f6511de4cd7c43a149c9"

# Classified Target #3 Phase 1 (Issue #206 PR 1 of 4, thumbv7em-none-eabihf)
# active and toolchain-backed ignored controls: NativeTarget::Thumbv7emNoneEabihf
# and TargetEnvironment::Freestanding modeling, 32-bit AAPCS compile-time ABI
# assertions, 4-byte pointer alignment across all 38 corpus examples, omission
# of .note.GNU-stack on freestanding ELF assembly, portable two-limb ISO C17
# 128-bit range arithmetic and 32-bit limb decimal formatting under
# -DBOWFIN_FORCE_PORTABLE_I128 (zero __udivmodti4 libcalls), offline --emit-llvm
# and --emit-c CLI/driver support, fail-closed Phase 1 executable and
# shared-object linking, and LLVM 18 Cortex-M4F ELF32 EM_ARM object codegen
# verification. Peeled prior to Issue #255 Phase 3 projection so every
# predecessor manifest, target count, and SHA-256 digest stays byte-identical
# while hash-pinning the complete live 40-target active and 26-test Stage N2
# ignored workspace inventories across both Linux and Windows runners.
ISSUE_206_P1_ADDITIONS = {
    "lib.rs::execution::native_v2::driver::tests::cortex_m4f_driver_offline_emission_succeeds_and_freestanding_linking_and_sessions_fail_closed": "issue_206_p1_driver_offline_emission_and_freestanding_fail_closed",
    "lib.rs::execution::native_v2::tests::cortex_m4f_target_emits_all_38_examples_enforces_4_byte_ptr_alignment_and_preserves_x86_64_parity": "issue_206_p1_corpus_offline_emit_4byte_ptr_align_and_x86_64_parity",
    "tests/execution_cli.rs::target_3_phase1_cli_cortex_m4f_offline_emit_default_elf_derivation_and_fail_closed_link": "issue_206_p1_cli_cortex_m4f_offline_emit_and_fail_closed_link",
}
ISSUE_206_P1_ADDITIONS_COUNT = 3
ISSUE_206_P1_ADDITIONS_SHA256 = "3e8711dc8daac70f0d536e2d9eaa919229f68a0f89868684933ae5ae2ca79530"
ISSUE_206_P1_IGNORED_ADDITIONS = {
    "lib.rs::execution::native_v2::driver::tests::cortex_m4f_llvm18_corpus_object_codegen_and_portable_i128_c17_parity": "issue_206_p1_llvm18_arm_elf_corpus_and_portable_i128_c17_parity",
}
ISSUE_206_P1_IGNORED_ADDITIONS_COUNT = 1
ISSUE_206_P1_IGNORED_ADDITIONS_SHA256 = "62fb17835d2a4cbecacfa11f5e2313c80d4c5a847232c72a90cd58845db8f7de"
ISSUE_206_P1_LIVE_IGNORED_COUNT = 26
ISSUE_206_P1_LIVE_IGNORED_SHA256 = "9a13e81c9a63fd368746fc2815644b8b7e8ce52912b6a5d3ce2717f0e494ac25"
ISSUE_206_P1_COMPLETE_COUNT = 2905
ISSUE_206_P1_COMPLETE_SHA256 = "9ea0965b27e1266c8ecc8e0f798def3dc48f300f85e44c51a6f7112ceb1be7da"
# Issue #206 Phase 2 (Target #3 PR 2 of 4: freestanding ARM Cortex-M4F
# cross-linking, runtime split evicting the 82,016-byte sensor-demo custody
# buffer from normal builds across all targets, pure-Rust ARM ELF32 object and
# Cortex-M4F executable auditor, and live qemu-system-arm 3-way Layer-A parity
# across all 38 eligible corpus examples, 4 Stage N1 roots, and 32-bit 128-bit
# trap/depth/truncation boundaries). Peeled prior to Issue #206 Phase 1
# projection so every predecessor manifest, target count, and SHA-256 digest
# stays byte-identical while hash-pinning the complete live 40-target active
# (2,907) and 28-test Stage N2 ignored workspace inventories across both Linux
# and Windows runners.
ISSUE_206_P2_ADDITIONS = {
    "lib.rs::execution::native_v2::driver::tests::cortex_m4f_production_executable_driver_audits_arm_elf_and_evicts_sensor_demo_bloat": "issue_206_p2_driver_arm_elf_audit_and_sensor_demo_eviction",
    "lib.rs::execution::native_v2::elf_arm_audit::tests::arm_elf_auditor_enforces_headers_hard_float_wx_vectors_and_sram_bloat_guards": "issue_206_p2_arm_elf32_object_and_cortex_m4f_executable_auditor",
}
ISSUE_206_P2_ADDITIONS_COUNT = 2
ISSUE_206_P2_ADDITIONS_SHA256 = "d7ff92c317ce4f980efd6d83fddfb9757b8d1901c2620e8ca44b1d2e8a65fe0d"
ISSUE_206_P2_IGNORED_ADDITIONS = {
    "tests/execution_cli.rs::stage_n2_cm4f_f264_over_16k_diagnostic_three_way_and_toolchain_audits": "issue_206_p2_f264_over_16k_diagnostic_three_way_and_toolchain_audits",
    "tests/execution_cli.rs::stage_n2_cm4f_qemu_three_way_corpus_and_trap_parity": "issue_206_p2_cm4f_qemu_three_way_corpus_and_trap_parity",
}
ISSUE_206_P2_IGNORED_ADDITIONS_COUNT = 2
ISSUE_206_P2_IGNORED_ADDITIONS_SHA256 = "89566c04a39966cfdc794ebfa66720577706d60f9640637d0038efd0906e5694"
ISSUE_206_P2_LIVE_IGNORED_COUNT = 28
ISSUE_206_P2_LIVE_IGNORED_SHA256 = "3814d082ccf3ca5002ffd9d2ca9cede3d1fdd1404da66661d9878b3877dfea3e"
ISSUE_206_P2_COMPLETE_COUNT = 2907
ISSUE_206_P2_COMPLETE_SHA256 = "56a6e4a75beb0a0f8f33826402200e79da50fedae0c12fbc23020fa2796e9f48"

# Issue #206 Phase 3 (Target #3 PR 3 of 4: zero-dependency pure-Rust NIST FIPS
# 202 SHA3-256 / Keccak-f[1600] module, board-agnostic parameterized
# CortexM4fMemoryMap and bootloader-safe linker-script generation + ELF32 bounds
# auditing, pure-Rust flat .bin physical LMA extractor, Microsoft .uf2 512-byte
# block encoder + structural round-trip UF2 auditor, CLI firmware and
# --print-sha3 options, and live LLVM 18 + arm-none-eabi-gcc + objcopy parity).
# Peeled prior to Issue #206 Phase 2 projection so every predecessor manifest,
# target count, and SHA-256 digest stays byte-identical while hash-pinning the
# complete live 40-target active (2,916) and 29-test Stage N2 ignored workspace
# inventories across both Linux and Windows runners (including PR #265 review
# repairs F-265-01..F-265-04).
ISSUE_206_P3_ADDITIONS = {
    "lib.rs::execution::native_v2::driver::tests::cortex_m4f_phase3_driver_packages_bootloader_safe_bin_and_uf2_with_sha3_receipts": "issue_206_p3_driver_bootloader_safe_bin_uf2_and_sha3_receipts",
    "lib.rs::execution::native_v2::driver::tests::f265_01_and_04_driver_normalizes_nonexistent_colliding_paths_and_stages_all_outputs_before_commit": "issue_206_p3_f265_01_04_driver_collision_normalization_and_atomic_multi_output_staging",
    "lib.rs::execution::native_v2::elf_arm_audit::tests::cortex_m4f_memory_map_auditor_protects_bootloader_offset_and_rejects_invalid_maps": "issue_206_p3_memory_map_bootloader_offset_and_bounds_auditor",
    "lib.rs::execution::native_v2::elf_arm_audit::tests::f265_02_and_03_elf_auditor_enforces_pt_load_section_backing_and_vtor_natural_alignment": "issue_206_p3_f265_02_03_pt_load_section_backing_and_vtor_natural_alignment",
    "lib.rs::execution::native_v2::firmware::tests::firmware_bin_and_uf2_packaging_and_round_trip_auditor_enforce_boundaries": "issue_206_p3_bin_extractor_uf2_encoder_and_round_trip_auditor",
    "lib.rs::hash::tests::sha3_256_matches_nist_fips_202_vectors_rate_boundaries_and_streaming_splits": "issue_206_p3_pure_rust_nist_fips_202_sha3_256_kat_and_streaming",
    "main.rs::tests::f265_01_cli_paths_collide_normalizes_nonexistent_relative_and_symlink_aliases": "issue_206_p3_f265_01_cli_nonexistent_path_alias_collision_guard",
    "tests/execution_cli.rs::f265_cli_rejects_nonexistent_path_aliases_and_rolls_back_missing_parent_multi_outputs": "issue_206_p3_f265_01_04_cli_nonexistent_alias_rejection_and_multi_output_rollback",
    "tests/execution_cli.rs::target_3_phase3_cli_firmware_flags_sha3_receipts_and_fail_closed_validation": "issue_206_p3_cli_firmware_flags_sha3_stdout_and_fail_closed",
}
ISSUE_206_P3_ADDITIONS_COUNT = 9
ISSUE_206_P3_ADDITIONS_SHA256 = "eb2b03ca7737ad0950c8a692f0abedebe88d0f036e622c3a9e4e14a38817cfa8"
ISSUE_206_P3_IGNORED_ADDITIONS = {
    "tests/execution_cli.rs::stage_n2_cm4f_phase3_bootloader_safe_llvm_and_c17_elf_bin_uf2_and_objcopy_parity": "issue_206_p3_cm4f_bootloader_safe_llvm_c17_elf_bin_uf2_objcopy_parity",
}
ISSUE_206_P3_IGNORED_ADDITIONS_COUNT = 1
ISSUE_206_P3_IGNORED_ADDITIONS_SHA256 = "117d0194a02ffab98517c52960507a9643da1ae4f960b19aa40b910fe77c9246"
ISSUE_206_P3_LIVE_IGNORED_COUNT = 29
ISSUE_206_P3_LIVE_IGNORED_SHA256 = "c34b886f540eb224294dc0cd903650cf7cb0072f4c235cec3d9b4b6e0ad94e7e"
ISSUE_206_P3_COMPLETE_COUNT = 2916
ISSUE_206_P3_COMPLETE_SHA256 = "6a1191d52866254c7bec714d181f3b25fc8b5042c94e351ddd7c95224c58fdd7"

# Issue #206 / #261 Phase 4 (Target #3 PR 4 of 4: zero-dependency minimal TOML
# subset parser, deterministic STORED ZIP .tie archive writer and in-memory
# IEEE 802.3 CRC-32 reader, bowfin.toml and tie.toml Schema 1 loaders with
# pre-parse SHA3-256 verification and explicit trusted = true authorization,
# two-layer --chip-dir bowfin tie pack / bowfin tie verify CLI subcommands,
# pre-commit Cortex-M4F Flash/SRAM budget ceiling enforcement, and live Direct
# LLVM + Restricted C17 + QEMU Tier-1 bootloader-safe qualification). Peeled
# prior to Issue #206 Phase 3 projection so every predecessor manifest, target
# count, and SHA-256 digest stays byte-identical while hash-pinning the complete
# live 40-target active (2,928) and 30-test Stage N2 ignored workspace
# inventories across both Linux and Windows runners (including PR #266 review
# repairs F-266-01..F-266-05).
ISSUE_206_P4_ADDITIONS = {
    "lib.rs::execution::native_v2::driver::tests::cortex_m4f_phase4_driver_enforces_board_tie_flash_and_sram_budget_ceilings_atomically": "issue_206_p4_driver_board_tie_flash_and_sram_budget_ceilings",
    "lib.rs::tie::tests::board_tie_packager_manifest_loader_and_trust_sha3_gates_fail_closed": "issue_206_p4_board_tie_packager_manifest_trust_and_preparse_sha3",
    "lib.rs::tie::tests::f266_01_bundled_bow_refuted_verified_contract_fails_pack_verify_and_project_load": "issue_206_p4_f266_01_bundled_bow_mir_and_verified_contract_gate",
    "lib.rs::tie::tests::f266_02_closed_tie_entry_allowlist_rejects_dotfiles_binaries_and_nested_tie_toml": "issue_206_p4_f266_02_closed_tie_entry_allowlist",
    "lib.rs::tie::tests::f266_04_tie_manifest_rejects_uf2_family_with_sub_256_flash_size_or_budget": "issue_206_p4_f266_04_uf2_family_256_byte_flash_floor",
    "lib.rs::tie::tests::f266_05_manifest_diagnostics_never_leak_raw_control_or_ansi_escape_bytes": "issue_206_p4_f266_05_manifest_diagnostic_control_sanitization",
    "lib.rs::tie::toml::tests::f266_05_toml_rejects_escaped_and_raw_control_characters_without_leaking_raw_bytes": "issue_206_p4_f266_05_toml_control_escape_rejection_and_sanitization",
    "lib.rs::tie::toml::tests::toml_subset_parser_decodes_valid_manifests_and_rejects_malformed_inputs": "issue_206_p4_pure_rust_minimal_toml_subset_parser",
    "lib.rs::tie::zip::tests::deterministic_stored_zip_round_trips_crc32_and_rejects_tampering_and_traversal": "issue_206_p4_deterministic_stored_zip_crc32_reader_and_writer",
    "lib.rs::tie::zip::tests::f266_03_stored_zip_decoder_enforces_canonical_headers_and_bijective_reencoding": "issue_206_p4_f266_03_canonical_stored_zip_headers_and_bijection",
    "tests/execution_cli.rs::f266_cli_repairs_enforce_bundled_contracts_closed_allowlist_uf2_bounds_and_safe_stderr": "issue_206_p4_f266_cli_repairs_contracts_allowlist_uf2_and_stderr",
    "tests/execution_cli.rs::target_3_phase4_cli_board_tie_pack_verify_manifest_and_fail_closed_gates": "issue_206_p4_cli_tie_pack_verify_manifest_and_fail_closed_gates",
}
ISSUE_206_P4_ADDITIONS_COUNT = 12
ISSUE_206_P4_ADDITIONS_SHA256 = "069738acb13e502a238afdd9a39cfcd0cbcb254dcf706f5e0a9a049948db665f"
ISSUE_206_P4_IGNORED_ADDITIONS = {
    "tests/execution_cli.rs::stage_n2_cm4f_phase4_tier1_board_tie_manifest_llvm_and_c17_qualification": "issue_206_p4_cm4f_tier1_board_tie_llvm_c17_and_qemu_4k_qualification",
}
ISSUE_206_P4_IGNORED_ADDITIONS_COUNT = 1
ISSUE_206_P4_IGNORED_ADDITIONS_SHA256 = "581bbb38df6c25c052379fbb6b62124ec2eaf1483f90912aec6ed921a88e6877"
ISSUE_206_P4_LIVE_IGNORED_COUNT = 30
ISSUE_206_P4_LIVE_IGNORED_SHA256 = "d8ab4c4bcf02ee4937e467694552d3ac61bc74830ca729145b7616b5553b147c"
ISSUE_206_P4_COMPLETE_COUNT = 2928
ISSUE_206_P4_COMPLETE_SHA256 = "e9053df5deb142cc9900ed88929e788e9399020aa922e4369180f5e9190c8d5d"

# Issue #267 (cross-platform ValidatedOutputPath safety choke-point, sanitized
# control/backtick-free path diagnostics, non-regular destination refusal,
# directory-segment case-collision rejection in .tie archives, and shared
# table-driven ADVERSARIAL_OUTPUT_PATH_MATRIX across all output-producing CLI
# commands, targets, firmware sidecars, and Board Tie packaging/verification).
# Peeled prior to Issue #206 Phase 4 projection so every predecessor manifest,
# target count, and SHA-256 digest stays byte-identical while hash-pinning the
# complete live 40-target active (2,935) and 30-test Stage N2 ignored workspace
# inventories across both Linux and Windows runners.
ISSUE_267_ADDITIONS = {
    "lib.rs::execution::native_v2::driver::tests::issue_267_driver_enforces_shared_adversarial_path_matrix_before_toolchain_or_staging": "issue_267_driver_validated_output_path_and_shared_matrix",
    "lib.rs::output_path::tests::validated_output_path_enforces_shared_adversarial_matrix_and_non_regular_guards": "issue_267_validated_output_path_unit_matrix_and_non_regular_guards",
    "lib.rs::tie::tests::issue_267_tie_pack_and_entry_allowlist_enforce_shared_adversarial_path_matrix": "issue_267_tie_pack_and_entry_shared_matrix",
    "lib.rs::tie::zip::tests::issue_267_zip_entry_paths_enforce_shared_adversarial_matrix_and_segment_case_collisions": "issue_267_zip_entry_shared_matrix_and_segment_case_collisions",
    "main.rs::tests::issue_267_derive_default_build_output_rejects_adversarial_stems_across_all_targets": "issue_267_default_stem_output_validation_across_all_targets",
    "tests/execution_cli.rs::f268_cli_repairs_enforce_out_of_dir_manifest_builds_and_symlink_ancestor_guards": "issue_267_f268_out_of_dir_manifest_and_ancestor_symlink_cli_repairs",
    "tests/execution_cli.rs::issue_267_cli_shared_adversarial_output_path_matrix_covers_all_commands_and_targets": "issue_267_cli_shared_adversarial_path_matrix_all_commands_and_targets",
}
ISSUE_267_ADDITIONS_COUNT = 7
ISSUE_267_ADDITIONS_SHA256 = "c5f90489ca62568fe15b9c6358f000e692f652d97ccf541c4f17776dfd927b02"
ISSUE_267_LIVE_IGNORED_COUNT = 30
ISSUE_267_LIVE_IGNORED_SHA256 = "d8ab4c4bcf02ee4937e467694552d3ac61bc74830ca729145b7616b5553b147c"
ISSUE_267_COMPLETE_COUNT = 2935
ISSUE_267_COMPLETE_SHA256 = "eb066e60219e5c70bbf5cbb008ddce3eaad330ff53e556e07533ae51c66e8461"

# Classified post-Issue-#267 regression controls for Issue #269 / Sarah [F-268-05]
# (full divergent segment validation on out-of-workspace, out-of-temp_dir
# absolute and multi-hop symbolic-link ancestors in ValidatedOutputPath).
# Peeled prior to Issue #267 projection so every predecessor manifest, target
# count, and SHA-256 digest stays byte-identical while hash-pinning the complete
# live 40-target active (2,937) and 30-test Stage N2 ignored inventories across
# both Linux and Windows runners.
ISSUE_269_ADDITIONS = {
    "lib.rs::output_path::tests::issue_269_out_of_tree_absolute_symlink_ancestors_validate_intermediate_segments": "issue_269_out_of_tree_absolute_symlink_ancestor_unit_segments",
    "tests/execution_cli.rs::issue_269_cli_rejects_out_of_tree_absolute_symlink_ancestors_under_reserved_dirs": "issue_269_out_of_tree_absolute_symlink_ancestor_cli_poison_toolchain",
}
ISSUE_269_ADDITIONS_COUNT = 2
ISSUE_269_ADDITIONS_SHA256 = "2e17d1a648e708da94d514a198d5f8d65dc3a69cb0e3dc2ca88325ff23967635"
ISSUE_269_LIVE_IGNORED_COUNT = 30
ISSUE_269_LIVE_IGNORED_SHA256 = "d8ab4c4bcf02ee4937e467694552d3ac61bc74830ca729145b7616b5553b147c"
ISSUE_269_COMPLETE_COUNT = 2937
ISSUE_269_COMPLETE_SHA256 = "2b4f11a8bfbc40a3dd08a412a45c36737a82e6f96d32396bedd07cd8b76a8d54"

# Classified post-Issue-#269 regression controls for Sarah review observations
# [O-270-01] (progressive component-prefix canonicalization and divergent
# proper-prefix symlink inspection in inspect_ancestor_symlink closing
# multi-segment indirect boomerang symlink transit through Windows-reserved
# directories) and [O-268-01] (standalone unit verification that
# derive_default_build_output stays strictly lexical against real existing
# subdirectories in Cargo's unit-test working directory).
# Peeled prior to Issue #269 projection so every predecessor manifest, target
# count, and SHA-256 digest stays byte-identical while hash-pinning the complete
# live 40-target active (2,940) and 30-test Stage N2 ignored inventories across
# both Linux and Windows runners.
O270_O268_POLISH_ADDITIONS = {
    "lib.rs::output_path::tests::o270_01_multi_segment_indirect_boomerang_symlink_transit_fails_closed": "o270_01_multi_segment_indirect_boomerang_unit_transit",
    "main.rs::tests::derive_default_build_output_stays_lexical_ignoring_cwd_directories": "o268_01_derive_default_build_output_lexical_cwd_dir_unit",
    "tests/execution_cli.rs::o270_01_cli_rejects_multi_segment_indirect_boomerang_symlink_transit": "o270_01_multi_segment_indirect_boomerang_cli_poison_toolchain",
}
O270_O268_POLISH_ADDITIONS_COUNT = 3
O270_O268_POLISH_ADDITIONS_SHA256 = "c55cd935c3d6ac4fde9816760ff2832c1bd71d197a03e6c10f6b69686626ba4d"
O270_O268_POLISH_LIVE_IGNORED_COUNT = 30
O270_O268_POLISH_LIVE_IGNORED_SHA256 = "d8ab4c4bcf02ee4937e467694552d3ac61bc74830ca729145b7616b5553b147c"
O270_O268_POLISH_COMPLETE_COUNT = 2940
O270_O268_POLISH_COMPLETE_SHA256 = "bc7cca02082c7fbdd81651e6c493b622e3a8c25a8fe66a69fca9906790979d8d"
RETAINED_PRE_N1_CONFORMANCE = frozenset({
    "lib.rs::execution::machine::conformance::compare::tests::a_forged_projection_cannot_contradict_the_actual_primary_outcome",
    "lib.rs::execution::machine::conformance::compare::tests::fresh_selected_realms_preserve_one_identity_correspondence",
    "lib.rs::execution::machine::conformance::compare::tests::ordinary_complete_evidence_compares_equal",
    "lib.rs::execution::machine::conformance::compare::tests::two_truncated_views_and_a_comparison_budget_never_establish_equal",
    "lib.rs::execution::machine::conformance::compare::tests::valid_wrong_delivered_bool_is_different_from_the_independent_true_oracle",
    "lib.rs::execution::machine::conformance::tests::exhausted_observation_preserves_primary_execution",
    "lib.rs::execution::machine::conformance::tests::ordinary_capture_is_admitted_separately_and_repeat_is_read_only",
    "lib.rs::execution::machine::conformance::tests::selected_completion_census_preserves_real_delivery_and_repeat",
    "lib.rs::execution::machine::conformance::tests::selected_observation_exhaustion_never_reclassifies_a_fuel_stop",
})


def is_stage_n2a_addition(identity):
    return identity.startswith((
        "lib.rs::execution::native_v2::",
        "tests/execution_cli.rs::stage_n2a_",
    ))


def is_stage_n1_addition(identity):
    if identity.startswith((
        "lib.rs::execution::native::",
        "lib.rs::execution::machine::conformance::n1::",
        "lib.rs::execution::machine::fa8_fuel_tests::",
    )):
        return True
    return (
        identity.startswith((
            "lib.rs::execution::machine::conformance::tests::",
            "lib.rs::execution::machine::conformance::compare::tests::",
        ))
        and identity not in RETAINED_PRE_N1_CONFORMANCE
    )


targets = []
groups = []
ignored_groups = []
current = None
summaries = []
for line in Path(sys.argv[1]).read_text(encoding="utf-8").splitlines():
    # Also accepts decoded Actions job logs for independent evidence inspection.
    # Normalize Windows backslash separators in Cargo target headers so target
    # identities match identically across Linux and Windows test runners.
    line = re.sub(r"^\ufeff?\d{4}-\d\d-\d\dT\S+\s+", "", line)
    match = re.search(r"Running (?:unittests )?([^ ]+) \(", line)
    if match:
        targets.append(match[1].replace("\\", "/"))
    match = re.search(r"Doc-tests (\S+)", line)
    if match:
        targets.append("doctest:" + match[1])
    if re.fullmatch(r"running \d+ tests?", line):
        assert current is None, "overlapping test groups"
        current = []
    match = re.fullmatch(r"test (.+) \.\.\. (ok|FAILED|ignored)(?:.*)", line)
    if match:
        assert current is not None, "test outside group"
        test_name = re.sub(r" \(line \d+\)", "", match[1])
        if targets and targets[-1].startswith("doctest:"):
            # Normalize Windows backslash path separators in rustdoc doctest
            # names so SHA-256 test inventory digests and M2 doctest maps match.
            test_name = test_name.replace("\\", "/")
        current.append((test_name, match[2]))
    if line.startswith("test result:"):
        assert current is not None, "summary outside group"
        summary_match = re.search(
            r"ok\. (\d+) passed; 0 failed; (\d+) ignored; 0 measured; 0 filtered out;",
            line,
        )
        assert summary_match is not None, line
        passed = int(summary_match[1])
        ignored = int(summary_match[2])
        ok_group = [(name, outcome) for name, outcome in current if outcome == "ok"]
        ignored_group = [(name, outcome) for name, outcome in current if outcome == "ignored"]
        assert len(ok_group) + len(ignored_group) == len(current), "unexpected test outcome"
        assert passed == len(ok_group), "summary/passed count mismatch"
        assert ignored == len(ignored_group), "summary/ignored count mismatch"
        groups.append(ok_group)
        ignored_groups.append(ignored_group)
        summaries.append(passed)
        current = None

# Cargo stdout and stderr may be buffered independently. Their arrival timestamps
# do not define target ownership; Cargo's target and completed-group orders do.
assert current is None and len(targets) == len(groups) == len(ignored_groups), "incomplete Cargo profile"
actual = {}
stage_n1_ignored = set()
stage_n2a_ignored = set()
for target, group, ignored_group in zip(targets, groups, ignored_groups):
    if target not in {"lib.rs", "tests/execution_cli.rs"}:
        assert not ignored_group, f"unexpected ignored tests in {target}"
    for name, outcome in ignored_group:
        identity = target + "::" + name
        assert (
            identity not in actual
            and identity not in stage_n1_ignored
            and identity not in stage_n2a_ignored
        ), "duplicate identity: " + identity
        assert outcome == "ignored", identity + ": " + outcome
        if identity.startswith("lib.rs::execution::native::"):
            stage_n1_ignored.add(identity)
        elif identity.startswith((
            "lib.rs::execution::native_v2::",
            "tests/execution_cli.rs::stage_n2a_",
            "tests/execution_cli.rs::stage_n2b1_",
            "tests/execution_cli.rs::stage_n2b2a_",
            "tests/execution_cli.rs::stage_n2_cm4f_",
        )):
            stage_n2a_ignored.add(identity)
        else:
            raise AssertionError("unexpected ignored identity: " + identity)
    for name, outcome in group:
        identity = target + "::" + name
        assert (
            identity not in actual
            and identity not in stage_n1_ignored
            and identity not in stage_n2a_ignored
        ), "duplicate identity: " + identity
        assert outcome == "ok", identity + ": " + outcome
        actual[identity] = outcome

assert len(stage_n1_ignored) == STAGE_N1_IGNORED_COUNT, "unexpected Stage N1 ignored control count"
assert inventory_digest(stage_n1_ignored) == STAGE_N1_IGNORED_SHA256, "changed Stage N1 ignored control inventory"

# First verify and hash-pin the live post-[O-270-01]/[O-268-01] active and
# ignored test inventories across all 40 Cargo targets before peeling those 3
# controls to recover the exact Issue #269 inventory.
o270_o268_polish_complete_actual = dict(actual)
o270_o268_polish_live_ignored = set(stage_n2a_ignored)
assert len(O270_O268_POLISH_ADDITIONS) == O270_O268_POLISH_ADDITIONS_COUNT, "unexpected O-270-01/O-268-01 addition definition count"
assert inventory_digest(O270_O268_POLISH_ADDITIONS) == O270_O268_POLISH_ADDITIONS_SHA256, "changed O-270-01/O-268-01 addition inventory"
assert all(o270_o268_polish_complete_actual.get(identity) == "ok" for identity in O270_O268_POLISH_ADDITIONS), "missing or failing O-270-01/O-268-01 active control"
assert not (set(O270_O268_POLISH_ADDITIONS) & (stage_n1_ignored | o270_o268_polish_live_ignored)), "O-270-01/O-268-01 active and ignored inventories overlap"

assert len(o270_o268_polish_live_ignored) == ISSUE_269_LIVE_IGNORED_COUNT == O270_O268_POLISH_LIVE_IGNORED_COUNT, "unexpected live O-270-01/O-268-01 ignored control count"
assert inventory_digest(o270_o268_polish_live_ignored) == O270_O268_POLISH_LIVE_IGNORED_SHA256, "changed live O-270-01/O-268-01 ignored control inventory"

assert len(o270_o268_polish_complete_actual) == ISSUE_269_COMPLETE_COUNT + O270_O268_POLISH_ADDITIONS_COUNT == O270_O268_POLISH_COMPLETE_COUNT, "unexpected O-270-01/O-268-01 complete test count"
assert inventory_digest(o270_o268_polish_complete_actual) == O270_O268_POLISH_COMPLETE_SHA256, "changed O-270-01/O-268-01 complete test inventory"

actual = {
    identity: outcome
    for identity, outcome in o270_o268_polish_complete_actual.items()
    if identity not in O270_O268_POLISH_ADDITIONS
}
groups = [
    [(name, outcome) for name, outcome in group if target + "::" + name not in O270_O268_POLISH_ADDITIONS]
    for target, group in zip(targets, groups)
]

# Verify and hash-pin the post-Issue-#269 active and ignored test inventories
# across all 40 Cargo targets before peeling out-of-tree absolute symlink
# ancestor segment controls to recover the exact Issue #267 inventory.
issue_269_complete_actual = dict(actual)
issue_269_live_ignored = set(stage_n2a_ignored)
assert len(ISSUE_269_ADDITIONS) == ISSUE_269_ADDITIONS_COUNT, "unexpected Issue #269 addition definition count"
assert inventory_digest(ISSUE_269_ADDITIONS) == ISSUE_269_ADDITIONS_SHA256, "changed Issue #269 addition inventory"
assert all(issue_269_complete_actual.get(identity) == "ok" for identity in ISSUE_269_ADDITIONS), "missing or failing Issue #269 active control"
assert not (set(ISSUE_269_ADDITIONS) & (stage_n1_ignored | issue_269_live_ignored)), "Issue #269 active and ignored inventories overlap"

assert len(issue_269_live_ignored) == ISSUE_267_LIVE_IGNORED_COUNT == ISSUE_269_LIVE_IGNORED_COUNT, "unexpected live Issue #269 ignored control count"
assert inventory_digest(issue_269_live_ignored) == ISSUE_269_LIVE_IGNORED_SHA256, "changed live Issue #269 ignored control inventory"

assert len(issue_269_complete_actual) == ISSUE_267_COMPLETE_COUNT + ISSUE_269_ADDITIONS_COUNT == ISSUE_269_COMPLETE_COUNT, "unexpected Issue #269 complete test count"
assert inventory_digest(issue_269_complete_actual) == ISSUE_269_COMPLETE_SHA256, "changed Issue #269 complete test inventory"

actual = {
    identity: outcome
    for identity, outcome in issue_269_complete_actual.items()
    if identity not in ISSUE_269_ADDITIONS
}
groups = [
    [(name, outcome) for name, outcome in group if target + "::" + name not in ISSUE_269_ADDITIONS]
    for target, group in zip(targets, groups)
]

# First verify and hash-pin the live post-Issue-#267 active and ignored test
# inventories across all 40 Cargo targets before peeling ValidatedOutputPath and
# shared adversarial path matrix controls to recover the exact Issue #206 Phase
# 4 inventory.
issue_267_complete_actual = dict(actual)
issue_267_live_ignored = set(stage_n2a_ignored)
assert len(ISSUE_267_ADDITIONS) == ISSUE_267_ADDITIONS_COUNT, "unexpected Issue #267 addition definition count"
assert inventory_digest(ISSUE_267_ADDITIONS) == ISSUE_267_ADDITIONS_SHA256, "changed Issue #267 addition inventory"
assert all(issue_267_complete_actual.get(identity) == "ok" for identity in ISSUE_267_ADDITIONS), "missing or failing Issue #267 active control"
assert not (set(ISSUE_267_ADDITIONS) & (stage_n1_ignored | issue_267_live_ignored)), "Issue #267 active and ignored inventories overlap"

assert len(issue_267_live_ignored) == ISSUE_206_P4_LIVE_IGNORED_COUNT == ISSUE_267_LIVE_IGNORED_COUNT, "unexpected live Issue #267 ignored control count"
assert inventory_digest(issue_267_live_ignored) == ISSUE_267_LIVE_IGNORED_SHA256, "changed live Issue #267 ignored control inventory"

assert len(issue_267_complete_actual) == ISSUE_206_P4_COMPLETE_COUNT + ISSUE_267_ADDITIONS_COUNT == ISSUE_267_COMPLETE_COUNT, "unexpected Issue #267 complete test count"
assert inventory_digest(issue_267_complete_actual) == ISSUE_267_COMPLETE_SHA256, "changed Issue #267 complete test inventory"

actual = {
    identity: outcome
    for identity, outcome in issue_267_complete_actual.items()
    if identity not in ISSUE_267_ADDITIONS
}
groups = [
    [(name, outcome) for name, outcome in group if target + "::" + name not in ISSUE_267_ADDITIONS]
    for target, group in zip(targets, groups)
]

# First verify and hash-pin the live post-Issue-#206-Phase-4 (Target #3 Phase 4)
# active and ignored test inventories across all 40 Cargo targets before peeling
# bowfin.toml, deterministic STORED ZIP .tie, Board Tie pack/verify, Flash/SRAM
# budget ceiling, and Tier-1 qualification controls to recover the exact Issue
# #206 Phase 3 inventory.
issue_206_p4_complete_actual = dict(actual)
issue_206_p4_live_ignored = set(stage_n2a_ignored)
assert len(ISSUE_206_P4_ADDITIONS) == ISSUE_206_P4_ADDITIONS_COUNT, "unexpected Issue #206 Phase 4 addition definition count"
assert inventory_digest(ISSUE_206_P4_ADDITIONS) == ISSUE_206_P4_ADDITIONS_SHA256, "changed Issue #206 Phase 4 addition inventory"
assert all(issue_206_p4_complete_actual.get(identity) == "ok" for identity in ISSUE_206_P4_ADDITIONS), "missing or failing Issue #206 Phase 4 active control"
assert not (set(ISSUE_206_P4_ADDITIONS) & (stage_n1_ignored | issue_206_p4_live_ignored)), "Issue #206 Phase 4 active and ignored inventories overlap"

assert len(ISSUE_206_P4_IGNORED_ADDITIONS) == ISSUE_206_P4_IGNORED_ADDITIONS_COUNT, "unexpected Issue #206 Phase 4 ignored addition definition count"
assert inventory_digest(ISSUE_206_P4_IGNORED_ADDITIONS) == ISSUE_206_P4_IGNORED_ADDITIONS_SHA256, "changed Issue #206 Phase 4 ignored addition inventory"
assert set(ISSUE_206_P4_IGNORED_ADDITIONS) <= issue_206_p4_live_ignored, "missing Issue #206 Phase 4 ignored control"
assert len(issue_206_p4_live_ignored) == ISSUE_206_P3_LIVE_IGNORED_COUNT + ISSUE_206_P4_IGNORED_ADDITIONS_COUNT == ISSUE_206_P4_LIVE_IGNORED_COUNT, "unexpected live Issue #206 Phase 4 ignored control count"
assert inventory_digest(issue_206_p4_live_ignored) == ISSUE_206_P4_LIVE_IGNORED_SHA256, "changed live Issue #206 Phase 4 ignored control inventory"

assert len(issue_206_p4_complete_actual) == ISSUE_206_P3_COMPLETE_COUNT + ISSUE_206_P4_ADDITIONS_COUNT == ISSUE_206_P4_COMPLETE_COUNT, "unexpected Issue #206 Phase 4 complete test count"
assert inventory_digest(issue_206_p4_complete_actual) == ISSUE_206_P4_COMPLETE_SHA256, "changed Issue #206 Phase 4 complete test inventory"

actual = {
    identity: outcome
    for identity, outcome in issue_206_p4_complete_actual.items()
    if identity not in ISSUE_206_P4_ADDITIONS
}
groups = [
    [(name, outcome) for name, outcome in group if target + "::" + name not in ISSUE_206_P4_ADDITIONS]
    for target, group in zip(targets, groups)
]
ignored_groups = [
    [(name, outcome) for name, outcome in ig_group if target + "::" + name not in ISSUE_206_P4_IGNORED_ADDITIONS]
    for target, ig_group in zip(targets, ignored_groups)
]
stage_n2a_ignored = {
    identity
    for identity in issue_206_p4_live_ignored
    if identity not in ISSUE_206_P4_IGNORED_ADDITIONS
}
summaries = [len(group) for group in groups]

# Next verify and hash-pin the projected post-Issue-#206-Phase-3 (Target #3 Phase 3)
# active and ignored test inventories across all 40 Cargo targets before peeling
# pure-Rust SHA3-256, parameterized Cortex-M4F memory-map, and .bin / .uf2
# packaging and round-trip auditor controls to recover the exact Issue #206
# Phase 2 inventory.
issue_206_p3_complete_actual = dict(actual)
issue_206_p3_live_ignored = set(stage_n2a_ignored)
assert len(ISSUE_206_P3_ADDITIONS) == ISSUE_206_P3_ADDITIONS_COUNT, "unexpected Issue #206 Phase 3 addition definition count"
assert inventory_digest(ISSUE_206_P3_ADDITIONS) == ISSUE_206_P3_ADDITIONS_SHA256, "changed Issue #206 Phase 3 addition inventory"
assert all(issue_206_p3_complete_actual.get(identity) == "ok" for identity in ISSUE_206_P3_ADDITIONS), "missing or failing Issue #206 Phase 3 active control"
assert not (set(ISSUE_206_P3_ADDITIONS) & (stage_n1_ignored | issue_206_p3_live_ignored)), "Issue #206 Phase 3 active and ignored inventories overlap"

assert len(ISSUE_206_P3_IGNORED_ADDITIONS) == ISSUE_206_P3_IGNORED_ADDITIONS_COUNT, "unexpected Issue #206 Phase 3 ignored addition definition count"
assert inventory_digest(ISSUE_206_P3_IGNORED_ADDITIONS) == ISSUE_206_P3_IGNORED_ADDITIONS_SHA256, "changed Issue #206 Phase 3 ignored addition inventory"
assert set(ISSUE_206_P3_IGNORED_ADDITIONS) <= issue_206_p3_live_ignored, "missing Issue #206 Phase 3 ignored control"
assert len(issue_206_p3_live_ignored) == ISSUE_206_P2_LIVE_IGNORED_COUNT + ISSUE_206_P3_IGNORED_ADDITIONS_COUNT == ISSUE_206_P3_LIVE_IGNORED_COUNT, "unexpected live Issue #206 Phase 3 ignored control count"
assert inventory_digest(issue_206_p3_live_ignored) == ISSUE_206_P3_LIVE_IGNORED_SHA256, "changed live Issue #206 Phase 3 ignored control inventory"

assert len(issue_206_p3_complete_actual) == ISSUE_206_P2_COMPLETE_COUNT + ISSUE_206_P3_ADDITIONS_COUNT == ISSUE_206_P3_COMPLETE_COUNT, "unexpected Issue #206 Phase 3 complete test count"
assert inventory_digest(issue_206_p3_complete_actual) == ISSUE_206_P3_COMPLETE_SHA256, "changed Issue #206 Phase 3 complete test inventory"

actual = {
    identity: outcome
    for identity, outcome in issue_206_p3_complete_actual.items()
    if identity not in ISSUE_206_P3_ADDITIONS
}
groups = [
    [(name, outcome) for name, outcome in group if target + "::" + name not in ISSUE_206_P3_ADDITIONS]
    for target, group in zip(targets, groups)
]
ignored_groups = [
    [(name, outcome) for name, outcome in ig_group if target + "::" + name not in ISSUE_206_P3_IGNORED_ADDITIONS]
    for target, ig_group in zip(targets, ignored_groups)
]
stage_n2a_ignored = {
    identity
    for identity in issue_206_p3_live_ignored
    if identity not in ISSUE_206_P3_IGNORED_ADDITIONS
}
summaries = [len(group) for group in groups]

# Next verify and hash-pin the projected post-Issue-#206-Phase-2 (Target #3 Phase 2)
# active and ignored test inventories across all 40 Cargo targets before peeling
# freestanding Cortex-M4F cross-linking, 82 KB sensor-demo eviction, ARM ELF32
# auditor, and Layer-A QEMU 3-way parity controls to recover the exact Issue #206
# Phase 1 inventory.
issue_206_p2_complete_actual = dict(actual)
issue_206_p2_live_ignored = set(stage_n2a_ignored)
assert len(ISSUE_206_P2_ADDITIONS) == ISSUE_206_P2_ADDITIONS_COUNT, "unexpected Issue #206 Phase 2 addition definition count"
assert inventory_digest(ISSUE_206_P2_ADDITIONS) == ISSUE_206_P2_ADDITIONS_SHA256, "changed Issue #206 Phase 2 addition inventory"
assert all(issue_206_p2_complete_actual.get(identity) == "ok" for identity in ISSUE_206_P2_ADDITIONS), "missing or failing Issue #206 Phase 2 active control"
assert not (set(ISSUE_206_P2_ADDITIONS) & (stage_n1_ignored | issue_206_p2_live_ignored)), "Issue #206 Phase 2 active and ignored inventories overlap"

assert len(ISSUE_206_P2_IGNORED_ADDITIONS) == ISSUE_206_P2_IGNORED_ADDITIONS_COUNT, "unexpected Issue #206 Phase 2 ignored addition definition count"
assert inventory_digest(ISSUE_206_P2_IGNORED_ADDITIONS) == ISSUE_206_P2_IGNORED_ADDITIONS_SHA256, "changed Issue #206 Phase 2 ignored addition inventory"
assert set(ISSUE_206_P2_IGNORED_ADDITIONS) <= issue_206_p2_live_ignored, "missing Issue #206 Phase 2 ignored control"
assert len(issue_206_p2_live_ignored) == ISSUE_206_P1_LIVE_IGNORED_COUNT + ISSUE_206_P2_IGNORED_ADDITIONS_COUNT == ISSUE_206_P2_LIVE_IGNORED_COUNT, "unexpected live Issue #206 Phase 2 ignored control count"
assert inventory_digest(issue_206_p2_live_ignored) == ISSUE_206_P2_LIVE_IGNORED_SHA256, "changed live Issue #206 Phase 2 ignored control inventory"

assert len(issue_206_p2_complete_actual) == ISSUE_206_P1_COMPLETE_COUNT + ISSUE_206_P2_ADDITIONS_COUNT == ISSUE_206_P2_COMPLETE_COUNT, "unexpected Issue #206 Phase 2 complete test count"
assert inventory_digest(issue_206_p2_complete_actual) == ISSUE_206_P2_COMPLETE_SHA256, "changed Issue #206 Phase 2 complete test inventory"

actual = {
    identity: outcome
    for identity, outcome in issue_206_p2_complete_actual.items()
    if identity not in ISSUE_206_P2_ADDITIONS
}
groups = [
    [(name, outcome) for name, outcome in group if target + "::" + name not in ISSUE_206_P2_ADDITIONS]
    for target, group in zip(targets, groups)
]
ignored_groups = [
    [(name, outcome) for name, outcome in ig_group if target + "::" + name not in ISSUE_206_P2_IGNORED_ADDITIONS]
    for target, ig_group in zip(targets, ignored_groups)
]
stage_n2a_ignored = {
    identity
    for identity in issue_206_p2_live_ignored
    if identity not in ISSUE_206_P2_IGNORED_ADDITIONS
}
summaries = [len(group) for group in groups]

# Next verify and hash-pin the projected post-Issue-#206-Phase-1 (Target #3 Phase 1)
# active and ignored test inventories across all 40 Cargo targets before peeling
# Cortex-M4F offline emission, 32-bit pointer alignment, portable two-limb C17
# 128-bit range math, and freestanding fail-closed controls to recover the exact
# Issue #255 Phase 3 inventory.
issue_206_p1_complete_actual = dict(actual)
issue_206_p1_live_ignored = set(stage_n2a_ignored)
assert len(ISSUE_206_P1_ADDITIONS) == ISSUE_206_P1_ADDITIONS_COUNT, "unexpected Issue #206 Phase 1 addition definition count"
assert inventory_digest(ISSUE_206_P1_ADDITIONS) == ISSUE_206_P1_ADDITIONS_SHA256, "changed Issue #206 Phase 1 addition inventory"
assert all(issue_206_p1_complete_actual.get(identity) == "ok" for identity in ISSUE_206_P1_ADDITIONS), "missing or failing Issue #206 Phase 1 active control"
assert not (set(ISSUE_206_P1_ADDITIONS) & (stage_n1_ignored | issue_206_p1_live_ignored)), "Issue #206 Phase 1 active and ignored inventories overlap"

assert len(ISSUE_206_P1_IGNORED_ADDITIONS) == ISSUE_206_P1_IGNORED_ADDITIONS_COUNT, "unexpected Issue #206 Phase 1 ignored addition definition count"
assert inventory_digest(ISSUE_206_P1_IGNORED_ADDITIONS) == ISSUE_206_P1_IGNORED_ADDITIONS_SHA256, "changed Issue #206 Phase 1 ignored addition inventory"
assert set(ISSUE_206_P1_IGNORED_ADDITIONS) <= issue_206_p1_live_ignored, "missing Issue #206 Phase 1 ignored control"
assert len(issue_206_p1_live_ignored) == ISSUE_255_P3_LIVE_IGNORED_COUNT + ISSUE_206_P1_IGNORED_ADDITIONS_COUNT == ISSUE_206_P1_LIVE_IGNORED_COUNT, "unexpected live Issue #206 Phase 1 ignored control count"
assert inventory_digest(issue_206_p1_live_ignored) == ISSUE_206_P1_LIVE_IGNORED_SHA256, "changed live Issue #206 Phase 1 ignored control inventory"

assert len(issue_206_p1_complete_actual) == ISSUE_255_P3_COMPLETE_COUNT + ISSUE_206_P1_ADDITIONS_COUNT == ISSUE_206_P1_COMPLETE_COUNT, "unexpected Issue #206 Phase 1 complete test count"
assert inventory_digest(issue_206_p1_complete_actual) == ISSUE_206_P1_COMPLETE_SHA256, "changed Issue #206 Phase 1 complete test inventory"

actual = {
    identity: outcome
    for identity, outcome in issue_206_p1_complete_actual.items()
    if identity not in ISSUE_206_P1_ADDITIONS
}
groups = [
    [(name, outcome) for name, outcome in group if target + "::" + name not in ISSUE_206_P1_ADDITIONS]
    for target, group in zip(targets, groups)
]
ignored_groups = [
    [(name, outcome) for name, outcome in ig_group if target + "::" + name not in ISSUE_206_P1_IGNORED_ADDITIONS]
    for target, ig_group in zip(targets, ignored_groups)
]
stage_n2a_ignored = {
    identity
    for identity in issue_206_p1_live_ignored
    if identity not in ISSUE_206_P1_IGNORED_ADDITIONS
}
summaries = [len(group) for group in groups]

# Next verify and hash-pin the projected post-Issue-#255-Phase-3 active and ignored
# test inventories across all 40 Cargo targets before peeling Issue #255 Phase 3
# PE-COFF DLL linking, Export Directory audit, default output derivation, and
# Windows session controls to recover the exact Issue #255 Phase 2 inventory.
issue_255_p3_complete_actual = dict(actual)
issue_255_p3_live_ignored = set(stage_n2a_ignored)
assert len(ISSUE_255_P3_ADDITIONS) == ISSUE_255_P3_ADDITIONS_COUNT, "unexpected Issue #255 Phase 3 addition definition count"
assert inventory_digest(ISSUE_255_P3_ADDITIONS) == ISSUE_255_P3_ADDITIONS_SHA256, "changed Issue #255 Phase 3 addition inventory"
assert all(issue_255_p3_complete_actual.get(identity) == "ok" for identity in ISSUE_255_P3_ADDITIONS), "missing or failing Issue #255 Phase 3 active control"
assert not (set(ISSUE_255_P3_ADDITIONS) & (stage_n1_ignored | issue_255_p3_live_ignored)), "Issue #255 Phase 3 active and ignored inventories overlap"

assert len(issue_255_p3_live_ignored) == ISSUE_255_P2_LIVE_IGNORED_COUNT == ISSUE_255_P3_LIVE_IGNORED_COUNT, "unexpected live Issue #255 Phase 3 ignored control count"
assert inventory_digest(issue_255_p3_live_ignored) == ISSUE_255_P3_LIVE_IGNORED_SHA256, "changed live Issue #255 Phase 3 ignored control inventory"

assert len(issue_255_p3_complete_actual) == ISSUE_255_P2_COMPLETE_COUNT + ISSUE_255_P3_ADDITIONS_COUNT == ISSUE_255_P3_COMPLETE_COUNT, "unexpected Issue #255 Phase 3 complete test count"
assert inventory_digest(issue_255_p3_complete_actual) == ISSUE_255_P3_COMPLETE_SHA256, "changed Issue #255 Phase 3 complete test inventory"

actual = {
    identity: outcome
    for identity, outcome in issue_255_p3_complete_actual.items()
    if identity not in ISSUE_255_P3_ADDITIONS
}
groups = [
    [(name, outcome) for name, outcome in group if target + "::" + name not in ISSUE_255_P3_ADDITIONS]
    for target, group in zip(targets, groups)
]
summaries = [len(group) for group in groups]

# Next verify and hash-pin the projected post-Issue-#255-Phase-2 active and ignored
# test inventories across all 40 Cargo targets before peeling Issue #255 Phase 2
# PE-COFF executable linking, toolchain authenticity, binary audit, and CLI
# target controls to recover the exact Issue #255 Phase 1 baseline inventory.
issue_255_p2_complete_actual = dict(actual)
issue_255_p2_live_ignored = set(stage_n2a_ignored)
assert len(ISSUE_255_P2_ADDITIONS) == ISSUE_255_P2_ADDITIONS_COUNT, "unexpected Issue #255 Phase 2 addition definition count"
assert inventory_digest(ISSUE_255_P2_ADDITIONS) == ISSUE_255_P2_ADDITIONS_SHA256, "changed Issue #255 Phase 2 addition inventory"
assert all(issue_255_p2_complete_actual.get(identity) == "ok" for identity in ISSUE_255_P2_ADDITIONS), "missing or failing Issue #255 Phase 2 active control"
assert not (set(ISSUE_255_P2_ADDITIONS) & (stage_n1_ignored | issue_255_p2_live_ignored)), "Issue #255 Phase 2 active and ignored inventories overlap"

assert len(issue_255_p2_live_ignored) == ISSUE_255_P1_LIVE_IGNORED_COUNT == ISSUE_255_P2_LIVE_IGNORED_COUNT, "unexpected live Issue #255 Phase 2 ignored control count"
assert inventory_digest(issue_255_p2_live_ignored) == ISSUE_255_P2_LIVE_IGNORED_SHA256, "changed live Issue #255 Phase 2 ignored control inventory"

assert len(issue_255_p2_complete_actual) == ISSUE_255_P1_COMPLETE_COUNT + ISSUE_255_P2_ADDITIONS_COUNT == ISSUE_255_P2_COMPLETE_COUNT, "unexpected Issue #255 Phase 2 complete test count"
assert inventory_digest(issue_255_p2_complete_actual) == ISSUE_255_P2_COMPLETE_SHA256, "changed Issue #255 Phase 2 complete test inventory"

actual = {
    identity: outcome
    for identity, outcome in issue_255_p2_complete_actual.items()
    if identity not in ISSUE_255_P2_ADDITIONS
}
groups = [
    [(name, outcome) for name, outcome in group if target + "::" + name not in ISSUE_255_P2_ADDITIONS]
    for target, group in zip(targets, groups)
]
summaries = [len(group) for group in groups]

# Next verify and hash-pin the projected post-Issue-#255-Phase-1 active and
# ignored test inventories across all 40 Cargo targets before peeling Issue #255
# Phase 1 NativeTarget and Win64 offline/COFF controls to recover the exact
# Issue #228 baseline inventory.
issue_255_p1_complete_actual = dict(actual)
issue_255_p1_live_ignored = set(stage_n2a_ignored)
assert len(ISSUE_255_P1_ADDITIONS) == ISSUE_255_P1_ADDITIONS_COUNT, "unexpected Issue #255 Phase 1 addition definition count"
assert inventory_digest(ISSUE_255_P1_ADDITIONS) == ISSUE_255_P1_ADDITIONS_SHA256, "changed Issue #255 Phase 1 addition inventory"
assert all(issue_255_p1_complete_actual.get(identity) == "ok" for identity in ISSUE_255_P1_ADDITIONS), "missing or failing Issue #255 Phase 1 active control"
assert not (set(ISSUE_255_P1_ADDITIONS) & (stage_n1_ignored | issue_255_p1_live_ignored)), "Issue #255 Phase 1 active and ignored inventories overlap"

assert len(ISSUE_255_P1_IGNORED_ADDITIONS) == ISSUE_255_P1_IGNORED_ADDITIONS_COUNT, "unexpected Issue #255 Phase 1 ignored addition definition count"
assert inventory_digest(ISSUE_255_P1_IGNORED_ADDITIONS) == ISSUE_255_P1_IGNORED_ADDITIONS_SHA256, "changed Issue #255 Phase 1 ignored addition inventory"
assert set(ISSUE_255_P1_IGNORED_ADDITIONS) <= issue_255_p1_live_ignored, "missing Issue #255 Phase 1 ignored control"
assert len(issue_255_p1_live_ignored) == ISSUE_228_LIVE_IGNORED_COUNT + ISSUE_255_P1_IGNORED_ADDITIONS_COUNT == ISSUE_255_P1_LIVE_IGNORED_COUNT, "unexpected live Issue #255 Phase 1 ignored control count"
assert inventory_digest(issue_255_p1_live_ignored) == ISSUE_255_P1_LIVE_IGNORED_SHA256, "changed live Issue #255 Phase 1 ignored control inventory"

assert len(issue_255_p1_complete_actual) == ISSUE_228_COMPLETE_COUNT + ISSUE_255_P1_ADDITIONS_COUNT == ISSUE_255_P1_COMPLETE_COUNT, "unexpected Issue #255 Phase 1 complete test count"
assert inventory_digest(issue_255_p1_complete_actual) == ISSUE_255_P1_COMPLETE_SHA256, "changed Issue #255 Phase 1 complete test inventory"

actual = {
    identity: outcome
    for identity, outcome in issue_255_p1_complete_actual.items()
    if identity not in ISSUE_255_P1_ADDITIONS
}
groups = [
    [(name, outcome) for name, outcome in group if target + "::" + name not in ISSUE_255_P1_ADDITIONS]
    for target, group in zip(targets, groups)
]
ignored_groups = [
    [(name, outcome) for name, outcome in ig_group if target + "::" + name not in ISSUE_255_P1_IGNORED_ADDITIONS]
    for target, ig_group in zip(targets, ignored_groups)
]
stage_n2a_ignored = {
    identity
    for identity in issue_255_p1_live_ignored
    if identity not in ISSUE_255_P1_IGNORED_ADDITIONS
}
summaries = [len(group) for group in groups]

# Next verify and hash-pin the projected post-Issue-#228 active and ignored test
# inventories across all 40 Cargo targets (including integration test target
# tests/frontend_fuzz.rs) before peeling Issue #228's active controls, Tier 2
# ignored differential fuzzer control, and new target to recover the exact
# 39-target Issues #233/#234 baseline inventory.
issue_228_complete_actual = dict(actual)
issue_228_live_ignored = set(stage_n2a_ignored)
issue_228_targets = list(targets)
assert ISSUE_228_NEW_TARGET in issue_228_targets, "missing Issue #228 integration target tests/frontend_fuzz.rs"
assert len(issue_228_targets) == len(set(issue_228_targets)) == ISSUE_228_EXPECTED_TARGETS, "unexpected live post-Issue-#228 Cargo target count"
assert {
    identity
    for identity in issue_228_complete_actual
    if identity.startswith(ISSUE_228_NEW_TARGET + "::")
} == {
    identity
    for identity in ISSUE_228_ADDITIONS
    if identity.startswith(ISSUE_228_NEW_TARGET + "::")
}, "unclassified or missing test identity in tests/frontend_fuzz.rs"
assert len(ISSUE_228_ADDITIONS) == ISSUE_228_ADDITIONS_COUNT, "unexpected Issue #228 addition definition count"
assert inventory_digest(ISSUE_228_ADDITIONS) == ISSUE_228_ADDITIONS_SHA256, "changed Issue #228 addition inventory"
assert all(issue_228_complete_actual.get(identity) == "ok" for identity in ISSUE_228_ADDITIONS), "missing or failing Issue #228 active control"
assert not (set(ISSUE_228_ADDITIONS) & (stage_n1_ignored | issue_228_live_ignored)), "Issue #228 active and ignored inventories overlap"

assert len(ISSUE_228_IGNORED_ADDITIONS) == ISSUE_228_IGNORED_ADDITIONS_COUNT, "unexpected Issue #228 ignored addition definition count"
assert inventory_digest(ISSUE_228_IGNORED_ADDITIONS) == ISSUE_228_IGNORED_ADDITIONS_SHA256, "changed Issue #228 ignored addition inventory"
assert set(ISSUE_228_IGNORED_ADDITIONS) <= issue_228_live_ignored, "missing Issue #228 Tier 2 ignored control"
assert len(issue_228_live_ignored) == ISSUE_226_LIVE_IGNORED_COUNT + ISSUE_228_IGNORED_ADDITIONS_COUNT == ISSUE_228_LIVE_IGNORED_COUNT, "unexpected live Issue #228 ignored control count"
assert inventory_digest(issue_228_live_ignored) == ISSUE_228_LIVE_IGNORED_SHA256, "changed live Issue #228 ignored control inventory"

assert len(issue_228_complete_actual) == ISSUE_233_234_COMPLETE_COUNT + ISSUE_228_ADDITIONS_COUNT == ISSUE_228_COMPLETE_COUNT, "unexpected Issue #228 complete test count"
assert inventory_digest(issue_228_complete_actual) == ISSUE_228_COMPLETE_SHA256, "changed Issue #228 complete test inventory"

actual = {
    identity: outcome
    for identity, outcome in issue_228_complete_actual.items()
    if identity not in ISSUE_228_ADDITIONS
}
projected_228_targets = []
projected_228_groups = []
projected_228_ignored_groups = []
for target, group, ig_group in zip(targets, groups, ignored_groups):
    if target == ISSUE_228_NEW_TARGET:
        assert not ig_group, "unexpected ignored test in tests/frontend_fuzz.rs"
        continue
    projected_228_targets.append(target)
    projected_228_groups.append([
        (name, outcome)
        for name, outcome in group
        if target + "::" + name not in ISSUE_228_ADDITIONS
    ])
    projected_228_ignored_groups.append([
        (name, outcome)
        for name, outcome in ig_group
        if target + "::" + name not in ISSUE_228_IGNORED_ADDITIONS
    ])
targets = projected_228_targets
groups = projected_228_groups
ignored_groups = projected_228_ignored_groups
stage_n2a_ignored = {
    identity
    for identity in issue_228_live_ignored
    if identity not in ISSUE_228_IGNORED_ADDITIONS
}
summaries = [len(group) for group in groups]

# Verify and hash-pin the projected post-Issues-#233/#234 active test
# inventory across all 39 Cargo targets before projecting out the classified
# parser-depth-cap and zero-backtick diagnostic controls to recover the exact
# Issue #226 baseline inventory.
issue_233_234_complete_actual = dict(actual)
assert len(ISSUE_233_234_ADDITIONS) == ISSUE_233_234_ADDITIONS_COUNT, "unexpected Issues #233/#234 addition definition count"
assert inventory_digest(ISSUE_233_234_ADDITIONS) == ISSUE_233_234_ADDITIONS_SHA256, "changed Issues #233/#234 addition inventory"
assert all(issue_233_234_complete_actual.get(identity) == "ok" for identity in ISSUE_233_234_ADDITIONS), "missing or failing Issues #233/#234 active control"
assert not (set(ISSUE_233_234_ADDITIONS) & (stage_n1_ignored | stage_n2a_ignored)), "Issues #233/#234 active and ignored inventories overlap"
assert len(issue_233_234_complete_actual) == ISSUE_226_COMPLETE_COUNT + ISSUE_233_234_ADDITIONS_COUNT == ISSUE_233_234_COMPLETE_COUNT, "unexpected Issues #233/#234 complete test count"
assert inventory_digest(issue_233_234_complete_actual) == ISSUE_233_234_COMPLETE_SHA256, "changed Issues #233/#234 complete test inventory"

actual = {
    identity: outcome
    for identity, outcome in issue_233_234_complete_actual.items()
    if identity not in ISSUE_233_234_ADDITIONS
}
groups = [
    [(name, outcome) for name, outcome in group if target + "::" + name not in ISSUE_233_234_ADDITIONS]
    for target, group in zip(targets, groups)
]
summaries = [len(group) for group in groups]

# Verify and hash-pin the projected post-Issue-#226 active and ignored test
# inventories across all 39 Cargo targets before projecting out the classified
# coverage-audit and dark-path regression controls to recover the exact
# Issue #186b baseline inventory.
issue_226_complete_actual = dict(actual)
issue_226_live_ignored = set(stage_n2a_ignored)
assert len(ISSUE_226_ADDITIONS) == ISSUE_226_ADDITIONS_COUNT, "unexpected Issue #226 addition definition count"
assert inventory_digest(ISSUE_226_ADDITIONS) == ISSUE_226_ADDITIONS_SHA256, "changed Issue #226 addition inventory"
assert all(issue_226_complete_actual.get(identity) == "ok" for identity in ISSUE_226_ADDITIONS), "missing or failing Issue #226 active control"
assert not (set(ISSUE_226_ADDITIONS) & (stage_n1_ignored | issue_226_live_ignored)), "Issue #226 active and ignored inventories overlap"

assert len(ISSUE_226_IGNORED_ADDITIONS) == ISSUE_226_IGNORED_ADDITIONS_COUNT, "unexpected Issue #226 ignored addition definition count"
assert inventory_digest(ISSUE_226_IGNORED_ADDITIONS) == ISSUE_226_IGNORED_ADDITIONS_SHA256, "changed Issue #226 ignored addition inventory"
assert set(ISSUE_226_IGNORED_ADDITIONS) <= issue_226_live_ignored, "missing Issue #226 ignored control"
assert len(issue_226_live_ignored) == ISSUE_186B_LIVE_IGNORED_COUNT + ISSUE_226_IGNORED_ADDITIONS_COUNT == ISSUE_226_LIVE_IGNORED_COUNT, "unexpected live Issue #226 ignored control count"
assert inventory_digest(issue_226_live_ignored) == ISSUE_226_LIVE_IGNORED_SHA256, "changed live Issue #226 ignored control inventory"

assert len(issue_226_complete_actual) == ISSUE_186B_COMPLETE_COUNT + ISSUE_226_ADDITIONS_COUNT == ISSUE_226_COMPLETE_COUNT, "unexpected Issue #226 complete test count"
assert inventory_digest(issue_226_complete_actual) == ISSUE_226_COMPLETE_SHA256, "changed Issue #226 complete test inventory"

actual = {
    identity: outcome
    for identity, outcome in issue_226_complete_actual.items()
    if identity not in ISSUE_226_ADDITIONS
}
groups = [
    [(name, outcome) for name, outcome in group if target + "::" + name not in ISSUE_226_ADDITIONS]
    for target, group in zip(targets, groups)
]
ignored_groups = [
    [(name, outcome) for name, outcome in ig_group if target + "::" + name not in ISSUE_226_IGNORED_ADDITIONS]
    for target, ig_group in zip(targets, ignored_groups)
]
stage_n2a_ignored = {
    identity
    for identity in issue_226_live_ignored
    if identity not in ISSUE_226_IGNORED_ADDITIONS
}
summaries = [len(group) for group in groups]

# Verify and hash-pin the projected post-Issue-#186b active and ignored test
# inventories across all 39 Cargo targets before projecting out the classified
# LSEC Part A and record-destructuring controls to recover the exact Issue #222
# baseline inventory.
issue_186b_complete_actual = dict(actual)
issue_186b_live_ignored = set(stage_n2a_ignored)
assert len(ISSUE_186B_ADDITIONS) == ISSUE_186B_ADDITIONS_COUNT, "unexpected Issue #186b addition definition count"
assert inventory_digest(ISSUE_186B_ADDITIONS) == ISSUE_186B_ADDITIONS_SHA256, "changed Issue #186b addition inventory"
assert all(issue_186b_complete_actual.get(identity) == "ok" for identity in ISSUE_186B_ADDITIONS), "missing or failing Issue #186b active control"
assert not (set(ISSUE_186B_ADDITIONS) & (stage_n1_ignored | issue_186b_live_ignored)), "Issue #186b active and ignored inventories overlap"

assert len(ISSUE_186B_IGNORED_ADDITIONS) == ISSUE_186B_IGNORED_ADDITIONS_COUNT, "unexpected Issue #186b ignored addition definition count"
assert inventory_digest(ISSUE_186B_IGNORED_ADDITIONS) == ISSUE_186B_IGNORED_ADDITIONS_SHA256, "changed Issue #186b ignored addition inventory"
assert set(ISSUE_186B_IGNORED_ADDITIONS) <= issue_186b_live_ignored, "missing Issue #186b ignored control"
assert len(issue_186b_live_ignored) == ISSUE_186A_LIVE_IGNORED_COUNT + ISSUE_186B_IGNORED_ADDITIONS_COUNT == ISSUE_186B_LIVE_IGNORED_COUNT, "unexpected live Issue #186b ignored control count"
assert inventory_digest(issue_186b_live_ignored) == ISSUE_186B_LIVE_IGNORED_SHA256, "changed live Issue #186b ignored control inventory"

assert len(issue_186b_complete_actual) == ISSUE_222_COMPLETE_COUNT + ISSUE_186B_ADDITIONS_COUNT == ISSUE_186B_COMPLETE_COUNT, "unexpected Issue #186b complete test count"
assert inventory_digest(issue_186b_complete_actual) == ISSUE_186B_COMPLETE_SHA256, "changed Issue #186b complete test inventory"

actual = {
    identity: outcome
    for identity, outcome in issue_186b_complete_actual.items()
    if identity not in ISSUE_186B_ADDITIONS
}
groups = [
    [(name, outcome) for name, outcome in group if target + "::" + name not in ISSUE_186B_ADDITIONS]
    for target, group in zip(targets, groups)
]
ignored_groups = [
    [(name, outcome) for name, outcome in ig_group if target + "::" + name not in ISSUE_186B_IGNORED_ADDITIONS]
    for target, ig_group in zip(targets, ignored_groups)
]
stage_n2a_ignored = {
    identity
    for identity in issue_186b_live_ignored
    if identity not in ISSUE_186B_IGNORED_ADDITIONS
}
summaries = [len(group) for group in groups]

# Verify and hash-pin the projected post-Issue-#222 active test inventory
# across all 39 Cargo targets before projecting out the classified CLI
# Stage N2B-2 wording regression control to recover the exact Issue #219
# baseline inventory.
issue_222_complete_actual = dict(actual)
assert len(ISSUE_222_ADDITIONS) == ISSUE_222_ADDITIONS_COUNT, "unexpected Issue #222 addition definition count"
assert inventory_digest(ISSUE_222_ADDITIONS) == ISSUE_222_ADDITIONS_SHA256, "changed Issue #222 addition inventory"
assert all(issue_222_complete_actual.get(identity) == "ok" for identity in ISSUE_222_ADDITIONS), "missing or failing Issue #222 active control"
assert not (set(ISSUE_222_ADDITIONS) & (stage_n1_ignored | stage_n2a_ignored)), "Issue #222 active and ignored inventories overlap"
assert len(issue_222_complete_actual) == ISSUE_219_COMPLETE_COUNT + ISSUE_222_ADDITIONS_COUNT == ISSUE_222_COMPLETE_COUNT, "unexpected Issue #222 complete test count"
assert inventory_digest(issue_222_complete_actual) == ISSUE_222_COMPLETE_SHA256, "changed Issue #222 complete test inventory"
actual = {
    identity: outcome
    for identity, outcome in issue_222_complete_actual.items()
    if identity not in ISSUE_222_ADDITIONS
}
groups = [
    [(name, outcome) for name, outcome in group if target + "::" + name not in ISSUE_222_ADDITIONS]
    for target, group in zip(targets, groups)
]
summaries = [len(group) for group in groups]

# Verify and hash-pin the projected post-Issue-#219 active test inventory
# across all 39 Cargo targets before projecting out the classified CLI
# help-profiles and Usage-normalization regression control to recover the exact
# Issue #186a baseline inventory.
issue_219_complete_actual = dict(actual)
assert len(ISSUE_219_ADDITIONS) == ISSUE_219_ADDITIONS_COUNT, "unexpected Issue #219 addition definition count"
assert inventory_digest(ISSUE_219_ADDITIONS) == ISSUE_219_ADDITIONS_SHA256, "changed Issue #219 addition inventory"
assert all(issue_219_complete_actual.get(identity) == "ok" for identity in ISSUE_219_ADDITIONS), "missing or failing Issue #219 active control"
assert not (set(ISSUE_219_ADDITIONS) & (stage_n1_ignored | stage_n2a_ignored)), "Issue #219 active and ignored inventories overlap"
assert len(issue_219_complete_actual) == ISSUE_186A_COMPLETE_COUNT + ISSUE_219_ADDITIONS_COUNT == ISSUE_219_COMPLETE_COUNT, "unexpected Issue #219 complete test count"
assert inventory_digest(issue_219_complete_actual) == ISSUE_219_COMPLETE_SHA256, "changed Issue #219 complete test inventory"
actual = {
    identity: outcome
    for identity, outcome in issue_219_complete_actual.items()
    if identity not in ISSUE_219_ADDITIONS
}
groups = [
    [(name, outcome) for name, outcome in group if target + "::" + name not in ISSUE_219_ADDITIONS]
    for target, group in zip(targets, groups)
]
summaries = [len(group) for group in groups]

# Verify and hash-pin the projected post-Issue-#186a active and ignored test
# inventories across all 39 Cargo targets before projecting back to Stage N2B-2b.
issue_186a_complete_actual = dict(actual)
issue_186a_live_ignored = set(stage_n2a_ignored)
assert len(ISSUE_186A_ADDITIONS) == ISSUE_186A_ADDITIONS_COUNT, "unexpected Issue #186a addition definition count"
assert inventory_digest(ISSUE_186A_ADDITIONS) == ISSUE_186A_ADDITIONS_SHA256, "changed Issue #186a addition inventory"
assert all(issue_186a_complete_actual.get(identity) == "ok" for identity in ISSUE_186A_ADDITIONS), "missing or failing Issue #186a active control"
assert not (set(ISSUE_186A_ADDITIONS) & (stage_n1_ignored | issue_186a_live_ignored)), "Issue #186a active and ignored inventories overlap"

assert len(ISSUE_186A_IGNORED_ADDITIONS) == ISSUE_186A_IGNORED_ADDITIONS_COUNT, "unexpected Issue #186a ignored addition definition count"
assert inventory_digest(ISSUE_186A_IGNORED_ADDITIONS) == ISSUE_186A_IGNORED_ADDITIONS_SHA256, "changed Issue #186a ignored addition inventory"
assert set(ISSUE_186A_IGNORED_ADDITIONS) <= issue_186a_live_ignored, "missing Issue #186a ignored control"
assert len(issue_186a_live_ignored) == STAGE_N2B2B_LIVE_IGNORED_COUNT + ISSUE_186A_IGNORED_ADDITIONS_COUNT == ISSUE_186A_LIVE_IGNORED_COUNT, "unexpected live Issue #186a ignored control count"
assert inventory_digest(issue_186a_live_ignored) == ISSUE_186A_LIVE_IGNORED_SHA256, "changed live Issue #186a ignored control inventory"

assert len(issue_186a_complete_actual) == STAGE_N2B2B_COMPLETE_COUNT + ISSUE_186A_ADDITIONS_COUNT == ISSUE_186A_COMPLETE_COUNT, "unexpected Issue #186a complete test count"
assert inventory_digest(issue_186a_complete_actual) == ISSUE_186A_COMPLETE_SHA256, "changed Issue #186a complete test inventory"

actual = {
    identity: outcome
    for identity, outcome in issue_186a_complete_actual.items()
    if identity not in ISSUE_186A_ADDITIONS
}
groups = [
    [(name, outcome) for name, outcome in group if target + "::" + name not in ISSUE_186A_ADDITIONS]
    for target, group in zip(targets, groups)
]
ignored_groups = [
    [(name, outcome) for name, outcome in ig_group if target + "::" + name not in ISSUE_186A_IGNORED_ADDITIONS]
    for target, ig_group in zip(targets, ignored_groups)
]
stage_n2a_ignored = {
    identity
    for identity in issue_186a_live_ignored
    if identity not in ISSUE_186A_IGNORED_ADDITIONS
}
summaries = [len(group) for group in groups]

# Verify and hash-pin the projected post-Stage-N2B-2b active and ignored test
# inventories across all 39 Cargo targets before projecting back to Issue #207.
stage_n2b2b_complete_actual = dict(actual)
stage_n2b2b_live_ignored = set(stage_n2a_ignored)
assert len(STAGE_N2B2B_ADDITIONS) == STAGE_N2B2B_ADDITIONS_COUNT, "unexpected Stage N2B-2b addition definition count"
assert inventory_digest(STAGE_N2B2B_ADDITIONS) == STAGE_N2B2B_ADDITIONS_SHA256, "changed Stage N2B-2b addition inventory"
assert all(stage_n2b2b_complete_actual.get(identity) == "ok" for identity in STAGE_N2B2B_ADDITIONS), "missing or failing Stage N2B-2b active control"
assert not (set(STAGE_N2B2B_ADDITIONS) & (stage_n1_ignored | stage_n2b2b_live_ignored)), "Stage N2B-2b active and ignored inventories overlap"

assert len(STAGE_N2B2B_IGNORED_ADDITIONS) == STAGE_N2B2B_IGNORED_ADDITIONS_COUNT, "unexpected Stage N2B-2b ignored addition definition count"
assert inventory_digest(STAGE_N2B2B_IGNORED_ADDITIONS) == STAGE_N2B2B_IGNORED_ADDITIONS_SHA256, "changed Stage N2B-2b ignored addition inventory"
assert set(STAGE_N2B2B_IGNORED_ADDITIONS) <= stage_n2b2b_live_ignored, "missing Stage N2B-2b ignored control"
assert len(stage_n2b2b_live_ignored) == STAGE_N2B2A_LIVE_IGNORED_COUNT + STAGE_N2B2B_IGNORED_ADDITIONS_COUNT == STAGE_N2B2B_LIVE_IGNORED_COUNT, "unexpected live Stage N2B-2b ignored control count"
assert inventory_digest(stage_n2b2b_live_ignored) == STAGE_N2B2B_LIVE_IGNORED_SHA256, "changed live Stage N2B-2b ignored control inventory"

assert len(stage_n2b2b_complete_actual) == ISSUE_207_COMPLETE_COUNT + STAGE_N2B2B_ADDITIONS_COUNT == STAGE_N2B2B_COMPLETE_COUNT, "unexpected Stage N2B-2b complete test count"
assert inventory_digest(stage_n2b2b_complete_actual) == STAGE_N2B2B_COMPLETE_SHA256, "changed Stage N2B-2b complete test inventory"

actual = {
    identity: outcome
    for identity, outcome in stage_n2b2b_complete_actual.items()
    if identity not in STAGE_N2B2B_ADDITIONS
}
groups = [
    [(name, outcome) for name, outcome in group if target + "::" + name not in STAGE_N2B2B_ADDITIONS]
    for target, group in zip(targets, groups)
]
ignored_groups = [
    [(name, outcome) for name, outcome in ig_group if target + "::" + name not in STAGE_N2B2B_IGNORED_ADDITIONS]
    for target, ig_group in zip(targets, ignored_groups)
]
stage_n2a_ignored = {
    identity
    for identity in stage_n2b2b_live_ignored
    if identity not in STAGE_N2B2B_IGNORED_ADDITIONS
}
summaries = [len(group) for group in groups]

# First verify and hash-pin the live post-Issue-#207 active test inventory
# across all 39 Cargo targets before projecting out the three classified CLI
# welcome/help regression controls to recover the exact Stage N2B-2a inventory.
issue_207_complete_actual = dict(actual)
assert len(ISSUE_207_ADDITIONS) == ISSUE_207_ADDITIONS_COUNT, "unexpected Issue #207 addition definition count"
assert inventory_digest(ISSUE_207_ADDITIONS) == ISSUE_207_ADDITIONS_SHA256, "changed Issue #207 addition inventory"
assert all(issue_207_complete_actual.get(identity) == "ok" for identity in ISSUE_207_ADDITIONS), "missing or failing Issue #207 active control"
assert not (set(ISSUE_207_ADDITIONS) & (stage_n1_ignored | stage_n2a_ignored)), "Issue #207 active and ignored inventories overlap"
assert len(issue_207_complete_actual) == STAGE_N2B2A_COMPLETE_COUNT + ISSUE_207_ADDITIONS_COUNT == ISSUE_207_COMPLETE_COUNT, "unexpected Issue #207 complete test count"
assert inventory_digest(issue_207_complete_actual) == ISSUE_207_COMPLETE_SHA256, "changed Issue #207 complete test inventory"
actual = {
    identity: outcome
    for identity, outcome in issue_207_complete_actual.items()
    if identity not in ISSUE_207_ADDITIONS
}
groups = [
    [(name, outcome) for name, outcome in group if target + "::" + name not in ISSUE_207_ADDITIONS]
    for target, group in zip(targets, groups)
]
summaries = [len(group) for group in groups]

# Verify and hash-pin the projected post-Stage-N2B-2a active and ignored test
# inventories across all 39 Cargo targets before projecting back to Stage N2B-1.
stage_n2b2a_complete_actual = dict(actual)
stage_n2b2a_live_ignored = set(stage_n2a_ignored)
assert len(STAGE_N2B2A_ADDITIONS) == STAGE_N2B2A_ADDITIONS_COUNT, "unexpected Stage N2B-2a addition definition count"
assert inventory_digest(STAGE_N2B2A_ADDITIONS) == STAGE_N2B2A_ADDITIONS_SHA256, "changed Stage N2B-2a addition inventory"
assert all(stage_n2b2a_complete_actual.get(identity) == "ok" for identity in STAGE_N2B2A_ADDITIONS), "missing or failing Stage N2B-2a active control"
assert not (set(STAGE_N2B2A_ADDITIONS) & (stage_n1_ignored | stage_n2b2a_live_ignored)), "Stage N2B-2a active and ignored inventories overlap"

assert len(STAGE_N2B2A_IGNORED_ADDITIONS) == STAGE_N2B2A_IGNORED_ADDITIONS_COUNT, "unexpected Stage N2B-2a ignored addition definition count"
assert inventory_digest(STAGE_N2B2A_IGNORED_ADDITIONS) == STAGE_N2B2A_IGNORED_ADDITIONS_SHA256, "changed Stage N2B-2a ignored addition inventory"
assert set(STAGE_N2B2A_IGNORED_ADDITIONS) <= stage_n2b2a_live_ignored, "missing Stage N2B-2a ignored control"
assert len(stage_n2b2a_live_ignored) == STAGE_N2B1_LIVE_IGNORED_COUNT + STAGE_N2B2A_IGNORED_ADDITIONS_COUNT == STAGE_N2B2A_LIVE_IGNORED_COUNT, "unexpected live Stage N2B-2a ignored control count"
assert inventory_digest(stage_n2b2a_live_ignored) == STAGE_N2B2A_LIVE_IGNORED_SHA256, "changed live Stage N2B-2a ignored control inventory"

stage_n2b2a_inverse = {current: legacy for legacy, current in STAGE_N2B2A_IDENTITY_MIGRATIONS.items()}
assert len(stage_n2b2a_inverse) == len(STAGE_N2B2A_IDENTITY_MIGRATIONS) == STAGE_N2B2A_MIGRATIONS_COUNT, "non-injective Stage N2B-2a identity migration map"
assert inventory_digest(f"{k} -> {v}" for k, v in STAGE_N2B2A_IDENTITY_MIGRATIONS.items()) == STAGE_N2B2A_MIGRATIONS_SHA256, "changed Stage N2B-2a migration map"
for legacy_id, current_id in STAGE_N2B2A_IDENTITY_MIGRATIONS.items():
    assert legacy_id.split("::", 1)[0] == current_id.split("::", 1)[0], "cross-target Stage N2B-2a rename is forbidden"
    assert legacy_id not in stage_n2b2a_complete_actual, "legacy pre-Stage-N2B-2a identity still present: " + legacy_id
    assert stage_n2b2a_complete_actual.get(current_id) == "ok", "missing or failing Stage N2B-2a renamed control: " + current_id
    assert current_id not in STAGE_N2B2A_ADDITIONS, "Stage N2B-2a renamed control overlaps additions"
    assert current_id not in (stage_n1_ignored | stage_n2b2a_live_ignored), "Stage N2B-2a renamed control overlaps ignored set"

stage_n2b2a_ig_inverse = {current: legacy for legacy, current in STAGE_N2B2A_IGNORED_MIGRATIONS.items()}
assert len(stage_n2b2a_ig_inverse) == len(STAGE_N2B2A_IGNORED_MIGRATIONS) == STAGE_N2B2A_IGNORED_MIGRATIONS_COUNT, "non-injective Stage N2B-2a ignored migration map"
assert inventory_digest(f"{k} -> {v}" for k, v in STAGE_N2B2A_IGNORED_MIGRATIONS.items()) == STAGE_N2B2A_IGNORED_MIGRATIONS_SHA256, "changed Stage N2B-2a ignored migration map"
for legacy_ig, current_ig in STAGE_N2B2A_IGNORED_MIGRATIONS.items():
    assert legacy_ig.split("::", 1)[0] == current_ig.split("::", 1)[0], "cross-target Stage N2B-2a ignored rename is forbidden"
    assert legacy_ig not in stage_n2b2a_live_ignored, "legacy pre-Stage-N2B-2a ignored identity still present: " + legacy_ig
    assert current_ig in stage_n2b2a_live_ignored, "missing Stage N2B-2a renamed ignored control: " + current_ig
    assert current_ig not in STAGE_N2B2A_IGNORED_ADDITIONS, "Stage N2B-2a renamed ignored control overlaps ignored additions"

assert len(stage_n2b2a_complete_actual) == STAGE_N2B1_COMPLETE_COUNT + STAGE_N2B2A_ADDITIONS_COUNT == STAGE_N2B2A_COMPLETE_COUNT, "unexpected Stage N2B-2a complete test count"
assert inventory_digest(stage_n2b2a_complete_actual) == STAGE_N2B2A_COMPLETE_SHA256, "changed Stage N2B-2a complete test inventory"

# Project out Stage N2B-2a additions and invert the verified one-to-one renames
# to recover the exact Stage N2B-1 active and ignored inventories.
actual = {
    stage_n2b2a_inverse.get(identity, identity): outcome
    for identity, outcome in stage_n2b2a_complete_actual.items()
    if identity not in STAGE_N2B2A_ADDITIONS
}
groups = [
    [
        (stage_n2b2a_inverse.get(target + "::" + name, target + "::" + name).split("::", 1)[1], outcome)
        for name, outcome in group
        if target + "::" + name not in STAGE_N2B2A_ADDITIONS
    ]
    for target, group in zip(targets, groups)
]
ignored_groups = [
    [
        (stage_n2b2a_ig_inverse.get(target + "::" + name, target + "::" + name).split("::", 1)[1], outcome)
        for name, outcome in ig_group
        if target + "::" + name not in STAGE_N2B2A_IGNORED_ADDITIONS
    ]
    for target, ig_group in zip(targets, ignored_groups)
]
stage_n2a_ignored = {
    stage_n2b2a_ig_inverse.get(identity, identity)
    for identity in stage_n2b2a_live_ignored
    if identity not in STAGE_N2B2A_IGNORED_ADDITIONS
}
summaries = [len(group) for group in groups]

# First verify and hash-pin the live post-Stage-N2B-1 active and ignored test
# inventories across all 39 Cargo targets before projecting back to Issue #198.
stage_n2b1_complete_actual = dict(actual)
stage_n2b1_live_ignored = set(stage_n2a_ignored)
assert len(STAGE_N2B1_ADDITIONS) == STAGE_N2B1_ADDITIONS_COUNT, "unexpected Stage N2B-1 addition definition count"
assert inventory_digest(STAGE_N2B1_ADDITIONS) == STAGE_N2B1_ADDITIONS_SHA256, "changed Stage N2B-1 addition inventory"
assert all(stage_n2b1_complete_actual.get(identity) == "ok" for identity in STAGE_N2B1_ADDITIONS), "missing or failing Stage N2B-1 active control"
assert not (set(STAGE_N2B1_ADDITIONS) & (stage_n1_ignored | stage_n2b1_live_ignored)), "Stage N2B-1 active and ignored inventories overlap"

assert len(STAGE_N2B1_IGNORED_ADDITIONS) == STAGE_N2B1_IGNORED_ADDITIONS_COUNT, "unexpected Stage N2B-1 ignored addition definition count"
assert inventory_digest(STAGE_N2B1_IGNORED_ADDITIONS) == STAGE_N2B1_IGNORED_ADDITIONS_SHA256, "changed Stage N2B-1 ignored addition inventory"
assert set(STAGE_N2B1_IGNORED_ADDITIONS) <= stage_n2b1_live_ignored, "missing Stage N2B-1 ignored control"
assert len(stage_n2b1_live_ignored) == STAGE_N2A_IGNORED_COUNT + STAGE_N2B1_IGNORED_ADDITIONS_COUNT == STAGE_N2B1_LIVE_IGNORED_COUNT, "unexpected live Stage N2B-1 ignored control count"
assert inventory_digest(stage_n2b1_live_ignored) == STAGE_N2B1_LIVE_IGNORED_SHA256, "changed live Stage N2B-1 ignored control inventory"

stage_n2b1_inverse = {current: legacy for legacy, current in STAGE_N2B1_IDENTITY_MIGRATIONS.items()}
assert len(stage_n2b1_inverse) == len(STAGE_N2B1_IDENTITY_MIGRATIONS) == STAGE_N2B1_MIGRATIONS_COUNT, "non-injective Stage N2B-1 identity migration map"
assert inventory_digest(f"{k} -> {v}" for k, v in STAGE_N2B1_IDENTITY_MIGRATIONS.items()) == STAGE_N2B1_MIGRATIONS_SHA256, "changed Stage N2B-1 migration map"
for legacy_id, current_id in STAGE_N2B1_IDENTITY_MIGRATIONS.items():
    assert legacy_id.split("::", 1)[0] == current_id.split("::", 1)[0], "cross-target Stage N2B-1 rename is forbidden"
    assert legacy_id not in stage_n2b1_complete_actual, "legacy pre-Stage-N2B-1 identity still present: " + legacy_id
    assert stage_n2b1_complete_actual.get(current_id) == "ok", "missing or failing Stage N2B-1 renamed control: " + current_id
    assert current_id not in STAGE_N2B1_ADDITIONS, "Stage N2B-1 renamed control overlaps additions"
    assert current_id not in (stage_n1_ignored | stage_n2b1_live_ignored), "Stage N2B-1 renamed control overlaps ignored set"

stage_n2b1_ig_inverse = {current: legacy for legacy, current in STAGE_N2B1_IGNORED_MIGRATIONS.items()}
assert len(stage_n2b1_ig_inverse) == len(STAGE_N2B1_IGNORED_MIGRATIONS) == STAGE_N2B1_IGNORED_MIGRATIONS_COUNT, "non-injective Stage N2B-1 ignored migration map"
assert inventory_digest(f"{k} -> {v}" for k, v in STAGE_N2B1_IGNORED_MIGRATIONS.items()) == STAGE_N2B1_IGNORED_MIGRATIONS_SHA256, "changed Stage N2B-1 ignored migration map"
for legacy_ig, current_ig in STAGE_N2B1_IGNORED_MIGRATIONS.items():
    assert legacy_ig.split("::", 1)[0] == current_ig.split("::", 1)[0], "cross-target Stage N2B-1 ignored rename is forbidden"
    assert legacy_ig not in stage_n2b1_live_ignored, "legacy pre-Stage-N2B-1 ignored identity still present: " + legacy_ig
    assert current_ig in stage_n2b1_live_ignored, "missing Stage N2B-1 renamed ignored control: " + current_ig
    assert current_ig not in STAGE_N2B1_IGNORED_ADDITIONS, "Stage N2B-1 renamed ignored control overlaps ignored additions"

assert len(stage_n2b1_complete_actual) == ISSUE_198_COMPLETE_COUNT + STAGE_N2B1_ADDITIONS_COUNT == STAGE_N2B1_COMPLETE_COUNT, "unexpected Stage N2B-1 complete test count"
assert inventory_digest(stage_n2b1_complete_actual) == STAGE_N2B1_COMPLETE_SHA256, "changed Stage N2B-1 complete test inventory"

# Project out Stage N2B-1 additions and invert the verified one-to-one renames
# to recover the exact Issue #198 active and Stage N2A ignored inventories.
actual = {
    stage_n2b1_inverse.get(identity, identity): outcome
    for identity, outcome in stage_n2b1_complete_actual.items()
    if identity not in STAGE_N2B1_ADDITIONS
}
groups = [
    [
        (stage_n2b1_inverse.get(target + "::" + name, target + "::" + name).split("::", 1)[1], outcome)
        for name, outcome in group
        if target + "::" + name not in STAGE_N2B1_ADDITIONS
    ]
    for target, group in zip(targets, groups)
]
ignored_groups = [
    [
        (stage_n2b1_ig_inverse.get(target + "::" + name, target + "::" + name).split("::", 1)[1], outcome)
        for name, outcome in ig_group
        if target + "::" + name not in STAGE_N2B1_IGNORED_ADDITIONS
    ]
    for target, ig_group in zip(targets, ignored_groups)
]
stage_n2a_ignored = {
    stage_n2b1_ig_inverse.get(identity, identity)
    for identity in stage_n2b1_live_ignored
    if identity not in STAGE_N2B1_IGNORED_ADDITIONS
}
summaries = [len(group) for group in groups]

assert len(stage_n2a_ignored) == STAGE_N2A_IGNORED_COUNT, "unexpected Stage N2A ignored control count"
assert inventory_digest(stage_n2a_ignored) == STAGE_N2A_IGNORED_SHA256, "changed Stage N2A ignored control inventory"
# First verify the live post-Issue-#198 workspace observation directly across
# all 39 remaining Cargo targets, confirming compat_main.rs is absent, all 25
# lint_reporting unit tests still run in both lib.rs and main.rs, all 8 renamed
# single-binary CLI tests pass under their canonical names, and the complete
# live inventory matches its pinned SHA-256 digest.
issue_198_complete_actual = dict(actual)
issue_198_targets = list(targets)
assert ISSUE_198_RETIRED_TARGET not in issue_198_targets, "retired compat_main.rs target still compiled"
assert len(issue_198_targets) == len(set(issue_198_targets)) == ISSUE_198_EXPECTED_TARGETS, "unexpected live post-Issue-#198 Cargo target count"
assert not any(identity.startswith(ISSUE_198_RETIRED_TARGET + "::") for identity in issue_198_complete_actual), "retired compat_main.rs test identity present"
assert len(ISSUE_198_RETIRED_COMPAT_IDENTITIES) == ISSUE_198_RETIRED_COUNT, "unexpected Issue #198 retired identity count"
assert inventory_digest(ISSUE_198_RETIRED_COMPAT_IDENTITIES) == ISSUE_198_RETIRED_SHA256, "changed Issue #198 retired identity inventory"
assert not (set(issue_198_complete_actual) & ISSUE_198_RETIRED_COMPAT_IDENTITIES), "active and retired Issue #198 inventories overlap"
for retired_id in sorted(ISSUE_198_RETIRED_COMPAT_IDENTITIES):
    retired_prefix, retired_suffix = retired_id.split("::", 1)
    assert retired_prefix == ISSUE_198_RETIRED_TARGET and retired_suffix.startswith("lint_reporting::tests::"), retired_id
    assert issue_198_complete_actual.get("lib.rs::" + retired_suffix) == "ok", "missing lib.rs counterpart for " + retired_id
    assert issue_198_complete_actual.get("main.rs::" + retired_suffix) == "ok", "missing main.rs counterpart for " + retired_id
issue_198_inverse = {current: legacy for legacy, current in ISSUE_198_IDENTITY_MIGRATIONS.items()}
assert len(issue_198_inverse) == len(ISSUE_198_IDENTITY_MIGRATIONS) == ISSUE_198_MIGRATIONS_COUNT, "non-injective Issue #198 identity migration map"
assert inventory_digest(f"{k} -> {v}" for k, v in ISSUE_198_IDENTITY_MIGRATIONS.items()) == ISSUE_198_MIGRATIONS_SHA256, "changed Issue #198 migration map"
for legacy_id, current_id in ISSUE_198_IDENTITY_MIGRATIONS.items():
    assert legacy_id.split("::", 1)[0] == current_id.split("::", 1)[0], "cross-target Issue #198 rename is forbidden"
    assert legacy_id not in issue_198_complete_actual, "legacy pre-Issue-#198 identity still present: " + legacy_id
    assert issue_198_complete_actual.get(current_id) == "ok", "missing or failing Issue #198 renamed control: " + current_id
    assert current_id not in (stage_n1_ignored | stage_n2a_ignored), "Issue #198 renamed control overlaps ignored set"
assert len(issue_198_complete_actual) == ISSUE_193_COMPLETE_COUNT - ISSUE_198_RETIRED_COUNT == ISSUE_198_COMPLETE_COUNT, "unexpected Issue #198 complete test count"
assert inventory_digest(issue_198_complete_actual) == ISSUE_198_COMPLETE_SHA256, "changed Issue #198 complete test inventory"

# Reconstruct the exact pre-Issue-#198 historical projection solely through the
# verified 8 one-to-one renames and 25 retired compat_main.rs duplicates so all
# predecessor digests (Issue #193 back through BED-032) remain byte-identical.
actual = {issue_198_inverse.get(identity, identity): outcome for identity, outcome in issue_198_complete_actual.items()}
for retired_id in sorted(ISSUE_198_RETIRED_COMPAT_IDENTITIES):
    actual[retired_id] = "ok"
groups = [
    [
        (issue_198_inverse.get(target + "::" + name, target + "::" + name).split("::", 1)[1], outcome)
        for name, outcome in group
    ]
    for target, group in zip(targets, groups)
]
targets = list(targets) + [ISSUE_198_RETIRED_TARGET]
groups = groups + [[(retired_id.split("::", 1)[1], "ok") for retired_id in sorted(ISSUE_198_RETIRED_COMPAT_IDENTITIES)]]
ignored_groups = list(ignored_groups) + [[]]
summaries = [len(group) for group in groups]

# Capture the reconstructed pre-Issue-#198 test inventory before projecting out
# the classified Issue #193 regression control, followed by Issue #179,
# Issue #177, Issue #178, and Issues #175/#176 controls, to recover the exact
# Stage N2A baseline inventory without altering historical digests.
issue_193_complete_actual = actual
assert len(ISSUE_193_ADDITIONS) == ISSUE_193_ADDITIONS_COUNT, "unexpected Issue #193 addition definition count"
assert inventory_digest(ISSUE_193_ADDITIONS) == ISSUE_193_ADDITIONS_SHA256, "changed Issue #193 addition inventory"
assert all(issue_193_complete_actual.get(identity) == "ok" for identity in ISSUE_193_ADDITIONS), "missing or failing Issue #193 regression control"
assert not (set(ISSUE_193_ADDITIONS) & (stage_n1_ignored | stage_n2a_ignored)), "Issue #193 active and ignored inventories overlap"
actual = {identity: outcome for identity, outcome in issue_193_complete_actual.items() if identity not in ISSUE_193_ADDITIONS}
groups = [
    [(name, outcome) for name, outcome in group if target + "::" + name not in ISSUE_193_ADDITIONS]
    for target, group in zip(targets, groups)
]
summaries = [len(group) for group in groups]

issue_179_complete_actual = actual
assert len(ISSUE_179_ADDITIONS) == ISSUE_179_ADDITIONS_COUNT, "unexpected Issue #179 addition definition count"
assert inventory_digest(ISSUE_179_ADDITIONS) == ISSUE_179_ADDITIONS_SHA256, "changed Issue #179 addition inventory"
assert all(issue_179_complete_actual.get(identity) == "ok" for identity in ISSUE_179_ADDITIONS), "missing or failing Issue #179 regression control"
assert not (set(ISSUE_179_ADDITIONS) & (stage_n1_ignored | stage_n2a_ignored)), "Issue #179 active and ignored inventories overlap"
actual = {identity: outcome for identity, outcome in issue_179_complete_actual.items() if identity not in ISSUE_179_ADDITIONS}
groups = [
    [(name, outcome) for name, outcome in group if target + "::" + name not in ISSUE_179_ADDITIONS]
    for target, group in zip(targets, groups)
]
summaries = [len(group) for group in groups]

issue_177_complete_actual = actual
assert len(ISSUE_177_ADDITIONS) == ISSUE_177_ADDITIONS_COUNT, "unexpected Issue #177 addition definition count"
assert inventory_digest(ISSUE_177_ADDITIONS) == ISSUE_177_ADDITIONS_SHA256, "changed Issue #177 addition inventory"
assert all(issue_177_complete_actual.get(identity) == "ok" for identity in ISSUE_177_ADDITIONS), "missing or failing Issue #177 regression control"
assert not (set(ISSUE_177_ADDITIONS) & (stage_n1_ignored | stage_n2a_ignored)), "Issue #177 active and ignored inventories overlap"
actual = {identity: outcome for identity, outcome in issue_177_complete_actual.items() if identity not in ISSUE_177_ADDITIONS}
groups = [
    [(name, outcome) for name, outcome in group if target + "::" + name not in ISSUE_177_ADDITIONS]
    for target, group in zip(targets, groups)
]
summaries = [len(group) for group in groups]

issue_178_complete_actual = actual
assert len(ISSUE_178_ADDITIONS) == ISSUE_178_ADDITIONS_COUNT, "unexpected Issue #178 addition definition count"
assert inventory_digest(ISSUE_178_ADDITIONS) == ISSUE_178_ADDITIONS_SHA256, "changed Issue #178 addition inventory"
assert all(issue_178_complete_actual.get(identity) == "ok" for identity in ISSUE_178_ADDITIONS), "missing or failing Issue #178 regression control"
assert not (set(ISSUE_178_ADDITIONS) & (stage_n1_ignored | stage_n2a_ignored)), "Issue #178 active and ignored inventories overlap"
actual = {identity: outcome for identity, outcome in issue_178_complete_actual.items() if identity not in ISSUE_178_ADDITIONS}
groups = [
    [(name, outcome) for name, outcome in group if target + "::" + name not in ISSUE_178_ADDITIONS]
    for target, group in zip(targets, groups)
]
summaries = [len(group) for group in groups]

issue_175_176_complete_actual = actual
assert len(ISSUE_175_176_ADDITIONS) == ISSUE_175_176_ADDITIONS_COUNT, "unexpected Issue #175/#176 addition definition count"
assert inventory_digest(ISSUE_175_176_ADDITIONS) == ISSUE_175_176_ADDITIONS_SHA256, "changed Issue #175/#176 addition inventory"
assert all(issue_175_176_complete_actual.get(identity) == "ok" for identity in ISSUE_175_176_ADDITIONS), "missing or failing Issue #175/#176 regression control"
assert not (set(ISSUE_175_176_ADDITIONS) & (stage_n1_ignored | stage_n2a_ignored)), "Issue #175/#176 active and ignored inventories overlap"
actual = {identity: outcome for identity, outcome in issue_175_176_complete_actual.items() if identity not in ISSUE_175_176_ADDITIONS}
groups = [
    [(name, outcome) for name, outcome in group if target + "::" + name not in ISSUE_175_176_ADDITIONS]
    for target, group in zip(targets, groups)
]
summaries = [len(group) for group in groups]

stage_n2a_complete_actual = actual
stage_n2a_additions = {identity for identity in stage_n2a_complete_actual if is_stage_n2a_addition(identity)}
assert len(stage_n2a_additions) == STAGE_N2A_ADDITIONS_COUNT, "unexpected Stage N2A active addition count"
assert inventory_digest(stage_n2a_additions) == STAGE_N2A_ADDITIONS_SHA256, "changed Stage N2A active addition inventory"
assert not (stage_n2a_additions & (stage_n1_ignored | stage_n2a_ignored)), "Stage N2A active and ignored inventories overlap"
actual = {identity: outcome for identity, outcome in stage_n2a_complete_actual.items() if identity not in stage_n2a_additions}
groups = [
    [(name, outcome) for name, outcome in group if target + "::" + name not in stage_n2a_additions]
    for target, group in zip(targets, groups)
]
summaries = [len(group) for group in groups]

stage_n1_complete_actual = actual
stage_n1_additions = {identity for identity in stage_n1_complete_actual if is_stage_n1_addition(identity)}
assert len(stage_n1_additions) == STAGE_N1_ADDITIONS_COUNT, "unexpected Stage N1 active addition count"
assert inventory_digest(stage_n1_additions) == STAGE_N1_ADDITIONS_SHA256, "changed Stage N1 active addition inventory"
assert not (stage_n1_additions & stage_n1_ignored), "Stage N1 active and ignored inventories overlap"
actual = {identity: outcome for identity, outcome in stage_n1_complete_actual.items() if identity not in stage_n1_additions}
groups = [
    [(name, outcome) for name, outcome in group if target + "::" + name not in stage_n1_additions]
    for target, group in zip(targets, groups)
]
summaries = [len(group) for group in groups]

# BED-037 adds only its explicitly enumerated identities. Preserve the complete
# observations before projecting the old manifests' exact predecessor subset.
# Unknown identities and targets remain visible to the full-profile checks below.
bed037 = json.loads((root / "docs/engineering/bed-037-evidence.json").read_text(encoding="utf-8"))
assert bed037["decision"] == "BED-037"
assert bed037["baseline_commit"] == "ac0382ea2299388a3557839316a8feeeed6d6990"
assert bed037["baseline_tree"] == "6dd15d9a15e510095ac1c112eba756de1cb128d0"
assert bed037["frozen_specification"] == {
    "issue": "https://github.com/gregkrsak/bowfin/issues/115",
    "utf8_bytes": 43689,
    "sha256": "75afb99f6c2075d9225d86fd11da5fda0253254aed279750cf457b54f838e888",
}
assert bed037["migrations"] == {}, "BED-037 may not migrate identities"
lint_additions = bed037["additions"]
assert lint_additions == sorted(set(lint_additions)) and len(lint_additions) == 119
assert set(bed037["classifications"]) == set(lint_additions)
assert set(bed037["classifications"].values()) == {
    "bounded_lint_reporting", "retained_command_admission",
    "same_preparation_metadata", "reporting_execution_gate", "public_cli",
}
for identity, classification in bed037["classifications"].items():
    if identity.startswith(("lib.rs::lint_reporting::tests::", "main.rs::lint_reporting::tests::", "compat_main.rs::lint_reporting::tests::")):
        expected_class = "bounded_lint_reporting"
    elif identity.startswith("lib.rs::execution::commentless_tests::"):
        expected_class = "retained_command_admission"
    elif identity.startswith("lib.rs::source_facts::tests::"):
        expected_class = "same_preparation_metadata"
    elif identity.startswith("lib.rs::bed037_tests::"):
        expected_class = "reporting_execution_gate"
    elif identity.startswith("tests/commentless_source.rs::"):
        expected_class = "public_cli"
    else:
        raise AssertionError("unknown BED-037 source role: " + identity)
    assert classification == expected_class, "misclassified BED-037 source role: " + identity
complete_actual = actual
complete_targets = targets
complete_groups = groups
assert all(complete_actual.get(identity) == "ok" for identity in lint_additions), "missing or changed BED-037 addition"
new_target = bed037["new_target"]
assert new_target == "tests/commentless_source.rs"
assert {identity for identity in complete_actual if identity.startswith(new_target + "::")} == {
    identity for identity in lint_additions if identity.startswith(new_target + "::")
}, "unclassified identity in new BED-037 target"
actual = {identity: outcome for identity, outcome in complete_actual.items() if identity not in lint_additions}
targets = []
groups = []
for target, group in zip(complete_targets, complete_groups):
    if target == new_target:
        continue
    targets.append(target)
    groups.append([(name, outcome) for name, outcome in group if target + "::" + name not in lint_additions])
summaries = [len(group) for group in groups]

# M2 changes only this predecessor's Cargo crate target, not its test body or
# compile-fail authority assertion. Never normalize arbitrary prefixes or names.
identity_migrations = {
    "doctest:klyxr_compiler::compiler/execution/mod.rs - execution::CheckedExecutable - compile fail":
    "doctest:bowfin_compiler::compiler/execution/mod.rs - execution::CheckedExecutable - compile fail",
}
observed = actual
inverse = {current: legacy for legacy, current in identity_migrations.items()}
assert len(inverse) == len(identity_migrations) == 1, "non-injective M2 identity map"
for legacy, successor in identity_migrations.items():
    assert legacy not in observed and successor in observed, "missing or conflicting M2 doctest migration"
actual = {inverse.get(identity, identity): outcome for identity, outcome in observed.items()}
assert len(actual) == len(observed), "M2 mapping conflates observed identities"
manifest = json.loads((root / "docs/engineering/bed-034-evidence.json").read_text(encoding="utf-8"))
expected = {row["id"]: row["outcome"] for row in baseline["identities"]}
assert baseline["commit"] == manifest["baseline_commit"] == "372230df1d359b13d28f5c136130ac031507716a"
assert baseline["tree"] == manifest["baseline_tree"] == "a646e9576a9b7650ff9a95275f1080b591d06986"
assert len(expected) == manifest["predecessor_count"] == 1981
assert manifest["migrations"] == {} and manifest["contract_corrections"] == []
assert all(actual.get(k) == v for k, v in expected.items()), "missing or changed predecessor"
additions = manifest["additions"]
k35 = json.loads((root / "docs/engineering/bed-035-evidence.json").read_text(encoding="utf-8"))
new = k35["additions"]
sentinel = json.loads((root / "docs/engineering/sentinel-0-evidence.json").read_text(encoding="utf-8"))
application = sentinel["additions"]
# M1 adds only these five machine-identity controls. Historical KED/Sentinel
# manifests retain their original counts and meaning; they are not M1 records.
m1 = [
    "lib.rs::execution::audit::migration_tests::m1_machine_identity_table_is_exact_injective_and_accounts_for_output_bytes",
    "lib.rs::execution::audit::migration_tests::m1_all_nonempty_legacy_machine_identity_mixes_reject",
    "lib.rs::execution::audit::migration_tests::m1_unknown_wrong_role_and_neighbor_machine_identities_reject",
    "lib.rs::execution::audit::migration_tests::m1_machine_names_cannot_substitute_original_opaque_approval",
    "lib.rs::execution::audit::migration_tests::m1_canonical_machine_names_grant_no_operations_or_extra_roots",
]
m2 = [
    "tests/toolchain_identity.rs::m2_version_and_usage_identify_canonical_and_compatibility_commands",
    "tests/toolchain_identity.rs::m2_normal_check_verify_and_run_streams_are_identical",
    "tests/toolchain_identity.rs::m2_selected_results_and_audit_preserve_m1_authority",
    "tests/toolchain_identity.rs::m2_failures_and_option_validation_preserve_results",
    "tests/toolchain_identity.rs::m2_actual_output_byte_neighbors_are_command_independent",
    "tests/toolchain_identity.rs::m2_cargo_metadata_selects_canonical_and_retains_alias",
]
m3 = {
    "tests/source_extension.rs::m3_corpus_frontend_expectations_are_explicit": "corpus_frontend_expectations",
    "tests/source_extension.rs::m3_corpus_runs_and_audits_have_independent_outcomes": "corpus_execution_expectations",
    "tests/source_extension.rs::m3_legacy_and_canonical_paths_preserve_both_commands": "legacy_command_and_suffix_compatibility",
    "tests/source_extension.rs::m3_same_stem_and_other_explicit_paths_select_actual_bytes": "explicit_path_selection",
    "tests/source_extension.rs::m3_missing_paths_and_diagnostic_spans_remain_honest": "diagnostic_origin_and_input_failure",
    "tests/source_extension.rs::m3_equal_length_suffixes_preserve_actual_byte_neighbors": "actual_byte_boundary",
}
historical = set(expected) | set(additions) | set(new) | set(application)
assert len(m1) == len(set(m1)) == 5, "duplicate or unexpected M1 control count"
assert not set(m1) & historical, "M1 control reuses a historical identity"
assert len(m2) == len(set(m2)) == 6, "duplicate or unexpected M2 control count"
assert not set(m2) & (historical | set(m1)), "M2 control reuses a predecessor identity"
assert len(m3) == 6, "unexpected M3 control count"
assert not set(m3) & (historical | set(m1) | set(m2)), "M3 control reuses a predecessor identity"
assert set(m3.values()) == {
    "corpus_frontend_expectations", "corpus_execution_expectations",
    "legacy_command_and_suffix_compatibility", "explicit_path_selection",
    "diagnostic_origin_and_input_failure", "actual_byte_boundary",
}, "unclassified M3 control"
# A second binary must neither duplicate a nonempty test group nor hide a
# predecessor behind an unchanged aggregate total. Check Cargo targets even when
# they contain no tests; only these two binary groups may be empty.
expected_targets = {identity.split("::", 1)[0] for identity in historical | set(m1) | set(m2) | set(m3)}
expected_targets.remove("doctest:klyxr_compiler")
expected_targets |= {"doctest:bowfin_compiler", "main.rs", "compat_main.rs"}
assert len(targets) == len(set(targets)) == len(expected_targets) == 39, "duplicate or missing Cargo target"
assert set(targets) == expected_targets, "changed Cargo target inventory"
for target, group in zip(targets, groups):
    assert bool(group) == (target not in {"main.rs", "compat_main.rs"}), "unexpected empty or repeated binary coverage"
assert len(historical) == sentinel["expected_per_profile"] == 2126
assert sentinel["predecessor_count"] == 2112 and sentinel["migrations"] == {}
assert len(application) == len(set(application))
assert set(sentinel["classifications"]) == set(application)
assert set(sentinel["classifications"].values()) <= {
    "selected_application_and_fixture", "private_addressed_combined_failure",
    "private_receipt_threshold_boundary", "public_cli",
}
assert not set(application) & (set(expected) | set(additions) | set(new))
assert len(new) == len(set(new))
assert set(k35["classifications"]) == set(new), "unclassified BED-035 evidence"
assert set(k35["classifications"].values()) <= {
    "independent_oracle", "physical_host_classification", "structured_authority", "private_addressed_replay", "private_malformed_observation", "private_malformed_contract",
    "private_approval_identity", "private_canonical_protocol", "analytic_representation",
    "private_engine_control", "logical_or_observation_boundary", "selected_source", "ordinary_source",
}, "unknown BED-035 evidence class"
assert not set(new) & (set(expected) | set(additions))
assert len(additions) == len(set(additions))
assert set(actual) - set(expected) == set(additions) | set(new) | set(application) | set(m1) | set(m2) | set(m3), "missing or unclassified complete-profile identity"
assert manifest["expected_per_profile"] == 1981 + len(additions)
assert len(actual) == sum(summaries) == manifest["expected_per_profile"] + len(new) + len(application) + len(m1) + len(m2) + len(m3)
assert set(manifest["classifications"]) == set(additions)
assert set(manifest["classifications"].values()) <= {"ordinary_source", "private_canonical_catalog", "private_catalog_envelope", "trusted_boundary", "private_malformed_authority"}
k33 = json.loads((root / "docs/engineering/bed-033-evidence.json").read_text(encoding="utf-8"))
old = json.loads((root / "docs/engineering/bed-033-predecessors.json").read_text(encoding="utf-8"))
assert {row["id"] for row in old["identities"]} | set(k33["additions"]) == set(expected)
assert len(old["identities"]) == 1875 and len(k33["additions"]) == 106
pre32 = json.loads((root / "docs/engineering/bed-032-predecessors.json").read_text(encoding="utf-8"))
k32 = json.loads((root / "docs/engineering/bed-032-evidence.json").read_text(encoding="utf-8"))
assert {row["id"] for row in pre32["identities"]} | set(k32["additions"]) == {row["id"] for row in old["identities"]}
assert len(pre32["identities"]) == 1846 and len(k32["additions"]) == 29
assert k33["migrations"] == {} and k33["contract_corrections"] == []
for key, count, prefix in [("semantic_obligations", 35, "20."), ("malformed_controls", 13, "21."), ("constraints", 9, "K33-P")]:
    assert set(k33[key]) == {prefix + f"{n:02}" for n in range(1, count + 1)}
    assert all(values and set(values) <= set(k33["additions"]) for values in k33[key].values())
assert actual.get("lib.rs::verify::tests::affine_proofs_match_exhaustive_execution_on_small_domains") == "ok"
doctests = [k for k in actual if k.startswith("doctest:")]
assert len(doctests) == 1 and "CheckedExecutable - compile fail" in doctests[0]
assert manifest["authority_doctests"] == 1 and manifest["affine_cases_per_profile"] == 1800
if manifest["stage"] == "M9":
    script_id = "python:predecessor_identity_reconciliation"
    assert set(manifest["script_assertions"]) == {script_id}
    script = manifest["script_assertions"][script_id]
    assert script["path"] == "scripts/verify-ked034-tests.py"
    assert script["assertion"] == "all(actual.get(k) == v for k, v in expected.items())"
    # The frozen evidence names its original producer. Resolve only this
    # enumerated moved script; do not rewrite the historical JSON claim.
    current_script = "scripts/verify-bed034-tests.py"
    assert script["meaning"] and script["assertion"] in (root / current_script).read_text(encoding="utf-8")
    for key, count, prefix in [("semantic_obligations", 26, "13."), ("malformed_controls", 12, "14."), ("constraints", 9, "K34-P")]:
        keys = {prefix + f"{n:02}" for n in range(1, count + 1)}
        assert set(manifest[key]) == keys
        assert set(manifest["production"][key]) == keys
        assert set(manifest["obligation_descriptions"][key]) == keys
        assert all(values and len(values) == len(set(values)) and set(values) <= set(additions) | {script_id} for values in manifest[key].values())
        for obligation in keys:
            assert manifest["obligation_descriptions"][key][obligation]
            production = manifest["production"][key][obligation]
            assert production
            for seam in production:
                file = root / (current_script if seam["path"] == script["path"] else seam["path"])
                assert file.is_file() and seam["symbol"] in file.read_text(encoding="utf-8"), (obligation, seam)
    assert manifest["semantic_obligations"]["13.25"] == [script_id]
    assert set(manifest["milestones"]) == {f"M{n}" for n in range(10)}
    for adaptation in manifest["fixture_adaptations"]:
        assert adaptation["reason"] and adaptation["affected_identities"]
        assert set(adaptation["affected_identities"]) <= set(expected) | set(additions)
    print("Frozen BED-034 map: 26 semantic obligations, 12 malformed families, P01-P09, M0-M9; production symbols and exact assertions present")
print(f"Retained predecessor subset — BED-034 {manifest['stage']} reconciliation: 1,981 exact predecessors + {len(additions)} additions = {manifest['expected_per_profile']} retained")
print("Retained predecessor subset — BED-033 retained: 1,875 predecessors + 106 additions = 1,981")
print("Retained predecessor subset — Historical KED manifest migrations: 0; failed/ignored/filtered: 0/0/0")
print("Retained predecessor subset — compile-fail authority doctest: passed; affine cross-check: 1,800 cases passed")

print(f"Retained predecessor subset — BED-035 {k35['stage']} reconciliation: 2045 exact predecessors + {len(new)} additions = {2045 + len(new)} retained")

assert len(actual) - len(m1) - len(m2) - len(m3) == sentinel["expected_per_profile"]
print(f"Retained predecessor subset — Sentinel 0 reconciliation: 2112 exact predecessors + {len(application)} classified additions = {len(historical)} retained; migrations: 0")
assert len(actual) - len(m2) - len(m3) == sentinel["expected_per_profile"] + len(m1) == 2131
print(f"Retained predecessor subset — Bowfin M1 reconciliation: {len(historical)} retained predecessors + {len(m1)} machine-identity controls = 2131 retained through the explicit M2 map")
assert len(actual) - len(m3) == 2131 + len(m2) == 2137
print("Retained predecessor subset — Bowfin M2 reconciliation: 2131 predecessors retained; one exact crate-doctest identity migration; all 6 command controls retained; 2137 predecessor identities")
for legacy, successor in identity_migrations.items():
    print(f"Retained predecessor subset — M2 one-to-one identity: {legacy} -> {successor}")
assert len(actual) == len(observed) == 2137 + len(m3) == 2143
print("Retained predecessor subset — Bowfin M3 reconciliation: all 2137 predecessors retained; no new identity migrations; 6 classified source-extension controls; 2143 passed across 39 distinct Cargo targets (two empty binaries)")
for identity, classification in m3.items():
    print(f"Retained predecessor subset — M3 control: {identity}; class={classification}")

# The preceding unchanged historical assertions establish the exact old set.
# Reconstruct its canonical M2 spelling, then require the complete union exactly.
canonical_predecessors = {identity_migrations.get(identity, identity) for identity in actual}
assert canonical_predecessors == set(observed), "predecessor projection changed identity"
assert len(canonical_predecessors) == bed037["predecessor_count"] == 2143
assert len(targets) == bed037["predecessor_targets"] == 39
assert not canonical_predecessors & set(lint_additions), "BED-037 addition substitutes a predecessor"
assert set(complete_actual) == canonical_predecessors | set(lint_additions), "unexpected or missing complete-profile identity"
assert len(complete_actual) == bed037["expected_per_profile"] == 2262
assert len(complete_targets) == len(set(complete_targets)) == bed037["expected_targets"] == 40
assert set(complete_targets) == expected_targets | {new_target}, "unexpected or missing complete-profile target"
assert sum(len(group) for group in complete_groups) == len(complete_actual)

assert inventory_digest(canonical_predecessors) == bed037["predecessor_sha256"] == "791376f66a84df706ee2ef7c5a66ec19c8e2bc5a2ff371a54e3466b18887ad62"
assert inventory_digest(complete_actual) == bed037["expected_sha256"] == "d19fea5f852d74c6c3552e0c3e52d8c195da5a39419c0a77df04b4878bcde36a"
print("BED-037 complete-profile reconciliation: 2143 exact predecessors across 39 targets + 119 classified additions = 2262 passed across 40 distinct Cargo targets; no new migrations")
print(f"BED-037 predecessor inventory SHA-256: {inventory_digest(canonical_predecessors)}")
print(f"BED-037 complete inventory SHA-256: {inventory_digest(complete_actual)}")

assert not (set(complete_actual) & stage_n1_additions), "Stage N1 addition substitutes a BED-037 identity"
assert set(stage_n1_complete_actual) == set(complete_actual) | stage_n1_additions, "unexpected or missing Stage N1 complete-profile identity"
assert len(stage_n1_complete_actual) == bed037["expected_per_profile"] + STAGE_N1_ADDITIONS_COUNT == STAGE_N1_COMPLETE_COUNT
assert inventory_digest(stage_n1_complete_actual) == STAGE_N1_COMPLETE_SHA256
print(
    f"BED-038 Stage N1 complete-profile reconciliation: 2262 exact BED-037 predecessors + "
    f"{STAGE_N1_ADDITIONS_COUNT} Stage N1 active additions = {STAGE_N1_COMPLETE_COUNT} passed across 40 distinct Cargo targets; "
    f"{STAGE_N1_IGNORED_COUNT} pinned Stage N1 #[ignore] targeted controls"
)
print(f"BED-038 Stage N1 additions SHA-256: {inventory_digest(stage_n1_additions)}")
print(f"BED-038 Stage N1 ignored controls SHA-256: {inventory_digest(stage_n1_ignored)}")
print(f"BED-038 Stage N1 complete inventory SHA-256: {inventory_digest(stage_n1_complete_actual)}")

assert not (set(stage_n1_complete_actual) & stage_n2a_additions), "Stage N2A addition substitutes a Stage N1 identity"
assert set(stage_n2a_complete_actual) == set(stage_n1_complete_actual) | stage_n2a_additions, "unexpected or missing Stage N2A complete-profile identity"
assert len(stage_n2a_complete_actual) == STAGE_N1_COMPLETE_COUNT + STAGE_N2A_ADDITIONS_COUNT == STAGE_N2A_COMPLETE_COUNT
assert inventory_digest(stage_n2a_complete_actual) == STAGE_N2A_COMPLETE_SHA256
print(
    f"BED-038 Stage N2A complete-profile reconciliation: {STAGE_N1_COMPLETE_COUNT} exact Stage N1 predecessors + "
    f"{STAGE_N2A_ADDITIONS_COUNT} Stage N2A active additions = {STAGE_N2A_COMPLETE_COUNT} passed across 40 distinct Cargo targets; "
    f"{STAGE_N2A_IGNORED_COUNT} pinned Stage N2A #[ignore] toolchain-backed differential controls"
)
print(f"BED-038 Stage N2A additions SHA-256: {inventory_digest(stage_n2a_additions)}")
print(f"BED-038 Stage N2A ignored controls SHA-256: {inventory_digest(stage_n2a_ignored)}")
print(f"BED-038 Stage N2A complete inventory SHA-256: {inventory_digest(stage_n2a_complete_actual)}")

# Reconcile the full post-Stage-N2A profile including Issues #175 and #176
# against the verified Stage N2A baseline without allowing identity collisions.
assert not (set(stage_n2a_complete_actual) & set(ISSUE_175_176_ADDITIONS)), "Issue #175/#176 addition substitutes a Stage N2A identity"
assert set(issue_175_176_complete_actual) == set(stage_n2a_complete_actual) | set(ISSUE_175_176_ADDITIONS), "unexpected or missing post-Stage-N2A complete-profile identity"
assert len(issue_175_176_complete_actual) == STAGE_N2A_COMPLETE_COUNT + ISSUE_175_176_ADDITIONS_COUNT == ISSUE_175_176_COMPLETE_COUNT
assert inventory_digest(issue_175_176_complete_actual) == ISSUE_175_176_COMPLETE_SHA256
print(
    f"Issues #175/#176 complete-profile reconciliation: {STAGE_N2A_COMPLETE_COUNT} exact Stage N2A predecessors + "
    f"{ISSUE_175_176_ADDITIONS_COUNT} classified regression additions = {ISSUE_175_176_COMPLETE_COUNT} passed across 40 distinct Cargo targets"
)
for identity, classification in sorted(ISSUE_175_176_ADDITIONS.items()):
    print(f"Issues #175/#176 control: {identity}; class={classification}")
print(f"Issues #175/#176 additions SHA-256: {inventory_digest(ISSUE_175_176_ADDITIONS)}")
print(f"Issues #175/#176 complete inventory SHA-256: {inventory_digest(issue_175_176_complete_actual)}")

# Reconcile the full post-Issue-#178 workspace profile against the verified
# Issues #175/#176 baseline without allowing identity collisions.
assert not (set(issue_175_176_complete_actual) & set(ISSUE_178_ADDITIONS)), "Issue #178 addition substitutes a predecessor identity"
assert set(issue_178_complete_actual) == set(issue_175_176_complete_actual) | set(ISSUE_178_ADDITIONS), "unexpected or missing Issue #178 complete-profile identity"
assert len(issue_178_complete_actual) == ISSUE_175_176_COMPLETE_COUNT + ISSUE_178_ADDITIONS_COUNT == ISSUE_178_COMPLETE_COUNT
assert inventory_digest(issue_178_complete_actual) == ISSUE_178_COMPLETE_SHA256
print(
    f"Issue #178 complete-profile reconciliation: {ISSUE_175_176_COMPLETE_COUNT} exact predecessors + "
    f"{ISSUE_178_ADDITIONS_COUNT} classified regression additions = {ISSUE_178_COMPLETE_COUNT} passed across 40 distinct Cargo targets"
)
for identity, classification in sorted(ISSUE_178_ADDITIONS.items()):
    print(f"Issue #178 control: {identity}; class={classification}")
print(f"Issue #178 additions SHA-256: {inventory_digest(ISSUE_178_ADDITIONS)}")
print(f"Issue #178 complete inventory SHA-256: {inventory_digest(issue_178_complete_actual)}")

# Reconcile the full post-Issue-#177 workspace profile against the verified
# Issue #178 baseline without allowing identity collisions.
assert not (set(issue_178_complete_actual) & set(ISSUE_177_ADDITIONS)), "Issue #177 addition substitutes a predecessor identity"
assert set(issue_177_complete_actual) == set(issue_178_complete_actual) | set(ISSUE_177_ADDITIONS), "unexpected or missing Issue #177 complete-profile identity"
assert len(issue_177_complete_actual) == ISSUE_178_COMPLETE_COUNT + ISSUE_177_ADDITIONS_COUNT == ISSUE_177_COMPLETE_COUNT
assert inventory_digest(issue_177_complete_actual) == ISSUE_177_COMPLETE_SHA256
print(
    f"Issue #177 complete-profile reconciliation: {ISSUE_178_COMPLETE_COUNT} exact predecessors + "
    f"{ISSUE_177_ADDITIONS_COUNT} classified regression additions = {ISSUE_177_COMPLETE_COUNT} passed across 40 distinct Cargo targets"
)
for identity, classification in sorted(ISSUE_177_ADDITIONS.items()):
    print(f"Issue #177 control: {identity}; class={classification}")
print(f"Issue #177 additions SHA-256: {inventory_digest(ISSUE_177_ADDITIONS)}")
print(f"Issue #177 complete inventory SHA-256: {inventory_digest(issue_177_complete_actual)}")

# Reconcile the full post-Issue-#179 workspace profile against the verified
# Issue #177 baseline without allowing identity collisions.
assert not (set(issue_177_complete_actual) & set(ISSUE_179_ADDITIONS)), "Issue #179 addition substitutes a predecessor identity"
assert set(issue_179_complete_actual) == set(issue_177_complete_actual) | set(ISSUE_179_ADDITIONS), "unexpected or missing Issue #179 complete-profile identity"
assert len(issue_179_complete_actual) == ISSUE_177_COMPLETE_COUNT + ISSUE_179_ADDITIONS_COUNT == ISSUE_179_COMPLETE_COUNT
assert inventory_digest(issue_179_complete_actual) == ISSUE_179_COMPLETE_SHA256
print(
    f"Issue #179 complete-profile reconciliation: {ISSUE_177_COMPLETE_COUNT} exact predecessors + "
    f"{ISSUE_179_ADDITIONS_COUNT} classified regression additions = {ISSUE_179_COMPLETE_COUNT} passed across 40 distinct Cargo targets"
)
for identity, classification in sorted(ISSUE_179_ADDITIONS.items()):
    print(f"Issue #179 control: {identity}; class={classification}")
print(f"Issue #179 additions SHA-256: {inventory_digest(ISSUE_179_ADDITIONS)}")
print(f"Issue #179 complete inventory SHA-256: {inventory_digest(issue_179_complete_actual)}")

# Reconcile the full post-Issue-#193 workspace profile against the verified
# Issue #179 baseline without allowing identity collisions.
assert not (set(issue_179_complete_actual) & set(ISSUE_193_ADDITIONS)), "Issue #193 addition substitutes a predecessor identity"
assert set(issue_193_complete_actual) == set(issue_179_complete_actual) | set(ISSUE_193_ADDITIONS), "unexpected or missing Issue #193 complete-profile identity"
assert len(issue_193_complete_actual) == ISSUE_179_COMPLETE_COUNT + ISSUE_193_ADDITIONS_COUNT == ISSUE_193_COMPLETE_COUNT
assert inventory_digest(issue_193_complete_actual) == ISSUE_193_COMPLETE_SHA256
print(
    f"Issue #193 complete-profile reconciliation: {ISSUE_179_COMPLETE_COUNT} exact predecessors + "
    f"{ISSUE_193_ADDITIONS_COUNT} classified regression addition = {ISSUE_193_COMPLETE_COUNT} passed across 40 distinct Cargo targets"
)
for identity, classification in sorted(ISSUE_193_ADDITIONS.items()):
    print(f"Issue #193 control: {identity}; class={classification}")
print(f"Issue #193 additions SHA-256: {inventory_digest(ISSUE_193_ADDITIONS)}")
print(f"Issue #193 complete inventory SHA-256: {inventory_digest(issue_193_complete_actual)}")

print(
    f"Issue #198 complete-profile reconciliation: {ISSUE_193_COMPLETE_COUNT} predecessors - "
    f"{ISSUE_198_RETIRED_COUNT} retired {ISSUE_198_RETIRED_TARGET} target-duplicate controls "
    f"({ISSUE_198_MIGRATIONS_COUNT} one-to-one single-binary test renames) = "
    f"{ISSUE_198_COMPLETE_COUNT} passed across {ISSUE_198_EXPECTED_TARGETS} distinct Cargo targets"
)
print(f"Issue #198 retired {ISSUE_198_RETIRED_TARGET} inventory SHA-256: {inventory_digest(ISSUE_198_RETIRED_COMPAT_IDENTITIES)}")
print(f"Issue #198 one-to-one rename map SHA-256: {ISSUE_198_MIGRATIONS_SHA256}")
print(f"Issue #198 live complete inventory SHA-256: {inventory_digest(issue_198_complete_actual)}")

print(
    f"BED-038 Stage N2B-1 complete-profile reconciliation: {ISSUE_198_COMPLETE_COUNT} exact Issue #198 predecessors + "
    f"{STAGE_N2B1_ADDITIONS_COUNT} classified Stage N2B-1 active additions "
    f"({STAGE_N2B1_MIGRATIONS_COUNT} one-to-one corpus/admission test renames) = "
    f"{STAGE_N2B1_COMPLETE_COUNT} passed across {ISSUE_198_EXPECTED_TARGETS} distinct Cargo targets; "
    f"{STAGE_N2B1_LIVE_IGNORED_COUNT} pinned Stage N2 #[ignore] toolchain-backed differential controls"
)
for identity, classification in sorted(STAGE_N2B1_ADDITIONS.items()):
    print(f"BED-038 Stage N2B-1 control: {identity}; class={classification}")
for identity, classification in sorted(STAGE_N2B1_IGNORED_ADDITIONS.items()):
    print(f"BED-038 Stage N2B-1 ignored control: {identity}; class={classification}")
print(f"BED-038 Stage N2B-1 additions SHA-256: {inventory_digest(STAGE_N2B1_ADDITIONS)}")
print(f"BED-038 Stage N2B-1 live ignored controls SHA-256: {inventory_digest(stage_n2b1_live_ignored)}")
print(f"BED-038 Stage N2B-1 live complete inventory SHA-256: {inventory_digest(stage_n2b1_complete_actual)}")

print(
    f"BED-038 Stage N2B-2a complete-profile reconciliation: {STAGE_N2B1_COMPLETE_COUNT} exact Stage N2B-1 predecessors + "
    f"{STAGE_N2B2A_ADDITIONS_COUNT} classified Stage N2B-2a active additions "
    f"({STAGE_N2B2A_MIGRATIONS_COUNT} one-to-one corpus/admission test renames) = "
    f"{STAGE_N2B2A_COMPLETE_COUNT} passed across {ISSUE_198_EXPECTED_TARGETS} distinct Cargo targets; "
    f"{STAGE_N2B2A_LIVE_IGNORED_COUNT} pinned Stage N2 #[ignore] toolchain-backed differential controls"
)
for identity, classification in sorted(STAGE_N2B2A_ADDITIONS.items()):
    print(f"BED-038 Stage N2B-2a control: {identity}; class={classification}")
for identity, classification in sorted(STAGE_N2B2A_IGNORED_ADDITIONS.items()):
    print(f"BED-038 Stage N2B-2a ignored control: {identity}; class={classification}")
print(f"BED-038 Stage N2B-2a additions SHA-256: {inventory_digest(STAGE_N2B2A_ADDITIONS)}")
print(f"BED-038 Stage N2B-2a live ignored controls SHA-256: {inventory_digest(stage_n2b2a_live_ignored)}")
print(f"BED-038 Stage N2B-2a live complete inventory SHA-256: {inventory_digest(stage_n2b2a_complete_actual)}")

assert not (set(stage_n2b2a_complete_actual) & set(ISSUE_207_ADDITIONS)), "Issue #207 addition substitutes a Stage N2B-2a identity"
assert set(issue_207_complete_actual) == set(stage_n2b2a_complete_actual) | set(ISSUE_207_ADDITIONS), "unexpected or missing Issue #207 complete-profile identity"
print(
    f"Issue #207 complete-profile reconciliation: {STAGE_N2B2A_COMPLETE_COUNT} exact Stage N2B-2a predecessors + "
    f"{ISSUE_207_ADDITIONS_COUNT} classified CLI welcome/help additions = "
    f"{ISSUE_207_COMPLETE_COUNT} passed across {ISSUE_198_EXPECTED_TARGETS} distinct Cargo targets"
)
for identity, classification in sorted(ISSUE_207_ADDITIONS.items()):
    print(f"Issue #207 control: {identity}; class={classification}")
print(f"Issue #207 additions SHA-256: {inventory_digest(ISSUE_207_ADDITIONS)}")
print(f"Issue #207 live complete inventory SHA-256: {inventory_digest(issue_207_complete_actual)}")

assert not (set(issue_207_complete_actual) & set(STAGE_N2B2B_ADDITIONS)), "Stage N2B-2b addition substitutes a predecessor identity"
assert set(stage_n2b2b_complete_actual) == set(issue_207_complete_actual) | set(STAGE_N2B2B_ADDITIONS), "unexpected or missing Stage N2B-2b complete-profile identity"
print(
    f"BED-038 Stage N2B-2b complete-profile reconciliation: {ISSUE_207_COMPLETE_COUNT} exact Issue #207 predecessors + "
    f"{STAGE_N2B2B_ADDITIONS_COUNT} classified Stage N2B-2b active additions = "
    f"{STAGE_N2B2B_COMPLETE_COUNT} passed across {ISSUE_198_EXPECTED_TARGETS} distinct Cargo targets; "
    f"{STAGE_N2B2B_LIVE_IGNORED_COUNT} pinned Stage N2 #[ignore] toolchain-backed differential controls"
)
for identity, classification in sorted(STAGE_N2B2B_ADDITIONS.items()):
    print(f"BED-038 Stage N2B-2b control: {identity}; class={classification}")
for identity, classification in sorted(STAGE_N2B2B_IGNORED_ADDITIONS.items()):
    print(f"BED-038 Stage N2B-2b ignored control: {identity}; class={classification}")
print(f"BED-038 Stage N2B-2b additions SHA-256: {inventory_digest(STAGE_N2B2B_ADDITIONS)}")
print(f"BED-038 Stage N2B-2b live ignored controls SHA-256: {inventory_digest(stage_n2b2b_live_ignored)}")
print(f"BED-038 Stage N2B-2b live complete inventory SHA-256: {inventory_digest(stage_n2b2b_complete_actual)}")

assert not (set(stage_n2b2b_complete_actual) & set(ISSUE_186A_ADDITIONS)), "Issue #186a addition substitutes a predecessor identity"
assert set(issue_186a_complete_actual) == set(stage_n2b2b_complete_actual) | set(ISSUE_186A_ADDITIONS), "unexpected or missing Issue #186a complete-profile identity"
print(
    f"Issue #186 Slice 1 (#186a) complete-profile reconciliation: {STAGE_N2B2B_COMPLETE_COUNT} exact Stage N2B-2b predecessors + "
    f"{ISSUE_186A_ADDITIONS_COUNT} classified linear-custody active additions = "
    f"{ISSUE_186A_COMPLETE_COUNT} passed across {ISSUE_198_EXPECTED_TARGETS} distinct Cargo targets; "
    f"{ISSUE_186A_LIVE_IGNORED_COUNT} pinned Stage N2 #[ignore] toolchain-backed differential controls"
)
for identity, classification in sorted(ISSUE_186A_ADDITIONS.items()):
    print(f"Issue #186a control: {identity}; class={classification}")
for identity, classification in sorted(ISSUE_186A_IGNORED_ADDITIONS.items()):
    print(f"Issue #186a ignored control: {identity}; class={classification}")
print(f"Issue #186a additions SHA-256: {inventory_digest(ISSUE_186A_ADDITIONS)}")
print(f"Issue #186a live ignored controls SHA-256: {inventory_digest(issue_186a_live_ignored)}")
print(f"Issue #186a live complete inventory SHA-256: {inventory_digest(issue_186a_complete_actual)}")

assert not (set(issue_186a_complete_actual) & set(ISSUE_219_ADDITIONS)), "Issue #219 addition substitutes a predecessor identity"
assert set(issue_219_complete_actual) == set(issue_186a_complete_actual) | set(ISSUE_219_ADDITIONS), "unexpected or missing Issue #219 complete-profile identity"
print(
    f"Issue #219 complete-profile reconciliation: {ISSUE_186A_COMPLETE_COUNT} exact Issue #186a predecessors + "
    f"{ISSUE_219_ADDITIONS_COUNT} classified CLI help-profiles/usage addition = "
    f"{ISSUE_219_COMPLETE_COUNT} passed across {ISSUE_198_EXPECTED_TARGETS} distinct Cargo targets; "
    f"{ISSUE_186A_LIVE_IGNORED_COUNT} pinned Stage N2 #[ignore] toolchain-backed differential controls"
)
for identity, classification in sorted(ISSUE_219_ADDITIONS.items()):
    print(f"Issue #219 control: {identity}; class={classification}")
print(f"Issue #219 additions SHA-256: {inventory_digest(ISSUE_219_ADDITIONS)}")
print(f"Issue #219 live complete inventory SHA-256: {inventory_digest(issue_219_complete_actual)}")

assert not (set(issue_219_complete_actual) & set(ISSUE_222_ADDITIONS)), "Issue #222 addition substitutes a predecessor identity"
assert set(issue_222_complete_actual) == set(issue_219_complete_actual) | set(ISSUE_222_ADDITIONS), "unexpected or missing Issue #222 complete-profile identity"
print(
    f"Issue #222 complete-profile reconciliation: {ISSUE_219_COMPLETE_COUNT} exact Issue #219 predecessors + "
    f"{ISSUE_222_ADDITIONS_COUNT} classified CLI Stage N2B-2 wording addition = "
    f"{ISSUE_222_COMPLETE_COUNT} passed across {ISSUE_198_EXPECTED_TARGETS} distinct Cargo targets; "
    f"{ISSUE_186A_LIVE_IGNORED_COUNT} pinned Stage N2 #[ignore] toolchain-backed differential controls"
)
for identity, classification in sorted(ISSUE_222_ADDITIONS.items()):
    print(f"Issue #222 control: {identity}; class={classification}")
print(f"Issue #222 additions SHA-256: {inventory_digest(ISSUE_222_ADDITIONS)}")
print(f"Issue #222 live complete inventory SHA-256: {inventory_digest(issue_222_complete_actual)}")

assert not (set(issue_222_complete_actual) & set(ISSUE_186B_ADDITIONS)), "Issue #186b addition substitutes a predecessor identity"
assert set(issue_186b_complete_actual) == set(issue_222_complete_actual) | set(ISSUE_186B_ADDITIONS), "unexpected or missing Issue #186b complete-profile identity"
print(
    f"Issue #186 Slice 2 (#186b) complete-profile reconciliation: {ISSUE_222_COMPLETE_COUNT} exact Issue #222 predecessors + "
    f"{ISSUE_186B_ADDITIONS_COUNT} classified LSEC/destructuring active additions = "
    f"{ISSUE_186B_COMPLETE_COUNT} passed across {ISSUE_198_EXPECTED_TARGETS} distinct Cargo targets; "
    f"{ISSUE_186B_LIVE_IGNORED_COUNT} pinned Stage N2 #[ignore] toolchain-backed differential controls"
)
for identity, classification in sorted(ISSUE_186B_ADDITIONS.items()):
    print(f"Issue #186b control: {identity}; class={classification}")
for identity, classification in sorted(ISSUE_186B_IGNORED_ADDITIONS.items()):
    print(f"Issue #186b ignored control: {identity}; class={classification}")
print(f"Issue #186b additions SHA-256: {inventory_digest(ISSUE_186B_ADDITIONS)}")
print(f"Issue #186b live ignored controls SHA-256: {inventory_digest(issue_186b_live_ignored)}")
print(f"Issue #186b live complete inventory SHA-256: {inventory_digest(issue_186b_complete_actual)}")

assert not (set(issue_186b_complete_actual) & set(ISSUE_226_ADDITIONS)), "Issue #226 addition substitutes a predecessor identity"
assert set(issue_226_complete_actual) == set(issue_186b_complete_actual) | set(ISSUE_226_ADDITIONS), "unexpected or missing Issue #226 complete-profile identity"
print(
    f"Issue #226 complete-profile reconciliation: {ISSUE_186B_COMPLETE_COUNT} exact Issue #186b predecessors + "
    f"{ISSUE_226_ADDITIONS_COUNT} classified coverage/dark-path active additions = "
    f"{ISSUE_226_COMPLETE_COUNT} passed across {ISSUE_198_EXPECTED_TARGETS} distinct Cargo targets; "
    f"{ISSUE_226_LIVE_IGNORED_COUNT} pinned Stage N2 #[ignore] toolchain-backed differential controls"
)
for identity, classification in sorted(ISSUE_226_ADDITIONS.items()):
    print(f"Issue #226 control: {identity}; class={classification}")
for identity, classification in sorted(ISSUE_226_IGNORED_ADDITIONS.items()):
    print(f"Issue #226 ignored control: {identity}; class={classification}")
print(f"Issue #226 additions SHA-256: {inventory_digest(ISSUE_226_ADDITIONS)}")
print(f"Issue #226 live ignored controls SHA-256: {inventory_digest(issue_226_live_ignored)}")
print(f"Issue #226 live complete inventory SHA-256: {inventory_digest(issue_226_complete_actual)}")

assert not (set(issue_226_complete_actual) & set(ISSUE_233_234_ADDITIONS)), "Issues #233/#234 addition substitutes a predecessor identity"
assert set(issue_233_234_complete_actual) == set(issue_226_complete_actual) | set(ISSUE_233_234_ADDITIONS), "unexpected or missing Issues #233/#234 complete-profile identity"
print(
    f"Issues #233/#234 complete-profile reconciliation: {ISSUE_226_COMPLETE_COUNT} exact Issue #226 predecessors + "
    f"{ISSUE_233_234_ADDITIONS_COUNT} classified parser-depth/zero-backtick active additions = "
    f"{ISSUE_233_234_COMPLETE_COUNT} passed across {ISSUE_198_EXPECTED_TARGETS} distinct Cargo targets; "
    f"{ISSUE_226_LIVE_IGNORED_COUNT} pinned Stage N2 #[ignore] toolchain-backed differential controls"
)
for identity, classification in sorted(ISSUE_233_234_ADDITIONS.items()):
    print(f"Issues #233/#234 control: {identity}; class={classification}")
print(f"Issues #233/#234 additions SHA-256: {inventory_digest(ISSUE_233_234_ADDITIONS)}")
print(f"Issues #233/#234 live complete inventory SHA-256: {inventory_digest(issue_233_234_complete_actual)}")

assert not (set(issue_233_234_complete_actual) & set(ISSUE_228_ADDITIONS)), "Issue #228 addition substitutes a predecessor identity"
assert set(issue_228_complete_actual) == set(issue_233_234_complete_actual) | set(ISSUE_228_ADDITIONS), "unexpected or missing Issue #228 complete-profile identity"
print(
    f"Issue #228 complete-profile reconciliation: {ISSUE_233_234_COMPLETE_COUNT} exact Issues #233/#234 predecessors + "
    f"{ISSUE_228_ADDITIONS_COUNT} classified two-tier fuzzer active additions (1 new target {ISSUE_228_NEW_TARGET}) = "
    f"{ISSUE_228_COMPLETE_COUNT} passed across {ISSUE_228_EXPECTED_TARGETS} distinct Cargo targets; "
    f"{ISSUE_228_LIVE_IGNORED_COUNT} pinned Stage N2 #[ignore] toolchain-backed differential controls"
)
for identity, classification in sorted(ISSUE_228_ADDITIONS.items()):
    print(f"Issue #228 control: {identity}; class={classification}")
for identity, classification in sorted(ISSUE_228_IGNORED_ADDITIONS.items()):
    print(f"Issue #228 ignored control: {identity}; class={classification}")
print(f"Issue #228 additions SHA-256: {inventory_digest(ISSUE_228_ADDITIONS)}")
print(f"Issue #228 live ignored controls SHA-256: {inventory_digest(issue_228_live_ignored)}")
print(f"Issue #228 live complete inventory SHA-256: {inventory_digest(issue_228_complete_actual)}")

assert not (set(issue_228_complete_actual) & set(ISSUE_255_P1_ADDITIONS)), "Issue #255 Phase 1 addition substitutes a predecessor identity"
assert set(issue_255_p1_complete_actual) == set(issue_228_complete_actual) | set(ISSUE_255_P1_ADDITIONS), "unexpected or missing Issue #255 Phase 1 complete-profile identity"
print(
    f"Issue #255 Phase 1 complete-profile reconciliation: {ISSUE_228_COMPLETE_COUNT} exact Issue #228 predecessors + "
    f"{ISSUE_255_P1_ADDITIONS_COUNT} classified NativeTarget/Win64 Phase 1 active additions = "
    f"{ISSUE_255_P1_COMPLETE_COUNT} passed across {ISSUE_228_EXPECTED_TARGETS} distinct Cargo targets; "
    f"{ISSUE_255_P1_LIVE_IGNORED_COUNT} pinned Stage N2 #[ignore] toolchain-backed differential controls"
)
for identity, classification in sorted(ISSUE_255_P1_ADDITIONS.items()):
    print(f"Issue #255 Phase 1 control: {identity}; class={classification}")
for identity, classification in sorted(ISSUE_255_P1_IGNORED_ADDITIONS.items()):
    print(f"Issue #255 Phase 1 ignored control: {identity}; class={classification}")
print(f"Issue #255 Phase 1 additions SHA-256: {inventory_digest(ISSUE_255_P1_ADDITIONS)}")
print(f"Issue #255 Phase 1 live ignored controls SHA-256: {inventory_digest(issue_255_p1_live_ignored)}")
print(f"Issue #255 Phase 1 live complete inventory SHA-256: {inventory_digest(issue_255_p1_complete_actual)}")

assert not (set(issue_255_p1_complete_actual) & set(ISSUE_255_P2_ADDITIONS)), "Issue #255 Phase 2 addition substitutes a predecessor identity"
assert set(issue_255_p2_complete_actual) == set(issue_255_p1_complete_actual) | set(ISSUE_255_P2_ADDITIONS), "unexpected or missing Issue #255 Phase 2 complete-profile identity"
print(
    f"Issue #255 Phase 2 complete-profile reconciliation: {ISSUE_255_P1_COMPLETE_COUNT} exact Issue #255 Phase 1 predecessors + "
    f"{ISSUE_255_P2_ADDITIONS_COUNT} classified Win64 PE-COFF/CLI Phase 2 active additions = "
    f"{ISSUE_255_P2_COMPLETE_COUNT} passed across {ISSUE_228_EXPECTED_TARGETS} distinct Cargo targets; "
    f"{ISSUE_255_P2_LIVE_IGNORED_COUNT} pinned Stage N2 #[ignore] toolchain-backed differential controls"
)
for identity, classification in sorted(ISSUE_255_P2_ADDITIONS.items()):
    print(f"Issue #255 Phase 2 control: {identity}; class={classification}")
print(f"Issue #255 Phase 2 additions SHA-256: {inventory_digest(ISSUE_255_P2_ADDITIONS)}")
print(f"Issue #255 Phase 2 live ignored controls SHA-256: {inventory_digest(issue_255_p2_live_ignored)}")
print(f"Issue #255 Phase 2 live complete inventory SHA-256: {inventory_digest(issue_255_p2_complete_actual)}")

assert not (set(issue_255_p2_complete_actual) & set(ISSUE_255_P3_ADDITIONS)), "Issue #255 Phase 3 addition substitutes a predecessor identity"
assert set(issue_255_p3_complete_actual) == set(issue_255_p2_complete_actual) | set(ISSUE_255_P3_ADDITIONS), "unexpected or missing Issue #255 Phase 3 complete-profile identity"
print(
    f"Issue #255 Phase 3 complete-profile reconciliation: {ISSUE_255_P2_COMPLETE_COUNT} exact Issue #255 Phase 2 predecessors + "
    f"{ISSUE_255_P3_ADDITIONS_COUNT} classified Win64 PE-COFF DLL/session Phase 3 active additions = "
    f"{ISSUE_255_P3_COMPLETE_COUNT} passed across {ISSUE_228_EXPECTED_TARGETS} distinct Cargo targets; "
    f"{ISSUE_255_P3_LIVE_IGNORED_COUNT} pinned Stage N2 #[ignore] toolchain-backed differential controls"
)
for identity, classification in sorted(ISSUE_255_P3_ADDITIONS.items()):
    print(f"Issue #255 Phase 3 control: {identity}; class={classification}")
print(f"Issue #255 Phase 3 additions SHA-256: {inventory_digest(ISSUE_255_P3_ADDITIONS)}")
print(f"Issue #255 Phase 3 live ignored controls SHA-256: {inventory_digest(issue_255_p3_live_ignored)}")
print(f"Issue #255 Phase 3 live complete inventory SHA-256: {inventory_digest(issue_255_p3_complete_actual)}")

assert not (set(issue_255_p3_complete_actual) & set(ISSUE_206_P1_ADDITIONS)), "Issue #206 Phase 1 addition substitutes a predecessor identity"
assert set(issue_206_p1_complete_actual) == set(issue_255_p3_complete_actual) | set(ISSUE_206_P1_ADDITIONS), "unexpected or missing Issue #206 Phase 1 complete-profile identity"
print(
    f"Issue #206 Phase 1 (Target #3 Cortex-M4F) complete-profile reconciliation: {ISSUE_255_P3_COMPLETE_COUNT} exact Issue #255 Phase 3 predecessors + "
    f"{ISSUE_206_P1_ADDITIONS_COUNT} classified Cortex-M4F/portable-i128 Phase 1 active additions = "
    f"{ISSUE_206_P1_COMPLETE_COUNT} passed across {ISSUE_228_EXPECTED_TARGETS} distinct Cargo targets; "
    f"{ISSUE_206_P1_LIVE_IGNORED_COUNT} pinned Stage N2 #[ignore] toolchain-backed differential controls"
)
for identity, classification in sorted(ISSUE_206_P1_ADDITIONS.items()):
    print(f"Issue #206 Phase 1 control: {identity}; class={classification}")
for identity, classification in sorted(ISSUE_206_P1_IGNORED_ADDITIONS.items()):
    print(f"Issue #206 Phase 1 ignored control: {identity}; class={classification}")
print(f"Issue #206 Phase 1 additions SHA-256: {inventory_digest(ISSUE_206_P1_ADDITIONS)}")
print(f"Issue #206 Phase 1 live ignored controls SHA-256: {inventory_digest(issue_206_p1_live_ignored)}")
print(f"Issue #206 Phase 1 live complete inventory SHA-256: {inventory_digest(issue_206_p1_complete_actual)}")

assert not (set(issue_206_p1_complete_actual) & set(ISSUE_206_P2_ADDITIONS)), "Issue #206 Phase 2 addition substitutes a predecessor identity"
assert set(issue_206_p2_complete_actual) == set(issue_206_p1_complete_actual) | set(ISSUE_206_P2_ADDITIONS), "unexpected or missing Issue #206 Phase 2 complete-profile identity"
print(
    f"Issue #206 Phase 2 (Target #3 Cortex-M4F) complete-profile reconciliation: {ISSUE_206_P1_COMPLETE_COUNT} exact Issue #206 Phase 1 predecessors + "
    f"{ISSUE_206_P2_ADDITIONS_COUNT} classified Cortex-M4F ELF/eviction Phase 2 active additions = "
    f"{ISSUE_206_P2_COMPLETE_COUNT} passed across {ISSUE_228_EXPECTED_TARGETS} distinct Cargo targets; "
    f"{ISSUE_206_P2_LIVE_IGNORED_COUNT} pinned Stage N2 #[ignore] toolchain-backed differential controls"
)
for identity, classification in sorted(ISSUE_206_P2_ADDITIONS.items()):
    print(f"Issue #206 Phase 2 control: {identity}; class={classification}")
for identity, classification in sorted(ISSUE_206_P2_IGNORED_ADDITIONS.items()):
    print(f"Issue #206 Phase 2 ignored control: {identity}; class={classification}")
print(f"Issue #206 Phase 2 additions SHA-256: {inventory_digest(ISSUE_206_P2_ADDITIONS)}")
print(f"Issue #206 Phase 2 live ignored controls SHA-256: {inventory_digest(issue_206_p2_live_ignored)}")
print(f"Issue #206 Phase 2 live complete inventory SHA-256: {inventory_digest(issue_206_p2_complete_actual)}")

assert not (set(issue_206_p2_complete_actual) & set(ISSUE_206_P3_ADDITIONS)), "Issue #206 Phase 3 addition substitutes a predecessor identity"
assert set(issue_206_p3_complete_actual) == set(issue_206_p2_complete_actual) | set(ISSUE_206_P3_ADDITIONS), "unexpected or missing Issue #206 Phase 3 complete-profile identity"
print(
    f"Issue #206 Phase 3 (Target #3 Cortex-M4F) complete-profile reconciliation: {ISSUE_206_P2_COMPLETE_COUNT} exact Issue #206 Phase 2 predecessors + "
    f"{ISSUE_206_P3_ADDITIONS_COUNT} classified SHA3-256/memory-map/UF2 Phase 3 active additions = "
    f"{ISSUE_206_P3_COMPLETE_COUNT} passed across {ISSUE_228_EXPECTED_TARGETS} distinct Cargo targets; "
    f"{ISSUE_206_P3_LIVE_IGNORED_COUNT} pinned Stage N2 #[ignore] toolchain-backed differential controls"
)
for identity, classification in sorted(ISSUE_206_P3_ADDITIONS.items()):
    print(f"Issue #206 Phase 3 control: {identity}; class={classification}")
for identity, classification in sorted(ISSUE_206_P3_IGNORED_ADDITIONS.items()):
    print(f"Issue #206 Phase 3 ignored control: {identity}; class={classification}")
print(f"Issue #206 Phase 3 additions SHA-256: {inventory_digest(ISSUE_206_P3_ADDITIONS)}")
print(f"Issue #206 Phase 3 live ignored controls SHA-256: {inventory_digest(issue_206_p3_live_ignored)}")
print(f"Issue #206 Phase 3 live complete inventory SHA-256: {inventory_digest(issue_206_p3_complete_actual)}")

assert not (set(issue_206_p3_complete_actual) & set(ISSUE_206_P4_ADDITIONS)), "Issue #206 Phase 4 addition substitutes a predecessor identity"
assert set(issue_206_p4_complete_actual) == set(issue_206_p3_complete_actual) | set(ISSUE_206_P4_ADDITIONS), "unexpected or missing Issue #206 Phase 4 complete-profile identity"
print(
    f"Issue #206 Phase 4 (Target #3 Cortex-M4F / #261) complete-profile reconciliation: {ISSUE_206_P3_COMPLETE_COUNT} exact Issue #206 Phase 3 predecessors + "
    f"{ISSUE_206_P4_ADDITIONS_COUNT} classified bowfin.toml/tie/Tier-1 Phase 4 active additions = "
    f"{ISSUE_206_P4_COMPLETE_COUNT} passed across {ISSUE_228_EXPECTED_TARGETS} distinct Cargo targets; "
    f"{ISSUE_206_P4_LIVE_IGNORED_COUNT} pinned Stage N2 #[ignore] toolchain-backed differential controls"
)
for identity, classification in sorted(ISSUE_206_P4_ADDITIONS.items()):
    print(f"Issue #206 Phase 4 control: {identity}; class={classification}")
for identity, classification in sorted(ISSUE_206_P4_IGNORED_ADDITIONS.items()):
    print(f"Issue #206 Phase 4 ignored control: {identity}; class={classification}")
print(f"Issue #206 Phase 4 additions SHA-256: {inventory_digest(ISSUE_206_P4_ADDITIONS)}")
print(f"Issue #206 Phase 4 live ignored controls SHA-256: {inventory_digest(issue_206_p4_live_ignored)}")
print(f"Issue #206 Phase 4 live complete inventory SHA-256: {inventory_digest(issue_206_p4_complete_actual)}")

assert not (set(issue_206_p4_complete_actual) & set(ISSUE_267_ADDITIONS)), "Issue #267 addition substitutes a predecessor identity"
assert set(issue_267_complete_actual) == set(issue_206_p4_complete_actual) | set(ISSUE_267_ADDITIONS), "unexpected or missing Issue #267 complete-profile identity"
print(
    f"Issue #267 complete-profile reconciliation: {ISSUE_206_P4_COMPLETE_COUNT} exact Issue #206 Phase 4 predecessors + "
    f"{ISSUE_267_ADDITIONS_COUNT} classified ValidatedOutputPath/matrix active additions = "
    f"{ISSUE_267_COMPLETE_COUNT} passed across {ISSUE_228_EXPECTED_TARGETS} distinct Cargo targets; "
    f"{ISSUE_267_LIVE_IGNORED_COUNT} pinned Stage N2 #[ignore] toolchain-backed differential controls"
)
for identity, classification in sorted(ISSUE_267_ADDITIONS.items()):
    print(f"Issue #267 control: {identity}; class={classification}")
print(f"Issue #267 additions SHA-256: {inventory_digest(ISSUE_267_ADDITIONS)}")
print(f"Issue #267 live ignored controls SHA-256: {inventory_digest(issue_267_live_ignored)}")
print(f"Issue #267 live complete inventory SHA-256: {inventory_digest(issue_267_complete_actual)}")

assert not (set(issue_267_complete_actual) & set(ISSUE_269_ADDITIONS)), "Issue #269 addition substitutes a predecessor identity"
assert set(issue_269_complete_actual) == set(issue_267_complete_actual) | set(ISSUE_269_ADDITIONS), "unexpected or missing Issue #269 complete-profile identity"
print(
    f"Issue #269 complete-profile reconciliation: {ISSUE_267_COMPLETE_COUNT} exact Issue #267 predecessors + "
    f"{ISSUE_269_ADDITIONS_COUNT} classified out-of-tree symlink segment active additions = "
    f"{ISSUE_269_COMPLETE_COUNT} passed across {ISSUE_228_EXPECTED_TARGETS} distinct Cargo targets; "
    f"{ISSUE_269_LIVE_IGNORED_COUNT} pinned Stage N2 #[ignore] toolchain-backed differential controls"
)
for identity, classification in sorted(ISSUE_269_ADDITIONS.items()):
    print(f"Issue #269 control: {identity}; class={classification}")
print(f"Issue #269 additions SHA-256: {inventory_digest(ISSUE_269_ADDITIONS)}")
print(f"Issue #269 live ignored controls SHA-256: {inventory_digest(issue_269_live_ignored)}")
print(f"Issue #269 live complete inventory SHA-256: {inventory_digest(issue_269_complete_actual)}")

assert not (set(issue_269_complete_actual) & set(O270_O268_POLISH_ADDITIONS)), "O-270-01/O-268-01 addition substitutes a predecessor identity"
assert set(o270_o268_polish_complete_actual) == set(issue_269_complete_actual) | set(O270_O268_POLISH_ADDITIONS), "unexpected or missing O-270-01/O-268-01 complete-profile identity"
print(
    f"O-270-01/O-268-01 complete-profile reconciliation: {ISSUE_269_COMPLETE_COUNT} exact Issue #269 predecessors + "
    f"{O270_O268_POLISH_ADDITIONS_COUNT} classified observation-cleanup active additions = "
    f"{O270_O268_POLISH_COMPLETE_COUNT} passed across {ISSUE_228_EXPECTED_TARGETS} distinct Cargo targets; "
    f"{O270_O268_POLISH_LIVE_IGNORED_COUNT} pinned Stage N2 #[ignore] toolchain-backed differential controls"
)
for identity, classification in sorted(O270_O268_POLISH_ADDITIONS.items()):
    print(f"O-270-01/O-268-01 control: {identity}; class={classification}")
print(f"O-270-01/O-268-01 additions SHA-256: {inventory_digest(O270_O268_POLISH_ADDITIONS)}")
print(f"O-270-01/O-268-01 live ignored controls SHA-256: {inventory_digest(o270_o268_polish_live_ignored)}")
print(f"O-270-01/O-268-01 live complete inventory SHA-256: {inventory_digest(o270_o268_polish_complete_actual)}")
