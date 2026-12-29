/*
 * Bowfin Freestanding ARM Cortex-M4F Linker Script (bowfin_cm4f.ld).
 *
 * Target triple : thumbv7em-none-eabihf
 * Architecture  : ARMv7E-M Thumb-2 with VFPv4-SP-D16 hard-float ABI
 *
 * Memory layout :
 * - FLASH at 0x00000000 (512 KiB, rx): matches architectural Cortex-M4 reset
 *   vector fetch at 0x00000000..0x00000007 (QEMU mps2-an386 ZBT SSRAM1 and
 *   unoffset bare-metal 512 KiB Cortex-M4F Flash parts). Board-specific
 *   bootloader offsets (such as 0x00004000 UF2) are supplied by Board Ties.
 * - SRAM at 0x20000000 (192 KiB, rw): matches the 192 KiB Cortex-M4F SRAM
 *   envelope (ATSAMD51J19A / ATSAME51J19A and QEMU mps2-an386 ZBT SSRAM2),
 *   placing the initial AAPCS 8-byte-aligned Main Stack Pointer at _estack
 *   (0x20030000).
 *
 * W^X program-header hygiene:
 * Explicit PHDRS isolate read-execute Flash sections (FLAGS 5 = PF_R | PF_X)
 * from read-write initialized SRAM data (FLAGS 6 = PF_R | PF_W, LMA in Flash)
 * and zero-initialized SRAM BSS (FLAGS 6 = PF_R | PF_W, NOLOAD) so GNU ld
 * never merges Flash and SRAM into a writable-and-executable PT_LOAD segment.
 */

ENTRY(Reset_Handler)

MEMORY
{
    FLASH (rx) : ORIGIN = 0x00000000, LENGTH = 512K
    SRAM  (rw) : ORIGIN = 0x20000000, LENGTH = 192K
}

PHDRS
{
    flash PT_LOAD FLAGS(5);
    data  PT_LOAD FLAGS(6);
    bss   PT_LOAD FLAGS(6);
}

_sflash = ORIGIN(FLASH);
_eflash = ORIGIN(FLASH) + LENGTH(FLASH);
_ssram = ORIGIN(SRAM);
_estack = ORIGIN(SRAM) + LENGTH(SRAM);

SECTIONS
{
    .isr_vector ORIGIN(FLASH) : ALIGN(4)
    {
        KEEP(*(.isr_vector))
        . = ALIGN(4);
    } > FLASH :flash

    .text : ALIGN(4)
    {
        _stext = .;
        *(.text.Reset_Handler)
        *(.text)
        *(.text.*)
        . = ALIGN(4);
        _etext = .;
    } > FLASH :flash

    .rodata : ALIGN(8)
    {
        *(.rodata)
        *(.rodata.*)
        . = ALIGN(8);
    } > FLASH :flash

    .ARM.extab : ALIGN(4)
    {
        *(.ARM.extab* .gnu.linkonce.armextab.*)
        . = ALIGN(4);
    } > FLASH :flash

    .ARM.exidx : ALIGN(4)
    {
        __exidx_start = .;
        *(.ARM.exidx* .gnu.linkonce.armexidx.*)
        __exidx_end = .;
        . = ALIGN(4);
    } > FLASH :flash

    . = ALIGN(8);
    _sidata = LOADADDR(.data);

    .data : ALIGN(8)
    {
        _sdata = .;
        *(.data)
        *(.data.*)
        . = ALIGN(8);
        _edata = .;
    } > SRAM AT> FLASH :data

    .bss (NOLOAD) : ALIGN(8)
    {
        _sbss = .;
        *(.bss)
        *(.bss.*)
        *(COMMON)
        . = ALIGN(8);
        _ebss = .;
    } > SRAM :bss

    /DISCARD/ :
    {
        *(.note.GNU-stack)
        *(.comment)
    }
}

ASSERT((_estack & 7) == 0, "Cortex-M4F initial stack pointer _estack must be 8-byte AAPCS aligned")
ASSERT(_ebss <= _estack - 8192, "Cortex-M4F static SRAM (.data + .bss) leaves fewer than 8 KiB of stack")
