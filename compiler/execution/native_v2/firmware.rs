// Pure-Rust freestanding ARM Cortex-M4F (thumbv7em-none-eabihf) linker-script
// rendering, flat raw binary (.bin) extraction, Microsoft UF2 (.uf2) 512-byte
// block packaging, and structural round-trip UF2 auditing (firmware.rs).
//
// Enforces Target #3 Phase 3 zero-external-crate firmware packaging and
// verification invariants (Issues #206, #261, and #262):
// 1. Board-agnostic linker-script generation from a validated
//    [CortexM4fMemoryMap], preserving BOWFIN_CM4F_LD byte-for-byte on the
//    default unoffset layout (0x0000_0000 / 512 KiB Flash, 0x2000_0000 / 192 KiB
//    SRAM) while substituting exact Flash and SRAM origin/length declarations
//    for bootloader-offset layouts (such as 0x0000_4000 / 496 KiB UF2 Flash).
// 2. Flat raw binary (.bin) extraction directly from an audited ELF32
//    Cortex-M4F executable's physical Flash PT_LOAD segments (p_filesz > 0,
//    placed by physical LMA p_paddr so .isr_vector, .text, .rodata, .ARM.exidx,
//    and SRAM .data Flash initializers _sidata materialize identically to
//    arm-none-eabi-objcopy -O binary while NOLOAD .bss segments are omitted),
//    anchored at map.flash_origin, bounded by map.flash_size and a hard 16 MiB
//    allocation safety ceiling, and stamped with its NIST FIPS 202 SHA3-256
//    digest.
// 3. Microsoft UF2 (.uf2) 512-byte block emission matching both the official
//    Microsoft UF2 specification and the physical uf2-samdx1 bootloader row
//    writer (which requires 256-byte-aligned targetAddr values and exact
//    payloadSize == 256 on every block, zero-padding any partial final block
//    tail to 256 bytes and zeroing the remaining 220 bytes of data[476]).
// 4. Pure-Rust structural and round-trip UF2 verification auditing block size
//    alignment, all three magic constants (0x0A32_4655, 0x9E5D_5157,
//    0x0AB1_6F30), flags (0x0000_2000 when a non-zero family_id is present,
//    0x0000_0000 otherwise), sequential blockNo / numBlocks, family_id
//    consistency, 256-byte targetAddr alignment and strict containment inside
//    (map.flash_origin .. map.flash_origin + map.flash_size), zero padding
//    across both any partial tail row and data(256..476), and byte-for-byte
//    equivalence with the source .bin payload.
//
// Per TC-001 (scripts/verify-rustc-164250.py), all structs in this module are
// concrete types with zero generic bounds. Zero Markdown backticks appear
// anywhere in source, comments, or diagnostics.

use crate::hash::{sha3_256, SHA3_256_DIGEST_BYTES};

use super::elf_arm_audit::{
    audit_arm_cortex_m4f_elf_bytes_with_map, parse_elf32_exec_header, parse_elf32_phdrs,
    read_u32_le, CortexM4fMemoryMap, PT_LOAD,
};
use super::BOWFIN_CM4F_LD;

/// Exact size in bytes of every Microsoft UF2 block (512 bytes == 1 FAT/MSC sector).
pub const UF2_BLOCK_BYTES: usize = 512;

/// Exact Flash payload size per UF2 block in bytes (256 bytes == 1 Flash row;
/// required verbatim by uf2-samdx1 write_block on ATSAMD51 / ATSAME51 silicon).
pub const UF2_PAYLOAD_BYTES: usize = 256;

/// Fixed byte capacity of the data field inside a 512-byte UF2 block (offsets 32..508).
pub const UF2_DATA_FIELD_BYTES: usize = 476;

/// First 32-bit little-endian UF2 magic constant at block offset 0 ("UF2\n").
pub const UF2_MAGIC_START0: u32 = 0x0A32_4655;

/// Second 32-bit little-endian UF2 magic constant at block offset 4.
pub const UF2_MAGIC_START1: u32 = 0x9E5D_5157;

/// Final 32-bit little-endian UF2 magic constant at block offset 508.
pub const UF2_MAGIC_END: u32 = 0x0AB1_6F30;

/// UF2 flag bit marking a comment/metadata block that must NOT be flashed (forbidden in firmware output).
pub const UF2_FLAG_NOT_MAIN_FLASH: u32 = 0x0000_0001;

/// UF2 flag bit indicating that header offset 28 carries a 32-bit board family ID.
pub const UF2_FLAG_FAMILY_ID_PRESENT: u32 = 0x0000_2000;

/// Hard upper bound on materialized flat-binary firmware buffer allocation (16 MiB)
/// preventing untrusted or oversized memory maps from triggering host OOM allocations.
pub const MAX_CORTEX_M4F_FIRMWARE_IMAGE_BYTES: u32 = 16 * 1024 * 1024;

/// Canonical Flash MEMORY declaration line inside bowfin_cm4f.ld substituted for custom maps.
const DEFAULT_LD_FLASH_LINE: &str = "    FLASH (rx) : ORIGIN = 0x00000000, LENGTH = 512K";

