/*
 * BED-038 Stage N2 Replaceable Host Runtime Adapter (bowfin_rt_v2.c, BowfinAbiV2 v4).
 *
 * Implements:
 * 1. Versioned bowfin_rt_v2_* accounting, depth, call-trace unwind, return
 *    export-site tracking, and 128-bit range-trap primitives called by Direct
 *    LLVM and Restricted C17.
 * 2. Fixed-capacity Stage N2B-2 retained native custody (BowfinCustodySessionV2
 *    and stack-allocated BowfinCleanupFrameV2) plus deterministic sensor-demo
 *    open, read, finish, cleanup-only release bindings, explicit completion
 *    and open-receipt phase tracking, and bounded physical-failure phase gates
 *    with zero dynamic custody allocation inside the runtime.
 * 3. Static read-only BowfinRuntimeHandshakeV2 layout descriptor for fail-closed
 *    in-process dlopen ABI and size verification.
 * 4. Root invocation harness (bowfin_rt_v2_invoke_root) matching
 *    Machine::start -> Machine::enter -> Machine::result_export and
 *    ExecutionSession custody retention.
 * 5. render.rs-identical bounded value and diagnostic rendering plus optional
 *    --machine-receipt structured verification output.
 */
/*
 * Force MinGW-w64 ANSI-compliant C99/C17 printf format specifiers before any
 * CRT header (including <stddef.h> and <stdint.h> via bowfin_rt_v2.h -> <_mingw.h>)
 * is included so PRId64 and PRIu64 never trip -Werror=format across MSVCRT and
 * UCRT MinGW-w64 toolchains. Guard against predefinition on UCRT builds.
 */
#ifdef __MINGW32__
#ifdef __USE_MINGW_ANSI_STDIO
#undef __USE_MINGW_ANSI_STDIO
#endif
#define __USE_MINGW_ANSI_STDIO 1
#endif

#include "bowfin_rt_v2.h"

#ifndef BOWFIN_RT_V2_SHARED_OBJECT
#include <errno.h>
#include <inttypes.h>
#include <limits.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#ifdef _WIN32
#include <fcntl.h>
#include <io.h>
#endif


#define BOWFIN_V2_DEFAULT_STEPS UINT64_C(1000000)
#define BOWFIN_V2_DEFAULT_CALL_DEPTH 64u
#define BOWFIN_V2_DEFAULT_EXPR_DEPTH 64u
#define BOWFIN_V2_DEFAULT_TRACE_DEPTH 16u
#define BOWFIN_V2_DEFAULT_RENDERED_OUTPUT ((size_t)65536u)

#define BOWFIN_V2_MAX_STEPS UINT64_C(100000000)
#define BOWFIN_V2_MAX_CALL_DEPTH 256u
#define BOWFIN_V2_MAX_EXPR_DEPTH 128u
#define BOWFIN_V2_MAX_TRACE_DEPTH 64u
#define BOWFIN_V2_MAX_RENDERED_OUTPUT ((size_t)1048576u)
#endif

BOWFIN_RT_V2_SESSION_EXPORT const BowfinRuntimeHandshakeV2 bowfin_v2_runtime_handshake = {
    BOWFIN_ABI_V2_VERSION,
    (uint32_t)sizeof(BowfinExecCtx),
    (uint32_t)_Alignof(BowfinExecCtx),
    (uint32_t)sizeof(BowfinModuleMetaV2),
    (uint32_t)sizeof(BowfinCustodySessionV2),
    (uint32_t)_Alignof(BowfinCustodySessionV2),
    BOWFIN_V2_MAX_CUSTODY_SLOTS,
    BOWFIN_V2_MAX_AUDIT_EVENTS
};

BOWFIN_RT_V2_SESSION_EXPORT int bowfin_rt_v2_n2b_slots_are_zeroed(const BowfinExecCtx *ctx) {
    if (ctx == NULL) {
        return 0;
    }
    return ctx->cleanup_frame_head == NULL &&
           ctx->custody_table == NULL &&
           ctx->host_ops == NULL &&
           ctx->terminal_state_tag == 0u &&
           ctx->stop_subkind == 0u;
}

static int bowfin_rt_v2_ctx_custody_shape_valid(const BowfinExecCtx *ctx) {
    if (ctx == NULL || ctx->terminal_state_tag != 0u || ctx->stop_subkind != 0u) {
        return 0;
    }
    if (ctx->custody_table == NULL && ctx->host_ops == NULL) {
        return ctx->cleanup_frame_head == NULL;
    }
    return ctx->custody_table != NULL && ctx->host_ops != NULL;
}

BOWFIN_RT_V2_SESSION_EXPORT void bowfin_rt_v2_ctx_init(
    BowfinExecCtx *ctx,
    uint64_t steps,
    uint32_t call_depth_limit,
    uint32_t expr_depth_limit,
    uint32_t trace_limit
) {
    size_t i;
    if (ctx == NULL) {
        return;
    }
    ctx->fuel_remaining = steps;
    ctx->fuel_spent = UINT64_C(0);
    ctx->call_depth = 0u;
    ctx->call_depth_limit = call_depth_limit;
    ctx->expr_depth_limit = expr_depth_limit;
    ctx->stop_site_id = BOWFIN_V2_NO_SITE_ID;
    ctx->trap_value_lo = UINT64_C(0);
    ctx->trap_value_hi = INT64_C(0);
    ctx->trace_limit = trace_limit <= BOWFIN_V2_TRACE_CAPACITY
        ? trace_limit
        : BOWFIN_V2_TRACE_CAPACITY;
    ctx->trace_len = 0u;
    ctx->trace_truncated = 0u;
    ctx->trace_pad[0] = 0u;
    ctx->trace_pad[1] = 0u;
    ctx->trace_pad[2] = 0u;
    ctx->trace_align_pad = 0u;
    for (i = 0u; i < BOWFIN_V2_TRACE_CAPACITY; ++i) {
        ctx->trace_call_sites[i] = BOWFIN_V2_NO_SITE_ID;
    }
    ctx->cleanup_frame_head = NULL;
    ctx->custody_table = NULL;
    ctx->host_ops = NULL;
    ctx->terminal_state_tag = 0u;
    ctx->stop_subkind = BOWFIN_STOP_SUBKIND_NONE;
}

/* --- Deterministic sensor-demo host bindings & fixed-capacity custody --- */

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

