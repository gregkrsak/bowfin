/*
 * Bowfin Freestanding ARM Cortex-M4F Startup, Vector Table & Minimal RTABI
 * Support Unit (bowfin_cm4f_startup.c).
 *
 * Includes ONLY bowfin_rt_v2.h (<stddef.h> and <stdint.h>) with zero libc or
 * libgcc dependencies so arm-none-eabi-gcc links standalone Cortex-M4F .elf
 * images under -ffreestanding -fno-builtin -nostdlib -Wl,--gc-sections.
 *
 * Architectural responsibilities:
 * 1. Place the 16-entry architectural ARMv7-M vector table at .isr_vector
 *    (ORIGIN(FLASH), such as 0x00000000 bare-metal or 0x00004000 above a 16 KiB
 *    UF2 bootloader) with Word 0 = &_estack (8-byte AAPCS aligned) and Word 1 =
 *    Reset_Handler (Thumb bit 0 set automatically by STT_FUNC).
 * 2. In naked Reset_Handler, initialize MSP, program SCB->VTOR (0xE000ED08) to
 *    &bowfin_cm4f_vector_table so fault and exception vectors always dispatch
 *    through the application's relocated vector table regardless of bootloader
 *    or SWD debugger entry state, enable SCB->CPACR (0xE000ED88) bits 20..23
 *    for CP10/CP11 VFPv4-SP-D16 full access, and execute dsb + isb barriers
 *    BEFORE entering any C stack frame compiled with -mfloat-abi=hard.
 * 3. Copy .data initializers from Flash (_sidata) to SRAM (_sdata.._edata),
 *    zero .bss (_sbss.._ebss), invoke bowfin_cm4f_entry(&bowfin_v2_module_meta),
 *    and park deterministically in a low-power wfi loop (with zero semihosting
 *    bkpt instructions in production binaries so real silicon without an
 *    attached debugger never faults).
 * 4. Supply weak freestanding byte-memory and 64-bit bit-shift helpers required
 *    by ISO C17 / ARM EABI RTABI struct copies and shifts under -O0 -nostdlib.
 */
#include "bowfin_rt_v2.h"

extern uint32_t _estack;
extern uint32_t _sidata;
extern uint32_t _sdata;
extern uint32_t _edata;
extern uint32_t _sbss;
extern uint32_t _ebss;

typedef void (*BowfinCm4fVectorFn)(void);

typedef struct BowfinCm4fVectorTable {
    const uint32_t *initial_sp;
    BowfinCm4fVectorFn exceptions[15];
} BowfinCm4fVectorTable;

_Static_assert(
    sizeof(BowfinCm4fVectorTable) == 64u,
    "Cortex-M4 architectural vector table must occupy 16 x 32-bit words"
);

void Reset_Handler(void);
void bowfin_cm4f_reset_c(void);
void bowfin_cm4f_entry(const BowfinModuleMetaV2 *meta);
void Bowfin_Default_Handler(void);

/*
 * Default fault and exception handler: deterministic low-power spin loop.
 */
void Bowfin_Default_Handler(void) {
    for (;;) {
        __asm__ volatile ("wfi");
    }
}

void NMI_Handler(void) __attribute__((weak, alias("Bowfin_Default_Handler")));
void HardFault_Handler(void) __attribute__((weak, alias("Bowfin_Default_Handler")));
void MemManage_Handler(void) __attribute__((weak, alias("Bowfin_Default_Handler")));
void BusFault_Handler(void) __attribute__((weak, alias("Bowfin_Default_Handler")));
void UsageFault_Handler(void) __attribute__((weak, alias("Bowfin_Default_Handler")));
void SVC_Handler(void) __attribute__((weak, alias("Bowfin_Default_Handler")));
void DebugMon_Handler(void) __attribute__((weak, alias("Bowfin_Default_Handler")));
void PendSV_Handler(void) __attribute__((weak, alias("Bowfin_Default_Handler")));
void SysTick_Handler(void) __attribute__((weak, alias("Bowfin_Default_Handler")));

