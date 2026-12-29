/*
 * BED-038 Stage N2 Lean Core Runtime Adapter (bowfin_rt_v2.c, BowfinAbiV2 v4).
 *
 * Implements:
 * 1. Versioned bowfin_rt_v2_* fuel accounting, call/expression depth checks,
 *    call-trace unwind, return export-site tracking, and 128-bit range-trap
 *    primitives called by Direct LLVM and Restricted C17 across Linux ELF,
 *    Windows PE-COFF, and freestanding ARM Cortex-M4F (thumbv7em-none-eabihf).
 * 2. Static read-only BowfinRuntimeHandshakeV2 layout descriptor for fail-closed
 *    in-process ABI and size verification (allocating zero mutable BSS/SRAM).
 * 3. Root invocation harness (bowfin_rt_v2_invoke_root) matching
 *    Machine::start -> Machine::enter -> Machine::result_export with zero
 *    82,016-byte bowfin_host_custody_session linked into normal builds.
 * 4. Freestanding zero-heap BowfinFixedSliceOut value, diagnostic, and
 *    --machine-receipt renderer (BOWFIN_RT_V2_FREESTANDING: zero libc headers,
 *    zero malloc/stdio/stdlib, zero 64-bit or 128-bit software division calls)
 *    sharing a single rendering authority with hosted CLI executables.
 */
/*
 * Force MinGW-w64 ANSI-compliant C99/C17 printf format specifiers before any
 * CRT header (including <stddef.h> and <stdint.h> via bowfin_rt_v2.h -> <_mingw.h>)
 * is included on hosted Windows builds.
 */
#if defined(__MINGW32__) && !defined(BOWFIN_RT_V2_FREESTANDING)
#ifdef __USE_MINGW_ANSI_STDIO
#undef __USE_MINGW_ANSI_STDIO
#endif
#define __USE_MINGW_ANSI_STDIO 1
#endif

#include "bowfin_rt_v2.h"

/*
 * Hosted standalone CLI builds include standard C17 stdio/stdlib headers for
 * stdout/stderr stream I/O and growable render buffers. Both shared-object
 * session builds (BOWFIN_RT_V2_SHARED_OBJECT) and bare-metal freestanding
 * builds (BOWFIN_RT_V2_FREESTANDING) include ZERO libc headers beyond
 * <stddef.h> and <stdint.h> in bowfin_rt_v2.h.
 */
#if !defined(BOWFIN_RT_V2_SHARED_OBJECT) && !defined(BOWFIN_RT_V2_FREESTANDING)
#include <stdio.h>
#include <stdlib.h>
#ifdef _WIN32
#include <fcntl.h>
#include <io.h>
#endif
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

/*
 * Latch a stop site on BowfinExecCtx and reset unwinding trace counters right
 * before returning a non-OK BowfinStatus. Shared with bowfin_rt_v2_sensor_demo.c.
 */
void bowfin_rt_v2_prepare_stop_at(BowfinExecCtx *ctx, uint32_t site_id) {
    if (ctx == NULL) {
        return;
    }
    ctx->stop_site_id = site_id;
    ctx->trace_len = 0u;
    ctx->trace_truncated = 0u;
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
        bowfin_rt_v2_prepare_stop_at(ctx, site_id);
        return BOWFIN_STATUS_LIMIT_FUEL;
    }
    if ((UINT64_MAX - ctx->fuel_spent) < amount) {
        bowfin_rt_v2_prepare_stop_at(ctx, site_id);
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
        bowfin_rt_v2_prepare_stop_at(ctx, site_id);
        return BOWFIN_STATUS_LIMIT_EXPR_DEPTH;
    }
    return BOWFIN_STATUS_OK;
}

