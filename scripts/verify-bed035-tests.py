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


from bed035_historical_ledgers import (
    STAGE_N1_ADDITIONS_COUNT,
    STAGE_N1_ADDITIONS_SHA256,
    STAGE_N1_IGNORED_COUNT,
    STAGE_N1_IGNORED_SHA256,
    STAGE_N1_COMPLETE_COUNT,
    STAGE_N1_COMPLETE_SHA256,
    STAGE_N2A_ADDITIONS_COUNT,
    STAGE_N2A_ADDITIONS_SHA256,
    STAGE_N2A_IGNORED_COUNT,
    STAGE_N2A_IGNORED_SHA256,
    STAGE_N2A_COMPLETE_COUNT,
    STAGE_N2A_COMPLETE_SHA256,
    ISSUE_175_176_ADDITIONS,
    ISSUE_175_176_ADDITIONS_COUNT,
    ISSUE_175_176_ADDITIONS_SHA256,
    ISSUE_175_176_COMPLETE_COUNT,
    ISSUE_175_176_COMPLETE_SHA256,
    ISSUE_178_ADDITIONS,
    ISSUE_178_ADDITIONS_COUNT,
    ISSUE_178_ADDITIONS_SHA256,
    ISSUE_178_COMPLETE_COUNT,
    ISSUE_178_COMPLETE_SHA256,
    ISSUE_177_ADDITIONS,
    ISSUE_177_ADDITIONS_COUNT,
    ISSUE_177_ADDITIONS_SHA256,
    ISSUE_177_COMPLETE_COUNT,
    ISSUE_177_COMPLETE_SHA256,
    ISSUE_179_ADDITIONS,
    ISSUE_179_ADDITIONS_COUNT,
    ISSUE_179_ADDITIONS_SHA256,
    ISSUE_179_COMPLETE_COUNT,
    ISSUE_179_COMPLETE_SHA256,
    ISSUE_193_ADDITIONS,
    ISSUE_193_ADDITIONS_COUNT,
    ISSUE_193_ADDITIONS_SHA256,
    ISSUE_193_COMPLETE_COUNT,
    ISSUE_193_COMPLETE_SHA256,
    ISSUE_198_RETIRED_TARGET,
    ISSUE_198_RETIRED_COMPAT_IDENTITIES,
    ISSUE_198_RETIRED_COUNT,
    ISSUE_198_RETIRED_SHA256,
    ISSUE_198_IDENTITY_MIGRATIONS,
    ISSUE_198_MIGRATIONS_COUNT,
    ISSUE_198_MIGRATIONS_SHA256,
    ISSUE_198_EXPECTED_TARGETS,
    ISSUE_198_COMPLETE_COUNT,
    ISSUE_198_COMPLETE_SHA256,
    STAGE_N2B1_ADDITIONS,
    STAGE_N2B1_ADDITIONS_COUNT,
    STAGE_N2B1_ADDITIONS_SHA256,
    STAGE_N2B1_IGNORED_ADDITIONS,
    STAGE_N2B1_IGNORED_ADDITIONS_COUNT,
    STAGE_N2B1_IGNORED_ADDITIONS_SHA256,
    STAGE_N2B1_IDENTITY_MIGRATIONS,
    STAGE_N2B1_MIGRATIONS_COUNT,
    STAGE_N2B1_MIGRATIONS_SHA256,
    STAGE_N2B1_IGNORED_MIGRATIONS,
    STAGE_N2B1_IGNORED_MIGRATIONS_COUNT,
    STAGE_N2B1_IGNORED_MIGRATIONS_SHA256,
    STAGE_N2B1_LIVE_IGNORED_COUNT,
    STAGE_N2B1_LIVE_IGNORED_SHA256,
    STAGE_N2B1_COMPLETE_COUNT,
    STAGE_N2B1_COMPLETE_SHA256,
    STAGE_N2B2A_ADDITIONS,
    STAGE_N2B2A_ADDITIONS_COUNT,
    STAGE_N2B2A_ADDITIONS_SHA256,
    STAGE_N2B2A_IGNORED_ADDITIONS,
    STAGE_N2B2A_IGNORED_ADDITIONS_COUNT,
    STAGE_N2B2A_IGNORED_ADDITIONS_SHA256,
    STAGE_N2B2A_IDENTITY_MIGRATIONS,
    STAGE_N2B2A_MIGRATIONS_COUNT,
    STAGE_N2B2A_MIGRATIONS_SHA256,
    STAGE_N2B2A_IGNORED_MIGRATIONS,
    STAGE_N2B2A_IGNORED_MIGRATIONS_COUNT,
    STAGE_N2B2A_IGNORED_MIGRATIONS_SHA256,
    STAGE_N2B2A_LIVE_IGNORED_COUNT,
    STAGE_N2B2A_LIVE_IGNORED_SHA256,
    STAGE_N2B2A_COMPLETE_COUNT,
    STAGE_N2B2A_COMPLETE_SHA256,
    ISSUE_207_ADDITIONS,
    ISSUE_207_ADDITIONS_COUNT,
    ISSUE_207_ADDITIONS_SHA256,
    ISSUE_207_COMPLETE_COUNT,
    ISSUE_207_COMPLETE_SHA256,
    STAGE_N2B2B_ADDITIONS,
    STAGE_N2B2B_ADDITIONS_COUNT,
    STAGE_N2B2B_ADDITIONS_SHA256,
    STAGE_N2B2B_IGNORED_ADDITIONS,
    STAGE_N2B2B_IGNORED_ADDITIONS_COUNT,
    STAGE_N2B2B_IGNORED_ADDITIONS_SHA256,
    STAGE_N2B2B_LIVE_IGNORED_COUNT,
    STAGE_N2B2B_LIVE_IGNORED_SHA256,
    STAGE_N2B2B_COMPLETE_COUNT,
    STAGE_N2B2B_COMPLETE_SHA256,
    ISSUE_186A_ADDITIONS,
    ISSUE_186A_ADDITIONS_COUNT,
    ISSUE_186A_ADDITIONS_SHA256,
    ISSUE_186A_IGNORED_ADDITIONS,
    ISSUE_186A_IGNORED_ADDITIONS_COUNT,
    ISSUE_186A_IGNORED_ADDITIONS_SHA256,
    ISSUE_186A_LIVE_IGNORED_COUNT,
    ISSUE_186A_LIVE_IGNORED_SHA256,
    ISSUE_186A_COMPLETE_COUNT,
    ISSUE_186A_COMPLETE_SHA256,
    ISSUE_219_ADDITIONS,
    ISSUE_219_ADDITIONS_COUNT,
    ISSUE_219_ADDITIONS_SHA256,
    ISSUE_219_COMPLETE_COUNT,
    ISSUE_219_COMPLETE_SHA256,
    ISSUE_222_ADDITIONS,
    ISSUE_222_ADDITIONS_COUNT,
    ISSUE_222_ADDITIONS_SHA256,
    ISSUE_222_COMPLETE_COUNT,
    ISSUE_222_COMPLETE_SHA256,
    ISSUE_186B_ADDITIONS,
    ISSUE_186B_ADDITIONS_COUNT,
    ISSUE_186B_ADDITIONS_SHA256,
    ISSUE_186B_IGNORED_ADDITIONS,
    ISSUE_186B_IGNORED_ADDITIONS_COUNT,
    ISSUE_186B_IGNORED_ADDITIONS_SHA256,
    ISSUE_186B_LIVE_IGNORED_COUNT,
    ISSUE_186B_LIVE_IGNORED_SHA256,
    ISSUE_186B_COMPLETE_COUNT,
    ISSUE_186B_COMPLETE_SHA256,
    ISSUE_226_ADDITIONS,
    ISSUE_226_ADDITIONS_COUNT,
    ISSUE_226_ADDITIONS_SHA256,
    ISSUE_226_IGNORED_ADDITIONS,
    ISSUE_226_IGNORED_ADDITIONS_COUNT,
    ISSUE_226_IGNORED_ADDITIONS_SHA256,
    ISSUE_226_LIVE_IGNORED_COUNT,
    ISSUE_226_LIVE_IGNORED_SHA256,
    ISSUE_226_COMPLETE_COUNT,
    ISSUE_226_COMPLETE_SHA256,
    ISSUE_233_234_ADDITIONS,
    ISSUE_233_234_ADDITIONS_COUNT,
    ISSUE_233_234_ADDITIONS_SHA256,
    ISSUE_233_234_COMPLETE_COUNT,
    ISSUE_233_234_COMPLETE_SHA256,
    ISSUE_228_NEW_TARGET,
    ISSUE_228_EXPECTED_TARGETS,
    ISSUE_228_ADDITIONS,
    ISSUE_228_ADDITIONS_COUNT,
    ISSUE_228_ADDITIONS_SHA256,
    ISSUE_228_IGNORED_ADDITIONS,
    ISSUE_228_IGNORED_ADDITIONS_COUNT,
    ISSUE_228_IGNORED_ADDITIONS_SHA256,
    ISSUE_228_LIVE_IGNORED_COUNT,
    ISSUE_228_LIVE_IGNORED_SHA256,
    ISSUE_228_COMPLETE_COUNT,
    ISSUE_228_COMPLETE_SHA256,
    ISSUE_255_P1_ADDITIONS,
    ISSUE_255_P1_ADDITIONS_COUNT,
    ISSUE_255_P1_ADDITIONS_SHA256,
    ISSUE_255_P1_IGNORED_ADDITIONS,
    ISSUE_255_P1_IGNORED_ADDITIONS_COUNT,
    ISSUE_255_P1_IGNORED_ADDITIONS_SHA256,
    ISSUE_255_P1_LIVE_IGNORED_COUNT,
    ISSUE_255_P1_LIVE_IGNORED_SHA256,
    ISSUE_255_P1_COMPLETE_COUNT,
    ISSUE_255_P1_COMPLETE_SHA256,
    ISSUE_255_P2_ADDITIONS,
    ISSUE_255_P2_ADDITIONS_COUNT,
    ISSUE_255_P2_ADDITIONS_SHA256,
    ISSUE_255_P2_LIVE_IGNORED_COUNT,
    ISSUE_255_P2_LIVE_IGNORED_SHA256,
    ISSUE_255_P2_COMPLETE_COUNT,
    ISSUE_255_P2_COMPLETE_SHA256,
    ISSUE_255_P3_ADDITIONS,
    ISSUE_255_P3_ADDITIONS_COUNT,
    ISSUE_255_P3_ADDITIONS_SHA256,
    ISSUE_255_P3_LIVE_IGNORED_COUNT,
    ISSUE_255_P3_LIVE_IGNORED_SHA256,
    ISSUE_255_P3_COMPLETE_COUNT,
    ISSUE_255_P3_COMPLETE_SHA256,
    ISSUE_206_P1_ADDITIONS,
    ISSUE_206_P1_ADDITIONS_COUNT,
    ISSUE_206_P1_ADDITIONS_SHA256,
    ISSUE_206_P1_IGNORED_ADDITIONS,
    ISSUE_206_P1_IGNORED_ADDITIONS_COUNT,
    ISSUE_206_P1_IGNORED_ADDITIONS_SHA256,
    ISSUE_206_P1_LIVE_IGNORED_COUNT,
    ISSUE_206_P1_LIVE_IGNORED_SHA256,
    ISSUE_206_P1_COMPLETE_COUNT,
    ISSUE_206_P1_COMPLETE_SHA256,
    ISSUE_206_P2_ADDITIONS,
    ISSUE_206_P2_ADDITIONS_COUNT,
    ISSUE_206_P2_ADDITIONS_SHA256,
    ISSUE_206_P2_IGNORED_ADDITIONS,
    ISSUE_206_P2_IGNORED_ADDITIONS_COUNT,
    ISSUE_206_P2_IGNORED_ADDITIONS_SHA256,
    ISSUE_206_P2_LIVE_IGNORED_COUNT,
    ISSUE_206_P2_LIVE_IGNORED_SHA256,
    ISSUE_206_P2_COMPLETE_COUNT,
    ISSUE_206_P2_COMPLETE_SHA256,
    ISSUE_206_P3_ADDITIONS,
    ISSUE_206_P3_ADDITIONS_COUNT,
    ISSUE_206_P3_ADDITIONS_SHA256,
    ISSUE_206_P3_IGNORED_ADDITIONS,
    ISSUE_206_P3_IGNORED_ADDITIONS_COUNT,
    ISSUE_206_P3_IGNORED_ADDITIONS_SHA256,
    ISSUE_206_P3_LIVE_IGNORED_COUNT,
    ISSUE_206_P3_LIVE_IGNORED_SHA256,
    ISSUE_206_P3_COMPLETE_COUNT,
    ISSUE_206_P3_COMPLETE_SHA256,
    ISSUE_206_P4_ADDITIONS,
    ISSUE_206_P4_ADDITIONS_COUNT,
    ISSUE_206_P4_ADDITIONS_SHA256,
    ISSUE_206_P4_IGNORED_ADDITIONS,
    ISSUE_206_P4_IGNORED_ADDITIONS_COUNT,
    ISSUE_206_P4_IGNORED_ADDITIONS_SHA256,
    ISSUE_206_P4_LIVE_IGNORED_COUNT,
    ISSUE_206_P4_LIVE_IGNORED_SHA256,
    ISSUE_206_P4_COMPLETE_COUNT,
    ISSUE_206_P4_COMPLETE_SHA256,
    ISSUE_267_ADDITIONS,
    ISSUE_267_ADDITIONS_COUNT,
    ISSUE_267_ADDITIONS_SHA256,
    ISSUE_267_LIVE_IGNORED_COUNT,
    ISSUE_267_LIVE_IGNORED_SHA256,
    ISSUE_267_COMPLETE_COUNT,
    ISSUE_267_COMPLETE_SHA256,
    ISSUE_269_ADDITIONS,
    ISSUE_269_ADDITIONS_COUNT,
    ISSUE_269_ADDITIONS_SHA256,
    ISSUE_269_LIVE_IGNORED_COUNT,
    ISSUE_269_LIVE_IGNORED_SHA256,
    ISSUE_269_COMPLETE_COUNT,
    ISSUE_269_COMPLETE_SHA256,
)

