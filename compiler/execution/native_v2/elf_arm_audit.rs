// Pure-Rust freestanding ARM Cortex-M4F (thumbv7em-none-eabihf) ELF32 object
// and executable auditor (elf_arm_audit.rs).
//
// Enforces Target #3 Phases 2-3 binary-hygiene, ABI, parameterized memory-map,
// bootloader-protection, vector-table, W^X, zero-semihosting, and SRAM
// footprint invariants using 100% Rust std with zero third-party crates:
// 1. Relocatable ARM ELF32 objects (.o) emitted by llc-18 or arm-none-eabi-gcc:
//    - 32-bit little-endian ELFCLASS32 (1), ELFDATA2LSB (1), ET_REL (1),
//      EM_ARM (40), and ARM EABI Version 5 flags (0x0500_0000).
//    - Mandatory .ARM.attributes (SHT_ARM_ATTRIBUTES == 0x7000_0003) section
//      confirming hardware VFP (Tag_FP_arch != 0), hard-float VFP register
//      argument passing (Tag_ABI_VFP_args == 1, rejecting -mfloat-abi=soft and
//      -mfloat-abi=softfp objects), and zero 32-bit ARM ISA usage.
//    - Mandatory SHT_SYMTAB symbol table (rejecting stripped objects) with a
//      closed undefined external symbol allowlist and a ban on hosted libc,
//      soft-float, and 32/64/128-bit software integer division symbols across
//      both defined and undefined entries.
//    - Strict section-level W^X and zero Thumb semihosting bkpt 0xab (0xbeab)
//      trap instructions or semihosting symbols on production objects.
// 2. Linked freestanding Cortex-M4F executables (.elf) audited against an
//    explicit board-agnostic CortexM4fMemoryMap (flash_origin, flash_size,
//    sram_origin, sram_size):
//    - ELFCLASS32 (1), ELFDATA2LSB (1), ET_EXEC (2), EM_ARM (40), ARM EABI
//      Version 5 (0x0500_0000), and hard-float VFP ABI flag
//      EF_ARM_ABI_FLOAT_HARD (0x0000_0400) with zero soft-float bit.
//    - Static bare-metal image hygiene (zero PT_INTERP / PT_DYNAMIC segments),
//      strict W^X across all PT_LOAD program headers and SHF_ALLOC sections,
//      non-overlapping physical Flash LMA segments strictly confined to
//      [flash_origin .. flash_origin + flash_size) (rejecting any overlap with
//      reserved lower bootloader regions such as 0x0000_0000..0x0000_4000), and
//      writable segments/sections strictly confined to
//      [sram_origin .. sram_origin + sram_size).
//    - Architectural Cortex-M4 vector table (.isr_vector at map.flash_origin,
//      >= 64 bytes, multiple of 4): Word 0 initial Main Stack Pointer 8-byte
//      AAPCS aligned inside [sram_origin + sram_static_bytes + 8192 ..=
//      sram_origin + sram_size], Word 1 Reset vector matching e_entry, all
//      active architectural fault/system exception vectors (Words 2..=6, 11,
//      12, 14, 15) non-zero with Thumb bit 0 set and resolving inside
//      executable Flash .text, reserved ARMv7-M slots (Words 7..=10 and 13)
//      equal to 0, and any optional IRQ vectors (>= 16) either 0 or valid Thumb
//      Flash .text addresses.
//    - Mandatory SHT_SYMTAB symbol table containing Reset_Handler and
//      bowfin_v2_module_meta, zero unresolved symbols, zero forbidden hosted
//      libc or software-division symbols, and (on production .elf images) zero
//      semihosting symbols and zero Thumb bkpt 0xab (0xbeab) instructions.
//    - Bounded .data + .bss static SRAM footprint confirming the 82,016-byte
//      bowfin_host_custody_session bloat is evicted from normal builds.
//
// Per TC-001 (scripts/verify-rustc-164250.py), all structs and enums in this
// module are concrete types with zero generic bounds. Zero Markdown backticks
// appear anywhere in source, comments, or diagnostics.

use std::collections::BTreeSet;

/// Expected 4-byte ELF identification magic at offset 0.
const ELF_MAGIC: [u8; 4] = [0x7F, b'E', b'L', b'F'];

/// 32-bit ELF file class (EI_CLASS == ELFCLASS32).
const ELFCLASS32: u8 = 1;

/// Two's-complement little-endian data encoding (EI_DATA == ELFDATA2LSB).
const ELFDATA2LSB: u8 = 1;

/// Current ELF header and object version (EV_CURRENT).
const EV_CURRENT: u8 = 1;

/// Relocatable ELF object file type (ET_REL).
const ET_REL: u16 = 1;

/// Executable ELF image file type (ET_EXEC).
const ET_EXEC: u16 = 2;

/// ARM 32-bit architecture machine identifier (EM_ARM).
const EM_ARM: u16 = 40;

/// Standard 32-bit ELF file header size in bytes (sizeof(Elf32_Ehdr)).
pub(in crate::execution::native_v2) const ELF32_EHDR_SIZE: usize = 52;

/// Standard 32-bit ELF program header entry size in bytes (sizeof(Elf32_Phdr)).
pub(in crate::execution::native_v2) const ELF32_PHDR_SIZE: usize = 32;

/// Standard 32-bit ELF section header entry size in bytes (sizeof(Elf32_Shdr)).
const ELF32_SHDR_SIZE: usize = 40;

/// Standard 32-bit ELF symbol table entry size in bytes (sizeof(Elf32_Sym)).
const ELF32_SYM_SIZE: usize = 16;

/// Mask isolating the ARM EABI version byte in Elf32_Ehdr::e_flags.
pub const EF_ARM_EABIMASK: u32 = 0xFF00_0000;

/// ARM EABI Version 5 value in Elf32_Ehdr::e_flags.
pub const EF_ARM_EABI_VER5: u32 = 0x0500_0000;

/// ARM EABI hard-float VFP procedure-call standard flag (-mfloat-abi=hard).
pub const EF_ARM_ABI_FLOAT_HARD: u32 = 0x0000_0400;

/// ARM EABI soft-float procedure-call standard flag (must be absent on Cortex-M4F).
const EF_ARM_ABI_FLOAT_SOFT: u32 = 0x0000_0200;

/// Loadable program segment type (PT_LOAD).
pub(in crate::execution::native_v2) const PT_LOAD: u32 = 1;

/// Dynamic linking metadata program segment type (PT_DYNAMIC, forbidden).
const PT_DYNAMIC: u32 = 2;

/// Program interpreter path segment type (PT_INTERP, forbidden).
const PT_INTERP: u32 = 3;

/// Executable program segment permission bit (PF_X).
const PF_X: u32 = 0x1;

/// Writable program segment permission bit (PF_W).
const PF_W: u32 = 0x2;

/// Program-defined initialized data/code section type (SHT_PROGBITS).
const SHT_PROGBITS: u32 = 1;

/// Linker symbol table section type (SHT_SYMTAB).
const SHT_SYMTAB: u32 = 2;

/// String table section type (SHT_STRTAB).
const SHT_STRTAB: u32 = 3;

/// Zero-initialized runtime storage section type occupying zero file bytes (SHT_NOBITS).
const SHT_NOBITS: u32 = 8;

/// ARM EABI build attributes section type (SHT_ARM_ATTRIBUTES).
const SHT_ARM_ATTRIBUTES: u32 = 0x7000_0003;

/// Format version byte 'A' (0x41) leading an ARM EABI .ARM.attributes section.
const ARM_ATTR_FORMAT_VERSION_A: u8 = 0x41;

/// File-scope sub-subsection tag inside an "aeabi" attributes block (Tag_File).
const ARM_ATTR_TAG_FILE: u32 = 1;

/// ARM AEABI attribute tag specifying 32-bit ARM ISA usage (Tag_ARM_ISA_use == 8).
const ARM_ATTR_TAG_ARM_ISA_USE: u32 = 8;

/// ARM AEABI attribute tag specifying VFP hardware architecture (Tag_FP_arch == 10).
const ARM_ATTR_TAG_FP_ARCH: u32 = 10;

/// ARM AEABI attribute tag specifying floating-point parameter passing
/// convention (Tag_ABI_VFP_args == 28; value 1 == VFP registers / hard-float).
const ARM_ATTR_TAG_ABI_VFP_ARGS: u32 = 28;

/// Thumb-2 16-bit ARM semihosting breakpoint instruction encoding (bkpt #0xab).
const THUMB_BKPT_SEMIHOST_AB: u16 = 0xBEAB;

/// Writable section attribute flag (SHF_WRITE).
const SHF_WRITE: u32 = 0x1;

/// Memory-resident allocated section attribute flag (SHF_ALLOC).
const SHF_ALLOC: u32 = 0x2;

/// Executable machine-instruction section attribute flag (SHF_EXECINSTR).
const SHF_EXECINSTR: u32 = 0x4;

/// Special undefined section index (SHN_UNDEF).
const SHN_UNDEF: u16 = 0;

/// Local symbol binding (STB_LOCAL == 0).
const STB_LOCAL: u8 = 0;

/// Untyped symbol kind (STT_NOTYPE == 0).
const STT_NOTYPE: u8 = 0;

/// Executable function symbol kind (STT_FUNC == 2).
const STT_FUNC: u8 = 2;

/// Default base physical/virtual address of freestanding Cortex-M4F Flash (0x0000_0000).
pub const CORTEX_M4F_FLASH_ORIGIN: u32 = 0x0000_0000;

/// Default freestanding Cortex-M4F Flash capacity ceiling (512 KiB = 524,288 bytes).
pub const CORTEX_M4F_FLASH_LIMIT_BYTES: u32 = 512 * 1024;

/// Default base address of Cortex-M4F on-chip SRAM (0x2000_0000).
pub const CORTEX_M4F_SRAM_ORIGIN: u32 = 0x2000_0000;

/// Default freestanding Cortex-M4F SRAM capacity ceiling (192 KiB = 196,608 bytes).
pub const CORTEX_M4F_SRAM_SIZE_BYTES: u32 = 192 * 1024;

/// Default exclusive/top boundary of the 192 KiB Cortex-M4F SRAM region (0x2003_0000).
pub const CORTEX_M4F_SRAM_END: u32 = CORTEX_M4F_SRAM_ORIGIN + CORTEX_M4F_SRAM_SIZE_BYTES;

/// Architectural ARMv7-M SCB->VTOR (0xE000_ED08) vector-table alignment floor
/// (bits 6..=0 are reserved zero, requiring at least 128-byte alignment).
pub const CORTEX_M4F_VECTOR_TABLE_ALIGN_BYTES: u32 = 128;

/// Base address of the ARMv7-M architectural Execute-Never Private Peripheral
/// Bus and System control space (0xE000_0000); Flash and SRAM regions must
/// reside strictly below this boundary.
pub const CORTEX_M4F_SYSTEM_SPACE_BASE: u32 = 0xE000_0000;

/// Minimum 16-entry architectural ARMv7-M vector table size in bytes (16 * 4 = 64).
const MIN_VECTOR_TABLE_BYTES: u32 = 64;

/// Maximum Cortex-M4 vector table size in bytes (16 architectural core vectors
/// plus 240 external IRQ vectors = 256 entries * 4 bytes = 1,024 bytes per ARM
/// Cortex-M4 TRM DDI 0439B section 4.3).
pub const MAX_CORTEX_M4F_VECTOR_TABLE_BYTES: u32 = 256 * 4;

/// Minimum Flash capacity required to hold a 16-entry vector table plus at
/// least 4 bytes of Thumb-2 reset code (68 bytes).
const MIN_FLASH_REGION_BYTES: u32 = MIN_VECTOR_TABLE_BYTES + 4;

/// Maximum static SRAM (.data + .bss) permitted on normal non-sensor-demo
/// production Cortex-M4F builds (4,096 bytes), proving the 82,016-byte
/// sensor-demo custody buffer is completely absent from normal executables.
pub const MAX_CORTEX_M4F_NORMAL_SRAM_BYTES: u32 = 4096;

/// Maximum static SRAM (.data + .bss) permitted on production Cortex-M4F builds
/// when --profile sensor-demo is explicitly selected (96 KiB = 98,304 bytes).
pub const MAX_CORTEX_M4F_SENSOR_DEMO_SRAM_BYTES: u32 = 96 * 1024;

/// Minimum stack headroom above static SRAM (.data + .bss) required up to
/// initial_sp in Word 0 of the Cortex-M4 vector table (8 KiB = 8,192 bytes).
pub const MIN_CORTEX_M4F_STACK_RESERVE_BYTES: u32 = 8192;

/// Maximum static SRAM (.data + .bss) permitted on test-only Layer-A QEMU
/// semihosting builds without --profile sensor-demo (96 KiB = 98,304 bytes,
/// covering the 65,540-byte rendered output buffer and 24,576-byte receipt
/// header buffer while still rejecting any accidental 82,016-byte sensor-demo
/// leak).
const MAX_CORTEX_M4F_QEMU_SEMIHOST_NORMAL_SRAM_BYTES: u32 = 96 * 1024;

/// Closed allowlist of minimal freestanding ARM EABI compiler-support symbols
/// that arm-none-eabi-gcc -O0 or llc-18 -O0 may emit for aggregate copies and
/// 64-bit bit shifts (resolved locally by bowfin_cm4f_startup.c without libc or
/// libgcc). Software 64-bit and 128-bit division helpers (__aeabi_uldivmod,
/// __aeabi_ldivmod, __udivmodti4) and all hosted libc entrypoints remain banned.
pub const ALLOWED_FREESTANDING_ARM_COMPILER_SYMBOLS: &[&str] = &[
    "memcpy",
    "memmove",
    "memset",
    "memcmp",
    "__aeabi_memcpy",
    "__aeabi_memcpy4",
    "__aeabi_memcpy8",
    "__aeabi_memmove",
    "__aeabi_memmove4",
    "__aeabi_memmove8",
    "__aeabi_memset",
    "__aeabi_memset4",
    "__aeabi_memset8",
    "__aeabi_memclr",
    "__aeabi_memclr4",
    "__aeabi_memclr8",
    "__aeabi_llsl",
    "__aeabi_llsr",
    "__aeabi_lasr",
];

/// Linker-script boundary symbols referenced exclusively by freestanding
/// Cortex-M4F startup code (bowfin_cm4f_startup.c) and defined by bowfin_cm4f.ld.
const ALLOWED_CORTEX_M4F_LINKER_SCRIPT_SYMBOLS: &[&str] =
    &["_estack", "_sidata", "_sdata", "_edata", "_sbss", "_ebss"];

/// Explicit denylist of hosted libc allocator, stdio, process, syscall,
/// soft-float, and software integer division symbols banned across both defined
/// and undefined symbol table entries in freestanding Cortex-M4F objects and
/// linked executables.
const FORBIDDEN_FREESTANDING_ARM_SYMBOLS: &[&str] = &[
    "malloc",
    "calloc",
    "realloc",
    "free",
    "aligned_alloc",
    "posix_memalign",
    "printf",
    "fprintf",
    "sprintf",
    "snprintf",
    "vprintf",
    "vfprintf",
    "vsprintf",
    "vsnprintf",
    "puts",
    "fputs",
    "putchar",
    "putc",
    "fputc",
    "fwrite",
    "fread",
    "fopen",
    "fclose",
    "fflush",
    "abort",
    "exit",
    "_exit",
    "_Exit",
    "getenv",
    "system",
    "__errno",
    "_sbrk",
    "_write",
    "_read",
    "_close",
    "_lseek",
    "_fstat",
    "_isatty",
    "_kill",
    "_getpid",
    "initialise_monitor_handles",
    "__aeabi_idiv",
    "__aeabi_uidiv",
    "__aeabi_idivmod",
    "__aeabi_uidivmod",
    "__aeabi_ldivmod",
    "__aeabi_uldivmod",
    "__divdi3",
    "__udivdi3",
    "__moddi3",
    "__umoddi3",
    "__divmoddi4",
    "__udivmoddi4",
    "__divti3",
    "__udivti3",
    "__modti3",
    "__umodti3",
    "__divmodti4",
    "__udivmodti4",
    "__aeabi_fadd",
    "__aeabi_fsub",
    "__aeabi_fmul",
    "__aeabi_fdiv",
    "__aeabi_dadd",
    "__aeabi_dsub",
    "__aeabi_dmul",
    "__aeabi_ddiv",
];

/// Board-agnostic physical Flash and SRAM memory-map parameters for linking and
/// auditing freestanding ARM Cortex-M4F (thumbv7em-none-eabihf) firmware images.
///
/// The default layout places 512 KiB Flash at 0x0000_0000 and 192 KiB SRAM at
/// 0x2000_0000 (matching architectural reset fetch at 0x0000_0000 and QEMU
/// mps2-an386). Bootloader-equipped parts supply a non-zero 128-byte-aligned
/// flash_origin (such as 0x0000_4000 above a 16 KiB UF2 bootloader with 496 KiB
/// remaining Flash) without embedding board names inside the compiler.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CortexM4fMemoryMap {
    pub flash_origin: u32,
    pub flash_size: u32,
    pub sram_origin: u32,
    pub sram_size: u32,
}

impl Default for CortexM4fMemoryMap {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl CortexM4fMemoryMap {
    /// Canonical unoffset freestanding Cortex-M4F layout (512 KiB Flash at
    /// 0x0000_0000, 192 KiB SRAM at 0x2000_0000).
    pub const DEFAULT: Self = Self {
        flash_origin: CORTEX_M4F_FLASH_ORIGIN,
        flash_size: CORTEX_M4F_FLASH_LIMIT_BYTES,
        sram_origin: CORTEX_M4F_SRAM_ORIGIN,
        sram_size: CORTEX_M4F_SRAM_SIZE_BYTES,
    };

    /// Exclusive upper address of the configured Flash region (flash_origin + flash_size).
    pub const fn flash_end(&self) -> Option<u32> {
        self.flash_origin.checked_add(self.flash_size)
    }

    /// Exclusive upper address of the configured SRAM region (sram_origin + sram_size).
    pub const fn sram_end(&self) -> Option<u32> {
        self.sram_origin.checked_add(self.sram_size)
    }