BOWFIN_RT_V2_SESSION_EXPORT int bowfin_rt_v2_ctx_bind_sensor_demo(
    BowfinExecCtx *ctx,
    BowfinCustodySessionV2 *session
) {
    return bowfin_rt_v2_ctx_bind_host_ops(ctx, session, &BOWFIN_SENSOR_DEMO_HOST_OPS);
}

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

static void bowfin_rt_v2_prepare_stop(BowfinExecCtx *ctx, uint32_t site_id) {
    ctx->stop_site_id = site_id;
    ctx->trace_len = 0u;
    ctx->trace_truncated = 0u;
}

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
        bowfin_rt_v2_prepare_stop(ctx, stop_site_id);
        ctx->stop_subkind = BOWFIN_STOP_SUBKIND_HOST_BOUNDARY_FAILURE;
        return BOWFIN_STATUS_HOST_FAILURE;
    }
    return BOWFIN_STATUS_OK;
}

BowfinStatus bowfin_rt_v2_charge_fuel(BowfinExecCtx *ctx, uint32_t units, uint32_t site_id) {
    uint64_t amount = (uint64_t)units;
    if (ctx == NULL || units == 0u) {
        return BOWFIN_STATUS_INTERNAL_INTEGRITY;
    }
    if (ctx->fuel_remaining < amount) {
        uint64_t rem = ctx->fuel_remaining;
        if ((UINT64_MAX - ctx->fuel_spent) >= rem) {
            ctx->fuel_spent += rem;
            ctx->fuel_remaining = UINT64_C(0);
        }
        bowfin_rt_v2_prepare_stop(ctx, site_id);
        return BOWFIN_STATUS_LIMIT_FUEL;
    }
    if ((UINT64_MAX - ctx->fuel_spent) < amount) {
        bowfin_rt_v2_prepare_stop(ctx, site_id);
        return BOWFIN_STATUS_LIMIT_FUEL;
    }
    ctx->fuel_remaining -= amount;
    ctx->fuel_spent += amount;
    return BOWFIN_STATUS_OK;
}

BowfinStatus bowfin_rt_v2_check_expr_depth(BowfinExecCtx *ctx, uint32_t depth, uint32_t site_id) {
    if (ctx == NULL || depth == 0u) {
        return BOWFIN_STATUS_INTERNAL_INTEGRITY;
    }
    if (depth > ctx->expr_depth_limit) {
        bowfin_rt_v2_prepare_stop(ctx, site_id);
        return BOWFIN_STATUS_LIMIT_EXPR_DEPTH;
    }
    return BOWFIN_STATUS_OK;
}

BowfinStatus bowfin_rt_v2_check_call_depth(BowfinExecCtx *ctx, uint32_t site_id) {
    if (ctx == NULL) {
        return BOWFIN_STATUS_INTERNAL_INTEGRITY;
    }
    if (ctx->call_depth >= ctx->call_depth_limit) {
        bowfin_rt_v2_prepare_stop(ctx, site_id);
        return BOWFIN_STATUS_LIMIT_CALL_DEPTH;
    }
    return BOWFIN_STATUS_OK;
}

BowfinStatus bowfin_rt_v2_enter_frame(BowfinExecCtx *ctx) {
    if (!bowfin_rt_v2_ctx_custody_shape_valid(ctx) || ctx->call_depth == UINT32_MAX) {
        return BOWFIN_STATUS_INTERNAL_INTEGRITY;
    }
    ctx->call_depth += 1u;
    return BOWFIN_STATUS_OK;
}

void bowfin_rt_v2_leave_frame_ok(BowfinExecCtx *ctx) {
    if (ctx != NULL && ctx->call_depth > 0u) {
        ctx->call_depth -= 1u;
    }
}

void bowfin_rt_v2_leave_frame_err(BowfinExecCtx *ctx, uint32_t call_site_id) {
    if (ctx == NULL) {
        return;
    }
    if (ctx->trace_len < ctx->trace_limit && ctx->trace_len < BOWFIN_V2_TRACE_CAPACITY) {
        ctx->trace_call_sites[ctx->trace_len] = call_site_id;
        ctx->trace_len += 1u;
    } else {
        ctx->trace_truncated = 1u;
    }
    if (ctx->call_depth > 0u) {
        ctx->call_depth -= 1u;
    }
}

/*
 * Record the completing Return or ForwardError stop-site index right before
 * returning BOWFIN_STATUS_OK so bowfin_rt_v2_invoke_root can charge the
 * post-frame root Result export step at the exact outermost return origin.
 */
void bowfin_rt_v2_note_return_site(BowfinExecCtx *ctx, uint32_t site_id) {
    if (ctx != NULL) {
        ctx->trap_value_lo = (uint64_t)site_id;
    }
}

BowfinStatus bowfin_rt_v2_trap_range(
    BowfinExecCtx *ctx,
    uint32_t site_id,
    uint64_t trap_lo,
    int64_t trap_hi
) {
    if (ctx == NULL) {
        return BOWFIN_STATUS_INTERNAL_INTEGRITY;
    }
    bowfin_rt_v2_prepare_stop(ctx, site_id);
    ctx->trap_value_lo = trap_lo;
    ctx->trap_value_hi = trap_hi;
    return BOWFIN_STATUS_TRAP_RANGE;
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
        bowfin_rt_v2_prepare_stop(ctx, site_id);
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
        bowfin_rt_v2_prepare_stop(ctx, row->call_stop_site_id);
        ctx->stop_subkind = BOWFIN_STOP_SUBKIND_LIVE_SENSOR_COUNT;
        return BOWFIN_STATUS_LIMIT_STORAGE;
    }
    if (session->next_invocation == UINT64_MAX || session->next_sensor == UINT64_MAX) {
        return BOWFIN_STATUS_INTERNAL_INTEGRITY;
    }

    /* Pre-locate and verify the receiving physical custody slot before dispatch
     * so no fallible table check can create an ownership gap after open succeeds. */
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