/// Canonical SRAM MEMORY declaration line inside bowfin_cm4f.ld substituted for custom maps.
const DEFAULT_LD_SRAM_LINE: &str = "    SRAM  (rw) : ORIGIN = 0x20000000, LENGTH = 192K";

/// Audited flat raw Cortex-M4F Flash binary image (.bin) extracted from physical
/// PT_LOAD segments, paired with its physical base address and SHA3-256 digest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CortexM4fBinaryImage {
    pub base_address: u32,
    pub bytes: Vec<u8>,
    pub sha3_256: [u8; SHA3_256_DIGEST_BYTES],
}

/// Concrete audit receipt produced by [audit_uf2_image_bytes] for a verified
/// Microsoft UF2 Cortex-M4F firmware image (.uf2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Uf2ImageSummary {
    pub block_count: u32,
    pub base_address: u32,
    pub end_address: u32,
    pub binary_payload_bytes: usize,
    pub family_id: Option<u32>,
    pub sha3_256: [u8; SHA3_256_DIGEST_BYTES],
}

/// Render a freestanding ARM Cortex-M4F GNU ld linker script from a validated
/// [CortexM4fMemoryMap].
///
/// Returns the embedded default linker script verbatim when map equals [CortexM4fMemoryMap::DEFAULT],
/// and otherwise substitutes exact hexadecimal origins and byte lengths into the
/// MEMORY block while preserving all W^X PHDRS, section alignments, and stack
/// reserve assertions.
pub fn render_cortex_m4f_linker_script(map: &CortexM4fMemoryMap) -> Result<String, String> {
    map.validate()?;
    if *map == CortexM4fMemoryMap::DEFAULT {
        return Ok(BOWFIN_CM4F_LD.to_owned());
    }
    if !BOWFIN_CM4F_LD.contains(DEFAULT_LD_FLASH_LINE)
        || !BOWFIN_CM4F_LD.contains(DEFAULT_LD_SRAM_LINE)
    {
        return Err(
            "internal bowfin_cm4f.ld template is missing expected FLASH/SRAM MEMORY lines"
                .to_owned(),
        );
    }
    let flash_line = format!(
        "    FLASH (rx) : ORIGIN = 0x{:08X}, LENGTH = {}",
        map.flash_origin, map.flash_size
    );
    let sram_line = format!(
        "    SRAM  (rw) : ORIGIN = 0x{:08X}, LENGTH = {}",
        map.sram_origin, map.sram_size
    );
    Ok(BOWFIN_CM4F_LD
        .replacen(DEFAULT_LD_FLASH_LINE, &flash_line, 1)
        .replacen(DEFAULT_LD_SRAM_LINE, &sram_line, 1))
}

