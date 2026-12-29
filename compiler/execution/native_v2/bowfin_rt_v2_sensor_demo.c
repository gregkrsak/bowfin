/*
 * BED-038 Stage N2B-2 Retained Sensor Custody & Deterministic sensor-demo
 * Host Profile Bindings (bowfin_rt_v2_sensor_demo.c, BowfinAbiV2 v4).
 *
 * Architectural isolation:
 * - Includes ONLY bowfin_rt_v2.h (<stddef.h> and <stdint.h>) with zero libc
 *   headers so the same source compiles identically across Linux ELF, Windows
 *   PE-COFF, and bare-metal ARM Cortex-M4F (thumbv7em-none-eabihf).
 * - Linked ONLY when --profile sensor-demo or the in-process shared-object
 *   session test suite is selected. Normal non-sensor-demo builds across all
 *   targets omit this translation unit completely, eliminating the 82,016-byte
 *   BowfinCustodySessionV2 static buffer and 4,096-event audit recorder from
 *   normal binaries and bare-metal Cortex-M4F SRAM.
 */
#include "bowfin_rt_v2.h"

/*
 * Deterministic sensor-demo open binding modeling Scenario::Sample through
 * Scenario::Critical across sequential expected_sensor ordinals.
 */
static int bowfin_sensor_demo_open(
    BowfinCustodySessionV2 *session,
    uint64_t expected_sensor,
    uint8_t *out_tag,
    int64_t *out_err
) {
    if (session == NULL || out_tag == NULL || out_err == NULL) {
        return 0;
    }
    switch (session->scenario) {
        case BOWFIN_SCENARIO_NO_SENSOR:
            *out_tag = 1u;
            *out_err = INT64_C(1);
            return 1;
        case BOWFIN_SCENARIO_OPEN_IO_FAILURE:
            *out_tag = 1u;
            *out_err = INT64_C(3);
            return 1;
        case BOWFIN_SCENARIO_WARNING:
        case BOWFIN_SCENARIO_CRITICAL:
            if (expected_sensor >= UINT64_C(2)) {
                *out_tag = 1u;
                *out_err = INT64_C(1);
                return 1;
            }
            *out_tag = 0u;
            *out_err = INT64_C(1);
            return 1;
        case BOWFIN_SCENARIO_SAMPLE:
        case BOWFIN_SCENARIO_NO_SAMPLE:
        case BOWFIN_SCENARIO_READ_IO_FAILURE:
        case BOWFIN_SCENARIO_FINISH_IO_FAILURE:
        case BOWFIN_SCENARIO_FINISH_PARTIAL_IO_FAILURE:
            *out_tag = 0u;
            *out_err = INT64_C(1);
            return 1;
        default:
            return 0;
    }
}

/*
 * Deterministic sensor-demo read binding producing bounded Reading (0..4095)
 * or SensorError / ReadError codes for the observed physical Sensor identity.
 */
static int bowfin_sensor_demo_read(
    BowfinCustodySessionV2 *session,
    uint64_t observed_identity,
    uint8_t *out_tag,
    int64_t *out_val
) {
    if (session == NULL || out_tag == NULL || out_val == NULL) {
        return 0;
    }
    switch (session->scenario) {
        case BOWFIN_SCENARIO_NO_SAMPLE:
            *out_tag = 1u;
            *out_val = INT64_C(2);
            return 1;
        case BOWFIN_SCENARIO_READ_IO_FAILURE:
            *out_tag = 1u;
            *out_val = INT64_C(3);
            return 1;
        case BOWFIN_SCENARIO_WARNING:
            if (observed_identity == UINT64_C(0)) {
                *out_tag = 0u;
                *out_val = INT64_C(60);
                return 1;
            }
            if (observed_identity == UINT64_C(1)) {
                *out_tag = 0u;
                *out_val = INT64_C(42);
                return 1;
            }
            return 0;
        case BOWFIN_SCENARIO_CRITICAL:
            if (observed_identity == UINT64_C(0)) {
                *out_tag = 0u;
                *out_val = INT64_C(90);
                return 1;
            }
            if (observed_identity == UINT64_C(1)) {
                *out_tag = 0u;
                *out_val = INT64_C(60);
                return 1;
            }
            return 0;
        case BOWFIN_SCENARIO_SAMPLE:
        case BOWFIN_SCENARIO_NO_SENSOR:
        case BOWFIN_SCENARIO_OPEN_IO_FAILURE:
        case BOWFIN_SCENARIO_FINISH_IO_FAILURE:
        case BOWFIN_SCENARIO_FINISH_PARTIAL_IO_FAILURE:
            *out_tag = 0u;
            *out_val = INT64_C(42);
            return 1;
        default:
            return 0;
    }
}

/*
 * Deterministic sensor-demo finish binding modeling complete, failed, and
 * partial-prefix completion outcomes before mandatory release.
 */