# Classified post-Issue-#269 regression controls for Sarah review observations
# [O-270-01] (progressive component-prefix canonicalization and divergent
# proper-prefix symlink inspection in inspect_ancestor_symlink closing
# multi-segment indirect boomerang symlink transit through Windows-reserved
# directories) and [O-268-01] (standalone unit verification that
# derive_default_build_output stays strictly lexical against real existing
# subdirectories in Cargo's unit-test working directory).
# Peeled prior to Issue #269 projection so every predecessor manifest, target
# count, and SHA-256 digest stays byte-identical while hash-pinning the complete
# live 40-target active (2,941) and 30-test Stage N2 ignored inventories across
# both Linux and Windows runners.
O270_O268_POLISH_ADDITIONS = {
    "lib.rs::output_path::tests::f271_03_multi_segment_relative_leaf_symlink_dag_avoids_exponential_hop_inflation": "f271_03_multi_segment_relative_leaf_symlink_dag_hop_budget_unit",
    "lib.rs::output_path::tests::o270_01_multi_segment_indirect_boomerang_symlink_transit_fails_closed": "o270_01_multi_segment_indirect_boomerang_unit_transit",
    "main.rs::tests::derive_default_build_output_stays_lexical_ignoring_cwd_directories": "o268_01_derive_default_build_output_lexical_cwd_dir_unit",
    "tests/execution_cli.rs::o270_01_cli_rejects_multi_segment_indirect_boomerang_symlink_transit": "o270_01_multi_segment_indirect_boomerang_cli_poison_toolchain",
}
O270_O268_POLISH_ADDITIONS_COUNT = 4
O270_O268_POLISH_ADDITIONS_SHA256 = "0eab0d42d8cc53024ce1c8d375cb02da02d75f8cee31bc7f3ff34d3b74607d40"
O270_O268_POLISH_LIVE_IGNORED_COUNT = 30
O270_O268_POLISH_LIVE_IGNORED_SHA256 = "d8ab4c4bcf02ee4937e467694552d3ac61bc74830ca729145b7616b5553b147c"
O270_O268_POLISH_COMPLETE_COUNT = 2941
O270_O268_POLISH_COMPLETE_SHA256 = "f8367f042288cd2d7f8c96dc9d691b143596ccd85275cb0965d9d8d40cde712f"

