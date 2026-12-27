// Pure-Rust PE32+ executable and AMD64 COFF object hardening and symbol auditor
// for Target #2 (x86_64-pc-windows-gnu, Phase 2 of Issue #255).
//
// Enforces:
// 1. PE32+ standalone executable validation: DOS MZ header, PE signature,
//    IMAGE_FILE_MACHINE_AMD64 (0x8664), executable non-DLL file characteristics,
//    PE32+ optional-header magic (0x020B), non-zero AddressOfEntryPoint,
//    Windows CUI console subsystem (IMAGE_SUBSYSTEM_WINDOWS_CUI = 3), mandatory
//    Windows exploit-mitigation flags (HIGH_ENTROPY_VA 0x0020, DYNAMIC_BASE
//    0x0040, NX_COMPAT 0x0100), non-writable executable sections (W^X), absence
//    of delay-loaded DLL imports (DataDirectory[DELAY_IMPORT] index 13 must have
//    zero RVA and zero size), section-bounded multi-byte RVA reads that cannot
//    spill into raw disk slack, and an OS-only DLL import allowlist rejecting
//    dynamic MinGW or MSVC toolchain runtime redistributables
//    (libgcc_s_seh-1.dll, libwinpthread-1.dll, libstdc++-6.dll, vcruntime*,
//    msvcp*, ucrtbased.dll).
// 2. AMD64 COFF relocatable object (.o / .obj) validation: 20-byte COFF header
//    with IMAGE_FILE_MACHINE_AMD64 (0x8664) and zero optional header, COFF
//    section-header table bounds and W^X enforcement across all declared
//    sections, symbol-table non-overlap against the COFF header and section
//    headers, and full COFF symbol-table and string-table inspection proving
//    every undefined external symbol starts with bowfin_rt_v2_ or equals the
//    Win64 stack-probe helper ___chkstk_ms.
//
// Every struct in this module uses concrete scalar fields with zero generic
// parameters to satisfy TC-001 (scripts/verify-rustc-164250.py).

// COFF machine identifier for 64-bit x86-64 / AMD64 images and objects.
const IMAGE_FILE_MACHINE_AMD64: u16 = 0x8664;

// COFF file characteristic marking a linked executable image.
const IMAGE_FILE_EXECUTABLE_IMAGE: u16 = 0x0002;

// COFF file characteristic marking a dynamic-link library (.dll).
const IMAGE_FILE_DLL: u16 = 0x2000;

// Optional-header magic for 64-bit PE32+ images.
const PE32_PLUS_OPTIONAL_HDR_MAGIC: u16 = 0x020B;

// Windows character-mode console subsystem identifier (CUI).
const IMAGE_SUBSYSTEM_WINDOWS_CUI: u16 = 3;

// PE DllCharacteristics bit enabling 64-bit High-Entropy ASLR.
const IMAGE_DLLCHARACTERISTICS_HIGH_ENTROPY_VA: u16 = 0x0020;

// PE DllCharacteristics bit enabling dynamic relocation / ASLR.
const IMAGE_DLLCHARACTERISTICS_DYNAMIC_BASE: u16 = 0x0040;

// PE DllCharacteristics bit enabling Data Execution Prevention (DEP / NX).
const IMAGE_DLLCHARACTERISTICS_NX_COMPAT: u16 = 0x0100;

// PE section characteristic marking executable code.
const IMAGE_SCN_MEM_EXECUTE: u32 = 0x2000_0000;

// PE section characteristic marking writable data.
const IMAGE_SCN_MEM_WRITE: u32 = 0x8000_0000;

// COFF storage class for external (defined or undefined) symbols.
const IMAGE_SYM_CLASS_EXTERNAL: u8 = 2;

// COFF storage class for weak external symbols.
const IMAGE_SYM_CLASS_WEAK_EXTERNAL: u8 = 105;

// Byte width of a single COFF section header record.
const COFF_SECTION_HEADER_BYTES: usize = 40;

// Byte width of a single COFF symbol table entry.
const COFF_SYMBOL_RECORD_BYTES: usize = 18;

// Byte width of a single PE IMAGE_IMPORT_DESCRIPTOR entry.
const PE_IMPORT_DESCRIPTOR_BYTES: usize = 20;

// DataDirectory index for delay-loaded DLL import descriptors.
const PE_DATA_DIRECTORY_DELAY_IMPORT_INDEX: u32 = 13;

// Minimum PE32+ OptionalHeader64 byte size required to hold DataDirectory[13]
// (112-byte fixed PE32+ optional header prefix + 14 * 8-byte directory entries).
const PE32_PLUS_OPT_HDR_MIN_FOR_DELAY_IMPORT: usize = 224;

// Defensive ceiling on PE and COFF sections accepted in a Bowfin artifact.
const MAX_PE_SECTIONS: usize = 96;

// Defensive ceiling on imported DLL descriptors scanned in a PE import table.
const MAX_PE_IMPORT_DESCRIPTORS: usize = 256;

// Defensive ceiling on ASCII byte length of an imported Windows DLL filename.
const MAX_PE_DLL_NAME_BYTES: usize = 128;

// Concrete RVA-to-file-offset mapping entry extracted from a PE section header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PeSectionMapping {
    virtual_address: u32,
    mapped_span: u32,
    raw_data_size: u32,
    raw_data_ptr: u32,
}

// Validated raw-file slice window resolved from a PE Relative Virtual Address,
// bounded strictly by both the matched section's initialized raw_data_size and
// its logical mapped_span so multi-byte reads never cross into raw disk slack.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PeSectionWindow {
    file_offset: usize,
    available_bytes: usize,
}