BOWFIN_RT_V2_SESSION_EXPORT BowfinStatus bowfin_rt_v2_invoke_root(
    BowfinExecCtx *ctx,
    const BowfinModuleMetaV2 *meta,
    void *out_ret
) {
    BowfinStatus st;
    if (ctx == NULL || meta == NULL || meta->abi_version != BOWFIN_ABI_V2_VERSION ||
        meta->root_thunk == NULL || ctx->call_depth != 0u ||
        meta->root_ret_bytes > BOWFIN_V2_MAX_ROOT_RET_BYTES ||
        meta->root_ret_kind == BOWFIN_RET_KIND_RESOURCE) {
        return BOWFIN_STATUS_INTERNAL_INTEGRITY;
    }
    if (meta->has_trusted_profile == 0u) {
        if (!bowfin_rt_v2_n2b_slots_are_zeroed(ctx)) {
            return BOWFIN_STATUS_INTERNAL_INTEGRITY;
        }
    } else if (meta->has_trusted_profile == 1u) {
        if (ctx->custody_table == NULL || ctx->host_ops == NULL ||
            ctx->cleanup_frame_head != NULL || ctx->terminal_state_tag != 0u ||
            ctx->stop_subkind != 0u) {
            return BOWFIN_STATUS_INTERNAL_INTEGRITY;
        }
    } else {
        return BOWFIN_STATUS_INTERNAL_INTEGRITY;
    }
    if (meta->root_ret_kind == BOWFIN_RET_KIND_VOID) {
        if (out_ret != NULL || meta->root_ret_bytes != 0u) {
            return BOWFIN_STATUS_INTERNAL_INTEGRITY;
        }
    } else if (out_ret == NULL || meta->root_ret_bytes == 0u) {
        return BOWFIN_STATUS_INTERNAL_INTEGRITY;
    }

    st = bowfin_rt_v2_charge_fuel(ctx, 1u, meta->root_fuel_site_id);
    if (st != BOWFIN_STATUS_OK) {
        if (meta->has_trusted_profile != 0u) {
            ctx->terminal_state_tag = st;
        }
        return st;
    }
    st = bowfin_rt_v2_check_call_depth(ctx, meta->root_call_depth_site_id);
    if (st != BOWFIN_STATUS_OK) {
        if (meta->has_trusted_profile != 0u) {
            ctx->terminal_state_tag = st;
        }
        return st;
    }
    st = bowfin_rt_v2_enter_frame(ctx);
    if (st != BOWFIN_STATUS_OK) {
        if (meta->has_trusted_profile != 0u) {
            ctx->terminal_state_tag = st;
        }
        return st;
    }

    ctx->trap_value_lo = UINT64_C(0);
    st = meta->root_thunk(ctx, out_ret);
    if (st == BOWFIN_STATUS_OK) {
        uint32_t export_site_id = (uint32_t)ctx->trap_value_lo;
        ctx->trap_value_lo = UINT64_C(0);
        bowfin_rt_v2_leave_frame_ok(ctx);
        if (ctx->call_depth != 0u) {
            return BOWFIN_STATUS_INTERNAL_INTEGRITY;
        }
        if (meta->has_trusted_profile == 0u) {
            if (!bowfin_rt_v2_n2b_slots_are_zeroed(ctx)) {
                return BOWFIN_STATUS_INTERNAL_INTEGRITY;
            }
        } else {
            const BowfinCustodySessionV2 *session =
                (const BowfinCustodySessionV2 *)ctx->custody_table;
            if (ctx->cleanup_frame_head != NULL || ctx->terminal_state_tag != 0u ||
                ctx->stop_subkind != 0u || session == NULL ||
                session->live_count != 0u || session->pending_finish_active != 0u ||
                session->pending_open_active != 0u ||
                session->protected_finish_present != 0u ||
                session->current_cleanup_handle != BOWFIN_V2_RESOURCE_HANDLE_NULL ||
                session->pending_finish_handle != BOWFIN_V2_RESOURCE_HANDLE_NULL ||
                session->pending_open_handle != BOWFIN_V2_RESOURCE_HANDLE_NULL) {
                return BOWFIN_STATUS_INTERNAL_INTEGRITY;
            }
        }
        /*
         * Match Machine::resume_inner -> Machine::result_export: when the root
         * entry returns a Result value, exporting the outer-to-inner Result
         * chain charges 1 fuel unit after the root frame has popped (call_depth
         * == 0, empty call trace) at the outermost Return or ForwardError site.
         */
        if (meta->root_ret_kind == BOWFIN_RET_KIND_RESULT) {
            st = bowfin_rt_v2_charge_fuel(ctx, 1u, export_site_id);
            if (st != BOWFIN_STATUS_OK) {
                if (meta->has_trusted_profile != 0u) {
                    ctx->terminal_state_tag = st;
                }
                return st;
            }
        }
    } else {
        bowfin_rt_v2_leave_frame_err(ctx, meta->root_call_site_id);
        if (meta->has_trusted_profile != 0u) {
            ctx->cleanup_frame_head = NULL;
            ctx->terminal_state_tag = st;
        }
    }
    return st;
}

#ifndef BOWFIN_RT_V2_SHARED_OBJECT
/* --- Bounded render.rs-identical output buffer (standalone CLI host mode) --- */

enum BowfinRenderFailKind {
    BOWFIN_RENDER_OK = 0,
    BOWFIN_RENDER_LIMIT = 1,
    BOWFIN_RENDER_HOST = 2,
    BOWFIN_RENDER_INTEGRITY = 3
};

typedef struct BowfinOutputBuf {
    char *data;
    size_t len;
    size_t cap;
    size_t limit;
    int fail_kind;
} BowfinOutputBuf;

static int bowfin_out_init(BowfinOutputBuf *out, size_t limit) {
    out->data = NULL;
    out->len = 0u;
    out->cap = 0u;
    out->limit = limit;
    out->fail_kind = BOWFIN_RENDER_OK;
    if (limit == 0u || limit > BOWFIN_V2_MAX_RENDERED_OUTPUT) {
        out->fail_kind = BOWFIN_RENDER_LIMIT;
        return 0;
    }
    return 1;
}

static void bowfin_out_free(BowfinOutputBuf *out) {
    free(out->data);
    out->data = NULL;
    out->len = 0u;
    out->cap = 0u;
}

static int bowfin_out_push_bytes(BowfinOutputBuf *out, const char *s, size_t n) {
    if (out->fail_kind != BOWFIN_RENDER_OK) {
        return 0;
    }
    if (n > out->limit || out->len > out->limit - n) {
        out->fail_kind = BOWFIN_RENDER_LIMIT;
        return 0;
    }
    if (out->len + n + 1u > out->cap) {
        size_t next_cap = out->cap == 0u ? 128u : out->cap * 2u;
        char *grown;
        while (next_cap < out->len + n + 1u) {
            next_cap *= 2u;
        }
        grown = (char *)realloc(out->data, next_cap);
        if (grown == NULL) {
            out->fail_kind = BOWFIN_RENDER_HOST;
            return 0;
        }
        out->data = grown;
        out->cap = next_cap;
    }
    if (n > 0u) {
        memcpy(out->data + out->len, s, n);
        out->len += n;
    }
    out->data[out->len] = '\0';
    return 1;
}