# Classified Slice 1 Board Tie audit remediation and .toml manifest controls for
# Issues #278 ([F-273-2] bounded AdmissionLimits::MAX + release MIR validation),
# #279 ([F-273-3] zip/tie diagnostic control and 0x60 sanitization),
# #280 ([F-273-4] context-free Unicode case-folding archive collision set),
# #281 ([F-273-5] bidirectional --chip-dir overlap and deepest-ancestor output containment),
# and #283 ([OBS-273-1] explicit --manifest lowercase .toml extension enforcement).
# Peeled prior to O-270-01/O-268-01 projection so all 2,941 predecessor active
# tests and 30 Stage N2 ignored controls remain byte-identical across 40 targets.
ISSUE_278_283_TIE_AUDIT_ADDITIONS = {
    "lib.rs::tie::tests::issue_278_verify_board_tie_bytes_enforces_bounded_admission_limits_and_mir_validation": "issue_278_tie_bounded_admission_and_mir_validation_unit",
    "lib.rs::tie::tests::issue_279_280_tie_filesystem_diagnostics_sanitize_control_and_backtick_bytes": "issue_279_280_tie_filesystem_diagnostic_sanitization_and_unicode_pack_unit",
    "lib.rs::tie::tests::issue_281_pack_board_tie_rejects_bidirectional_chip_dir_nesting_and_nonexistent_output_subdirs": "issue_281_tie_bidirectional_chip_dir_nesting_and_output_containment_unit",
    "lib.rs::tie::tests::issue_283_load_and_verify_bowfin_project_requires_toml_extension_and_accepts_profile_manifests": "issue_283_tie_manifest_toml_extension_and_profile_unit",
    "lib.rs::tie::zip::tests::issue_279_zip_diagnostics_escape_backticks_and_control_bytes_across_local_headers_and_crc": "issue_279_zip_local_header_and_crc_diagnostic_sanitization_unit",
    "lib.rs::tie::zip::tests::issue_280_archive_path_collision_set_rejects_unicode_case_folding_collisions": "issue_280_zip_unicode_case_folding_collision_unit",
    "main.rs::tests::issue_283_cli_require_manifest_toml_path_enforces_lowercase_toml_extension": "issue_283_cli_require_manifest_toml_path_unit",
    "tests/execution_cli.rs::issue_278_cli_tie_pack_verify_and_manifest_enforce_bounded_admission_limits": "issue_278_cli_tie_bounded_admission_limits_e2e",
    "tests/execution_cli.rs::issue_279_280_cli_tie_sanitizes_backticks_ansi_and_rejects_unicode_case_collisions": "issue_279_280_cli_tie_diagnostic_sanitization_and_unicode_collisions_e2e",
    "tests/execution_cli.rs::issue_281_cli_tie_pack_rejects_bidirectional_chip_dir_nesting_and_nonexistent_output_subdirs": "issue_281_cli_tie_bidirectional_nesting_and_containment_e2e",
    "tests/execution_cli.rs::issue_283_cli_manifest_requires_toml_extension_and_accepts_profile_manifests": "issue_283_cli_manifest_toml_extension_and_profiles_e2e",
}
ISSUE_278_283_TIE_AUDIT_ADDITIONS_COUNT = 11
ISSUE_278_283_TIE_AUDIT_ADDITIONS_SHA256 = "df54d1557465afc36b60f931ab4b0ee007d1155d5283d4554568bfd3c38de5a9"
ISSUE_278_283_TIE_AUDIT_LIVE_IGNORED_COUNT = 30
ISSUE_278_283_TIE_AUDIT_LIVE_IGNORED_SHA256 = "d8ab4c4bcf02ee4937e467694552d3ac61bc74830ca729145b7616b5553b147c"
ISSUE_278_283_TIE_AUDIT_COMPLETE_COUNT = 2952
ISSUE_278_283_TIE_AUDIT_COMPLETE_SHA256 = "115148ca519aa4469476352b93f2bf84faca4ad322429984b7d444ca2d07952c"