// Read a little-endian u16 from bytes at offset, failing closed on out-of-bounds.
fn read_u16_le(bytes: &[u8], offset: usize, label: &str, field: &str) -> Result<u16, String> {
    let end = offset
        .checked_add(2)
        .ok_or_else(|| format!("{label}: integer overflow reading {field}"))?;
    let slice = bytes
        .get(offset..end)
        .ok_or_else(|| format!("{label}: truncated image reading {field} at offset {offset}"))?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

// Read a little-endian i16 from bytes at offset, failing closed on out-of-bounds.
fn read_i16_le(bytes: &[u8], offset: usize, label: &str, field: &str) -> Result<i16, String> {
    let raw = read_u16_le(bytes, offset, label, field)?;
    Ok(i16::from_le_bytes(raw.to_le_bytes()))
}

// Read a little-endian u32 from bytes at offset, failing closed on out-of-bounds.
fn read_u32_le(bytes: &[u8], offset: usize, label: &str, field: &str) -> Result<u32, String> {
    let end = offset
        .checked_add(4)
        .ok_or_else(|| format!("{label}: integer overflow reading {field}"))?;
    let slice = bytes
        .get(offset..end)
        .ok_or_else(|| format!("{label}: truncated image reading {field} at offset {offset}"))?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

// Translate a non-zero PE Relative Virtual Address (RVA) into a validated raw
// file byte offset together with the exact remaining initialized byte budget
// inside that section (min(raw_data_size - delta, mapped_span - delta)).
fn resolve_rva_window(
    rva: u32,
    sections: &[PeSectionMapping],
    total_len: usize,
    label: &str,
    purpose: &str,
) -> Result<PeSectionWindow, String> {
    for sec in sections {
        if rva < sec.virtual_address {
            continue;
        }
        let delta = rva - sec.virtual_address;
        if delta < sec.mapped_span {
            if delta >= sec.raw_data_size {
                return Err(format!(
                    "{label}: {purpose} RVA 0x{rva:x} points into uninitialized virtual padding"
                ));
            }
            let file_offset = (sec.raw_data_ptr as usize)
                .checked_add(delta as usize)
                .ok_or_else(|| format!("{label}: {purpose} file offset overflow"))?;
            if file_offset >= total_len {
                return Err(format!(
                    "{label}: {purpose} file offset {file_offset} exceeds image size {total_len}"
                ));
            }
            let rem_raw = (sec.raw_data_size - delta) as usize;
            let rem_mapped = (sec.mapped_span - delta) as usize;
            let rem_file = total_len - file_offset;
            let available_bytes = rem_raw.min(rem_mapped).min(rem_file);
            return Ok(PeSectionWindow {
                file_offset,
                available_bytes,
            });
        }
    }
    Err(format!(
        "{label}: unmapped {purpose} RVA 0x{rva:x} outside all PE sections"
    ))
}

// Check whether an imported DLL filename belongs strictly to the Windows OS
// system and Universal/MSVCRT C runtime surface permitted for standalone
// Phase 2 executables (rejecting MinGW libgcc/winpthread/libstdc++ and MSVC
// vcruntime/msvcp/debug redistributable DLLs).
pub fn is_allowed_windows_os_dll(dll_name: &str) -> bool {
    let lower = dll_name.to_ascii_lowercase();
    if lower == "kernel32.dll" || lower == "msvcrt.dll" || lower == "ntdll.dll" {
        return true;
    }
    if let Some(rest) = lower.strip_prefix("api-ms-win-crt-") {
        if let Some(middle) = rest.strip_suffix(".dll") {
            return !middle.is_empty()
                && middle
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        }
    }
    false
}

/// Audit a linked 64-bit Windows PE32+ standalone executable image in memory.
///
/// Verifies DOS and PE signatures, AMD64 machine type, executable non-DLL
/// characteristics, PE32+ optional header magic, non-zero entry point RVA,
/// Windows CUI console subsystem, mandatory exploit-mitigation flags
/// (HIGH_ENTROPY_VA, DYNAMIC_BASE, NX_COMPAT), absence of delay-loaded DLL
/// imports, W^X section permissions, and section-bounded OS-only DLL imports.
/// Returns the list of imported DLL names in import directory order on success.
pub fn audit_pe_coff_executable_bytes(bytes: &[u8], label: &str) -> Result<Vec<String>, String> {
    if bytes.len() < 64 {
        return Err(format!(
            "{label}: file size {} is smaller than 64-byte DOS header",
            bytes.len()
        ));
    }
    if &bytes[0..2] != b"MZ" {
        return Err(format!("{label}: missing DOS MZ header signature"));
    }

    let pe_offset = read_u32_le(bytes, 0x3C, label, "e_lfanew")? as usize;
    let coff_end = pe_offset
        .checked_add(24)
        .ok_or_else(|| format!("{label}: e_lfanew offset overflow"))?;
    if coff_end > bytes.len() {
        return Err(format!(
            "{label}: PE header offset {pe_offset} exceeds image size {}",
            bytes.len()
        ));
    }
    if &bytes[pe_offset..pe_offset + 4] != b"PE\0\0" {
        return Err(format!("{label}: missing PE\\0\\0 header signature"));
    }

    let machine = read_u16_le(bytes, pe_offset + 4, label, "Machine")?;
    if machine != IMAGE_FILE_MACHINE_AMD64 {
        return Err(format!(
            "{label}: expected AMD64 Machine 0x{IMAGE_FILE_MACHINE_AMD64:04x}, got 0x{machine:04x}"
        ));
    }

    let num_sections = read_u16_le(bytes, pe_offset + 6, label, "NumberOfSections")? as usize;
    if num_sections == 0 || num_sections > MAX_PE_SECTIONS {
        return Err(format!(
            "{label}: invalid PE section count {num_sections} (expected 1..={MAX_PE_SECTIONS})"
        ));
    }

    let opt_header_size =
        read_u16_le(bytes, pe_offset + 20, label, "SizeOfOptionalHeader")? as usize;
    if opt_header_size < 128 {
        return Err(format!(
            "{label}: PE32+ SizeOfOptionalHeader {opt_header_size} is smaller than 128 bytes"
        ));
    }

    let characteristics = read_u16_le(bytes, pe_offset + 22, label, "Characteristics")?;
    if (characteristics & IMAGE_FILE_EXECUTABLE_IMAGE) == 0 {
        return Err(format!(
            "{label}: PE image lacks IMAGE_FILE_EXECUTABLE_IMAGE characteristic (0x{characteristics:04x})"
        ));
    }
    if (characteristics & IMAGE_FILE_DLL) != 0 {
        return Err(format!(
            "{label}: expected standalone PE executable, but IMAGE_FILE_DLL is set (0x{characteristics:04x})"
        ));
    }

    let opt = pe_offset + 24;
    let sec_table = opt
        .checked_add(opt_header_size)
        .ok_or_else(|| format!("{label}: optional header end overflow"))?;
    let sec_bytes = num_sections
        .checked_mul(COFF_SECTION_HEADER_BYTES)
        .ok_or_else(|| format!("{label}: section header table byte size overflow"))?;
    let sec_end = sec_table
        .checked_add(sec_bytes)
        .ok_or_else(|| format!("{label}: section header table end overflow"))?;
    if sec_end > bytes.len() {
        return Err(format!(
            "{label}: section header table end {sec_end} exceeds image size {}",
            bytes.len()
        ));
    }

    let opt_magic = read_u16_le(bytes, opt, label, "OptionalHeader.Magic")?;
    if opt_magic != PE32_PLUS_OPTIONAL_HDR_MAGIC {
        return Err(format!(
            "{label}: expected PE32+ magic 0x{PE32_PLUS_OPTIONAL_HDR_MAGIC:04x}, got 0x{opt_magic:04x}"
        ));
    }

    // Standalone PE32+ executables must specify a non-zero entry point RVA and
    // target the Windows character-mode console subsystem (CUI = 3).
    let entry_point_rva =
        read_u32_le(bytes, opt + 16, label, "OptionalHeader.AddressOfEntryPoint")?;
    if entry_point_rva == 0 {
        return Err(format!(
            "{label}: PE executable has zero AddressOfEntryPoint"
        ));
    }

    let subsystem = read_u16_le(bytes, opt + 68, label, "OptionalHeader.Subsystem")?;
    if subsystem != IMAGE_SUBSYSTEM_WINDOWS_CUI {
        return Err(format!(
            "{label}: expected Windows CUI console subsystem {IMAGE_SUBSYSTEM_WINDOWS_CUI}, got {subsystem}"
        ));
    }

    let dll_chars = read_u16_le(bytes, opt + 70, label, "OptionalHeader.DllCharacteristics")?;
    for (flag, flag_name) in [
        (IMAGE_DLLCHARACTERISTICS_NX_COMPAT, "NX_COMPAT"),
        (IMAGE_DLLCHARACTERISTICS_DYNAMIC_BASE, "DYNAMIC_BASE"),
        (IMAGE_DLLCHARACTERISTICS_HIGH_ENTROPY_VA, "HIGH_ENTROPY_VA"),
    ] {
        if (dll_chars & flag) == 0 {
            return Err(format!(
                "{label}: PE executable missing required hardening flag {flag_name} (DllCharacteristics=0x{dll_chars:04x})"
            ));
        }
    }

    let num_dirs = read_u32_le(bytes, opt + 108, label, "NumberOfRvaAndSizes")?;
    if num_dirs < 2 {
        return Err(format!(
            "{label}: PE NumberOfRvaAndSizes {num_dirs} does not include Import Table entry"
        ));
    }
    let import_rva = read_u32_le(
        bytes,
        opt + 120,
        label,
        "DataDirectory[IMPORT].VirtualAddress",
    )?;

    // Reject delay-loaded DLL imports (DataDirectory[13] at opt + 216) so
    // non-system runtime DLLs cannot bypass DataDirectory[IMPORT] auditing.
    if num_dirs > PE_DATA_DIRECTORY_DELAY_IMPORT_INDEX {
        if opt_header_size < PE32_PLUS_OPT_HDR_MIN_FOR_DELAY_IMPORT {
            return Err(format!(
                "{label}: PE32+ SizeOfOptionalHeader {opt_header_size} is smaller than {PE32_PLUS_OPT_HDR_MIN_FOR_DELAY_IMPORT} bytes required for NumberOfRvaAndSizes {num_dirs}"
            ));
        }
        let delay_import_rva = read_u32_le(
            bytes,
            opt + 216,
            label,
            "DataDirectory[DELAY_IMPORT].VirtualAddress",
        )?;
        let delay_import_size =
            read_u32_le(bytes, opt + 220, label, "DataDirectory[DELAY_IMPORT].Size")?;
        if delay_import_rva != 0 || delay_import_size != 0 {
            return Err(format!(
                "{label}: PE executable has non-zero DataDirectory[DELAY_IMPORT] (rva=0x{delay_import_rva:x}, size={delay_import_size}); delay-loaded DLL imports are forbidden"
            ));
        }
    }

    let mut sections = Vec::with_capacity(num_sections);
    for idx in 0..num_sections {
        let sh = sec_table + idx * COFF_SECTION_HEADER_BYTES;
        let virtual_size = read_u32_le(bytes, sh + 8, label, "Section.VirtualSize")?;
        let virtual_address = read_u32_le(bytes, sh + 12, label, "Section.VirtualAddress")?;
        let raw_data_size = read_u32_le(bytes, sh + 16, label, "Section.SizeOfRawData")?;
        let raw_data_ptr = read_u32_le(bytes, sh + 20, label, "Section.PointerToRawData")?;
        let sec_chars = read_u32_le(bytes, sh + 36, label, "Section.Characteristics")?;

        if (sec_chars & IMAGE_SCN_MEM_EXECUTE) != 0 && (sec_chars & IMAGE_SCN_MEM_WRITE) != 0 {
            return Err(format!(
                "{label}: section {idx} violates W^X with both EXECUTE and WRITE flags (0x{sec_chars:08x})"
            ));
        }
        if raw_data_size > 0 {
            let raw_end = (raw_data_ptr as usize)
                .checked_add(raw_data_size as usize)
                .ok_or_else(|| format!("{label}: section {idx} raw range overflow"))?;
            if raw_end > bytes.len() {
                return Err(format!(
                    "{label}: section {idx} raw data end {raw_end} exceeds image size {}",
                    bytes.len()
                ));
            }
        }

        // Preserve exact logical section span when VirtualSize is populated so
        // RVA window checks cannot read past VirtualSize into disk-alignment slack.
        let mapped_span = if virtual_size > 0 {
            virtual_size
        } else {
            raw_data_size
        };

        sections.push(PeSectionMapping {
            virtual_address,
            mapped_span,
            raw_data_size,
            raw_data_ptr,
        });
    }

    if import_rva == 0 {
        return Err(format!(
            "{label}: missing PE import directory (DataDirectory[IMPORT].VirtualAddress is 0)"
        ));
    }

    let mut imported_dlls = Vec::new();
    let mut terminated = false;
    for desc_idx in 0..=MAX_PE_IMPORT_DESCRIPTORS {
        let desc_rva = import_rva
            .checked_add((desc_idx * PE_IMPORT_DESCRIPTOR_BYTES) as u32)
            .ok_or_else(|| format!("{label}: import descriptor RVA overflow"))?;
        let desc_win =
            resolve_rva_window(desc_rva, &sections, bytes.len(), label, "import descriptor")?;
        if desc_win.available_bytes < PE_IMPORT_DESCRIPTOR_BYTES {
            return Err(format!(
                "{label}: import descriptor {desc_idx} at RVA 0x{desc_rva:x} crosses section initialized boundary (only {} initialized bytes remain, need {PE_IMPORT_DESCRIPTOR_BYTES})",
                desc_win.available_bytes
            ));
        }
        let desc_off = desc_win.file_offset;

        let orig_thunk = read_u32_le(bytes, desc_off, label, "OriginalFirstThunk")?;
        let timestamp = read_u32_le(bytes, desc_off + 4, label, "TimeDateStamp")?;
        let forwarder = read_u32_le(bytes, desc_off + 8, label, "ForwarderChain")?;
        let name_rva = read_u32_le(bytes, desc_off + 12, label, "Name")?;
        let first_thunk = read_u32_le(bytes, desc_off + 16, label, "FirstThunk")?;

        if orig_thunk == 0 && timestamp == 0 && forwarder == 0 && name_rva == 0 && first_thunk == 0
        {
            terminated = true;
            break;
        }
        if desc_idx == MAX_PE_IMPORT_DESCRIPTORS {
            return Err(format!(
                "{label}: PE import directory exceeded {MAX_PE_IMPORT_DESCRIPTORS} descriptors without terminator"
            ));
        }
        if name_rva == 0 {
            return Err(format!(
                "{label}: PE import descriptor {desc_idx} has zero Name RVA"
            ));
        }

        let name_win =
            resolve_rva_window(name_rva, &sections, bytes.len(), label, "import DLL name")?;
        let scan_len = name_win.available_bytes.min(MAX_PE_DLL_NAME_BYTES + 1);
        let name_off = name_win.file_offset;
        let name_window = &bytes[name_off..name_off + scan_len];
        let Some(nul_rel) = name_window.iter().position(|&b| b == 0) else {
            return Err(format!(
                "{label}: unterminated, oversized, or section-crossing imported DLL name at RVA 0x{name_rva:x}"
            ));
        };
        if nul_rel == 0 {
            return Err(format!(
                "{label}: empty imported DLL name in descriptor {desc_idx}"
            ));
        }
        let name_bytes = &name_window[..nul_rel];
        if !name_bytes.iter().all(|b| b.is_ascii_graphic()) {
            return Err(format!(
                "{label}: non-ASCII imported DLL name in descriptor {desc_idx}"
            ));
        }
        let dll_name = std::str::from_utf8(name_bytes)
            .map_err(|_| format!("{label}: invalid UTF-8 in imported DLL name"))?
            .to_owned();

        if !is_allowed_windows_os_dll(&dll_name) {
            return Err(format!(
                "{label}: unauthorized dynamic DLL import '{dll_name}' (standalone Windows binaries must link toolchain runtimes statically and import only Windows OS DLLs)"
            ));
        }
        imported_dlls.push(dll_name);
    }

    if !terminated {
        return Err(format!("{label}: unterminated PE import directory"));
    }
    if imported_dlls.is_empty() {
        return Err(format!("{label}: PE import directory listed zero OS DLLs"));
    }
    Ok(imported_dlls)
}

/// Audit a compiled 64-bit Windows AMD64 COFF relocatable object (.o / .obj).
///
/// Verifies the 20-byte COFF header (IMAGE_FILE_MACHINE_AMD64, bounded section
/// count, zero optional header), enforces W^X across all COFF section headers,
/// confirms the symbol table does not overlap the COFF header or section table,
/// and walks the COFF symbol and string tables to confirm that every undefined
/// external symbol belongs strictly to bowfin_rt_v2_* or the Win64 stack-probe
/// helper ___chkstk_ms.
pub fn audit_coff_object_bytes(bytes: &[u8], label: &str) -> Result<Vec<String>, String> {
    if bytes.len() < 20 {
        return Err(format!(
            "{label}: COFF object size {} is smaller than 20-byte header",
            bytes.len()
        ));
    }
    if bytes.starts_with(b"MZ") {
        return Err(format!(
            "{label}: expected unlinked COFF object, found DOS MZ executable header"
        ));
    }

    let machine = read_u16_le(bytes, 0, label, "COFF.Machine")?;
    if machine != IMAGE_FILE_MACHINE_AMD64 {
        return Err(format!(
            "{label}: expected AMD64 COFF Machine 0x{IMAGE_FILE_MACHINE_AMD64:04x}, got 0x{machine:04x}"
        ));
    }

    let num_sections = read_u16_le(bytes, 2, label, "COFF.NumberOfSections")? as usize;
    if num_sections > MAX_PE_SECTIONS {
        return Err(format!(
            "{label}: COFF section count {num_sections} exceeds supported maximum {MAX_PE_SECTIONS}"
        ));
    }
    let symtab_ptr = read_u32_le(bytes, 8, label, "COFF.PointerToSymbolTable")? as usize;
    let num_symbols = read_u32_le(bytes, 12, label, "COFF.NumberOfSymbols")? as usize;
    let opt_hdr_size = read_u16_le(bytes, 16, label, "COFF.SizeOfOptionalHeader")?;
    if opt_hdr_size != 0 {
        return Err(format!(
            "{label}: relocatable COFF object must have SizeOfOptionalHeader == 0, got {opt_hdr_size}"
        ));
    }

    let sec_table_bytes = num_sections
        .checked_mul(COFF_SECTION_HEADER_BYTES)
        .ok_or_else(|| format!("{label}: COFF section header table byte size overflow"))?;
    let sec_table_end = 20usize
        .checked_add(sec_table_bytes)
        .ok_or_else(|| format!("{label}: COFF section header table end overflow"))?;
    if sec_table_end > bytes.len() {
        return Err(format!(
            "{label}: COFF section header table end {sec_table_end} exceeds file size {}",
            bytes.len()
        ));
    }

    for sec_idx in 0..num_sections {
        let sh = 20 + sec_idx * COFF_SECTION_HEADER_BYTES;
        let raw_data_size = read_u32_le(bytes, sh + 16, label, "COFF.Section.SizeOfRawData")?;
        let raw_data_ptr = read_u32_le(bytes, sh + 20, label, "COFF.Section.PointerToRawData")?;
        let sec_chars = read_u32_le(bytes, sh + 36, label, "COFF.Section.Characteristics")?;
        if (sec_chars & IMAGE_SCN_MEM_EXECUTE) != 0 && (sec_chars & IMAGE_SCN_MEM_WRITE) != 0 {
            return Err(format!(
                "{label}: COFF section {sec_idx} violates W^X with both EXECUTE and WRITE flags (0x{sec_chars:08x})"
            ));
        }
        if raw_data_ptr > 0 && raw_data_size > 0 {
            let raw_end = (raw_data_ptr as usize)
                .checked_add(raw_data_size as usize)
                .ok_or_else(|| format!("{label}: COFF section {sec_idx} raw range overflow"))?;
            if raw_end > bytes.len() {
                return Err(format!(
                    "{label}: COFF section {sec_idx} raw data end {raw_end} exceeds file size {}",
                    bytes.len()
                ));
            }
        }
    }

    if num_symbols == 0 {
        return Ok(Vec::new());
    }
    if symtab_ptr < sec_table_end {
        return Err(format!(
            "{label}: COFF PointerToSymbolTable {symtab_ptr} overlaps COFF header or section headers (minimum valid offset {sec_table_end})"
        ));
    }
    let symtab_bytes = num_symbols
        .checked_mul(COFF_SYMBOL_RECORD_BYTES)
        .ok_or_else(|| format!("{label}: COFF symbol table byte length overflow"))?;
    let strtab_off = symtab_ptr
        .checked_add(symtab_bytes)
        .ok_or_else(|| format!("{label}: COFF string table offset overflow"))?;
    if strtab_off > bytes.len() {
        return Err(format!(
            "{label}: COFF symbol table end {strtab_off} exceeds file size {}",
            bytes.len()
        ));
    }

    // According to the PE/COFF specification, the COFF string table immediately
    // follows the symbol table; its leading 4-byte little-endian length includes
    // those 4 length bytes (minimum 4).
    let strtab_slice = if strtab_off == bytes.len() {
        &[][..]
    } else {
        let declared_size = read_u32_le(bytes, strtab_off, label, "COFF.StringTableSize")? as usize;
        if declared_size < 4 {
            return Err(format!(
                "{label}: invalid COFF string table size {declared_size} (< 4)"
            ));
        }
        let strtab_end = strtab_off
            .checked_add(declared_size)
            .ok_or_else(|| format!("{label}: COFF string table end overflow"))?;
        if strtab_end > bytes.len() {
            return Err(format!(
                "{label}: COFF string table end {strtab_end} exceeds file size {}",
                bytes.len()
            ));
        }
        &bytes[strtab_off..strtab_end]
    };

    let mut undefined_externals = Vec::new();
    let mut idx = 0usize;
    while idx < num_symbols {
        let rec_off = symtab_ptr + idx * COFF_SYMBOL_RECORD_BYTES;
        let rec = &bytes[rec_off..rec_off + COFF_SYMBOL_RECORD_BYTES];
        let section_number = read_i16_le(bytes, rec_off + 12, label, "Symbol.SectionNumber")?;
        let storage_class = rec[16];
        let aux_count = rec[17] as usize;

        if section_number == 0
            && (storage_class == IMAGE_SYM_CLASS_EXTERNAL
                || storage_class == IMAGE_SYM_CLASS_WEAK_EXTERNAL)
        {
            let sym_name = if rec[0..4] == [0, 0, 0, 0] {
                let str_off = u32::from_le_bytes([rec[4], rec[5], rec[6], rec[7]]) as usize;
                if str_off < 4 || str_off >= strtab_slice.len() {
                    return Err(format!(
                        "{label}: COFF symbol {idx} string offset {str_off} out of bounds (len {})",
                        strtab_slice.len()
                    ));
                }
                let tail = &strtab_slice[str_off..];
                let Some(nul) = tail.iter().position(|&b| b == 0) else {
                    return Err(format!(
                        "{label}: unterminated COFF string table entry at offset {str_off}"
                    ));
                };
                std::str::from_utf8(&tail[..nul])
                    .map_err(|_| format!("{label}: non-UTF-8 COFF symbol at offset {str_off}"))?
                    .to_owned()
            } else {
                let end = rec[0..8].iter().position(|&b| b == 0).unwrap_or(8);
                std::str::from_utf8(&rec[0..end])
                    .map_err(|_| format!("{label}: non-UTF-8 inline COFF symbol {idx}"))?
                    .to_owned()
            };

            if !(sym_name.starts_with("bowfin_rt_v2_") || sym_name == "___chkstk_ms") {
                return Err(format!(
                    "{label}: unauthorized undefined COFF symbol '{sym_name}' in generated object"
                ));
            }
            undefined_externals.push(sym_name);
        }

        idx = idx
            .checked_add(1)
            .and_then(|v| v.checked_add(aux_count))
            .ok_or_else(|| format!("{label}: COFF symbol auxiliary count overflow"))?;
        if idx > num_symbols {
            return Err(format!(
                "{label}: COFF symbol {rec_off} auxiliary records exceed NumberOfSymbols"
            ));
        }
    }

    Ok(undefined_externals)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    // Construct a minimal synthetic 64-bit PE32+ executable image in memory with
    // configurable machine type, optional-header magic, file characteristics,
    // DllCharacteristics hardening mask, section permissions, and imported DLLs.
    pub(in crate::execution::native_v2) fn build_synthetic_pe32_plus(
        machine: u16,
        file_chars: u16,
        opt_magic: u16,
        dll_chars: u16,
        rdata_chars: u32,
        dll_names: &[&str],
    ) -> Vec<u8> {
        // Layout:
        // 0x000..0x040: DOS header (MZ + e_lfanew = 0x80)
        // 0x080..0x098: PE\0\0 + 20-byte COFF FileHeader (2 sections, opt_size = 240)
        // 0x098..0x188: 240-byte PE32+ OptionalHeader64
        // 0x188..0x1D8: 2 * 40-byte Section Headers (.text at RVA 0x1000, .rdata at RVA 0x2000)
        // 0x200..0x400: .text raw data (512 bytes)
        // 0x400..0x800: .rdata raw data (1024 bytes: import descriptors + DLL name strings)
        let mut buf = vec![0u8; 0x800];
        buf[0..2].copy_from_slice(b"MZ");
        buf[0x3C..0x40].copy_from_slice(&0x80u32.to_le_bytes());

        let pe = 0x80usize;
        buf[pe..pe + 4].copy_from_slice(b"PE\0\0");
        buf[pe + 4..pe + 6].copy_from_slice(&machine.to_le_bytes());
        buf[pe + 6..pe + 8].copy_from_slice(&2u16.to_le_bytes());
        buf[pe + 20..pe + 22].copy_from_slice(&240u16.to_le_bytes());
        buf[pe + 22..pe + 24].copy_from_slice(&file_chars.to_le_bytes());

        let opt = pe + 24;
        buf[opt..opt + 2].copy_from_slice(&opt_magic.to_le_bytes());
        buf[opt + 16..opt + 20].copy_from_slice(&0x1000u32.to_le_bytes());
        buf[opt + 68..opt + 70].copy_from_slice(&IMAGE_SUBSYSTEM_WINDOWS_CUI.to_le_bytes());
        buf[opt + 70..opt + 72].copy_from_slice(&dll_chars.to_le_bytes());
        buf[opt + 108..opt + 112].copy_from_slice(&16u32.to_le_bytes());

        // Section 0: .text (RVA 0x1000, raw 0x200, size 0x200, RX = 0x6000_0020)
        let sh0 = opt + 240;
        buf[sh0..sh0 + 5].copy_from_slice(b".text");
        buf[sh0 + 8..sh0 + 12].copy_from_slice(&0x200u32.to_le_bytes());
        buf[sh0 + 12..sh0 + 16].copy_from_slice(&0x1000u32.to_le_bytes());
        buf[sh0 + 16..sh0 + 20].copy_from_slice(&0x200u32.to_le_bytes());
        buf[sh0 + 20..sh0 + 24].copy_from_slice(&0x200u32.to_le_bytes());
        buf[sh0 + 36..sh0 + 40].copy_from_slice(&0x6000_0020u32.to_le_bytes());

        // Section 1: .rdata (RVA 0x2000, raw 0x400, size 0x400)
        let sh1 = sh0 + 40;
        buf[sh1..sh1 + 6].copy_from_slice(b".rdata");
        buf[sh1 + 8..sh1 + 12].copy_from_slice(&0x400u32.to_le_bytes());
        buf[sh1 + 12..sh1 + 16].copy_from_slice(&0x2000u32.to_le_bytes());
        buf[sh1 + 16..sh1 + 20].copy_from_slice(&0x400u32.to_le_bytes());
        buf[sh1 + 20..sh1 + 24].copy_from_slice(&0x400u32.to_le_bytes());
        buf[sh1 + 36..sh1 + 40].copy_from_slice(&rdata_chars.to_le_bytes());

        // Populate Import Directory at RVA 0x2000 (file offset 0x400).
        let import_table_bytes = ((dll_names.len() + 1) * 20) as u32;
        buf[opt + 120..opt + 124].copy_from_slice(&0x2000u32.to_le_bytes());
        buf[opt + 124..opt + 128].copy_from_slice(&import_table_bytes.to_le_bytes());

        let mut str_cursor = 0x400 + (dll_names.len() + 1) * 20;
        for (i, name) in dll_names.iter().enumerate() {
            let desc_off = 0x400 + i * 20;
            let name_rva = 0x2000 + (str_cursor - 0x400) as u32;
            buf[desc_off + 12..desc_off + 16].copy_from_slice(&name_rva.to_le_bytes());
            buf[desc_off + 16..desc_off + 20].copy_from_slice(&0x2300u32.to_le_bytes());
            let nb = name.as_bytes();
            buf[str_cursor..str_cursor + nb.len()].copy_from_slice(nb);
            buf[str_cursor + nb.len()] = 0;
            str_cursor += nb.len() + 1;
        }
        buf
    }

    // Construct a minimal structurally valid synthetic AMD64 COFF object file
    // with one 40-byte .text section header (offset 20..60) followed by the
    // COFF symbol table (offset 60..) and string table.
    pub(in crate::execution::native_v2) fn build_synthetic_coff_object(
        symbols: &[(&str, i16, u8)],
    ) -> Vec<u8> {
        let mut symtab = Vec::with_capacity(symbols.len() * 18);
        let mut strtab = vec![0u8; 4];

        for &(name, sec_num, storage_class) in symbols {
            let mut rec = [0u8; 18];
            if name.len() <= 8 {
                rec[..name.len()].copy_from_slice(name.as_bytes());
            } else {
                let str_off = strtab.len() as u32;
                strtab.extend_from_slice(name.as_bytes());
                strtab.push(0);
                rec[4..8].copy_from_slice(&str_off.to_le_bytes());
            }
            rec[12..14].copy_from_slice(&sec_num.to_le_bytes());
            rec[16] = storage_class;
            symtab.extend_from_slice(&rec);
        }

        let strtab_len = strtab.len() as u32;
        strtab[0..4].copy_from_slice(&strtab_len.to_le_bytes());

        // 20-byte COFF FileHeader + 40-byte .text SectionHeader = 60 bytes.
        let mut out = vec![0u8; 60];
        out[0..2].copy_from_slice(&IMAGE_FILE_MACHINE_AMD64.to_le_bytes());
        out[2..4].copy_from_slice(&1u16.to_le_bytes());
        out[8..12].copy_from_slice(&60u32.to_le_bytes());
        out[12..16].copy_from_slice(&(symbols.len() as u32).to_le_bytes());
        out[20..25].copy_from_slice(b".text");
        out[20 + 36..20 + 40].copy_from_slice(&0x6000_0020u32.to_le_bytes());
        out.extend_from_slice(&symtab);
        out.extend_from_slice(&strtab);
        out
    }

    #[test]
    fn pe_coff_executable_and_coff_object_auditors_enforce_hardening_and_import_allowlists() {
        let full_hardening = IMAGE_DLLCHARACTERISTICS_NX_COMPAT
            | IMAGE_DLLCHARACTERISTICS_DYNAMIC_BASE
            | IMAGE_DLLCHARACTERISTICS_HIGH_ENTROPY_VA;

        // 1. Valid hardened PE32+ executable with Windows OS and UCRT API-set imports passes.
        let valid_pe = build_synthetic_pe32_plus(
            IMAGE_FILE_MACHINE_AMD64,
            IMAGE_FILE_EXECUTABLE_IMAGE,
            PE32_PLUS_OPTIONAL_HDR_MAGIC,
            full_hardening,
            0x4000_0040,
            &[
                "KERNEL32.dll",
                "msvcrt.dll",
                "ntdll.dll",
                "api-ms-win-crt-stdio-l1-1-0.dll",
                "API-MS-WIN-CRT-RUNTIME-L1-1-0.DLL",
            ],
        );
        let dlls =
            audit_pe_coff_executable_bytes(&valid_pe, "valid.exe").expect("valid PE32+ must pass");
        assert_eq!(dlls.len(), 5);
        assert_eq!(dlls[0], "KERNEL32.dll");

        // 2. Missing MZ, missing PE\0\0, wrong machine, 32-bit PE32 (0x10B), or DLL bit fail closed.
        let mut bad_mz = valid_pe.clone();
        bad_mz[0] = b'X';
        assert!(audit_pe_coff_executable_bytes(&bad_mz, "bad_mz")
            .unwrap_err()
            .contains("MZ"));

        let mut bad_pe_sig = valid_pe.clone();
        bad_pe_sig[0x80] = b'X';
        assert!(audit_pe_coff_executable_bytes(&bad_pe_sig, "bad_sig")
            .unwrap_err()
            .contains("PE"));

        let wrong_machine = build_synthetic_pe32_plus(
            0x014C,
            IMAGE_FILE_EXECUTABLE_IMAGE,
            PE32_PLUS_OPTIONAL_HDR_MAGIC,
            full_hardening,
            0x4000_0040,
            &["KERNEL32.dll"],
        );
        assert!(audit_pe_coff_executable_bytes(&wrong_machine, "i386")
            .unwrap_err()
            .contains("AMD64"));

        let pe32_32bit = build_synthetic_pe32_plus(
            IMAGE_FILE_MACHINE_AMD64,
            IMAGE_FILE_EXECUTABLE_IMAGE,
            0x010B,
            full_hardening,
            0x4000_0040,
            &["KERNEL32.dll"],
        );
        assert!(audit_pe_coff_executable_bytes(&pe32_32bit, "pe32")
            .unwrap_err()
            .contains("PE32+"));

        let dll_image = build_synthetic_pe32_plus(
            IMAGE_FILE_MACHINE_AMD64,
            IMAGE_FILE_EXECUTABLE_IMAGE | IMAGE_FILE_DLL,
            PE32_PLUS_OPTIONAL_HDR_MAGIC,
            full_hardening,
            0x4000_0040,
            &["KERNEL32.dll"],
        );
        assert!(audit_pe_coff_executable_bytes(&dll_image, "dll")
            .unwrap_err()
            .contains("IMAGE_FILE_DLL"));

        // 3. Omitting any one of NX_COMPAT, DYNAMIC_BASE, or HIGH_ENTROPY_VA fails closed.
        for (missing_flag, expected_name) in [
            (IMAGE_DLLCHARACTERISTICS_NX_COMPAT, "NX_COMPAT"),
            (IMAGE_DLLCHARACTERISTICS_DYNAMIC_BASE, "DYNAMIC_BASE"),
            (IMAGE_DLLCHARACTERISTICS_HIGH_ENTROPY_VA, "HIGH_ENTROPY_VA"),
        ] {
            let unhardened = build_synthetic_pe32_plus(
                IMAGE_FILE_MACHINE_AMD64,
                IMAGE_FILE_EXECUTABLE_IMAGE,
                PE32_PLUS_OPTIONAL_HDR_MAGIC,
                full_hardening & !missing_flag,
                0x4000_0040,
                &["KERNEL32.dll"],
            );
            let err = audit_pe_coff_executable_bytes(&unhardened, "unhardened").unwrap_err();
            assert!(err.contains(expected_name), "{err}");
            assert!(!err.as_bytes().contains(&0x60));
        }

        // 4. Writable + executable section violates W^X and fails closed.
        let wx_pe = build_synthetic_pe32_plus(
            IMAGE_FILE_MACHINE_AMD64,
            IMAGE_FILE_EXECUTABLE_IMAGE,
            PE32_PLUS_OPTIONAL_HDR_MAGIC,
            full_hardening,
            IMAGE_SCN_MEM_EXECUTE | IMAGE_SCN_MEM_WRITE,
            &["KERNEL32.dll"],
        );
        assert!(audit_pe_coff_executable_bytes(&wx_pe, "wx")
            .unwrap_err()
            .contains("W^X"));

        // 5. Dynamic MinGW or MSVC toolchain runtime redistributable DLLs fail closed.
        for forbidden_dll in [
            "libgcc_s_seh-1.dll",
            "libwinpthread-1.dll",
            "libstdc++-6.dll",
            "VCRUNTIME140.dll",
            "msvcp140.dll",
            "ucrtbased.dll",
            "api-ms-win-crt-.dll",
        ] {
            let bad_imports = build_synthetic_pe32_plus(
                IMAGE_FILE_MACHINE_AMD64,
                IMAGE_FILE_EXECUTABLE_IMAGE,
                PE32_PLUS_OPTIONAL_HDR_MAGIC,
                full_hardening,
                0x4000_0040,
                &["KERNEL32.dll", forbidden_dll],
            );
            let err = audit_pe_coff_executable_bytes(&bad_imports, "bad_imports").unwrap_err();
            assert!(err.contains(forbidden_dll), "{err}");
            assert!(!err.as_bytes().contains(&0x60));
        }

        // 6. COFF object symbol auditor allowlists bowfin_rt_v2_* and ___chkstk_ms
        //    while rejecting raw libc symbols such as memcpy or printf.
        let valid_coff = build_synthetic_coff_object(&[
            ("bowfin_fn_0", 1, IMAGE_SYM_CLASS_EXTERNAL),
            ("bowfin_rt_v2_charge_fuel", 0, IMAGE_SYM_CLASS_EXTERNAL),
            ("___chkstk_ms", 0, IMAGE_SYM_CLASS_EXTERNAL),
            (".text", 1, 3),
        ]);
        let undef =
            audit_coff_object_bytes(&valid_coff, "valid.obj").expect("valid COFF object must pass");
        assert_eq!(
            undef,
            vec![
                "bowfin_rt_v2_charge_fuel".to_owned(),
                "___chkstk_ms".to_owned()
            ]
        );

        for forbidden_sym in ["memcpy", "memset", "printf", "__main"] {
            let bad_coff = build_synthetic_coff_object(&[
                ("bowfin_rt_v2_charge_fuel", 0, IMAGE_SYM_CLASS_EXTERNAL),
                (forbidden_sym, 0, IMAGE_SYM_CLASS_EXTERNAL),
            ]);
            let err = audit_coff_object_bytes(&bad_coff, "bad.obj").unwrap_err();
            assert!(err.contains(forbidden_sym), "{err}");
            assert!(!err.as_bytes().contains(&0x60));
        }
    }

    // Verify F-257-02 negative boundaries: section-crossing import descriptors
    // and DLL names (both SizeOfRawData and VirtualSize truncation), non-zero
    // DataDirectory[DELAY_IMPORT] RVA or size, truncated optional header with
    // NumberOfRvaAndSizes > 13, zero AddressOfEntryPoint, non-CUI Subsystem,
    // COFF section W^X violations, truncated COFF section tables, and
    // PointerToSymbolTable overlapping the COFF header or section headers.
    #[test]
    fn pe_coff_auditors_reject_section_boundary_spill_delay_imports_bad_headers_and_coff_overlap() {
        let full_hardening = IMAGE_DLLCHARACTERISTICS_NX_COMPAT
            | IMAGE_DLLCHARACTERISTICS_DYNAMIC_BASE
            | IMAGE_DLLCHARACTERISTICS_HIGH_ENTROPY_VA;
        let base_pe = build_synthetic_pe32_plus(
            IMAGE_FILE_MACHINE_AMD64,
            IMAGE_FILE_EXECUTABLE_IMAGE,
            PE32_PLUS_OPTIONAL_HDR_MAGIC,
            full_hardening,
            0x4000_0040,
            &["KERNEL32.dll"],
        );
        let opt = 0x80usize + 24;
        let sh1 = opt + 240 + 40;

        // 1a. Import descriptor straddling SizeOfRawData = 21 (descriptor 0 at
        //     delta 0..20, descriptor 1 at delta 20 with only 1 raw byte left
        //     before zeroed disk slack) must fail closed rather than treating
        //     disk slack zeros as a null terminator.
        let mut raw_spill_desc = base_pe.clone();
        // Move KERNEL32.dll name into .text (RVA 0x1100, raw 0x300) so descriptor 0's
        // name stays valid while .rdata's SizeOfRawData is shrunk to 21 bytes.
        raw_spill_desc[0x300..0x30D].copy_from_slice(b"KERNEL32.dll\0");
        raw_spill_desc[0x400 + 12..0x400 + 16].copy_from_slice(&0x1100u32.to_le_bytes());
        raw_spill_desc[sh1 + 16..sh1 + 20].copy_from_slice(&21u32.to_le_bytes());
        let err = audit_pe_coff_executable_bytes(&raw_spill_desc, "raw_spill_desc").unwrap_err();
        assert!(
            err.contains("crosses section initialized boundary"),
            "{err}"
        );
        assert!(!err.as_bytes().contains(&0x60));

        // 1b. Import descriptor straddling VirtualSize = 21 (even with SizeOfRawData = 0x400).
        let mut virt_spill_desc = base_pe.clone();
        virt_spill_desc[0x300..0x30D].copy_from_slice(b"KERNEL32.dll\0");
        virt_spill_desc[0x400 + 12..0x400 + 16].copy_from_slice(&0x1100u32.to_le_bytes());
        virt_spill_desc[sh1 + 8..sh1 + 12].copy_from_slice(&21u32.to_le_bytes());
        let err = audit_pe_coff_executable_bytes(&virt_spill_desc, "virt_spill_desc").unwrap_err();
        assert!(
            err.contains("crosses section initialized boundary"),
            "{err}"
        );
        assert!(!err.as_bytes().contains(&0x60));

        // 1c. Imported DLL name ("KERNEL32.dll" at delta 40..53) whose NUL terminator
        //     lies past SizeOfRawData = 48 (or VirtualSize = 48) must fail closed.
        let mut raw_spill_name = base_pe.clone();
        raw_spill_name[sh1 + 16..sh1 + 20].copy_from_slice(&48u32.to_le_bytes());
        let err = audit_pe_coff_executable_bytes(&raw_spill_name, "raw_spill_name").unwrap_err();
        assert!(err.contains("section-crossing imported DLL name"), "{err}");
        assert!(!err.as_bytes().contains(&0x60));

        let mut virt_spill_name = base_pe.clone();
        virt_spill_name[sh1 + 8..sh1 + 12].copy_from_slice(&48u32.to_le_bytes());
        let err = audit_pe_coff_executable_bytes(&virt_spill_name, "virt_spill_name").unwrap_err();
        assert!(err.contains("section-crossing imported DLL name"), "{err}");
        assert!(!err.as_bytes().contains(&0x60));

        // 2. Non-zero DataDirectory[DELAY_IMPORT] (index 13 at opt + 216..224) fails closed
        //    whether RVA is non-zero, Size is non-zero, or SizeOfOptionalHeader < 224.
        let mut delay_rva_pe = base_pe.clone();
        delay_rva_pe[opt + 216..opt + 220].copy_from_slice(&0x2200u32.to_le_bytes());
        let err = audit_pe_coff_executable_bytes(&delay_rva_pe, "delay_rva").unwrap_err();
        assert!(err.contains("DELAY_IMPORT"), "{err}");
        assert!(!err.as_bytes().contains(&0x60));

        let mut delay_size_pe = base_pe.clone();
        delay_size_pe[opt + 220..opt + 224].copy_from_slice(&32u32.to_le_bytes());
        let err = audit_pe_coff_executable_bytes(&delay_size_pe, "delay_size").unwrap_err();
        assert!(err.contains("DELAY_IMPORT"), "{err}");
        assert!(!err.as_bytes().contains(&0x60));

        // NumberOfRvaAndSizes = 16 with SizeOfOptionalHeader shrunk to 200 (< 224) fails closed.
        let mut short_opt_delay = base_pe.clone();
        short_opt_delay[0x80 + 20..0x80 + 22].copy_from_slice(&200u16.to_le_bytes());
        let err = audit_pe_coff_executable_bytes(&short_opt_delay, "short_opt_delay").unwrap_err();
        assert!(err.contains("224"), "{err}");
        assert!(!err.as_bytes().contains(&0x60));

        // 3. Zero AddressOfEntryPoint (opt + 16) or non-CUI Subsystem (opt + 68) fails closed.
        let mut zero_entry = base_pe.clone();
        zero_entry[opt + 16..opt + 20].copy_from_slice(&0u32.to_le_bytes());
        let err = audit_pe_coff_executable_bytes(&zero_entry, "zero_entry").unwrap_err();
        assert!(err.contains("AddressOfEntryPoint"), "{err}");
        assert!(!err.as_bytes().contains(&0x60));

        for bad_subsys in [0u16, 2u16, 9u16] {
            let mut gui_pe = base_pe.clone();
            gui_pe[opt + 68..opt + 70].copy_from_slice(&bad_subsys.to_le_bytes());
            let err = audit_pe_coff_executable_bytes(&gui_pe, "bad_subsys").unwrap_err();
            assert!(err.contains("console subsystem"), "{err}");
            assert!(!err.as_bytes().contains(&0x60));
        }

        // 4. COFF section W^X violation, truncated section table, and overlapping
        //    PointerToSymbolTable (< 20 + num_sections * 40) fail closed.
        let valid_coff = build_synthetic_coff_object(&[(
            "bowfin_rt_v2_charge_fuel",
            0,
            IMAGE_SYM_CLASS_EXTERNAL,
        )]);

        let mut wx_coff = valid_coff.clone();
        wx_coff[20 + 36..20 + 40]
            .copy_from_slice(&(IMAGE_SCN_MEM_EXECUTE | IMAGE_SCN_MEM_WRITE).to_le_bytes());
        let err = audit_coff_object_bytes(&wx_coff, "wx.obj").unwrap_err();
        assert!(err.contains("W^X"), "{err}");
        assert!(!err.as_bytes().contains(&0x60));

        let mut truncated_sec_coff = vec![0u8; 40];
        truncated_sec_coff[0..2].copy_from_slice(&IMAGE_FILE_MACHINE_AMD64.to_le_bytes());
        truncated_sec_coff[2..4].copy_from_slice(&1u16.to_le_bytes());
        let err = audit_coff_object_bytes(&truncated_sec_coff, "trunc_sec.obj").unwrap_err();
        assert!(err.contains("section header table end"), "{err}");
        assert!(!err.as_bytes().contains(&0x60));

        for bad_symtab_ptr in [4u32, 20u32, 59u32] {
            let mut overlap_coff = valid_coff.clone();
            overlap_coff[8..12].copy_from_slice(&bad_symtab_ptr.to_le_bytes());
            let err = audit_coff_object_bytes(&overlap_coff, "overlap.obj").unwrap_err();
            assert!(
                err.contains("overlaps COFF header or section headers"),
                "{err}"
            );
            assert!(!err.as_bytes().contains(&0x60));
        }
    }
}