static int bowfin_out_push_cstr(BowfinOutputBuf *out, const char *s) {
    return bowfin_out_push_bytes(out, s, strlen(s));
}

static int bowfin_out_push_i64(BowfinOutputBuf *out, int64_t v) {
    char buf[32];
    int n = snprintf(buf, sizeof(buf), "%" PRId64, v);
    if (n <= 0 || (size_t)n >= sizeof(buf)) {
        out->fail_kind = BOWFIN_RENDER_HOST;
        return 0;
    }
    return bowfin_out_push_bytes(out, buf, (size_t)n);
}

static int bowfin_out_push_u32(BowfinOutputBuf *out, uint32_t v) {
    char buf[16];
    int n = snprintf(buf, sizeof(buf), "%" PRIu32, v);
    if (n <= 0 || (size_t)n >= sizeof(buf)) {
        out->fail_kind = BOWFIN_RENDER_HOST;
        return 0;
    }
    return bowfin_out_push_bytes(out, buf, (size_t)n);
}

/*
 * Format a signed 128-bit two's-complement integer represented as (lo, hi)
 * into a NUL-terminated ASCII decimal string in out_buf[48] without using
 * non-standard 128-bit integer extensions or emitting 128-bit (__udivmodti4)
 * or 64-bit (__aeabi_uldivmod) software division libcalls.
 *
 * Two's-complement negation is computed across the two 64-bit unsigned limbs
 * (correctly handling the minimum 128-bit value -2^127 where hi == INT64_MIN
 * and lo == 0), and base-10 extraction divides eight big-endian 16-bit limbs
 * using pure 32-bit unsigned division and remainder by 10u.
 */
static void bowfin_format_i128(uint64_t lo, int64_t hi, char out_buf[48]) {
    uint64_t mag_lo = lo;
    uint64_t mag_hi = (uint64_t)hi;
    uint16_t limbs[8];
    char rev[44];
    size_t rlen = 0u;
    size_t pos = 0u;
    size_t top = 0u;

    if (hi < INT64_C(0)) {
        out_buf[pos++] = '-';
        mag_lo = (~mag_lo) + UINT64_C(1);
        mag_hi = (~mag_hi) + (mag_lo == UINT64_C(0) ? UINT64_C(1) : UINT64_C(0));
    }
    if (mag_hi == UINT64_C(0) && mag_lo == UINT64_C(0)) {
        out_buf[pos++] = '0';
        out_buf[pos] = '\0';
        return;
    }

    limbs[0] = (uint16_t)(mag_hi >> 48);
    limbs[1] = (uint16_t)(mag_hi >> 32);
    limbs[2] = (uint16_t)(mag_hi >> 16);
    limbs[3] = (uint16_t)mag_hi;
    limbs[4] = (uint16_t)(mag_lo >> 48);
    limbs[5] = (uint16_t)(mag_lo >> 32);
    limbs[6] = (uint16_t)(mag_lo >> 16);
    limbs[7] = (uint16_t)mag_lo;

    while (top < 8u && limbs[top] == 0u) {
        ++top;
    }
    while (top < 8u) {
        uint32_t rem = 0u;
        size_t k;
        for (k = top; k < 8u; ++k) {
            uint32_t cur = (rem << 16) | (uint32_t)limbs[k];
            limbs[k] = (uint16_t)(cur / 10u);
            rem = cur % 10u;
        }
        rev[rlen++] = (char)('0' + rem);
        while (top < 8u && limbs[top] == 0u) {
            ++top;
        }
    }
    while (rlen > 0u) {
        out_buf[pos++] = rev[--rlen];
    }
    out_buf[pos] = '\0';
}

static const BowfinRangeMetaV2 *bowfin_find_range_meta(
    const BowfinModuleMetaV2 *meta,
    uint32_t range_id
) {
    uint32_t i;
    if (meta->ranges == NULL) {
        return NULL;
    }
    for (i = 0u; i < meta->range_count; ++i) {
        if (meta->ranges[i].range_id == range_id) {
            return &meta->ranges[i];
        }
    }
    return NULL;
}

static const BowfinRecordMetaV2 *bowfin_find_record_meta(
    const BowfinModuleMetaV2 *meta,
    uint32_t record_id
) {
    uint32_t i;
    if (meta->records == NULL) {
        return NULL;
    }
    for (i = 0u; i < meta->record_count; ++i) {
        if (meta->records[i].record_id == record_id) {
            return &meta->records[i];
        }
    }
    return NULL;
}

static const BowfinResultMetaV2 *bowfin_find_result_meta(
    const BowfinModuleMetaV2 *meta,
    uint32_t result_id
) {
    uint32_t i;
    if (meta->results == NULL) {
        return NULL;
    }
    for (i = 0u; i < meta->result_count; ++i) {
        if (meta->results[i].result_id == result_id) {
            return &meta->results[i];
        }
    }
    return NULL;
}

static const BowfinFunctionMetaV2 *bowfin_find_fn_meta(
    const BowfinModuleMetaV2 *meta,
    uint32_t fn_id
) {
    uint32_t i;
    if (meta->functions == NULL) {
        return NULL;
    }
    for (i = 0u; i < meta->function_count; ++i) {
        if (meta->functions[i].function_id == fn_id) {
            return &meta->functions[i];
        }
    }
    return NULL;
}

static int bowfin_render_range_val(
    BowfinOutputBuf *out,
    const BowfinModuleMetaV2 *meta,
    uint32_t range_id,
    int64_t value
) {
    const BowfinRangeMetaV2 *r = bowfin_find_range_meta(meta, range_id);
    if (r == NULL || value < r->min_val || value > r->max_val) {
        out->fail_kind = BOWFIN_RENDER_INTEGRITY;
        return 0;
    }
    if (!bowfin_out_push_bytes(out, r->name, (size_t)r->name_len)) return 0;
    if (!bowfin_out_push_cstr(out, "(")) return 0;
    if (!bowfin_out_push_i64(out, value)) return 0;
    return bowfin_out_push_cstr(out, ")");
}

