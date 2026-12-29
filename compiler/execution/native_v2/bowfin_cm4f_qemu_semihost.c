/*
 * Test-Only Layer-A QEMU ARM Cortex-M4F Semihosting Shim
 * (bowfin_cm4f_qemu_semihost.c).
 *
 * Linked ONLY by the Layer-A qemu-system-arm parity harness (never into
 * production bowfin build .elf artifacts) to override the weak bowfin_cm4f_entry
 * hook defined in bowfin_cm4f_startup.c:
 * 1. Executes a live VFPv4-SP-D16 single-precision floating-point check right
 *    after boot so missing SCB->CPACR (0xE000ED88 bits 20..23) enablement
 *    immediately raises an architectural NOCP UsageFault in QEMU.
 * 2. Reads command-line flags (--machine-receipt, --steps, --call-depth,
 *    --expr-depth, --trace-depth, --rendered-output, --scenario, --sensor-limit)
 *    over ARM semihosting SYS_GET_CMDLINE (0x15).
 * 3. Invokes bowfin_rt_v2_invoke_root and formats rendered values, diagnostics,
 *    and --machine-receipt verification blocks into stack-allocated zero-heap
 *    BowfinFixedSliceOut buffers (adding zero .bss or .data SRAM footprint).
 * 4. Transmits the framed output over ARM semihosting SYS_WRITE0 (0x04) and
 *    terminates QEMU cleanly via SYS_EXIT (0x18) with ADP_Stopped_ApplicationExit
 *    (0x20026).
 */
#include "bowfin_rt_v2.h"

#define BOWFIN_ARM_SEMIHOST_SYS_WRITE0 UINT32_C(0x04)
#define BOWFIN_ARM_SEMIHOST_SYS_GET_CMDLINE UINT32_C(0x15)
#define BOWFIN_ARM_SEMIHOST_SYS_EXIT UINT32_C(0x18)
#define BOWFIN_ADP_STOPPED_APPLICATION_EXIT ((uintptr_t)0x20026u)

typedef struct BowfinSemihostCmdlineBlock {
    char *buf;
    uint32_t size;
} BowfinSemihostCmdlineBlock;

static inline uint32_t bowfin_semihost_call(uint32_t op, const void *arg) {
    register uint32_t r0 __asm__("r0") = op;
    register const void *r1 __asm__("r1") = arg;
    __asm__ volatile (
        "bkpt 0xab"
        : "+r"(r0)
        : "r"(r1)
        : "memory", "cc"
    );
    return r0;
}

static void bowfin_semihost_write0(const char *nul_terminated) {
    if (nul_terminated != NULL) {
        (void)bowfin_semihost_call(
            BOWFIN_ARM_SEMIHOST_SYS_WRITE0,
            (const void *)nul_terminated
        );
    }
}

__attribute__((noreturn))
static void bowfin_semihost_exit_clean(void) {
    (void)bowfin_semihost_call(
        BOWFIN_ARM_SEMIHOST_SYS_EXIT,
        (const void *)BOWFIN_ADP_STOPPED_APPLICATION_EXIT
    );
    for (;;) {
        __asm__ volatile ("wfi");
    }
}

/*
 * Hardware VFPv4-SP-D16 single-precision probe verifying that Reset_Handler
 * enabled CP10/CP11 in SCB->CPACR (0xE000ED88 bits 20..23) before entering C.
 */
__attribute__((noinline))
static int bowfin_cm4f_verify_vfp_enabled(float a, float b) {
    volatile float prod = a * b;
    volatile float sum = prod + 1.5f;
    return ((int)sum == 9) ? 1 : 0;
}

/*
 * Tokenize a NUL-terminated semihosting command-line string in place on ASCII
 * spaces and tabs into up to max_argv NUL-terminated argument pointers.
 */
static int bowfin_tokenize_cmdline(char *cmdline, char **argv, int max_argv) {
    int argc = 0;
    size_t i = 0u;
    while (cmdline[i] != '\0' && argc < max_argv) {
        while (cmdline[i] == ' ' || cmdline[i] == '\t') {
            cmdline[i] = '\0';
            ++i;
        }
        if (cmdline[i] == '\0') {
            break;
        }
        argv[argc++] = &cmdline[i];
        while (cmdline[i] != '\0' && cmdline[i] != ' ' && cmdline[i] != '\t') {
            ++i;
        }
    }
    return argc;
}

