/*
 * BED-038 Stage N2 Private Native ABI & Minimal Host Adapter Header
 * (bowfin_rt_v2.h, BowfinAbiV2 v4).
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

#define BOWFIN_ABI_V2_VERSION UINT32_C(4)
#define BOWFIN_V2_TRACE_CAPACITY 64u
#define BOWFIN_V2_MAX_ROOT_RET_BYTES 4096u
#define BOWFIN_V2_MAX_RESULT_DEPTH 32u
#define BOWFIN_V2_MAX_CUSTODY_SLOTS 1024u
#define BOWFIN_V2_MAX_AUDIT_EVENTS 4096u
#define BOWFIN_V2_NO_SITE_ID UINT32_MAX
#define BOWFIN_V2_NO_RANGE_ID UINT32_MAX
#define BOWFIN_V2_RESOURCE_HANDLE_NULL UINT64_C(0)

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

/*
 * Stop subkind flags stored in BowfinExecCtx::reserved_flags to refine
 * configured-limit and host-failure diagnostics without changing BowfinStatus.
 */
enum BowfinStopSubkindV2 {
    BOWFIN_STOP_SUBKIND_NONE = 0u,
    BOWFIN_STOP_SUBKIND_LIVE_SENSOR_COUNT = 1u,
    BOWFIN_STOP_SUBKIND_HOST_RELEASE_FAILURE = 2u,
    BOWFIN_STOP_SUBKIND_HOST_BOUNDARY_FAILURE = 3u
};

enum BowfinReturnKindV2 {
    BOWFIN_RET_KIND_VOID = 0u,
    BOWFIN_RET_KIND_BOOL = 1u,
    BOWFIN_RET_KIND_RANGE = 2u,
    BOWFIN_RET_KIND_RECORD = 3u,
    BOWFIN_RET_KIND_RESULT = 4u,
    BOWFIN_RET_KIND_RESOURCE = 5u
};

enum BowfinTrustedOpBindingV2 {
    BOWFIN_TRUSTED_OP_SENSOR_OPEN_V1 = 0u,
    BOWFIN_TRUSTED_OP_SENSOR_READ_V1 = 1u,
    BOWFIN_TRUSTED_OP_SENSOR_FINISH_V1 = 2u,
    BOWFIN_TRUSTED_OP_SENSOR_RELEASE_V1 = 3u
};

enum BowfinSensorScenarioV2 {
    BOWFIN_SCENARIO_SAMPLE = 0u,
    BOWFIN_SCENARIO_NO_SENSOR = 1u,
    BOWFIN_SCENARIO_OPEN_IO_FAILURE = 2u,
    BOWFIN_SCENARIO_NO_SAMPLE = 3u,
    BOWFIN_SCENARIO_READ_IO_FAILURE = 4u,
    BOWFIN_SCENARIO_FINISH_IO_FAILURE = 5u,
    BOWFIN_SCENARIO_FINISH_PARTIAL_IO_FAILURE = 6u,
    BOWFIN_SCENARIO_WARNING = 7u,
    BOWFIN_SCENARIO_CRITICAL = 8u
};

enum BowfinGrantBitsV2 {
    BOWFIN_GRANT_OPEN = 1u,
    BOWFIN_GRANT_READ = 2u,
    BOWFIN_GRANT_RELEASE = 4u,
    BOWFIN_GRANT_FINISH = 8u,
    BOWFIN_GRANTS_ALL = 15u
};

enum BowfinAuditEventKindV2 {
    BOWFIN_AUDIT_ATTEMPT = 0u,
    BOWFIN_AUDIT_RECEIVED = 1u,
    BOWFIN_AUDIT_PUBLISHED = 2u,
    BOWFIN_AUDIT_RELEASE_ATTEMPT = 3u,
    BOWFIN_AUDIT_RELEASE_COMPLETE = 4u,
    BOWFIN_AUDIT_RELEASE_FAILURE = 5u,
    BOWFIN_AUDIT_FINISH_PREFIX = 6u,
    BOWFIN_AUDIT_FINISH_PROTECTED = 7u
};