/// Audit a linked freestanding Cortex-M4F ELF32 executable against map and
/// extract its contiguous physical Flash raw binary (.bin) image.
///
/// Only PT_LOAD segments with p_filesz > 0 contribute physical Flash bytes (using
/// p_paddr so initialized SRAM .data bytes are placed at their physical Flash
/// LMA _sidata and NOLOAD .bss segments with p_filesz == 0 are excluded). The
/// lowest physical segment must start exactly at map.flash_origin (beginning
/// with .isr_vector), internal alignment padding gaps are zero-filled, and the
/// resulting image is bounded by both map.flash_size and
/// [MAX_CORTEX_M4F_FIRMWARE_IMAGE_BYTES].
pub fn extract_cortex_m4f_flat_binary(
    elf_bytes: &[u8],
    map: &CortexM4fMemoryMap,
    allow_sensor_demo_sram: bool,
    label: &str,
) -> Result<CortexM4fBinaryImage, String> {
    audit_arm_cortex_m4f_elf_bytes_with_map(elf_bytes, map, allow_sensor_demo_sram, label)?;
    let flash_end = map.flash_end().expect("validated flash_end");

    let hdr = parse_elf32_exec_header(elf_bytes, label)?;
    let phdrs = parse_elf32_phdrs(elf_bytes, &hdr, label)?;

    let mut load_slices: Vec<(u32, u32, usize, usize)> = Vec::new();
    for (idx, ph) in phdrs.iter().enumerate() {
        if ph.p_type != PT_LOAD || ph.p_filesz == 0 {
            continue;
        }
        let lma_end = ph
            .p_paddr
            .checked_add(ph.p_filesz)
            .ok_or_else(|| format!("{label}: PT_LOAD segment {idx} physical LMA overflow"))?;
        if ph.p_paddr < map.flash_origin || lma_end > flash_end {
            return Err(format!(
                "{label}: PT_LOAD segment {idx} physical LMA [0x{:08x}..0x{lma_end:08x}) lies outside configured Flash [0x{:08x}..0x{flash_end:08x})",
                ph.p_paddr, map.flash_origin
            ));
        }
        let file_off = usize::try_from(ph.p_offset)
            .map_err(|_| format!("{label}: PT_LOAD segment {idx} file offset overflow"))?;
        let file_len = usize::try_from(ph.p_filesz)
            .map_err(|_| format!("{label}: PT_LOAD segment {idx} file size overflow"))?;
        let file_end = file_off
            .checked_add(file_len)
            .ok_or_else(|| format!("{label}: PT_LOAD segment {idx} file slice overflow"))?;
        if file_end > elf_bytes.len() {
            return Err(format!(
                "{label}: PT_LOAD segment {idx} file slice [0x{file_off:x}..0x{file_end:x}) exceeds ELF size {}",
                elf_bytes.len()
            ));
        }
        load_slices.push((ph.p_paddr, lma_end, file_off, file_end));
    }

    if load_slices.is_empty() {
        return Err(format!(
            "{label}: Cortex-M4F ELF contains zero initialized Flash PT_LOAD segments"
        ));
    }
    load_slices.sort_by_key(|&(start, end, _, _)| (start, end));

    let first_lma = load_slices[0].0;
    if first_lma != map.flash_origin {
        return Err(format!(
            "{label}: lowest physical Flash PT_LOAD segment starts at 0x{first_lma:08x}, expected configured Flash origin 0x{:08x}",
            map.flash_origin
        ));
    }
    for pair in load_slices.windows(2) {
        if pair[0].1 > pair[1].0 {
            return Err(format!(
                "{label}: overlapping physical Flash PT_LOAD segments [0x{:08x}..0x{:08x}) and [0x{:08x}..0x{:08x})",
                pair[0].0, pair[0].1, pair[1].0, pair[1].1
            ));
        }
    }

    let highest_lma = load_slices.last().expect("non-empty load_slices").1;
    let total_span_u32 = highest_lma - map.flash_origin;
    if total_span_u32 == 0 || total_span_u32 > map.flash_size {
        return Err(format!(
            "{label}: physical Flash binary span ({total_span_u32} bytes) exceeds configured Flash size ({} bytes)",
            map.flash_size
        ));
    }
    if total_span_u32 > MAX_CORTEX_M4F_FIRMWARE_IMAGE_BYTES {
        return Err(format!(
            "{label}: physical Flash binary span ({total_span_u32} bytes) exceeds {MAX_CORTEX_M4F_FIRMWARE_IMAGE_BYTES}-byte safety ceiling"
        ));
    }

    let total_span = usize::try_from(total_span_u32)
        .map_err(|_| format!("{label}: binary span usize conversion overflow"))?;
    let mut bin_bytes = vec![0u8; total_span];
    for (lma_start, _lma_end, file_off, file_end) in load_slices {
        let rel_start = usize::try_from(lma_start - map.flash_origin)
            .map_err(|_| format!("{label}: relative Flash offset overflow"))?;
        let slice = &elf_bytes[file_off..file_end];
        bin_bytes[rel_start..rel_start + slice.len()].copy_from_slice(slice);
    }

    let digest = sha3_256(&bin_bytes);
    Ok(CortexM4fBinaryImage {
        base_address: map.flash_origin,
        bytes: bin_bytes,
        sha3_256: digest,
    })
}

/// Package a non-empty flat raw Cortex-M4F firmware binary into a sequence of
/// 512-byte Microsoft UF2 blocks starting at 256-byte-aligned base_address.
///
/// Matches the official Microsoft uf2conv reference encoder and satisfies the
/// physical uf2-samdx1 bootloader row writer by emitting 256-byte-aligned
/// targetAddr values and payloadSize == 256 on every block (zero-padding any
/// partial final row tail to 256 bytes and zeroing data(256..476)).
pub fn encode_uf2_image(
    base_address: u32,
    bin_bytes: &[u8],
    family_id: Option<u32>,
) -> Result<Vec<u8>, String> {
    if bin_bytes.is_empty() {
        return Err("cannot encode empty 0-byte binary payload into UF2 image".to_owned());
    }
    if (base_address & 0xFF) != 0 {
        return Err(format!(
            "UF2 base Flash address 0x{base_address:08x} must be 256-byte aligned for bootloader row programming"
        ));
    }
    if family_id == Some(0) {
        return Err(
            "UF2 family ID must be non-zero when UF2_FLAG_FAMILY_ID_PRESENT (0x00002000) is set"
                .to_owned(),
        );
    }
    let bin_len_u32 = u32::try_from(bin_bytes.len())
        .map_err(|_| "binary payload exceeds 32-bit UF2 address space".to_owned())?;
    if bin_len_u32 > MAX_CORTEX_M4F_FIRMWARE_IMAGE_BYTES {
        return Err(format!(
            "binary payload ({bin_len_u32} bytes) exceeds {MAX_CORTEX_M4F_FIRMWARE_IMAGE_BYTES}-byte UF2 safety ceiling"
        ));
    }

    let num_blocks_usize = (bin_bytes.len() + (UF2_PAYLOAD_BYTES - 1)) / UF2_PAYLOAD_BYTES;
    let num_blocks = u32::try_from(num_blocks_usize)
        .map_err(|_| "UF2 block count overflows 32-bit header field".to_owned())?;
    let payload_byte_span = num_blocks
        .checked_mul(u32::try_from(UF2_PAYLOAD_BYTES).expect("256 fits in u32"))
        .ok_or_else(|| "UF2 padded Flash byte span overflows 32-bit address space".to_owned())?;
    let _end_addr = base_address.checked_add(payload_byte_span).ok_or_else(|| {
        format!("UF2 target address range [0x{base_address:08x} + {payload_byte_span} bytes] overflows 32-bit address space")
    })?;

    let (flags, file_size_or_family) = match family_id {
        Some(fid) => (UF2_FLAG_FAMILY_ID_PRESENT, fid),
        None => (0u32, 0u32),
    };
    let payload_u32 = u32::try_from(UF2_PAYLOAD_BYTES).expect("256 fits in u32");

    let mut out = Vec::with_capacity(num_blocks_usize * UF2_BLOCK_BYTES);
    for (block_idx, chunk) in bin_bytes.chunks(UF2_PAYLOAD_BYTES).enumerate() {
        let block_no = u32::try_from(block_idx).expect("checked block count u32");
        let target_addr = base_address + block_no * payload_u32;

        let mut block = [0u8; UF2_BLOCK_BYTES];
        block[0..4].copy_from_slice(&UF2_MAGIC_START0.to_le_bytes());
        block[4..8].copy_from_slice(&UF2_MAGIC_START1.to_le_bytes());
        block[8..12].copy_from_slice(&flags.to_le_bytes());
        block[12..16].copy_from_slice(&target_addr.to_le_bytes());
        block[16..20].copy_from_slice(&payload_u32.to_le_bytes());
        block[20..24].copy_from_slice(&block_no.to_le_bytes());
        block[24..28].copy_from_slice(&num_blocks.to_le_bytes());
        block[28..32].copy_from_slice(&file_size_or_family.to_le_bytes());
        block[32..32 + chunk.len()].copy_from_slice(chunk);
        // Bytes [32 + chunk.len() .. 508] remain 0x00 (covering both any partial
        // final 256-byte Flash row tail and the 220 trailing padding bytes).
        block[508..512].copy_from_slice(&UF2_MAGIC_END.to_le_bytes());

        out.extend_from_slice(&block);
    }
    Ok(out)
}