# Classified Slice 1 audit-and-verify regression controls for Issue #277
# ([F-273-1]: canonical HIR ValueStatement::OnError structural-edge recording
# in Approved::derive across 0, 1, and K >= 2 Propagate error blocks without
# omission or duplication, plus fail-closed ForwardError/argument integrity
# guards) and Issue #282 ([F-273-6]: multi-line requires/ensures unsupported
# and overlapping coupled-group conjunct diagnostics anchored at term.span).
# Peeled prior to Issues #278-#283 projection so every predecessor manifest,
# target count, and SHA-256 digest stays byte-identical while hash-pinning the
# complete live 40-target active (2,958) and 30-test Stage N2 ignored
# inventories across both Linux and Windows runners.
SLICE1_AUDIT_VERIFY_ADDITIONS = {
    "lib.rs::execution::audit::tests::f273_1_on_error_multiple_propagate_sites_deduplicate_structural_edges": "f273_1_on_error_multi_propagate_edge_dedup_unit",
    "lib.rs::execution::audit::tests::f273_1_on_error_zero_propagate_records_structural_edge_and_trusted_site": "f273_1_on_error_zero_propagate_reachability_unit",
    "lib.rs::execution::trusted_authority_tests::f273_1_tampered_forward_error_and_on_error_arguments_fail_closed": "f273_1_forward_error_and_on_error_tamper_unit",
    "lib.rs::verify::issue_226_coverage_tests::f273_6_multiline_requires_and_ensures_anchor_at_offending_conjunct_span": "f273_6_multiline_contract_conjunct_span_unit",
    "tests/cli.rs::f273_6_cli_verify_multiline_requires_and_ensures_point_at_offending_conjunct": "f273_6_multiline_contract_conjunct_span_cli",
    "tests/trusted_cli.rs::f273_1_cli_bowfin_audit_reports_on_error_compensation_once_across_zero_and_multiple_propagates": "f273_1_on_error_bowfin_audit_cli",
}
SLICE1_AUDIT_VERIFY_ADDITIONS_COUNT = 6
SLICE1_AUDIT_VERIFY_ADDITIONS_SHA256 = "dd5bf2b80a8be7bd7990cb074ba979dff0a1d6e6d56c4d2b023fc56753bb5326"
SLICE1_AUDIT_VERIFY_LIVE_IGNORED_COUNT = 30
SLICE1_AUDIT_VERIFY_LIVE_IGNORED_SHA256 = "d8ab4c4bcf02ee4937e467694552d3ac61bc74830ca729145b7616b5553b147c"
SLICE1_AUDIT_VERIFY_COMPLETE_COUNT = 2958
SLICE1_AUDIT_VERIFY_COMPLETE_SHA256 = "875005415552f78deee9e142977be8b40304bd2b2adad84e906321572c5a878c"