    /// Validate architectural ARMv7-M alignment, stack reserve capacity, System
    /// space exclusion (< 0xE000_0000), 32-bit overflow safety, and Flash/SRAM
    /// region disjointness.
    pub fn validate(&self) -> Result<(), String> {
        if (self.flash_origin & (CORTEX_M4F_VECTOR_TABLE_ALIGN_BYTES - 1)) != 0 {
            return Err(format!(
                "Cortex-M4F Flash origin 0x{:08x} must be {CORTEX_M4F_VECTOR_TABLE_ALIGN_BYTES}-byte aligned for ARMv7-M VTOR vector table placement",
                self.flash_origin
            ));
        }
        if self.flash_size < MIN_FLASH_REGION_BYTES || (self.flash_size & 3) != 0 {
            return Err(format!(
                "Cortex-M4F Flash size ({} bytes) must be a 4-byte-aligned region of at least {MIN_FLASH_REGION_BYTES} bytes",
                self.flash_size
            ));
        }
        let Some(flash_end) = self.flash_end() else {
            return Err(format!(
                "Cortex-M4F Flash region [0x{:08x} + {} bytes] overflows 32-bit address space",
                self.flash_origin, self.flash_size
            ));
        };
        if flash_end > CORTEX_M4F_SYSTEM_SPACE_BASE {
            return Err(format!(
                "Cortex-M4F Flash region [0x{:08x}..0x{flash_end:08x}) intrudes into ARMv7-M System space (>= 0x{CORTEX_M4F_SYSTEM_SPACE_BASE:08x})",
                self.flash_origin
            ));
        }

        if (self.sram_origin & 7) != 0 {
            return Err(format!(
                "Cortex-M4F SRAM origin 0x{:08x} must be 8-byte AAPCS aligned",
                self.sram_origin
            ));
        }
        if self.sram_size < MIN_CORTEX_M4F_STACK_RESERVE_BYTES || (self.sram_size & 7) != 0 {
            return Err(format!(
                "Cortex-M4F SRAM size ({} bytes) must be an 8-byte-aligned region of at least {MIN_CORTEX_M4F_STACK_RESERVE_BYTES} bytes",
                self.sram_size
            ));
        }
        let Some(sram_end) = self.sram_end() else {
            return Err(format!(
                "Cortex-M4F SRAM region [0x{:08x} + {} bytes] overflows 32-bit address space",
                self.sram_origin, self.sram_size
            ));
        };
        if sram_end > CORTEX_M4F_SYSTEM_SPACE_BASE {
            return Err(format!(
                "Cortex-M4F SRAM region [0x{:08x}..0x{sram_end:08x}) intrudes into ARMv7-M System space (>= 0x{CORTEX_M4F_SYSTEM_SPACE_BASE:08x})",
                self.sram_origin
            ));
        }

        if !(flash_end <= self.sram_origin || sram_end <= self.flash_origin) {
            return Err(format!(
                "Cortex-M4F Flash [0x{:08x}..0x{flash_end:08x}) and SRAM [0x{:08x}..0x{sram_end:08x}) regions must not overlap",
                self.flash_origin, self.sram_origin
            ));
        }
        Ok(())
    }
}

/// Concrete audit receipt produced by [audit_arm_elf_object_bytes] for a
/// verified relocatable 32-bit ARM EABI5 object (.o).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArmElfObjectSummary {
    pub e_flags: u32,
    pub section_count: usize,
    pub defined_symbols: BTreeSet<String>,
    pub undefined_symbols: BTreeSet<String>,
}

/// Concrete audit receipt produced by [audit_arm_cortex_m4f_elf_bytes] and
/// [audit_arm_cortex_m4f_elf_bytes_with_map] for a verified freestanding
/// Cortex-M4F executable (.elf).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArmCortexM4fElfSummary {
    pub e_flags: u32,
    pub entry_point: u32,
    pub initial_sp: u32,
    pub reset_vector: u32,
    pub load_segment_count: usize,
    pub flash_load_bytes: u32,
    pub text_bytes: u32,
    pub data_bytes: u32,
    pub bss_bytes: u32,
    pub sram_static_bytes: u32,
}

#[derive(Clone, Copy, Debug)]
pub(in crate::execution::native_v2) struct Elf32Header {
    pub(in crate::execution::native_v2) e_type: u16,
    pub(in crate::execution::native_v2) e_machine: u16,
    pub(in crate::execution::native_v2) e_version: u32,
    pub(in crate::execution::native_v2) e_entry: u32,
    pub(in crate::execution::native_v2) e_phoff: u32,
    pub(in crate::execution::native_v2) e_shoff: u32,
    pub(in crate::execution::native_v2) e_flags: u32,
    pub(in crate::execution::native_v2) e_ehsize: u16,
    pub(in crate::execution::native_v2) e_phentsize: u16,
    pub(in crate::execution::native_v2) e_phnum: u16,
    pub(in crate::execution::native_v2) e_shentsize: u16,
    pub(in crate::execution::native_v2) e_shnum: u16,
    pub(in crate::execution::native_v2) e_shstrndx: u16,
}

#[derive(Clone, Copy, Debug)]
pub(in crate::execution::native_v2) struct Elf32Phdr {
    pub(in crate::execution::native_v2) p_type: u32,
    pub(in crate::execution::native_v2) p_offset: u32,
    pub(in crate::execution::native_v2) p_vaddr: u32,
    pub(in crate::execution::native_v2) p_paddr: u32,
    pub(in crate::execution::native_v2) p_filesz: u32,
    pub(in crate::execution::native_v2) p_memsz: u32,
    pub(in crate::execution::native_v2) p_flags: u32,
}

#[derive(Clone, Copy, Debug)]
struct Elf32Shdr {
    sh_name: u32,
    sh_type: u32,
    sh_flags: u32,
    sh_addr: u32,
    sh_offset: u32,
    sh_size: u32,
    sh_link: u32,
    sh_entsize: u32,
}

/// ARM ELF mapping-symbol classification per ARM IHI 0044 section 4.5.5,
/// distinguishing Thumb-2 instruction spans ($t) from inline literal-pool data
/// spans ($d) inside executable sections.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ArmMappingKind {
    Thumb,
    Data,
}

struct CollectedSymtabInfo {
    defined: BTreeSet<String>,
    undefined: BTreeSet<String>,
    func_entries: Vec<(usize, u32)>,
    mapping_symbols: Vec<(usize, u32, ArmMappingKind)>,
}

fn read_u16_le(bytes: &[u8], offset: usize, label: &str, field: &str) -> Result<u16, String> {
    let end = offset
        .checked_add(2)
        .ok_or_else(|| format!("{label}: integer overflow reading {field}"))?;
    let slice = bytes
        .get(offset..end)
        .ok_or_else(|| format!("{label}: truncated ELF32 bytes reading {field} at {offset}"))?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

pub(in crate::execution::native_v2) fn read_u32_le(
    bytes: &[u8],
    offset: usize,
    label: &str,
    field: &str,
) -> Result<u32, String> {
    let end = offset
        .checked_add(4)
        .ok_or_else(|| format!("{label}: integer overflow reading {field}"))?;
    let slice = bytes
        .get(offset..end)
        .ok_or_else(|| format!("{label}: truncated ELF32 bytes reading {field} at {offset}"))?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

pub(in crate::execution::native_v2) fn parse_elf32_exec_header(
    bytes: &[u8],
    label: &str,
) -> Result<Elf32Header, String> {
    parse_elf32_header(bytes, ET_EXEC, label)
}

fn parse_elf32_header(
    bytes: &[u8],
    expected_type: u16,
    label: &str,
) -> Result<Elf32Header, String> {
    if bytes.len() < ELF32_EHDR_SIZE {
        return Err(format!(
            "{label}: truncated ELF32 header ({} bytes, expected at least {ELF32_EHDR_SIZE})",
            bytes.len()
        ));
    }
    if bytes[0..4] != ELF_MAGIC {
        return Err(format!("{label}: missing 0x7F ELF identification magic"));
    }
    if bytes[4] != ELFCLASS32 {
        return Err(format!(
            "{label}: expected 32-bit ELFCLASS32 (1), found class {}",
            bytes[4]
        ));
    }
    if bytes[5] != ELFDATA2LSB {
        return Err(format!(
            "{label}: expected little-endian ELFDATA2LSB (1), found data encoding {}",
            bytes[5]
        ));
    }
    if bytes[6] != EV_CURRENT {
        return Err(format!(
            "{label}: expected ELF ident version EV_CURRENT (1), found {}",
            bytes[6]
        ));
    }

    let e_type = read_u16_le(bytes, 16, label, "e_type")?;
    if e_type != expected_type {
        let exp_name = if expected_type == ET_EXEC {
            "ET_EXEC (2)"
        } else {
            "ET_REL (1)"
        };
        return Err(format!(
            "{label}: expected ELF type {exp_name}, found {e_type}"
        ));
    }

    let e_machine = read_u16_le(bytes, 18, label, "e_machine")?;
    if e_machine != EM_ARM {
        return Err(format!(
            "{label}: expected machine EM_ARM (40), found {e_machine}"
        ));
    }

    let e_version = read_u32_le(bytes, 20, label, "e_version")?;
    if e_version != u32::from(EV_CURRENT) {
        return Err(format!("{label}: expected e_version 1, found {e_version}"));
    }

    let e_entry = read_u32_le(bytes, 24, label, "e_entry")?;
    let e_phoff = read_u32_le(bytes, 28, label, "e_phoff")?;
    let e_shoff = read_u32_le(bytes, 32, label, "e_shoff")?;
    let e_flags = read_u32_le(bytes, 36, label, "e_flags")?;
    let e_ehsize = read_u16_le(bytes, 40, label, "e_ehsize")?;
    let e_phentsize = read_u16_le(bytes, 42, label, "e_phentsize")?;
    let e_phnum = read_u16_le(bytes, 44, label, "e_phnum")?;
    let e_shentsize = read_u16_le(bytes, 46, label, "e_shentsize")?;
    let e_shnum = read_u16_le(bytes, 48, label, "e_shnum")?;
    let e_shstrndx = read_u16_le(bytes, 50, label, "e_shstrndx")?;

    if usize::from(e_ehsize) != ELF32_EHDR_SIZE {
        return Err(format!(
            "{label}: expected Elf32_Ehdr size {ELF32_EHDR_SIZE}, found {e_ehsize}"
        ));
    }
    if (e_flags & EF_ARM_EABIMASK) != EF_ARM_EABI_VER5 {
        return Err(format!(
            "{label}: expected ARM EABI Version 5 flags (0x05000000), found e_flags 0x{e_flags:08x}"
        ));
    }

    Ok(Elf32Header {
        e_type,
        e_machine,
        e_version,
        e_entry,
        e_phoff,
        e_shoff,
        e_flags,
        e_ehsize,
        e_phentsize,
        e_phnum,
        e_shentsize,
        e_shnum,
        e_shstrndx,
    })
}

fn parse_elf32_shdrs(
    bytes: &[u8],
    hdr: &Elf32Header,
    label: &str,
) -> Result<Vec<Elf32Shdr>, String> {
    let shnum = usize::from(hdr.e_shnum);
    if shnum == 0 {
        return Err(format!(
            "{label}: missing ELF32 section header table (e_shnum == 0)"
        ));
    }
    if usize::from(hdr.e_shentsize) != ELF32_SHDR_SIZE {
        return Err(format!(
            "{label}: expected Elf32_Shdr size {ELF32_SHDR_SIZE}, found {}",
            hdr.e_shentsize
        ));
    }
    if usize::from(hdr.e_shstrndx) >= shnum {
        return Err(format!(
            "{label}: out-of-bounds section-name string table index e_shstrndx ({} >= {})",
            hdr.e_shstrndx, shnum
        ));
    }
    let shoff =
        usize::try_from(hdr.e_shoff).map_err(|_| format!("{label}: overflowing e_shoff"))?;
    let table_bytes = shnum
        .checked_mul(ELF32_SHDR_SIZE)
        .ok_or_else(|| format!("{label}: section header table byte size overflow"))?;
    let table_end = shoff
        .checked_add(table_bytes)
        .ok_or_else(|| format!("{label}: section header table end offset overflow"))?;
    if table_end > bytes.len() {
        return Err(format!(
            "{label}: section header table [0x{shoff:x}..0x{table_end:x}] exceeds file length {}",
            bytes.len()
        ));
    }

    let mut out = Vec::with_capacity(shnum);
    for idx in 0..shnum {
        let base = shoff + idx * ELF32_SHDR_SIZE;
        let sh = Elf32Shdr {
            sh_name: read_u32_le(bytes, base, label, "sh_name")?,
            sh_type: read_u32_le(bytes, base + 4, label, "sh_type")?,
            sh_flags: read_u32_le(bytes, base + 8, label, "sh_flags")?,
            sh_addr: read_u32_le(bytes, base + 12, label, "sh_addr")?,
            sh_offset: read_u32_le(bytes, base + 16, label, "sh_offset")?,
            sh_size: read_u32_le(bytes, base + 20, label, "sh_size")?,
            sh_link: read_u32_le(bytes, base + 24, label, "sh_link")?,
            sh_entsize: read_u32_le(bytes, base + 36, label, "sh_entsize")?,
        };
        if idx > 0 && sh.sh_type != SHT_NOBITS && sh.sh_size > 0 {
            let off = usize::try_from(sh.sh_offset)
                .map_err(|_| format!("{label}: section {idx} sh_offset overflow"))?;
            let sz = usize::try_from(sh.sh_size)
                .map_err(|_| format!("{label}: section {idx} sh_size overflow"))?;
            let end = off
                .checked_add(sz)
                .ok_or_else(|| format!("{label}: section {idx} range overflow"))?;
            if end > bytes.len() {
                return Err(format!(
                    "{label}: section {idx} [0x{off:x}..0x{end:x}] exceeds file length {}",
                    bytes.len()
                ));
            }
        }
        out.push(sh);
    }
    Ok(out)
}

pub(in crate::execution::native_v2) fn parse_elf32_phdrs(
    bytes: &[u8],
    hdr: &Elf32Header,
    label: &str,
) -> Result<Vec<Elf32Phdr>, String> {
    let phnum = usize::from(hdr.e_phnum);
    if phnum == 0 {
        return Err(format!(
            "{label}: missing ELF32 program header table (e_phnum == 0)"
        ));
    }
    if usize::from(hdr.e_phentsize) != ELF32_PHDR_SIZE {
        return Err(format!(
            "{label}: expected Elf32_Phdr size {ELF32_PHDR_SIZE}, found {}",
            hdr.e_phentsize
        ));
    }
    let phoff =
        usize::try_from(hdr.e_phoff).map_err(|_| format!("{label}: overflowing e_phoff"))?;
    let table_bytes = phnum
        .checked_mul(ELF32_PHDR_SIZE)
        .ok_or_else(|| format!("{label}: program header table byte size overflow"))?;
    let table_end = phoff
        .checked_add(table_bytes)
        .ok_or_else(|| format!("{label}: program header table end offset overflow"))?;
    if table_end > bytes.len() {
        return Err(format!(
            "{label}: program header table [0x{phoff:x}..0x{table_end:x}] exceeds file length {}",
            bytes.len()
        ));
    }

    let mut out = Vec::with_capacity(phnum);
    for idx in 0..phnum {
        let base = phoff + idx * ELF32_PHDR_SIZE;
        let ph = Elf32Phdr {
            p_type: read_u32_le(bytes, base, label, "p_type")?,
            p_offset: read_u32_le(bytes, base + 4, label, "p_offset")?,
            p_vaddr: read_u32_le(bytes, base + 8, label, "p_vaddr")?,
            p_paddr: read_u32_le(bytes, base + 12, label, "p_paddr")?,
            p_filesz: read_u32_le(bytes, base + 16, label, "p_filesz")?,
            p_memsz: read_u32_le(bytes, base + 20, label, "p_memsz")?,
            p_flags: read_u32_le(bytes, base + 24, label, "p_flags")?,
        };
        out.push(ph);
    }
    Ok(out)
}

fn read_strtab_entry<'a>(
    bytes: &'a [u8],
    strtab_sh: &Elf32Shdr,
    name_offset: u32,
    label: &str,
) -> Result<&'a str, String> {
    if strtab_sh.sh_type != SHT_STRTAB {
        return Err(format!(
            "{label}: expected SHT_STRTAB (3) string table section, found type {}",
            strtab_sh.sh_type
        ));
    }
    let base = usize::try_from(strtab_sh.sh_offset)
        .map_err(|_| format!("{label}: strtab offset overflow"))?;
    let size =
        usize::try_from(strtab_sh.sh_size).map_err(|_| format!("{label}: strtab size overflow"))?;
    let end = base
        .checked_add(size)
        .ok_or_else(|| format!("{label}: strtab range overflow"))?;
    let strtab = bytes
        .get(base..end)
        .ok_or_else(|| format!("{label}: truncated SHT_STRTAB section"))?;
    let rel =
        usize::try_from(name_offset).map_err(|_| format!("{label}: string offset overflow"))?;
    if rel >= strtab.len() {
        return Err(format!(
            "{label}: string table offset {rel} exceeds SHT_STRTAB length {}",
            strtab.len()
        ));
    }
    let tail = &strtab[rel..];
    let nul_pos = tail
        .iter()
        .position(|&b| b == 0)
        .ok_or_else(|| format!("{label}: unterminated string in SHT_STRTAB at offset {rel}"))?;
    std::str::from_utf8(&tail[..nul_pos])
        .map_err(|_| format!("{label}: non-UTF-8 identifier in SHT_STRTAB at offset {rel}"))
}

/// Parse all SHT_SYMTAB sections in an ARM ELF32 object or executable, failing
/// closed if the image was stripped (zero SHT_SYMTAB sections) or contains an
/// invalid 32-bit ARM-mode ($a) mapping symbol.
fn collect_symtab_info(
    bytes: &[u8],
    shdrs: &[Elf32Shdr],
    label: &str,
) -> Result<CollectedSymtabInfo, String> {
    let mut defined = BTreeSet::new();
    let mut undefined = BTreeSet::new();
    let mut func_entries = Vec::new();
    let mut mapping_symbols = Vec::new();
    let mut symtab_section_count = 0usize;

    for (sec_idx, sh) in shdrs.iter().enumerate() {
        if sh.sh_type != SHT_SYMTAB {
            continue;
        }
        symtab_section_count += 1;
        if usize::try_from(sh.sh_entsize).ok() != Some(ELF32_SYM_SIZE) {
            return Err(format!(
                "{label}: SHT_SYMTAB section {sec_idx} has sh_entsize {}, expected {ELF32_SYM_SIZE}",
                sh.sh_entsize
            ));
        }
        let sz =
            usize::try_from(sh.sh_size).map_err(|_| format!("{label}: symtab size overflow"))?;
        if sz < ELF32_SYM_SIZE || sz % ELF32_SYM_SIZE != 0 {
            return Err(format!(
                "{label}: SHT_SYMTAB section {sec_idx} size {sz} must be a non-zero multiple of {ELF32_SYM_SIZE}"
            ));
        }
        let link =
            usize::try_from(sh.sh_link).map_err(|_| format!("{label}: symtab sh_link overflow"))?;
        let strtab_sh = shdrs
            .get(link)
            .ok_or_else(|| format!("{label}: SHT_SYMTAB sh_link {link} out of bounds"))?;
        let off = usize::try_from(sh.sh_offset)
            .map_err(|_| format!("{label}: symtab offset overflow"))?;
        let count = sz / ELF32_SYM_SIZE;

        // Index 0 in ELF SHT_SYMTAB is always the reserved STN_UNDEF null entry.
        for sym_idx in 1..count {
            let entry_off = off + sym_idx * ELF32_SYM_SIZE;
            let st_name = read_u32_le(bytes, entry_off, label, "st_name")?;
            let st_value = read_u32_le(bytes, entry_off + 4, label, "st_value")?;
            let st_size = read_u32_le(bytes, entry_off + 8, label, "st_size")?;
            let st_info = *bytes
                .get(entry_off + 12)
                .ok_or_else(|| format!("{label}: truncated Elf32_Sym st_info"))?;
            let st_shndx = read_u16_le(bytes, entry_off + 14, label, "st_shndx")?;
            let name = read_strtab_entry(bytes, strtab_sh, st_name, label)?;

            let bind = st_info >> 4;
            let sym_type = st_info & 0x0F;
            let target_sec = usize::from(st_shndx);

            if st_shndx != SHN_UNDEF {
                if name == "$a" || name.starts_with("$a.") {
                    return Err(format!(
                        "{label}: forbidden 32-bit ARM-state mapping symbol '{name}' on Thumb-only Cortex-M4F target"
                    ));
                }
                if bind == STB_LOCAL
                    && sym_type == STT_NOTYPE
                    && st_size == 0
                    && (st_value & 1) == 0
                    && target_sec < shdrs.len()
                {
                    if name == "$t" || name.starts_with("$t.") {
                        mapping_symbols.push((target_sec, st_value, ArmMappingKind::Thumb));
                    } else if name == "$d" || name.starts_with("$d.") {
                        mapping_symbols.push((target_sec, st_value, ArmMappingKind::Data));
                    }
                }
                if sym_type == STT_FUNC && target_sec < shdrs.len() {
                    func_entries.push((target_sec, st_value & !1));
                }
            }

            if name.is_empty() {
                continue;
            }
            if st_shndx == SHN_UNDEF {
                undefined.insert(name.to_owned());
            } else {
                defined.insert(name.to_owned());
            }
        }
    }

    if symtab_section_count == 0 {
        return Err(format!(
            "{label}: missing required SHT_SYMTAB symbol table section (stripped ARM ELF images cannot be audited)"
        ));
    }

    Ok(CollectedSymtabInfo {
        defined,
        undefined,
        func_entries,
        mapping_symbols,
    })
}