static int bowfin_sensor_demo_finish(
    BowfinCustodySessionV2 *session,
    uint64_t sensor_identity,
    uint8_t *out_tag,
    int64_t *out_val,
    uint8_t *out_prefix_units
) {
    (void)sensor_identity;
    if (session == NULL || out_tag == NULL || out_val == NULL || out_prefix_units == NULL) {
        return 0;
    }
    switch (session->scenario) {
        case BOWFIN_SCENARIO_FINISH_IO_FAILURE:
            *out_tag = 1u;
            *out_val = INT64_C(3);
            *out_prefix_units = 0u;
            return 1;
        case BOWFIN_SCENARIO_FINISH_PARTIAL_IO_FAILURE:
            *out_tag = 1u;
            *out_val = INT64_C(3);
            *out_prefix_units = 1u;
            return 1;
        case BOWFIN_SCENARIO_SAMPLE:
        case BOWFIN_SCENARIO_NO_SENSOR:
        case BOWFIN_SCENARIO_OPEN_IO_FAILURE:
        case BOWFIN_SCENARIO_NO_SAMPLE:
        case BOWFIN_SCENARIO_READ_IO_FAILURE:
        case BOWFIN_SCENARIO_WARNING:
        case BOWFIN_SCENARIO_CRITICAL:
            *out_tag = 0u;
            *out_val = INT64_C(1);
            *out_prefix_units = 0u;
            return 1;
        default:
            return 0;
    }
}

/*
 * Deterministic sensor-demo release binding invoked exclusively by lexical and
 * completion cleanup paths.
 */
static int bowfin_sensor_demo_release(
    BowfinCustodySessionV2 *session,
    uint64_t sensor_identity
) {
    (void)sensor_identity;
    return session != NULL ? 1 : 0;
}

static const BowfinHostOpsV2 BOWFIN_SENSOR_DEMO_HOST_OPS = {
    bowfin_sensor_demo_open,
    bowfin_sensor_demo_read,
    bowfin_sensor_demo_finish,
    bowfin_sensor_demo_release,
    NULL
};

BOWFIN_RT_V2_SESSION_EXPORT const BowfinHostOpsV2 *bowfin_rt_v2_sensor_demo_host_ops(void) {
    return &BOWFIN_SENSOR_DEMO_HOST_OPS;
}

/*
 * Initialize a fixed-capacity BowfinCustodySessionV2 instance without heap
 * allocation, validating scenario, grant bitmask, and live Sensor handle limit.
 */
BOWFIN_RT_V2_SESSION_EXPORT int bowfin_rt_v2_custody_session_init(
    BowfinCustodySessionV2 *session,
    uint32_t scenario,
    uint32_t grants_mask,
    uint32_t sensor_limit
) {
    uint32_t i;
    if (session == NULL || scenario > BOWFIN_SCENARIO_CRITICAL ||
        (grants_mask & ~BOWFIN_GRANTS_ALL) != 0u ||
        sensor_limit == 0u || sensor_limit > BOWFIN_V2_MAX_CUSTODY_SLOTS) {
        return 0;
    }
    session->scenario = scenario;
    session->grants_mask = grants_mask;
    session->sensor_limit = sensor_limit;
    session->live_count = 0u;
    session->entries_high_water = 0u;
    session->pending_finish_active = 0u;
    session->protected_finish_tag = 0u;
    session->pending_finish_phase = BOWFIN_FINISH_PHASE_NONE;
    session->protected_finish_present = 0u;
    session->pending_finish_prefix_units = 0u;
    session->pending_finish_ordinal = BOWFIN_V2_NO_SITE_ID;
    session->protected_finish_val = INT64_C(0);
    session->next_invocation = UINT64_C(0);
    session->next_sensor = UINT64_C(0);
    session->current_cleanup_handle = BOWFIN_V2_RESOURCE_HANDLE_NULL;
    session->pending_finish_handle = BOWFIN_V2_RESOURCE_HANDLE_NULL;
    session->pending_open_handle = BOWFIN_V2_RESOURCE_HANDLE_NULL;
    session->pending_open_ordinal = BOWFIN_V2_NO_SITE_ID;
    session->pending_open_active = 0u;
    session->audit_len = 0u;
    session->audit_truncated = 0u;
    for (i = 0u; i < BOWFIN_V2_MAX_CUSTODY_SLOTS; ++i) {
        session->slots[i].occupied = 0u;
        session->slots[i].generation = 0u;
        session->slots[i].identity = UINT64_C(0);
    }
    return 1;
}

/*
 * Associate a freshly zeroed BowfinExecCtx with an initialized custody session
 * and a non-NULL BowfinHostOpsV2 dispatch table.
 */
BOWFIN_RT_V2_SESSION_EXPORT int bowfin_rt_v2_ctx_bind_host_ops(
    BowfinExecCtx *ctx,
    BowfinCustodySessionV2 *session,
    const BowfinHostOpsV2 *host_ops
) {
    if (ctx == NULL || session == NULL || host_ops == NULL ||
        host_ops->sensor_open == NULL || host_ops->sensor_read == NULL ||
        host_ops->sensor_finish == NULL || host_ops->sensor_release == NULL ||
        !bowfin_rt_v2_n2b_slots_are_zeroed(ctx)) {
        return 0;
    }
    ctx->custody_table = (void *)session;
    ctx->host_ops = (void *)(uintptr_t)host_ops;
    return 1;
}

/*
 * Bind the default deterministic sensor-demo host operations table onto ctx.
 */
BOWFIN_RT_V2_SESSION_EXPORT int bowfin_rt_v2_ctx_bind_sensor_demo(
    BowfinExecCtx *ctx,
    BowfinCustodySessionV2 *session
) {
    return bowfin_rt_v2_ctx_bind_host_ops(ctx, session, &BOWFIN_SENSOR_DEMO_HOST_OPS);
}

#ifndef BOWFIN_RT_V2_SHARED_OBJECT
/*
 * Static 82,016-byte fixed-capacity session buffer compiled ONLY into
 * standalone --profile sensor-demo binaries (never into shared objects and
 * never into normal non-sensor-demo executables across Linux, Windows, or
 * bare-metal ARM Cortex-M4F).
 */
static BowfinCustodySessionV2 bowfin_host_custody_session;

