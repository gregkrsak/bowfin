/*
 * BED-038 Stage N2A Frozen Private Native ABI & Minimal Host Adapter Header
 * (`bowfin_rt_v2.h`).
 *
 * Includes only ISO C17 freestanding headers (<stddef.h> and <stdint.h>) so
 * generated Restricted C17 translation units see zero raw libc declarations.
 */
#ifndef BOWFIN_RT_V2_H
#define BOWFIN_RT_V2_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define BOWFIN_ABI_V2_VERSION UINT32_C(2)
#define BOWFIN_V2_TRACE_CAPACITY 64u
#define BOWFIN_V2_NO_SITE_ID UINT32_MAX
#define BOWFIN_V2_NO_RANGE_ID UINT32_MAX

typedef uint32_t BowfinStatus;

enum BowfinStatusCode {
    BOWFIN_STATUS_OK = 0u,
    BOWFIN_STATUS_TRAP_RANGE = 1u,
    BOWFIN_STATUS_TRAP_ARITH = 2u,
    BOWFIN_STATUS_LIMIT_FUEL = 3u,
    BOWFIN_STATUS_LIMIT_CALL_DEPTH = 4u,
    BOWFIN_STATUS_LIMIT_EXPR_DEPTH = 5u,
    BOWFIN_STATUS_LIMIT_STORAGE = 6u,
    BOWFIN_STATUS_HOST_FAILURE = 7u,
    BOWFIN_STATUS_INTERNAL_INTEGRITY = 8u
};

enum BowfinReturnKindV2 {
    BOWFIN_RET_KIND_VOID = 0u,
    BOWFIN_RET_KIND_BOOL = 1u,
    BOWFIN_RET_KIND_RANGE = 2u,
    BOWFIN_RET_KIND_RECORD = 3u
};

/* Pinned Stage N2B linear Resource ABI handle (slot_index | (generation << 32)). */
typedef uint64_t BowfinResourceHandleV2;

typedef struct BowfinStopSiteV2 {
    uint32_t op_line;
    uint32_t op_col;
    uint32_t expr_line;
    uint32_t expr_col;
    uint32_t has_expr;
    uint32_t range_id;
} BowfinStopSiteV2;

typedef struct BowfinCallSiteV2 {
    uint32_t callee_function_id;
    uint32_t call_line;
    uint32_t call_col;
} BowfinCallSiteV2;

typedef struct BowfinExecCtx {
    _Alignas(8) uint64_t fuel_remaining;
    uint64_t fuel_spent;
    uint32_t call_depth;
    uint32_t call_depth_limit;
    uint32_t expr_depth_limit;
    uint32_t stop_site_id;
    uint64_t trap_value_lo;
    int64_t trap_value_hi;
    uint32_t trace_limit;
    uint32_t trace_len;
    uint8_t trace_truncated;
    uint8_t trace_pad[3];
    uint32_t trace_align_pad;
    uint32_t trace_call_sites[BOWFIN_V2_TRACE_CAPACITY];

    /* Zeroed/inert Stage N2B custody slots (activated in Stage N2B). */
    void *cleanup_frame_head;
    void *custody_table;
    void *host_ops;
    uint32_t terminal_state_tag;
    uint32_t reserved_flags;
} BowfinExecCtx;

typedef struct BowfinRangeMetaV2 {
    uint32_t range_id;
    uint32_t name_len;
    const char *name;
    int64_t min_val;
    int64_t max_val;
} BowfinRangeMetaV2;

typedef struct BowfinFieldMetaV2 {
    uint32_t field_id;
    uint32_t decl_index;
    uint32_t range_id;
    uint32_t name_len;
    const char *name;
} BowfinFieldMetaV2;

typedef struct BowfinRecordMetaV2 {
    uint32_t record_id;
    uint32_t field_count;
    uint32_t name_len;
    uint32_t reserved_pad;
    const char *name;
    const BowfinFieldMetaV2 *fields;
} BowfinRecordMetaV2;

typedef struct BowfinFunctionMetaV2 {
    uint32_t function_id;
    uint32_t name_len;
    const char *name;
} BowfinFunctionMetaV2;

typedef BowfinStatus (*BowfinRootThunkV2)(
    BowfinExecCtx *ctx,
    void *out_ret
);

typedef struct BowfinModuleMetaV2 {
    uint32_t abi_version;
    uint32_t root_function_id;
    uint32_t root_fuel_site_id;
    uint32_t root_call_depth_site_id;
    uint32_t root_call_site_id;
    uint32_t root_ret_kind;
    uint32_t root_ret_type_id;
    uint32_t root_ret_bytes;
    uint32_t range_count;
    uint32_t record_count;
    uint32_t stop_site_count;
    uint32_t call_site_count;
    uint32_t function_count;
    uint32_t reserved_pad;
    BowfinRootThunkV2 root_thunk;
    const BowfinRangeMetaV2 *ranges;
    const BowfinRecordMetaV2 *records;
    const BowfinStopSiteV2 *stop_sites;
    const BowfinCallSiteV2 *call_sites;
    const BowfinFunctionMetaV2 *functions;
} BowfinModuleMetaV2;