/// Decode a single unsigned LEB128 integer from slice[pos..limit] with 32-bit
/// overflow protection.
fn read_uleb128_u32(
    slice: &[u8],
    pos: &mut usize,
    limit: usize,
    label: &str,
    field: &str,
) -> Result<u32, String> {
    let mut result = 0u32;
    let mut shift = 0u32;
    loop {
        if *pos >= limit || *pos >= slice.len() {
            return Err(format!(
                "{label}: truncated ULEB128 while reading {field} in .ARM.attributes"
            ));
        }
        let byte = slice[*pos];
        *pos += 1;
        let low = u32::from(byte & 0x7F);
        if shift >= 32 || (shift == 28 && low > 0x0F) {
            return Err(format!(
                "{label}: overflowing ULEB128 while reading {field} in .ARM.attributes"
            ));
        }
        result |= low << shift;
        if (byte & 0x80) == 0 {
            return Ok(result);
        }
        shift += 7;
    }
}

/// Consume a NUL-terminated UTF-8/ASCII attribute string from slice[pos..limit].
fn read_ntbs_str<'a>(
    slice: &'a [u8],
    pos: &mut usize,
    limit: usize,
    label: &str,
    field: &str,
) -> Result<&'a str, String> {
    let window = slice
        .get(*pos..limit)
        .ok_or_else(|| format!("{label}: out-of-bounds NTBS {field} in .ARM.attributes"))?;
    let nul_rel = window
        .iter()
        .position(|&b| b == 0)
        .ok_or_else(|| format!("{label}: unterminated NTBS {field} in .ARM.attributes"))?;
    let raw = &window[..nul_rel];
    *pos += nul_rel + 1;
    std::str::from_utf8(raw)
        .map_err(|_| format!("{label}: non-UTF-8 NTBS {field} in .ARM.attributes"))
}

/// Parse and enforce ARM EABI .ARM.attributes (SHT_ARM_ATTRIBUTES == 0x7000_0003)
/// on a relocatable Cortex-M4F object (.o).
///
/// Relocatable ARM EABI5 objects carry e_flags == 0x0500_0000 without setting
/// EF_ARM_ABI_FLOAT_HARD in Elf32_Ehdr::e_flags; floating-point calling
/// convention is recorded inside .ARM.attributes (ARM IHI 0045E). We fail closed
/// unless at least one SHT_ARM_ATTRIBUTES section proves Tag_ABI_VFP_args == 1
/// (VFP hard-float register argument passing) and Tag_FP_arch != 0 (hardware VFP
/// enabled), and zero Tag_ARM_ISA_use != 0 attributes exist.
fn audit_arm_attributes_hard_float(
    bytes: &[u8],
    shdrs: &[Elf32Shdr],
    label: &str,
) -> Result<(), String> {
    let mut attr_sections = 0usize;
    let mut vfp_args_tag: Option<u32> = None;
    let mut fp_arch_tag: Option<u32> = None;

    for (sec_idx, sh) in shdrs.iter().enumerate() {
        if sh.sh_type != SHT_ARM_ATTRIBUTES {
            continue;
        }
        attr_sections += 1;
        let off = usize::try_from(sh.sh_offset)
            .map_err(|_| format!("{label}: .ARM.attributes section {sec_idx} offset overflow"))?;
        let sz = usize::try_from(sh.sh_size)
            .map_err(|_| format!("{label}: .ARM.attributes section {sec_idx} size overflow"))?;
        let end = off
            .checked_add(sz)
            .ok_or_else(|| format!("{label}: .ARM.attributes section {sec_idx} range overflow"))?;
        let sec = bytes
            .get(off..end)
            .ok_or_else(|| format!("{label}: truncated .ARM.attributes section {sec_idx}"))?;

        if sec.len() < 6 || sec[0] != ARM_ATTR_FORMAT_VERSION_A {
            return Err(format!(
                "{label}: .ARM.attributes section {sec_idx} must begin with format version 'A' (0x41)"
            ));
        }

        let mut pos = 1usize;
        while pos < sec.len() {
            let vendor_len = usize::try_from(read_u32_le(
                sec,
                pos,
                label,
                ".ARM.attributes vendor length",
            )?)
            .map_err(|_| format!("{label}: vendor length overflow"))?;
            if vendor_len < 5 {
                return Err(format!(
                    "{label}: .ARM.attributes vendor subsection length {vendor_len} is smaller than 5 bytes"
                ));
            }
            let vendor_end = pos
                .checked_add(vendor_len)
                .ok_or_else(|| format!("{label}: .ARM.attributes vendor end overflow"))?;
            if vendor_end > sec.len() {
                return Err(format!(
                    "{label}: .ARM.attributes vendor subsection [0x{pos:x}..0x{vendor_end:x}] exceeds section size {}",
                    sec.len()
                ));
            }
            pos += 4;
            let vendor_name =
                read_ntbs_str(sec, &mut pos, vendor_end, label, "vendor subsection name")?;
            if vendor_name != "aeabi" {
                pos = vendor_end;
                continue;
            }

            while pos < vendor_end {
                let sub_start = pos;
                let sub_tag =
                    read_uleb128_u32(sec, &mut pos, vendor_end, label, "sub-subsection tag")?;
                if pos.checked_add(4).map_or(true, |after| after > vendor_end) {
                    return Err(format!(
                        "{label}: truncated .ARM.attributes sub-subsection size header"
                    ));
                }
                let sub_size = usize::try_from(read_u32_le(
                    sec,
                    pos,
                    label,
                    ".ARM.attributes sub-subsection size",
                )?)
                .map_err(|_| format!("{label}: sub-subsection size overflow"))?;
                pos += 4;
                let sub_end = sub_start
                    .checked_add(sub_size)
                    .ok_or_else(|| format!("{label}: sub-subsection end overflow"))?;
                if sub_end < pos || sub_end > vendor_end {
                    return Err(format!(
                        "{label}: invalid .ARM.attributes sub-subsection bounds [0x{sub_start:x}..0x{sub_end:x}]"
                    ));
                }

                if sub_tag != ARM_ATTR_TAG_FILE {
                    pos = sub_end;
                    continue;
                }

                while pos < sub_end {
                    let attr_tag = read_uleb128_u32(
                        sec,
                        &mut pos,
                        sub_end,
                        label,
                        "aeabi file attribute tag",
                    )?;
                    // ARM IHI 0045E section 2.2.5 attribute value encoding rules:
                    // - Tags 4, 5, 65, 67 carry a single NTBS string.
                    // - Tag 32 (Tag_compatibility) carries ULEB128 + NTBS.
                    // - Unknown/higher tags > 32 with odd tag numbers carry NTBS;
                    //   all remaining tags carry a single ULEB128 integer.
                    if matches!(attr_tag, 4 | 5 | 65 | 67) || (attr_tag > 32 && (attr_tag & 1) == 1)
                    {
                        let _ =
                            read_ntbs_str(sec, &mut pos, sub_end, label, "aeabi string attribute")?;
                    } else if attr_tag == 32 {
                        let _ = read_uleb128_u32(
                            sec,
                            &mut pos,
                            sub_end,
                            label,
                            "Tag_compatibility flag",
                        )?;
                        let _ = read_ntbs_str(
                            sec,
                            &mut pos,
                            sub_end,
                            label,
                            "Tag_compatibility vendor",
                        )?;
                    } else {
                        let val = read_uleb128_u32(
                            sec,
                            &mut pos,
                            sub_end,
                            label,
                            "aeabi integer attribute",
                        )?;
                        if attr_tag == ARM_ATTR_TAG_ARM_ISA_USE && val != 0 {
                            return Err(format!(
                                "{label}: Cortex-M4F object enables 32-bit ARM ISA (Tag_ARM_ISA_use == {val}) in .ARM.attributes"
                            ));
                        }
                        if attr_tag == ARM_ATTR_TAG_FP_ARCH {
                            fp_arch_tag = Some(val);
                        } else if attr_tag == ARM_ATTR_TAG_ABI_VFP_ARGS {
                            vfp_args_tag = Some(val);
                        }
                    }
                }
            }
        }
    }

    if attr_sections == 0 {
        return Err(format!(
            "{label}: missing required SHT_ARM_ATTRIBUTES (.ARM.attributes) section for hard-float VFP ABI verification"
        ));
    }
    if fp_arch_tag.unwrap_or(0) == 0 {
        return Err(format!(
            "{label}: missing hardware VFP architecture tag (Tag_FP_arch != 0) in .ARM.attributes (soft-float objects are forbidden on thumbv7em-none-eabihf)"
        ));
    }
    if vfp_args_tag != Some(1) {
        return Err(format!(
            "{label}: missing hard-float VFP register argument tag (Tag_ABI_VFP_args == 1) in .ARM.attributes (found {:?}; -mfloat-abi=soft and -mfloat-abi=softfp objects are forbidden on thumbv7em-none-eabihf)",
            vfp_args_tag
        ));
    }

    Ok(())
}

fn is_forbidden_freestanding_arm_symbol(name: &str) -> bool {
    FORBIDDEN_FREESTANDING_ARM_SYMBOLS.contains(&name)
}

fn is_semihosting_symbol_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("semihost") || lower.starts_with("bowfin_cm4f_qemu")
}

/// Scan every SHF_EXECINSTR SHT_PROGBITS section in an ARM ELF32 object or
/// linked executable to ensure zero Thumb semihosting traps (bkpt 0xab == 0xbeab)
/// appear in production builds, respecting genuine ARM IHI 0044 local $t / $d
/// mapping symbols while forbidding code entrypoints from overlapping $d pools.
fn audit_no_thumb_semihosting_bkpt(
    bytes: &[u8],
    shdrs: &[Elf32Shdr],
    shstr_sh: &Elf32Shdr,
    sym_info: &CollectedSymtabInfo,
    extra_code_addrs: &[u32],
    is_exec: bool,
    label: &str,
) -> Result<(), String> {
    for (sec_idx, sh) in shdrs.iter().enumerate() {
        if (sh.sh_flags & SHF_EXECINSTR) == 0 || sh.sh_type != SHT_PROGBITS || sh.sh_size == 0 {
            continue;
        }
        let sec_name = read_strtab_entry(bytes, shstr_sh, sh.sh_name, label)?;
        if sh.sh_size % 2 != 0 {
            return Err(format!(
                "{label}: executable Thumb section '{sec_name}' has odd byte length {}",
                sh.sh_size
            ));
        }
        let off = usize::try_from(sh.sh_offset)
            .map_err(|_| format!("{label}: executable section '{sec_name}' offset overflow"))?;
        let sz = usize::try_from(sh.sh_size)
            .map_err(|_| format!("{label}: executable section '{sec_name}' size overflow"))?;
        let sec_bytes = bytes
            .get(off..off + sz)
            .ok_or_else(|| format!("{label}: truncated executable section '{sec_name}'"))?;

        let base_addr = if is_exec { sh.sh_addr } else { 0 };
        let mut spans: Vec<(usize, ArmMappingKind)> = Vec::new();
        for &(m_sec, m_addr, kind) in &sym_info.mapping_symbols {
            if m_sec != sec_idx {
                continue;
            }
            if m_addr < base_addr {
                return Err(format!(
                    "{label}: mapping symbol address 0x{m_addr:08x} precedes section '{sec_name}' base 0x{base_addr:08x}"
                ));
            }
            let rel = usize::try_from(m_addr - base_addr)
                .map_err(|_| format!("{label}: mapping symbol relative offset overflow"))?;
            if rel <= sz {
                spans.push((rel, kind));
            }
        }
        spans.sort_by_key(|&(rel, _)| rel);

        let ranges: Vec<(usize, usize, ArmMappingKind)> = if spans.is_empty() {
            vec![(0, sz, ArmMappingKind::Thumb)]
        } else {
            let mut out = Vec::with_capacity(spans.len() + 1);
            if spans[0].0 > 0 {
                out.push((0, spans[0].0, ArmMappingKind::Thumb));
            }
            for i in 0..spans.len() {
                let start = spans[i].0;
                let end = if i + 1 < spans.len() {
                    spans[i + 1].0
                } else {
                    sz
                };
                if start < end {
                    out.push((start, end, spans[i].1));
                }
            }
            out
        };

        // Ensure no STT_FUNC symbol, ELF entry point, or exception vector lands
        // inside a $d literal-pool data range (preventing $d spoofing of code).
        for &(r_start, r_end, r_kind) in &ranges {
            if r_kind != ArmMappingKind::Data {
                continue;
            }
            for &(f_sec, f_addr) in &sym_info.func_entries {
                if f_sec == sec_idx && f_addr >= base_addr {
                    if let Ok(rel) = usize::try_from(f_addr - base_addr) {
                        if rel >= r_start && rel < r_end {
                            return Err(format!(
                                "{label}: STT_FUNC entrypoint 0x{f_addr:08x} overlaps $d data pool in section '{sec_name}'"
                            ));
                        }
                    }
                }
            }
            if is_exec {
                for &code_addr in extra_code_addrs {
                    if code_addr >= base_addr {
                        if let Ok(rel) = usize::try_from(code_addr - base_addr) {
                            if rel >= r_start && rel < r_end {
                                return Err(format!(
                                    "{label}: vector/entry code address 0x{code_addr:08x} overlaps $d data pool in section '{sec_name}'"
                                ));
                            }
                        }
                    }
                }
            }
        }

        // Decode Thumb-16 (2-byte) vs Thumb-32 (4-byte, leading halfword top 5
        // bits 11101, 11110, or 11111) instructions in every Thumb code span.
        for (r_start, r_end, r_kind) in ranges {
            if r_kind != ArmMappingKind::Thumb {
                continue;
            }
            if (r_start % 2 != 0) || (r_end % 2 != 0) {
                return Err(format!(
                    "{label}: unaligned Thumb instruction range [0x{r_start:x}..0x{r_end:x}] in section '{sec_name}'"
                ));
            }
            let mut cursor = r_start;
            while cursor < r_end {
                let hw = u16::from_le_bytes([sec_bytes[cursor], sec_bytes[cursor + 1]]);
                if matches!(hw & 0xF800, 0xE800 | 0xF000 | 0xF800) {
                    if cursor + 4 > r_end {
                        return Err(format!(
                            "{label}: truncated 32-bit Thumb-2 instruction at offset 0x{cursor:x} in section '{sec_name}'"
                        ));
                    }
                    cursor += 4;
                } else {
                    if hw == THUMB_BKPT_SEMIHOST_AB {
                        return Err(format!(
                            "{label}: forbidden ARM semihosting trap instruction bkpt 0xab (0xbeab) in executable section '{sec_name}' at offset 0x{cursor:x}"
                        ));
                    }
                    cursor += 2;
                }
            }
        }
    }
    Ok(())
}

/// Check whether an undefined external symbol in a compiled freestanding ARM
/// Cortex-M4F module object is permitted under the zero-libc BowfinAbiV2
/// contract (bowfin_rt_v2_* hooks or minimal freestanding ARM EABI memory and
/// 64-bit bit-shift helpers).
pub fn is_allowed_freestanding_arm_undefined_symbol(name: &str) -> bool {
    name.starts_with("bowfin_rt_v2_") || ALLOWED_FREESTANDING_ARM_COMPILER_SYMBOLS.contains(&name)
}

fn is_allowed_freestanding_arm_runtime_undefined_symbol(name: &str) -> bool {
    is_allowed_freestanding_arm_undefined_symbol(name)
        || name.starts_with("bowfin_fixed_out_")
        || name == "bowfin_v2_module_meta"
        || ALLOWED_CORTEX_M4F_LINKER_SCRIPT_SYMBOLS.contains(&name)
}

fn audit_arm_elf_object_bytes_with_policy(
    bytes: &[u8],
    allow_runtime_internal_undefs: bool,
    allow_qemu_semihosting: bool,
    label: &str,
) -> Result<ArmElfObjectSummary, String> {
    let hdr = parse_elf32_header(bytes, ET_REL, label)?;
    let _ = (hdr.e_type, hdr.e_machine, hdr.e_version, hdr.e_ehsize);
    let shdrs = parse_elf32_shdrs(bytes, &hdr, label)?;
    let shstr_sh = &shdrs[usize::from(hdr.e_shstrndx)];

    for (idx, sh) in shdrs.iter().enumerate() {
        let sec_name = read_strtab_entry(bytes, shstr_sh, sh.sh_name, label)?;
        if (sh.sh_flags & SHF_ALLOC) != 0
            && (sh.sh_flags & (SHF_WRITE | SHF_EXECINSTR)) == (SHF_WRITE | SHF_EXECINSTR)
        {
            return Err(format!(
                "{label}: W^X violation on allocated section '{sec_name}' (index {idx}, sh_flags 0x{:x})",
                sh.sh_flags
            ));
        }
    }

    audit_arm_attributes_hard_float(bytes, &shdrs, label)?;

    let sym_info = collect_symtab_info(bytes, &shdrs, label)?;
    for sym in sym_info.defined.iter().chain(sym_info.undefined.iter()) {
        if is_forbidden_freestanding_arm_symbol(sym) {
            return Err(format!(
                "{label}: forbidden hosted or software-division ARM ELF symbol '{sym}'"
            ));
        }
        if !allow_qemu_semihosting && is_semihosting_symbol_name(sym) {
            return Err(format!(
                "{label}: forbidden QEMU semihosting symbol '{sym}' in production ARM ELF object"
            ));
        }
    }

    for sym in &sym_info.undefined {
        let ok = if allow_runtime_internal_undefs {
            is_allowed_freestanding_arm_runtime_undefined_symbol(sym)
        } else {
            is_allowed_freestanding_arm_undefined_symbol(sym)
        };
        if !ok {
            return Err(format!(
                "{label}: unauthorized undefined external ARM ELF symbol '{sym}' (only bowfin_rt_v2_* and freestanding ARM EABI memory/shift helpers are permitted)"
            ));
        }
    }

    if !allow_qemu_semihosting {
        audit_no_thumb_semihosting_bkpt(bytes, &shdrs, shstr_sh, &sym_info, &[], false, label)?;
    }

    Ok(ArmElfObjectSummary {
        e_flags: hdr.e_flags,
        section_count: shdrs.len(),
        defined_symbols: sym_info.defined,
        undefined_symbols: sym_info.undefined,
    })
}

