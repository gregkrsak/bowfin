// Pure-Rust freestanding ARM Cortex-M4F (thumbv7em-none-eabihf) ELF32 object
// and executable auditor (elf_arm_audit.rs).
//
// Enforces Target #3 Phase 2 binary-hygiene, ABI, vector-table, W^X, and SRAM
// footprint invariants using 100% Rust std with zero third-party crates:
// 1. Relocatable ARM ELF32 module objects (.o) emitted by llc-18 or
//    arm-none-eabi-gcc:
//    - 32-bit little-endian ELFCLASS32 (1), ELFDATA2LSB (1), ET_REL (1),
//      EM_ARM (40), and ARM EABI Version 5 flags (0x0500_0000).
//    - Strict section-level W^X (zero SHF_ALLOC sections with both SHF_WRITE
//      and SHF_EXECINSTR).
//    - Strict undefined external symbol allowlist restricting unresolved
//      imports to bowfin_rt_v2_* runtime hooks plus minimal freestanding ARM
//      EABI memory/shift helpers (rejecting printf, malloc, abort, and
//      64/128-bit software division libcalls such as __aeabi_uldivmod).
// 2. Linked freestanding Cortex-M4F executables (.elf):
//    - ELFCLASS32 (1), ELFDATA2LSB (1), ET_EXEC (2), EM_ARM (40), ARM EABI
//      Version 5 (0x0500_0000), and hard-float VFP ABI flag
//      EF_ARM_ABI_FLOAT_HARD (0x0000_0400) with zero soft-float bit.
//    - Static bare-metal image hygiene (zero PT_INTERP / PT_DYNAMIC segments)
//      and strict W^X across all PT_LOAD program headers and SHF_ALLOC sections.
//    - Architectural Cortex-M4 vector table (.isr_vector at 0x0000_0000, >= 64
//      bytes): Word 0 initial Main Stack Pointer 8-byte AAPCS aligned inside
//      Cortex-M4F SRAM (0x2000_0000..=0x2003_0000), Word 1 Reset vector with
//      Thumb bit 0 set (| 1) pointing inside .text and matching e_entry.
//    - Bounded .data + .bss static SRAM footprint confirming the 82,016-byte
//      bowfin_host_custody_session bloat is evicted from normal builds
//      (<= 4,096 bytes on normal builds; <= 98,304 bytes when --profile
//      sensor-demo is explicitly selected) with >= 8,192 bytes of stack margin.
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
const ELF32_EHDR_SIZE: usize = 52;

/// Standard 32-bit ELF program header entry size in bytes (sizeof(Elf32_Phdr)).
const ELF32_PHDR_SIZE: usize = 32;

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
const PT_LOAD: u32 = 1;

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

/// Writable section attribute flag (SHF_WRITE).
const SHF_WRITE: u32 = 0x1;

/// Memory-resident allocated section attribute flag (SHF_ALLOC).
const SHF_ALLOC: u32 = 0x2;

/// Executable machine-instruction section attribute flag (SHF_EXECINSTR).
const SHF_EXECINSTR: u32 = 0x4;

/// Special undefined section index (SHN_UNDEF).
const SHN_UNDEF: u16 = 0;

/// Base physical/virtual address of freestanding Cortex-M4F Flash (0x0000_0000).
pub const CORTEX_M4F_FLASH_ORIGIN: u32 = 0x0000_0000;

/// Freestanding Cortex-M4F Flash capacity ceiling (512 KiB = 524,288 bytes).
pub const CORTEX_M4F_FLASH_LIMIT_BYTES: u32 = 512 * 1024;

/// Base address of Cortex-M4F on-chip SRAM (0x2000_0000).
pub const CORTEX_M4F_SRAM_ORIGIN: u32 = 0x2000_0000;

/// Freestanding Cortex-M4F SRAM capacity ceiling (192 KiB = 196,608 bytes).
pub const CORTEX_M4F_SRAM_SIZE_BYTES: u32 = 192 * 1024;

/// Exclusive/top boundary of the 192 KiB Cortex-M4F SRAM region (0x2003_0000).
pub const CORTEX_M4F_SRAM_END: u32 = CORTEX_M4F_SRAM_ORIGIN + CORTEX_M4F_SRAM_SIZE_BYTES;

/// Minimum 16-entry architectural ARMv7-M vector table size in bytes (16 * 4 = 64).
const MIN_VECTOR_TABLE_BYTES: u32 = 64;