__attribute__((section(".isr_vector"), used))
const BowfinCm4fVectorTable bowfin_cm4f_vector_table = {
    &_estack,
    {
        Reset_Handler,      /*  1: Reset */
        NMI_Handler,        /*  2: Non-Maskable Interrupt */
        HardFault_Handler,  /*  3: Hard Fault */
        MemManage_Handler,  /*  4: MPU Fault */
        BusFault_Handler,   /*  5: Bus Fault */
        UsageFault_Handler, /*  6: Usage Fault */
        (BowfinCm4fVectorFn)0,
        (BowfinCm4fVectorFn)0,
        (BowfinCm4fVectorFn)0,
        (BowfinCm4fVectorFn)0,
        SVC_Handler,        /* 11: SVCall */
        DebugMon_Handler,   /* 12: Debug Monitor */
        (BowfinCm4fVectorFn)0,
        PendSV_Handler,     /* 14: PendSV */
        SysTick_Handler     /* 15: SysTick */
    }
};

/*
 * Production weak freestanding entrypoint invoked after .data and .bss setup.
 *
 * Layer-A QEMU verification builds link bowfin_cm4f_qemu_semihost.c, whose
 * strong bowfin_cm4f_entry definition overrides this default to emit structured
 * receipts over ARM semihosting without adding bkpt traps to normal builds.
 */
__attribute__((weak))
void bowfin_cm4f_entry(const BowfinModuleMetaV2 *meta) {
    int64_t stack_ret_words[BOWFIN_RT_V2_ROOT_RET_WORDS];
    void *ret_ptr = NULL;
    BowfinExecCtx ctx;

    if (meta == NULL || meta->root_ret_bytes > (uint32_t)sizeof(stack_ret_words)) {
        return;
    }
    if (meta->root_ret_kind != BOWFIN_RET_KIND_VOID) {
        bowfin_rt_v2_zero_bytes(stack_ret_words, sizeof(stack_ret_words));
        ret_ptr = (void *)stack_ret_words;
    }
    bowfin_rt_v2_ctx_init(
        &ctx,
        BOWFIN_V2_DEFAULT_STEPS,
        BOWFIN_V2_DEFAULT_CALL_DEPTH,
        BOWFIN_V2_DEFAULT_EXPR_DEPTH,
        BOWFIN_V2_DEFAULT_TRACE_DEPTH
    );
    if (meta->has_trusted_profile != 0u) {
#ifdef BOWFIN_RT_V2_ENABLE_SENSOR_DEMO
        if (!bowfin_rt_v2_bind_standalone_sensor_demo(&ctx, meta, 0, 0u, 0, 0u)) {
            return;
        }
#else
        return;
#endif
    }
    (void)bowfin_rt_v2_invoke_root(&ctx, meta, ret_ptr);
}

/*
 * C-level reset continuation invoked only after Reset_Handler has established
 * an 8-byte-aligned MSP, anchored SCB->VTOR to bowfin_cm4f_vector_table, and
 * enabled CP10/CP11 VFPv4-SP-D16 access in SCB->CPACR.
 */
void bowfin_cm4f_reset_c(void) {
    const uint32_t *src = &_sidata;
    uint32_t *dst = &_sdata;
    uint32_t *bss = &_sbss;

    /*
     * Compare linker-script section boundary addresses as uintptr_t integers
     * rather than applying relational < directly to pointers derived from
     * distinct extern linker symbols, avoiding ISO C17 section 6.5.8 paragraph
     * 5 pointer-comparison undefined behavior across optimization levels.
     */
    while ((uintptr_t)dst < (uintptr_t)&_edata) {
        *dst++ = *src++;
    }
    while ((uintptr_t)bss < (uintptr_t)&_ebss) {
        *bss++ = 0u;
    }

    bowfin_cm4f_entry(&bowfin_v2_module_meta);

    for (;;) {
        __asm__ volatile ("wfi");
    }
}