/*
 * Explicit completion-custody lifecycle phases stored in
 * BowfinCustodySessionV2::pending_finish_phase so ActualCustodyView reads the
 * exact retained phase directly from session memory without inference.
 */
enum BowfinFinishPhaseV2 {
    BOWFIN_FINISH_PHASE_NONE = 0u,
    BOWFIN_FINISH_PHASE_RESERVED = 1u,
    BOWFIN_FINISH_PHASE_CONSUMED = 2u,
    BOWFIN_FINISH_PHASE_ATTEMPTED = 3u,
    BOWFIN_FINISH_PHASE_OUTCOME_PROTECTED = 4u,
    BOWFIN_FINISH_PHASE_RELEASE_PENDING = 5u,
    BOWFIN_FINISH_PHASE_RELEASING = 6u,
    BOWFIN_FINISH_PHASE_RELEASED = 7u,
    BOWFIN_FINISH_PHASE_DELIVERED = 8u
};

/*
 * Bounded physical-failure seam identifiers passed to optional
 * BowfinHostOpsV2::phase_gate callbacks during in-process session testing.
 */
enum BowfinHostPhaseV2 {
    BOWFIN_HOST_PHASE_BEFORE_HANDOFF = 0u,
    BOWFIN_HOST_PHASE_HANDOFF_ACCEPTED = 1u,
    BOWFIN_HOST_PHASE_BEFORE_ATTEMPT = 2u,
    BOWFIN_HOST_PHASE_AFTER_PROTECTION = 3u,
    BOWFIN_HOST_PHASE_BEFORE_DELIVERY = 4u
};

/*
 * Pinned Stage N2B-2 linear Resource ABI handle:
 * low 32 bits = physical custody slot index, high 32 bits = non-zero generation.
 * Zero (BOWFIN_V2_RESOURCE_HANDLE_NULL) represents a moved or vacant slot.
 */
typedef uint64_t BowfinResourceHandleV2;

/*
 * Stack-allocated intrusive cleanup frame node linked through
 * BowfinExecCtx::cleanup_frame_head across active resource-bearing frames.
 */
typedef struct BowfinCleanupFrameV2 {
    struct BowfinCleanupFrameV2 *prev;
    uint32_t function_id;
    uint32_t reserved_pad;
} BowfinCleanupFrameV2;

/*
 * Fixed-capacity physical Sensor token slot inside BowfinCustodySessionV2.
 */
typedef struct BowfinSensorSlotV2 {
    uint32_t occupied;
    uint32_t generation;
    uint64_t identity;
} BowfinSensorSlotV2;

/*
 * Fixed-capacity audit record mirroring machine::trusted::Event in logical order.
 */
typedef struct BowfinAuditEventV2 {
    uint32_t kind;
    uint32_t aux;
    uint64_t subject_id;
} BowfinAuditEventV2;

struct BowfinCustodySessionV2;

/*
 * Pluggable deterministic host binding dispatch table stored in
 * BowfinExecCtx::host_ops when has_trusted_profile == 1. The optional
 * phase_gate pointer is NULL for default sensor-demo execution and may be
 * populated by in-process controlled sessions to inject bounded physical
 * host failures at exact protocol phase seams.
 */
typedef struct BowfinHostOpsV2 {
    int (*sensor_open)(
        struct BowfinCustodySessionV2 *session,
        uint64_t expected_sensor,
        uint8_t *out_tag,
        int64_t *out_err
    );
    int (*sensor_read)(
        struct BowfinCustodySessionV2 *session,
        uint64_t observed_identity,
        uint8_t *out_tag,
        int64_t *out_val
    );
    int (*sensor_finish)(
        struct BowfinCustodySessionV2 *session,
        uint64_t sensor_identity,
        uint8_t *out_tag,
        int64_t *out_val,
        uint8_t *out_prefix_units
    );
    int (*sensor_release)(
        struct BowfinCustodySessionV2 *session,
        uint64_t sensor_identity
    );
    int (*phase_gate)(
        struct BowfinCustodySessionV2 *session,
        uint32_t ordinal,
        uint64_t invocation,
        uint32_t phase
    );
} BowfinHostOpsV2;