/* Compile-time BowfinAbiV2 layout & offset assertions matching abi.rs. */
_Static_assert(sizeof(BowfinStatus) == 4u, "BowfinStatus size");
_Static_assert(_Alignof(BowfinStatus) == 4u, "BowfinStatus align");
_Static_assert(sizeof(BowfinResourceHandleV2) == 8u, "BowfinResourceHandleV2 size");
_Static_assert(_Alignof(BowfinResourceHandleV2) == 8u, "BowfinResourceHandleV2 align");
_Static_assert(sizeof(BowfinStopSiteV2) == 24u, "BowfinStopSiteV2 size");
_Static_assert(_Alignof(BowfinStopSiteV2) == 4u, "BowfinStopSiteV2 align");
_Static_assert(sizeof(BowfinCallSiteV2) == 12u, "BowfinCallSiteV2 size");
_Static_assert(_Alignof(BowfinCallSiteV2) == 4u, "BowfinCallSiteV2 align");

_Static_assert(_Alignof(BowfinExecCtx) == 8u, "BowfinExecCtx align");
_Static_assert(offsetof(BowfinExecCtx, fuel_remaining) == 0u, "offset fuel_remaining");
_Static_assert(offsetof(BowfinExecCtx, fuel_spent) == 8u, "offset fuel_spent");
_Static_assert(offsetof(BowfinExecCtx, call_depth) == 16u, "offset call_depth");
_Static_assert(offsetof(BowfinExecCtx, call_depth_limit) == 20u, "offset call_depth_limit");
_Static_assert(offsetof(BowfinExecCtx, expr_depth_limit) == 24u, "offset expr_depth_limit");
_Static_assert(offsetof(BowfinExecCtx, stop_site_id) == 28u, "offset stop_site_id");
_Static_assert(offsetof(BowfinExecCtx, trap_value_lo) == 32u, "offset trap_value_lo");
_Static_assert(offsetof(BowfinExecCtx, trap_value_hi) == 40u, "offset trap_value_hi");
_Static_assert(offsetof(BowfinExecCtx, trace_limit) == 48u, "offset trace_limit");
_Static_assert(offsetof(BowfinExecCtx, trace_len) == 52u, "offset trace_len");
_Static_assert(offsetof(BowfinExecCtx, trace_truncated) == 56u, "offset trace_truncated");
_Static_assert(offsetof(BowfinExecCtx, trace_pad) == 57u, "offset trace_pad");
_Static_assert(offsetof(BowfinExecCtx, trace_align_pad) == 60u, "offset trace_align_pad");
_Static_assert(offsetof(BowfinExecCtx, trace_call_sites) == 64u, "offset trace_call_sites");
_Static_assert(offsetof(BowfinExecCtx, cleanup_frame_head) == 320u, "offset cleanup_frame_head");

#if INTPTR_MAX == INT64_MAX
_Static_assert(offsetof(BowfinExecCtx, custody_table) == 328u, "offset custody_table");
_Static_assert(offsetof(BowfinExecCtx, host_ops) == 336u, "offset host_ops");
_Static_assert(offsetof(BowfinExecCtx, terminal_state_tag) == 344u, "offset terminal_state_tag");
_Static_assert(offsetof(BowfinExecCtx, reserved_flags) == 348u, "offset reserved_flags");
_Static_assert(sizeof(BowfinExecCtx) == 352u, "BowfinExecCtx 64-bit size");

_Static_assert(sizeof(BowfinRangeMetaV2) == 32u, "BowfinRangeMetaV2 64-bit size");
_Static_assert(sizeof(BowfinFieldMetaV2) == 24u, "BowfinFieldMetaV2 64-bit size");
_Static_assert(sizeof(BowfinRecordMetaV2) == 32u, "BowfinRecordMetaV2 64-bit size");
_Static_assert(sizeof(BowfinFunctionMetaV2) == 16u, "BowfinFunctionMetaV2 64-bit size");
_Static_assert(sizeof(BowfinModuleMetaV2) == 104u, "BowfinModuleMetaV2 64-bit size");
#endif

/* Versioned runtime primitive boundary invoked by Direct LLVM and Restricted C17. */
BowfinStatus bowfin_rt_v2_charge_fuel(BowfinExecCtx *ctx, uint32_t units, uint32_t site_id);
BowfinStatus bowfin_rt_v2_check_expr_depth(BowfinExecCtx *ctx, uint32_t depth, uint32_t site_id);
BowfinStatus bowfin_rt_v2_check_call_depth(BowfinExecCtx *ctx, uint32_t site_id);
BowfinStatus bowfin_rt_v2_enter_frame(BowfinExecCtx *ctx);
void bowfin_rt_v2_leave_frame_ok(BowfinExecCtx *ctx);
void bowfin_rt_v2_leave_frame_err(BowfinExecCtx *ctx, uint32_t call_site_id);
BowfinStatus bowfin_rt_v2_trap_range(
    BowfinExecCtx *ctx,
    uint32_t site_id,
    uint64_t trap_lo,
    int64_t trap_hi
);

/* Host adapter entrypoints (implemented in bowfin_rt_v2.c). */
void bowfin_rt_v2_ctx_init(
    BowfinExecCtx *ctx,
    uint64_t steps,
    uint32_t call_depth_limit,
    uint32_t expr_depth_limit,
    uint32_t trace_limit
);
int bowfin_rt_v2_n2b_slots_are_zeroed(const BowfinExecCtx *ctx);
BowfinStatus bowfin_rt_v2_invoke_root(
    BowfinExecCtx *ctx,
    const BowfinModuleMetaV2 *meta,
    void *out_ret
);
int bowfin_rt_v2_host_main(int argc, char **argv, const BowfinModuleMetaV2 *meta);

extern const BowfinModuleMetaV2 bowfin_v2_module_meta;

#ifdef __cplusplus
}
#endif

#endif /* BOWFIN_RT_V2_H */