int bowfin_rt_v2_bind_standalone_sensor_demo(
    BowfinExecCtx *ctx,
    const BowfinModuleMetaV2 *meta,
    int has_scenario_override,
    uint32_t scenario_override,
    int has_sensor_limit_override,
    uint32_t sensor_limit_override
) {
    uint32_t active_scenario;
    uint32_t active_sensor_limit;
    if (ctx == NULL || meta == NULL || meta->has_trusted_profile == 0u) {
        return 0;
    }
    active_scenario = has_scenario_override
        ? scenario_override
        : meta->default_scenario;
    active_sensor_limit = has_sensor_limit_override
        ? sensor_limit_override
        : meta->default_sensor_limit;
    if (!bowfin_rt_v2_custody_session_init(
            &bowfin_host_custody_session,
            active_scenario,
            meta->default_grants_mask,
            active_sensor_limit
        )) {
        return 0;
    }
    return bowfin_rt_v2_ctx_bind_sensor_demo(ctx, &bowfin_host_custody_session);
}
#endif /* !BOWFIN_RT_V2_SHARED_OBJECT */

/*
 * Append one audit record to the fixed-capacity 4,096-entry session ring,
 * latching audit_truncated if the capacity ceiling is reached.
 */
static void bowfin_custody_push_audit(
    BowfinCustodySessionV2 *session,
    uint32_t kind,
    uint64_t subject_id,
    uint32_t aux
) {
    if (session->audit_len < BOWFIN_V2_MAX_AUDIT_EVENTS) {
        BowfinAuditEventV2 *ev = &session->audit_events[session->audit_len];
        ev->kind = kind;
        ev->aux = aux;
        ev->subject_id = subject_id;
        session->audit_len += 1u;
    } else {
        session->audit_truncated = 1u;
    }
}

/*
 * Evaluate an optional phase_gate callback at an explicit host-boundary seam,
 * recording BOWFIN_STATUS_HOST_FAILURE if the injected gate declines entry.
 */
static BowfinStatus bowfin_check_host_phase_gate(
    BowfinExecCtx *ctx,
    BowfinCustodySessionV2 *session,
    const BowfinHostOpsV2 *ops,
    uint32_t ordinal,
    uint64_t invocation,
    uint32_t phase,
    uint32_t stop_site_id
) {
    if (ops->phase_gate != NULL &&
        !ops->phase_gate(session, ordinal, invocation, phase)) {
        bowfin_rt_v2_prepare_stop_at(ctx, stop_site_id);
        ctx->stop_subkind = BOWFIN_STOP_SUBKIND_HOST_BOUNDARY_FAILURE;
        return BOWFIN_STATUS_HOST_FAILURE;
    }
    return BOWFIN_STATUS_OK;
}

/*
 * Link and unlink stack-allocated intrusive BowfinCleanupFrameV2 nodes across
 * active resource-bearing frames, failing closed if LIFO discipline or custody
 * pointer invariants are violated.
 */
BowfinStatus bowfin_rt_v2_push_cleanup_frame(
    BowfinExecCtx *ctx,
    BowfinCleanupFrameV2 *frame,
    uint32_t function_id
) {
    if (ctx == NULL || frame == NULL || ctx->custody_table == NULL ||
        ctx->host_ops == NULL || ctx->terminal_state_tag != 0u) {
        return BOWFIN_STATUS_INTERNAL_INTEGRITY;
    }
    frame->prev = (BowfinCleanupFrameV2 *)ctx->cleanup_frame_head;
    frame->function_id = function_id;
    frame->reserved_pad = 0u;
    ctx->cleanup_frame_head = (void *)frame;
    return BOWFIN_STATUS_OK;
}

BowfinStatus bowfin_rt_v2_pop_cleanup_frame(
    BowfinExecCtx *ctx,
    BowfinCleanupFrameV2 *frame
) {
    if (ctx == NULL || frame == NULL || ctx->cleanup_frame_head != (void *)frame) {
        return BOWFIN_STATUS_INTERNAL_INTEGRITY;
    }
    ctx->cleanup_frame_head = (void *)frame->prev;
    frame->prev = NULL;
    return BOWFIN_STATUS_OK;
}

static int bowfin_extract_session_and_ops(
    BowfinExecCtx *ctx,
    BowfinCustodySessionV2 **out_session,
    const BowfinHostOpsV2 **out_ops
) {
    if (ctx == NULL || ctx->custody_table == NULL || ctx->host_ops == NULL ||
        ctx->terminal_state_tag != 0u) {
        return 0;
    }
    *out_session = (BowfinCustodySessionV2 *)ctx->custody_table;
    *out_ops = (const BowfinHostOpsV2 *)ctx->host_ops;
    return 1;
}

/*
 * Resolve a generation-tagged 64-bit BowfinResourceHandleV2 against live
 * physical slots in BowfinCustodySessionV2, rejecting null, out-of-range,
 * vacated, or ABA-stale handles.
 */
static BowfinSensorSlotV2 *bowfin_lookup_live_sensor_slot(
    BowfinCustodySessionV2 *session,
    BowfinResourceHandleV2 handle
) {
    uint32_t slot_idx;
    uint32_t gen;
    BowfinSensorSlotV2 *slot;
    if (session == NULL || handle == BOWFIN_V2_RESOURCE_HANDLE_NULL) {
        return NULL;
    }
    slot_idx = (uint32_t)(handle & UINT64_C(0xFFFFFFFF));
    gen = (uint32_t)(handle >> 32);
    if (gen == 0u || slot_idx >= session->entries_high_water ||
        slot_idx >= BOWFIN_V2_MAX_CUSTODY_SLOTS) {
        return NULL;
    }
    slot = &session->slots[slot_idx];
    if (slot->occupied == 0u || slot->generation != gen) {
        return NULL;
    }
    return slot;
}