/*
 * Fixed-capacity session custody state stored in BowfinExecCtx::custody_table
 * without heap allocation inside the runtime. entries_high_water tracks the
 * historical peak table length (never shrinking on release, reusing vacated
 * slots first) so native scan fuel matches Machine::trusted::State::entries
 * length one-to-one. Explicit completion and acquisition receipt fields record
 * live sole-holder responsibility, protected completion outcomes, and committed
 * prefix units across every fuel-cut and physical-failure boundary.
 */
typedef struct BowfinCustodySessionV2 {
    uint32_t scenario;
    uint32_t grants_mask;
    uint32_t sensor_limit;
    uint32_t live_count;
    uint32_t entries_high_water;
    uint32_t pending_finish_active;
    uint8_t protected_finish_tag;
    uint8_t pending_finish_phase;
    uint8_t protected_finish_present;
    uint8_t pending_finish_prefix_units;
    uint32_t pending_finish_ordinal;
    int64_t protected_finish_val;
    uint64_t next_invocation;
    uint64_t next_sensor;
    BowfinResourceHandleV2 current_cleanup_handle;
    BowfinResourceHandleV2 pending_finish_handle;
    BowfinResourceHandleV2 pending_open_handle;
    uint32_t pending_open_ordinal;
    uint32_t pending_open_active;
    uint32_t audit_len;
    uint32_t audit_truncated;
    BowfinSensorSlotV2 slots[BOWFIN_V2_MAX_CUSTODY_SLOTS];
    BowfinAuditEventV2 audit_events[BOWFIN_V2_MAX_AUDIT_EVENTS];
} BowfinCustodySessionV2;

/*
 * Static read-only ABI and struct-layout handshake descriptor exported by
 * every Stage N2B-2b shared object so the in-process dlopen loader can verify
 * exact runtime ABI version, byte sizes, alignments, and table capacities
 * before invoking any native symbol.
 */
typedef struct BowfinRuntimeHandshakeV2 {
    uint32_t abi_version;
    uint32_t sizeof_exec_ctx;
    uint32_t alignof_exec_ctx;
    uint32_t sizeof_module_meta;
    uint32_t sizeof_custody_session;
    uint32_t alignof_custody_session;
    uint32_t max_custody_slots;
    uint32_t max_audit_events;
} BowfinRuntimeHandshakeV2;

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

    /* Stage N2B-2 native custody and stop-subkind tail (offsets 320..352). */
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

/*
 * Static descriptor for one two-payload tagged Result struct BowfinRes_<id>:
 * tag == 0 selects ok_kind / ok_type_id at byte offset ok_offset, and
 * tag == 1 selects err_kind / err_type_id at byte offset err_offset.
 */
typedef struct BowfinResultMetaV2 {
    uint32_t result_id;
    uint32_t byte_size;
    uint32_t ok_kind;
    uint32_t ok_type_id;
    uint32_t ok_offset;
    uint32_t err_kind;
    uint32_t err_type_id;
    uint32_t err_offset;
} BowfinResultMetaV2;

/*
 * Static descriptor for one approved trusted operation call site indexed by
 * Invocation::ordinal.
 */
typedef struct BowfinTrustedInvocationMetaV2 {
    uint32_t ordinal;
    uint32_t function_id;
    uint32_t op_binding;
    uint32_t result_id;
    uint32_t call_stop_site_id;
    uint32_t cleanup_stop_site_id;
    uint32_t deliver_stop_site_id;
    uint32_t reserved_pad;
} BowfinTrustedInvocationMetaV2;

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
    uint32_t result_count;
    uint32_t has_trusted_profile;
    uint32_t default_scenario;
    uint32_t default_grants_mask;
    uint32_t default_sensor_limit;
    uint32_t program_trusted_invocation_count;
    uint32_t trusted_invocation_count;
    BowfinRootThunkV2 root_thunk;
    const BowfinRangeMetaV2 *ranges;
    const BowfinRecordMetaV2 *records;
    const BowfinStopSiteV2 *stop_sites;
    const BowfinCallSiteV2 *call_sites;
    const BowfinFunctionMetaV2 *functions;
    const BowfinResultMetaV2 *results;
    const BowfinTrustedInvocationMetaV2 *trusted_invocations;
} BowfinModuleMetaV2;