# Slice 2 Ownership, Types, Effects, and Bounded Result Outcome Audit Remediation
# active test additions covering Issues #284 ([F-274-1] cleanup holder and site
# bounds), #285 ([F-274-2] active LIFO on error stack conflict validation),
# #286 ([F-274-3] unresolved Result outcome provenance notes), #287 ([F-274-4]
# commutative branch outcome conditional joins), #288 ([F-274-5] record
# destructuring move provenance), #289 ([F-274-6] resolved Result payload type
# diagnostics), and #290 ([OBS-274-1] proportional Result outcome storage
# reservation). Peeled prior to Slice 1 (#277/#282) projection so all 2,958
# predecessor active tests and 30 Stage N2 ignored controls remain byte-identical
# across all 40 Cargo targets.
ISSUE_284_290_SLICE2_AUDIT_ADDITIONS = {
    "lib.rs::effects::custody::issue_284_tests::issue_284_holder_and_site_bounds_exclude_inert_copy_and_reference_places": "issue_284_custody_holder_and_site_bounds_unit",
    "lib.rs::execution::result_admission_tests::issue_290_default_admission_admits_multi_function_result_programs_past_317_tokens_and_fails_closed": "issue_290_proportional_result_outcome_reservation_unit",
    "lib.rs::ownership::outcomes::issue_226_coverage_tests::issue_286_287_outcome_exit_provenance_and_commutative_branch_joins": "issue_286_287_outcome_exit_provenance_and_commutative_joins_unit",
    "lib.rs::ownership::tests::issue_285_arm_on_error_rejects_conflicting_active_lifo_compensation_stacks": "issue_285_lifo_on_error_stack_conflict_validation_unit",
    "lib.rs::ownership::tests::issue_288_record_destructure_use_after_move_names_record_and_isolates_user_destructure_local": "issue_288_record_destructure_transfer_provenance_unit",
    "lib.rs::types::tests::issue_289_display_type_and_or_return_render_resolved_result_payloads": "issue_289_resolved_result_payload_type_diagnostics_unit",
    "tests/cli.rs::issue_285_286_287_288_289_cli_slice2_ownership_and_type_diagnostics": "issue_285_286_287_288_289_cli_slice2_diagnostics_e2e",
    "tests/execution_cli.rs::issue_284_290_cli_default_budget_sensor_demo_and_multi_function_result_programs": "issue_284_290_cli_default_budget_sensor_and_result_e2e",
}
ISSUE_284_290_SLICE2_AUDIT_ADDITIONS_COUNT = 8
ISSUE_284_290_SLICE2_AUDIT_ADDITIONS_SHA256 = "3fd31bd397d2d17425a2a3a24bda67347fea90f298db615b6d703cbb91e7235d"
ISSUE_284_290_SLICE2_AUDIT_LIVE_IGNORED_COUNT = 30
ISSUE_284_290_SLICE2_AUDIT_LIVE_IGNORED_SHA256 = "d8ab4c4bcf02ee4937e467694552d3ac61bc74830ca729145b7616b5553b147c"
ISSUE_284_290_SLICE2_AUDIT_COMPLETE_COUNT = 2966
ISSUE_284_290_SLICE2_AUDIT_COMPLETE_SHA256 = "8c16e09cab8181917e0e699427545b0b04558956153aa52363555554b8d5ba7c"
# Classified Slice 3 pre-v0.0.4 adversarial audit remediation regression
# controls for Issues #291 ([F-275-1] parenthesized Result constructor sub-span
# validation in HIR and execution validators), #292 ([F-275-2] fail-closed bare
# carriage return rejection inside and outside '//' comments and LF-delimited
# diagnostic line rendering), #293 ([F-275-3] full UTF-8 scalar decoding on
# unexpected bytes, BOM diagnostic, UTF-8 '//' comment column counting, and
# backtick/control/bidi diagnostic sanitization), #294 ([F-275-4] explicit EOF
# unclosed-brace detection, direct unary-negation diagnostic, and human-readable
# TokenKind descriptions), #295 ([F-275-5] explicit nested-record and non-range
# built-in/resource record field diagnostics), and #297 ([F-275-6] multi-line
# ordinary and verified signature span preservation). Peeled prior to Slice 2
# (#284..#290) projection so all 2,966 predecessor active tests and 30 Stage N2
# ignored controls remain byte-identical across all 40 Cargo targets.
ISSUE_291_297_SLICE3_AUDIT_ADDITIONS = {
    "lib.rs::diagnostics::tests::render_escapes_bare_cr_backticks_and_ansi_controls_with_aligned_caret": "issue_292_293_diagnostic_cr_backtick_and_ansi_sanitization_unit",
    "lib.rs::hir::validate::multiple_fields::issue_291_parenthesized_result_constructors_pass_while_forged_variant_spans_reject": "issue_291_parenthesized_result_constructor_subspan_validation_unit",
    "lib.rs::lexer::tests::rejects_bare_carriage_return_inside_and_outside_comments_while_preserving_crlf": "issue_292_bare_carriage_return_rejection_unit",
    "lib.rs::lexer::tests::token_kind_descriptions_cover_all_variants_without_enum_names_or_backticks": "issue_294_token_kind_human_descriptions_unit",
    "lib.rs::lexer::tests::unexpected_utf8_scalars_keep_char_boundaries_sanitize_controls_and_count_comment_chars": "issue_293_utf8_scalar_bom_sanitization_and_comment_columns_unit",
    "lib.rs::parser::tests::issue_294_unary_negation_and_syntax_errors_use_human_token_descriptions": "issue_294_unary_negation_and_human_syntax_errors_unit",
    "lib.rs::parser::tests::issue_294_unclosed_braces_report_missing_brace_across_ordinary_match_and_verified_blocks": "issue_294_unclosed_brace_eof_diagnostics_unit",
    "tests/cli.rs::issue_291_292_293_294_295_297_cli_slice3_frontend_audit_regressions": "issue_291_292_293_294_295_297_cli_slice3_frontend_audit_e2e",
    "tests/execution_cli.rs::issue_291_cli_build_emit_llvm_and_emit_c_parenthesized_result_constructors": "issue_291_cli_build_emit_llvm_and_emit_c_parenthesized_result_e2e",
    "tests/resolution.rs::issue_295_records_diagnose_nested_record_and_non_range_fields_explicitly": "issue_295_nested_record_and_non_range_field_diagnostics_integration",
    "tests/resolution.rs::issue_297_multiline_ordinary_and_verified_signatures_anchor_diagnostics_at_offending_tokens": "issue_297_multiline_signature_span_preservation_integration",
    "tests/results.rs::issue_291_parenthesized_result_constructors_compile_and_execute_across_all_positions": "issue_291_parenthesized_result_constructors_all_positions_integration",
}
ISSUE_291_297_SLICE3_AUDIT_ADDITIONS_COUNT = 12
ISSUE_291_297_SLICE3_AUDIT_ADDITIONS_SHA256 = "3f81dfa6d4a406c610284f6bd763df58ac2db1eeefec6ec72e8c4de8386dbe55"
ISSUE_291_297_SLICE3_AUDIT_LIVE_IGNORED_COUNT = 30
ISSUE_291_297_SLICE3_AUDIT_LIVE_IGNORED_SHA256 = "d8ab4c4bcf02ee4937e467694552d3ac61bc74830ca729145b7616b5553b147c"
ISSUE_291_297_SLICE3_AUDIT_COMPLETE_COUNT = 2978
ISSUE_291_297_SLICE3_AUDIT_COMPLETE_SHA256 = "2998507c277b16f2bc7c0b81f94793fc7dc9df00e4c34e3d1dc1595534208319"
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