/*
 * Recursively format any materialized Bowfin root return value (Bool, Range,
 * Record, or nested two-payload Result) in exact byte-for-byte parity with
 * compiler/execution/render.rs. Live Resource payloads fail closed with
 * BOWFIN_RENDER_INTEGRITY at root egress.
 */
static int bowfin_render_typed_value(
    BowfinOutputBuf *out,
    const BowfinModuleMetaV2 *meta,
    uint32_t kind,
    uint32_t type_id,
    const void *val_ptr,
    uint32_t result_depth
) {
    if (val_ptr == NULL) {
        out->fail_kind = BOWFIN_RENDER_INTEGRITY;
        return 0;
    }
    switch (kind) {
        case BOWFIN_RET_KIND_BOOL: {
            uint8_t b = *(const uint8_t *)val_ptr;
            return bowfin_out_push_cstr(out, b != 0u ? "Bool(true)" : "Bool(false)");
        }
        case BOWFIN_RET_KIND_RANGE: {
            int64_t v = *(const int64_t *)val_ptr;
            return bowfin_render_range_val(out, meta, type_id, v);
        }
        case BOWFIN_RET_KIND_RECORD: {
            const BowfinRecordMetaV2 *rec = bowfin_find_record_meta(meta, type_id);
            const int64_t *fields = (const int64_t *)val_ptr;
            uint32_t i;
            if (rec == NULL || rec->field_count == 0u || rec->fields == NULL) {
                out->fail_kind = BOWFIN_RENDER_INTEGRITY;
                return 0;
            }
            if (!bowfin_out_push_bytes(out, rec->name, (size_t)rec->name_len)) return 0;
            if (!bowfin_out_push_cstr(out, " { ")) return 0;
            for (i = 0u; i < rec->field_count; ++i) {
                const BowfinFieldMetaV2 *f = &rec->fields[i];
                if (i != 0u && !bowfin_out_push_cstr(out, ", ")) return 0;
                if (!bowfin_out_push_bytes(out, f->name, (size_t)f->name_len)) return 0;
                if (!bowfin_out_push_cstr(out, ": ")) return 0;
                if (!bowfin_render_range_val(out, meta, f->range_id, fields[i])) return 0;
            }
            return bowfin_out_push_cstr(out, " }");
        }
        case BOWFIN_RET_KIND_RESULT: {
            const BowfinResultMetaV2 *res = bowfin_find_result_meta(meta, type_id);
            const uint8_t *bytes = (const uint8_t *)val_ptr;
            uint8_t tag;
            if (res == NULL || result_depth >= BOWFIN_V2_MAX_RESULT_DEPTH ||
                res->byte_size == 0u || res->byte_size > BOWFIN_V2_MAX_ROOT_RET_BYTES) {
                out->fail_kind = BOWFIN_RENDER_INTEGRITY;
                return 0;
            }
            tag = bytes[0];
            if (tag == 0u) {
                if (res->ok_offset == 0u || res->ok_offset >= res->byte_size) {
                    out->fail_kind = BOWFIN_RENDER_INTEGRITY;
                    return 0;
                }
                if (!bowfin_out_push_cstr(out, "Ok(")) return 0;
                if (!bowfin_render_typed_value(
                        out,
                        meta,
                        res->ok_kind,
                        res->ok_type_id,
                        (const void *)(bytes + res->ok_offset),
                        result_depth + 1u
                    )) {
                    return 0;
                }
                return bowfin_out_push_cstr(out, ")");
            }
            if (tag == 1u) {
                if (res->err_offset == 0u || res->err_offset >= res->byte_size) {
                    out->fail_kind = BOWFIN_RENDER_INTEGRITY;
                    return 0;
                }
                if (!bowfin_out_push_cstr(out, "Error(")) return 0;
                if (!bowfin_render_typed_value(
                        out,
                        meta,
                        res->err_kind,
                        res->err_type_id,
                        (const void *)(bytes + res->err_offset),
                        result_depth + 1u
                    )) {
                    return 0;
                }
                return bowfin_out_push_cstr(out, ")");
            }
            out->fail_kind = BOWFIN_RENDER_INTEGRITY;
            return 0;
        }
        case BOWFIN_RET_KIND_RESOURCE:
        default:
            out->fail_kind = BOWFIN_RENDER_INTEGRITY;
            return 0;
    }
}

static int bowfin_render_ok_result(
    BowfinOutputBuf *out,
    const BowfinModuleMetaV2 *meta,
    const void *ret_buf
) {
    if (meta->root_ret_kind == BOWFIN_RET_KIND_VOID) {
        return bowfin_out_push_cstr(out, "NoValue");
    }
    return bowfin_render_typed_value(
        out,
        meta,
        meta->root_ret_kind,
        meta->root_ret_type_id,
        ret_buf,
        0u
    );
}