/// Audit a compiled relocatable 32-bit ARM EABI5 ELF module object (.o) before
/// invoking the freestanding Cortex-M4F linker.
pub fn audit_arm_elf_object_bytes(
    bytes: &[u8],
    label: &str,
) -> Result<ArmElfObjectSummary, String> {
    audit_arm_elf_object_bytes_with_policy(bytes, false, false, label)
}

/// Audit a compiled freestanding Cortex-M4F C runtime, sensor-demo, startup, or
/// test-only QEMU semihosting object (.o) prior to linker invocation so every
/// object file entering the link satisfies ELF32, EABI5, .ARM.attributes
/// hard-float VFP, SHT_SYMTAB, W^X, and zero-libc/zero-libgcc invariants.
pub(in crate::execution::native_v2) fn audit_arm_elf_runtime_object_bytes(
    bytes: &[u8],
    allow_qemu_semihosting: bool,
    label: &str,
) -> Result<ArmElfObjectSummary, String> {
    audit_arm_elf_object_bytes_with_policy(bytes, true, allow_qemu_semihosting, label)
}

fn is_covered_by_exec_flash_load(phdrs: &[Elf32Phdr], code_addr: u32) -> bool {
    phdrs.iter().any(|ph| {
        if ph.p_type != PT_LOAD || (ph.p_flags & PF_X) == 0 || (ph.p_flags & PF_W) != 0 {
            return false;
        }
        let Some(seg_end) = ph.p_vaddr.checked_add(ph.p_filesz) else {
            return false;
        };
        code_addr >= ph.p_vaddr && code_addr.saturating_add(2) <= seg_end
    })
}

// Verify that a non-empty allocated initialized ELF32 section (SHF_ALLOC set,
// sh_type != SHT_NOBITS, sh_size > 0 — covering .isr_vector, .text, .rodata,
// .ARM.exidx, and writable SRAM .data initializers) is wholly contained inside
// a file-backed PT_LOAD segment across [sh_addr .. sh_addr + sh_size) <=
// [p_vaddr .. p_vaddr + p_filesz) with compatible permissions (PF_W iff
// SHF_WRITE, PF_X when SHF_EXECINSTR) and matching file offset
// p_offset + (sh_addr - p_vaddr) == sh_offset.
fn is_section_backed_by_pt_load(phdrs: &[Elf32Phdr], sh: &Elf32Shdr) -> bool {
    let Some(sec_end_vma) = sh.sh_addr.checked_add(sh.sh_size) else {
        return false;
    };
    let sec_writable = (sh.sh_flags & SHF_WRITE) != 0;
    let sec_executable = (sh.sh_flags & SHF_EXECINSTR) != 0;

    phdrs.iter().any(|ph| {
        if ph.p_type != PT_LOAD || ph.p_filesz == 0 {
            return false;
        }
        let seg_writable = (ph.p_flags & PF_W) != 0;
        let seg_executable = (ph.p_flags & PF_X) != 0;
        if seg_writable != sec_writable {
            return false;
        }
        if sec_executable && !seg_executable {
            return false;
        }
        let Some(seg_file_end_vma) = ph.p_vaddr.checked_add(ph.p_filesz) else {
            return false;
        };
        if ph.p_vaddr > sh.sh_addr || sec_end_vma > seg_file_end_vma {
            return false;
        }
        let vma_delta = sh.sh_addr - ph.p_vaddr;
        ph.p_offset.checked_add(vma_delta) == Some(sh.sh_offset)
    })
}

fn audit_arm_cortex_m4f_elf_bytes_with_policy(
    bytes: &[u8],
    map: &CortexM4fMemoryMap,
    allow_sensor_demo_sram: bool,
    allow_qemu_semihosting: bool,
    label: &str,
) -> Result<ArmCortexM4fElfSummary, String> {
    map.validate()
        .map_err(|reason| format!("{label}: {reason}"))?;
    let flash_end = map.flash_end().expect("validated flash_end");
    let sram_end = map.sram_end().expect("validated sram_end");

    let hdr = parse_elf32_header(bytes, ET_EXEC, label)?;
    if (hdr.e_flags & EF_ARM_ABI_FLOAT_HARD) == 0 {
        return Err(format!(
            "{label}: missing hard-float ABI flag EF_ARM_ABI_FLOAT_HARD (0x00000400) in e_flags 0x{:08x}",
            hdr.e_flags
        ));
    }
    if (hdr.e_flags & EF_ARM_ABI_FLOAT_SOFT) != 0 {
        return Err(format!(
            "{label}: unexpected soft-float ABI flag EF_ARM_ABI_FLOAT_SOFT (0x00000200) in e_flags 0x{:08x}",
            hdr.e_flags
        ));
    }
    if (hdr.e_entry & 1) == 0 {
        return Err(format!(
            "{label}: Cortex-M4F entry point e_entry (0x{:08x}) is missing Thumb bit 0",
            hdr.e_entry
        ));
    }

    let phdrs = parse_elf32_phdrs(bytes, &hdr, label)?;
    let mut load_segment_count = 0usize;
    let mut has_exec_load = false;
    let mut flash_load_bytes = 0u32;
    let mut flash_lma_spans: Vec<(u32, u32, usize)> = Vec::new();

    for (idx, ph) in phdrs.iter().enumerate() {
        if ph.p_type == PT_INTERP || ph.p_type == PT_DYNAMIC {
            return Err(format!(
                "{label}: freestanding Cortex-M4F ELF must not contain dynamic PT_INTERP/PT_DYNAMIC segment (index {idx}, p_type {})",
                ph.p_type
            ));
        }
        if ph.p_type != PT_LOAD {
            continue;
        }
        load_segment_count += 1;
        if ph.p_filesz > ph.p_memsz {
            return Err(format!(
                "{label}: PT_LOAD segment {idx} has p_filesz ({}) > p_memsz ({})",
                ph.p_filesz, ph.p_memsz
            ));
        }
        // Validate file-backed segment slice bounds whenever p_filesz > 0.
        // Zero-initialized NOLOAD (.bss) PT_LOAD segments carry p_filesz == 0
        // and consume zero bytes from the ELF file; GNU ld 2.45+ on 64 KiB
        // MAXPAGESIZE ARM targets assigns page-congruent p_offset values (such
        // as 0x10000) past EOF without padding the on-disk file.
        if ph.p_filesz > 0 {
            let p_off = usize::try_from(ph.p_offset)
                .map_err(|_| format!("{label}: PT_LOAD segment {idx} p_offset overflow"))?;
            let p_fsz = usize::try_from(ph.p_filesz)
                .map_err(|_| format!("{label}: PT_LOAD segment {idx} p_filesz overflow"))?;
            let p_end = p_off
                .checked_add(p_fsz)
                .ok_or_else(|| format!("{label}: PT_LOAD segment {idx} file range overflow"))?;
            if p_end > bytes.len() {
                return Err(format!(
                    "{label}: PT_LOAD segment {idx} [0x{p_off:x}..0x{p_end:x}] exceeds file length {}",
                    bytes.len()
                ));
            }
        }
        if (ph.p_flags & (PF_W | PF_X)) == (PF_W | PF_X) {
            return Err(format!(
                "{label}: W^X violation on PT_LOAD segment {idx} (p_flags 0x{:x} has both PF_W and PF_X)",
                ph.p_flags
            ));
        }
        if ph.p_memsz > 0 {
            let vma_end = ph.p_vaddr.checked_add(ph.p_memsz).ok_or_else(|| {
                format!("{label}: PT_LOAD segment {idx} virtual VMA range overflow")
            })?;
            if (ph.p_flags & PF_W) != 0 {
                if ph.p_vaddr < map.sram_origin || vma_end > sram_end {
                    return Err(format!(
                        "{label}: writable PT_LOAD segment {idx} VMA [0x{:08x}..0x{vma_end:08x}] lies outside Cortex-M4F SRAM [0x{:08x}..0x{sram_end:08x}]",
                        ph.p_vaddr, map.sram_origin
                    ));
                }
            } else if ph.p_vaddr < map.flash_origin || vma_end > flash_end {
                return Err(format!(
                    "{label}: read-only/executable PT_LOAD segment {idx} VMA [0x{:08x}..0x{vma_end:08x}] lies outside configured Cortex-M4F Flash [0x{:08x}..0x{flash_end:08x}]",
                    ph.p_vaddr, map.flash_origin
                ));
            }
        }
        if (ph.p_flags & PF_X) != 0 && ph.p_memsz > 0 {
            has_exec_load = true;
        }
        if ph.p_filesz > 0 {
            let lma_end = ph.p_paddr.checked_add(ph.p_filesz).ok_or_else(|| {
                format!("{label}: PT_LOAD segment {idx} physical LMA range overflow")
            })?;
            if ph.p_paddr < map.flash_origin || lma_end > flash_end {
                return Err(format!(
                    "{label}: PT_LOAD segment {idx} Flash LMA [0x{:08x}..0x{lma_end:08x}] lies outside configured Cortex-M4F Flash [0x{:08x}..0x{flash_end:08x}]",
                    ph.p_paddr, map.flash_origin
                ));
            }
            flash_lma_spans.push((ph.p_paddr, lma_end, idx));
            flash_load_bytes = flash_load_bytes
                .checked_add(ph.p_filesz)
                .ok_or_else(|| format!("{label}: Flash load byte count overflow"))?;
        }
    }

    if !has_exec_load {
        return Err(format!(
            "{label}: missing executable PT_LOAD segment in Cortex-M4F ELF"
        ));
    }
    flash_lma_spans.sort_by_key(|&(start, end, _)| (start, end));
    for pair in flash_lma_spans.windows(2) {
        let (prev_start, prev_end, prev_idx) = pair[0];
        let (next_start, next_end, next_idx) = pair[1];
        if prev_end > next_start {
            return Err(format!(
                "{label}: PT_LOAD segments {prev_idx} [0x{prev_start:08x}..0x{prev_end:08x}) and {next_idx} [0x{next_start:08x}..0x{next_end:08x}) overlap in physical Flash LMA"
            ));
        }
    }
    if flash_load_bytes > map.flash_size {
        return Err(format!(
            "{label}: Flash load footprint ({flash_load_bytes} bytes) exceeds configured Cortex-M4F Flash ceiling ({} bytes)",
            map.flash_size
        ));
    }

    let shdrs = parse_elf32_shdrs(bytes, &hdr, label)?;
    let shstr_sh = &shdrs[usize::from(hdr.e_shstrndx)];

    let mut isr_vector_sh: Option<Elf32Shdr> = None;
    let mut text_sh: Option<Elf32Shdr> = None;
    let mut data_bytes = 0u32;
    let mut bss_bytes = 0u32;
    let mut sram_static_bytes = 0u32;

    for (idx, sh) in shdrs.iter().enumerate() {
        let sec_name = read_strtab_entry(bytes, shstr_sh, sh.sh_name, label)?;
        if (sh.sh_flags & SHF_ALLOC) == 0 {
            continue;
        }
        if (sh.sh_flags & (SHF_WRITE | SHF_EXECINSTR)) == (SHF_WRITE | SHF_EXECINSTR) {
            return Err(format!(
                "{label}: W^X violation on allocated section '{sec_name}' (index {idx}, sh_flags 0x{:x})",
                sh.sh_flags
            ));
        }

        if sec_name == ".isr_vector" {
            if isr_vector_sh.is_some() {
                return Err(format!("{label}: duplicate .isr_vector section"));
            }
            isr_vector_sh = Some(*sh);
        } else if sec_name == ".text" {
            if text_sh.is_some() {
                return Err(format!("{label}: duplicate .text section"));
            }
            text_sh = Some(*sh);
        }

        if (sh.sh_flags & SHF_WRITE) != 0 {
            let vma_end = sh.sh_addr.checked_add(sh.sh_size).ok_or_else(|| {
                format!("{label}: writable section '{sec_name}' VMA range overflow")
            })?;
            if sh.sh_addr < map.sram_origin || vma_end > sram_end {
                return Err(format!(
                    "{label}: writable allocated section '{sec_name}' [0x{:08x}..0x{vma_end:08x}] lies outside Cortex-M4F SRAM [0x{:08x}..0x{sram_end:08x}]",
                    sh.sh_addr, map.sram_origin
                ));
            }
            sram_static_bytes = sram_static_bytes
                .checked_add(sh.sh_size)
                .ok_or_else(|| format!("{label}: static SRAM byte count overflow"))?;
            if sh.sh_type == SHT_NOBITS {
                bss_bytes = bss_bytes
                    .checked_add(sh.sh_size)
                    .ok_or_else(|| format!("{label}: .bss byte count overflow"))?;
            } else {
                data_bytes = data_bytes
                    .checked_add(sh.sh_size)
                    .ok_or_else(|| format!("{label}: .data byte count overflow"))?;
            }
        } else {
            let vma_end = sh.sh_addr.checked_add(sh.sh_size).ok_or_else(|| {
                format!("{label}: read-only allocated section '{sec_name}' VMA range overflow")
            })?;
            if sh.sh_addr < map.flash_origin || vma_end > flash_end {
                return Err(format!(
                    "{label}: read-only allocated section '{sec_name}' [0x{:08x}..0x{vma_end:08x}] lies outside configured Cortex-M4F Flash [0x{:08x}..0x{flash_end:08x}]",
                    sh.sh_addr, map.flash_origin
                ));
            }
        }

        // Ensure every non-empty allocated initialized section (such as
        // .isr_vector, .text, .rodata / bowfin_v2_module_meta, .ARM.exidx, and
        // writable SRAM .data initializers) is completely backed by a
        // file-resident PT_LOAD segment so flat .bin and .uf2 extraction can
        // never silently truncate initialized image sections.
        if sh.sh_type != SHT_NOBITS && sh.sh_size > 0 && !is_section_backed_by_pt_load(&phdrs, sh) {
            let vma_end = sh.sh_addr.saturating_add(sh.sh_size);
            return Err(format!(
                "{label}: allocated initialized section '{sec_name}' (index {idx}, VMA [0x{:08x}..0x{vma_end:08x}], file offset 0x{:x}, sh_flags 0x{:x}) is not completely backed by a compatible file-resident PT_LOAD segment",
                sh.sh_addr, sh.sh_offset, sh.sh_flags
            ));
        }
    }

    let isr =
        isr_vector_sh.ok_or_else(|| format!("{label}: missing Cortex-M4 .isr_vector section"))?;
    if isr.sh_type != SHT_PROGBITS || (isr.sh_flags & SHF_WRITE) != 0 {
        return Err(format!(
            "{label}: .isr_vector must be read-only SHT_PROGBITS (sh_type {}, sh_flags 0x{:x})",
            isr.sh_type, isr.sh_flags
        ));
    }
    if isr.sh_addr != map.flash_origin {
        return Err(format!(
            "{label}: .isr_vector must reside at configured Flash origin 0x{:08x}, found 0x{:08x}",
            map.flash_origin, isr.sh_addr
        ));
    }
    if isr.sh_size < MIN_VECTOR_TABLE_BYTES || isr.sh_size % 4 != 0 {
        return Err(format!(
            "{label}: .isr_vector size ({} bytes) must be a 4-byte-aligned table of at least 16 architectural vectors ({MIN_VECTOR_TABLE_BYTES} bytes)",
            isr.sh_size
        ));
    }
    if isr.sh_size > MAX_CORTEX_M4F_VECTOR_TABLE_BYTES {
        return Err(format!(
            "{label}: .isr_vector size ({} bytes, {} vectors) exceeds Cortex-M4 ceiling of 256 vectors ({MAX_CORTEX_M4F_VECTOR_TABLE_BYTES} bytes)",
            isr.sh_size,
            isr.sh_size / 4
        ));
    }
    // ARMv7-M Architecture Reference Manual (DDI 0403E.e section B3.2.5 VTOR):
    // hardware indexes exception vectors by bitwise ORing (ExceptionNumber << 2)
    // into SCB->VTOR TBLOFF rather than adding, requiring .isr_vector base
    // alignment to max(128, next_power_of_two(sh_size)).
    let required_vtor_align = isr
        .sh_size
        .checked_next_power_of_two()
        .unwrap_or(MAX_CORTEX_M4F_VECTOR_TABLE_BYTES)
        .max(CORTEX_M4F_VECTOR_TABLE_ALIGN_BYTES);
    if (isr.sh_addr & (required_vtor_align - 1)) != 0 {
        return Err(format!(
            "{label}: .isr_vector base 0x{:08x} for {}-byte ({}-entry) vector table violates ARMv7-M VTOR TBLOFF natural alignment ({required_vtor_align}-byte alignment required)",
            isr.sh_addr,
            isr.sh_size,
            isr.sh_size / 4
        ));
    }

    let text = text_sh.ok_or_else(|| format!("{label}: missing Cortex-M4 .text section"))?;
    if text.sh_type != SHT_PROGBITS
        || (text.sh_flags & SHF_EXECINSTR) == 0
        || (text.sh_flags & SHF_WRITE) != 0
        || text.sh_size < 4
    {
        return Err(format!(
            "{label}: .text section has invalid flags/size (sh_type {}, sh_flags 0x{:x}, sh_size {})",
            text.sh_type, text.sh_flags, text.sh_size
        ));
    }
    let text_end = text
        .sh_addr
        .checked_add(text.sh_size)
        .ok_or_else(|| format!("{label}: .text address range overflow"))?;
    if text.sh_addr < map.flash_origin || text_end > flash_end {
        return Err(format!(
            "{label}: .text [0x{:08x}..0x{text_end:08x}] lies outside configured Cortex-M4F Flash [0x{:08x}..0x{flash_end:08x}]",
            text.sh_addr, map.flash_origin
        ));
    }

    let isr_off = usize::try_from(isr.sh_offset)
        .map_err(|_| format!("{label}: .isr_vector file offset overflow"))?;
    let initial_sp = read_u32_le(bytes, isr_off, label, ".isr_vector[0] initial_sp")?;
    let reset_vector = read_u32_le(bytes, isr_off + 4, label, ".isr_vector[1] reset_vector")?;

    if (initial_sp & 7) != 0 {
        return Err(format!(
            "{label}: Cortex-M4 vector Word 0 initial SP (0x{initial_sp:08x}) is not 8-byte AAPCS aligned"
        ));
    }
    if initial_sp <= map.sram_origin || initial_sp > sram_end {
        return Err(format!(
            "{label}: Cortex-M4 vector Word 0 initial SP (0x{initial_sp:08x}) lies outside SRAM (0x{:08x}..=0x{sram_end:08x}]",
            map.sram_origin
        ));
    }

    if (reset_vector & 1) == 0 {
        return Err(format!(
            "{label}: Cortex-M4 vector Word 1 Reset handler (0x{reset_vector:08x}) is missing Thumb bit 0"
        ));
    }
    let reset_addr = reset_vector & !1;
    if reset_addr < text.sh_addr || reset_addr.saturating_add(2) > text_end {
        return Err(format!(
            "{label}: Cortex-M4 Reset handler address 0x{reset_addr:08x} lies outside .text [0x{:08x}..0x{text_end:08x})",
            text.sh_addr
        ));
    }
    if (hdr.e_entry & !1) != reset_addr {
        return Err(format!(
            "{label}: ELF e_entry (0x{:08x}) does not match .isr_vector Word 1 Reset vector (0x{reset_vector:08x})",
            hdr.e_entry
        ));
    }

    // Verify segment-to-section correspondence so neither .isr_vector nor any
    // architectural fault/exception vector can reside outside Flash PT_LOAD segments.
    let isr_end_vma = isr
        .sh_addr
        .checked_add(isr.sh_size)
        .ok_or_else(|| format!("{label}: .isr_vector VMA range overflow"))?;
    let isr_covered_by_load = phdrs.iter().any(|ph| {
        if ph.p_type != PT_LOAD || (ph.p_flags & PF_W) != 0 {
            return false;
        }
        let Some(seg_end) = ph.p_vaddr.checked_add(ph.p_filesz) else {
            return false;
        };
        if ph.p_vaddr > isr.sh_addr || isr_end_vma > seg_end {
            return false;
        }
        let vma_delta = isr.sh_addr - ph.p_vaddr;
        ph.p_offset.checked_add(vma_delta) == Some(isr.sh_offset)
    });
    if !isr_covered_by_load {
        return Err(format!(
            "{label}: .isr_vector section [0x{:08x}..0x{isr_end_vma:08x}] is not backed by a read-only Flash PT_LOAD segment at matching file offset 0x{:x}",
            isr.sh_addr, isr.sh_offset
        ));
    }

    if !is_covered_by_exec_flash_load(&phdrs, reset_addr) {
        return Err(format!(
            "{label}: Reset handler address 0x{reset_addr:08x} is not covered by an executable Flash PT_LOAD segment"
        ));
    }

    // Validate all remaining architectural ARMv7-M core exception vectors
    // [2..=15] plus any optional peripheral IRQ vectors [16..total_vectors):
    // - Reserved ARMv7-M core words 7..=10 and 13 must equal 0.
    // - Active architectural fault/system slots (2: NMI, 3: HardFault,
    //   4: MemManage, 5: BusFault, 6: UsageFault, 11: SVCall, 12: DebugMon,
    //   14: PendSV, 15: SysTick) must be non-zero, carry Thumb bit 0 == 1, and
    //   resolve within executable Flash .text and an executable PT_LOAD segment.
    // - Optional peripheral IRQ entries (>= 16) must either equal 0 or satisfy
    //   the same Thumb bit 0 + executable Flash .text bounds.
    let total_vectors =
        usize::try_from(isr.sh_size / 4).map_err(|_| format!("{label}: vector count overflow"))?;
    let mut verified_code_addrs = vec![reset_addr];
    for word_idx in 2..total_vectors {
        let vec_val = read_u32_le(
            bytes,
            isr_off + word_idx * 4,
            label,
            ".isr_vector exception entry",
        )?;
        let is_reserved_core_slot = matches!(word_idx, 7..=10 | 13);
        if is_reserved_core_slot {
            if vec_val != 0 {
                return Err(format!(
                    "{label}: reserved Cortex-M4 .isr_vector Word {word_idx} must be 0, found 0x{vec_val:08x}"
                ));
            }
            continue;
        }
        if vec_val == 0 {
            if word_idx <= 15 {
                return Err(format!(
                    "{label}: active architectural Cortex-M4 exception vector Word {word_idx} must not be null (0)"
                ));
            }
            continue;
        }
        if (vec_val & 1) == 0 {
            return Err(format!(
                "{label}: Cortex-M4 exception vector Word {word_idx} (0x{vec_val:08x}) is missing Thumb bit 0"
            ));
        }
        let handler_addr = vec_val & !1;
        if handler_addr < text.sh_addr || handler_addr.saturating_add(2) > text_end {
            return Err(format!(
                "{label}: Cortex-M4 exception vector Word {word_idx} target 0x{handler_addr:08x} lies outside .text [0x{:08x}..0x{text_end:08x})",
                text.sh_addr
            ));
        }
        if !is_covered_by_exec_flash_load(&phdrs, handler_addr) {
            return Err(format!(
                "{label}: Cortex-M4 exception vector Word {word_idx} target 0x{handler_addr:08x} is not covered by an executable Flash PT_LOAD segment"
            ));
        }
        verified_code_addrs.push(handler_addr);
    }

    let available_static_sram = map.sram_size - MIN_CORTEX_M4F_STACK_RESERVE_BYTES;
    let policy_sram_ceiling = match (allow_qemu_semihosting, allow_sensor_demo_sram) {
        (false, false) => MAX_CORTEX_M4F_NORMAL_SRAM_BYTES,
        (false, true) => MAX_CORTEX_M4F_SENSOR_DEMO_SRAM_BYTES,
        (true, false) => MAX_CORTEX_M4F_QEMU_SEMIHOST_NORMAL_SRAM_BYTES,
        (true, true) => available_static_sram,
    };
    let max_sram_allowed = policy_sram_ceiling.min(available_static_sram);
    if sram_static_bytes > max_sram_allowed {
        return Err(format!(
            "{label}: static SRAM footprint (.data + .bss = {sram_static_bytes} bytes) exceeds Cortex-M4F ceiling ({max_sram_allowed} bytes)"
        ));
    }

    let min_sp_floor = map
        .sram_origin
        .checked_add(sram_static_bytes)
        .and_then(|v| v.checked_add(MIN_CORTEX_M4F_STACK_RESERVE_BYTES))
        .ok_or_else(|| format!("{label}: SRAM stack-floor calculation overflow"))?;
    if initial_sp < min_sp_floor {
        return Err(format!(
            "{label}: initial SP 0x{initial_sp:08x} leaves fewer than {MIN_CORTEX_M4F_STACK_RESERVE_BYTES} bytes of stack above static SRAM ({sram_static_bytes} bytes)"
        ));
    }

    let sym_info = collect_symtab_info(bytes, &shdrs, label)?;
    if !sym_info.undefined.is_empty() {
        let first_undef = sym_info
            .undefined
            .iter()
            .next()
            .cloned()
            .unwrap_or_default();
        return Err(format!(
            "{label}: linked freestanding Cortex-M4F executable contains unresolved symbol '{first_undef}'"
        ));
    }
    for required_sym in ["Reset_Handler", "bowfin_v2_module_meta"] {
        if !sym_info.defined.contains(required_sym) {
            return Err(format!(
                "{label}: linked Cortex-M4F executable SHT_SYMTAB is missing required symbol '{required_sym}'"
            ));
        }
    }
    for sym in &sym_info.defined {
        if is_forbidden_freestanding_arm_symbol(sym) {
            return Err(format!(
                "{label}: linked freestanding Cortex-M4F executable defines forbidden hosted or software-division symbol '{sym}'"
            ));
        }
        if !allow_qemu_semihosting && is_semihosting_symbol_name(sym) {
            return Err(format!(
                "{label}: production freestanding Cortex-M4F executable must not contain QEMU semihosting symbol '{sym}'"
            ));
        }
    }
    if !allow_sensor_demo_sram && sym_info.defined.contains("bowfin_host_custody_session") {
        return Err(format!(
            "{label}: normal non-sensor-demo Cortex-M4F executable must not link bowfin_host_custody_session"
        ));
    }

    if !allow_qemu_semihosting {
        audit_no_thumb_semihosting_bkpt(
            bytes,
            &shdrs,
            shstr_sh,
            &sym_info,
            &verified_code_addrs,
            true,
            label,
        )?;
    }

    Ok(ArmCortexM4fElfSummary {
        e_flags: hdr.e_flags,
        entry_point: hdr.e_entry,
        initial_sp,
        reset_vector,
        load_segment_count,
        flash_load_bytes,
        text_bytes: text.sh_size,
        data_bytes,
        bss_bytes,
        sram_static_bytes,
    })
}