/*
 * Execute fixed release on a detached live Sensor handle, charging the exact
 * Machine::release_value (1) + Machine::release_sensor (1 + entries_high_water + 4)
 * fuel schedule at site_id before vacating the physical custody slot.
 */
static BowfinStatus bowfin_release_live_sensor_handle(
    BowfinExecCtx *ctx,
    BowfinCustodySessionV2 *session,
    const BowfinHostOpsV2 *ops,
    BowfinResourceHandleV2 handle,
    uint32_t site_id
) {
    BowfinStatus st;
    BowfinSensorSlotV2 *slot;
    uint32_t release_scan_units;
    uint64_t identity;

    if (session->current_cleanup_handle != BOWFIN_V2_RESOURCE_HANDLE_NULL) {
        return BOWFIN_STATUS_INTERNAL_INTEGRITY;
    }
    session->current_cleanup_handle = handle;

    /* 1. Machine::release_value work-cursor step charge. */
    st = bowfin_rt_v2_charge_fuel(ctx, 1u, site_id);
    if (st != BOWFIN_STATUS_OK) {
        return st;
    }

    /* 2. Machine::release_sensor entry + table-scan charges (1 + entries_high_water + 4). */
    if (session->entries_high_water > UINT32_MAX - 5u) {
        return BOWFIN_STATUS_INTERNAL_INTEGRITY;
    }
    release_scan_units = 5u + session->entries_high_water;
    st = bowfin_rt_v2_charge_fuel(ctx, release_scan_units, site_id);
    if (st != BOWFIN_STATUS_OK) {
        return st;
    }

    if ((session->grants_mask & BOWFIN_GRANT_RELEASE) == 0u || ops->sensor_release == NULL) {
        return BOWFIN_STATUS_INTERNAL_INTEGRITY;
    }
    slot = bowfin_lookup_live_sensor_slot(session, handle);
    if (slot == NULL || session->live_count == 0u) {
        return BOWFIN_STATUS_INTERNAL_INTEGRITY;
    }
    identity = slot->identity;

    bowfin_custody_push_audit(
        session,
        BOWFIN_AUDIT_RELEASE_ATTEMPT,
        identity,
        BOWFIN_TRUSTED_OP_SENSOR_RELEASE_V1
    );
    if (!ops->sensor_release(session, identity)) {
        bowfin_custody_push_audit(session, BOWFIN_AUDIT_RELEASE_FAILURE, identity, 0u);
        bowfin_rt_v2_prepare_stop_at(ctx, site_id);
        ctx->stop_subkind = BOWFIN_STOP_SUBKIND_HOST_RELEASE_FAILURE;
        return BOWFIN_STATUS_HOST_FAILURE;
    }

    /* Vacate the physical slot without shrinking entries_high_water. */
    slot->occupied = 0u;
    session->live_count -= 1u;
    session->current_cleanup_handle = BOWFIN_V2_RESOURCE_HANDLE_NULL;
    bowfin_custody_push_audit(session, BOWFIN_AUDIT_RELEASE_COMPLETE, identity, 0u);
    return BOWFIN_STATUS_OK;
}

/*
 * Clean up one lexical local or parameter Sensor slot at scope/return exit,
 * matching Machine::cleanup_owner:
 * - Always charges 1 fuel unit for the owner inspection.
 * - Returns BOWFIN_STATUS_OK immediately if ownership already transferred (0).
 * - Otherwise detaches the handle and runs fixed release.
 */
BowfinStatus bowfin_rt_v2_cleanup_sensor_slot(
    BowfinExecCtx *ctx,
    BowfinResourceHandleV2 *slot_handle,
    uint32_t site_id
) {
    BowfinCustodySessionV2 *session = NULL;
    const BowfinHostOpsV2 *ops = NULL;
    BowfinStatus st;
    BowfinResourceHandleV2 handle;

    if (slot_handle == NULL || !bowfin_extract_session_and_ops(ctx, &session, &ops)) {
        return BOWFIN_STATUS_INTERNAL_INTEGRITY;
    }
    st = bowfin_rt_v2_charge_fuel(ctx, 1u, site_id);
    if (st != BOWFIN_STATUS_OK) {
        return st;
    }
    handle = *slot_handle;
    if (handle == BOWFIN_V2_RESOURCE_HANDLE_NULL) {
        return BOWFIN_STATUS_OK;
    }
    *slot_handle = BOWFIN_V2_RESOURCE_HANDLE_NULL;
    return bowfin_release_live_sensor_handle(ctx, session, ops, handle, site_id);
}

/*
 * Clean up one resource-bearing Result local or parameter slot at scope/return
 * exit, matching Machine::cleanup_owner on Value::Result in Domain::Ordinary:
 * charges 1 fuel unit and verifies the Result value was consumed/transferred.
 */
BowfinStatus bowfin_rt_v2_cleanup_transferred_result_slot(
    BowfinExecCtx *ctx,
    uint8_t is_transferred,
    uint32_t site_id
) {
    BowfinCustodySessionV2 *session = NULL;
    const BowfinHostOpsV2 *ops = NULL;
    BowfinStatus st;

    if (!bowfin_extract_session_and_ops(ctx, &session, &ops)) {
        return BOWFIN_STATUS_INTERNAL_INTEGRITY;
    }
    st = bowfin_rt_v2_charge_fuel(ctx, 1u, site_id);
    if (st != BOWFIN_STATUS_OK) {
        return st;
    }
    return is_transferred != 0u
        ? BOWFIN_STATUS_OK
        : BOWFIN_STATUS_INTERNAL_INTEGRITY;
}