static int bowfin_render_stop_error(
    BowfinOutputBuf *out,
    const BowfinModuleMetaV2 *meta,
    const BowfinExecCtx *ctx,
    BowfinStatus status
) {
    uint32_t op_line = 1u;
    uint32_t op_col = 1u;
    uint32_t has_expr = 0u;
    uint32_t expr_line = 0u;
    uint32_t expr_col = 0u;
    uint32_t range_id = BOWFIN_V2_NO_RANGE_ID;
    uint32_t i;

    if (ctx->stop_site_id < meta->stop_site_count && meta->stop_sites != NULL) {
        const BowfinStopSiteV2 *site = &meta->stop_sites[ctx->stop_site_id];
        op_line = site->op_line;
        op_col = site->op_col;
        has_expr = site->has_expr;
        expr_line = site->expr_line;
        expr_col = site->expr_col;
        range_id = site->range_id;
    }

    (void)bowfin_out_push_cstr(out, "error: ");
    switch (status) {
        case BOWFIN_STATUS_TRAP_RANGE: {
            const BowfinRangeMetaV2 *r = bowfin_find_range_meta(meta, range_id);
            char computed_str[48];
            bowfin_format_i128(ctx->trap_value_lo, ctx->trap_value_hi, computed_str);
            (void)bowfin_out_push_cstr(out, "named-range trap: ");
            if (r != NULL) {
                (void)bowfin_out_push_bytes(out, r->name, (size_t)r->name_len);
                (void)bowfin_out_push_cstr(out, ", inclusive ");
                (void)bowfin_out_push_i64(out, r->min_val);
                (void)bowfin_out_push_cstr(out, "..");
                (void)bowfin_out_push_i64(out, r->max_val);
            } else {
                (void)bowfin_out_push_cstr(out, "invalid range, inclusive 0..0");
            }
            (void)bowfin_out_push_cstr(out, ", computed ");
            (void)bowfin_out_push_cstr(out, computed_str);
            break;
        }
        case BOWFIN_STATUS_LIMIT_FUEL:
            (void)bowfin_out_push_cstr(
                out,
                "configured tool limit exhausted: steps (not a nontermination proof)"
            );
            break;
        case BOWFIN_STATUS_LIMIT_CALL_DEPTH:
            (void)bowfin_out_push_cstr(
                out,
                "configured tool limit exhausted: call depth (not a nontermination proof)"
            );
            break;
        case BOWFIN_STATUS_LIMIT_EXPR_DEPTH:
            (void)bowfin_out_push_cstr(
                out,
                "configured tool limit exhausted: expression depth (not a nontermination proof)"
            );
            break;
        case BOWFIN_STATUS_LIMIT_STORAGE:
            if (ctx->stop_subkind == BOWFIN_STOP_SUBKIND_LIVE_SENSOR_COUNT) {
                (void)bowfin_out_push_cstr(
                    out,
                    "configured tool limit exhausted: live Sensor count (not a nontermination proof)"
                );
            } else {
                (void)bowfin_out_push_cstr(
                    out,
                    "configured tool limit exhausted: working storage (not a nontermination proof)"
                );
            }
            break;
        case BOWFIN_STATUS_HOST_FAILURE:
            if (ctx->stop_subkind == BOWFIN_STOP_SUBKIND_HOST_RELEASE_FAILURE ||
                ctx->stop_subkind == BOWFIN_STOP_SUBKIND_HOST_BOUNDARY_FAILURE) {
                (void)bowfin_out_push_cstr(
                    out,
                    "detected host/tool failure: modeled abstract Host"
                );
            } else {
                (void)bowfin_out_push_cstr(out, "detected host/tool failure: native runtime");
            }
            break;
        default:
            (void)bowfin_out_push_cstr(
                out,
                "execution integrity failure: native ABI contract"
            );
            break;
    }

    (void)bowfin_out_push_cstr(out, "\n  operation at ");
    (void)bowfin_out_push_u32(out, op_line);
    (void)bowfin_out_push_cstr(out, ":");
    (void)bowfin_out_push_u32(out, op_col);

    if (has_expr != 0u) {
        (void)bowfin_out_push_cstr(out, "\n  expression at ");
        (void)bowfin_out_push_u32(out, expr_line);
        (void)bowfin_out_push_cstr(out, ":");
        (void)bowfin_out_push_u32(out, expr_col);
    }

    for (i = 0u; i < ctx->trace_len && out->fail_kind == BOWFIN_RENDER_OK; ++i) {
        uint32_t cs_id = ctx->trace_call_sites[i];
        if (cs_id < meta->call_site_count && meta->call_sites != NULL) {
            const BowfinCallSiteV2 *cs = &meta->call_sites[cs_id];
            const BowfinFunctionMetaV2 *fnm = bowfin_find_fn_meta(meta, cs->callee_function_id);
            (void)bowfin_out_push_cstr(out, "\n  call ");
            if (fnm != NULL) {
                (void)bowfin_out_push_bytes(out, fnm->name, (size_t)fnm->name_len);
            } else {
                (void)bowfin_out_push_cstr(out, "invalid function");
            }
            (void)bowfin_out_push_cstr(out, "\n  at "[3] == 't' ? " at " : " at ");
            (void)bowfin_out_push_u32(out, cs->call_line);
            (void)bowfin_out_push_cstr(out, ":");
            (void)bowfin_out_push_u32(out, cs->call_col);
        }
    }

    if (ctx->trace_truncated != 0u) {
        (void)bowfin_out_push_cstr(out, "\n  [call trace truncated]");
    }

    if (out->fail_kind == BOWFIN_RENDER_LIMIT) {
        BowfinOutputBuf fallback;
        if (!bowfin_out_init(&fallback, out->limit)) {
            out->fail_kind = fallback.fail_kind;
            return 0;
        }
        if (!bowfin_out_push_cstr(&fallback, "error: diagnostic truncated at ") ||
            !bowfin_out_push_u32(&fallback, op_line) ||
            !bowfin_out_push_cstr(&fallback, ":") ||
            !bowfin_out_push_u32(&fallback, op_col)) {
            out->fail_kind = fallback.fail_kind;
            bowfin_out_free(&fallback);
            return 0;
        }
        bowfin_out_free(out);
        *out = fallback;
        return 1;
    }

    return out->fail_kind == BOWFIN_RENDER_OK;
}

static int bowfin_parse_u64_arg(const char *s, uint64_t min_v, uint64_t max_v, uint64_t *out) {
    char *end = NULL;
    unsigned long long parsed;
    if (s == NULL || *s == '\0' || *s == '-' || *s == '+') {
        return 0;
    }
    errno = 0;
    parsed = strtoull(s, &end, 10);
    if (errno != 0 || end == NULL || *end != '\0') {
        return 0;
    }
    if ((uint64_t)parsed < min_v || (uint64_t)parsed > max_v) {
        return 0;
    }
    *out = (uint64_t)parsed;
    return 1;
}

static int bowfin_parse_scenario_arg(const char *s, uint32_t *out_scenario) {
    if (s == NULL || out_scenario == NULL) {
        return 0;
    }
    if (strcmp(s, "sample") == 0) {
        *out_scenario = BOWFIN_SCENARIO_SAMPLE;
        return 1;
    }
    if (strcmp(s, "no-sensor") == 0) {
        *out_scenario = BOWFIN_SCENARIO_NO_SENSOR;
        return 1;
    }
    if (strcmp(s, "open-io-failure") == 0) {
        *out_scenario = BOWFIN_SCENARIO_OPEN_IO_FAILURE;
        return 1;
    }
    if (strcmp(s, "no-sample") == 0) {
        *out_scenario = BOWFIN_SCENARIO_NO_SAMPLE;
        return 1;
    }
    if (strcmp(s, "read-io-failure") == 0) {
        *out_scenario = BOWFIN_SCENARIO_READ_IO_FAILURE;
        return 1;
    }
    if (strcmp(s, "finish-io-failure") == 0) {
        *out_scenario = BOWFIN_SCENARIO_FINISH_IO_FAILURE;
        return 1;
    }
    if (strcmp(s, "finish-partial-io-failure") == 0) {
        *out_scenario = BOWFIN_SCENARIO_FINISH_PARTIAL_IO_FAILURE;
        return 1;
    }
    if (strcmp(s, "warning") == 0) {
        *out_scenario = BOWFIN_SCENARIO_WARNING;
        return 1;
    }
    if (strcmp(s, "critical") == 0) {
        *out_scenario = BOWFIN_SCENARIO_CRITICAL;
        return 1;
    }
    return 0;
}