/*
 * Naked architectural Reset_Handler: sets MSP to _estack, sets SCB->VTOR
 * (0xE000ED08) to the 128-byte-aligned bowfin_cm4f_vector_table Flash base,
 * and enables full access to FPU coprocessors CP10 and CP11 in SCB->CPACR
 * (0xE000ED88 bits 20..23) before any hard-float C prologue can touch VFP
 * registers.
 */
__attribute__((naked))
void Reset_Handler(void) {
    __asm__ volatile (
        ".syntax unified\n\t"
        "ldr r0, =_estack\n\t"
        "msr msp, r0\n\t"
        "ldr r0, =0xE000ED08\n\t"
        "ldr r1, =bowfin_cm4f_vector_table\n\t"
        "str r1, [r0]\n\t"
        "ldr r0, =0xE000ED88\n\t"
        "ldr r1, [r0]\n\t"
        "orr r1, r1, #(0xF << 20)\n\t"
        "str r1, [r0]\n\t"
        "dsb\n\t"
        "isb\n\t"
        "bl bowfin_cm4f_reset_c\n\t"
        "1:\n\t"
        "wfi\n\t"
        "b 1b\n\t"
    );
}

/* =========================================================================
 * Minimal Weak Freestanding ISO C17 & ARM EABI RTABI Support Primitives
 *
 * Compiled with -ffunction-sections and linked with -Wl,--gc-sections so only
 * helpers actually referenced by -O0 struct copies or 64-bit shifts remain in
 * the final Cortex-M4F .elf image.
 * ========================================================================= */

__attribute__((weak))
void *memcpy(void *dst, const void *src, size_t n) {
    unsigned char *d = (unsigned char *)dst;
    const unsigned char *s = (const unsigned char *)src;
    size_t i;
    for (i = 0u; i < n; ++i) {
        d[i] = s[i];
    }
    return dst;
}

__attribute__((weak))
void *memmove(void *dst, const void *src, size_t n) {
    unsigned char *d = (unsigned char *)dst;
    const unsigned char *s = (const unsigned char *)src;
    size_t i;
    if (d == s || n == 0u) {
        return dst;
    }
    /* Compare raw addresses via uintptr_t to avoid ISO C17 6.5.8p5 pointer UB. */
    if ((uintptr_t)d < (uintptr_t)s) {
        for (i = 0u; i < n; ++i) {
            d[i] = s[i];
        }
    } else {
        for (i = n; i > 0u; --i) {
            d[i - 1u] = s[i - 1u];
        }
    }
    return dst;
}

__attribute__((weak))
void *memset(void *dst, int c, size_t n) {
    unsigned char *d = (unsigned char *)dst;
    unsigned char b = (unsigned char)c;
    size_t i;
    for (i = 0u; i < n; ++i) {
        d[i] = b;
    }
    return dst;
}

__attribute__((weak))
int memcmp(const void *a, const void *b, size_t n) {
    const unsigned char *pa = (const unsigned char *)a;
    const unsigned char *pb = (const unsigned char *)b;
    size_t i;
    for (i = 0u; i < n; ++i) {
        if (pa[i] != pb[i]) {
            return pa[i] < pb[i] ? -1 : 1;
        }
    }
    return 0;
}

/* ARM EABI RTABI memory copy/set/clear entrypoints (note swapped n, c order on __aeabi_memset*). */

__attribute__((weak))
void __aeabi_memcpy(void *dst, const void *src, size_t n) {
    (void)memcpy(dst, src, n);
}

__attribute__((weak))
void __aeabi_memcpy4(void *dst, const void *src, size_t n) {
    (void)memcpy(dst, src, n);
}

__attribute__((weak))
void __aeabi_memcpy8(void *dst, const void *src, size_t n) {
    (void)memcpy(dst, src, n);
}

__attribute__((weak))
void __aeabi_memmove(void *dst, const void *src, size_t n) {
    (void)memmove(dst, src, n);
}