/* Compile-time BowfinAbiV2 v4 layout & offset assertions matching abi.rs. */
_Static_assert(sizeof(BowfinStatus) == 4u, "BowfinStatus size");
_Static_assert(_Alignof(BowfinStatus) == 4u, "BowfinStatus align");
_Static_assert(sizeof(BowfinResourceHandleV2) == 8u, "BowfinResourceHandleV2 size");
_Static_assert(_Alignof(BowfinResourceHandleV2) == 8u, "BowfinResourceHandleV2 align");
_Static_assert(sizeof(BowfinSensorSlotV2) == 16u, "BowfinSensorSlotV2 size");
_Static_assert(_Alignof(BowfinSensorSlotV2) == 8u, "BowfinSensorSlotV2 align");
_Static_assert(sizeof(BowfinAuditEventV2) == 16u, "BowfinAuditEventV2 size");
_Static_assert(_Alignof(BowfinAuditEventV2) == 8u, "BowfinAuditEventV2 align");
_Static_assert(sizeof(BowfinRuntimeHandshakeV2) == 32u, "BowfinRuntimeHandshakeV2 size");
_Static_assert(_Alignof(BowfinRuntimeHandshakeV2) == 4u, "BowfinRuntimeHandshakeV2 align");
_Static_assert(_Alignof(BowfinCustodySessionV2) == 8u, "BowfinCustodySessionV2 align");
_Static_assert(offsetof(BowfinCustodySessionV2, protected_finish_tag) == 24u, "offset protected_finish_tag");
_Static_assert(offsetof(BowfinCustodySessionV2, pending_finish_phase) == 25u, "offset pending_finish_phase");
_Static_assert(offsetof(BowfinCustodySessionV2, protected_finish_present) == 26u, "offset protected_finish_present");
_Static_assert(offsetof(BowfinCustodySessionV2, pending_finish_prefix_units) == 27u, "offset pending_finish_prefix_units");
_Static_assert(offsetof(BowfinCustodySessionV2, pending_finish_ordinal) == 28u, "offset pending_finish_ordinal");
_Static_assert(offsetof(BowfinCustodySessionV2, protected_finish_val) == 32u, "offset protected_finish_val");
_Static_assert(offsetof(BowfinCustodySessionV2, current_cleanup_handle) == 56u, "offset current_cleanup_handle");
_Static_assert(offsetof(BowfinCustodySessionV2, pending_finish_handle) == 64u, "offset pending_finish_handle");
_Static_assert(offsetof(BowfinCustodySessionV2, pending_open_handle) == 72u, "offset pending_open_handle");
_Static_assert(offsetof(BowfinCustodySessionV2, audit_len) == 88u, "offset audit_len");
_Static_assert(offsetof(BowfinCustodySessionV2, slots) == 96u, "offset slots");
_Static_assert(offsetof(BowfinCustodySessionV2, audit_events) == 16480u, "offset audit_events");
_Static_assert(sizeof(BowfinCustodySessionV2) == 82016u, "BowfinCustodySessionV2 size");
_Static_assert(sizeof(BowfinStopSiteV2) == 24u, "BowfinStopSiteV2 size");
_Static_assert(_Alignof(BowfinStopSiteV2) == 4u, "BowfinStopSiteV2 align");
_Static_assert(sizeof(BowfinCallSiteV2) == 12u, "BowfinCallSiteV2 size");
_Static_assert(_Alignof(BowfinCallSiteV2) == 4u, "BowfinCallSiteV2 align");
_Static_assert(sizeof(BowfinResultMetaV2) == 32u, "BowfinResultMetaV2 size");
_Static_assert(_Alignof(BowfinResultMetaV2) == 4u, "BowfinResultMetaV2 align");
_Static_assert(sizeof(BowfinTrustedInvocationMetaV2) == 32u, "BowfinTrustedInvocationMetaV2 size");
_Static_assert(_Alignof(BowfinTrustedInvocationMetaV2) == 4u, "BowfinTrustedInvocationMetaV2 align");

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