static const BowfinTrustedInvocationMetaV2 *bowfin_lookup_trusted_invocation(
    const BowfinModuleMetaV2 *meta,
    uint32_t ordinal,
    uint32_t cur_fn_id,
    uint32_t expected_binding
) {
    const BowfinTrustedInvocationMetaV2 *row;
    if (meta == NULL || meta->has_trusted_profile == 0u ||
        meta->trusted_invocations == NULL ||
        ordinal >= meta->trusted_invocation_count) {
        return NULL;
    }
    row = &meta->trusted_invocations[ordinal];
    if (row->ordinal != ordinal || row->function_id != cur_fn_id ||
        row->op_binding != expected_binding) {
        return NULL;
    }
    return row;
}

static BowfinStatus bowfin_charge_invoke_selected_scans(
    BowfinExecCtx *ctx,
    const BowfinCustodySessionV2 *session,
    uint32_t site_id
) {
    uint64_t scans = UINT64_C(9) + UINT64_C(8) * (uint64_t)session->entries_high_water;
    if (scans > (uint64_t)UINT32_MAX) {
        return BOWFIN_STATUS_INTERNAL_INTEGRITY;
    }
    return bowfin_rt_v2_charge_fuel(ctx, (uint32_t)scans, site_id);
}

/*
 * Execute approved trusted open invocation at ordinal inside cur_fn_id,
 * reserving the receiving physical slot up front so no post-open failure can
 * create an untracked ownership gap.
 */
BowfinStatus bowfin_rt_v2_trusted_open(
    BowfinExecCtx *ctx,
    const BowfinModuleMetaV2 *meta,
    uint32_t ordinal,
    uint32_t cur_fn_id,
    uint8_t *out_tag,
    BowfinResourceHandleV2 *out_handle,
    int64_t *out_err
) {
    BowfinCustodySessionV2 *session = NULL;
    const BowfinHostOpsV2 *ops = NULL;
    const BowfinTrustedInvocationMetaV2 *row;
    BowfinStatus st;
    uint64_t invocation;
    uint64_t expected_sensor;
    uint32_t slot_idx = 0u;
    BowfinResourceHandleV2 fresh_handle = BOWFIN_V2_RESOURCE_HANDLE_NULL;
    uint8_t tag = 255u;
    int64_t err_code = INT64_C(0);

    if (out_tag == NULL || out_handle == NULL || out_err == NULL ||
        !bowfin_extract_session_and_ops(ctx, &session, &ops) ||
        session->pending_finish_active != 0u ||
        session->pending_open_active != 0u ||
        ops->sensor_open == NULL) {
        return BOWFIN_STATUS_INTERNAL_INTEGRITY;
    }
    row = bowfin_lookup_trusted_invocation(
        meta,
        ordinal,
        cur_fn_id,
        BOWFIN_TRUSTED_OP_SENSOR_OPEN_V1
    );
    if (row == NULL) {
        return BOWFIN_STATUS_INTERNAL_INTEGRITY;
    }

    st = bowfin_charge_invoke_selected_scans(ctx, session, row->call_stop_site_id);
    if (st != BOWFIN_STATUS_OK) {
        return st;
    }

    if ((session->grants_mask & BOWFIN_GRANT_OPEN) == 0u ||
        (session->grants_mask & BOWFIN_GRANT_RELEASE) == 0u) {
        return BOWFIN_STATUS_INTERNAL_INTEGRITY;
    }
    if (session->live_count >= session->sensor_limit) {
        bowfin_rt_v2_prepare_stop_at(ctx, row->call_stop_site_id);
        ctx->stop_subkind = BOWFIN_STOP_SUBKIND_LIVE_SENSOR_COUNT;
        return BOWFIN_STATUS_LIMIT_STORAGE;
    }
    if (session->next_invocation == UINT64_MAX || session->next_sensor == UINT64_MAX) {
        return BOWFIN_STATUS_INTERNAL_INTEGRITY;
    }

    while (slot_idx < session->entries_high_water &&
           session->slots[slot_idx].occupied != 0u) {
        slot_idx += 1u;
    }
    if (slot_idx >= BOWFIN_V2_MAX_CUSTODY_SLOTS ||
        session->slots[slot_idx].generation == UINT32_MAX) {
        return BOWFIN_STATUS_INTERNAL_INTEGRITY;
    }

    invocation = session->next_invocation;
    expected_sensor = session->next_sensor;

    st = bowfin_check_host_phase_gate(
        ctx,
        session,
        ops,
        ordinal,
        invocation,
        BOWFIN_HOST_PHASE_BEFORE_HANDOFF,
        row->call_stop_site_id
    );
    if (st != BOWFIN_STATUS_OK) {
        return st;
    }

    session->next_invocation = invocation + UINT64_C(1);

    st = bowfin_check_host_phase_gate(
        ctx,
        session,
        ops,
        ordinal,
        invocation,
        BOWFIN_HOST_PHASE_HANDOFF_ACCEPTED,
        row->call_stop_site_id
    );
    if (st != BOWFIN_STATUS_OK) {
        return st;
    }
    st = bowfin_check_host_phase_gate(
        ctx,
        session,
        ops,
        ordinal,
        invocation,
        BOWFIN_HOST_PHASE_BEFORE_ATTEMPT,
        row->call_stop_site_id
    );
    if (st != BOWFIN_STATUS_OK) {
        return st;
    }

    bowfin_custody_push_audit(
        session,
        BOWFIN_AUDIT_ATTEMPT,
        invocation,
        BOWFIN_TRUSTED_OP_SENSOR_OPEN_V1
    );
    if (!ops->sensor_open(session, expected_sensor, &tag, &err_code)) {
        return BOWFIN_STATUS_INTERNAL_INTEGRITY;
    }

    if (tag == 0u) {
        BowfinSensorSlotV2 *slot = &session->slots[slot_idx];
        if (slot_idx == session->entries_high_water) {
            session->entries_high_water += 1u;
        }
        slot->generation += 1u;
        slot->occupied = 1u;
        slot->identity = expected_sensor;
        session->next_sensor = expected_sensor + UINT64_C(1);
        session->live_count += 1u;
        fresh_handle = ((uint64_t)slot_idx) | (((uint64_t)slot->generation) << 32);
        session->pending_open_active = 1u;
        session->pending_open_ordinal = ordinal;
        session->pending_open_handle = fresh_handle;
        bowfin_custody_push_audit(session, BOWFIN_AUDIT_RECEIVED, invocation, 0u);
    } else if (tag == 1u && (err_code == INT64_C(1) || err_code == INT64_C(3))) {
        bowfin_custody_push_audit(session, BOWFIN_AUDIT_RECEIVED, invocation, 1u);
    } else {
        bowfin_custody_push_audit(session, BOWFIN_AUDIT_RECEIVED, invocation, (uint32_t)tag);
        return BOWFIN_STATUS_INTERNAL_INTEGRITY;
    }

    st = bowfin_check_host_phase_gate(
        ctx,
        session,
        ops,
        ordinal,
        invocation,
        BOWFIN_HOST_PHASE_BEFORE_DELIVERY,
        row->call_stop_site_id
    );
    if (st != BOWFIN_STATUS_OK) {
        return st;
    }

    if (tag == 0u) {
        *out_tag = 0u;
        *out_handle = fresh_handle;
        *out_err = INT64_C(1);
        session->pending_open_active = 0u;
        session->pending_open_ordinal = BOWFIN_V2_NO_SITE_ID;
        session->pending_open_handle = BOWFIN_V2_RESOURCE_HANDLE_NULL;
    } else {
        *out_tag = 1u;
        *out_handle = BOWFIN_V2_RESOURCE_HANDLE_NULL;
        *out_err = err_code;
    }

    bowfin_custody_push_audit(session, BOWFIN_AUDIT_PUBLISHED, invocation, (uint32_t)tag);
    return BOWFIN_STATUS_OK;
}