/*
 * Static fixed-capacity session buffer used by bowfin_rt_v2_host_main for
 * standalone native binaries so trusted custody performs zero heap allocation.
 */
static BowfinCustodySessionV2 bowfin_host_custody_session;

int bowfin_rt_v2_host_main(int argc, char **argv, const BowfinModuleMetaV2 *meta) {
    uint64_t steps = BOWFIN_V2_DEFAULT_STEPS;
    uint32_t call_depth = BOWFIN_V2_DEFAULT_CALL_DEPTH;
    uint32_t expr_depth = BOWFIN_V2_DEFAULT_EXPR_DEPTH;
    uint32_t trace_depth = BOWFIN_V2_DEFAULT_TRACE_DEPTH;
    size_t rendered_output = BOWFIN_V2_DEFAULT_RENDERED_OUTPUT;
    int machine_receipt = 0;
    int has_scenario_override = 0;
    uint32_t scenario_override = BOWFIN_SCENARIO_SAMPLE;
    int has_sensor_limit_override = 0;
    uint32_t sensor_limit_override = 16u;
    int i;

    int64_t stack_ret_words[BOWFIN_V2_MAX_ROOT_RET_BYTES / sizeof(int64_t)];
    void *ret_ptr = NULL;
    BowfinExecCtx ctx;
    BowfinStatus status;
    BowfinOutputBuf rendered;
    int rendered_ok;
    int exit_code;

    _Static_assert(
        sizeof(stack_ret_words) == BOWFIN_V2_MAX_ROOT_RET_BYTES,
        "stack_ret_words must match BOWFIN_V2_MAX_ROOT_RET_BYTES"
    );

#ifdef _WIN32
    /*
     * Switch stdout and stderr to untranslated binary LF mode before any early
     * CLI validation error, rendered value or diagnostic, or --machine-receipt
     * write so standalone Windows .exe output matches Linux and reference
     * interpreter output byte-for-byte without CRLF expansion. Scoped strictly
     * inside bowfin_rt_v2_host_main (#ifndef BOWFIN_RT_V2_SHARED_OBJECT) so
     * Phase 3 in-process DLL sessions never mutate host process descriptors.
     */
    (void)_setmode(_fileno(stdout), _O_BINARY);
    (void)_setmode(_fileno(stderr), _O_BINARY);
#endif

    for (i = 1; i < argc; ++i) {
        uint64_t tmp = 0u;
        if (strcmp(argv[i], "--machine-receipt") == 0) {
            machine_receipt = 1;
        } else if (strcmp(argv[i], "--steps") == 0 && i + 1 < argc) {
            if (!bowfin_parse_u64_arg(argv[++i], 1u, BOWFIN_V2_MAX_STEPS, &tmp)) {
                fprintf(stderr, "error: invalid --steps override\n");
                return 2;
            }
            steps = tmp;
        } else if (strcmp(argv[i], "--call-depth") == 0 && i + 1 < argc) {
            if (!bowfin_parse_u64_arg(argv[++i], 1u, BOWFIN_V2_MAX_CALL_DEPTH, &tmp)) {
                fprintf(stderr, "error: invalid --call-depth override\n");
                return 2;
            }
            call_depth = (uint32_t)tmp;
        } else if (strcmp(argv[i], "--expr-depth") == 0 && i + 1 < argc) {
            if (!bowfin_parse_u64_arg(argv[++i], 1u, BOWFIN_V2_MAX_EXPR_DEPTH, &tmp)) {
                fprintf(stderr, "error: invalid --expr-depth override\n");
                return 2;
            }
            expr_depth = (uint32_t)tmp;
        } else if (strcmp(argv[i], "--trace-depth") == 0 && i + 1 < argc) {
            if (!bowfin_parse_u64_arg(argv[++i], 1u, BOWFIN_V2_MAX_TRACE_DEPTH, &tmp)) {
                fprintf(stderr, "error: invalid --trace-depth override\n");
                return 2;
            }
            trace_depth = (uint32_t)tmp;
        } else if (strcmp(argv[i], "--rendered-output") == 0 && i + 1 < argc) {
            if (!bowfin_parse_u64_arg(
                    argv[++i], 1u, (uint64_t)BOWFIN_V2_MAX_RENDERED_OUTPUT, &tmp)) {
                fprintf(stderr, "error: invalid --rendered-output override\n");
                return 2;
            }
            rendered_output = (size_t)tmp;
        } else if (strcmp(argv[i], "--scenario") == 0 && i + 1 < argc) {
            if (!bowfin_parse_scenario_arg(argv[++i], &scenario_override)) {
                fprintf(stderr, "error: invalid --scenario override\n");
                return 2;
            }
            has_scenario_override = 1;
        } else if (strcmp(argv[i], "--sensor-limit") == 0 && i + 1 < argc) {
            if (!bowfin_parse_u64_arg(
                    argv[++i], 1u, (uint64_t)BOWFIN_V2_MAX_CUSTODY_SLOTS, &tmp)) {
                fprintf(stderr, "error: invalid --sensor-limit override\n");
                return 2;
            }
            sensor_limit_override = (uint32_t)tmp;
            has_sensor_limit_override = 1;
        } else {
            fprintf(stderr, "error: unknown native runtime argument: %s\n", argv[i]);
            return 2;
        }
    }

    if (meta == NULL) {
        fprintf(stderr, "error: execution integrity failure: null module metadata\n");
        return 1;
    }

    if (meta->has_trusted_profile == 0u &&
        (has_scenario_override || has_sensor_limit_override)) {
        fprintf(
            stderr,
            "error: --scenario and --sensor-limit require a module compiled with a trusted profile\n"
        );
        return 2;
    }

    if (meta->root_ret_kind != BOWFIN_RET_KIND_VOID) {
        memset(stack_ret_words, 0, sizeof(stack_ret_words));
        ret_ptr = (void *)stack_ret_words;
    }

    bowfin_rt_v2_ctx_init(&ctx, steps, call_depth, expr_depth, trace_depth);
    if (meta->has_trusted_profile != 0u) {
        uint32_t active_scenario = has_scenario_override
            ? scenario_override
            : meta->default_scenario;
        uint32_t active_sensor_limit = has_sensor_limit_override
            ? sensor_limit_override
            : meta->default_sensor_limit;
        if (!bowfin_rt_v2_custody_session_init(
                &bowfin_host_custody_session,
                active_scenario,
                meta->default_grants_mask,
                active_sensor_limit
            ) ||
            !bowfin_rt_v2_ctx_bind_sensor_demo(&ctx, &bowfin_host_custody_session)) {
            fprintf(
                stderr,
                "error: execution integrity failure: invalid trusted profile metadata\n"
            );
            return 1;
        }
    }
    status = bowfin_rt_v2_invoke_root(&ctx, meta, ret_ptr);

    if (!bowfin_out_init(&rendered, rendered_output)) {
        fprintf(stderr, "error: configured tool limit exhausted: rendered output\n");
        return 1;
    }

    if (status == BOWFIN_STATUS_OK) {
        rendered_ok = bowfin_render_ok_result(&rendered, meta, ret_ptr);
        if (!rendered_ok) {
            if (rendered.fail_kind == BOWFIN_RENDER_LIMIT) {
                /* Match render::Output::finish() -> run_reporting::report() when value rendering hits rendered_output limit. */
                bowfin_out_free(&rendered);
                (void)bowfin_out_init(&rendered, rendered_output);
                if (rendered.fail_kind == BOWFIN_RENDER_OK) {
                    if (bowfin_out_push_cstr(
                            &rendered,
                            "error: configured tool limit exhausted: rendered output "
                            "(not a nontermination proof)\n  operation at 1:1"
                        )) {
                        rendered_ok = 1;
                    } else if (rendered.fail_kind == BOWFIN_RENDER_LIMIT) {
                        bowfin_out_free(&rendered);
                        (void)bowfin_out_init(&rendered, rendered_output);
                        if (bowfin_out_push_cstr(&rendered, "error: diagnostic truncated at 1:1")) {
                            rendered_ok = 1;
                        }
                    }
                }
            }
            exit_code = (rendered.fail_kind == BOWFIN_RENDER_HOST) ? 2 : 1;
        } else {
            exit_code = 0;
        }
    } else {
        rendered_ok = bowfin_render_stop_error(&rendered, meta, &ctx, status);
        exit_code = (status == BOWFIN_STATUS_HOST_FAILURE) ? 2 : 1;
    }

    {
        const char *final_text;
        if (rendered_ok && rendered.data != NULL) {
            final_text = rendered.data;
        } else if (rendered.fail_kind == BOWFIN_RENDER_HOST) {
            final_text =
                "error: detected host/tool failure: render allocation [diagnostic unavailable]";
            exit_code = 2;
        } else if (rendered.fail_kind == BOWFIN_RENDER_LIMIT) {
            if (status == BOWFIN_STATUS_HOST_FAILURE) {
                final_text =
                    "error: detected host/tool failure [diagnostic truncated: rendering allowance exhausted]";
                exit_code = 2;
            } else {
                final_text = "error: diagnostic rendering allowance exhausted [truncated]";
            }
        } else {
            final_text =
                "error: diagnostic rendering integrity failure [diagnostic unavailable]";
        }

        if (machine_receipt) {
            uint32_t t;
            printf("status=%" PRIu32 "\n", status);
            printf("exit_code=%d\n", exit_code);
            printf("fuel_remaining=%" PRIu64 "\n", ctx.fuel_remaining);
            printf("fuel_spent=%" PRIu64 "\n", ctx.fuel_spent);
            printf("call_depth=%" PRIu32 "\n", ctx.call_depth);
            printf("n2b_zeroed=%d\n", bowfin_rt_v2_n2b_slots_are_zeroed(&ctx));
            printf("stop_site_id=%" PRIu32 "\n", ctx.stop_site_id);
            printf("trap_value_lo=%" PRIu64 "\n", ctx.trap_value_lo);
            printf("trap_value_hi=%" PRId64 "\n", ctx.trap_value_hi);
            printf("trace_len=%" PRIu32 "\n", ctx.trace_len);
            printf("trace_truncated=%u\n", (unsigned)ctx.trace_truncated);
            printf("trace_call_sites=");
            for (t = 0u; t < ctx.trace_len; ++t) {
                if (t != 0u) {
                    putchar(',');
                }
                printf("%" PRIu32, ctx.trace_call_sites[t]);
            }
            printf("\n");
            if (meta->has_trusted_profile != 0u) {
                const BowfinCustodySessionV2 *s =
                    (const BowfinCustodySessionV2 *)ctx.custody_table;
                printf("live_sensors=%" PRIu32 "\n", s->live_count);
                printf("entries_high_water=%" PRIu32 "\n", s->entries_high_water);
                printf("audit_truncated=%" PRIu32 "\n", s->audit_truncated);
                printf("audit_events=");
                for (t = 0u; t < s->audit_len; ++t) {
                    const BowfinAuditEventV2 *ev = &s->audit_events[t];
                    if (t != 0u) {
                        putchar(',');
                    }
                    printf(
                        "%" PRIu32 ":%" PRIu64 ":%" PRIu32,
                        ev->kind,
                        ev->subject_id,
                        ev->aux
                    );
                }
                printf("\n");
            } else {
                printf("live_sensors=0\n");
                printf("entries_high_water=0\n");
                printf("audit_truncated=0\n");
                printf("audit_events=\n");
            }
            printf("---RENDERED---\n%s\n", final_text);
        } else if (exit_code == 0) {
            if (fprintf(stdout, "%s\n", final_text) < 0 || fflush(stdout) != 0) {
                bowfin_out_free(&rendered);
                return 2;
            }
        } else {
            if (fprintf(stderr, "%s\n", final_text) < 0 || fflush(stderr) != 0) {
                exit_code = 2;
            }
        }
    }

    bowfin_out_free(&rendered);
    return exit_code;
}

#ifndef BOWFIN_RT_V2_NO_MAIN
int main(int argc, char **argv) {
    return bowfin_rt_v2_host_main(argc, argv, &bowfin_v2_module_meta);
}
#endif /* !BOWFIN_RT_V2_NO_MAIN */
#endif /* !BOWFIN_RT_V2_SHARED_OBJECT */