/// Audit a linked production freestanding ARM Cortex-M4F executable (.elf)
/// against the default unoffset Cortex-M4F memory map (512 KiB Flash at
/// 0x0000_0000, 192 KiB SRAM at 0x2000_0000).
pub fn audit_arm_cortex_m4f_elf_bytes(
    bytes: &[u8],
    allow_sensor_demo_sram: bool,
    label: &str,
) -> Result<ArmCortexM4fElfSummary, String> {
    audit_arm_cortex_m4f_elf_bytes_with_map(
        bytes,
        &CortexM4fMemoryMap::DEFAULT,
        allow_sensor_demo_sram,
        label,
    )
}

/// Audit a linked production freestanding ARM Cortex-M4F executable (.elf)
/// against an explicit board-agnostic [CortexM4fMemoryMap], enforcing exact
/// .isr_vector placement at map.flash_origin, bootloader region exclusion below
/// map.flash_origin, Flash/SRAM bounds, strict W^X, all 16 architectural
/// Cortex-M4 vector-table entries, mandatory SHT_SYMTAB hygiene, zero
/// semihosting symbols or bkpt 0xab traps, and bounded SRAM footprint
/// invariants before materializing any output artifact.
pub fn audit_arm_cortex_m4f_elf_bytes_with_map(
    bytes: &[u8],
    map: &CortexM4fMemoryMap,
    allow_sensor_demo_sram: bool,
    label: &str,
) -> Result<ArmCortexM4fElfSummary, String> {
    audit_arm_cortex_m4f_elf_bytes_with_policy(bytes, map, allow_sensor_demo_sram, false, label)
}

/// Internal and Layer-A integration-test audit entrypoint for Cortex-M4F ELF32
/// images linked with the test-only QEMU semihosting shim
/// (bowfin_cm4f_qemu_semihost.c) under the default Cortex-M4F memory map.
#[doc(hidden)]
pub fn audit_arm_cortex_m4f_qemu_semihosting_elf_bytes(
    bytes: &[u8],
    allow_sensor_demo_sram: bool,
    label: &str,
) -> Result<ArmCortexM4fElfSummary, String> {
    audit_arm_cortex_m4f_qemu_semihosting_elf_bytes_with_map(
        bytes,
        &CortexM4fMemoryMap::DEFAULT,
        allow_sensor_demo_sram,
        label,
    )
}

/// Internal and Layer-A integration-test audit entrypoint for Cortex-M4F ELF32
/// images linked with the test-only QEMU semihosting shim against an explicit
/// [CortexM4fMemoryMap].
#[doc(hidden)]
pub fn audit_arm_cortex_m4f_qemu_semihosting_elf_bytes_with_map(
    bytes: &[u8],
    map: &CortexM4fMemoryMap,
    allow_sensor_demo_sram: bool,
    label: &str,
) -> Result<ArmCortexM4fElfSummary, String> {
    audit_arm_cortex_m4f_elf_bytes_with_policy(bytes, map, allow_sensor_demo_sram, true, label)
}

#[cfg(test)]
pub(in crate::execution) mod tests {
    use super::{
        audit_arm_cortex_m4f_elf_bytes, audit_arm_cortex_m4f_elf_bytes_with_map,
        audit_arm_cortex_m4f_qemu_semihosting_elf_bytes, audit_arm_elf_object_bytes,
        audit_arm_elf_runtime_object_bytes, CortexM4fMemoryMap, ARM_ATTR_FORMAT_VERSION_A,
        ARM_ATTR_TAG_ABI_VFP_ARGS, ARM_ATTR_TAG_FILE, ARM_ATTR_TAG_FP_ARCH, CORTEX_M4F_SRAM_END,
        CORTEX_M4F_SRAM_ORIGIN, CORTEX_M4F_SRAM_SIZE_BYTES, EF_ARM_ABI_FLOAT_HARD,
        EF_ARM_ABI_FLOAT_SOFT, EF_ARM_EABI_VER5, ELF32_EHDR_SIZE, ELF32_PHDR_SIZE, ELF32_SHDR_SIZE,
        ELF32_SYM_SIZE, ELFCLASS32, ELFDATA2LSB, EM_ARM, ET_EXEC, ET_REL, EV_CURRENT,
        MAX_CORTEX_M4F_NORMAL_SRAM_BYTES, PF_W, PF_X, PT_INTERP, PT_LOAD, SHF_ALLOC, SHF_EXECINSTR,
        SHF_WRITE, SHN_UNDEF, SHT_ARM_ATTRIBUTES, SHT_NOBITS, SHT_PROGBITS, SHT_STRTAB, SHT_SYMTAB,
    };

    const PF_R: u32 = 0x4;

    fn push_u16(buf: &mut Vec<u8>, v: u16) {
        buf.extend_from_slice(&v.to_le_bytes());
    }

    fn push_u32(buf: &mut Vec<u8>, v: u32) {
        buf.extend_from_slice(&v.to_le_bytes());
    }

    fn append_strtab(strings: &[&str]) -> (Vec<u8>, Vec<u32>) {
        let mut tab = vec![0u8];
        let mut offsets = Vec::with_capacity(strings.len());
        for s in strings {
            let off = u32::try_from(tab.len()).expect("strtab offset u32");
            offsets.push(off);
            tab.extend_from_slice(s.as_bytes());
            tab.push(0);
        }
        (tab, offsets)
    }

    /// Encode a synthetic ARM EABI .ARM.attributes section payload carrying
    /// vendor "aeabi", Tag_File (1), Tag_CPU_arch = 13 (v7E-M),
    /// Tag_CPU_arch_profile = 'M' (0x4D), Tag_THUMB_ISA_use = 2 (Thumb-2), and
    /// configurable Tag_FP_arch and optional Tag_ABI_VFP_args values.
    pub(in crate::execution) fn build_synthetic_arm_attributes(
        fp_arch: Option<u8>,
        vfp_args: Option<u8>,
    ) -> Vec<u8> {
        let mut file_attrs = vec![
            0x05, b'7', b'E', b'-', b'M', 0x00, // Tag_CPU_name: "7E-M"
            0x06, 0x0D, // Tag_CPU_arch: v7E-M (13)
            0x07, 0x4D, // Tag_CPU_arch_profile: 'M'
            0x09, 0x02, // Tag_THUMB_ISA_use: Thumb-2
        ];
        if let Some(fp) = fp_arch {
            file_attrs.push(u8::try_from(ARM_ATTR_TAG_FP_ARCH).unwrap());
            file_attrs.push(fp);
        }
        if let Some(vfp) = vfp_args {
            file_attrs.push(u8::try_from(ARM_ATTR_TAG_ABI_VFP_ARGS).unwrap());
            file_attrs.push(vfp);
        }

        let sub_len = u32::try_from(1 + 4 + file_attrs.len()).unwrap();
        let vendor_name = b"aeabi\0";
        let vendor_len =
            u32::try_from(4 + vendor_name.len() + usize::try_from(sub_len).unwrap()).unwrap();

        let mut sec = Vec::new();
        sec.push(ARM_ATTR_FORMAT_VERSION_A);
        push_u32(&mut sec, vendor_len);
        sec.extend_from_slice(vendor_name);
        sec.push(u8::try_from(ARM_ATTR_TAG_FILE).unwrap());
        push_u32(&mut sec, sub_len);
        sec.extend_from_slice(&file_attrs);
        sec
    }

    /// Build a synthetic 32-bit ARM EABI5 relocatable ELF object (.o) with
    /// customizable .text machine bytes, optional .ARM.attributes payload, and
    /// optional SHT_SYMTAB inclusion for positive and fail-closed tests.
    pub(in crate::execution) fn build_synthetic_arm_elf_object_custom(
        e_flags: u32,
        text_sh_flags: u32,
        text_payload: &[u8],
        symbols: &[(&str, bool)],
        arm_attributes: Option<&[u8]>,
        include_symtab: bool,
    ) -> Vec<u8> {
        let mut sec_names = vec![".text"];
        if include_symtab {
            sec_names.push(".symtab");
            sec_names.push(".strtab");
        }
        if arm_attributes.is_some() {
            sec_names.push(".ARM.attributes");
        }
        sec_names.push(".shstrtab");

        let (shstrtab, sh_name_offs) = append_strtab(&sec_names);
        let sym_names: Vec<&str> = symbols.iter().map(|(n, _)| *n).collect();
        let (strtab, sym_name_offs) = append_strtab(&sym_names);

        let mut symtab = vec![0u8; ELF32_SYM_SIZE];
        for ((_, is_defined), &name_off) in symbols.iter().zip(sym_name_offs.iter()) {
            push_u32(&mut symtab, name_off);
            push_u32(&mut symtab, if *is_defined { 1 } else { 0 });
            push_u32(&mut symtab, 4);
            symtab.push(0x12); // STB_GLOBAL << 4 | STT_FUNC
            symtab.push(0);
            push_u16(&mut symtab, if *is_defined { 1 } else { SHN_UNDEF });
        }

        let mut cursor = ELF32_EHDR_SIZE;
        let text_off = cursor;
        cursor += text_payload.len();

        let (symtab_off, strtab_off) = if include_symtab {
            let s_off = cursor;
            cursor += symtab.len();
            let st_off = cursor;
            cursor += strtab.len();
            (s_off, st_off)
        } else {
            (0, 0)
        };

        let attr_off = if let Some(attr) = arm_attributes {
            let a_off = cursor;
            cursor += attr.len();
            a_off
        } else {
            0
        };

        let shstrtab_off = cursor;
        cursor += shstrtab.len();
        let shoff = cursor;

        let total_shdrs = u16::try_from(1 + sec_names.len()).unwrap();
        let shstrndx = total_shdrs - 1;

        let mut out = Vec::new();
        out.extend_from_slice(&[0x7F, b'E', b'L', b'F', ELFCLASS32, ELFDATA2LSB, EV_CURRENT]);
        out.extend_from_slice(&[0u8; 9]);
        push_u16(&mut out, ET_REL);
        push_u16(&mut out, EM_ARM);
        push_u32(&mut out, u32::from(EV_CURRENT));
        push_u32(&mut out, 0);
        push_u32(&mut out, 0);
        push_u32(&mut out, u32::try_from(shoff).unwrap());
        push_u32(&mut out, e_flags);
        push_u16(&mut out, u16::try_from(ELF32_EHDR_SIZE).unwrap());
        push_u16(&mut out, 0);
        push_u16(&mut out, 0);
        push_u16(&mut out, u16::try_from(ELF32_SHDR_SIZE).unwrap());
        push_u16(&mut out, total_shdrs);
        push_u16(&mut out, shstrndx);
        assert_eq!(out.len(), ELF32_EHDR_SIZE);

        out.extend_from_slice(text_payload);
        if include_symtab {
            out.extend_from_slice(&symtab);
            out.extend_from_slice(&strtab);
        }
        if let Some(attr) = arm_attributes {
            out.extend_from_slice(attr);
        }
        out.extend_from_slice(&shstrtab);
        assert_eq!(out.len(), shoff);

        let push_shdr = |buf: &mut Vec<u8>,
                         name: u32,
                         ty: u32,
                         flags: u32,
                         addr: u32,
                         off: usize,
                         sz: usize,
                         link: u32,
                         entsize: u32| {
            push_u32(buf, name);
            push_u32(buf, ty);
            push_u32(buf, flags);
            push_u32(buf, addr);
            push_u32(buf, u32::try_from(off).unwrap());
            push_u32(buf, u32::try_from(sz).unwrap());
            push_u32(buf, link);
            push_u32(buf, 0);
            push_u32(buf, 4);
            push_u32(buf, entsize);
        };

        out.extend_from_slice(&[0u8; ELF32_SHDR_SIZE]);
        let mut name_idx = 0usize;
        // 1: .text
        push_shdr(
            &mut out,
            sh_name_offs[name_idx],
            SHT_PROGBITS,
            text_sh_flags,
            0,
            text_off,
            text_payload.len(),
            0,
            0,
        );
        name_idx += 1;

        if include_symtab {
            // 2: .symtab (links to 3: .strtab)
            push_shdr(
                &mut out,
                sh_name_offs[name_idx],
                SHT_SYMTAB,
                0,
                0,
                symtab_off,
                symtab.len(),
                3,
                u32::try_from(ELF32_SYM_SIZE).unwrap(),
            );
            name_idx += 1;
            // 3: .strtab
            push_shdr(
                &mut out,
                sh_name_offs[name_idx],
                SHT_STRTAB,
                0,
                0,
                strtab_off,
                strtab.len(),
                0,
                0,
            );
            name_idx += 1;
        }

        if let Some(attr) = arm_attributes {
            push_shdr(
                &mut out,
                sh_name_offs[name_idx],
                SHT_ARM_ATTRIBUTES,
                0,
                0,
                attr_off,
                attr.len(),
                0,
                0,
            );
            name_idx += 1;
        }

        // Final section: .shstrtab
        push_shdr(
            &mut out,
            sh_name_offs[name_idx],
            SHT_STRTAB,
            0,
            0,
            shstrtab_off,
            shstrtab.len(),
            0,
            0,
        );

        out
    }