static void bowfin_semihost_emit_framed(const char *stream_tag, const char *body, int add_nl) {
    bowfin_semihost_write0("---BOWFIN-SEMIHOST-BEGIN:");
    bowfin_semihost_write0(stream_tag);
    bowfin_semihost_write0("---\n");
    bowfin_semihost_write0(body);
    if (add_nl) {
        bowfin_semihost_write0("\n");
    }
    bowfin_semihost_write0("---BOWFIN-SEMIHOST-END---\n");
}

/*
 * Strong Layer-A QEMU entrypoint overriding the weak production hook in
 * bowfin_cm4f_startup.c.
 */
void bowfin_cm4f_entry(const BowfinModuleMetaV2 *meta) {
    char cmdline_buf[384];
    char *argv[32];
    int argc = 0;
    BowfinSemihostCmdlineBlock cmd_block;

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
    char rendered_storage[16384];
    char receipt_storage[24576];
    BowfinFixedSliceOut rendered_out;
    BowfinFixedSliceOut receipt_out;
    int exit_code = 1;

    if (!bowfin_cm4f_verify_vfp_enabled(2.5f, 3.0f)) {
        bowfin_semihost_emit_framed("ERR:2", "error: Cortex-M4F VFPv4-SP-D16 self-check failed", 1);
        bowfin_semihost_exit_clean();
    }

    bowfin_rt_v2_zero_bytes(cmdline_buf, sizeof(cmdline_buf));
    cmd_block.buf = cmdline_buf;
    cmd_block.size = (uint32_t)(sizeof(cmdline_buf) - 1u);
    if (bowfin_semihost_call(BOWFIN_ARM_SEMIHOST_SYS_GET_CMDLINE, &cmd_block) == 0u) {
        cmdline_buf[sizeof(cmdline_buf) - 1u] = '\0';
        argc = bowfin_tokenize_cmdline(cmdline_buf, argv, 32);
    }

    for (i = 1; i < argc; ++i) {
        uint64_t tmp = 0u;
        if (bowfin_rt_v2_cstr_eq(argv[i], "--machine-receipt")) {
            machine_receipt = 1;
        } else if (bowfin_rt_v2_cstr_eq(argv[i], "--steps") && i + 1 < argc) {
            if (!bowfin_rt_v2_parse_u64_ascii(argv[++i], 1u, BOWFIN_V2_MAX_STEPS, &tmp)) {
                bowfin_semihost_emit_framed("ERR:2", "error: invalid --steps override", 1);
                bowfin_semihost_exit_clean();
            }
            steps = tmp;
        } else if (bowfin_rt_v2_cstr_eq(argv[i], "--call-depth") && i + 1 < argc) {
            if (!bowfin_rt_v2_parse_u64_ascii(argv[++i], 1u, BOWFIN_V2_MAX_CALL_DEPTH, &tmp)) {
                bowfin_semihost_emit_framed("ERR:2", "error: invalid --call-depth override", 1);
                bowfin_semihost_exit_clean();
            }
            call_depth = (uint32_t)tmp;
        } else if (bowfin_rt_v2_cstr_eq(argv[i], "--expr-depth") && i + 1 < argc) {
            if (!bowfin_rt_v2_parse_u64_ascii(argv[++i], 1u, BOWFIN_V2_MAX_EXPR_DEPTH, &tmp)) {
                bowfin_semihost_emit_framed("ERR:2", "error: invalid --expr-depth override", 1);
                bowfin_semihost_exit_clean();
            }
            expr_depth = (uint32_t)tmp;
        } else if (bowfin_rt_v2_cstr_eq(argv[i], "--trace-depth") && i + 1 < argc) {
            if (!bowfin_rt_v2_parse_u64_ascii(argv[++i], 1u, BOWFIN_V2_MAX_TRACE_DEPTH, &tmp)) {
                bowfin_semihost_emit_framed("ERR:2", "error: invalid --trace-depth override", 1);
                bowfin_semihost_exit_clean();
            }
            trace_depth = (uint32_t)tmp;
        } else if (bowfin_rt_v2_cstr_eq(argv[i], "--rendered-output") && i + 1 < argc) {
            if (!bowfin_rt_v2_parse_u64_ascii(
                    argv[++i], 1u, (uint64_t)BOWFIN_V2_MAX_RENDERED_OUTPUT, &tmp)) {
                bowfin_semihost_emit_framed("ERR:2", "error: invalid --rendered-output override", 1);
                bowfin_semihost_exit_clean();
            }
            rendered_output = (size_t)tmp;
        } else if (bowfin_rt_v2_cstr_eq(argv[i], "--scenario") && i + 1 < argc) {
            if (!bowfin_rt_v2_parse_scenario_ascii(argv[++i], &scenario_override)) {
                bowfin_semihost_emit_framed("ERR:2", "error: invalid --scenario override", 1);
                bowfin_semihost_exit_clean();
            }
            has_scenario_override = 1;
        } else if (bowfin_rt_v2_cstr_eq(argv[i], "--sensor-limit") && i + 1 < argc) {
            if (!bowfin_rt_v2_parse_u64_ascii(
                    argv[++i], 1u, (uint64_t)BOWFIN_V2_MAX_CUSTODY_SLOTS, &tmp)) {
                bowfin_semihost_emit_framed("ERR:2", "error: invalid --sensor-limit override", 1);
                bowfin_semihost_exit_clean();
            }
            sensor_limit_override = (uint32_t)tmp;
            has_sensor_limit_override = 1;
        } else {
            bowfin_semihost_emit_framed("ERR:2", "error: unknown native runtime argument", 1);
            bowfin_semihost_exit_clean();
        }
    }

    if (meta == NULL || meta->root_ret_bytes > (uint32_t)sizeof(stack_ret_words)) {
        bowfin_semihost_emit_framed(
            "ERR:1",
            "error: execution integrity failure: invalid module return metadata",
            1
        );
        bowfin_semihost_exit_clean();
    }

    if (meta->has_trusted_profile == 0u &&
        (has_scenario_override || has_sensor_limit_override)) {
        bowfin_semihost_emit_framed(
            "ERR:2",
            "error: --scenario and --sensor-limit require a module compiled with a trusted profile",
            1
        );
        bowfin_semihost_exit_clean();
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
            bowfin_semihost_emit_framed(
                "ERR:1",
                "error: execution integrity failure: invalid trusted profile metadata",
                1
            );
            bowfin_semihost_exit_clean();
        }
#else
        (void)has_scenario_override;
        (void)scenario_override;
        (void)has_sensor_limit_override;
        (void)sensor_limit_override;
        bowfin_semihost_emit_framed(
            "ERR:1",
            "error: execution integrity failure: trusted profile runtime support not linked",
            1
        );
        bowfin_semihost_exit_clean();
#endif
    }

    status = bowfin_rt_v2_invoke_root(&ctx, meta, ret_ptr);

    if (!bowfin_fixed_out_init(
            &rendered_out,
            rendered_storage,
            sizeof(rendered_storage),
            rendered_output
        )) {
        bowfin_semihost_emit_framed(
            "ERR:1",
            "error: configured tool limit exhausted: rendered output",
            1
        );
        bowfin_semihost_exit_clean();
    }

    if (!bowfin_rt_v2_render_invocation_to_slice(
            &rendered_out,
            meta,
            &ctx,
            status,
            ret_ptr,
            &exit_code
        )) {
        bowfin_semihost_emit_framed(
            "ERR:2",
            "error: detected host/tool failure: freestanding slice capacity exhausted",
            1
        );
        bowfin_semihost_exit_clean();
    }

    if (machine_receipt) {
        if (!bowfin_fixed_out_init(
                &receipt_out,
                receipt_storage,
                sizeof(receipt_storage),
                sizeof(receipt_storage) - 1u
            ) ||
            !bowfin_rt_v2_format_machine_receipt_to_slice(
                &receipt_out,
                meta,
                &ctx,
                status,
                exit_code,
                rendered_out.data
            )) {
            bowfin_semihost_emit_framed(
                "ERR:2",
                "error: detected host/tool failure: freestanding receipt slice capacity exhausted",
                1
            );
            bowfin_semihost_exit_clean();
        }
        bowfin_semihost_emit_framed(
            exit_code == 0 ? "RECEIPT:0" : (exit_code == 2 ? "RECEIPT:2" : "RECEIPT:1"),
            receipt_out.data,
            0
        );
    } else if (exit_code == 0) {
        bowfin_semihost_emit_framed("OUT:0", rendered_out.data, 1);
    } else {
        bowfin_semihost_emit_framed(
            exit_code == 2 ? "ERR:2" : "ERR:1",
            rendered_out.data,
            1
        );
    }

    bowfin_semihost_exit_clean();
}