__attribute__((weak))
void __aeabi_memmove4(void *dst, const void *src, size_t n) {
    (void)memmove(dst, src, n);
}

__attribute__((weak))
void __aeabi_memmove8(void *dst, const void *src, size_t n) {
    (void)memmove(dst, src, n);
}

__attribute__((weak))
void __aeabi_memset(void *dst, size_t n, int c) {
    (void)memset(dst, c, n);
}

__attribute__((weak))
void __aeabi_memset4(void *dst, size_t n, int c) {
    (void)memset(dst, c, n);
}

__attribute__((weak))
void __aeabi_memset8(void *dst, size_t n, int c) {
    (void)memset(dst, c, n);
}

__attribute__((weak))
void __aeabi_memclr(void *dst, size_t n) {
    (void)memset(dst, 0, n);
}

__attribute__((weak))
void __aeabi_memclr4(void *dst, size_t n) {
    (void)memset(dst, 0, n);
}

__attribute__((weak))
void __aeabi_memclr8(void *dst, size_t n) {
    (void)memset(dst, 0, n);
}

/*
 * ARM EABI RTABI 64-bit shift helpers (__aeabi_llsl, __aeabi_llsr, __aeabi_lasr)
 * decomposed explicitly over 32-bit unsigned/signed words so -O0 compilation of
 * 64-bit shifts never recurses or requires external libgcc.a linkage.
 */
typedef union BowfinU64Words {
    uint64_t u64;
    struct {
        uint32_t lo;
        uint32_t hi;
    } w;
} BowfinU64Words;

__attribute__((weak))
uint64_t __aeabi_llsl(uint64_t val, int shift) {
    BowfinU64Words in_v;
    BowfinU64Words out_v;
    if (shift <= 0) {
        return val;
    }
    if (shift >= 64) {
        return UINT64_C(0);
    }
    in_v.u64 = val;
    if (shift >= 32) {
        out_v.w.lo = 0u;
        out_v.w.hi = in_v.w.lo << (shift - 32);
    } else {
        out_v.w.lo = in_v.w.lo << shift;
        out_v.w.hi = (in_v.w.hi << shift) | (in_v.w.lo >> (32 - shift));
    }
    return out_v.u64;
}

__attribute__((weak))
uint64_t __aeabi_llsr(uint64_t val, int shift) {
    BowfinU64Words in_v;
    BowfinU64Words out_v;
    if (shift <= 0) {
        return val;
    }
    if (shift >= 64) {
        return UINT64_C(0);
    }
    in_v.u64 = val;
    if (shift >= 32) {
        out_v.w.lo = in_v.w.hi >> (shift - 32);
        out_v.w.hi = 0u;
    } else {
        out_v.w.lo = (in_v.w.lo >> shift) | (in_v.w.hi << (32 - shift));
        out_v.w.hi = in_v.w.hi >> shift;
    }
    return out_v.u64;
}

__attribute__((weak))
int64_t __aeabi_lasr(int64_t val, int shift) {
    BowfinU64Words in_v;
    BowfinU64Words out_v;
    int32_t signed_hi;
    if (shift <= 0) {
        return val;
    }
    in_v.u64 = (uint64_t)val;
    signed_hi = (int32_t)in_v.w.hi;
    if (shift >= 64) {
        uint32_t fill = signed_hi < 0 ? UINT32_MAX : 0u;
        out_v.w.lo = fill;
        out_v.w.hi = fill;
        return (int64_t)out_v.u64;
    }
    if (shift >= 32) {
        out_v.w.lo = (uint32_t)(signed_hi >> (shift - 32));
        out_v.w.hi = signed_hi < 0 ? UINT32_MAX : 0u;
    } else {
        out_v.w.lo = (in_v.w.lo >> shift) | (in_v.w.hi << (32 - shift));
        out_v.w.hi = (uint32_t)(signed_hi >> shift);
    }
    return (int64_t)out_v.u64;
}