/// Structurally audit a Microsoft UF2 firmware image (.uf2) in pure Rust against
/// [CortexM4fMemoryMap], expected_family_id, and the audited flat raw binary
/// payload expected_bin.
///
/// Fails closed if:
/// - uf2_bytes is empty, not an exact multiple of 512 bytes, or disagrees with
///   ceil(expected_bin.len() / 256) blocks.
/// - Any block has corrupted magicStart0, magicStart1, or magicEnd words.
/// - Any block carries UF2_FLAG_NOT_MAIN_FLASH, unexpected flags, or a
///   mismatched family_id / fileSize header word.
/// - Any block has payloadSize != 256, non-sequential blockNo, mismatched
///   numBlocks, unaligned targetAddr ((targetAddr & 0xFF) != 0), targetAddr
///   below map.flash_origin (protecting lower bootloader Flash), or
///   targetAddr + 256 exceeding map.flash_end().
/// - Any unused byte in data(256..476) or any partial final-row padding byte
///   beyond expected_bin.len() is non-zero.
/// - Reconstructed payload bytes (0..expected_bin.len()) differ at any byte from
///   expected_bin.
pub fn audit_uf2_image_bytes(
    uf2_bytes: &[u8],
    map: &CortexM4fMemoryMap,
    expected_family_id: Option<u32>,
    expected_bin: &[u8],
    label: &str,
) -> Result<Uf2ImageSummary, String> {
    map.validate()
        .map_err(|reason| format!("{label}: {reason}"))?;
    let flash_end = map.flash_end().expect("validated flash_end");

    if expected_bin.is_empty() {
        return Err(format!(
            "{label}: expected reference binary payload is empty"
        ));
    }
    if expected_family_id == Some(0) {
        return Err(format!(
            "{label}: expected UF2 family ID must not be Some(0)"
        ));
    }
    if (map.flash_origin & 0xFF) != 0 {
        return Err(format!(
            "{label}: configured Flash origin 0x{:08x} must be 256-byte aligned for UF2 row verification",
            map.flash_origin
        ));
    }
    if uf2_bytes.is_empty() || (uf2_bytes.len() % UF2_BLOCK_BYTES) != 0 {
        return Err(format!(
            "{label}: UF2 file length ({} bytes) must be a non-zero multiple of {UF2_BLOCK_BYTES}",
            uf2_bytes.len()
        ));
    }

    let total_blocks_usize = uf2_bytes.len() / UF2_BLOCK_BYTES;
    let expected_blocks_usize = (expected_bin.len() + (UF2_PAYLOAD_BYTES - 1)) / UF2_PAYLOAD_BYTES;
    if total_blocks_usize != expected_blocks_usize {
        return Err(format!(
            "{label}: UF2 block count ({total_blocks_usize}) does not match expected binary block count ({expected_blocks_usize} for {} payload bytes)",
            expected_bin.len()
        ));
    }
    let total_blocks = u32::try_from(total_blocks_usize)
        .map_err(|_| format!("{label}: UF2 block count overflows u32"))?;

    let (expected_flags, expected_word7) = match expected_family_id {
        Some(fid) => (UF2_FLAG_FAMILY_ID_PRESENT, fid),
        None => (0u32, 0u32),
    };
    let payload_u32 = u32::try_from(UF2_PAYLOAD_BYTES).expect("256 fits in u32");
    let mut reconstructed = Vec::with_capacity(total_blocks_usize * UF2_PAYLOAD_BYTES);
    let mut highest_end_addr = map.flash_origin;

    for block_idx in 0..total_blocks_usize {
        let off = block_idx * UF2_BLOCK_BYTES;
        let block = &uf2_bytes[off..off + UF2_BLOCK_BYTES];

        let magic0 = read_u32_le(block, 0, label, "UF2 magicStart0")?;
        let magic1 = read_u32_le(block, 4, label, "UF2 magicStart1")?;
        let flags = read_u32_le(block, 8, label, "UF2 flags")?;
        let target_addr = read_u32_le(block, 12, label, "UF2 targetAddr")?;
        let payload_size = read_u32_le(block, 16, label, "UF2 payloadSize")?;
        let block_no = read_u32_le(block, 20, label, "UF2 blockNo")?;
        let num_blocks = read_u32_le(block, 24, label, "UF2 numBlocks")?;
        let word7 = read_u32_le(block, 28, label, "UF2 fileSize/familyID")?;
        let magic_end = read_u32_le(block, 508, label, "UF2 magicEnd")?;

        if magic0 != UF2_MAGIC_START0 {
            return Err(format!(
                "{label}: block {block_idx} invalid magicStart0 0x{magic0:08x} (expected 0x{UF2_MAGIC_START0:08x})"
            ));
        }
        if magic1 != UF2_MAGIC_START1 {
            return Err(format!(
                "{label}: block {block_idx} invalid magicStart1 0x{magic1:08x} (expected 0x{UF2_MAGIC_START1:08x})"
            ));
        }
        if magic_end != UF2_MAGIC_END {
            return Err(format!(
                "{label}: block {block_idx} invalid magicEnd 0x{magic_end:08x} (expected 0x{UF2_MAGIC_END:08x})"
            ));
        }
        if (flags & UF2_FLAG_NOT_MAIN_FLASH) != 0 {
            return Err(format!(
                "{label}: block {block_idx} sets forbidden UF2_FLAG_NOT_MAIN_FLASH (0x{flags:08x})"
            ));
        }
        if flags != expected_flags {
            return Err(format!(
                "{label}: block {block_idx} flags 0x{flags:08x} do not match expected 0x{expected_flags:08x}"
            ));
        }
        if word7 != expected_word7 {
            return Err(format!(
                "{label}: block {block_idx} familyID/fileSize word 0x{word7:08x} does not match expected 0x{expected_word7:08x}"
            ));
        }
        if payload_size != payload_u32 {
            return Err(format!(
                "{label}: block {block_idx} payloadSize {payload_size} must equal {UF2_PAYLOAD_BYTES} bytes for Cortex-M4F UF2 row compatibility"
            ));
        }
        let expected_block_no = u32::try_from(block_idx).expect("checked block_idx u32");
        if block_no != expected_block_no {
            return Err(format!(
                "{label}: block {block_idx} has out-of-order blockNo {block_no} (expected {expected_block_no})"
            ));
        }
        if num_blocks != total_blocks {
            return Err(format!(
                "{label}: block {block_idx} reports numBlocks {num_blocks} (expected {total_blocks})"
            ));
        }
        if (target_addr & 0xFF) != 0 {
            return Err(format!(
                "{label}: block {block_idx} targetAddr 0x{target_addr:08x} is not 256-byte aligned"
            ));
        }
        if target_addr < map.flash_origin {
            return Err(format!(
                "{label}: block {block_idx} targetAddr 0x{target_addr:08x} intrudes below configured Flash origin 0x{:08x}",
                map.flash_origin
            ));
        }
        let expected_addr = map
            .flash_origin
            .checked_add(expected_block_no.saturating_mul(payload_u32))
            .ok_or_else(|| format!("{label}: block {block_idx} expected targetAddr overflow"))?;
        if target_addr != expected_addr {
            return Err(format!(
                "{label}: block {block_idx} non-contiguous targetAddr 0x{target_addr:08x} (expected 0x{expected_addr:08x})"
            ));
        }
        let block_end_addr = target_addr
            .checked_add(payload_u32)
            .ok_or_else(|| format!("{label}: block {block_idx} targetAddr range overflow"))?;
        if block_end_addr > flash_end {
            return Err(format!(
                "{label}: block {block_idx} Flash span [0x{target_addr:08x}..0x{block_end_addr:08x}) exceeds configured Flash end 0x{flash_end:08x}"
            ));
        }
        highest_end_addr = block_end_addr;

        // Every unused byte in data(256..476) (block offsets 288..508) must be 0x00.
        if let Some(rel_bad) = block[32 + UF2_PAYLOAD_BYTES..32 + UF2_DATA_FIELD_BYTES]
            .iter()
            .position(|&b| b != 0)
        {
            return Err(format!(
                "{label}: block {block_idx} contains non-zero byte 0x{:02x} in trailing UF2 data padding at data offset {}",
                block[32 + UF2_PAYLOAD_BYTES + rel_bad],
                UF2_PAYLOAD_BYTES + rel_bad
            ));
        }

        reconstructed.extend_from_slice(&block[32..32 + UF2_PAYLOAD_BYTES]);
    }

    if &reconstructed[..expected_bin.len()] != expected_bin {
        let mismatch_off = reconstructed[..expected_bin.len()]
            .iter()
            .zip(expected_bin.iter())
            .position(|(a, b)| a != b)
            .unwrap_or(0);
        return Err(format!(
            "{label}: UF2 payload mismatch against source .bin image at byte offset {mismatch_off}"
        ));
    }
    if let Some(pad_rel) = reconstructed[expected_bin.len()..]
        .iter()
        .position(|&b| b != 0)
    {
        return Err(format!(
            "{label}: final UF2 block contains non-zero tail padding byte 0x{:02x} at reconstructed offset {}",
            reconstructed[expected_bin.len() + pad_rel],
            expected_bin.len() + pad_rel
        ));
    }

    Ok(Uf2ImageSummary {
        block_count: total_blocks,
        base_address: map.flash_origin,
        end_address: highest_end_addr,
        binary_payload_bytes: expected_bin.len(),
        family_id: expected_family_id,
        sha3_256: sha3_256(uf2_bytes),
    })
}