_Static_assert(sizeof(BowfinCleanupFrameV2) == 16u, "BowfinCleanupFrameV2 64-bit size");
_Static_assert(sizeof(BowfinHostOpsV2) == 40u, "BowfinHostOpsV2 64-bit size");
_Static_assert(sizeof(BowfinRangeMetaV2) == 32u, "BowfinRangeMetaV2 64-bit size");
_Static_assert(sizeof(BowfinFieldMetaV2) == 24u, "BowfinFieldMetaV2 64-bit size");
_Static_assert(sizeof(BowfinRecordMetaV2) == 32u, "BowfinRecordMetaV2 64-bit size");
_Static_assert(sizeof(BowfinFunctionMetaV2) == 16u, "BowfinFunctionMetaV2 64-bit size");
_Static_assert(offsetof(BowfinModuleMetaV2, root_thunk) == 80u, "offset root_thunk");
_Static_assert(sizeof(BowfinModuleMetaV2) == 144u, "BowfinModuleMetaV2 64-bit size");
#endif

/* Versioned runtime primitive boundary invoked by Direct LLVM and Restricted C17. */
BowfinStatus bowfin_rt_v2_charge_fuel(BowfinExecCtx *ctx, uint32_t units, uint32_t site_id);
BowfinStatus bowfin_rt_v2_check_expr_depth(BowfinExecCtx *ctx, uint32_t depth, uint32_t site_id);
BowfinStatus bowfin_rt_v2_check_call_depth(BowfinExecCtx *ctx, uint32_t site_id);
BowfinStatus bowfin_rt_v2_enter_frame(BowfinExecCtx *ctx);
void bowfin_rt_v2_leave_frame_ok(BowfinExecCtx *ctx);
void bowfin_rt_v2_leave_frame_err(BowfinExecCtx *ctx, uint32_t call_site_id);
void bowfin_rt_v2_note_return_site(BowfinExecCtx *ctx, uint32_t site_id);
BowfinStatus bowfin_rt_v2_trap_range(
    BowfinExecCtx *ctx,
    uint32_t site_id,
    uint64_t trap_lo,
    int64_t trap_hi
);

/* Stage N2B-2 stack cleanup frame, lexical owner release, and trusted bindings. */
BowfinStatus bowfin_rt_v2_push_cleanup_frame(
    BowfinExecCtx *ctx,
    BowfinCleanupFrameV2 *frame,
    uint32_t function_id
);
BowfinStatus bowfin_rt_v2_pop_cleanup_frame(
    BowfinExecCtx *ctx,
    BowfinCleanupFrameV2 *frame
);
BowfinStatus bowfin_rt_v2_cleanup_sensor_slot(
    BowfinExecCtx *ctx,
    BowfinResourceHandleV2 *slot_handle,
    uint32_t site_id
);
BowfinStatus bowfin_rt_v2_cleanup_transferred_result_slot(
    BowfinExecCtx *ctx,
    uint8_t is_transferred,
    uint32_t site_id
);
BowfinStatus bowfin_rt_v2_trusted_open(
    BowfinExecCtx *ctx,
    const BowfinModuleMetaV2 *meta,
    uint32_t ordinal,
    uint32_t cur_fn_id,
    uint8_t *out_tag,
    BowfinResourceHandleV2 *out_handle,
    int64_t *out_err
);
BowfinStatus bowfin_rt_v2_trusted_read(
    BowfinExecCtx *ctx,
    const BowfinModuleMetaV2 *meta,
    uint32_t ordinal,
    uint32_t cur_fn_id,
    const BowfinResourceHandleV2 *sensor_ref,
    uint8_t *out_tag,
    int64_t *out_reading,
    int64_t *out_err
);
BowfinStatus bowfin_rt_v2_trusted_finish(
    BowfinExecCtx *ctx,
    const BowfinModuleMetaV2 *meta,
    uint32_t ordinal,
    uint32_t cur_fn_id,
    BowfinResourceHandleV2 sensor_handle,
    uint8_t *out_tag,
    int64_t *out_receipt,
    int64_t *out_err
);