    /// Build a compliant hard-float (VFPv4-SP-D16, Tag_ABI_VFP_args == 1)
    /// synthetic 32-bit ARM EABI5 relocatable ELF object (.o) for unit and
    /// driver tests. Each symbol tuple is (name, defined).
    pub(in crate::execution) fn build_synthetic_arm_elf_object(
        e_flags: u32,
        text_sh_flags: u32,
        symbols: &[(&str, bool)],
    ) -> Vec<u8> {
        let hard_attrs = build_synthetic_arm_attributes(Some(6), Some(1));
        let text_payload: [u8; 4] = [0x70, 0x47, 0x00, 0xBF]; // bx lr; nop (Thumb)
        build_synthetic_arm_elf_object_custom(
            e_flags,
            text_sh_flags,
            &text_payload,
            symbols,
            Some(&hard_attrs),
            true,
        )
    }

    /// Build compliant ARMv7-M architectural exception vector words [2..=15]
    /// anchored relative to flash_base: active slots (2..=6, 11, 12, 14, 15)
    /// resolve to Thumb handler flash_base + 0x45 inside .text and reserved
    /// slots (7..=10, 13) equal 0.
    pub(in crate::execution) const fn compliant_exception_vectors_at(flash_base: u32) -> [u32; 14] {
        let handler = flash_base + 0x0000_0045;
        [
            handler, //  2: NMI
            handler, //  3: HardFault
            handler, //  4: MemManage
            handler, //  5: BusFault
            handler, //  6: UsageFault
            0,       //  7: Reserved
            0,       //  8: Reserved
            0,       //  9: Reserved
            0,       // 10: Reserved
            handler, // 11: SVCall
            handler, // 12: DebugMon
            0,       // 13: Reserved
            handler, // 14: PendSV
            handler, // 15: SysTick
        ]
    }

    /// Default compliant ARMv7-M architectural exception vector words [2..=15]
    /// at unoffset Flash base 0x0000_0000.
    pub(in crate::execution) const DEFAULT_COMPLIANT_EXCEPTION_VECTORS: [u32; 14] =
        compliant_exception_vectors_at(0x0000_0000);