#[cfg(test)]
mod tests {
    use crate::hash::sha3_256;

    use super::super::elf_arm_audit::tests::{
        build_synthetic_cortex_m4f_elf, SyntheticCortexM4fElfSpec,
    };
    use super::super::elf_arm_audit::{
        CortexM4fMemoryMap, CORTEX_M4F_SRAM_ORIGIN, CORTEX_M4F_SRAM_SIZE_BYTES,
    };
    use super::super::BOWFIN_CM4F_LD;
    use super::{
        audit_uf2_image_bytes, encode_uf2_image, extract_cortex_m4f_flat_binary,
        render_cortex_m4f_linker_script, UF2_BLOCK_BYTES, UF2_FLAG_FAMILY_ID_PRESENT,
        UF2_FLAG_NOT_MAIN_FLASH, UF2_MAGIC_END, UF2_MAGIC_START0, UF2_MAGIC_START1,
        UF2_PAYLOAD_BYTES,
    };

    /// Verify linker-script rendering, ELF-to-.bin physical LMA extraction
    /// (including non-zero .data initializers and NOLOAD .bss exclusion), UF2
    /// 512-byte framing across 0/1/255/256/257/512-byte payload boundaries with
    /// and without 32-bit family IDs, and fail-closed UF2 corruption rejections.
    #[test]
    fn firmware_bin_and_uf2_packaging_and_round_trip_auditor_enforce_boundaries() {
        // 1. Default memory map renders BOWFIN_CM4F_LD verbatim; bootloader-offset
        //    map renders exact hexadecimal origins and byte lengths.
        let default_ld =
            render_cortex_m4f_linker_script(&CortexM4fMemoryMap::DEFAULT).expect("default ld");
        assert_eq!(default_ld, BOWFIN_CM4F_LD);

        let uf2_map = CortexM4fMemoryMap {
            flash_origin: 0x0000_4000,
            flash_size: 496 * 1024,
            sram_origin: CORTEX_M4F_SRAM_ORIGIN,
            sram_size: CORTEX_M4F_SRAM_SIZE_BYTES,
        };
        let custom_ld = render_cortex_m4f_linker_script(&uf2_map).expect("custom ld");
        assert!(custom_ld.contains("FLASH (rx) : ORIGIN = 0x00004000, LENGTH = 507904"));
        assert!(custom_ld.contains("SRAM  (rw) : ORIGIN = 0x20000000, LENGTH = 196608"));
        assert!(!custom_ld.as_bytes().contains(&0x60));

        // 2. Flat .bin extraction from a 0x0000_4000 ELF with 64-byte .isr_vector,
        //    10-byte .text (padded across 6-byte gap to 8-byte aligned _sidata at
        //    0x0000_4050), 8-byte .data initializer, and 32-byte NOLOAD .bss.
        let text_10: [u8; 10] = [0x70, 0x47, 0x00, 0xBF, 0x00, 0xBF, 0x30, 0xBF, 0xFE, 0xE7];
        let data_8: [u8; 8] = [0x11, 0x22, 0x33, 0x44, 0xAA, 0xBB, 0xCC, 0xDD];
        let elf_bytes = build_synthetic_cortex_m4f_elf(&SyntheticCortexM4fElfSpec {
            text_bytes: &text_10,
            data_bytes: &data_8,
            bss_size: 32,
            ..SyntheticCortexM4fElfSpec::compliant_at_map(&uf2_map)
        });
        let bin_img = extract_cortex_m4f_flat_binary(&elf_bytes, &uf2_map, false, "test_cm4f.elf")
            .expect("extract flat binary");
        assert_eq!(bin_img.base_address, 0x0000_4000);
        // 64 (.isr_vector) + 10 (.text) + 6 (zero gap to 0x4050) + 8 (.data LMA) == 88 bytes;
        // 32-byte NOLOAD .bss in SRAM contributes 0 Flash bytes.
        assert_eq!(bin_img.bytes.len(), 88);
        assert_eq!(
            u32::from_le_bytes(bin_img.bytes[0..4].try_into().unwrap()),
            uf2_map.sram_end().unwrap()
        );
        assert_eq!(
            u32::from_le_bytes(bin_img.bytes[4..8].try_into().unwrap()),
            0x0000_4041
        );
        assert_eq!(&bin_img.bytes[64..74], &text_10);
        assert_eq!(&bin_img.bytes[74..80], &[0u8; 6]);
        assert_eq!(&bin_img.bytes[80..88], &data_8);
        assert_eq!(bin_img.sha3_256, sha3_256(&bin_img.bytes));

        // 3. UF2 boundary sweep: 0 bytes fails closed; 1, 255, 256, 257, and 512
        //    bytes emit exact 512-byte blocks with and without family ID 0x5511_4460.
        assert!(encode_uf2_image(0x0000_4000, &[], Some(0x5511_4460)).is_err());
        assert!(encode_uf2_image(0x0000_4080, &[0xAA], Some(0x5511_4460)).is_err());
        assert!(encode_uf2_image(0x0000_4000, &[0xAA], Some(0)).is_err());

        for (payload_len, expected_blocks) in
            [(1usize, 1u32), (255, 1), (256, 1), (257, 2), (512, 2)]
        {
            let sample_bin: Vec<u8> = (0..payload_len)
                .map(|i| u8::try_from((i * 37 + 13) & 0xFF).unwrap())
                .collect();

            for fam in [None, Some(0x5511_4460u32)] {
                let uf2 = encode_uf2_image(0x0000_4000, &sample_bin, fam)
                    .expect("UF2 encoding must succeed");
                assert_eq!(
                    uf2.len(),
                    usize::try_from(expected_blocks).unwrap() * UF2_BLOCK_BYTES
                );

                // Verify raw header/footer layout on block 0 directly.
                assert_eq!(
                    u32::from_le_bytes(uf2[0..4].try_into().unwrap()),
                    UF2_MAGIC_START0
                );
                assert_eq!(
                    u32::from_le_bytes(uf2[4..8].try_into().unwrap()),
                    UF2_MAGIC_START1
                );
                assert_eq!(
                    u32::from_le_bytes(uf2[8..12].try_into().unwrap()),
                    if fam.is_some() {
                        UF2_FLAG_FAMILY_ID_PRESENT
                    } else {
                        0
                    }
                );
                assert_eq!(
                    u32::from_le_bytes(uf2[12..16].try_into().unwrap()),
                    0x0000_4000
                );
                assert_eq!(
                    u32::from_le_bytes(uf2[16..20].try_into().unwrap()),
                    u32::try_from(UF2_PAYLOAD_BYTES).unwrap()
                );
                assert_eq!(u32::from_le_bytes(uf2[20..24].try_into().unwrap()), 0);
                assert_eq!(
                    u32::from_le_bytes(uf2[24..28].try_into().unwrap()),
                    expected_blocks
                );
                assert_eq!(
                    u32::from_le_bytes(uf2[28..32].try_into().unwrap()),
                    fam.unwrap_or(0)
                );
                assert_eq!(
                    u32::from_le_bytes(uf2[508..512].try_into().unwrap()),
                    UF2_MAGIC_END
                );

                let summary =
                    audit_uf2_image_bytes(&uf2, &uf2_map, fam, &sample_bin, "boundary.uf2")
                        .expect("UF2 structural round-trip audit must pass");
                assert_eq!(summary.block_count, expected_blocks);
                assert_eq!(summary.base_address, 0x0000_4000);
                assert_eq!(
                    summary.end_address,
                    0x0000_4000 + expected_blocks * u32::try_from(UF2_PAYLOAD_BYTES).unwrap()
                );
                assert_eq!(summary.binary_payload_bytes, payload_len);
                assert_eq!(summary.family_id, fam);
                assert_eq!(summary.sha3_256, sha3_256(&uf2));
            }
        }

        // 4. Adversarial UF2 negative corruption matrix: every failure must fail
        //    closed with zero Markdown backticks in the diagnostic string.
        let ref_bin: Vec<u8> = (0..300usize)
            .map(|i| u8::try_from((i * 19 + 5) & 0xFF).unwrap())
            .collect();
        let valid_uf2 =
            encode_uf2_image(0x0000_4000, &ref_bin, Some(0x5511_4460)).expect("valid 2-block uf2");
        assert_eq!(valid_uf2.len(), 1024);

        // 4a. Non-512-byte truncated UF2 file.
        let trunc_err = audit_uf2_image_bytes(
            &valid_uf2[..1000],
            &uf2_map,
            Some(0x5511_4460),
            &ref_bin,
            "trunc.uf2",
        )
        .unwrap_err();
        assert!(trunc_err.contains("multiple of 512"), "{trunc_err}");
        assert!(!trunc_err.as_bytes().contains(&0x60));

        // 4b. Corrupted magicStart0, magicStart1, and magicEnd.
        for (corrupt_off, expected_tag) in [
            (0usize, "magicStart0"),
            (4, "magicStart1"),
            (512 + 508, "magicEnd"),
        ] {
            let mut bad = valid_uf2.clone();
            bad[corrupt_off] ^= 0xFF;
            let err =
                audit_uf2_image_bytes(&bad, &uf2_map, Some(0x5511_4460), &ref_bin, "bad_magic.uf2")
                    .unwrap_err();
            assert!(err.contains(expected_tag), "{err}");
            assert!(!err.as_bytes().contains(&0x60));
        }

        // 4c. Forbidden UF2_FLAG_NOT_MAIN_FLASH and mismatched family ID.
        let mut noflash = valid_uf2.clone();
        let bad_flags = UF2_FLAG_FAMILY_ID_PRESENT | UF2_FLAG_NOT_MAIN_FLASH;
        noflash[8..12].copy_from_slice(&bad_flags.to_le_bytes());
        assert!(audit_uf2_image_bytes(
            &noflash,
            &uf2_map,
            Some(0x5511_4460),
            &ref_bin,
            "noflash.uf2"
        )
        .unwrap_err()
        .contains("UF2_FLAG_NOT_MAIN_FLASH"));

        let wrong_fam_err = audit_uf2_image_bytes(
            &valid_uf2,
            &uf2_map,
            Some(0x68ED_2B88),
            &ref_bin,
            "wrong_fam.uf2",
        )
        .unwrap_err();
        assert!(wrong_fam_err.contains("familyID"), "{wrong_fam_err}");

        // 4d. Swapped / out-of-order blockNo and wrong numBlocks.
        let mut swapped_blocks = Vec::with_capacity(1024);
        swapped_blocks.extend_from_slice(&valid_uf2[512..1024]);
        swapped_blocks.extend_from_slice(&valid_uf2[0..512]);
        assert!(audit_uf2_image_bytes(
            &swapped_blocks,
            &uf2_map,
            Some(0x5511_4460),
            &ref_bin,
            "swapped.uf2"
        )
        .unwrap_err()
        .contains("out-of-order blockNo"));

        let mut bad_num_blocks = valid_uf2.clone();
        bad_num_blocks[24..28].copy_from_slice(&99u32.to_le_bytes());
        assert!(audit_uf2_image_bytes(
            &bad_num_blocks,
            &uf2_map,
            Some(0x5511_4460),
            &ref_bin,
            "numblocks.uf2"
        )
        .unwrap_err()
        .contains("numBlocks"));

        // 4e. Non-256 payloadSize (which real uf2-samdx1 bootloaders silently skip!).
        let mut short_payload = valid_uf2.clone();
        short_payload[512 + 16..512 + 20].copy_from_slice(&44u32.to_le_bytes());
        assert!(audit_uf2_image_bytes(
            &short_payload,
            &uf2_map,
            Some(0x5511_4460),
            &ref_bin,
            "short_payload.uf2"
        )
        .unwrap_err()
        .contains("payloadSize"));

        // 4f. Non-zero byte in data(256..476) padding and non-zero byte in final
        //     256-byte row tail beyond expected_bin.len() (offset 300..512).
        let mut dirty_data_pad = valid_uf2.clone();
        dirty_data_pad[32 + 256 + 17] = 0xAA;
        assert!(audit_uf2_image_bytes(
            &dirty_data_pad,
            &uf2_map,
            Some(0x5511_4460),
            &ref_bin,
            "dirty_data_pad.uf2"
        )
        .unwrap_err()
        .contains("trailing UF2 data padding"));

        let mut dirty_tail_pad = valid_uf2.clone();
        // Block 1 holds payload bytes 256..300 (44 bytes at block offset 32..76);
        // block offset 80 lies in the partial-row zero-pad [76..288).
        dirty_tail_pad[512 + 80] = 0x7F;
        assert!(audit_uf2_image_bytes(
            &dirty_tail_pad,
            &uf2_map,
            Some(0x5511_4460),
            &ref_bin,
            "dirty_tail_pad.uf2"
        )
        .unwrap_err()
        .contains("tail padding"));

        // 4g. Payload byte mutation, bootloader overlap (< 0x0000_4000), and
        //     Flash ceiling overflow (> flash_origin + flash_size).
        let mut mutated_payload = valid_uf2.clone();
        mutated_payload[32 + 10] ^= 0x01;
        assert!(audit_uf2_image_bytes(
            &mutated_payload,
            &uf2_map,
            Some(0x5511_4460),
            &ref_bin,
            "mutated.uf2"
        )
        .unwrap_err()
        .contains("payload mismatch"));

        let unoffset_uf2 =
            encode_uf2_image(0x0000_0000, &ref_bin, Some(0x5511_4460)).expect("0x0 uf2");
        assert!(audit_uf2_image_bytes(
            &unoffset_uf2,
            &uf2_map,
            Some(0x5511_4460),
            &ref_bin,
            "boot_clobber.uf2"
        )
        .unwrap_err()
        .contains("below configured Flash origin"));

        let small_uf2_map = CortexM4fMemoryMap {
            flash_origin: 0x0000_4000,
            flash_size: 256, // Holds only 1 UF2 block; 2-block valid_uf2 overflows!
            sram_origin: CORTEX_M4F_SRAM_ORIGIN,
            sram_size: CORTEX_M4F_SRAM_SIZE_BYTES,
        };
        assert!(audit_uf2_image_bytes(
            &valid_uf2,
            &small_uf2_map,
            Some(0x5511_4460),
            &ref_bin,
            "overflow.uf2"
        )
        .unwrap_err()
        .contains("exceeds configured Flash end"));
    }
}