/// Maximum static SRAM (.data + .bss) permitted on normal non-sensor-demo
/// Cortex-M4F builds (4,096 bytes), proving the 82,016-byte sensor-demo custody
/// buffer is completely absent from normal executables.
pub const MAX_CORTEX_M4F_NORMAL_SRAM_BYTES: u32 = 4096;

/// Maximum static SRAM (.data + .bss) permitted when --profile sensor-demo is
/// explicitly selected (96 KiB = 98,304 bytes, reserving half of 192 KiB SRAM).
pub const MAX_CORTEX_M4F_SENSOR_DEMO_SRAM_BYTES: u32 = 96 * 1024;

/// Minimum stack headroom above static SRAM (.data + .bss) required up to
/// initial_sp in Word 0 of the Cortex-M4 vector table (8 KiB = 8,192 bytes).
pub const MIN_CORTEX_M4F_STACK_RESERVE_BYTES: u32 = 8192;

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

/// Concrete audit receipt produced by [audit_arm_elf_object_bytes] for a
/// verified relocatable 32-bit ARM EABI5 object (.o).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArmElfObjectSummary {
    pub e_flags: u32,
    pub section_count: usize,
    pub defined_symbols: BTreeSet<String>,
    pub undefined_symbols: BTreeSet<String>,
}

/// Concrete audit receipt produced by [audit_arm_cortex_m4f_elf_bytes] for a
/// verified freestanding Cortex-M4F executable (.elf).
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
struct Elf32Header {
    e_type: u16,
    e_machine: u16,
    e_version: u32,
    e_entry: u32,
    e_phoff: u32,
    e_shoff: u32,
    e_flags: u32,
    e_ehsize: u16,
    e_phentsize: u16,
    e_phnum: u16,
    e_shentsize: u16,
    e_shnum: u16,
    e_shstrndx: u16,
}