# First verify and hash-pin the live post-Issues-#291..#295,#297 Slice 3
# frontend and IR lowering audit remediation active and ignored test inventories
# across all 40 Cargo targets before peeling those 12 controls to recover the
# exact Slice 2 (#284..#290) inventory.
issue_291_297_slice3_audit_complete_actual = dict(actual)
issue_291_297_slice3_audit_live_ignored = set(stage_n2a_ignored)
assert len(ISSUE_291_297_SLICE3_AUDIT_ADDITIONS) == ISSUE_291_297_SLICE3_AUDIT_ADDITIONS_COUNT, "unexpected Issues #291-#297 addition definition count"
assert inventory_digest(ISSUE_291_297_SLICE3_AUDIT_ADDITIONS) == ISSUE_291_297_SLICE3_AUDIT_ADDITIONS_SHA256, "changed Issues #291-#297 addition inventory"
assert all(issue_291_297_slice3_audit_complete_actual.get(identity) == "ok" for identity in ISSUE_291_297_SLICE3_AUDIT_ADDITIONS), "missing or failing Issues #291-#297 active control"
assert not (set(ISSUE_291_297_SLICE3_AUDIT_ADDITIONS) & (stage_n1_ignored | issue_291_297_slice3_audit_live_ignored)), "Issues #291-#297 active and ignored inventories overlap"

assert len(issue_291_297_slice3_audit_live_ignored) == ISSUE_284_290_SLICE2_AUDIT_LIVE_IGNORED_COUNT == ISSUE_291_297_SLICE3_AUDIT_LIVE_IGNORED_COUNT, "unexpected live Issues #291-#297 ignored control count"
assert inventory_digest(issue_291_297_slice3_audit_live_ignored) == ISSUE_291_297_SLICE3_AUDIT_LIVE_IGNORED_SHA256, "changed live Issues #291-#297 ignored control inventory"

assert len(issue_291_297_slice3_audit_complete_actual) == ISSUE_284_290_SLICE2_AUDIT_COMPLETE_COUNT + ISSUE_291_297_SLICE3_AUDIT_ADDITIONS_COUNT == ISSUE_291_297_SLICE3_AUDIT_COMPLETE_COUNT, "unexpected Issues #291-#297 complete test count"
assert inventory_digest(issue_291_297_slice3_audit_complete_actual) == ISSUE_291_297_SLICE3_AUDIT_COMPLETE_SHA256, "changed Issues #291-#297 complete test inventory"

actual = {
    identity: outcome
    for identity, outcome in issue_291_297_slice3_audit_complete_actual.items()
    if identity not in ISSUE_291_297_SLICE3_AUDIT_ADDITIONS
}
groups = [
    [(name, outcome) for name, outcome in group if target + "::" + name not in ISSUE_291_297_SLICE3_AUDIT_ADDITIONS]
    for target, group in zip(targets, groups)
]

# First verify and hash-pin the live post-Issues-#284..#290 Slice 2 ownership,
# types, effects, and bounded outcome audit remediation active and ignored test
# inventories across all 40 Cargo targets before peeling those 8 controls to
# recover the exact Slice 1 (#277/#282) inventory.
issue_284_290_slice2_audit_complete_actual = dict(actual)
issue_284_290_slice2_audit_live_ignored = set(stage_n2a_ignored)
assert len(ISSUE_284_290_SLICE2_AUDIT_ADDITIONS) == ISSUE_284_290_SLICE2_AUDIT_ADDITIONS_COUNT, "unexpected Issues #284-#290 addition definition count"
assert inventory_digest(ISSUE_284_290_SLICE2_AUDIT_ADDITIONS) == ISSUE_284_290_SLICE2_AUDIT_ADDITIONS_SHA256, "changed Issues #284-#290 addition inventory"
assert all(issue_284_290_slice2_audit_complete_actual.get(identity) == "ok" for identity in ISSUE_284_290_SLICE2_AUDIT_ADDITIONS), "missing or failing Issues #284-#290 active control"
assert not (set(ISSUE_284_290_SLICE2_AUDIT_ADDITIONS) & (stage_n1_ignored | issue_284_290_slice2_audit_live_ignored)), "Issues #284-#290 active and ignored inventories overlap"

assert len(issue_284_290_slice2_audit_live_ignored) == SLICE1_AUDIT_VERIFY_LIVE_IGNORED_COUNT == ISSUE_284_290_SLICE2_AUDIT_LIVE_IGNORED_COUNT, "unexpected live Issues #284-#290 ignored control count"
assert inventory_digest(issue_284_290_slice2_audit_live_ignored) == ISSUE_284_290_SLICE2_AUDIT_LIVE_IGNORED_SHA256, "changed live Issues #284-#290 ignored control inventory"

assert len(issue_284_290_slice2_audit_complete_actual) == SLICE1_AUDIT_VERIFY_COMPLETE_COUNT + ISSUE_284_290_SLICE2_AUDIT_ADDITIONS_COUNT == ISSUE_284_290_SLICE2_AUDIT_COMPLETE_COUNT, "unexpected Issues #284-#290 complete test count"
assert inventory_digest(issue_284_290_slice2_audit_complete_actual) == ISSUE_284_290_SLICE2_AUDIT_COMPLETE_SHA256, "changed Issues #284-#290 complete test inventory"

actual = {
    identity: outcome
    for identity, outcome in issue_284_290_slice2_audit_complete_actual.items()
    if identity not in ISSUE_284_290_SLICE2_AUDIT_ADDITIONS
}
groups = [
    [(name, outcome) for name, outcome in group if target + "::" + name not in ISSUE_284_290_SLICE2_AUDIT_ADDITIONS]
    for target, group in zip(targets, groups)
]