    /// Configuration parameters for synthesizing a linked Cortex-M4F ELF32
    /// executable in unit and driver tests (concrete struct per TC-001).
    pub(in crate::execution) struct SyntheticCortexM4fElfSpec<'a> {
        pub flash_base: u32,
        pub sram_base: u32,
        pub e_flags: u32,
        pub e_entry: u32,
        pub initial_sp: u32,
        pub reset_vector: u32,
        pub exception_vectors: [u32; 14],
        pub extra_irq_vectors: &'a [u32],
        pub flash_p_flags: u32,
        pub sram_p_flags: u32,
        pub include_pt_interp: bool,
        pub include_symtab: bool,
        pub rodata_bytes: &'a [u8],
        pub data_bytes: &'a [u8],
        pub data_lma_override: Option<u32>,
        pub bss_size: u32,
        pub text_bytes: &'a [u8],
        pub defined_symbols: &'a [&'a str],
    }

    impl<'a> SyntheticCortexM4fElfSpec<'a> {
        pub(in crate::execution) fn compliant_default() -> Self {
            Self::compliant_at_map(&CortexM4fMemoryMap::DEFAULT)
        }

        pub(in crate::execution) fn compliant_at_map(map: &CortexM4fMemoryMap) -> Self {
            let reset = map.flash_origin + 0x0000_0041;
            let sp = map.sram_end().expect("valid sram_end");
            Self {
                flash_base: map.flash_origin,
                sram_base: map.sram_origin,
                e_flags: EF_ARM_EABI_VER5 | EF_ARM_ABI_FLOAT_HARD,
                e_entry: reset,
                initial_sp: sp,
                reset_vector: reset,
                exception_vectors: compliant_exception_vectors_at(map.flash_origin),
                extra_irq_vectors: &[],
                flash_p_flags: PF_R | PF_X,
                sram_p_flags: PF_R | PF_W,
                include_pt_interp: false,
                include_symtab: true,
                rodata_bytes: &[],
                data_bytes: &[],
                data_lma_override: None,
                bss_size: 16,
                text_bytes: &[0x70, 0x47, 0x00, 0xBF, 0x30, 0xBF, 0xFE, 0xE7],
                defined_symbols: &["Reset_Handler", "bowfin_v2_module_meta"],
            }
        }
    }

    /// Build a synthetic linked Cortex-M4F ELF32 executable from spec.
    pub(in crate::execution) fn build_synthetic_cortex_m4f_elf(
        spec: &SyntheticCortexM4fElfSpec<'_>,
    ) -> Vec<u8> {
        let has_rodata = !spec.rodata_bytes.is_empty();
        let has_data = !spec.data_bytes.is_empty();
        let mut sec_names = vec![".isr_vector", ".text"];
        if has_rodata {
            sec_names.push(".rodata");
        }
        if has_data {
            sec_names.push(".data");
        }
        sec_names.push(".bss");
        if spec.include_symtab {
            sec_names.push(".symtab");
            sec_names.push(".strtab");
        }
        sec_names.push(".shstrtab");

        let isr_size = 64usize + spec.extra_irq_vectors.len() * 4;
        let text_vma = spec.flash_base + u32::try_from(isr_size).unwrap();

        let (shstrtab, sh_name_offs) = append_strtab(&sec_names);
        let (strtab, sym_name_offs) = append_strtab(spec.defined_symbols);

        let mut symtab = vec![0u8; ELF32_SYM_SIZE];
        for &name_off in &sym_name_offs {
            push_u32(&mut symtab, name_off);
            push_u32(&mut symtab, text_vma | 1);
            push_u32(&mut symtab, 4);
            symtab.push(0x12);
            symtab.push(0);
            push_u16(&mut symtab, 2); // defined in .text
        }

        let mut phnum: u16 = 2;
        if has_data {
            phnum += 1;
        }
        if spec.include_pt_interp {
            phnum += 1;
        }
        let phoff = ELF32_EHDR_SIZE;
        let isr_off = phoff + usize::from(phnum) * ELF32_PHDR_SIZE;
        let text_off = isr_off + isr_size;
        let rodata_off = text_off + spec.text_bytes.len();
        let mut cursor = rodata_off + spec.rodata_bytes.len();
        let data_off = cursor;
        cursor += spec.data_bytes.len();

        let (symtab_off, strtab_off) = if spec.include_symtab {
            let s_off = cursor;
            cursor += symtab.len();
            let st_off = cursor;
            cursor += strtab.len();
            (s_off, st_off)
        } else {
            (cursor, cursor)
        };
        let shstrtab_off = cursor;
        let shoff = shstrtab_off + shstrtab.len();

        let flash_filesz =
            u32::try_from(isr_size + spec.text_bytes.len() + spec.rodata_bytes.len()).unwrap();
        let default_data_lma = (spec.flash_base + flash_filesz + 7) & !7;
        let data_lma = spec.data_lma_override.unwrap_or(default_data_lma);
        let data_filesz = u32::try_from(spec.data_bytes.len()).unwrap();
        let bss_vma = (spec.sram_base + data_filesz + 7) & !7;

        let total_shdrs = u16::try_from(1 + sec_names.len()).unwrap();
        let shstrndx = total_shdrs - 1;

        let mut out = Vec::new();
        out.extend_from_slice(&[0x7F, b'E', b'L', b'F', ELFCLASS32, ELFDATA2LSB, EV_CURRENT]);
        out.extend_from_slice(&[0u8; 9]);
        push_u16(&mut out, ET_EXEC);
        push_u16(&mut out, EM_ARM);
        push_u32(&mut out, u32::from(EV_CURRENT));
        push_u32(&mut out, spec.e_entry);
        push_u32(&mut out, u32::try_from(phoff).unwrap());
        push_u32(&mut out, u32::try_from(shoff).unwrap());
        push_u32(&mut out, spec.e_flags);
        push_u16(&mut out, u16::try_from(ELF32_EHDR_SIZE).unwrap());
        push_u16(&mut out, u16::try_from(ELF32_PHDR_SIZE).unwrap());
        push_u16(&mut out, phnum);
        push_u16(&mut out, u16::try_from(ELF32_SHDR_SIZE).unwrap());
        push_u16(&mut out, total_shdrs);
        push_u16(&mut out, shstrndx);
        assert_eq!(out.len(), phoff);

        let push_phdr = |buf: &mut Vec<u8>,
                         p_type: u32,
                         p_offset: usize,
                         vaddr: u32,
                         paddr: u32,
                         filesz: u32,
                         memsz: u32,
                         flags: u32| {
            push_u32(buf, p_type);
            push_u32(buf, u32::try_from(p_offset).unwrap());
            push_u32(buf, vaddr);
            push_u32(buf, paddr);
            push_u32(buf, filesz);
            push_u32(buf, memsz);
            push_u32(buf, flags);
            push_u32(buf, 0x1000);
        };

        // Program header 0: Flash (.isr_vector + .text)
        push_phdr(
            &mut out,
            PT_LOAD,
            isr_off,
            spec.flash_base,
            spec.flash_base,
            flash_filesz,
            flash_filesz,
            spec.flash_p_flags,
        );
        // Optional program header: initialized SRAM .data with Flash LMA (_sidata)
        if has_data {
            push_phdr(
                &mut out,
                PT_LOAD,
                data_off,
                spec.sram_base,
                data_lma,
                data_filesz,
                data_filesz,
                spec.sram_p_flags,
            );
        }
        // Program header: SRAM (.bss NOLOAD)
        push_phdr(
            &mut out,
            PT_LOAD,
            data_off + spec.data_bytes.len(),
            bss_vma,
            bss_vma,
            0,
            spec.bss_size,
            spec.sram_p_flags,
        );
        if spec.include_pt_interp {
            push_phdr(&mut out, PT_INTERP, isr_off, 0, 0, 4, 4, PF_R);
        }
        assert_eq!(out.len(), isr_off);

        // .isr_vector payload (16 core words plus optional peripheral IRQ words)
        let mut isr = Vec::with_capacity(isr_size);
        push_u32(&mut isr, spec.initial_sp);
        push_u32(&mut isr, spec.reset_vector);
        for &vec_word in &spec.exception_vectors {
            push_u32(&mut isr, vec_word);
        }
        for &irq_word in spec.extra_irq_vectors {
            push_u32(&mut isr, irq_word);
        }
        assert_eq!(isr.len(), isr_size);
        out.extend_from_slice(&isr);
        out.extend_from_slice(spec.text_bytes);
        if has_rodata {
            out.extend_from_slice(spec.rodata_bytes);
        }
        if has_data {
            out.extend_from_slice(spec.data_bytes);
        }
        if spec.include_symtab {
            out.extend_from_slice(&symtab);
            out.extend_from_slice(&strtab);
        }
        out.extend_from_slice(&shstrtab);
        assert_eq!(out.len(), shoff);

        let push_shdr = |buf: &mut Vec<u8>,
                         name: u32,
                         ty: u32,
                         flags: u32,
                         addr: u32,
                         off: usize,
                         sz: u32,
                         link: u32,
                         entsize: u32| {
            push_u32(buf, name);
            push_u32(buf, ty);
            push_u32(buf, flags);
            push_u32(buf, addr);
            push_u32(buf, u32::try_from(off).unwrap());
            push_u32(buf, sz);
            push_u32(buf, link);
            push_u32(buf, 0);
            push_u32(buf, 4);
            push_u32(buf, entsize);
        };

        out.extend_from_slice(&[0u8; ELF32_SHDR_SIZE]);
        // 1: .isr_vector at flash_base
        push_shdr(
            &mut out,
            sh_name_offs[0],
            SHT_PROGBITS,
            SHF_ALLOC,
            spec.flash_base,
            isr_off,
            u32::try_from(isr_size).unwrap(),
            0,
            0,
        );
        // 2: .text immediately following .isr_vector
        push_shdr(
            &mut out,
            sh_name_offs[1],
            SHT_PROGBITS,
            SHF_ALLOC | SHF_EXECINSTR,
            text_vma,
            text_off,
            u32::try_from(spec.text_bytes.len()).unwrap(),
            0,
            0,
        );
        let mut name_idx = 2usize;
        if has_rodata {
            let rodata_vma = text_vma + u32::try_from(spec.text_bytes.len()).unwrap();
            push_shdr(
                &mut out,
                sh_name_offs[name_idx],
                SHT_PROGBITS,
                SHF_ALLOC,
                rodata_vma,
                rodata_off,
                u32::try_from(spec.rodata_bytes.len()).unwrap(),
                0,
                0,
            );
            name_idx += 1;
        }
        if has_data {
            push_shdr(
                &mut out,
                sh_name_offs[name_idx],
                SHT_PROGBITS,
                SHF_ALLOC | SHF_WRITE,
                spec.sram_base,
                data_off,
                data_filesz,
                0,
                0,
            );
            name_idx += 1;
        }
        // .bss (SHT_NOBITS)
        push_shdr(
            &mut out,
            sh_name_offs[name_idx],
            SHT_NOBITS,
            SHF_ALLOC | SHF_WRITE,
            bss_vma,
            data_off + spec.data_bytes.len(),
            spec.bss_size,
            0,
            0,
        );
        name_idx += 1;

        if spec.include_symtab {
            let strtab_sec_idx = u32::try_from(name_idx + 2).unwrap();
            push_shdr(
                &mut out,
                sh_name_offs[name_idx],
                SHT_SYMTAB,
                0,
                0,
                symtab_off,
                u32::try_from(symtab.len()).unwrap(),
                strtab_sec_idx,
                u32::try_from(ELF32_SYM_SIZE).unwrap(),
            );
            name_idx += 1;
            push_shdr(
                &mut out,
                sh_name_offs[name_idx],
                SHT_STRTAB,
                0,
                0,
                strtab_off,
                u32::try_from(strtab.len()).unwrap(),
                0,
                0,
            );
            name_idx += 1;
        }
        // Final section: .shstrtab
        push_shdr(
            &mut out,
            sh_name_offs[name_idx],
            SHT_STRTAB,
            0,
            0,
            shstrtab_off,
            u32::try_from(shstrtab.len()).unwrap(),
            0,
            0,
        );

        out
    }

    #[test]
    fn arm_elf_auditor_enforces_headers_hard_float_wx_vectors_and_sram_bloat_guards() {
        // 1. Valid relocatable ARM EABI5 hard-float object passes with bowfin_rt_v2_* and __aeabi_memcpy4.
        let valid_obj = build_synthetic_arm_elf_object(
            EF_ARM_EABI_VER5,
            SHF_ALLOC | SHF_EXECINSTR,
            &[
                ("bowfin_fn_0", true),
                ("bowfin_rt_v2_charge_fuel", false),
                ("__aeabi_memcpy4", false),
            ],
        );
        let obj_sum = audit_arm_elf_object_bytes(&valid_obj, "valid_cm4f.o")
            .expect("compliant ARM ELF32 object must pass");
        assert_eq!(obj_sum.e_flags, EF_ARM_EABI_VER5);
        assert!(obj_sum.defined_symbols.contains("bowfin_fn_0"));
        assert!(obj_sum
            .undefined_symbols
            .contains("bowfin_rt_v2_charge_fuel"));

        // 1b. Unauthorized raw libc or 64/128-bit software division libcalls fail closed
        //     whether undefined or defined inside the object.
        for banned_sym in [
            "printf",
            "malloc",
            "__aeabi_uldivmod",
            "__udivmodti4",
            "__aeabi_fadd",
        ] {
            let bad_undef_obj = build_synthetic_arm_elf_object(
                EF_ARM_EABI_VER5,
                SHF_ALLOC | SHF_EXECINSTR,
                &[("bowfin_rt_v2_charge_fuel", false), (banned_sym, false)],
            );
            let err = audit_arm_elf_object_bytes(&bad_undef_obj, "bad_undef.o")
                .expect_err("banned undefined ARM symbol must fail closed");
            assert!(err.contains(banned_sym), "{err}");
            assert!(!err.as_bytes().contains(&0x60));

            let bad_def_obj = build_synthetic_arm_elf_object(
                EF_ARM_EABI_VER5,
                SHF_ALLOC | SHF_EXECINSTR,
                &[(banned_sym, true)],
            );
            let def_err = audit_arm_elf_object_bytes(&bad_def_obj, "bad_def.o")
                .expect_err("banned defined ARM symbol must fail closed");
            assert!(def_err.contains(banned_sym), "{def_err}");
            assert!(!def_err.as_bytes().contains(&0x60));
        }

        // 1c. Writable + executable section on relocatable object fails W^X.
        let wx_obj = build_synthetic_arm_elf_object(
            EF_ARM_EABI_VER5,
            SHF_ALLOC | SHF_WRITE | SHF_EXECINSTR,
            &[],
        );
        let wx_obj_err = audit_arm_elf_object_bytes(&wx_obj, "wx.o").unwrap_err();
        assert!(wx_obj_err.contains("W^X violation"), "{wx_obj_err}");
        assert!(!wx_obj_err.as_bytes().contains(&0x60));

        // 1d. [F-264-02(a)] Stripped relocatable object without SHT_SYMTAB fails closed.
        let hard_attrs = build_synthetic_arm_attributes(Some(6), Some(1));
        let stripped_obj = build_synthetic_arm_elf_object_custom(
            EF_ARM_EABI_VER5,
            SHF_ALLOC | SHF_EXECINSTR,
            &[0x70, 0x47, 0x00, 0xBF],
            &[],
            Some(&hard_attrs),
            false,
        );
        let stripped_obj_err = audit_arm_elf_object_bytes(&stripped_obj, "stripped.o")
            .expect_err("stripped .o without SHT_SYMTAB must fail closed");
        assert!(
            stripped_obj_err.contains("SHT_SYMTAB"),
            "{stripped_obj_err}"
        );
        assert!(!stripped_obj_err.as_bytes().contains(&0x60));

        // 1e. [F-264-03] Missing .ARM.attributes, -mfloat-abi=soft (no Tag_FP_arch and no
        //     Tag_ABI_VFP_args), and -mfloat-abi=softfp (Tag_FP_arch == 6, Tag_ABI_VFP_args
        //     omitted or 0) all fail closed on relocatable objects.
        let missing_attr_obj = build_synthetic_arm_elf_object_custom(
            EF_ARM_EABI_VER5,
            SHF_ALLOC | SHF_EXECINSTR,
            &[0x70, 0x47, 0x00, 0xBF],
            &[("bowfin_fn_0", true)],
            None,
            true,
        );
        let missing_attr_err = audit_arm_elf_object_bytes(&missing_attr_obj, "no_attrs.o")
            .expect_err("missing .ARM.attributes must fail closed");
        assert!(
            missing_attr_err.contains("SHT_ARM_ATTRIBUTES"),
            "{missing_attr_err}"
        );
        assert!(!missing_attr_err.as_bytes().contains(&0x60));

        let soft_attrs = build_synthetic_arm_attributes(None, None);
        let soft_obj = build_synthetic_arm_elf_object_custom(
            EF_ARM_EABI_VER5,
            SHF_ALLOC | SHF_EXECINSTR,
            &[0x70, 0x47, 0x00, 0xBF],
            &[("bowfin_fn_0", true)],
            Some(&soft_attrs),
            true,
        );
        let soft_err = audit_arm_elf_object_bytes(&soft_obj, "soft_abi.o")
            .expect_err("-mfloat-abi=soft object must fail closed");
        assert!(soft_err.contains("Tag_FP_arch"), "{soft_err}");
        assert!(!soft_err.as_bytes().contains(&0x60));

        for softfp_vfp_args in [None, Some(0)] {
            let softfp_attrs = build_synthetic_arm_attributes(Some(6), softfp_vfp_args);
            let softfp_obj = build_synthetic_arm_elf_object_custom(
                EF_ARM_EABI_VER5,
                SHF_ALLOC | SHF_EXECINSTR,
                &[0x70, 0x47, 0x00, 0xBF],
                &[("bowfin_fn_0", true)],
                Some(&softfp_attrs),
                true,
            );
            let softfp_err = audit_arm_elf_object_bytes(&softfp_obj, "softfp_abi.o")
                .expect_err("-mfloat-abi=softfp object must fail closed");
            assert!(softfp_err.contains("Tag_ABI_VFP_args"), "{softfp_err}");
            assert!(!softfp_err.as_bytes().contains(&0x60));
        }

        // 1f. [F-264-02(c)] Relocatable object containing bkpt 0xab (0xAB, 0xBE) is
        //     rejected on production object audits and permitted only on QEMU semihost shim.
        let bkpt_obj = build_synthetic_arm_elf_object_custom(
            EF_ARM_EABI_VER5,
            SHF_ALLOC | SHF_EXECINSTR,
            &[0xAB, 0xBE, 0x70, 0x47], // bkpt #0xab; bx lr
            &[("bowfin_semihost_call", true)],
            Some(&hard_attrs),
            true,
        );
        assert!(audit_arm_elf_object_bytes(&bkpt_obj, "semi_as_prod.o").is_err());
        assert!(audit_arm_elf_runtime_object_bytes(&bkpt_obj, false, "semi_as_rt.o").is_err());
        assert!(audit_arm_elf_runtime_object_bytes(&bkpt_obj, true, "qemu_semi.o").is_ok());

        // 2. Compliant linked Cortex-M4F executable passes with zero backticks.
        let ok_spec = SyntheticCortexM4fElfSpec::compliant_default();
        let ok_elf = build_synthetic_cortex_m4f_elf(&ok_spec);
        let elf_sum = audit_arm_cortex_m4f_elf_bytes(&ok_elf, false, "ok_cm4f.elf")
            .expect("compliant Cortex-M4F ELF32 executable must pass");
        assert_eq!(elf_sum.initial_sp, CORTEX_M4F_SRAM_END);
        assert_eq!(elf_sum.reset_vector, 0x0000_0041);
        assert_eq!(elf_sum.bss_bytes, 16);
        assert_eq!(elf_sum.sram_static_bytes, 16);

        // 2b. ELFCLASS64 (2), big-endian (2), missing hard-float, and soft-float fail closed.
        let mut bad_class = ok_elf.clone();
        bad_class[4] = 2; // ELFCLASS64
        assert!(
            audit_arm_cortex_m4f_elf_bytes(&bad_class, false, "class64.elf")
                .unwrap_err()
                .contains("ELFCLASS32")
        );

        let mut bad_endian = ok_elf.clone();
        bad_endian[5] = 2; // ELFDATA2MSB
        assert!(
            audit_arm_cortex_m4f_elf_bytes(&bad_endian, false, "msb.elf")
                .unwrap_err()
                .contains("ELFDATA2LSB")
        );

        let no_hf = build_synthetic_cortex_m4f_elf(&SyntheticCortexM4fElfSpec {
            e_flags: EF_ARM_EABI_VER5,
            ..SyntheticCortexM4fElfSpec::compliant_default()
        });
        let no_hf_err = audit_arm_cortex_m4f_elf_bytes(&no_hf, false, "no_hf.elf").unwrap_err();
        assert!(no_hf_err.contains("EF_ARM_ABI_FLOAT_HARD"), "{no_hf_err}");
        assert!(!no_hf_err.as_bytes().contains(&0x60));

        let soft_fp = build_synthetic_cortex_m4f_elf(&SyntheticCortexM4fElfSpec {
            e_flags: EF_ARM_EABI_VER5 | EF_ARM_ABI_FLOAT_HARD | EF_ARM_ABI_FLOAT_SOFT,
            ..SyntheticCortexM4fElfSpec::compliant_default()
        });
        assert!(
            audit_arm_cortex_m4f_elf_bytes(&soft_fp, false, "soft_fp.elf")
                .unwrap_err()
                .contains("EF_ARM_ABI_FLOAT_SOFT")
        );

        // 2c. PT_LOAD W^X violation and PT_INTERP dynamic segment rejection.
        let rwx_seg = build_synthetic_cortex_m4f_elf(&SyntheticCortexM4fElfSpec {
            flash_p_flags: PF_R | PF_W | PF_X,
            ..SyntheticCortexM4fElfSpec::compliant_default()
        });
        assert!(audit_arm_cortex_m4f_elf_bytes(&rwx_seg, false, "rwx.elf")
            .unwrap_err()
            .contains("W^X violation"));

        let dyn_interp = build_synthetic_cortex_m4f_elf(&SyntheticCortexM4fElfSpec {
            include_pt_interp: true,
            ..SyntheticCortexM4fElfSpec::compliant_default()
        });
        assert!(
            audit_arm_cortex_m4f_elf_bytes(&dyn_interp, false, "interp.elf")
                .unwrap_err()
                .contains("PT_INTERP")
        );

        // 2d. Vector table rejections: unaligned SP, SP outside SRAM, missing Thumb bit,
        //     Reset outside .text, AND [F-264-02(b)] fault/system vectors [2..=15] checks.
        let unaligned_sp = build_synthetic_cortex_m4f_elf(&SyntheticCortexM4fElfSpec {
            initial_sp: CORTEX_M4F_SRAM_END - 4,
            ..SyntheticCortexM4fElfSpec::compliant_default()
        });
        assert!(
            audit_arm_cortex_m4f_elf_bytes(&unaligned_sp, false, "sp_align.elf")
                .unwrap_err()
                .contains("8-byte AAPCS aligned")
        );

        let oob_sp = build_synthetic_cortex_m4f_elf(&SyntheticCortexM4fElfSpec {
            initial_sp: CORTEX_M4F_SRAM_END + 8,
            ..SyntheticCortexM4fElfSpec::compliant_default()
        });
        assert!(audit_arm_cortex_m4f_elf_bytes(&oob_sp, false, "sp_oob.elf")
            .unwrap_err()
            .contains("outside SRAM"));

        let arm_mode_reset = build_synthetic_cortex_m4f_elf(&SyntheticCortexM4fElfSpec {
            e_entry: 0x0000_0040,
            reset_vector: 0x0000_0040,
            ..SyntheticCortexM4fElfSpec::compliant_default()
        });
        assert!(
            audit_arm_cortex_m4f_elf_bytes(&arm_mode_reset, false, "no_thumb.elf")
                .unwrap_err()
                .contains("Thumb bit 0")
        );

        let oob_reset = build_synthetic_cortex_m4f_elf(&SyntheticCortexM4fElfSpec {
            e_entry: 0x0000_0101,
            reset_vector: 0x0000_0101,
            ..SyntheticCortexM4fElfSpec::compliant_default()
        });
        assert!(
            audit_arm_cortex_m4f_elf_bytes(&oob_reset, false, "oob_reset.elf")
                .unwrap_err()
                .contains("outside .text")
        );

        // [F-264-02(b)] Word 3 (HardFault_Handler, index 1 in exception_vectors[0..14])
        // missing Thumb bit 0 (0x0000_0044), pointing into SRAM (0x2000_0001), or null (0),
        // and reserved Word 7 (index 5) non-zero all fail closed.
        let mut hf_no_thumb_vecs = DEFAULT_COMPLIANT_EXCEPTION_VECTORS;
        hf_no_thumb_vecs[1] = 0x0000_0044; // Word 3 HardFault without Thumb bit
        let hf_no_thumb_elf = build_synthetic_cortex_m4f_elf(&SyntheticCortexM4fElfSpec {
            exception_vectors: hf_no_thumb_vecs,
            ..SyntheticCortexM4fElfSpec::compliant_default()
        });
        let hf_thumb_err =
            audit_arm_cortex_m4f_elf_bytes(&hf_no_thumb_elf, false, "hf_arm_mode.elf")
                .expect_err("HardFault vector missing Thumb bit 0 must fail closed");
        assert!(
            hf_thumb_err.contains("Word 3") && hf_thumb_err.contains("Thumb bit 0"),
            "{hf_thumb_err}"
        );
        assert!(!hf_thumb_err.as_bytes().contains(&0x60));

        let mut hf_sram_vecs = DEFAULT_COMPLIANT_EXCEPTION_VECTORS;
        hf_sram_vecs[1] = CORTEX_M4F_SRAM_ORIGIN | 1; // Word 3 HardFault pointing into SRAM
        let hf_sram_elf = build_synthetic_cortex_m4f_elf(&SyntheticCortexM4fElfSpec {
            exception_vectors: hf_sram_vecs,
            ..SyntheticCortexM4fElfSpec::compliant_default()
        });
        let hf_sram_err = audit_arm_cortex_m4f_elf_bytes(&hf_sram_elf, false, "hf_sram.elf")
            .expect_err("HardFault vector pointing into SRAM must fail closed");
        assert!(
            hf_sram_err.contains("Word 3") && hf_sram_err.contains("outside .text"),
            "{hf_sram_err}"
        );
        assert!(!hf_sram_err.as_bytes().contains(&0x60));

        let mut hf_null_vecs = DEFAULT_COMPLIANT_EXCEPTION_VECTORS;
        hf_null_vecs[1] = 0; // Word 3 HardFault null
        let hf_null_elf = build_synthetic_cortex_m4f_elf(&SyntheticCortexM4fElfSpec {
            exception_vectors: hf_null_vecs,
            ..SyntheticCortexM4fElfSpec::compliant_default()
        });
        assert!(
            audit_arm_cortex_m4f_elf_bytes(&hf_null_elf, false, "hf_null.elf")
                .unwrap_err()
                .contains("Word 3")
        );

        let mut reserved_nonzero_vecs = DEFAULT_COMPLIANT_EXCEPTION_VECTORS;
        reserved_nonzero_vecs[5] = 0x0000_0045; // Word 7 reserved non-zero
        let reserved_bad_elf = build_synthetic_cortex_m4f_elf(&SyntheticCortexM4fElfSpec {
            exception_vectors: reserved_nonzero_vecs,
            ..SyntheticCortexM4fElfSpec::compliant_default()
        });
        assert!(
            audit_arm_cortex_m4f_elf_bytes(&reserved_bad_elf, false, "res_word7.elf")
                .unwrap_err()
                .contains("Word 7")
        );

        // 2e. [F-264-02(a)] Stripped linked executable without SHT_SYMTAB fails closed,
        //     and linked executable defining malloc or __aeabi_uldivmod fails closed.
        let stripped_elf = build_synthetic_cortex_m4f_elf(&SyntheticCortexM4fElfSpec {
            include_symtab: false,
            ..SyntheticCortexM4fElfSpec::compliant_default()
        });
        let stripped_elf_err = audit_arm_cortex_m4f_elf_bytes(&stripped_elf, false, "stripped.elf")
            .expect_err("stripped Cortex-M4F .elf without SHT_SYMTAB must fail closed");
        assert!(
            stripped_elf_err.contains("SHT_SYMTAB"),
            "{stripped_elf_err}"
        );
        assert!(!stripped_elf_err.as_bytes().contains(&0x60));

        for forbidden_linked_sym in ["malloc", "printf", "__aeabi_uldivmod", "__udivmodti4"] {
            let forbidden_elf = build_synthetic_cortex_m4f_elf(&SyntheticCortexM4fElfSpec {
                defined_symbols: &[
                    "Reset_Handler",
                    "bowfin_v2_module_meta",
                    forbidden_linked_sym,
                ],
                ..SyntheticCortexM4fElfSpec::compliant_default()
            });
            let ferr = audit_arm_cortex_m4f_elf_bytes(&forbidden_elf, false, "forbidden.elf")
                .expect_err("linked ELF defining forbidden symbol must fail closed");
            assert!(ferr.contains(forbidden_linked_sym), "{ferr}");
            assert!(!ferr.as_bytes().contains(&0x60));
        }

        // 2f. [F-264-02(c)] Linked ELF containing semihosting symbol or Thumb bkpt 0xab
        //     (0xAB, 0xBE) fails closed under production audit_arm_cortex_m4f_elf_bytes
        //     and passes only under audit_arm_cortex_m4f_qemu_semihosting_elf_bytes.
        let semihost_sym_elf = build_synthetic_cortex_m4f_elf(&SyntheticCortexM4fElfSpec {
            defined_symbols: &[
                "Reset_Handler",
                "bowfin_v2_module_meta",
                "bowfin_semihost_call",
            ],
            ..SyntheticCortexM4fElfSpec::compliant_default()
        });
        let semi_sym_err = audit_arm_cortex_m4f_elf_bytes(&semihost_sym_elf, false, "semi_sym.elf")
            .expect_err("semihosting symbol in production ELF must fail closed");
        assert!(
            semi_sym_err.contains("semihosting symbol"),
            "{semi_sym_err}"
        );
        assert!(!semi_sym_err.as_bytes().contains(&0x60));

        let bkpt_text_elf = build_synthetic_cortex_m4f_elf(&SyntheticCortexM4fElfSpec {
            text_bytes: &[0x70, 0x47, 0x00, 0xBF, 0xAB, 0xBE, 0xFE, 0xE7],
            ..SyntheticCortexM4fElfSpec::compliant_default()
        });
        let bkpt_err = audit_arm_cortex_m4f_elf_bytes(&bkpt_text_elf, false, "bkpt.elf")
            .expect_err("Thumb bkpt 0xab in production ELF .text must fail closed");
        assert!(bkpt_err.contains("bkpt 0xab"), "{bkpt_err}");
        assert!(!bkpt_err.as_bytes().contains(&0x60));
        assert!(audit_arm_cortex_m4f_qemu_semihosting_elf_bytes(
            &bkpt_text_elf,
            false,
            "qemu_ok.elf"
        )
        .is_ok());

        // Verify a 32-bit Thumb-2 instruction whose second halfword happens to be
        // 0xBEAB (for example 0xF240 0xBEAB) is decoded as a 4-byte instruction and
        // NOT misidentified as a standalone 16-bit bkpt 0xab instruction.
        let thumb32_imm_elf = build_synthetic_cortex_m4f_elf(&SyntheticCortexM4fElfSpec {
            text_bytes: &[0x70, 0x47, 0x40, 0xF2, 0xAB, 0xBE, 0xFE, 0xE7],
            ..SyntheticCortexM4fElfSpec::compliant_default()
        });
        assert!(audit_arm_cortex_m4f_elf_bytes(&thumb32_imm_elf, false, "thumb32_ok.elf").is_ok());

        // 2g. 82,016-byte sensor-demo SRAM bloat is rejected on normal builds and
        //     accepted only when allow_sensor_demo_sram == true.
        let bloated_82k = build_synthetic_cortex_m4f_elf(&SyntheticCortexM4fElfSpec {
            bss_size: 82_016,
            ..SyntheticCortexM4fElfSpec::compliant_default()
        });
        let bloat_err = audit_arm_cortex_m4f_elf_bytes(&bloated_82k, false, "bloated_normal.elf")
            .expect_err("82 KB SRAM bloat must fail closed on normal non-sensor-demo builds");
        assert!(
            bloat_err.contains(&MAX_CORTEX_M4F_NORMAL_SRAM_BYTES.to_string()),
            "{bloat_err}"
        );
        assert!(!bloat_err.as_bytes().contains(&0x60));
        assert!(
            audit_arm_cortex_m4f_elf_bytes(&bloated_82k, true, "explicit_sensor_demo.elf").is_ok()
        );

        // 2h. Even under small .bss, linking bowfin_host_custody_session symbol in a
        //     normal non-sensor-demo build fails closed.
        let leaked_sym = build_synthetic_cortex_m4f_elf(&SyntheticCortexM4fElfSpec {
            defined_symbols: &[
                "Reset_Handler",
                "bowfin_v2_module_meta",
                "bowfin_host_custody_session",
            ],
            ..SyntheticCortexM4fElfSpec::compliant_default()
        });
        assert!(
            audit_arm_cortex_m4f_elf_bytes(&leaked_sym, false, "leaked_sym.elf")
                .unwrap_err()
                .contains("bowfin_host_custody_session")
        );
    }

    /// Verify Phase 3 parameterized CortexM4fMemoryMap validation, bootloader-safe
    /// 0x0000_4000 / 496 KiB Flash auditing, rejection of 0x0000_0000..0x0000_4000
    /// bootloader overlap, Flash ceiling overflow rejection, and physical Flash
    /// LMA collision rejection.
    #[test]
    fn cortex_m4f_memory_map_auditor_protects_bootloader_offset_and_rejects_invalid_maps() {
        // 1. Validate CortexM4fMemoryMap architectural alignment, overflow,
        //    System space (< 0xE000_0000), and Flash/SRAM non-overlap checks.
        assert!(CortexM4fMemoryMap::DEFAULT.validate().is_ok());
        let uf2_map = CortexM4fMemoryMap {
            flash_origin: 0x0000_4000,
            flash_size: 496 * 1024,
            sram_origin: CORTEX_M4F_SRAM_ORIGIN,
            sram_size: CORTEX_M4F_SRAM_SIZE_BYTES,
        };
        assert!(uf2_map.validate().is_ok());

        for bad_map in [
            // Unaligned Flash origin (violates 128-byte ARMv7-M VTOR alignment)
            CortexM4fMemoryMap {
                flash_origin: 0x0000_4004,
                ..uf2_map
            },
            // Too-small Flash (< 68 bytes)
            CortexM4fMemoryMap {
                flash_size: 64,
                ..uf2_map
            },
            // 32-bit Flash overflow
            CortexM4fMemoryMap {
                flash_origin: 0xFFFF_F000,
                flash_size: 0x0000_2000,
                ..uf2_map
            },
            // Flash intruding into ARMv7-M System space (>= 0xE000_0000)
            CortexM4fMemoryMap {
                flash_origin: 0xE000_0000,
                flash_size: 0x0001_0000,
                ..uf2_map
            },
            // Unaligned SRAM origin (violates 8-byte AAPCS alignment)
            CortexM4fMemoryMap {
                sram_origin: 0x2000_0004,
                ..uf2_map
            },
            // SRAM smaller than 8,192-byte stack reserve
            CortexM4fMemoryMap {
                sram_size: 4096,
                ..uf2_map
            },
            // Overlapping Flash and SRAM regions
            CortexM4fMemoryMap {
                flash_origin: 0x2000_0000,
                flash_size: 64 * 1024,
                sram_origin: 0x2000_8000,
                sram_size: 64 * 1024,
            },
        ] {
            let err = bad_map
                .validate()
                .expect_err("invalid CortexM4fMemoryMap must fail closed");
            assert!(!err.as_bytes().contains(&0x60), "backtick in error: {err}");
        }

        // 2. Compliant ELF linked at 0x0000_4000 (with non-zero .data Flash LMA)
        //    passes under uf2_map and fails closed under DEFAULT (0x0000_0000).
        let uf2_elf = build_synthetic_cortex_m4f_elf(&SyntheticCortexM4fElfSpec {
            data_bytes: &[0x78, 0x56, 0x34, 0x12, 0xEF, 0xBE, 0xAD, 0xDE],
            ..SyntheticCortexM4fElfSpec::compliant_at_map(&uf2_map)
        });
        let uf2_sum = audit_arm_cortex_m4f_elf_bytes_with_map(&uf2_elf, &uf2_map, false, "uf2.elf")
            .expect("0x00004000 bootloader-safe ELF must pass with matching map");
        assert_eq!(uf2_sum.reset_vector, 0x0000_4041);
        assert_eq!(uf2_sum.entry_point, 0x0000_4041);
        assert_eq!(uf2_sum.data_bytes, 8);
        assert_eq!(uf2_sum.bss_bytes, 16);
        assert_eq!(uf2_sum.sram_static_bytes, 24);

        let mismatch_default =
            audit_arm_cortex_m4f_elf_bytes(&uf2_elf, false, "uf2_as_default.elf")
                .expect_err("0x00004000 ELF audited against 0x00000000 map must fail");
        assert!(
            mismatch_default.contains(".isr_vector must reside at configured Flash origin"),
            "{mismatch_default}"
        );

        // 3. Unoffset 0x0000_0000 ELF audited against 0x0000_4000 uf2_map fails
        //    closed immediately because PT_LOAD overlaps the protected 16 KiB
        //    bootloader region 0x0000_0000..0x0000_4000.
        let unoffset_elf =
            build_synthetic_cortex_m4f_elf(&SyntheticCortexM4fElfSpec::compliant_default());
        let boot_overlap_err = audit_arm_cortex_m4f_elf_bytes_with_map(
            &unoffset_elf,
            &uf2_map,
            false,
            "bootloader_clobber.elf",
        )
        .expect_err("ELF overlapping 0x00000000..0x00004000 bootloader must fail closed");
        assert!(
            boot_overlap_err.contains("outside configured Cortex-M4F Flash"),
            "{boot_overlap_err}"
        );
        assert!(!boot_overlap_err.as_bytes().contains(&0x60));

        // 4. .data physical Flash LMA placed inside 0x0000_0000..0x0000_4000
        //    bootloader region or colliding with .text physical Flash LMA fails closed.
        let data_in_bootloader_elf = build_synthetic_cortex_m4f_elf(&SyntheticCortexM4fElfSpec {
            data_bytes: &[1, 2, 3, 4, 5, 6, 7, 8],
            data_lma_override: Some(0x0000_2000),
            ..SyntheticCortexM4fElfSpec::compliant_at_map(&uf2_map)
        });
        let data_boot_err = audit_arm_cortex_m4f_elf_bytes_with_map(
            &data_in_bootloader_elf,
            &uf2_map,
            false,
            "data_in_boot.elf",
        )
        .expect_err(".data LMA inside bootloader space must fail closed");
        assert!(data_boot_err.contains("Flash LMA"), "{data_boot_err}");

        let data_colliding_text_elf = build_synthetic_cortex_m4f_elf(&SyntheticCortexM4fElfSpec {
            data_bytes: &[1, 2, 3, 4, 5, 6, 7, 8],
            data_lma_override: Some(0x0000_4040),
            ..SyntheticCortexM4fElfSpec::compliant_at_map(&uf2_map)
        });
        let lma_overlap_err = audit_arm_cortex_m4f_elf_bytes_with_map(
            &data_colliding_text_elf,
            &uf2_map,
            false,
            "lma_overlap.elf",
        )
        .expect_err("overlapping physical Flash LMA segments must fail closed");
        assert!(
            lma_overlap_err.contains("overlap in physical Flash LMA"),
            "{lma_overlap_err}"
        );

        // 5. Image exceeding configured Flash capacity fails closed.
        let tiny_flash_map = CortexM4fMemoryMap {
            flash_origin: 0x0000_4000,
            flash_size: 68, // 64-byte .isr_vector + 4 bytes < 72-byte image
            sram_origin: CORTEX_M4F_SRAM_ORIGIN,
            sram_size: CORTEX_M4F_SRAM_SIZE_BYTES,
        };
        let flash_overflow_err = audit_arm_cortex_m4f_elf_bytes_with_map(
            &uf2_elf,
            &tiny_flash_map,
            false,
            "flash_overflow.elf",
        )
        .expect_err("ELF exceeding configured Flash ceiling must fail closed");
        assert!(
            flash_overflow_err.contains("outside configured Cortex-M4F Flash"),
            "{flash_overflow_err}"
        );
        assert!(!flash_overflow_err.as_bytes().contains(&0x60));

        // 6. GNU ld 2.45+ 64 KiB ARM MAXPAGESIZE assigns page-congruent
        //    p_offset = 0x0001_0000 past EOF on NOLOAD .bss PT_LOAD segments
        //    (p_filesz == 0) when Flash begins at 0x0000_4000 and the ELF file
        //    is smaller than 64 KiB; accept p_filesz == 0 past EOF while still
        //    rejecting any file-backed p_filesz > 0 PT_LOAD past EOF.
        let mut bss_64k_off_elf = uf2_elf.clone();
        assert!(bss_64k_off_elf.len() < 0x0001_0000);
        let bss_phdr_p_offset = ELF32_EHDR_SIZE + 2 * ELF32_PHDR_SIZE + 4;
        bss_64k_off_elf[bss_phdr_p_offset..bss_phdr_p_offset + 4]
            .copy_from_slice(&0x0001_0000u32.to_le_bytes());
        audit_arm_cortex_m4f_elf_bytes_with_map(
            &bss_64k_off_elf,
            &uf2_map,
            false,
            "gnu_ld_245_bss_64k_offset.elf",
        )
        .expect("NOLOAD p_filesz == 0 PT_LOAD with 64 KiB page-congruent p_offset must pass");

        let mut trunc_flash_elf = uf2_elf.clone();
        let flash_phdr_p_offset = ELF32_EHDR_SIZE + 4;
        trunc_flash_elf[flash_phdr_p_offset..flash_phdr_p_offset + 4]
            .copy_from_slice(&0x0001_0000u32.to_le_bytes());
        let trunc_err = audit_arm_cortex_m4f_elf_bytes_with_map(
            &trunc_flash_elf,
            &uf2_map,
            false,
            "trunc_flash_load.elf",
        )
        .expect_err("file-backed p_filesz > 0 PT_LOAD past EOF must fail closed");
        assert!(trunc_err.contains("exceeds file length"), "{trunc_err}");
        assert!(!trunc_err.as_bytes().contains(&0x60));
    }

    /// Verify PR #265 adversarial review repairs [F-265-02] and [F-265-03]:
    // 1. [F-265-02] Every non-empty SHF_ALLOC non-SHT_NOBITS section (.rodata,
    //    .text, and writable SRAM .data initializers) must be wholly backed by
    //    a compatible file-resident PT_LOAD segment across [p_vaddr .. p_vaddr
    //    + p_filesz) at matching file offset p_offset + (sh_addr - p_vaddr) ==
    //    sh_offset; unbacked or partially backed sections fail closed in both
    //    audit_arm_cortex_m4f_elf_bytes_with_map and extract_cortex_m4f_flat_binary.
    // 2. [F-265-03] Extended .isr_vector tables enforce the Cortex-M4 256-vector
    //    (1,024-byte) ceiling and ARMv7-M SCB->VTOR natural power-of-two TBLOFF
    //    alignment max(128, next_power_of_two(sh_size)).
    #[test]
    fn f265_02_and_03_elf_auditor_enforces_pt_load_section_backing_and_vtor_natural_alignment() {
        use super::super::firmware::extract_cortex_m4f_flat_binary;
        use super::MAX_CORTEX_M4F_VECTOR_TABLE_BYTES;

        let uf2_map = CortexM4fMemoryMap {
            flash_origin: 0x0000_4000,
            flash_size: 496 * 1024,
            sram_origin: CORTEX_M4F_SRAM_ORIGIN,
            sram_size: CORTEX_M4F_SRAM_SIZE_BYTES,
        };

        // Baseline compliant 0x0000_4000 ELF carrying 16-byte .text, 32-byte
        // .rodata (bowfin_v2_module_meta), and 16-byte writable SRAM .data.
        let full_elf = build_synthetic_cortex_m4f_elf(&SyntheticCortexM4fElfSpec {
            text_bytes: &[
                0x70, 0x47, 0x00, 0xBF, 0x30, 0xBF, 0xFE, 0xE7, // vectors [0x4040..0x4048)
                0x70, 0x47, 0x00, 0xBF, 0x70, 0x47, 0x00,
                0xBF, // helper tail [0x4048..0x4050)
            ],
            rodata_bytes: &[0xA5; 32],
            data_bytes: &[0x5A; 16],
            ..SyntheticCortexM4fElfSpec::compliant_at_map(&uf2_map)
        });
        audit_arm_cortex_m4f_elf_bytes_with_map(&full_elf, &uf2_map, false, "full_ok.elf")
            .expect("fully PT_LOAD-backed .isr_vector + .text + .rodata + .data ELF must pass");
        let extracted_ok =
            extract_cortex_m4f_flat_binary(&full_elf, &uf2_map, false, "full_ok.elf")
                .expect("compliant multi-section flat binary extraction");
        // 64 (.isr_vector) + 16 (.text) + 32 (.rodata) = 112 (8-byte aligned) + 16 (.data) = 128 B
        assert_eq!(extracted_ok.bytes.len(), 128);

        // [F-265-02(a)] Shrinking Flash PT_LOAD (PHDR[0]) p_filesz/p_memsz to
        // omit .rodata completely (or partially by 4 bytes) fails closed.
        let flash_filesz_full = 64u32 + 16u32 + 32u32;
        for shrunk_flash_filesz in [64u32 + 16u32, flash_filesz_full - 4] {
            let mut dropped_rodata = full_elf.clone();
            let ph0_filesz = ELF32_EHDR_SIZE + 16;
            let ph0_memsz = ELF32_EHDR_SIZE + 20;
            dropped_rodata[ph0_filesz..ph0_filesz + 4]
                .copy_from_slice(&shrunk_flash_filesz.to_le_bytes());
            dropped_rodata[ph0_memsz..ph0_memsz + 4]
                .copy_from_slice(&shrunk_flash_filesz.to_le_bytes());

            let err = audit_arm_cortex_m4f_elf_bytes_with_map(
                &dropped_rodata,
                &uf2_map,
                false,
                "unbacked_rodata.elf",
            )
            .expect_err("unbacked or partially-backed .rodata must fail closed");
            assert!(err.contains(".rodata") && err.contains("PT_LOAD"), "{err}");
            assert!(!err.as_bytes().contains(&0x60));
            assert!(extract_cortex_m4f_flat_binary(
                &dropped_rodata,
                &uf2_map,
                false,
                "unbacked_rodata.elf"
            )
            .is_err());
        }

        // [F-265-02(b)] Shrinking Flash PT_LOAD on a .rodata-free ELF so vector
        // entry halfwords at 0x4040..0x4048 remain covered while trailing .text
        // helper instructions at 0x4048..0x4050 are omitted fails closed.
        let text_only_elf = build_synthetic_cortex_m4f_elf(&SyntheticCortexM4fElfSpec {
            text_bytes: &[
                0x70, 0x47, 0x00, 0xBF, 0x30, 0xBF, 0xFE, 0xE7, 0x70, 0x47, 0x00, 0xBF, 0x70, 0x47,
                0x00, 0xBF,
            ],
            ..SyntheticCortexM4fElfSpec::compliant_at_map(&uf2_map)
        });
        let mut partial_text = text_only_elf;
        let partial_text_sz = 64u32 + 12u32; // drops last 4 bytes of 16-byte .text
        partial_text[ELF32_EHDR_SIZE + 16..ELF32_EHDR_SIZE + 20]
            .copy_from_slice(&partial_text_sz.to_le_bytes());
        partial_text[ELF32_EHDR_SIZE + 20..ELF32_EHDR_SIZE + 24]
            .copy_from_slice(&partial_text_sz.to_le_bytes());
        let text_err = audit_arm_cortex_m4f_elf_bytes_with_map(
            &partial_text,
            &uf2_map,
            false,
            "partial_text.elf",
        )
        .expect_err("partially PT_LOAD-backed .text tail must fail closed");
        assert!(
            text_err.contains(".text") && text_err.contains("PT_LOAD"),
            "{text_err}"
        );
        assert!(!text_err.as_bytes().contains(&0x60));
        assert!(
            extract_cortex_m4f_flat_binary(&partial_text, &uf2_map, false, "partial_text.elf")
                .is_err()
        );

        // [F-265-02(c)] Setting p_filesz = 0 (or 8 < 16) on writable SRAM .data
        // PT_LOAD (PHDR[1]) fails closed so _sidata initializers cannot be dropped.
        for shrunk_data_filesz in [0u32, 8u32] {
            let mut dropped_data = full_elf.clone();
            let ph1_filesz = ELF32_EHDR_SIZE + ELF32_PHDR_SIZE + 16;
            dropped_data[ph1_filesz..ph1_filesz + 4]
                .copy_from_slice(&shrunk_data_filesz.to_le_bytes());

            let data_err = audit_arm_cortex_m4f_elf_bytes_with_map(
                &dropped_data,
                &uf2_map,
                false,
                "unbacked_data.elf",
            )
            .expect_err("unbacked or partially-backed SRAM .data must fail closed");
            assert!(
                data_err.contains(".data") && data_err.contains("PT_LOAD"),
                "{data_err}"
            );
            assert!(!data_err.as_bytes().contains(&0x60));
            assert!(extract_cortex_m4f_flat_binary(
                &dropped_data,
                &uf2_map,
                false,
                "unbacked_data.elf"
            )
            .is_err());
        }

        // [F-265-02(d)] Corrupting PHDR[1] p_offset or stripping PF_W so .data
        // lacks file-offset correspondence or permission compatibility fails closed.
        let mut wrong_data_off = full_elf.clone();
        let ph1_off = ELF32_EHDR_SIZE + ELF32_PHDR_SIZE + 4;
        let orig_data_off =
            u32::from_le_bytes(wrong_data_off[ph1_off..ph1_off + 4].try_into().unwrap());
        wrong_data_off[ph1_off..ph1_off + 4].copy_from_slice(&(orig_data_off - 4).to_le_bytes());
        assert!(audit_arm_cortex_m4f_elf_bytes_with_map(
            &wrong_data_off,
            &uf2_map,
            false,
            "bad_data_off.elf"
        )
        .is_err());

        // [F-265-03] ATSAMD51-sized 153-entry (612-byte = 16 core + 137 IRQ)
        // vector table requires 1,024-byte (0x400) SCB->VTOR TBLOFF alignment:
        // - Passes at 0x0000_4000 (16 KiB = 16 * 1024).
        // - Fails closed at 0x0000_4100 (256-byte aligned, not 1,024-byte aligned).
        let build_extended_irq_elf = |map: &CortexM4fMemoryMap, extra_irqs: usize| -> Vec<u8> {
            let isr_bytes = u32::try_from(64 + extra_irqs * 4).unwrap();
            let text_base = map.flash_origin + isr_bytes;
            let reset = text_base | 1;
            let handler = text_base + 5;
            let core_vecs = [
                handler, handler, handler, handler, handler, 0, 0, 0, 0, handler, handler, 0,
                handler, handler,
            ];
            let irqs = vec![handler; extra_irqs];
            build_synthetic_cortex_m4f_elf(&SyntheticCortexM4fElfSpec {
                e_entry: reset,
                reset_vector: reset,
                exception_vectors: core_vecs,
                extra_irq_vectors: &irqs,
                ..SyntheticCortexM4fElfSpec::compliant_at_map(map)
            })
        };

        let samd51_aligned_4000 = build_extended_irq_elf(&uf2_map, 137); // 16 + 137 = 153 vectors (612 B)
        audit_arm_cortex_m4f_elf_bytes_with_map(
            &samd51_aligned_4000,
            &uf2_map,
            false,
            "samd51_4000_ok.elf",
        )
        .expect("153-vector table at 1024-byte-aligned 0x00004000 must pass");

        let misaligned_4100_map = CortexM4fMemoryMap {
            flash_origin: 0x0000_4100,
            flash_size: 495 * 1024,
            sram_origin: CORTEX_M4F_SRAM_ORIGIN,
            sram_size: CORTEX_M4F_SRAM_SIZE_BYTES,
        };
        assert!(misaligned_4100_map.validate().is_ok());
        let samd51_misaligned_4100 = build_extended_irq_elf(&misaligned_4100_map, 137);
        let vtor_align_err = audit_arm_cortex_m4f_elf_bytes_with_map(
            &samd51_misaligned_4100,
            &misaligned_4100_map,
            false,
            "samd51_4100_aliasing.elf",
        )
        .expect_err("153-vector table at 0x00004100 must fail 1024-byte VTOR alignment");
        assert!(
            vtor_align_err.contains("VTOR") && vtor_align_err.contains("1024-byte"),
            "{vtor_align_err}"
        );
        assert!(!vtor_align_err.as_bytes().contains(&0x60));
        assert!(extract_cortex_m4f_flat_binary(
            &samd51_misaligned_4100,
            &misaligned_4100_map,
            false,
            "samd51_4100_aliasing.elf"
        )
        .is_err());

        // Maximum Cortex-M4 256-entry (1,024-byte = 16 core + 240 IRQ) table at
        // 0x0000_4000 passes, whereas 257-entry (1,028-byte) table fails closed.
        let max_256_vecs_elf = build_extended_irq_elf(&uf2_map, 240);
        audit_arm_cortex_m4f_elf_bytes_with_map(
            &max_256_vecs_elf,
            &uf2_map,
            false,
            "cm4_256_vecs_ok.elf",
        )
        .expect("256-vector (1024-byte) Cortex-M4 ceiling table at 0x00004000 must pass");

        let over_257_vecs_elf = build_extended_irq_elf(&uf2_map, 241);
        let over_vec_err = audit_arm_cortex_m4f_elf_bytes_with_map(
            &over_257_vecs_elf,
            &uf2_map,
            false,
            "cm4_257_vecs_over.elf",
        )
        .expect_err("257-vector (1028-byte) table exceeding Cortex-M4 ceiling must fail closed");
        assert!(
            over_vec_err.contains(&MAX_CORTEX_M4F_VECTOR_TABLE_BYTES.to_string()),
            "{over_vec_err}"
        );
        assert!(!over_vec_err.as_bytes().contains(&0x60));
    }
}