#[derive(Clone, Copy, Debug)]
struct Elf32Phdr {
    p_type: u32,
    p_offset: u32,
    p_vaddr: u32,
    p_paddr: u32,
    p_filesz: u32,
    p_memsz: u32,
    p_flags: u32,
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

fn read_u16_le(bytes: &[u8], offset: usize, label: &str, field: &str) -> Result<u16, String> {
    let end = offset
        .checked_add(2)
        .ok_or_else(|| format!("{label}: integer overflow reading {field}"))?;
    let slice = bytes
        .get(offset..end)
        .ok_or_else(|| format!("{label}: truncated ELF32 bytes reading {field} at {offset}"))?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32_le(bytes: &[u8], offset: usize, label: &str, field: &str) -> Result<u32, String> {
    let end = offset
        .checked_add(4)
        .ok_or_else(|| format!("{label}: integer overflow reading {field}"))?;
    let slice = bytes
        .get(offset..end)
        .ok_or_else(|| format!("{label}: truncated ELF32 bytes reading {field} at {offset}"))?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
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

fn parse_elf32_phdrs(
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

fn collect_symtab_symbols(
    bytes: &[u8],
    shdrs: &[Elf32Shdr],
    label: &str,
) -> Result<(BTreeSet<String>, BTreeSet<String>), String> {
    let mut defined = BTreeSet::new();
    let mut undefined = BTreeSet::new();

    for (sec_idx, sh) in shdrs.iter().enumerate() {
        if sh.sh_type != SHT_SYMTAB {
            continue;
        }
        if usize::try_from(sh.sh_entsize).ok() != Some(ELF32_SYM_SIZE) {
            return Err(format!(
                "{label}: SHT_SYMTAB section {sec_idx} has sh_entsize {}, expected {ELF32_SYM_SIZE}",
                sh.sh_entsize
            ));
        }
        let sz =
            usize::try_from(sh.sh_size).map_err(|_| format!("{label}: symtab size overflow"))?;
        if sz % ELF32_SYM_SIZE != 0 {
            return Err(format!(
                "{label}: SHT_SYMTAB section {sec_idx} size {sz} is not a multiple of {ELF32_SYM_SIZE}"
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
            let st_shndx = read_u16_le(bytes, entry_off + 14, label, "st_shndx")?;
            let name = read_strtab_entry(bytes, strtab_sh, st_name, label)?;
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

    Ok((defined, undefined))
}

/// Check whether an undefined external symbol in a compiled freestanding ARM
/// Cortex-M4F module object is permitted under the zero-libc BowfinAbiV2
/// contract (bowfin_rt_v2_* hooks or minimal freestanding ARM EABI memory and
/// 64-bit bit-shift helpers).
pub fn is_allowed_freestanding_arm_undefined_symbol(name: &str) -> bool {
    name.starts_with("bowfin_rt_v2_") || ALLOWED_FREESTANDING_ARM_COMPILER_SYMBOLS.contains(&name)
}

/// Audit a compiled relocatable 32-bit ARM EABI5 ELF object (.o) before
/// invoking the freestanding Cortex-M4F linker.
pub fn audit_arm_elf_object_bytes(
    bytes: &[u8],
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

    let (defined_symbols, undefined_symbols) = collect_symtab_symbols(bytes, &shdrs, label)?;
    for sym in &undefined_symbols {
        if !is_allowed_freestanding_arm_undefined_symbol(sym) {
            return Err(format!(
                "{label}: unauthorized undefined external ARM ELF symbol '{sym}' (only bowfin_rt_v2_* and freestanding ARM EABI memory/shift helpers are permitted)"
            ));
        }
    }

    Ok(ArmElfObjectSummary {
        e_flags: hdr.e_flags,
        section_count: shdrs.len(),
        defined_symbols,
        undefined_symbols,
    })
}

/// Audit a linked freestanding ARM Cortex-M4F executable (.elf) against ELF32,
/// EABI5 hard-float ABI, strict W^X, architectural Cortex-M4 vector-table, and
/// bounded SRAM footprint invariants before materializing the output artifact.
pub fn audit_arm_cortex_m4f_elf_bytes(
    bytes: &[u8],
    allow_sensor_demo_sram: bool,
    label: &str,
) -> Result<ArmCortexM4fElfSummary, String> {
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
                if ph.p_vaddr < CORTEX_M4F_SRAM_ORIGIN || vma_end > CORTEX_M4F_SRAM_END {
                    return Err(format!(
                        "{label}: writable PT_LOAD segment {idx} VMA [0x{:08x}..0x{vma_end:08x}] lies outside Cortex-M4F SRAM",
                        ph.p_vaddr
                    ));
                }
            } else if vma_end > CORTEX_M4F_FLASH_ORIGIN + CORTEX_M4F_FLASH_LIMIT_BYTES {
                return Err(format!(
                    "{label}: read-only/executable PT_LOAD segment {idx} VMA [0x{:08x}..0x{vma_end:08x}] exceeds 512 KiB Flash ceiling",
                    ph.p_vaddr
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
            if lma_end > CORTEX_M4F_FLASH_ORIGIN + CORTEX_M4F_FLASH_LIMIT_BYTES {
                return Err(format!(
                    "{label}: PT_LOAD segment {idx} Flash LMA [0x{:08x}..0x{lma_end:08x}] exceeds 512 KiB Flash ceiling",
                    ph.p_paddr
                ));
            }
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
    if flash_load_bytes > CORTEX_M4F_FLASH_LIMIT_BYTES {
        return Err(format!(
            "{label}: Flash load footprint ({flash_load_bytes} bytes) exceeds 512 KiB ceiling ({CORTEX_M4F_FLASH_LIMIT_BYTES} bytes)"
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
            if sh.sh_addr < CORTEX_M4F_SRAM_ORIGIN || vma_end > CORTEX_M4F_SRAM_END {
                return Err(format!(
                    "{label}: writable allocated section '{sec_name}' [0x{:08x}..0x{vma_end:08x}] lies outside Cortex-M4F SRAM [0x{CORTEX_M4F_SRAM_ORIGIN:08x}..0x{CORTEX_M4F_SRAM_END:08x}]",
                    sh.sh_addr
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
    if isr.sh_addr != CORTEX_M4F_FLASH_ORIGIN {
        return Err(format!(
            "{label}: .isr_vector must reside at Flash origin 0x{CORTEX_M4F_FLASH_ORIGIN:08x}, found 0x{:08x}",
            isr.sh_addr
        ));
    }
    if isr.sh_size < MIN_VECTOR_TABLE_BYTES {
        return Err(format!(
            "{label}: .isr_vector size ({} bytes) is smaller than 16 architectural vectors ({MIN_VECTOR_TABLE_BYTES} bytes)",
            isr.sh_size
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
    if text_end > CORTEX_M4F_FLASH_ORIGIN + CORTEX_M4F_FLASH_LIMIT_BYTES {
        return Err(format!(
            "{label}: .text end 0x{text_end:08x} exceeds 512 KiB Flash ceiling"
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
    if initial_sp <= CORTEX_M4F_SRAM_ORIGIN || initial_sp > CORTEX_M4F_SRAM_END {
        return Err(format!(
            "{label}: Cortex-M4 vector Word 0 initial SP (0x{initial_sp:08x}) lies outside SRAM (0x{CORTEX_M4F_SRAM_ORIGIN:08x}..=0x{CORTEX_M4F_SRAM_END:08x}]"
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

    // Verify segment-to-section correspondence so neither .isr_vector nor
    // Reset_Handler can reside in unmapped file bytes outside PT_LOAD segments.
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

    let reset_covered_by_exec_load = phdrs.iter().any(|ph| {
        if ph.p_type != PT_LOAD || (ph.p_flags & PF_X) == 0 || (ph.p_flags & PF_W) != 0 {
            return false;
        }
        let Some(seg_end) = ph.p_vaddr.checked_add(ph.p_filesz) else {
            return false;
        };
        reset_addr >= ph.p_vaddr && reset_addr.saturating_add(2) <= seg_end
    });
    if !reset_covered_by_exec_load {
        return Err(format!(
            "{label}: Reset handler address 0x{reset_addr:08x} is not covered by an executable Flash PT_LOAD segment"
        ));
    }

    let max_sram_allowed = if allow_sensor_demo_sram {
        MAX_CORTEX_M4F_SENSOR_DEMO_SRAM_BYTES
    } else {
        MAX_CORTEX_M4F_NORMAL_SRAM_BYTES
    };
    if sram_static_bytes > max_sram_allowed {
        return Err(format!(
            "{label}: static SRAM footprint (.data + .bss = {sram_static_bytes} bytes) exceeds Cortex-M4F ceiling ({max_sram_allowed} bytes)"
        ));
    }

    let min_sp_floor = CORTEX_M4F_SRAM_ORIGIN
        .checked_add(sram_static_bytes)
        .and_then(|v| v.checked_add(MIN_CORTEX_M4F_STACK_RESERVE_BYTES))
        .ok_or_else(|| format!("{label}: SRAM stack-floor calculation overflow"))?;
    if initial_sp < min_sp_floor {
        return Err(format!(
            "{label}: initial SP 0x{initial_sp:08x} leaves fewer than {MIN_CORTEX_M4F_STACK_RESERVE_BYTES} bytes of stack above static SRAM ({sram_static_bytes} bytes)"
        ));
    }

    let (defined_symbols, undefined_symbols) = collect_symtab_symbols(bytes, &shdrs, label)?;
    if !undefined_symbols.is_empty() {
        let first_undef = undefined_symbols.iter().next().cloned().unwrap_or_default();
        return Err(format!(
            "{label}: linked freestanding Cortex-M4F executable contains unresolved symbol '{first_undef}'"
        ));
    }
    if !allow_sensor_demo_sram && defined_symbols.contains("bowfin_host_custody_session") {
        return Err(format!(
            "{label}: normal non-sensor-demo Cortex-M4F executable must not link bowfin_host_custody_session"
        ));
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

#[cfg(test)]
pub(in crate::execution) mod tests {
    use super::{
        audit_arm_cortex_m4f_elf_bytes, audit_arm_elf_object_bytes, CORTEX_M4F_FLASH_ORIGIN,
        CORTEX_M4F_SRAM_END, CORTEX_M4F_SRAM_ORIGIN, EF_ARM_ABI_FLOAT_HARD, EF_ARM_ABI_FLOAT_SOFT,
        EF_ARM_EABI_VER5, ELF32_EHDR_SIZE, ELF32_PHDR_SIZE, ELF32_SHDR_SIZE, ELF32_SYM_SIZE,
        ELFCLASS32, ELFDATA2LSB, EM_ARM, ET_EXEC, ET_REL, EV_CURRENT,
        MAX_CORTEX_M4F_NORMAL_SRAM_BYTES, PF_W, PF_X, PT_INTERP, PT_LOAD, SHF_ALLOC, SHF_EXECINSTR,
        SHF_WRITE, SHN_UNDEF, SHT_NOBITS, SHT_PROGBITS, SHT_STRTAB, SHT_SYMTAB,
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

    /// Build a synthetic 32-bit ARM EABI5 relocatable ELF object (.o) for unit
    /// and driver fail-closed tests. Each symbol tuple is (name, defined).
    pub(in crate::execution) fn build_synthetic_arm_elf_object(
        e_flags: u32,
        text_sh_flags: u32,
        symbols: &[(&str, bool)],
    ) -> Vec<u8> {
        let (shstrtab, sh_name_offs) = append_strtab(&[".text", ".symtab", ".strtab", ".shstrtab"]);
        let sym_names: Vec<&str> = symbols.iter().map(|(n, _)| *n).collect();
        let (strtab, sym_name_offs) = append_strtab(&sym_names);

        let text_payload: [u8; 4] = [0x70, 0x47, 0x00, 0xBF]; // bx lr; nop (Thumb)

        let mut symtab = vec![0u8; ELF32_SYM_SIZE]; // index 0 STN_UNDEF
        for ((_, is_defined), &name_off) in symbols.iter().zip(sym_name_offs.iter()) {
            push_u32(&mut symtab, name_off);
            push_u32(&mut symtab, if *is_defined { 1 } else { 0 }); // st_value
            push_u32(&mut symtab, 4); // st_size
            symtab.push(0x12); // STB_GLOBAL << 4 | STT_FUNC
            symtab.push(0); // st_other
            push_u16(&mut symtab, if *is_defined { 1 } else { SHN_UNDEF });
        }

        let text_off = ELF32_EHDR_SIZE;
        let symtab_off = text_off + text_payload.len();
        let strtab_off = symtab_off + symtab.len();
        let shstrtab_off = strtab_off + strtab.len();
        let shoff = shstrtab_off + shstrtab.len();

        let mut out = Vec::new();
        out.extend_from_slice(&[0x7F, b'E', b'L', b'F', ELFCLASS32, ELFDATA2LSB, EV_CURRENT]);
        out.extend_from_slice(&[0u8; 9]);
        push_u16(&mut out, ET_REL);
        push_u16(&mut out, EM_ARM);
        push_u32(&mut out, u32::from(EV_CURRENT));
        push_u32(&mut out, 0); // e_entry
        push_u32(&mut out, 0); // e_phoff
        push_u32(&mut out, u32::try_from(shoff).unwrap());
        push_u32(&mut out, e_flags);
        push_u16(&mut out, u16::try_from(ELF32_EHDR_SIZE).unwrap());
        push_u16(&mut out, 0); // e_phentsize
        push_u16(&mut out, 0); // e_phnum
        push_u16(&mut out, u16::try_from(ELF32_SHDR_SIZE).unwrap());
        push_u16(&mut out, 5); // null + .text + .symtab + .strtab + .shstrtab
        push_u16(&mut out, 4); // .shstrtab index
        assert_eq!(out.len(), ELF32_EHDR_SIZE);

        out.extend_from_slice(&text_payload);
        out.extend_from_slice(&symtab);
        out.extend_from_slice(&strtab);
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
            push_u32(buf, 0); // sh_info
            push_u32(buf, 4); // sh_addralign
            push_u32(buf, entsize);
        };

        // 0: SHT_NULL
        out.extend_from_slice(&[0u8; ELF32_SHDR_SIZE]);
        // 1: .text
        push_shdr(
            &mut out,
            sh_name_offs[0],
            SHT_PROGBITS,
            text_sh_flags,
            0,
            text_off,
            text_payload.len(),
            0,
            0,
        );
        // 2: .symtab (links to 3: .strtab)
        push_shdr(
            &mut out,
            sh_name_offs[1],
            SHT_SYMTAB,
            0,
            0,
            symtab_off,
            symtab.len(),
            3,
            u32::try_from(ELF32_SYM_SIZE).unwrap(),
        );
        // 3: .strtab
        push_shdr(
            &mut out,
            sh_name_offs[2],
            SHT_STRTAB,
            0,
            0,
            strtab_off,
            strtab.len(),
            0,
            0,
        );
        // 4: .shstrtab
        push_shdr(
            &mut out,
            sh_name_offs[3],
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

    /// Configuration parameters for synthesizing a linked Cortex-M4F ELF32
    /// executable in unit and driver tests (concrete struct per TC-001).
    pub(in crate::execution) struct SyntheticCortexM4fElfSpec<'a> {
        pub e_flags: u32,
        pub e_entry: u32,
        pub initial_sp: u32,
        pub reset_vector: u32,
        pub flash_p_flags: u32,
        pub sram_p_flags: u32,
        pub include_pt_interp: bool,
        pub bss_size: u32,
        pub defined_symbols: &'a [&'a str],
    }

    impl<'a> SyntheticCortexM4fElfSpec<'a> {
        pub(in crate::execution) fn compliant_default() -> Self {
            Self {
                e_flags: EF_ARM_EABI_VER5 | EF_ARM_ABI_FLOAT_HARD,
                e_entry: 0x0000_0041,
                initial_sp: CORTEX_M4F_SRAM_END,
                reset_vector: 0x0000_0041,
                flash_p_flags: PF_R | PF_X,
                sram_p_flags: PF_R | PF_W,
                include_pt_interp: false,
                bss_size: 16,
                defined_symbols: &["Reset_Handler", "bowfin_v2_module_meta"],
            }
        }
    }

    /// Build a synthetic linked Cortex-M4F ELF32 executable from spec.
    pub(in crate::execution) fn build_synthetic_cortex_m4f_elf(
        spec: &SyntheticCortexM4fElfSpec<'_>,
    ) -> Vec<u8> {
        let (shstrtab, sh_name_offs) = append_strtab(&[
            ".isr_vector",
            ".text",
            ".bss",
            ".symtab",
            ".strtab",
            ".shstrtab",
        ]);
        let (strtab, sym_name_offs) = append_strtab(spec.defined_symbols);

        let mut symtab = vec![0u8; ELF32_SYM_SIZE];
        for &name_off in &sym_name_offs {
            push_u32(&mut symtab, name_off);
            push_u32(&mut symtab, 0x0000_0041);
            push_u32(&mut symtab, 4);
            symtab.push(0x12);
            symtab.push(0);
            push_u16(&mut symtab, 2); // defined in .text
        }

        let phnum: u16 = if spec.include_pt_interp { 3 } else { 2 };
        let phoff = ELF32_EHDR_SIZE;
        let isr_off = phoff + usize::from(phnum) * ELF32_PHDR_SIZE;
        let isr_size = 64usize;
        let text_off = isr_off + isr_size;
        let text_bytes = [0x70u8, 0x47, 0x00, 0xBF, 0x30, 0xBF, 0xFE, 0xE7]; // 8 bytes
        let symtab_off = text_off + text_bytes.len();
        let strtab_off = symtab_off + symtab.len();
        let shstrtab_off = strtab_off + strtab.len();
        let shoff = shstrtab_off + shstrtab.len();

        let flash_filesz = u32::try_from(isr_size + text_bytes.len()).unwrap();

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
        push_u16(&mut out, 7); // null + 6 named sections
        push_u16(&mut out, 6); // .shstrtab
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
            push_u32(buf, 0x1000); // p_align
        };

        // Program header 0: Flash (.isr_vector + .text)
        push_phdr(
            &mut out,
            PT_LOAD,
            isr_off,
            CORTEX_M4F_FLASH_ORIGIN,
            CORTEX_M4F_FLASH_ORIGIN,
            flash_filesz,
            flash_filesz,
            spec.flash_p_flags,
        );
        // Program header 1: SRAM (.bss NOLOAD)
        push_phdr(
            &mut out,
            PT_LOAD,
            text_off + text_bytes.len(),
            CORTEX_M4F_SRAM_ORIGIN,
            CORTEX_M4F_SRAM_ORIGIN,
            0,
            spec.bss_size,
            spec.sram_p_flags,
        );
        if spec.include_pt_interp {
            push_phdr(&mut out, PT_INTERP, isr_off, 0, 0, 4, 4, PF_R);
        }
        assert_eq!(out.len(), isr_off);

        // .isr_vector payload (64 bytes = 16 words)
        let mut isr = Vec::with_capacity(isr_size);
        push_u32(&mut isr, spec.initial_sp);
        push_u32(&mut isr, spec.reset_vector);
        for _ in 2..16 {
            push_u32(&mut isr, 0x0000_0045);
        }
        out.extend_from_slice(&isr);
        out.extend_from_slice(&text_bytes);
        out.extend_from_slice(&symtab);
        out.extend_from_slice(&strtab);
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
        // 1: .isr_vector at 0x0000_0000 (64 bytes)
        push_shdr(
            &mut out,
            sh_name_offs[0],
            SHT_PROGBITS,
            SHF_ALLOC,
            0x0000_0000,
            isr_off,
            64,
            0,
            0,
        );
        // 2: .text at 0x0000_0040 (8 bytes)
        push_shdr(
            &mut out,
            sh_name_offs[1],
            SHT_PROGBITS,
            SHF_ALLOC | SHF_EXECINSTR,
            0x0000_0040,
            text_off,
            u32::try_from(text_bytes.len()).unwrap(),
            0,
            0,
        );
        // 3: .bss at 0x2000_0000 (spec.bss_size bytes)
        push_shdr(
            &mut out,
            sh_name_offs[2],
            SHT_NOBITS,
            SHF_ALLOC | SHF_WRITE,
            CORTEX_M4F_SRAM_ORIGIN,
            symtab_off,
            spec.bss_size,
            0,
            0,
        );
        // 4: .symtab (links to 5: .strtab)
        push_shdr(
            &mut out,
            sh_name_offs[3],
            SHT_SYMTAB,
            0,
            0,
            symtab_off,
            u32::try_from(symtab.len()).unwrap(),
            5,
            u32::try_from(ELF32_SYM_SIZE).unwrap(),
        );
        // 5: .strtab
        push_shdr(
            &mut out,
            sh_name_offs[4],
            SHT_STRTAB,
            0,
            0,
            strtab_off,
            u32::try_from(strtab.len()).unwrap(),
            0,
            0,
        );
        // 6: .shstrtab
        push_shdr(
            &mut out,
            sh_name_offs[5],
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
        // 1. Valid relocatable ARM EABI5 object passes with bowfin_rt_v2_* and __aeabi_memcpy4.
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

        // 1b. Unauthorized raw libc or 64-bit software division libcalls fail closed.
        for banned_sym in ["printf", "malloc", "__aeabi_uldivmod", "__udivmodti4"] {
            let bad_sym_obj = build_synthetic_arm_elf_object(
                EF_ARM_EABI_VER5,
                SHF_ALLOC | SHF_EXECINSTR,
                &[("bowfin_rt_v2_charge_fuel", false), (banned_sym, false)],
            );
            let err = audit_arm_elf_object_bytes(&bad_sym_obj, "bad_sym.o")
                .expect_err("banned undefined ARM symbol must fail closed");
            assert!(err.contains(banned_sym), "{err}");
            assert!(!err.as_bytes().contains(&0x60));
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

        // 2. Compliant linked Cortex-M4F executable passes with zero backticks.
        let ok_spec = SyntheticCortexM4fElfSpec::compliant_default();
        let ok_elf = build_synthetic_cortex_m4f_elf(&ok_spec);
        let elf_sum = audit_arm_cortex_m4f_elf_bytes(&ok_elf, false, "ok_cm4f.elf")
            .expect("compliant Cortex-M4F ELF32 executable must pass");
        assert_eq!(elf_sum.initial_sp, CORTEX_M4F_SRAM_END);
        assert_eq!(elf_sum.reset_vector, 0x0000_0041);
        assert_eq!(elf_sum.bss_bytes, 16);
        assert_eq!(elf_sum.sram_static_bytes, 16);

        // 2b. ELFCLASS64 (2), big-endian (2), wrong machine, missing hard-float, and soft-float fail closed.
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

        // 2d. Vector table rejections: unaligned SP, SP outside SRAM, missing Thumb bit, Reset outside .text.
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

        // 2e. 82,016-byte sensor-demo SRAM bloat is rejected on normal builds and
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

        // 2f. Even under small .bss, linking bowfin_host_custody_session symbol in a
        //     normal non-sensor-demo build fails closed.
        let leaked_sym = build_synthetic_cortex_m4f_elf(&SyntheticCortexM4fElfSpec {
            defined_symbols: &["Reset_Handler", "bowfin_host_custody_session"],
            ..SyntheticCortexM4fElfSpec::compliant_default()
        });
        assert!(
            audit_arm_cortex_m4f_elf_bytes(&leaked_sym, false, "leaked_sym.elf")
                .unwrap_err()
                .contains("bowfin_host_custody_session")
        );
        let _ = CORTEX_M4F_SRAM_ORIGIN;
    }
}