BowfinStatus bowfin_rt_v2_check_call_depth(BowfinExecCtx *ctx, uint32_t site_id) {
    if (ctx == NULL) {
        return BOWFIN_STATUS_INTERNAL_INTEGRITY;
    }
    if (ctx->call_depth >= ctx->call_depth_limit) {
        bowfin_rt_v2_prepare_stop_at(ctx, site_id);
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
    bowfin_rt_v2_prepare_stop_at(ctx, site_id);
    ctx->trap_value_lo = trap_lo;
    ctx->trap_value_hi = trap_hi;
    return BOWFIN_STATUS_TRAP_RANGE;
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
/* =========================================================================
 * Freestanding Zero-Libc Byte, Decimal, and Rendering Primitives
 * ========================================================================= */

static size_t bowfin_cstr_len(const char *s) {
    size_t n = 0u;
    if (s == NULL) {
        return 0u;
    }
    while (s[n] != '\0') {
        ++n;
    }
    return n;
}

static void bowfin_copy_bytes(char *dst, const char *src, size_t n) {
    size_t i;
    for (i = 0u; i < n; ++i) {
        dst[i] = src[i];
    }
}

void bowfin_rt_v2_zero_bytes(void *dst, size_t n) {
    unsigned char *p = (unsigned char *)dst;
    size_t i;
    for (i = 0u; i < n; ++i) {
        p[i] = 0u;
    }
}

int bowfin_rt_v2_cstr_eq(const char *a, const char *b) {
    size_t i = 0u;
    if (a == NULL || b == NULL) {
        return 0;
    }
    while (a[i] != '\0' && b[i] != '\0') {
        if (a[i] != b[i]) {
            return 0;
        }
        ++i;
    }
    return a[i] == b[i] ? 1 : 0;
}

/*
 * Parse a strict unsigned base-10 ASCII integer in [min_v, max_v] without
 * strtoull, errno, locale state, or 64-bit runtime division libcalls.
 */
int bowfin_rt_v2_parse_u64_ascii(
    const char *s,
    uint64_t min_v,
    uint64_t max_v,
    uint64_t *out
) {
    uint64_t parsed = UINT64_C(0);
    size_t i = 0u;
    if (s == NULL || out == NULL || s[0] == '\0') {
        return 0;
    }
    while (s[i] != '\0') {
        unsigned char ch = (unsigned char)s[i];
        uint64_t digit;
        if (ch < (unsigned char)'0' || ch > (unsigned char)'9') {
            return 0;
        }
        digit = (uint64_t)(ch - (unsigned char)'0');
        /* UINT64_MAX == 18446744073709551615 == 1844674407370955161 * 10 + 5. */
        if (parsed > UINT64_C(1844674407370955161) ||
            (parsed == UINT64_C(1844674407370955161) && digit > UINT64_C(5))) {
            return 0;
        }
        parsed = (parsed * UINT64_C(10)) + digit;
        ++i;
    }
    if (parsed < min_v || parsed > max_v) {
        return 0;
    }
    *out = parsed;
    return 1;
}

int bowfin_rt_v2_parse_scenario_ascii(const char *s, uint32_t *out_scenario) {
    if (s == NULL || out_scenario == NULL) {
        return 0;
    }
    if (bowfin_rt_v2_cstr_eq(s, "sample")) {
        *out_scenario = BOWFIN_SCENARIO_SAMPLE;
        return 1;
    }
    if (bowfin_rt_v2_cstr_eq(s, "no-sensor")) {
        *out_scenario = BOWFIN_SCENARIO_NO_SENSOR;
        return 1;
    }
    if (bowfin_rt_v2_cstr_eq(s, "open-io-failure")) {
        *out_scenario = BOWFIN_SCENARIO_OPEN_IO_FAILURE;
        return 1;
    }
    if (bowfin_rt_v2_cstr_eq(s, "no-sample")) {
        *out_scenario = BOWFIN_SCENARIO_NO_SAMPLE;
        return 1;
    }
    if (bowfin_rt_v2_cstr_eq(s, "read-io-failure")) {
        *out_scenario = BOWFIN_SCENARIO_READ_IO_FAILURE;
        return 1;
    }
    if (bowfin_rt_v2_cstr_eq(s, "finish-io-failure")) {
        *out_scenario = BOWFIN_SCENARIO_FINISH_IO_FAILURE;
        return 1;
    }
    if (bowfin_rt_v2_cstr_eq(s, "finish-partial-io-failure")) {
        *out_scenario = BOWFIN_SCENARIO_FINISH_PARTIAL_IO_FAILURE;
        return 1;
    }
    if (bowfin_rt_v2_cstr_eq(s, "warning")) {
        *out_scenario = BOWFIN_SCENARIO_WARNING;
        return 1;
    }
    if (bowfin_rt_v2_cstr_eq(s, "critical")) {
        *out_scenario = BOWFIN_SCENARIO_CRITICAL;
        return 1;
    }
    return 0;
}

/*
 * Format an unsigned 32-bit integer into out_buf[16] using pure 32-bit
 * division and remainder by 10u (hardware udiv on Cortex-M4, zero snprintf).
 */
static size_t bowfin_format_u32(uint32_t v, char out_buf[16]) {
    char rev[12];
    size_t rlen = 0u;
    size_t pos = 0u;
    if (v == 0u) {
        out_buf[0] = '0';
        out_buf[1] = '\0';
        return 1u;
    }
    while (v != 0u) {
        uint32_t rem = v % 10u;
        v /= 10u;
        rev[rlen++] = (char)('0' + rem);
    }
    while (rlen > 0u) {
        out_buf[pos++] = rev[--rlen];
    }
    out_buf[pos] = '\0';
    return pos;
}

/*
 * Format a signed 128-bit two's-complement integer represented as (lo, hi)
 * into a NUL-terminated ASCII decimal string in out_buf[48] without using
 * non-standard 128-bit integer extensions or emitting 128-bit (__udivmodti4)
 * or 64-bit (__aeabi_uldivmod) software division libcalls.
 *
 * Two's-complement negation is computed across the two 64-bit unsigned limbs
 * (correctly handling the minimum 128-bit value -2^127 where hi == INT64_MIN
 * and lo == 0). Splitting each 64-bit limb into two 32-bit words first ensures
 * every 16-bit extraction is a 32-bit shift, and base-10 extraction divides
 * eight big-endian 16-bit limbs using pure 32-bit unsigned division by 10u.
 */
static void bowfin_format_i128(uint64_t lo, int64_t hi, char out_buf[48]) {
    uint64_t mag_lo = lo;
    uint64_t mag_hi = (uint64_t)hi;
    uint32_t hi_upper;
    uint32_t hi_lower;
    uint32_t lo_upper;
    uint32_t lo_lower;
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

    hi_upper = (uint32_t)(mag_hi >> 32);
    hi_lower = (uint32_t)mag_hi;
    lo_upper = (uint32_t)(mag_lo >> 32);
    lo_lower = (uint32_t)mag_lo;

    limbs[0] = (uint16_t)(hi_upper >> 16);
    limbs[1] = (uint16_t)hi_upper;
    limbs[2] = (uint16_t)(hi_lower >> 16);
    limbs[3] = (uint16_t)hi_lower;
    limbs[4] = (uint16_t)(lo_upper >> 16);
    limbs[5] = (uint16_t)lo_upper;
    limbs[6] = (uint16_t)(lo_lower >> 16);
    limbs[7] = (uint16_t)lo_lower;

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

/*
 * Internal unified output sink shared between zero-heap BowfinFixedSliceOut
 * (growable == 0) and hosted CLI realloc buffers (growable == 1) so value,
 * diagnostic, and truncation-fallback rendering share one authoritative path.
 */
typedef struct BowfinRenderSink {
    char *data;
    size_t len;
    size_t cap;
    size_t limit;
    int fail_kind;
    int growable;
} BowfinRenderSink;

/*
 * Initialize a fixed-capacity zero-heap output sink enforcing the strict
 * BowfinFixedSliceOut invariant limit < storage_cap (with storage_cap >= 2)
 * so every payload byte within the configured limit plus a trailing NUL
 * terminator fits inside caller-supplied storage; valid limits that exceed
 * caller storage fail closed as BOWFIN_RENDER_HOST rather than BOWFIN_RENDER_LIMIT.
 */
static int bowfin_sink_init_fixed(
    BowfinRenderSink *sink,
    char *storage,
    size_t storage_cap,
    size_t limit
) {
    sink->data = storage;
    sink->len = 0u;
    sink->cap = storage_cap;
    sink->limit = limit;
    sink->fail_kind = BOWFIN_RENDER_OK;
    sink->growable = 0;
    if (limit == 0u || limit > BOWFIN_V2_MAX_RENDERED_OUTPUT) {
        sink->fail_kind = BOWFIN_RENDER_LIMIT;
        return 0;
    }
    if (storage == NULL || storage_cap < 2u || limit >= storage_cap) {
        sink->fail_kind = BOWFIN_RENDER_HOST;
        return 0;
    }
    storage[0] = '\0';
    return 1;
}

/*
 * Reset an existing sink in place for diagnostic or truncation fallback
 * rendering while preserving the strict limit < cap invariant on fixed sinks.
 */
static void bowfin_sink_reset_in_place(BowfinRenderSink *sink, size_t limit) {
    sink->len = 0u;
    sink->limit = limit;
    if (limit == 0u || limit > BOWFIN_V2_MAX_RENDERED_OUTPUT) {
        sink->fail_kind = BOWFIN_RENDER_LIMIT;
        return;
    }
    if (sink->growable == 0 &&
        (sink->data == NULL || sink->cap < 2u || limit >= sink->cap)) {
        sink->fail_kind = BOWFIN_RENDER_HOST;
        return;
    }
    sink->fail_kind = BOWFIN_RENDER_OK;
    if (sink->data != NULL && sink->cap > 0u) {
        sink->data[0] = '\0';
    }
}

#ifndef BOWFIN_RT_V2_FREESTANDING
static int bowfin_sink_init_growable(BowfinRenderSink *sink, size_t limit) {
    sink->data = NULL;
    sink->len = 0u;
    sink->cap = 0u;
    sink->limit = limit;
    sink->fail_kind = BOWFIN_RENDER_OK;
    sink->growable = 1;
    if (limit == 0u || limit > BOWFIN_V2_MAX_RENDERED_OUTPUT) {
        sink->fail_kind = BOWFIN_RENDER_LIMIT;
        return 0;
    }
    return 1;
}

static void bowfin_sink_free_growable(BowfinRenderSink *sink) {
    if (sink->growable != 0 && sink->data != NULL) {
        free(sink->data);
    }
    sink->data = NULL;
    sink->len = 0u;
    sink->cap = 0u;
}
#endif /* !BOWFIN_RT_V2_FREESTANDING */

static int bowfin_sink_push_bytes(BowfinRenderSink *sink, const char *s, size_t n) {
    if (sink->fail_kind != BOWFIN_RENDER_OK) {
        return 0;
    }
    if (n > sink->limit || sink->len > sink->limit - n) {
        sink->fail_kind = BOWFIN_RENDER_LIMIT;
        return 0;
    }
    if (sink->len + n + 1u > sink->cap) {
#ifndef BOWFIN_RT_V2_FREESTANDING
        if (sink->growable != 0) {
            size_t next_cap = sink->cap == 0u ? 128u : sink->cap * 2u;
            char *grown;
            while (next_cap < sink->len + n + 1u) {
                next_cap *= 2u;
            }
            grown = (char *)realloc(sink->data, next_cap);
            if (grown == NULL) {
                sink->fail_kind = BOWFIN_RENDER_HOST;
                return 0;
            }
            sink->data = grown;
            sink->cap = next_cap;
        } else
#endif
        {
            sink->fail_kind = BOWFIN_RENDER_HOST;
            return 0;
        }
    }
    if (n > 0u) {
        bowfin_copy_bytes(sink->data + sink->len, s, n);
        sink->len += n;
    }
    sink->data[sink->len] = '\0';
    return 1;
}

static int bowfin_sink_push_cstr(BowfinRenderSink *sink, const char *s) {
    return bowfin_sink_push_bytes(sink, s, bowfin_cstr_len(s));
}

static int bowfin_sink_push_u32(BowfinRenderSink *sink, uint32_t v) {
    char buf[16];
    size_t n = bowfin_format_u32(v, buf);
    return bowfin_sink_push_bytes(sink, buf, n);
}

static int bowfin_sink_push_u64(BowfinRenderSink *sink, uint64_t v) {
    char buf[48];
    bowfin_format_i128(v, INT64_C(0), buf);
    return bowfin_sink_push_cstr(sink, buf);
}

static int bowfin_sink_push_i64(BowfinRenderSink *sink, int64_t v) {
    char buf[48];
    int64_t sign_hi = v < INT64_C(0) ? INT64_C(-1) : INT64_C(0);
    bowfin_format_i128((uint64_t)v, sign_hi, buf);
    return bowfin_sink_push_cstr(sink, buf);
}

/* Public BowfinFixedSliceOut freestanding API wrappers over BowfinRenderSink. */

int bowfin_fixed_out_init(
    BowfinFixedSliceOut *out,
    char *storage,
    size_t storage_cap,
    size_t limit
) {
    BowfinRenderSink sink;
    int ok;
    if (out == NULL) {
        return 0;
    }
    ok = bowfin_sink_init_fixed(&sink, storage, storage_cap, limit);
    out->data = sink.data;
    out->len = sink.len;
    out->cap = sink.cap;
    out->limit = sink.limit;
    out->fail_kind = sink.fail_kind;
    return ok;
}

/*
 * Reset a public BowfinFixedSliceOut slice writer to length zero under a new
 * payload byte limit, enforcing both the global rendered-output ceiling and
 * the strict limit < cap NUL-termination invariant documented in bowfin_rt_v2.h.
 */
void bowfin_fixed_out_reset(BowfinFixedSliceOut *out, size_t limit) {
    if (out == NULL) {
        return;
    }
    out->len = 0u;
    out->limit = limit;
    if (limit == 0u || limit > BOWFIN_V2_MAX_RENDERED_OUTPUT) {
        out->fail_kind = BOWFIN_RENDER_LIMIT;
        return;
    }
    if (out->data == NULL || out->cap < 2u || limit >= out->cap) {
        out->fail_kind = BOWFIN_RENDER_HOST;
        return;
    }
    out->fail_kind = BOWFIN_RENDER_OK;
    out->data[0] = '\0';
}

int bowfin_fixed_out_push_bytes(BowfinFixedSliceOut *out, const char *s, size_t n) {
    BowfinRenderSink sink;
    int ok;
    if (out == NULL) {
        return 0;
    }
    sink.data = out->data;
    sink.len = out->len;
    sink.cap = out->cap;
    sink.limit = out->limit;
    sink.fail_kind = out->fail_kind;
    sink.growable = 0;
    ok = bowfin_sink_push_bytes(&sink, s, n);
    out->len = sink.len;
    out->fail_kind = sink.fail_kind;
    return ok;
}

int bowfin_fixed_out_push_cstr(BowfinFixedSliceOut *out, const char *s) {
    return bowfin_fixed_out_push_bytes(out, s, bowfin_cstr_len(s));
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
    BowfinRenderSink *out,
    const BowfinModuleMetaV2 *meta,
    uint32_t range_id,
    int64_t value
) {
    const BowfinRangeMetaV2 *r = bowfin_find_range_meta(meta, range_id);
    if (r == NULL || value < r->min_val || value > r->max_val) {
        out->fail_kind = BOWFIN_RENDER_INTEGRITY;
        return 0;
    }
    if (!bowfin_sink_push_bytes(out, r->name, (size_t)r->name_len)) return 0;
    if (!bowfin_sink_push_cstr(out, "(")) return 0;
    if (!bowfin_sink_push_i64(out, value)) return 0;
    return bowfin_sink_push_cstr(out, ")");
}

/*
 * Recursively format any materialized Bowfin root return value (Bool, Range,
 * Record, or nested two-payload Result) in exact byte-for-byte parity with
 * compiler/execution/render.rs. Live Resource payloads fail closed with
 * BOWFIN_RENDER_INTEGRITY at root egress.
 */
static int bowfin_render_typed_value(
    BowfinRenderSink *out,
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
            return bowfin_sink_push_cstr(out, b != 0u ? "Bool(true)" : "Bool(false)");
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
            if (!bowfin_sink_push_bytes(out, rec->name, (size_t)rec->name_len)) return 0;
            if (!bowfin_sink_push_cstr(out, " { ")) return 0;
            for (i = 0u; i < rec->field_count; ++i) {
                const BowfinFieldMetaV2 *f = &rec->fields[i];
                if (i != 0u && !bowfin_sink_push_cstr(out, ", ")) return 0;
                if (!bowfin_sink_push_bytes(out, f->name, (size_t)f->name_len)) return 0;
                if (!bowfin_sink_push_cstr(out, ": ")) return 0;
                if (!bowfin_render_range_val(out, meta, f->range_id, fields[i])) return 0;
            }
            return bowfin_sink_push_cstr(out, " }");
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
                if (!bowfin_sink_push_cstr(out, "Ok(")) return 0;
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
                return bowfin_sink_push_cstr(out, ")");
            }
            if (tag == 1u) {
                if (res->err_offset == 0u || res->err_offset >= res->byte_size) {
                    out->fail_kind = BOWFIN_RENDER_INTEGRITY;
                    return 0;
                }
                if (!bowfin_sink_push_cstr(out, "Error(")) return 0;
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
                return bowfin_sink_push_cstr(out, ")");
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
    BowfinRenderSink *out,
    const BowfinModuleMetaV2 *meta,
    const void *ret_buf
) {
    if (meta->root_ret_kind == BOWFIN_RET_KIND_VOID) {
        return bowfin_sink_push_cstr(out, "NoValue");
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
    BowfinRenderSink *out,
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

    (void)bowfin_sink_push_cstr(out, "error: ");
    switch (status) {
        case BOWFIN_STATUS_TRAP_RANGE: {
            const BowfinRangeMetaV2 *r = bowfin_find_range_meta(meta, range_id);
            char computed_str[48];
            bowfin_format_i128(ctx->trap_value_lo, ctx->trap_value_hi, computed_str);
            (void)bowfin_sink_push_cstr(out, "named-range trap: ");
            if (r != NULL) {
                (void)bowfin_sink_push_bytes(out, r->name, (size_t)r->name_len);
                (void)bowfin_sink_push_cstr(out, ", inclusive ");
                (void)bowfin_sink_push_i64(out, r->min_val);
                (void)bowfin_sink_push_cstr(out, "..");
                (void)bowfin_sink_push_i64(out, r->max_val);
            } else {
                (void)bowfin_sink_push_cstr(out, "invalid range, inclusive 0..0");
            }
            (void)bowfin_sink_push_cstr(out, ", computed ");
            (void)bowfin_sink_push_cstr(out, computed_str);
            break;
        }
        case BOWFIN_STATUS_LIMIT_FUEL:
            (void)bowfin_sink_push_cstr(
                out,
                "configured tool limit exhausted: steps (not a nontermination proof)"
            );
            break;
        case BOWFIN_STATUS_LIMIT_CALL_DEPTH:
            (void)bowfin_sink_push_cstr(
                out,
                "configured tool limit exhausted: call depth (not a nontermination proof)"
            );
            break;
        case BOWFIN_STATUS_LIMIT_EXPR_DEPTH:
            (void)bowfin_sink_push_cstr(
                out,
                "configured tool limit exhausted: expression depth (not a nontermination proof)"
            );
            break;
        case BOWFIN_STATUS_LIMIT_STORAGE:
            if (ctx->stop_subkind == BOWFIN_STOP_SUBKIND_LIVE_SENSOR_COUNT) {
                (void)bowfin_sink_push_cstr(
                    out,
                    "configured tool limit exhausted: live Sensor count (not a nontermination proof)"
                );
            } else {
                (void)bowfin_sink_push_cstr(
                    out,
                    "configured tool limit exhausted: working storage (not a nontermination proof)"
                );
            }
            break;
        case BOWFIN_STATUS_HOST_FAILURE:
            if (ctx->stop_subkind == BOWFIN_STOP_SUBKIND_HOST_RELEASE_FAILURE ||
                ctx->stop_subkind == BOWFIN_STOP_SUBKIND_HOST_BOUNDARY_FAILURE) {
                (void)bowfin_sink_push_cstr(
                    out,
                    "detected host/tool failure: modeled abstract Host"
                );
            } else {
                (void)bowfin_sink_push_cstr(out, "detected host/tool failure: native runtime");
            }
            break;
        default:
            (void)bowfin_sink_push_cstr(
                out,
                "execution integrity failure: native ABI contract"
            );
            break;
    }

    (void)bowfin_sink_push_cstr(out, "\n  operation at ");
    (void)bowfin_sink_push_u32(out, op_line);
    (void)bowfin_sink_push_cstr(out, ":");
    (void)bowfin_sink_push_u32(out, op_col);

    if (has_expr != 0u) {
        (void)bowfin_sink_push_cstr(out, "\n  expression at ");
        (void)bowfin_sink_push_u32(out, expr_line);
        (void)bowfin_sink_push_cstr(out, ":");
        (void)bowfin_sink_push_u32(out, expr_col);
    }

    for (i = 0u; i < ctx->trace_len && out->fail_kind == BOWFIN_RENDER_OK; ++i) {
        uint32_t cs_id = ctx->trace_call_sites[i];
        if (cs_id < meta->call_site_count && meta->call_sites != NULL) {
            const BowfinCallSiteV2 *cs = &meta->call_sites[cs_id];
            const BowfinFunctionMetaV2 *fnm = bowfin_find_fn_meta(meta, cs->callee_function_id);
            (void)bowfin_sink_push_cstr(out, "\n  call ");
            if (fnm != NULL) {
                (void)bowfin_sink_push_bytes(out, fnm->name, (size_t)fnm->name_len);
            } else {
                (void)bowfin_sink_push_cstr(out, "invalid function");
            }
            (void)bowfin_sink_push_cstr(out, " at ");
            (void)bowfin_sink_push_u32(out, cs->call_line);
            (void)bowfin_sink_push_cstr(out, ":");
            (void)bowfin_sink_push_u32(out, cs->call_col);
        }
    }

    if (ctx->trace_truncated != 0u) {
        (void)bowfin_sink_push_cstr(out, "\n  [call trace truncated]");
    }

    if (out->fail_kind == BOWFIN_RENDER_LIMIT) {
        bowfin_sink_reset_in_place(out, out->limit);
        if (out->fail_kind != BOWFIN_RENDER_OK) {
            return 0;
        }
        if (!bowfin_sink_push_cstr(out, "error: diagnostic truncated at ") ||
            !bowfin_sink_push_u32(out, op_line) ||
            !bowfin_sink_push_cstr(out, ":") ||
            !bowfin_sink_push_u32(out, op_col)) {
            return 0;
        }
        return 1;
    }

    return out->fail_kind == BOWFIN_RENDER_OK;
}

/*
 * Complete render.rs-identical post-invocation formatting (including value-limit
 * and emergency-truncation fallbacks) into a BowfinRenderSink, writing the CLI
 * exit code (0, 1, or 2) to *out_exit_code and returning a NUL-terminated string
 * pointer (either sink->data or a static read-only emergency diagnostic).
 */
static const char *bowfin_finalize_rendered_invocation(
    BowfinRenderSink *rendered,
    const BowfinModuleMetaV2 *meta,
    const BowfinExecCtx *ctx,
    BowfinStatus status,
    const void *ret_ptr,
    int *out_exit_code
) {
    int rendered_ok;
    int exit_code;

    if (status == BOWFIN_STATUS_OK) {
        rendered_ok = bowfin_render_ok_result(rendered, meta, ret_ptr);
        if (!rendered_ok) {
            if (rendered->fail_kind == BOWFIN_RENDER_LIMIT) {
                bowfin_sink_reset_in_place(rendered, rendered->limit);
                if (rendered->fail_kind == BOWFIN_RENDER_OK) {
                    if (bowfin_sink_push_cstr(
                            rendered,
                            "error: configured tool limit exhausted: rendered output "
                            "(not a nontermination proof)\n  operation at 1:1"
                        )) {
                        rendered_ok = 1;
                    } else if (rendered->fail_kind == BOWFIN_RENDER_LIMIT) {
                        bowfin_sink_reset_in_place(rendered, rendered->limit);
                        if (bowfin_sink_push_cstr(
                                rendered,
                                "error: diagnostic truncated at 1:1"
                            )) {
                            rendered_ok = 1;
                        }
                    }
                }
            }
            exit_code = (rendered->fail_kind == BOWFIN_RENDER_HOST) ? 2 : 1;
        } else {
            exit_code = 0;
        }
    } else {
        rendered_ok = bowfin_render_stop_error(rendered, meta, ctx, status);
        exit_code = (status == BOWFIN_STATUS_HOST_FAILURE) ? 2 : 1;
    }

    if (rendered_ok && rendered->data != NULL) {
        *out_exit_code = exit_code;
        return rendered->data;
    }
    if (rendered->fail_kind == BOWFIN_RENDER_HOST) {
        *out_exit_code = 2;
        return "error: detected host/tool failure: render allocation [diagnostic unavailable]";
    }
    if (rendered->fail_kind == BOWFIN_RENDER_LIMIT) {
        if (status == BOWFIN_STATUS_HOST_FAILURE) {
            *out_exit_code = 2;
            return "error: detected host/tool failure [diagnostic truncated: rendering allowance exhausted]";
        }
        *out_exit_code = exit_code;
        return "error: diagnostic rendering allowance exhausted [truncated]";
    }
    *out_exit_code = exit_code;
    return "error: diagnostic rendering integrity failure [diagnostic unavailable]";
}

/*
 * Zero-heap freestanding entrypoint formatting the completed invocation value
 * or diagnostic directly into caller-owned BowfinFixedSliceOut storage. If an
 * emergency truncation fallback string is required because limit was smaller
 * than the shortest truncated span message, copies or references the emergency
 * diagnostic cleanly when storage capacity permits.
 */
int bowfin_rt_v2_render_invocation_to_slice(
    BowfinFixedSliceOut *out,
    const BowfinModuleMetaV2 *meta,
    const BowfinExecCtx *ctx,
    BowfinStatus status,
    const void *ret_ptr,
    int *out_exit_code
) {
    BowfinRenderSink sink;
    const char *final_text;
    int exit_code = 1;

    if (out == NULL || meta == NULL || ctx == NULL || out_exit_code == NULL) {
        return 0;
    }
    if (out->limit == 0u || out->limit > BOWFIN_V2_MAX_RENDERED_OUTPUT) {
        out->fail_kind = BOWFIN_RENDER_LIMIT;
        return 0;
    }
    if (out->data == NULL || out->cap < 2u || out->limit >= out->cap) {
        out->fail_kind = BOWFIN_RENDER_HOST;
        return 0;
    }
    sink.data = out->data;
    sink.len = out->len;
    sink.cap = out->cap;
    sink.limit = out->limit;
    sink.fail_kind = out->fail_kind;
    sink.growable = 0;

    final_text = bowfin_finalize_rendered_invocation(
        &sink,
        meta,
        ctx,
        status,
        ret_ptr,
        &exit_code
    );
    *out_exit_code = exit_code;
    out->fail_kind = sink.fail_kind;

    if (final_text == out->data) {
        out->len = sink.len;
        return 1;
    }
    /* Copy static emergency fallback string into caller slice if cap permits. */
    {
        size_t flen = bowfin_cstr_len(final_text);
        if (flen + 1u > out->cap) {
            out->fail_kind = BOWFIN_RENDER_HOST;
            return 0;
        }
        bowfin_copy_bytes(out->data, final_text, flen);
        out->data[flen] = '\0';
        out->len = flen;
        return 1;
    }
}

/*
 * Format the complete --machine-receipt key-value header and ---RENDERED---
 * section into a zero-heap BowfinFixedSliceOut buffer so freestanding Layer-A
 * QEMU tests emit byte-for-byte identical receipts over ARM semihosting.
 */
/*
 * Format the structured --machine-receipt key-value metadata header ending at
 * ---RENDERED---\n into a BowfinRenderSink so both single-buffer and streaming
 * freestanding callers share one authoritative receipt serializer.
 */
static int bowfin_format_machine_receipt_header_to_sink(
    BowfinRenderSink *out,
    const BowfinModuleMetaV2 *meta,
    const BowfinExecCtx *ctx,
    BowfinStatus status,
    int exit_code
) {
    uint32_t t;
    if (!bowfin_sink_push_cstr(out, "status=") ||
        !bowfin_sink_push_u32(out, status) ||
        !bowfin_sink_push_cstr(out, "\nexit_code=") ||
        !bowfin_sink_push_i64(out, (int64_t)exit_code) ||
        !bowfin_sink_push_cstr(out, "\nfuel_remaining=") ||
        !bowfin_sink_push_u64(out, ctx->fuel_remaining) ||
        !bowfin_sink_push_cstr(out, "\nfuel_spent=") ||
        !bowfin_sink_push_u64(out, ctx->fuel_spent) ||
        !bowfin_sink_push_cstr(out, "\ncall_depth=") ||
        !bowfin_sink_push_u32(out, ctx->call_depth) ||
        !bowfin_sink_push_cstr(out, "\nn2b_zeroed=") ||
        !bowfin_sink_push_i64(out, (int64_t)bowfin_rt_v2_n2b_slots_are_zeroed(ctx)) ||
        !bowfin_sink_push_cstr(out, "\nstop_site_id=") ||
        !bowfin_sink_push_u32(out, ctx->stop_site_id) ||
        !bowfin_sink_push_cstr(out, "\ntrap_value_lo=") ||
        !bowfin_sink_push_u64(out, ctx->trap_value_lo) ||
        !bowfin_sink_push_cstr(out, "\ntrap_value_hi=") ||
        !bowfin_sink_push_i64(out, ctx->trap_value_hi) ||
        !bowfin_sink_push_cstr(out, "\ntrace_len=") ||
        !bowfin_sink_push_u32(out, ctx->trace_len) ||
        !bowfin_sink_push_cstr(out, "\ntrace_truncated=") ||
        !bowfin_sink_push_u32(out, (uint32_t)ctx->trace_truncated) ||
        !bowfin_sink_push_cstr(out, "\ntrace_call_sites=")) {
        return 0;
    }
    for (t = 0u; t < ctx->trace_len; ++t) {
        if (t != 0u && !bowfin_sink_push_cstr(out, ",")) {
            return 0;
        }
        if (!bowfin_sink_push_u32(out, ctx->trace_call_sites[t])) {
            return 0;
        }
    }
    if (meta->has_trusted_profile != 0u && ctx->custody_table != NULL) {
        const BowfinCustodySessionV2 *s =
            (const BowfinCustodySessionV2 *)ctx->custody_table;
        if (!bowfin_sink_push_cstr(out, "\nlive_sensors=") ||
            !bowfin_sink_push_u32(out, s->live_count) ||
            !bowfin_sink_push_cstr(out, "\nentries_high_water=") ||
            !bowfin_sink_push_u32(out, s->entries_high_water) ||
            !bowfin_sink_push_cstr(out, "\naudit_truncated=") ||
            !bowfin_sink_push_u32(out, s->audit_truncated) ||
            !bowfin_sink_push_cstr(out, "\naudit_events=")) {
            return 0;
        }
        for (t = 0u; t < s->audit_len; ++t) {
            const BowfinAuditEventV2 *ev = &s->audit_events[t];
            if (t != 0u && !bowfin_sink_push_cstr(out, ",")) {
                return 0;
            }
            if (!bowfin_sink_push_u32(out, ev->kind) ||
                !bowfin_sink_push_cstr(out, ":") ||
                !bowfin_sink_push_u64(out, ev->subject_id) ||
                !bowfin_sink_push_cstr(out, ":") ||
                !bowfin_sink_push_u32(out, ev->aux)) {
                return 0;
            }
        }
        if (!bowfin_sink_push_cstr(out, "\n")) {
            return 0;
        }
    } else {
        if (!bowfin_sink_push_cstr(
                out,
                "\nlive_sensors=0\nentries_high_water=0\naudit_truncated=0\naudit_events=\n"
            )) {
            return 0;
        }
    }
    return bowfin_sink_push_cstr(out, "---RENDERED---\n");
}

static int bowfin_format_machine_receipt_to_sink(
    BowfinRenderSink *out,
    const BowfinModuleMetaV2 *meta,
    const BowfinExecCtx *ctx,
    BowfinStatus status,
    int exit_code,
    const char *rendered_text
) {
    if (!bowfin_format_machine_receipt_header_to_sink(out, meta, ctx, status, exit_code) ||
        !bowfin_sink_push_cstr(out, rendered_text) ||
        !bowfin_sink_push_cstr(out, "\n")) {
        return 0;
    }
    return 1;
}

int bowfin_rt_v2_format_machine_receipt_header_to_slice(
    BowfinFixedSliceOut *out,
    const BowfinModuleMetaV2 *meta,
    const BowfinExecCtx *ctx,
    BowfinStatus status,
    int exit_code
) {
    BowfinRenderSink sink;
    int ok;
    if (out == NULL || meta == NULL || ctx == NULL ||
        out->data == NULL || out->cap < 2u ||
        out->limit == 0u || out->limit > BOWFIN_V2_MAX_RENDERED_OUTPUT ||
        out->limit >= out->cap) {
        if (out != NULL) {
            out->fail_kind = (out->limit == 0u || out->limit > BOWFIN_V2_MAX_RENDERED_OUTPUT)
                ? BOWFIN_RENDER_LIMIT
                : BOWFIN_RENDER_HOST;
        }
        return 0;
    }
    sink.data = out->data;
    sink.len = out->len;
    sink.cap = out->cap;
    sink.limit = out->limit;
    sink.fail_kind = out->fail_kind;
    sink.growable = 0;
    ok = bowfin_format_machine_receipt_header_to_sink(&sink, meta, ctx, status, exit_code);
    out->len = sink.len;
    out->fail_kind = sink.fail_kind;
    return ok;
}

int bowfin_rt_v2_format_machine_receipt_to_slice(
    BowfinFixedSliceOut *out,
    const BowfinModuleMetaV2 *meta,
    const BowfinExecCtx *ctx,
    BowfinStatus status,
    int exit_code,
    const char *rendered_text
) {
    BowfinRenderSink sink;
    int ok;
    if (out == NULL || meta == NULL || ctx == NULL || rendered_text == NULL ||
        out->data == NULL || out->cap < 2u ||
        out->limit == 0u || out->limit > BOWFIN_V2_MAX_RENDERED_OUTPUT ||
        out->limit >= out->cap) {
        if (out != NULL) {
            out->fail_kind = (out->limit == 0u || out->limit > BOWFIN_V2_MAX_RENDERED_OUTPUT)
                ? BOWFIN_RENDER_LIMIT
                : BOWFIN_RENDER_HOST;
        }
        return 0;
    }
    sink.data = out->data;
    sink.len = out->len;
    sink.cap = out->cap;
    sink.limit = out->limit;
    sink.fail_kind = out->fail_kind;
    sink.growable = 0;
    ok = bowfin_format_machine_receipt_to_sink(
        &sink,
        meta,
        ctx,
        status,
        exit_code,
        rendered_text
    );
    out->len = sink.len;
    out->fail_kind = sink.fail_kind;
    return ok;
}

#ifndef BOWFIN_RT_V2_FREESTANDING
/* =========================================================================
 * Hosted OS Standalone CLI Wrapper (omitted on BOWFIN_RT_V2_FREESTANDING)
 * ========================================================================= */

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

    int64_t stack_ret_words[BOWFIN_RT_V2_ROOT_RET_WORDS];
    void *ret_ptr = NULL;
    BowfinExecCtx ctx;
    BowfinStatus status;
    BowfinRenderSink rendered;
    const char *final_text;
    int exit_code = 1;

    _Static_assert(
        sizeof(stack_ret_words) >= (size_t)(BOWFIN_RT_V2_ROOT_RET_BYTES),
        "stack_ret_words must cover BOWFIN_RT_V2_ROOT_RET_BYTES"
    );

#ifdef _WIN32
    /*
     * Switch stdout and stderr to untranslated binary LF mode before any early
     * CLI validation error, rendered value or diagnostic, or --machine-receipt
     * write so standalone Windows .exe output matches Linux and reference
     * interpreter output byte-for-byte without CRLF expansion.
     */
    (void)_setmode(_fileno(stdout), _O_BINARY);
    (void)_setmode(_fileno(stderr), _O_BINARY);
#endif

    for (i = 1; i < argc; ++i) {
        uint64_t tmp = 0u;
        if (bowfin_rt_v2_cstr_eq(argv[i], "--machine-receipt")) {
            machine_receipt = 1;
        } else if (bowfin_rt_v2_cstr_eq(argv[i], "--steps") && i + 1 < argc) {
            if (!bowfin_rt_v2_parse_u64_ascii(argv[++i], 1u, BOWFIN_V2_MAX_STEPS, &tmp)) {
                fprintf(stderr, "error: invalid --steps override\n");
                return 2;
            }
            steps = tmp;
        } else if (bowfin_rt_v2_cstr_eq(argv[i], "--call-depth") && i + 1 < argc) {
            if (!bowfin_rt_v2_parse_u64_ascii(argv[++i], 1u, BOWFIN_V2_MAX_CALL_DEPTH, &tmp)) {
                fprintf(stderr, "error: invalid --call-depth override\n");
                return 2;
            }
            call_depth = (uint32_t)tmp;
        } else if (bowfin_rt_v2_cstr_eq(argv[i], "--expr-depth") && i + 1 < argc) {
            if (!bowfin_rt_v2_parse_u64_ascii(argv[++i], 1u, BOWFIN_V2_MAX_EXPR_DEPTH, &tmp)) {
                fprintf(stderr, "error: invalid --expr-depth override\n");
                return 2;
            }
            expr_depth = (uint32_t)tmp;
        } else if (bowfin_rt_v2_cstr_eq(argv[i], "--trace-depth") && i + 1 < argc) {
            if (!bowfin_rt_v2_parse_u64_ascii(argv[++i], 1u, BOWFIN_V2_MAX_TRACE_DEPTH, &tmp)) {
                fprintf(stderr, "error: invalid --trace-depth override\n");
                return 2;
            }
            trace_depth = (uint32_t)tmp;
        } else if (bowfin_rt_v2_cstr_eq(argv[i], "--rendered-output") && i + 1 < argc) {
            if (!bowfin_rt_v2_parse_u64_ascii(
                    argv[++i], 1u, (uint64_t)BOWFIN_V2_MAX_RENDERED_OUTPUT, &tmp)) {
                fprintf(stderr, "error: invalid --rendered-output override\n");
                return 2;
            }
            rendered_output = (size_t)tmp;
        } else if (bowfin_rt_v2_cstr_eq(argv[i], "--scenario") && i + 1 < argc) {
            if (!bowfin_rt_v2_parse_scenario_ascii(argv[++i], &scenario_override)) {
                fprintf(stderr, "error: invalid --scenario override\n");
                return 2;
            }
            has_scenario_override = 1;
        } else if (bowfin_rt_v2_cstr_eq(argv[i], "--sensor-limit") && i + 1 < argc) {
            if (!bowfin_rt_v2_parse_u64_ascii(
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

    if (meta->root_ret_bytes > (uint32_t)sizeof(stack_ret_words)) {
        fprintf(
            stderr,
            "error: execution integrity failure: root return size exceeds compiled buffer\n"
        );
        return 1;
    }

    if (meta->root_ret_kind != BOWFIN_RET_KIND_VOID) {
        bowfin_rt_v2_zero_bytes(stack_ret_words, sizeof(stack_ret_words));
        ret_ptr = (void *)stack_ret_words;
    }

    bowfin_rt_v2_ctx_init(&ctx, steps, call_depth, expr_depth, trace_depth);
    if (meta->has_trusted_profile != 0u) {
#ifdef BOWFIN_RT_V2_ENABLE_SENSOR_DEMO
        if (!bowfin_rt_v2_bind_standalone_sensor_demo(
                &ctx,
                meta,
                has_scenario_override,
                scenario_override,
                has_sensor_limit_override,
                sensor_limit_override
            )) {
            fprintf(
                stderr,
                "error: execution integrity failure: invalid trusted profile metadata\n"
            );
            return 1;
        }
#else
        (void)has_scenario_override;
        (void)scenario_override;
        (void)has_sensor_limit_override;
        (void)sensor_limit_override;
        fprintf(
            stderr,
            "error: execution integrity failure: trusted profile runtime support not linked\n"
        );
        return 1;
#endif
    }

    status = bowfin_rt_v2_invoke_root(&ctx, meta, ret_ptr);

    if (!bowfin_sink_init_growable(&rendered, rendered_output)) {
        fprintf(stderr, "error: configured tool limit exhausted: rendered output\n");
        return 1;
    }

    final_text = bowfin_finalize_rendered_invocation(
        &rendered,
        meta,
        &ctx,
        status,
        ret_ptr,
        &exit_code
    );

    if (machine_receipt) {
        BowfinRenderSink receipt_sink;
        if (!bowfin_sink_init_growable(&receipt_sink, BOWFIN_V2_MAX_RENDERED_OUTPUT) ||
            !bowfin_format_machine_receipt_to_sink(
                &receipt_sink,
                meta,
                &ctx,
                status,
                exit_code,
                final_text
            ) ||
            receipt_sink.data == NULL) {
            bowfin_sink_free_growable(&receipt_sink);
            bowfin_sink_free_growable(&rendered);
            return 2;
        }
        if (fwrite(receipt_sink.data, 1u, receipt_sink.len, stdout) != receipt_sink.len ||
            fflush(stdout) != 0) {
            bowfin_sink_free_growable(&receipt_sink);
            bowfin_sink_free_growable(&rendered);
            return 2;
        }
        bowfin_sink_free_growable(&receipt_sink);
    } else if (exit_code == 0) {
        if (fprintf(stdout, "%s\n", final_text) < 0 || fflush(stdout) != 0) {
            bowfin_sink_free_growable(&rendered);
            return 2;
        }
    } else {
        if (fprintf(stderr, "%s\n", final_text) < 0 || fflush(stderr) != 0) {
            exit_code = 2;
        }
    }

    bowfin_sink_free_growable(&rendered);
    return exit_code;
}

#ifndef BOWFIN_RT_V2_NO_MAIN
int main(int argc, char **argv) {
    return bowfin_rt_v2_host_main(argc, argv, &bowfin_v2_module_meta);
}
#endif /* !BOWFIN_RT_V2_NO_MAIN */
#endif /* !BOWFIN_RT_V2_FREESTANDING */
#endif /* !BOWFIN_RT_V2_SHARED_OBJECT */