/*
 * Execute approved borrowed trusted read invocation against live sensor_ref
 * without consuming or invalidating the caller's Sensor handle.
 */
BowfinStatus bowfin_rt_v2_trusted_read(
    BowfinExecCtx *ctx,
    const BowfinModuleMetaV2 *meta,
    uint32_t ordinal,
    uint32_t cur_fn_id,
    const BowfinResourceHandleV2 *sensor_ref,
    uint8_t *out_tag,
    int64_t *out_reading,
    int64_t *out_err
) {
    BowfinCustodySessionV2 *session = NULL;
    const BowfinHostOpsV2 *ops = NULL;
    const BowfinTrustedInvocationMetaV2 *row;
    const BowfinSensorSlotV2 *slot;
    BowfinStatus st;
    uint64_t invocation;
    uint8_t tag = 255u;
    int64_t val = INT64_C(0);

    if (sensor_ref == NULL || out_tag == NULL || out_reading == NULL || out_err == NULL ||
        !bowfin_extract_session_and_ops(ctx, &session, &ops) ||
        session->pending_finish_active != 0u ||
        session->pending_open_active != 0u ||
        ops->sensor_read == NULL) {
        return BOWFIN_STATUS_INTERNAL_INTEGRITY;
    }
    row = bowfin_lookup_trusted_invocation(
        meta,
        ordinal,
        cur_fn_id,
        BOWFIN_TRUSTED_OP_SENSOR_READ_V1
    );
    if (row == NULL) {
        return BOWFIN_STATUS_INTERNAL_INTEGRITY;
    }

    st = bowfin_charge_invoke_selected_scans(ctx, session, row->call_stop_site_id);
    if (st != BOWFIN_STATUS_OK) {
        return st;
    }

    if ((session->grants_mask & BOWFIN_GRANT_READ) == 0u) {
        return BOWFIN_STATUS_INTERNAL_INTEGRITY;
    }
    slot = bowfin_lookup_live_sensor_slot(session, *sensor_ref);
    if (slot == NULL || session->next_invocation == UINT64_MAX) {
        return BOWFIN_STATUS_INTERNAL_INTEGRITY;
    }

    invocation = session->next_invocation;
    st = bowfin_check_host_phase_gate(
        ctx,
        session,
        ops,
        ordinal,
        invocation,
        BOWFIN_HOST_PHASE_BEFORE_HANDOFF,
        row->call_stop_site_id
    );
    if (st != BOWFIN_STATUS_OK) {
        return st;
    }

    session->next_invocation = invocation + UINT64_C(1);

    st = bowfin_check_host_phase_gate(
        ctx,
        session,
        ops,
        ordinal,
        invocation,
        BOWFIN_HOST_PHASE_HANDOFF_ACCEPTED,
        row->call_stop_site_id
    );
    if (st != BOWFIN_STATUS_OK) {
        return st;
    }
    st = bowfin_check_host_phase_gate(
        ctx,
        session,
        ops,
        ordinal,
        invocation,
        BOWFIN_HOST_PHASE_BEFORE_ATTEMPT,
        row->call_stop_site_id
    );
    if (st != BOWFIN_STATUS_OK) {
        return st;
    }

    bowfin_custody_push_audit(
        session,
        BOWFIN_AUDIT_ATTEMPT,
        invocation,
        BOWFIN_TRUSTED_OP_SENSOR_READ_V1
    );
    if (!ops->sensor_read(session, slot->identity, &tag, &val)) {
        return BOWFIN_STATUS_INTERNAL_INTEGRITY;
    }
    bowfin_custody_push_audit(session, BOWFIN_AUDIT_RECEIVED, invocation, (uint32_t)tag);

    if (!((tag == 0u && val >= INT64_C(0) && val <= INT64_C(4095)) ||
          (tag == 1u && (val == INT64_C(2) || val == INT64_C(3))))) {
        return BOWFIN_STATUS_INTERNAL_INTEGRITY;
    }

    st = bowfin_check_host_phase_gate(
        ctx,
        session,
        ops,
        ordinal,
        invocation,
        BOWFIN_HOST_PHASE_BEFORE_DELIVERY,
        row->call_stop_site_id
    );
    if (st != BOWFIN_STATUS_OK) {
        return st;
    }

    if (tag == 0u) {
        *out_tag = 0u;
        *out_reading = val;
        *out_err = INT64_C(1);
    } else {
        *out_tag = 1u;
        *out_reading = INT64_C(0);
        *out_err = val;
    }

    bowfin_custody_push_audit(session, BOWFIN_AUDIT_PUBLISHED, invocation, (uint32_t)tag);
    return BOWFIN_STATUS_OK;
}