# First verify and hash-pin the live post-Slice-1 (#277/#282) active and
# ignored test inventories across all 40 Cargo targets before peeling those 6
# controls to recover the exact Issues #278-#283 Board Tie audit inventory.
slice1_audit_verify_complete_actual = dict(actual)
slice1_audit_verify_live_ignored = set(stage_n2a_ignored)
assert len(SLICE1_AUDIT_VERIFY_ADDITIONS) == SLICE1_AUDIT_VERIFY_ADDITIONS_COUNT, "unexpected Slice 1 (#277/#282) addition definition count"
assert inventory_digest(SLICE1_AUDIT_VERIFY_ADDITIONS) == SLICE1_AUDIT_VERIFY_ADDITIONS_SHA256, "changed Slice 1 (#277/#282) addition inventory"
assert all(slice1_audit_verify_complete_actual.get(identity) == "ok" for identity in SLICE1_AUDIT_VERIFY_ADDITIONS), "missing or failing Slice 1 (#277/#282) active control"
assert not (set(SLICE1_AUDIT_VERIFY_ADDITIONS) & (stage_n1_ignored | slice1_audit_verify_live_ignored)), "Slice 1 (#277/#282) active and ignored inventories overlap"

assert len(slice1_audit_verify_live_ignored) == ISSUE_278_283_TIE_AUDIT_LIVE_IGNORED_COUNT == SLICE1_AUDIT_VERIFY_LIVE_IGNORED_COUNT, "unexpected live Slice 1 (#277/#282) ignored control count"
assert inventory_digest(slice1_audit_verify_live_ignored) == SLICE1_AUDIT_VERIFY_LIVE_IGNORED_SHA256, "changed live Slice 1 (#277/#282) ignored control inventory"

assert len(slice1_audit_verify_complete_actual) == ISSUE_278_283_TIE_AUDIT_COMPLETE_COUNT + SLICE1_AUDIT_VERIFY_ADDITIONS_COUNT == SLICE1_AUDIT_VERIFY_COMPLETE_COUNT, "unexpected Slice 1 (#277/#282) complete test count"
assert inventory_digest(slice1_audit_verify_complete_actual) == SLICE1_AUDIT_VERIFY_COMPLETE_SHA256, "changed Slice 1 (#277/#282) complete test inventory"

actual = {
    identity: outcome
    for identity, outcome in slice1_audit_verify_complete_actual.items()
    if identity not in SLICE1_AUDIT_VERIFY_ADDITIONS
}
groups = [
    [(name, outcome) for name, outcome in group if target + "::" + name not in SLICE1_AUDIT_VERIFY_ADDITIONS]
    for target, group in zip(targets, groups)
]

# Verify and hash-pin the post-Issues-#278..#283 Board Tie audit remediation
# active and ignored test inventories across all 40 Cargo targets before
# peeling those 11 controls to recover the exact O-270-01/O-268-01 inventory.
issue_278_283_tie_audit_complete_actual = dict(actual)
issue_278_283_tie_audit_live_ignored = set(stage_n2a_ignored)
assert len(ISSUE_278_283_TIE_AUDIT_ADDITIONS) == ISSUE_278_283_TIE_AUDIT_ADDITIONS_COUNT, "unexpected Issues #278-#283 addition definition count"
assert inventory_digest(ISSUE_278_283_TIE_AUDIT_ADDITIONS) == ISSUE_278_283_TIE_AUDIT_ADDITIONS_SHA256, "changed Issues #278-#283 addition inventory"
assert all(issue_278_283_tie_audit_complete_actual.get(identity) == "ok" for identity in ISSUE_278_283_TIE_AUDIT_ADDITIONS), "missing or failing Issues #278-#283 active control"
assert not (set(ISSUE_278_283_TIE_AUDIT_ADDITIONS) & (stage_n1_ignored | issue_278_283_tie_audit_live_ignored)), "Issues #278-#283 active and ignored inventories overlap"

assert len(issue_278_283_tie_audit_live_ignored) == O270_O268_POLISH_LIVE_IGNORED_COUNT == ISSUE_278_283_TIE_AUDIT_LIVE_IGNORED_COUNT, "unexpected live Issues #278-#283 ignored control count"
assert inventory_digest(issue_278_283_tie_audit_live_ignored) == ISSUE_278_283_TIE_AUDIT_LIVE_IGNORED_SHA256, "changed live Issues #278-#283 ignored control inventory"

assert len(issue_278_283_tie_audit_complete_actual) == O270_O268_POLISH_COMPLETE_COUNT + ISSUE_278_283_TIE_AUDIT_ADDITIONS_COUNT == ISSUE_278_283_TIE_AUDIT_COMPLETE_COUNT, "unexpected Issues #278-#283 complete test count"
assert inventory_digest(issue_278_283_tie_audit_complete_actual) == ISSUE_278_283_TIE_AUDIT_COMPLETE_SHA256, "changed Issues #278-#283 complete test inventory"

actual = {
    identity: outcome
    for identity, outcome in issue_278_283_tie_audit_complete_actual.items()
    if identity not in ISSUE_278_283_TIE_AUDIT_ADDITIONS
}
groups = [
    [(name, outcome) for name, outcome in group if target + "::" + name not in ISSUE_278_283_TIE_AUDIT_ADDITIONS]
    for target, group in zip(targets, groups)
]

# Verify and hash-pin the post-[O-270-01]/[O-268-01] active and ignored test
# inventories across all 40 Cargo targets before peeling those 4 controls to
# recover the exact Issue #269 inventory.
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

assert not (set(o270_o268_polish_complete_actual) & set(ISSUE_278_283_TIE_AUDIT_ADDITIONS)), "Issues #278-#283 addition substitutes a predecessor identity"
assert set(issue_278_283_tie_audit_complete_actual) == set(o270_o268_polish_complete_actual) | set(ISSUE_278_283_TIE_AUDIT_ADDITIONS), "unexpected or missing Issues #278-#283 complete-profile identity"
print(
    f"Issues #278/#279/#280/#281/#283 complete-profile reconciliation: {O270_O268_POLISH_COMPLETE_COUNT} exact O-270-01/O-268-01 predecessors + "
    f"{ISSUE_278_283_TIE_AUDIT_ADDITIONS_COUNT} classified Board Tie audit remediation & .toml manifest active additions = "
    f"{ISSUE_278_283_TIE_AUDIT_COMPLETE_COUNT} passed across {ISSUE_228_EXPECTED_TARGETS} distinct Cargo targets; "
    f"{ISSUE_278_283_TIE_AUDIT_LIVE_IGNORED_COUNT} pinned Stage N2 #[ignore] toolchain-backed differential controls"
)
for identity, classification in sorted(ISSUE_278_283_TIE_AUDIT_ADDITIONS.items()):
    print(f"Issues #278-#283 control: {identity}; class={classification}")
