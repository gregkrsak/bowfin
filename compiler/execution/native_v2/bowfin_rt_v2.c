/*
 * BED-038 Stage N2 Replaceable Host Runtime Adapter (bowfin_rt_v2.c, BowfinAbiV2 v3).
 *
 * Implements:
 * 1. The versioned bowfin_rt_v2_* accounting, depth, call-trace unwind, return
 *    export-site tracking, and 128-bit range-trap primitives called by Direct
 *    LLVM and Restricted C17.
 * 2. Root invocation harness (bowfin_rt_v2_invoke_root) matching
 *    Machine::start -> Machine::enter -> Machine::result_export.
 * 3. render.rs-identical bounded value and diagnostic rendering (including
 *    arbitrarily nested Ok(...) and canonical Error(...) tagged Results) plus
 *    optional --machine-receipt structured verification output.
 */
#include "bowfin_rt_v2.h"

#include <errno.h>
#include <inttypes.h>
#include <limits.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

__extension__ typedef unsigned __int128 bowfin_rt_u128;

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

int bowfin_rt_v2_n2b_slots_are_zeroed(const BowfinExecCtx *ctx) {
    if (ctx == NULL) {
        return 0;
    }
    return ctx->cleanup_frame_head == NULL &&
           ctx->custody_table == NULL &&
           ctx->host_ops == NULL &&
           ctx->terminal_state_tag == 0u &&
           ctx->reserved_flags == 0u;
}

void bowfin_rt_v2_ctx_init(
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
    ctx->reserved_flags = 0u;
}

static void bowfin_rt_v2_prepare_stop(BowfinExecCtx *ctx, uint32_t site_id) {
    ctx->stop_site_id = site_id;
    ctx->trace_len = 0u;
    ctx->trace_truncated = 0u;
}

BowfinStatus bowfin_rt_v2_charge_fuel(BowfinExecCtx *ctx, uint32_t units, uint32_t site_id) {
    uint64_t amount = (uint64_t)units;
    if (ctx == NULL || units == 0u) {
        return BOWFIN_STATUS_INTERNAL_INTEGRITY;
    }
    if (ctx->fuel_remaining < amount || (UINT64_MAX - ctx->fuel_spent) < amount) {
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
    if (ctx == NULL || !bowfin_rt_v2_n2b_slots_are_zeroed(ctx) || ctx->call_depth == UINT32_MAX) {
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
 * post-frame root Result export step at the exact outermost return origin
 * without modifying BowfinExecCtx layout or any Stage N2B-2 custody slot.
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

BowfinStatus bowfin_rt_v2_invoke_root(
    BowfinExecCtx *ctx,
    const BowfinModuleMetaV2 *meta,
    void *out_ret
) {
    BowfinStatus st;
    if (ctx == NULL || meta == NULL || meta->abi_version != BOWFIN_ABI_V2_VERSION ||
        meta->root_thunk == NULL || ctx->call_depth != 0u ||
        meta->root_ret_bytes > BOWFIN_V2_MAX_ROOT_RET_BYTES ||
        !bowfin_rt_v2_n2b_slots_are_zeroed(ctx)) {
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
        return st;
    }
    st = bowfin_rt_v2_check_call_depth(ctx, meta->root_call_depth_site_id);
    if (st != BOWFIN_STATUS_OK) {
        return st;
    }
    st = bowfin_rt_v2_enter_frame(ctx);
    if (st != BOWFIN_STATUS_OK) {
        return st;
    }

    ctx->trap_value_lo = UINT64_C(0);
    st = meta->root_thunk(ctx, out_ret);
    if (st == BOWFIN_STATUS_OK) {
        uint32_t export_site_id = (uint32_t)ctx->trap_value_lo;
        ctx->trap_value_lo = UINT64_C(0);
        bowfin_rt_v2_leave_frame_ok(ctx);
        if (ctx->call_depth != 0u || !bowfin_rt_v2_n2b_slots_are_zeroed(ctx)) {
            return BOWFIN_STATUS_INTERNAL_INTEGRITY;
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
                return st;
            }
        }
    } else {
        bowfin_rt_v2_leave_frame_err(ctx, meta->root_call_site_id);
    }
    return st;
}

/* --- Bounded render.rs-identical output buffer --- */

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

static void bowfin_format_i128(uint64_t lo, int64_t hi, char out_buf[48]) {
    bowfin_rt_u128 bits = ((bowfin_rt_u128)lo) | (((bowfin_rt_u128)(uint64_t)hi) << 64);
    bowfin_rt_u128 mag;
    char rev[44];
    size_t rlen = 0u;
    size_t pos = 0u;

    if (hi < 0) {
        out_buf[pos++] = '-';
        mag = (~bits) + (bowfin_rt_u128)1u;
    } else {
        mag = bits;
    }
    if (mag == 0u) {
        out_buf[pos++] = '0';
        out_buf[pos] = '\0';
        return;
    }
    while (mag > 0u) {
        unsigned digit = (unsigned)(mag % (bowfin_rt_u128)10u);
        rev[rlen++] = (char)('0' + digit);
        mag /= (bowfin_rt_u128)10u;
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
 * compiler/execution/render.rs. Result error variants always render with the
 * canonical "Error(...)" prefix even when constructed via the Err(...) alias.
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
            (void)bowfin_out_push_cstr(
                out,
                "configured tool limit exhausted: working storage (not a nontermination proof)"
            );
            break;
        case BOWFIN_STATUS_HOST_FAILURE:
            (void)bowfin_out_push_cstr(out, "detected host/tool failure: native runtime");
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
            (void)bowfin_out_push_cstr(out, " at ");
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

int bowfin_rt_v2_host_main(int argc, char **argv, const BowfinModuleMetaV2 *meta) {
    uint64_t steps = BOWFIN_V2_DEFAULT_STEPS;
    uint32_t call_depth = BOWFIN_V2_DEFAULT_CALL_DEPTH;
    uint32_t expr_depth = BOWFIN_V2_DEFAULT_EXPR_DEPTH;
    uint32_t trace_depth = BOWFIN_V2_DEFAULT_TRACE_DEPTH;
    size_t rendered_output = BOWFIN_V2_DEFAULT_RENDERED_OUTPUT;
    int machine_receipt = 0;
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
        } else {
            fprintf(stderr, "error: unknown native runtime argument: %s\n", argv[i]);
            return 2;
        }
    }

    if (meta == NULL) {
        fprintf(stderr, "error: execution integrity failure: null module metadata\n");
        return 1;
    }

    if (meta->root_ret_kind != BOWFIN_RET_KIND_VOID) {
        memset(stack_ret_words, 0, sizeof(stack_ret_words));
        ret_ptr = (void *)stack_ret_words;
    }

    bowfin_rt_v2_ctx_init(&ctx, steps, call_depth, expr_depth, trace_depth);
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
            printf("\n---RENDERED---\n%s\n", final_text);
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
#endif