/*
 * Execute approved consuming trusted finish invocation, transferring sole-holder
 * responsibility across Reserved -> Consumed -> Attempted -> OutcomeProtected
 * -> ReleasePending -> Releasing -> Released -> Delivered phases.
 */
BowfinStatus bowfin_rt_v2_trusted_finish(
    BowfinExecCtx *ctx,
    const BowfinModuleMetaV2 *meta,
    uint32_t ordinal,
    uint32_t cur_fn_id,
    BowfinResourceHandleV2 sensor_handle,
    uint8_t *out_tag,
    int64_t *out_receipt,
    int64_t *out_err
) {
    BowfinCustodySessionV2 *session = NULL;
    const BowfinHostOpsV2 *ops = NULL;
    const BowfinTrustedInvocationMetaV2 *row;
    const BowfinSensorSlotV2 *slot;
    BowfinStatus st;
    uint64_t invocation;
    uint64_t sensor_identity;
    uint8_t tag = 255u;
    int64_t val = INT64_C(0);
    uint8_t prefix_units = 0u;

    if (out_tag == NULL || out_receipt == NULL || out_err == NULL ||
        !bowfin_extract_session_and_ops(ctx, &session, &ops) ||
        session->pending_finish_active != 0u ||
        session->pending_open_active != 0u ||
        ops->sensor_finish == NULL) {
        return BOWFIN_STATUS_INTERNAL_INTEGRITY;
    }
    row = bowfin_lookup_trusted_invocation(
        meta,
        ordinal,
        cur_fn_id,
        BOWFIN_TRUSTED_OP_SENSOR_FINISH_V1
    );
    if (row == NULL ||
        row->cleanup_stop_site_id == BOWFIN_V2_NO_SITE_ID ||
        row->deliver_stop_site_id == BOWFIN_V2_NO_SITE_ID) {
        return BOWFIN_STATUS_INTERNAL_INTEGRITY;
    }

    /* 1. invoke_selected metadata scan charges at call_stop_site_id. */
    st = bowfin_charge_invoke_selected_scans(ctx, session, row->call_stop_site_id);
    if (st != BOWFIN_STATUS_OK) {
        return st;
    }

    if ((session->grants_mask & BOWFIN_GRANT_FINISH) == 0u ||
        (session->grants_mask & BOWFIN_GRANT_RELEASE) == 0u) {
        return BOWFIN_STATUS_INTERNAL_INTEGRITY;
    }
    slot = bowfin_lookup_live_sensor_slot(session, sensor_handle);
    if (slot == NULL || session->next_invocation == UINT64_MAX) {
        return BOWFIN_STATUS_INTERNAL_INTEGRITY;
    }
    sensor_identity = slot->identity;
    invocation = session->next_invocation;

    /*
     * 2. completion_prepare -> CompletionPhase::Reserved, followed by
     *    completion_consume -> BeforeHandoff gate -> temporary_take 1-fuel
     *    charge -> atomic sole-holder transfer to CompletionPhase::Consumed.
     */
    session->pending_finish_active = 1u;
    session->pending_finish_phase = BOWFIN_FINISH_PHASE_RESERVED;
    session->pending_finish_ordinal = ordinal;
    session->pending_finish_handle = BOWFIN_V2_RESOURCE_HANDLE_NULL;
    session->protected_finish_present = 0u;
    session->pending_finish_prefix_units = 0u;

    st = bowfin_check_host_phase_gate(
        ctx,
        session,
        ops,
        ordinal,
        invocation,
        BOWFIN_HOST_PHASE_BEFORE_HANDOFF,
        row->call_stop_site_id
    );
    if (st != BOWFIN_STATUS_OK) {
        return st;
    }

    st = bowfin_rt_v2_charge_fuel(ctx, 1u, row->call_stop_site_id);
    if (st != BOWFIN_STATUS_OK) {
        return st;
    }
    session->pending_finish_handle = sensor_handle;
    session->pending_finish_phase = BOWFIN_FINISH_PHASE_CONSUMED;

    st = bowfin_check_host_phase_gate(
        ctx,
        session,
        ops,
        ordinal,
        invocation,
        BOWFIN_HOST_PHASE_HANDOFF_ACCEPTED,
        row->call_stop_site_id
    );
    if (st != BOWFIN_STATUS_OK) {
        return st;
    }

    /* 3. Action::CompletionAttempt charge (1 fuel unit) and finish binding. */
    st = bowfin_rt_v2_charge_fuel(ctx, 1u, row->call_stop_site_id);
    if (st != BOWFIN_STATUS_OK) {
        return st;
    }

    st = bowfin_check_host_phase_gate(
        ctx,
        session,
        ops,
        ordinal,
        invocation,
        BOWFIN_HOST_PHASE_BEFORE_ATTEMPT,
        row->call_stop_site_id
    );
    if (st != BOWFIN_STATUS_OK) {
        return st;
    }

    session->next_invocation = invocation + UINT64_C(1);
    session->pending_finish_phase = BOWFIN_FINISH_PHASE_ATTEMPTED;

    bowfin_custody_push_audit(
        session,
        BOWFIN_AUDIT_ATTEMPT,
        invocation,
        BOWFIN_TRUSTED_OP_SENSOR_FINISH_V1
    );
    if (!ops->sensor_finish(session, sensor_identity, &tag, &val, &prefix_units)) {
        return BOWFIN_STATUS_INTERNAL_INTEGRITY;
    }
    if (prefix_units != 0u) {
        session->pending_finish_prefix_units = prefix_units;
        bowfin_custody_push_audit(
            session,
            BOWFIN_AUDIT_FINISH_PREFIX,
            invocation,
            (uint32_t)prefix_units
        );
    }
    bowfin_custody_push_audit(session, BOWFIN_AUDIT_RECEIVED, invocation, (uint32_t)tag);

    if (!((tag == 0u && val == INT64_C(1)) || (tag == 1u && val == INT64_C(3)))) {
        return BOWFIN_STATUS_INTERNAL_INTEGRITY;
    }
    session->protected_finish_tag = tag;
    session->protected_finish_val = val;
    session->protected_finish_present = 1u;
    session->pending_finish_phase = BOWFIN_FINISH_PHASE_OUTCOME_PROTECTED;
    bowfin_custody_push_audit(
        session,
        BOWFIN_AUDIT_FINISH_PROTECTED,
        invocation,
        (uint32_t)tag
    );
    session->pending_finish_phase = BOWFIN_FINISH_PHASE_RELEASE_PENDING;

    st = bowfin_check_host_phase_gate(
        ctx,
        session,
        ops,
        ordinal,
        invocation,
        BOWFIN_HOST_PHASE_AFTER_PROTECTION,
        row->call_stop_site_id
    );
    if (st != BOWFIN_STATUS_OK) {
        return st;
    }

    /*
     * 4. Action::CompletionRelease at cleanup_stop_site_id:
     *    1 fuel unit for completion_release + fixed release on sensor_handle.
     */
    st = bowfin_rt_v2_charge_fuel(ctx, 1u, row->cleanup_stop_site_id);
    if (st != BOWFIN_STATUS_OK) {
        return st;
    }
    session->pending_finish_phase = BOWFIN_FINISH_PHASE_RELEASING;
    session->pending_finish_handle = BOWFIN_V2_RESOURCE_HANDLE_NULL;
    st = bowfin_release_live_sensor_handle(
        ctx,
        session,
        ops,
        sensor_handle,
        row->cleanup_stop_site_id
    );
    if (st != BOWFIN_STATUS_OK) {
        return st;
    }
    session->pending_finish_phase = BOWFIN_FINISH_PHASE_RELEASED;

    /*
     * 5. Action::CompletionDeliver at deliver_stop_site_id:
     *    1 fuel unit before publishing the protected ordinary Result outcome.
     */
    st = bowfin_rt_v2_charge_fuel(ctx, 1u, row->deliver_stop_site_id);
    if (st != BOWFIN_STATUS_OK) {
        return st;
    }

    st = bowfin_check_host_phase_gate(
        ctx,
        session,
        ops,
        ordinal,
        invocation,
        BOWFIN_HOST_PHASE_BEFORE_DELIVERY,
        row->deliver_stop_site_id
    );
    if (st != BOWFIN_STATUS_OK) {
        return st;
    }

    if (session->protected_finish_tag == 0u) {
        *out_tag = 0u;
        *out_receipt = session->protected_finish_val;
        *out_err = INT64_C(1);
    } else {
        *out_tag = 1u;
        *out_receipt = INT64_C(1);
        *out_err = session->protected_finish_val;
    }
    session->pending_finish_phase = BOWFIN_FINISH_PHASE_DELIVERED;
    bowfin_custody_push_audit(
        session,
        BOWFIN_AUDIT_PUBLISHED,
        invocation,
        (uint32_t)session->protected_finish_tag
    );
    session->pending_finish_active = 0u;
    session->pending_finish_phase = BOWFIN_FINISH_PHASE_NONE;
    session->protected_finish_present = 0u;
    session->pending_finish_prefix_units = 0u;
    session->pending_finish_ordinal = BOWFIN_V2_NO_SITE_ID;
    session->protected_finish_tag = 0u;
    session->protected_finish_val = INT64_C(0);
    return BOWFIN_STATUS_OK;
}