print(f"Issues #278-#283 additions SHA-256: {inventory_digest(ISSUE_278_283_TIE_AUDIT_ADDITIONS)}")
print(f"Issues #278-#283 live ignored controls SHA-256: {inventory_digest(issue_278_283_tie_audit_live_ignored)}")
print(f"Issues #278-#283 live complete inventory SHA-256: {inventory_digest(issue_278_283_tie_audit_complete_actual)}")

assert not (set(issue_278_283_tie_audit_complete_actual) & set(SLICE1_AUDIT_VERIFY_ADDITIONS)), "Slice 1 (#277/#282) addition substitutes a predecessor identity"
assert set(slice1_audit_verify_complete_actual) == set(issue_278_283_tie_audit_complete_actual) | set(SLICE1_AUDIT_VERIFY_ADDITIONS), "unexpected or missing Slice 1 (#277/#282) complete-profile identity"
print(
    f"Slice 1 (#277/#282) complete-profile reconciliation: {ISSUE_278_283_TIE_AUDIT_COMPLETE_COUNT} exact Issues #278-#283 predecessors + "
    f"{SLICE1_AUDIT_VERIFY_ADDITIONS_COUNT} classified audit/verify active additions = "
    f"{SLICE1_AUDIT_VERIFY_COMPLETE_COUNT} passed across {ISSUE_228_EXPECTED_TARGETS} distinct Cargo targets; "
    f"{SLICE1_AUDIT_VERIFY_LIVE_IGNORED_COUNT} pinned Stage N2 #[ignore] toolchain-backed differential controls"
)
for identity, classification in sorted(SLICE1_AUDIT_VERIFY_ADDITIONS.items()):
    print(f"Slice 1 (#277/#282) control: {identity}; class={classification}")
print(f"Slice 1 (#277/#282) additions SHA-256: {inventory_digest(SLICE1_AUDIT_VERIFY_ADDITIONS)}")
print(f"Slice 1 (#277/#282) live ignored controls SHA-256: {inventory_digest(slice1_audit_verify_live_ignored)}")
print(f"Slice 1 (#277/#282) live complete inventory SHA-256: {inventory_digest(slice1_audit_verify_complete_actual)}")

assert not (set(slice1_audit_verify_complete_actual) & set(ISSUE_284_290_SLICE2_AUDIT_ADDITIONS)), "Issues #284-#290 addition substitutes a predecessor identity"
assert set(issue_284_290_slice2_audit_complete_actual) == set(slice1_audit_verify_complete_actual) | set(ISSUE_284_290_SLICE2_AUDIT_ADDITIONS), "unexpected or missing Issues #284-#290 complete-profile identity"
print(
    f"Issues #284/#285/#286/#287/#288/#289/#290 complete-profile reconciliation: {SLICE1_AUDIT_VERIFY_COMPLETE_COUNT} exact Slice 1 (#277/#282) predecessors + "
    f"{ISSUE_284_290_SLICE2_AUDIT_ADDITIONS_COUNT} classified Slice 2 ownership/types/effects/bounded-outcome active additions = "
    f"{ISSUE_284_290_SLICE2_AUDIT_COMPLETE_COUNT} passed across {ISSUE_228_EXPECTED_TARGETS} distinct Cargo targets; "
    f"{ISSUE_284_290_SLICE2_AUDIT_LIVE_IGNORED_COUNT} pinned Stage N2 #[ignore] toolchain-backed differential controls"
)
for identity, classification in sorted(ISSUE_284_290_SLICE2_AUDIT_ADDITIONS.items()):
    print(f"Issues #284-#290 control: {identity}; class={classification}")
print(f"Issues #284-#290 additions SHA-256: {inventory_digest(ISSUE_284_290_SLICE2_AUDIT_ADDITIONS)}")
print(f"Issues #284-#290 live ignored controls SHA-256: {inventory_digest(issue_284_290_slice2_audit_live_ignored)}")
print(f"Issues #284-#290 live complete inventory SHA-256: {inventory_digest(issue_284_290_slice2_audit_complete_actual)}")

assert not (set(issue_284_290_slice2_audit_complete_actual) & set(ISSUE_291_297_SLICE3_AUDIT_ADDITIONS)), "Issues #291-#297 addition substitutes a predecessor identity"
assert set(issue_291_297_slice3_audit_complete_actual) == set(issue_284_290_slice2_audit_complete_actual) | set(ISSUE_291_297_SLICE3_AUDIT_ADDITIONS), "unexpected or missing Issues #291-#297 complete-profile identity"
print(
    f"Issues #291/#292/#293/#294/#295/#297 complete-profile reconciliation: {ISSUE_284_290_SLICE2_AUDIT_COMPLETE_COUNT} exact Issues #284-#290 predecessors + "
    f"{ISSUE_291_297_SLICE3_AUDIT_ADDITIONS_COUNT} classified Slice 3 frontend/IR audit active additions = "
    f"{ISSUE_291_297_SLICE3_AUDIT_COMPLETE_COUNT} passed across {ISSUE_228_EXPECTED_TARGETS} distinct Cargo targets; "
    f"{ISSUE_291_297_SLICE3_AUDIT_LIVE_IGNORED_COUNT} pinned Stage N2 #[ignore] toolchain-backed differential controls"
)
for identity, classification in sorted(ISSUE_291_297_SLICE3_AUDIT_ADDITIONS.items()):
    print(f"Issues #291-#297 control: {identity}; class={classification}")
print(f"Issues #291-#297 additions SHA-256: {inventory_digest(ISSUE_291_297_SLICE3_AUDIT_ADDITIONS)}")
print(f"Issues #291-#297 live ignored controls SHA-256: {inventory_digest(issue_291_297_slice3_audit_live_ignored)}")
print(f"Issues #291-#297 live complete inventory SHA-256: {inventory_digest(issue_291_297_slice3_audit_complete_actual)}")