/*
 * Explicit PE-COFF shared-library export attribute for the 8 in-process
 * session runtime symbols defined in bowfin_rt_v2.c when building a Windows
 * DLL (BOWFIN_RT_V2_SHARED_OBJECT under _WIN32). Because MinGW-w64 ld disables
 * automatic --export-all-symbols as soon as any linked object emits a
 * dllexport directive, these 8 runtime symbols and bowfin_v2_module_meta must
 * carry dllexport in lockstep so LoadLibraryW and GetProcAddress resolve the
 * complete BowfinAbiV2 session surface.
 */
#if defined(_WIN32) && defined(BOWFIN_RT_V2_SHARED_OBJECT)
#define BOWFIN_RT_V2_SESSION_EXPORT __declspec(dllexport)
#else
#define BOWFIN_RT_V2_SESSION_EXPORT
#endif

/* Host adapter entrypoints and static handshake exported by bowfin_rt_v2.c. */
extern BOWFIN_RT_V2_SESSION_EXPORT const BowfinRuntimeHandshakeV2 bowfin_v2_runtime_handshake;

BOWFIN_RT_V2_SESSION_EXPORT void bowfin_rt_v2_ctx_init(
    BowfinExecCtx *ctx,
    uint64_t steps,
    uint32_t call_depth_limit,
    uint32_t expr_depth_limit,
    uint32_t trace_limit
);
BOWFIN_RT_V2_SESSION_EXPORT int bowfin_rt_v2_custody_session_init(
    BowfinCustodySessionV2 *session,
    uint32_t scenario,
    uint32_t grants_mask,
    uint32_t sensor_limit
);
BOWFIN_RT_V2_SESSION_EXPORT int bowfin_rt_v2_ctx_bind_sensor_demo(
    BowfinExecCtx *ctx,
    BowfinCustodySessionV2 *session
);
BOWFIN_RT_V2_SESSION_EXPORT int bowfin_rt_v2_ctx_bind_host_ops(
    BowfinExecCtx *ctx,
    BowfinCustodySessionV2 *session,
    const BowfinHostOpsV2 *host_ops
);
BOWFIN_RT_V2_SESSION_EXPORT const BowfinHostOpsV2 *bowfin_rt_v2_sensor_demo_host_ops(void);
BOWFIN_RT_V2_SESSION_EXPORT int bowfin_rt_v2_n2b_slots_are_zeroed(const BowfinExecCtx *ctx);
BOWFIN_RT_V2_SESSION_EXPORT BowfinStatus bowfin_rt_v2_invoke_root(
    BowfinExecCtx *ctx,
    const BowfinModuleMetaV2 *meta,
    void *out_ret
);
int bowfin_rt_v2_host_main(int argc, char **argv, const BowfinModuleMetaV2 *meta);

/*
 * Generated PE-COFF Restricted C17 modules define BOWFIN_V2_DEFINING_MODULE_META
 * before including this header so they can forward-declare and define
 * bowfin_v2_module_meta with __declspec(dllexport) under _WIN32 without
 * mismatched attribute redeclarations under -Wall -Wextra -Werror.
 */
#ifndef BOWFIN_V2_DEFINING_MODULE_META
extern const BowfinModuleMetaV2 bowfin_v2_module_meta;
#endif

#ifdef __cplusplus
}
#endif

#endif /* BOWFIN_RT_V2_H */
