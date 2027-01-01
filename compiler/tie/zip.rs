//! Pure-Rust deterministic STORED ZIP (.tie) archive writer and in-memory reader.
//!
//! Implements zero-dependency PKWARE ZIP STORED (compression method 0) archive
//! serialization and fail-closed in-memory parsing using 100% Rust std (Issues
//! #261 and #262):
//! - IEEE 802.3 reflected CRC-32 (polynomial 0xEDB8_8320) computed via a const
//!   256-entry lookup table and verified on every archive entry.
//! - Deterministic archive generation: forward-slash normalized relative entry
//!   paths sorted in strict lexicographic UTF-8 byte order, canonical PKWARE
//!   version 2.0 (20) made-by and needed-to-extract fields, canonical general-
//!   purpose flags (0x0000 for pure ASCII paths, 0x0800 for non-ASCII UTF-8
//!   paths), canonical MS-DOS epoch timestamp 1980-01-01 00:00:00 (time 0x0000,
//!   date 0x0021), zeroed internal and external file attributes, zero extra
//!   fields, zero comments, and contiguous Local File Header + Central Directory
//!   + EOCD framing producing byte-for-byte identical .tie archives across hosts.
//! - Strict bijective in-memory verification with zero temporary filesystem
//!   extraction: enforces archive/entry/count bounds, zero trailing bytes after
//!   EOCD, zero prepended or inter-entry slack bytes, exact canonical header
//!   fields matching encode_deterministic_stored_zip (so encode(decode(bytes))
//!   reproduces bytes identically), method == 0 (STORED), compressed_size ==
//!   uncompressed_size, IEEE 802.3 CRC-32 payload integrity, strict lexicographic
//!   entry ordering, case-insensitive path uniqueness, and zero path-traversal or
//!   OS-device components ("..", ".", leading/trailing "/", "\\", ":", NUL, or
//!   Unicode control characters).
//!
//! Per TC-001 (scripts/verify-rustc-164250.py), all structs in this module are
//! concrete types with zero generic bounds. Zero Markdown backticks appear
//! anywhere in source, comments, or diagnostics.

use std::collections::{BTreeMap, BTreeSet};

use crate::output_path::{sanitize_for_diagnostic, validate_portable_path_component};

/// Hard upper bound on total .tie archive byte size (16 MiB).
pub const MAX_TIE_ARCHIVE_BYTES: usize = 16 * 1024 * 1024;

/// Hard upper bound on a single uncompressed entry inside a .tie archive (8 MiB).
pub const MAX_TIE_ENTRY_BYTES: usize = 8 * 1024 * 1024;

/// Maximum number of file entries permitted inside a single .tie archive.
pub const MAX_TIE_ENTRIES: usize = 256;

/// Maximum UTF-8 byte length of a normalized relative path inside a .tie archive.
pub const MAX_TIE_PATH_BYTES: usize = 256;

/// PKWARE ZIP Local File Header 32-bit little-endian signature ("PK\x03\x04").
pub const ZIP_LOCAL_FILE_HEADER_SIG: u32 = 0x0403_4B50;

/// PKWARE ZIP Central Directory File Header 32-bit little-endian signature ("PK\x01\x02").
pub const ZIP_CENTRAL_DIR_HEADER_SIG: u32 = 0x0201_4B50;

/// PKWARE ZIP End of Central Directory (EOCD) 32-bit little-endian signature ("PK\x05\x06").
pub const ZIP_EOCD_SIG: u32 = 0x0605_4B50;

/// Fixed byte size of a ZIP Local File Header excluding filename and extra bytes.
const ZIP_LOCAL_HEADER_FIXED_BYTES: usize = 30;

/// Fixed byte size of a ZIP Central Directory File Header excluding filename, extra, and comment.
const ZIP_CENTRAL_HEADER_FIXED_BYTES: usize = 46;

/// Fixed byte size of a commentless ZIP End of Central Directory record.
const ZIP_EOCD_FIXED_BYTES: usize = 22;

/// PKWARE version 2.0 (20) required/made-by field for canonical STORED .tie archives.
pub const ZIP_VERSION_STORED_20: u16 = 20;

/// PKWARE compression method 0 (STORED, uncompressed).
pub const ZIP_METHOD_STORED: u16 = 0;

/// PKWARE general-purpose bit flag 11 indicating UTF-8 filename encoding.
pub const ZIP_FLAG_UTF8_PATH: u16 = 0x0800;

/// Deterministic MS-DOS epoch modification time for 00:00:00 (0x0000).
pub const ZIP_DOS_EPOCH_TIME: u16 = 0x0000;

/// Deterministic MS-DOS epoch modification date for 1980-01-01 ((0 << 9) | (1 << 5) | 1 == 0x0021).
pub const ZIP_DOS_EPOCH_DATE: u16 = 0x0021;

/// IEEE 802.3 reflected CRC-32 polynomial (0xEDB8_8320).
const CRC32_IEEE_POLY_REFLECTED: u32 = 0xEDB8_8320;

/// Build the 256-entry IEEE 802.3 reflected CRC-32 lookup table at compile time.
const fn build_crc32_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut idx = 0usize;
    while idx < 256 {
        let mut crc = idx as u32;
        let mut bit = 0;
        while bit < 8 {
            if (crc & 1) != 0 {
                crc = (crc >> 1) ^ CRC32_IEEE_POLY_REFLECTED;
            } else {
                crc >>= 1;
            }
            bit += 1;
        }
        table[idx] = crc;
        idx += 1;
    }
    table
}

/// Compile-time IEEE 802.3 CRC-32 lookup table.
const CRC32_TABLE: [u32; 256] = build_crc32_table();

/// Compute the IEEE 802.3 CRC-32 checksum over an arbitrary byte slice.
pub fn crc32_ieee(bytes: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &byte in bytes {
        let lookup_idx = ((crc as u8) ^ byte) as usize;
        crc = (crc >> 8) ^ CRC32_TABLE[lookup_idx];
    }
    !crc
}

/// Verified in-memory file entry extracted from or staged for a deterministic .tie archive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredZipEntry {
    pub path: String,
    pub crc32: u32,
    pub data: Vec<u8>,
}

/// Verified in-memory deterministic STORED ZIP (.tie) archive with sorted unique entries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredZipArchive {
    pub entries: Vec<StoredZipEntry>,
}

impl StoredZipArchive {
    /// Look up an entry by exact normalized forward-slash relative path.
    pub fn entry(&self, path: &str) -> Option<&StoredZipEntry> {
        self.entries
            .binary_search_by(|item| item.path.as_bytes().cmp(path.as_bytes()))
            .ok()
            .map(|idx| &self.entries[idx])
    }
}

/// Validate a relative entry path inside a .tie archive, rejecting empty paths,
/// overlong paths, leading or trailing slashes, backslashes, colons/drive prefixes,
/// empty segments, "." or ".." traversal components, NUL bytes, and Unicode
/// control characters (C0, DEL, and C1).
pub fn validate_tie_archive_path(path: &str, label: &str) -> Result<(), String> {
    let label_owned = sanitize_for_diagnostic(label);
    let label = label_owned.as_str();
    if path.is_empty() {
        return Err(format!("{label}: archive entry path must not be empty"));
    }
    for ch in path.chars() {
        if ch.is_control() {
            return Err(format!(
                "{label}: archive entry path contains forbidden control character U+{:04X}",
                u32::from(ch)
            ));
        }
    }
    if path.len() > MAX_TIE_PATH_BYTES {
        return Err(format!(
            "{label}: archive entry path '{}' ({} bytes) exceeds {MAX_TIE_PATH_BYTES}-byte limit",
            sanitize_for_diagnostic(path),
            path.len()
        ));
    }
    for byte in path.bytes() {
        if byte == b'\\' {
            return Err(format!(
                "{label}: archive entry path '{}' contains forbidden backslash separator '\\'",
                sanitize_for_diagnostic(path)
            ));
        }
        if byte == b':' {
            return Err(format!(
                "{label}: archive entry path '{}' contains forbidden drive or stream separator ':'",
                sanitize_for_diagnostic(path)
            ));
        }
    }
    if path.starts_with('/') {
        return Err(format!(
            "{label}: archive entry path '{}' must be relative (leading '/' is forbidden)",
            sanitize_for_diagnostic(path)
        ));
    }
    if path.ends_with('/') {
        return Err(format!(
            "{label}: archive entry path '{}' must name a regular file (trailing '/' directory entries are forbidden)",
            sanitize_for_diagnostic(path)
        ));
    }
    for segment in path.split('/') {
        if segment.is_empty() {
            return Err(format!(
                "{label}: archive entry path '{}' contains an empty '//' path segment",
                sanitize_for_diagnostic(path)
            ));
        }
        if segment == "." || segment == ".." {
            return Err(format!(
                "{label}: archive entry path '{}' contains forbidden traversal segment '{segment}'",
                sanitize_for_diagnostic(path)
            ));
        }
        validate_portable_path_component(segment, label)?;
    }
    Ok(())
}

/// Perform context-free, idempotent Unicode case folding across an archive path
/// or directory prefix using 100% Rust std with zero external crates.
///
/// Applying two per-scalar [char::to_uppercase] -> [char::to_lowercase] passes
/// avoids context-sensitive str::to_lowercase rules (such as Greek Final_Sigma
/// mapping U+03A3 'Σ' before '_' or '/' to U+03C2 while leaving U+03C3 'σ'
/// distinct) and closes two-hop folding chains (such as U+1E9E -> U+00DF -> "ss")
/// alongside one-way case mappings (U+017F long-s -> 's', U+00B5 micro sign ->
/// U+03BC Greek mu, and Latin ligatures) that collide on Windows NTFS and macOS
/// case-insensitive APFS/HFS+ volumes.
fn fold_archive_path_case(raw: &str) -> String {
    raw.chars()
        .flat_map(char::to_uppercase)
        .flat_map(char::to_lowercase)
        .flat_map(char::to_uppercase)
        .flat_map(char::to_lowercase)
        .collect()
}

/// Concrete collision tracker rejecting exact duplicates, full-path Unicode
/// case-folding collisions, directory-segment Unicode case-folding collisions
/// (such as Drivers/a.bow versus drivers/b.bow or Greek Final_Sigma prefixes),
/// and file-versus-directory prefix collisions inside .tie archives across
/// case-sensitive and case-insensitive host filesystems.
#[derive(Default)]
struct ArchivePathCollisionSet {
    exact_files: BTreeSet<String>,
    folded_files: BTreeMap<String, String>,
    folded_dirs: BTreeMap<String, String>,
}

impl ArchivePathCollisionSet {
    fn record_entry(&mut self, archive_path: &str, label: &str) -> Result<(), String> {
        let safe_label = sanitize_for_diagnostic(label);
        let safe_path = sanitize_for_diagnostic(archive_path);
        if !self.exact_files.insert(archive_path.to_owned()) {
            return Err(format!(
                "{safe_label}: duplicate archive entry path '{safe_path}'"
            ));
        }

        for (byte_idx, ch) in archive_path.char_indices() {
            if ch == '/' {
                let dir_exact = &archive_path[..byte_idx];
                let dir_folded = fold_archive_path_case(dir_exact);
                if let Some(existing_file) = self.folded_files.get(&dir_folded) {
                    return Err(format!(
                        "{safe_label}: case-colliding archive entry path '{safe_path}' conflicts with file '{}'",
                        sanitize_for_diagnostic(existing_file)
                    ));
                }
                match self.folded_dirs.get(&dir_folded) {
                    Some(prev_dir_exact) if prev_dir_exact != dir_exact => {
                        return Err(format!(
                            "{safe_label}: case-colliding archive directory segment '{}' in '{safe_path}' conflicts with '{}'",
                            sanitize_for_diagnostic(dir_exact),
                            sanitize_for_diagnostic(prev_dir_exact)
                        ));
                    }
                    Some(_) => {}
                    None => {
                        self.folded_dirs.insert(dir_folded, dir_exact.to_owned());
                    }
                }
            }
        }

        let file_folded = fold_archive_path_case(archive_path);
        if let Some(existing_dir) = self.folded_dirs.get(&file_folded) {
            return Err(format!(
                "{safe_label}: case-colliding archive entry path '{safe_path}' conflicts with directory '{}'",
                sanitize_for_diagnostic(existing_dir)
            ));
        }
        if let Some(existing_file) = self
            .folded_files
            .insert(file_folded, archive_path.to_owned())
        {
            return Err(format!(
                "{safe_label}: case-colliding archive entry path '{safe_path}' conflicts with '{}'",
                sanitize_for_diagnostic(&existing_file)
            ));
        }
        Ok(())
    }
}

/// Read a 16-bit little-endian unsigned integer from bytes at offset.
fn read_u16_le(bytes: &[u8], offset: usize) -> Option<u16> {
    let slice = bytes.get(offset..offset.checked_add(2)?)?;
    Some(u16::from_le_bytes([slice[0], slice[1]]))
}

/// Read a 32-bit little-endian unsigned integer from bytes at offset.
fn read_u32_le(bytes: &[u8], offset: usize) -> Option<u32> {
    let slice = bytes.get(offset..offset.checked_add(4)?)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

/// Serialize a non-empty collection of (relative_path, payload_bytes) entries into
/// a canonical, deterministic PKWARE STORED ZIP (.tie) byte vector.
///
/// Entries are validated, deduplicated (both exact and Unicode case-insensitively),
/// sorted lexicographically by normalized UTF-8 path bytes, stamped with the
/// zeroed MS-DOS epoch timestamp 1980-01-01 00:00:00, and written without extra
/// fields or comments so repeated runs across any OS emit byte-identical archives.
pub fn encode_deterministic_stored_zip(
    raw_entries: &[(String, Vec<u8>)],
    label: &str,
) -> Result<Vec<u8>, String> {
    let label_owned = sanitize_for_diagnostic(label);
    let label = label_owned.as_str();
    if raw_entries.is_empty() {
        return Err(format!(
            "{label}: .tie archive must contain at least one file entry"
        ));
    }
    if raw_entries.len() > MAX_TIE_ENTRIES {
        return Err(format!(
            "{label}: .tie archive entry count ({}) exceeds {MAX_TIE_ENTRIES} maximum",
            raw_entries.len()
        ));
    }

    let mut sorted: Vec<(String, &[u8])> = Vec::with_capacity(raw_entries.len());
    for (path, data) in raw_entries {
        validate_tie_archive_path(path, label)?;
        if data.len() > MAX_TIE_ENTRY_BYTES {
            return Err(format!(
                "{label}: entry '{}' ({} bytes) exceeds {MAX_TIE_ENTRY_BYTES}-byte entry ceiling",
                sanitize_for_diagnostic(path),
                data.len()
            ));
        }
        sorted.push((path.clone(), data.as_slice()));
    }
    sorted.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));

    let mut collisions = ArchivePathCollisionSet::default();
    for (entry_path, _) in &sorted {
        collisions.record_entry(entry_path, label)?;
    }

    // Pre-calculate exact output size and enforce MAX_TIE_ARCHIVE_BYTES before allocating.
    let mut local_bytes_total: usize = 0;
    let mut central_bytes_total: usize = 0;
    for (path, data) in &sorted {
        local_bytes_total = local_bytes_total
            .checked_add(ZIP_LOCAL_HEADER_FIXED_BYTES)
            .and_then(|n| n.checked_add(path.len()))
            .and_then(|n| n.checked_add(data.len()))
            .ok_or_else(|| format!("{label}: .tie archive size calculation overflow"))?;
        central_bytes_total = central_bytes_total
            .checked_add(ZIP_CENTRAL_HEADER_FIXED_BYTES)
            .and_then(|n| n.checked_add(path.len()))
            .ok_or_else(|| format!("{label}: .tie central directory size overflow"))?;
    }
    let total_archive_bytes = local_bytes_total
        .checked_add(central_bytes_total)
        .and_then(|n| n.checked_add(ZIP_EOCD_FIXED_BYTES))
        .ok_or_else(|| format!("{label}: .tie total archive byte overflow"))?;
    if total_archive_bytes > MAX_TIE_ARCHIVE_BYTES {
        return Err(format!(
            "{label}: .tie archive size ({total_archive_bytes} bytes) exceeds {MAX_TIE_ARCHIVE_BYTES}-byte ceiling"
        ));
    }

    let mut out = Vec::with_capacity(total_archive_bytes);
    let mut central_dir = Vec::with_capacity(central_bytes_total);

    for (path, data) in &sorted {
        let local_offset = u32::try_from(out.len())
            .map_err(|_| format!("{label}: local header offset exceeds 32-bit ZIP limit"))?;
        let name_len = u16::try_from(path.len())
            .map_err(|_| format!("{label}: entry path length exceeds 16-bit ZIP limit"))?;
        let data_len = u32::try_from(data.len())
            .map_err(|_| format!("{label}: entry payload exceeds 32-bit ZIP limit"))?;
        let crc = crc32_ieee(data);
        let flags: u16 = if path.is_ascii() {
            0x0000
        } else {
            ZIP_FLAG_UTF8_PATH
        };

        // Write 30-byte Local File Header + filename + uncompressed payload.
        out.extend_from_slice(&ZIP_LOCAL_FILE_HEADER_SIG.to_le_bytes());
        out.extend_from_slice(&ZIP_VERSION_STORED_20.to_le_bytes());
        out.extend_from_slice(&flags.to_le_bytes());
        out.extend_from_slice(&ZIP_METHOD_STORED.to_le_bytes());
        out.extend_from_slice(&ZIP_DOS_EPOCH_TIME.to_le_bytes());
        out.extend_from_slice(&ZIP_DOS_EPOCH_DATE.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&data_len.to_le_bytes());
        out.extend_from_slice(&data_len.to_le_bytes());
        out.extend_from_slice(&name_len.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra field length = 0
        out.extend_from_slice(path.as_bytes());
        out.extend_from_slice(data);

        // Append matching 46-byte Central Directory File Header + filename.
        central_dir.extend_from_slice(&ZIP_CENTRAL_DIR_HEADER_SIG.to_le_bytes());
        central_dir.extend_from_slice(&ZIP_VERSION_STORED_20.to_le_bytes()); // version made by
        central_dir.extend_from_slice(&ZIP_VERSION_STORED_20.to_le_bytes()); // version needed
        central_dir.extend_from_slice(&flags.to_le_bytes());
        central_dir.extend_from_slice(&ZIP_METHOD_STORED.to_le_bytes());
        central_dir.extend_from_slice(&ZIP_DOS_EPOCH_TIME.to_le_bytes());
        central_dir.extend_from_slice(&ZIP_DOS_EPOCH_DATE.to_le_bytes());
        central_dir.extend_from_slice(&crc.to_le_bytes());
        central_dir.extend_from_slice(&data_len.to_le_bytes());
        central_dir.extend_from_slice(&data_len.to_le_bytes());
        central_dir.extend_from_slice(&name_len.to_le_bytes());
        central_dir.extend_from_slice(&0u16.to_le_bytes()); // extra field length = 0
        central_dir.extend_from_slice(&0u16.to_le_bytes()); // file comment length = 0
        central_dir.extend_from_slice(&0u16.to_le_bytes()); // disk number start = 0
        central_dir.extend_from_slice(&0u16.to_le_bytes()); // internal file attributes = 0
        central_dir.extend_from_slice(&0u32.to_le_bytes()); // external file attributes = 0
        central_dir.extend_from_slice(&local_offset.to_le_bytes());
        central_dir.extend_from_slice(path.as_bytes());
    }

    let cd_offset = u32::try_from(out.len())
        .map_err(|_| format!("{label}: central directory offset exceeds 32-bit ZIP limit"))?;
    let cd_size = u32::try_from(central_dir.len())
        .map_err(|_| format!("{label}: central directory size exceeds 32-bit ZIP limit"))?;
    let entry_count = u16::try_from(sorted.len())
        .map_err(|_| format!("{label}: entry count exceeds 16-bit ZIP limit"))?;

    out.extend_from_slice(&central_dir);

    // Append 22-byte End of Central Directory (EOCD) record with zero comment length.
    out.extend_from_slice(&ZIP_EOCD_SIG.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // number of this disk
    out.extend_from_slice(&0u16.to_le_bytes()); // disk where central directory starts
    out.extend_from_slice(&entry_count.to_le_bytes()); // entries on this disk
    out.extend_from_slice(&entry_count.to_le_bytes()); // total entries
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // archive comment length = 0

    debug_assert_eq!(out.len(), total_archive_bytes);
    Ok(out)
}

/// Internal parsed Central Directory record cross-checked against its Local File Header.
struct CentralEntryMeta {
    path: String,
    flags: u16,
    crc32: u32,
    size: u32,
    local_header_offset: u32,
}

/// Parse and verify a deterministic PKWARE STORED ZIP (.tie) archive entirely in
/// memory without touching the filesystem, failing closed on any deviation from
/// canonical encode_deterministic_stored_zip header framing (version_made_by == 20,
/// version_needed == 20, flags == 0x0000 for ASCII or 0x0800 for non-ASCII UTF-8,
/// method == 0 STORED, mod_time == 0x0000, mod_date == 0x0021, internal/external
/// file attributes == 0), CRC-32 mismatches, Local/Central header discrepancies,
/// extra fields, comments, slack or trailing bytes, unsorted or duplicate paths,
/// path traversal, or archive/entry size violations.
pub fn decode_deterministic_stored_zip(
    bytes: &[u8],
    label: &str,
) -> Result<StoredZipArchive, String> {
    let label_owned = sanitize_for_diagnostic(label);
    let label = label_owned.as_str();
    if bytes.len() > MAX_TIE_ARCHIVE_BYTES {
        return Err(format!(
            "{label}: .tie archive size ({} bytes) exceeds {MAX_TIE_ARCHIVE_BYTES}-byte ceiling",
            bytes.len()
        ));
    }
    if bytes.len() < ZIP_EOCD_FIXED_BYTES {
        return Err(format!(
            "{label}: truncated .tie archive ({} bytes, minimum {ZIP_EOCD_FIXED_BYTES} bytes)",
            bytes.len()
        ));
    }

    // Deterministic .tie archives forbid archive comments and trailing bytes, so the
    // 22-byte EOCD record must sit at the exact tail of the byte slice. If an EOCD
    // signature appears earlier due to appended trailing garbage or an archive comment,
    // classify that specifically so diagnostics are unambiguous.
    let eocd_pos = bytes.len() - ZIP_EOCD_FIXED_BYTES;
    let tail_sig = read_u32_le(bytes, eocd_pos).unwrap_or(0);
    if tail_sig != ZIP_EOCD_SIG {
        let has_earlier_eocd = bytes.windows(4).any(|w| w == ZIP_EOCD_SIG.to_le_bytes());
        if has_earlier_eocd {
            return Err(format!(
                "{label}: .tie archive contains forbidden trailing bytes or archive comment after End of Central Directory"
            ));
        }
        return Err(format!(
            "{label}: invalid .tie archive (missing ZIP End of Central Directory signature 0x{ZIP_EOCD_SIG:08x})"
        ));
    }

    let disk_num = read_u16_le(bytes, eocd_pos + 4).unwrap();
    let cd_disk = read_u16_le(bytes, eocd_pos + 6).unwrap();
    let disk_entries = read_u16_le(bytes, eocd_pos + 8).unwrap();
    let total_entries = read_u16_le(bytes, eocd_pos + 10).unwrap();
    let cd_size = read_u32_le(bytes, eocd_pos + 12).unwrap();
    let cd_offset = read_u32_le(bytes, eocd_pos + 16).unwrap();
    let eocd_comment_len = read_u16_le(bytes, eocd_pos + 20).unwrap();

    if eocd_comment_len != 0 {
        return Err(format!(
            "{label}: .tie archive EOCD comment length must be 0, found {eocd_comment_len}"
        ));
    }
    if disk_num != 0 || cd_disk != 0 || disk_entries != total_entries {
        return Err(format!(
            "{label}: multi-disk ZIP archives are forbidden in .tie packages"
        ));
    }
    if total_entries == 0 {
        return Err(format!("{label}: .tie archive contains zero entries"));
    }
    let entry_count = usize::from(total_entries);
    if entry_count > MAX_TIE_ENTRIES {
        return Err(format!(
            "{label}: .tie archive entry count ({entry_count}) exceeds {MAX_TIE_ENTRIES} maximum"
        ));
    }

    let cd_offset_usize = usize::try_from(cd_offset)
        .map_err(|_| format!("{label}: central directory offset overflow"))?;
    let cd_size_usize = usize::try_from(cd_size)
        .map_err(|_| format!("{label}: central directory size overflow"))?;
    let cd_end = cd_offset_usize
        .checked_add(cd_size_usize)
        .ok_or_else(|| format!("{label}: central directory range overflow"))?;
    if cd_end != eocd_pos {
        return Err(format!(
            "{label}: central directory end (offset {cd_end}) must immediately precede EOCD (offset {eocd_pos}) with zero slack bytes"
        ));
    }

    // 1. Parse and validate all Central Directory File Headers against exact canonical values.
    let mut central_entries: Vec<CentralEntryMeta> = Vec::with_capacity(entry_count);
    let mut collisions = ArchivePathCollisionSet::default();
    let mut cursor = cd_offset_usize;

    for idx in 0..entry_count {
        let header_end = cursor
            .checked_add(ZIP_CENTRAL_HEADER_FIXED_BYTES)
            .ok_or_else(|| format!("{label}: central directory header {idx} offset overflow"))?;
        if header_end > cd_end {
            return Err(format!(
                "{label}: truncated central directory header at entry {idx}"
            ));
        }
        let sig = read_u32_le(bytes, cursor).unwrap();
        if sig != ZIP_CENTRAL_DIR_HEADER_SIG {
            return Err(format!(
                "{label}: invalid central directory signature 0x{sig:08x} at entry {idx}"
            ));
        }
        let version_made_by = read_u16_le(bytes, cursor + 4).unwrap();
        let version_needed = read_u16_le(bytes, cursor + 6).unwrap();
        let flags = read_u16_le(bytes, cursor + 8).unwrap();
        let method = read_u16_le(bytes, cursor + 10).unwrap();
        let mod_time = read_u16_le(bytes, cursor + 12).unwrap();
        let mod_date = read_u16_le(bytes, cursor + 14).unwrap();
        let crc32 = read_u32_le(bytes, cursor + 16).unwrap();
        let comp_size = read_u32_le(bytes, cursor + 20).unwrap();
        let uncomp_size = read_u32_le(bytes, cursor + 24).unwrap();
        let name_len = usize::from(read_u16_le(bytes, cursor + 28).unwrap());
        let extra_len = usize::from(read_u16_le(bytes, cursor + 30).unwrap());
        let comment_len = usize::from(read_u16_le(bytes, cursor + 32).unwrap());
        let disk_start = read_u16_le(bytes, cursor + 34).unwrap();
        let internal_file_attributes = read_u16_le(bytes, cursor + 36).unwrap();
        let external_file_attributes = read_u32_le(bytes, cursor + 38).unwrap();
        let local_header_offset = read_u32_le(bytes, cursor + 42).unwrap();

        if version_made_by != ZIP_VERSION_STORED_20 {
            return Err(format!(
                "{label}: non-canonical ZIP version_made_by {version_made_by} (0x{version_made_by:04x}) on central entry {idx}; expected {ZIP_VERSION_STORED_20}"
            ));
        }
        if version_needed != ZIP_VERSION_STORED_20 {
            return Err(format!(
                "{label}: non-canonical ZIP version_needed {version_needed} (0x{version_needed:04x}) on central entry {idx}; expected {ZIP_VERSION_STORED_20}"
            ));
        }
        if (flags & !ZIP_FLAG_UTF8_PATH) != 0 {
            return Err(format!(
                "{label}: unsupported ZIP general-purpose flags 0x{flags:04x} on central entry {idx} (encryption and data descriptors are forbidden)"
            ));
        }
        if method != ZIP_METHOD_STORED {
            return Err(format!(
                "{label}: unsupported ZIP compression method {method} on entry {idx} (only STORED method 0 is permitted in .tie archives)"
            ));
        }
        if mod_time != ZIP_DOS_EPOCH_TIME || mod_date != ZIP_DOS_EPOCH_DATE {
            return Err(format!(
                "{label}: non-canonical DOS timestamp (time=0x{mod_time:04x}, date=0x{mod_date:04x}) on entry {idx}; .tie archives require 1980-01-01 00:00:00 (time=0x{ZIP_DOS_EPOCH_TIME:04x}, date=0x{ZIP_DOS_EPOCH_DATE:04x})"
            ));
        }
        if comp_size != uncomp_size {
            return Err(format!(
                "{label}: STORED entry {idx} has mismatched compressed ({comp_size}) and uncompressed ({uncomp_size}) sizes"
            ));
        }
        let size_usize = usize::try_from(uncomp_size)
            .map_err(|_| format!("{label}: entry {idx} size conversion overflow"))?;
        if size_usize > MAX_TIE_ENTRY_BYTES {
            return Err(format!(
                "{label}: entry {idx} size ({size_usize} bytes) exceeds {MAX_TIE_ENTRY_BYTES}-byte ceiling"
            ));
        }
        if extra_len != 0 || comment_len != 0 {
            return Err(format!(
                "{label}: non-deterministic extra field ({extra_len} B) or comment ({comment_len} B) on central entry {idx} is forbidden in .tie archives"
            ));
        }
        if disk_start != 0 {
            return Err(format!(
                "{label}: non-zero disk start {disk_start} on central entry {idx}"
            ));
        }
        if internal_file_attributes != 0 {
            return Err(format!(
                "{label}: non-canonical ZIP internal_file_attributes 0x{internal_file_attributes:04x} on central entry {idx}; expected 0x0000"
            ));
        }
        if external_file_attributes != 0 {
            return Err(format!(
                "{label}: non-canonical ZIP external_file_attributes 0x{external_file_attributes:08x} on central entry {idx}; expected 0x00000000"
            ));
        }

        let name_end = header_end
            .checked_add(name_len)
            .ok_or_else(|| format!("{label}: central entry {idx} name offset overflow"))?;
        if name_end > cd_end {
            return Err(format!(
                "{label}: central entry {idx} filename extends past central directory"
            ));
        }
        let path_str = std::str::from_utf8(&bytes[header_end..name_end])
            .map_err(|_| format!("{label}: central entry {idx} filename is not valid UTF-8"))?;
        validate_tie_archive_path(path_str, label)?;

        let expected_flags: u16 = if path_str.is_ascii() {
            0x0000
        } else {
            ZIP_FLAG_UTF8_PATH
        };
        if flags != expected_flags {
            return Err(format!(
                "{label}: non-canonical ZIP general-purpose flags 0x{flags:04x} for '{}' on central entry {idx}; expected 0x{expected_flags:04x}",
                sanitize_for_diagnostic(path_str)
            ));
        }

        if let Some(prev) = central_entries.last() {
            if prev.path == path_str {
                return Err(format!(
                    "{label}: duplicate archive entry path '{}'",
                    sanitize_for_diagnostic(path_str)
                ));
            }
            if prev.path.as_bytes() > path_str.as_bytes() {
                return Err(format!(
                    "{label}: non-deterministic entry order ('{}' precedes '{}'; entries must be sorted lexicographically)",
                    sanitize_for_diagnostic(&prev.path),
                    sanitize_for_diagnostic(path_str)
                ));
            }
        }
        collisions.record_entry(path_str, label)?;

        central_entries.push(CentralEntryMeta {
            path: path_str.to_owned(),
            flags,
            crc32,
            size: uncomp_size,
            local_header_offset,
        });
        cursor = name_end;
    }

    if cursor != cd_end {
        return Err(format!(
            "{label}: central directory has {} unparsed trailing bytes",
            cd_end - cursor
        ));
    }

    // 2. Walk Local File Headers contiguously from offset 0 to cd_offset, verifying
    //    exact canonical values, field-by-field parity with Central Directory, and IEEE 802.3 CRC-32.
    let mut expected_local_offset: usize = 0;
    let mut verified_entries: Vec<StoredZipEntry> = Vec::with_capacity(entry_count);

    for meta in &central_entries {
        let safe_meta_path = sanitize_for_diagnostic(&meta.path);
        let recorded_offset = usize::try_from(meta.local_header_offset)
            .map_err(|_| format!("{label}: local header offset overflow for '{safe_meta_path}'"))?;
        if recorded_offset != expected_local_offset {
            return Err(format!(
                "{label}: non-contiguous local header offset for '{safe_meta_path}' (recorded {recorded_offset}, expected {expected_local_offset}; slack or overlapping ranges are forbidden)"
            ));
        }
        let fixed_end = expected_local_offset
            .checked_add(ZIP_LOCAL_HEADER_FIXED_BYTES)
            .ok_or_else(|| {
                format!("{label}: local header offset overflow for '{safe_meta_path}'")
            })?;
        if fixed_end > cd_offset_usize {
            return Err(format!(
                "{label}: local header for '{safe_meta_path}' intrudes into central directory"
            ));
        }

        let local_sig = read_u32_le(bytes, expected_local_offset).unwrap();
        if local_sig != ZIP_LOCAL_FILE_HEADER_SIG {
            return Err(format!(
                "{label}: invalid local file header signature 0x{local_sig:08x} for '{safe_meta_path}'"
            ));
        }
        let local_ver = read_u16_le(bytes, expected_local_offset + 4).unwrap();
        let local_flags = read_u16_le(bytes, expected_local_offset + 6).unwrap();
        let local_method = read_u16_le(bytes, expected_local_offset + 8).unwrap();
        let local_time = read_u16_le(bytes, expected_local_offset + 10).unwrap();
        let local_date = read_u16_le(bytes, expected_local_offset + 12).unwrap();
        let local_crc = read_u32_le(bytes, expected_local_offset + 14).unwrap();
        let local_comp = read_u32_le(bytes, expected_local_offset + 18).unwrap();
        let local_uncomp = read_u16_or_u32_size(bytes, expected_local_offset + 22);
        let local_name_len = usize::from(read_u16_le(bytes, expected_local_offset + 26).unwrap());
        let local_extra_len = usize::from(read_u16_le(bytes, expected_local_offset + 28).unwrap());

        if local_extra_len != 0 {
            return Err(format!(
                "{label}: non-deterministic local extra field ({local_extra_len} B) on '{safe_meta_path}' is forbidden in .tie archives"
            ));
        }
        if local_ver != ZIP_VERSION_STORED_20
            || local_flags != meta.flags
            || local_method != ZIP_METHOD_STORED
            || local_time != ZIP_DOS_EPOCH_TIME
            || local_date != ZIP_DOS_EPOCH_DATE
            || local_crc != meta.crc32
            || local_comp != meta.size
            || local_uncomp != meta.size
            || local_name_len != meta.path.len()
        {
            return Err(format!(
                "{label}: Local File Header does not match canonical Central Directory metadata for '{safe_meta_path}'"
            ));
        }

        let name_end = fixed_end.checked_add(local_name_len).ok_or_else(|| {
            format!("{label}: local filename end overflow for '{safe_meta_path}'")
        })?;
        let payload_len = usize::try_from(meta.size).unwrap();
        let payload_end = name_end
            .checked_add(payload_len)
            .ok_or_else(|| format!("{label}: local payload end overflow for '{safe_meta_path}'"))?;
        if payload_end > cd_offset_usize {
            return Err(format!(
                "{label}: payload for '{safe_meta_path}' extends into central directory"
            ));
        }

        if &bytes[fixed_end..name_end] != meta.path.as_bytes() {
            return Err(format!(
                "{label}: Local File Header filename differs from Central Directory path '{safe_meta_path}'"
            ));
        }

        let payload = &bytes[name_end..payload_end];
        let computed_crc = crc32_ieee(payload);
        if computed_crc != meta.crc32 {
            return Err(format!(
                "{label}: CRC-32 mismatch on '{safe_meta_path}' (header 0x{:08x}, computed 0x{computed_crc:08x})",
                meta.crc32
            ));
        }

        verified_entries.push(StoredZipEntry {
            path: meta.path.clone(),
            crc32: computed_crc,
            data: payload.to_vec(),
        });
        expected_local_offset = payload_end;
    }

    if expected_local_offset != cd_offset_usize {
        return Err(format!(
            "{label}: unreferenced slack bytes between last local entry (offset {expected_local_offset}) and central directory (offset {cd_offset_usize})"
        ));
    }

    Ok(StoredZipArchive {
        entries: verified_entries,
    })
}

/// Read the 32-bit little-endian uncompressed size field from a checked 30-byte Local File Header.
fn read_u16_or_u32_size(bytes: &[u8], offset: usize) -> u32 {
    read_u32_le(bytes, offset).unwrap()
}

#[cfg(test)]
mod tests {
    use crate::hash::sha3_256;

    use super::{
        crc32_ieee, decode_deterministic_stored_zip, encode_deterministic_stored_zip,
        validate_tie_archive_path, ZIP_CENTRAL_DIR_HEADER_SIG, ZIP_DOS_EPOCH_DATE,
        ZIP_DOS_EPOCH_TIME, ZIP_FLAG_UTF8_PATH, ZIP_LOCAL_FILE_HEADER_SIG, ZIP_VERSION_STORED_20,
    };

    // Verify IEEE 802.3 CRC-32 standard check vectors, order-independent byte-for-byte
    // deterministic STORED ZIP encoding, zeroed 1980-01-01 timestamps, in-memory
    // decoding, and fail-closed rejection of path traversal, duplicate/case-colliding
    // paths, non-STORED methods, CRC-32 tampering, Local/Central header mismatches,
    // unsorted entries, slack space, and trailing garbage bytes.
    #[test]
    fn deterministic_stored_zip_round_trips_crc32_and_rejects_tampering_and_traversal() {
        assert_eq!(crc32_ieee(b""), 0x0000_0000);
        assert_eq!(crc32_ieee(b"123456789"), 0xCBF4_3926);

        let entries_order_a = vec![
            ("tie.toml".to_owned(), b"[tie]\nschema = 1\n".to_vec()),
            ("chip/clock.bow".to_owned(), b"// clock\n".to_vec()),
            ("board.bow".to_owned(), b"// board\n".to_vec()),
        ];
        let entries_order_b = vec![
            ("board.bow".to_owned(), b"// board\n".to_vec()),
            ("tie.toml".to_owned(), b"[tie]\nschema = 1\n".to_vec()),
            ("chip/clock.bow".to_owned(), b"// clock\n".to_vec()),
        ];

        let zip_a = encode_deterministic_stored_zip(&entries_order_a, "order_a.tie").unwrap();
        let zip_b = encode_deterministic_stored_zip(&entries_order_b, "order_b.tie").unwrap();
        assert_eq!(
            zip_a, zip_b,
            "STORED ZIP writer must be permutation-invariant"
        );
        assert_eq!(sha3_256(&zip_a), sha3_256(&zip_b));

        // Verify Local Header 0 carries PK\x03\x04, method 0, and 1980-01-01 00:00:00.
        assert_eq!(
            u32::from_le_bytes(zip_a[0..4].try_into().unwrap()),
            ZIP_LOCAL_FILE_HEADER_SIG
        );
        assert_eq!(u16::from_le_bytes(zip_a[8..10].try_into().unwrap()), 0);
        assert_eq!(
            u16::from_le_bytes(zip_a[10..12].try_into().unwrap()),
            ZIP_DOS_EPOCH_TIME
        );
        assert_eq!(
            u16::from_le_bytes(zip_a[12..14].try_into().unwrap()),
            ZIP_DOS_EPOCH_DATE
        );

        let decoded = decode_deterministic_stored_zip(&zip_a, "verified.tie").unwrap();
        let paths: Vec<&str> = decoded.entries.iter().map(|e| e.path.as_str()).collect();
        assert_eq!(paths, vec!["board.bow", "chip/clock.bow", "tie.toml"]);
        assert_eq!(
            decoded.entry("tie.toml").unwrap().data,
            b"[tie]\nschema = 1\n"
        );
        assert_eq!(decoded.entry("board.bow").unwrap().data, b"// board\n");
        assert_eq!(decoded.entry("chip/clock.bow").unwrap().data, b"// clock\n");

        // Path traversal, drive prefix, backslash, empty, directory, and control-byte paths fail closed.
        for bad_path in [
            "",
            "/etc/passwd",
            "../secret.bow",
            "chip/../tie.toml",
            "./tie.toml",
            "chip/./clock.bow",
            "chip/",
            "chip//clock.bow",
            "chip\\clock.bow",
            "C:tie.toml",
            "tie.toml:stream",
            "bad\0name.bow",
            "bad\x1fname.bow",
            "bad\u{009b}31m.bow",
        ] {
            assert!(
                validate_tie_archive_path(bad_path, "test.tie").is_err(),
                "expected rejection for path: {bad_path:?}"
            );
            assert!(encode_deterministic_stored_zip(
                &[(bad_path.to_owned(), b"x".to_vec())],
                "test.tie"
            )
            .is_err());
        }

        // Duplicate and case-colliding paths fail closed.
        assert!(encode_deterministic_stored_zip(
            &[
                ("tie.toml".to_owned(), b"1".to_vec()),
                ("tie.toml".to_owned(), b"2".to_vec()),
            ],
            "dup.tie"
        )
        .is_err());
        assert!(encode_deterministic_stored_zip(
            &[
                ("tie.toml".to_owned(), b"1".to_vec()),
                ("TIE.TOML".to_owned(), b"2".to_vec()),
            ],
            "casedup.tie"
        )
        .is_err());

        // 1. Corrupting a payload byte triggers IEEE 802.3 CRC-32 failure.
        let mut bad_crc = zip_a.clone();
        // Entry 0 is "board.bow" (9-byte name -> payload starts at offset 30 + 9 = 39).
        bad_crc[39] ^= 0xFF;
        let crc_err = decode_deterministic_stored_zip(&bad_crc, "bad_crc.tie").unwrap_err();
        assert!(crc_err.contains("CRC-32 mismatch") && !crc_err.contains('\x60'));

        // 2. Trailing byte after EOCD fails closed.
        let mut trailing = zip_a.clone();
        trailing.push(0x00);
        let trail_err = decode_deterministic_stored_zip(&trailing, "trailing.tie").unwrap_err();
        assert!(trail_err.contains("trailing bytes") && !trail_err.contains('\x60'));

        // 3. Mutating Local Header compression method or flags without matching Central fails closed.
        let mut bad_local_flags = zip_a.clone();
        bad_local_flags[6..8].copy_from_slice(&0x0008u16.to_le_bytes());
        assert!(decode_deterministic_stored_zip(&bad_local_flags, "bad_local.tie").is_err());

        // 4. Setting DEFLATE (method 8) in both Central and Local headers fails closed.
        let cd_offset = usize::try_from(u32::from_le_bytes(
            zip_a[zip_a.len() - 6..zip_a.len() - 2].try_into().unwrap(),
        ))
        .unwrap();
        assert_eq!(
            u32::from_le_bytes(zip_a[cd_offset..cd_offset + 4].try_into().unwrap()),
            ZIP_CENTRAL_DIR_HEADER_SIG
        );
        let mut deflate_zip = zip_a.clone();
        deflate_zip[8..10].copy_from_slice(&8u16.to_le_bytes());
        deflate_zip[cd_offset + 10..cd_offset + 12].copy_from_slice(&8u16.to_le_bytes());
        let method_err = decode_deterministic_stored_zip(&deflate_zip, "deflate.tie").unwrap_err();
        assert!(method_err.contains("STORED") && !method_err.contains('\x60'));

        // 5. Non-zero wall-clock timestamp in Central + Local headers fails closed.
        let mut nonzero_time = zip_a.clone();
        nonzero_time[10..12].copy_from_slice(&0x4820u16.to_le_bytes());
        nonzero_time[cd_offset + 12..cd_offset + 14].copy_from_slice(&0x4820u16.to_le_bytes());
        let ts_err = decode_deterministic_stored_zip(&nonzero_time, "wallclock.tie").unwrap_err();
        assert!(ts_err.contains("timestamp") && !ts_err.contains('\x60'));

        // 6. Unsorted entry names ("z_file" before "a_file") fail closed in reader.
        let two_entry = encode_deterministic_stored_zip(
            &[
                ("a_file".to_owned(), b"1".to_vec()),
                ("b_file".to_owned(), b"2".to_vec()),
            ],
            "two.tie",
        )
        .unwrap();
        let mut unsorted = two_entry.clone();
        // Replace "a_file" (6 bytes) with "z_file" in both Local Header 0 and Central Entry 0.
        let two_cd = usize::try_from(u32::from_le_bytes(
            unsorted[unsorted.len() - 6..unsorted.len() - 2]
                .try_into()
                .unwrap(),
        ))
        .unwrap();
        unsorted[30] = b'z';
        unsorted[two_cd + 46] = b'z';
        let order_err = decode_deterministic_stored_zip(&unsorted, "unsorted.tie").unwrap_err();
        assert!(order_err.contains("entry order") && !order_err.contains('\x60'));

        // 7. Prepended SFX/slack byte before Local Header 0 (with shifted CD offset) fails closed.
        let mut prepended = Vec::with_capacity(two_entry.len() + 4);
        prepended.extend_from_slice(b"JUNK");
        prepended.extend_from_slice(&two_entry);
        let shifted_cd = u32::try_from(two_cd + 4).unwrap();
        prepended[two_cd + 4 + 42..two_cd + 4 + 46].copy_from_slice(&4u32.to_le_bytes());
        let plen = prepended.len();
        prepended[plen - 6..plen - 2].copy_from_slice(&shifted_cd.to_le_bytes());
        let slack_err = decode_deterministic_stored_zip(&prepended, "prepended.tie").unwrap_err();
        assert!(slack_err.contains("non-contiguous") && !slack_err.contains('\x60'));
    }

    // F-266-03 regression: verify decode_deterministic_stored_zip enforces exact
    // canonical header fields (version_made_by == 20, version_needed == 20,
    // mod_time == 0x0000, mod_date == 0x0021, internal_file_attributes == 0,
    // external_file_attributes == 0, and flags == 0x0000 for ASCII paths or
    // 0x0800 for non-ASCII UTF-8 paths) so encode(decode(bytes)) == bytes holds
    // identically and every mutated header field fails closed.
    #[test]
    fn f266_03_stored_zip_decoder_enforces_canonical_headers_and_bijective_reencoding() {
        let ascii_and_utf8_entries = vec![
            ("board.bow".to_owned(), b"// ascii path\n".to_vec()),
            (
                "chip/\u{03b1}_clock.bow".to_owned(),
                b"// utf8 path\n".to_vec(),
            ),
            ("tie.toml".to_owned(), b"[tie]\nschema = 1\n".to_vec()),
        ];
        let canonical =
            encode_deterministic_stored_zip(&ascii_and_utf8_entries, "canonical.tie").unwrap();
        let decoded = decode_deterministic_stored_zip(&canonical, "canonical.tie").unwrap();
        let reencoded_inputs: Vec<(String, Vec<u8>)> = decoded
            .entries
            .iter()
            .map(|entry| (entry.path.clone(), entry.data.clone()))
            .collect();
        let reencoded =
            encode_deterministic_stored_zip(&reencoded_inputs, "reencoded.tie").unwrap();
        assert_eq!(
            reencoded, canonical,
            "encode(decode(bytes)) must reproduce canonical archive bytes identically"
        );

        let cd0 = usize::try_from(u32::from_le_bytes(
            canonical[canonical.len() - 6..canonical.len() - 2]
                .try_into()
                .unwrap(),
        ))
        .unwrap();
        assert_eq!(
            u16::from_le_bytes(canonical[cd0 + 4..cd0 + 6].try_into().unwrap()),
            ZIP_VERSION_STORED_20
        );
        assert_eq!(
            u16::from_le_bytes(canonical[cd0 + 6..cd0 + 8].try_into().unwrap()),
            ZIP_VERSION_STORED_20
        );
        // Entry 1 ("chip/\u{03b1}_clock.bow") sits immediately after entry 0 ("board.bow", 9-byte name).
        let cd1 = cd0 + 46 + "board.bow".len();
        let lh1 = usize::try_from(u32::from_le_bytes(
            canonical[cd1 + 42..cd1 + 46].try_into().unwrap(),
        ))
        .unwrap();
        assert_eq!(
            u16::from_le_bytes(canonical[cd1 + 8..cd1 + 10].try_into().unwrap()),
            ZIP_FLAG_UTF8_PATH
        );

        // 1. Mutated version_made_by (Unix OS + PKZIP 6.3 = 0x033F) fails closed.
        let mut bad_made_by = canonical.clone();
        bad_made_by[cd0 + 4..cd0 + 6].copy_from_slice(&0x033Fu16.to_le_bytes());
        let err = decode_deterministic_stored_zip(&bad_made_by, "made_by.tie").unwrap_err();
        assert!(
            err.contains("version_made_by") && !err.contains('\x60'),
            "{err}"
        );

        // 2. Mutated version_needed (ZIP64 version 45 in both Local and Central) fails closed.
        let mut bad_ver_needed = canonical.clone();
        bad_ver_needed[4..6].copy_from_slice(&45u16.to_le_bytes());
        bad_ver_needed[cd0 + 6..cd0 + 8].copy_from_slice(&45u16.to_le_bytes());
        let err = decode_deterministic_stored_zip(&bad_ver_needed, "ver_needed.tie").unwrap_err();
        assert!(
            err.contains("version_needed") && !err.contains('\x60'),
            "{err}"
        );

        // 3. Mutated mod_date = 0x0000 (invalid DOS month/day 0) in Local + Central fails closed.
        let mut bad_zero_date = canonical.clone();
        bad_zero_date[12..14].copy_from_slice(&0x0000u16.to_le_bytes());
        bad_zero_date[cd0 + 14..cd0 + 16].copy_from_slice(&0x0000u16.to_le_bytes());
        let err = decode_deterministic_stored_zip(&bad_zero_date, "zero_date.tie").unwrap_err();
        assert!(
            err.contains("DOS timestamp") && !err.contains('\x60'),
            "{err}"
        );

        // 4. Mutated mod_time = 0x0001 in Local + Central fails closed.
        let mut bad_mod_time = canonical.clone();
        bad_mod_time[10..12].copy_from_slice(&0x0001u16.to_le_bytes());
        bad_mod_time[cd0 + 12..cd0 + 14].copy_from_slice(&0x0001u16.to_le_bytes());
        let err = decode_deterministic_stored_zip(&bad_mod_time, "mod_time.tie").unwrap_err();
        assert!(
            err.contains("DOS timestamp") && !err.contains('\x60'),
            "{err}"
        );

        // 5. Mutated internal_file_attributes = 0xBEEF in Central fails closed.
        let mut bad_int_attr = canonical.clone();
        bad_int_attr[cd0 + 36..cd0 + 38].copy_from_slice(&0xBEEFu16.to_le_bytes());
        let err = decode_deterministic_stored_zip(&bad_int_attr, "int_attr.tie").unwrap_err();
        assert!(
            err.contains("internal_file_attributes") && !err.contains('\x60'),
            "{err}"
        );

        // 6. Mutated external_file_attributes (Unix setuid 0o104777 << 16 | 0xCAFE) fails closed.
        let mut bad_ext_attr = canonical.clone();
        let unix_setuid_ext: u32 = (0o104777u32 << 16) | 0xCAFE;
        bad_ext_attr[cd0 + 38..cd0 + 42].copy_from_slice(&unix_setuid_ext.to_le_bytes());
        let err = decode_deterministic_stored_zip(&bad_ext_attr, "ext_attr.tie").unwrap_err();
        assert!(
            err.contains("external_file_attributes") && !err.contains('\x60'),
            "{err}"
        );

        // 7. Setting UTF-8 flag 0x0800 on pure-ASCII "board.bow" in Local + Central fails closed.
        let mut bad_ascii_utf8_flag = canonical.clone();
        bad_ascii_utf8_flag[6..8].copy_from_slice(&ZIP_FLAG_UTF8_PATH.to_le_bytes());
        bad_ascii_utf8_flag[cd0 + 8..cd0 + 10].copy_from_slice(&ZIP_FLAG_UTF8_PATH.to_le_bytes());
        let err =
            decode_deterministic_stored_zip(&bad_ascii_utf8_flag, "ascii_flag.tie").unwrap_err();
        assert!(
            err.contains("general-purpose flags") && !err.contains('\x60'),
            "{err}"
        );

        // 8. Clearing UTF-8 flag to 0x0000 on non-ASCII "chip/\u{03b1}_clock.bow" fails closed.
        let mut bad_non_ascii_zero_flag = canonical.clone();
        bad_non_ascii_zero_flag[lh1 + 6..lh1 + 8].copy_from_slice(&0u16.to_le_bytes());
        bad_non_ascii_zero_flag[cd1 + 8..cd1 + 10].copy_from_slice(&0u16.to_le_bytes());
        let err =
            decode_deterministic_stored_zip(&bad_non_ascii_zero_flag, "utf8_flag.tie").unwrap_err();
        assert!(
            err.contains("general-purpose flags") && !err.contains('\x60'),
            "{err}"
        );
    }

    // Issue #267 regression: verify validate_tie_archive_path,
    // encode_deterministic_stored_zip, and decode_deterministic_stored_zip
    // reject every row of ADVERSARIAL_OUTPUT_PATH_MATRIX (both raw and .bow-
    // suffixed) as well as case-colliding directory prefixes and file-versus-
    // directory prefix collisions across case-sensitive filesystems.
    #[test]
    fn issue_267_zip_entry_paths_enforce_shared_adversarial_matrix_and_segment_case_collisions() {
        use crate::output_path::ADVERSARIAL_OUTPUT_PATH_MATRIX;

        for case in ADVERSARIAL_OUTPUT_PATH_MATRIX {
            let trimmed_tail = case.rel_path.trim_end_matches([' ', '.']);
            let tail_pad = &case.rel_path[trimmed_tail.len()..];
            let bow_variant = format!("{trimmed_tail}.bow{tail_pad}");
            for candidate in [case.rel_path.to_owned(), bow_variant] {
                let err = validate_tie_archive_path(&candidate, "matrix.tie").expect_err(case.id);
                assert!(!err.chars().any(char::is_control), "{err:?}");
                assert!(!err.as_bytes().contains(&0x60), "{err}");

                let enc_err = encode_deterministic_stored_zip(
                    &[(
                        candidate.clone(),
                        b"// payload
"
                        .to_vec(),
                    )],
                    "matrix.tie",
                )
                .expect_err(case.id);
                assert!(!enc_err.chars().any(char::is_control), "{enc_err:?}");
                assert!(!enc_err.as_bytes().contains(&0x60), "{enc_err}");

                // Craft a raw canonical STORED ZIP whose sole entry name matches
                // candidate's byte length and overwrite the filename bytes in
                // both Local and Central headers to prove the decoder also
                // rejects forged in-memory archives directly.
                let placeholder_name = "a".repeat(candidate.len());
                if let Ok(mut forged) = encode_deterministic_stored_zip(
                    &[(placeholder_name.clone(), b"x".to_vec())],
                    "forged.tie",
                ) {
                    let cd_off = usize::try_from(u32::from_le_bytes(
                        forged[forged.len() - 6..forged.len() - 2]
                            .try_into()
                            .unwrap(),
                    ))
                    .unwrap();
                    let nlen = candidate.len();
                    forged[30..30 + nlen].copy_from_slice(candidate.as_bytes());
                    forged[cd_off + 46..cd_off + 46 + nlen].copy_from_slice(candidate.as_bytes());
                    if !candidate.is_ascii() {
                        forged[6..8].copy_from_slice(&ZIP_FLAG_UTF8_PATH.to_le_bytes());
                        forged[cd_off + 8..cd_off + 10]
                            .copy_from_slice(&ZIP_FLAG_UTF8_PATH.to_le_bytes());
                    }
                    let dec_err =
                        decode_deterministic_stored_zip(&forged, "forged.tie").expect_err(case.id);
                    assert!(!dec_err.chars().any(char::is_control), "{dec_err:?}");
                    assert!(!dec_err.as_bytes().contains(&0x60), "{dec_err}");
                }
            }
        }

        // Case-colliding directory prefixes ("Drivers/a.bow" vs "drivers/b.bow")
        // and file-versus-directory prefix collisions ("chip.bow" vs "CHIP.BOW/sub.bow")
        // must fail closed in both encoder and forged-archive decoder.
        for bad_pair in [
            ("Drivers/gpio.bow", "drivers/spi.bow"),
            ("chip/Clock/pll.bow", "chip/clock/osc.bow"),
            ("chip.bow", "CHIP.BOW/inner.bow"),
            ("sub.bow", "sub.bow/inner.bow"),
        ] {
            let err = encode_deterministic_stored_zip(
                &[
                    (
                        bad_pair.0.to_owned(),
                        b"// 1
"
                        .to_vec(),
                    ),
                    (
                        bad_pair.1.to_owned(),
                        b"// 2
"
                        .to_vec(),
                    ),
                ],
                "collision.tie",
            )
            .expect_err("case-colliding segment or file/dir prefix must fail closed");
            assert!(err.contains("case-colliding"), "{err}");
            assert!(!err.as_bytes().contains(&0x60));
        }

        // Forged binary ZIP containing "Drivers/a.bow" and "drivers/b.bow" in sorted order
        // must also fail closed inside decode_deterministic_stored_zip.
        let mut forged_dir_case = encode_deterministic_stored_zip(
            &[
                (
                    "Driv1rs/a.bow".to_owned(),
                    b"// 1
"
                    .to_vec(),
                ),
                (
                    "drivers/b.bow".to_owned(),
                    b"// 2
"
                    .to_vec(),
                ),
            ],
            "base.tie",
        )
        .unwrap();
        let cd0 = usize::try_from(u32::from_le_bytes(
            forged_dir_case[forged_dir_case.len() - 6..forged_dir_case.len() - 2]
                .try_into()
                .unwrap(),
        ))
        .unwrap();
        forged_dir_case[30 + 4] = b'e';
        forged_dir_case[cd0 + 46 + 4] = b'e';
        let dec_dir_err =
            decode_deterministic_stored_zip(&forged_dir_case, "forged_dir.tie").unwrap_err();
        assert!(dec_dir_err.contains("case-colliding"), "{dec_dir_err}");
        assert!(!dec_dir_err.as_bytes().contains(&0x60));
    }

    // Issue #279 ([F-273-3]) regression: verify encode_deterministic_stored_zip
    // and every Local-File-Header and CRC-32 error path inside
    // decode_deterministic_stored_zip escape 0x60 Markdown backticks and C0/DEL/C1
    // control characters in both archive entry names and caller-supplied labels.
    #[test]
    fn issue_279_zip_diagnostics_escape_backticks_and_control_bytes_across_local_headers_and_crc() {
        let backtick_entry = "chip\x60bad.bow";
        let evil_label = "evil\x1b[31m\x60label\u{009b}.tie";
        let base = encode_deterministic_stored_zip(
            &[(backtick_entry.to_owned(), b"// payload\n".to_vec())],
            "base.tie",
        )
        .unwrap();
        let cd0 = usize::try_from(u32::from_le_bytes(
            base[base.len() - 6..base.len() - 2].try_into().unwrap(),
        ))
        .unwrap();
        let nlen = backtick_entry.len();

        // 1. 1-bit CRC-32 mismatch on entry containing 0x60 backtick + ANSI/backtick label.
        let mut crc_forged = base.clone();
        crc_forged[30 + nlen] ^= 0x01;
        let crc_err = decode_deterministic_stored_zip(&crc_forged, evil_label).unwrap_err();
        assert!(crc_err.contains("CRC-32 mismatch"), "{crc_err}");
        assert!(crc_err.contains("chip\\x60bad.bow"), "{crc_err}");
        assert!(!crc_err.chars().any(char::is_control), "{crc_err:?}");
        assert!(!crc_err.as_bytes().contains(&0x60), "{crc_err}");

        // 2. Non-contiguous local header offset.
        let mut offset_forged = base.clone();
        offset_forged[cd0 + 42..cd0 + 46].copy_from_slice(&4u32.to_le_bytes());
        let off_err = decode_deterministic_stored_zip(&offset_forged, evil_label).unwrap_err();
        assert!(
            off_err.contains("non-contiguous local header offset"),
            "{off_err}"
        );
        assert!(!off_err.chars().any(char::is_control), "{off_err:?}");
        assert!(!off_err.as_bytes().contains(&0x60), "{off_err}");

        // 3. Invalid local file header signature.
        let mut sig_forged = base.clone();
        sig_forged[0..4].copy_from_slice(&0xDEAD_BEEFu32.to_le_bytes());
        let sig_err = decode_deterministic_stored_zip(&sig_forged, evil_label).unwrap_err();
        assert!(
            sig_err.contains("invalid local file header signature"),
            "{sig_err}"
        );
        assert!(!sig_err.chars().any(char::is_control), "{sig_err:?}");
        assert!(!sig_err.as_bytes().contains(&0x60), "{sig_err}");

        // 4. Non-zero local extra field length.
        let mut extra_forged = base.clone();
        extra_forged[28..30].copy_from_slice(&4u16.to_le_bytes());
        let extra_err = decode_deterministic_stored_zip(&extra_forged, evil_label).unwrap_err();
        assert!(
            extra_err.contains("non-deterministic local extra field"),
            "{extra_err}"
        );
        assert!(!extra_err.chars().any(char::is_control), "{extra_err:?}");
        assert!(!extra_err.as_bytes().contains(&0x60), "{extra_err}");

        // 5. Local header metadata mismatch (local version_needed != 20).
        let mut meta_forged = base.clone();
        meta_forged[4..6].copy_from_slice(&45u16.to_le_bytes());
        let meta_err = decode_deterministic_stored_zip(&meta_forged, evil_label).unwrap_err();
        assert!(
            meta_err.contains("Local File Header does not match canonical Central Directory"),
            "{meta_err}"
        );
        assert!(!meta_err.chars().any(char::is_control), "{meta_err:?}");
        assert!(!meta_err.as_bytes().contains(&0x60), "{meta_err}");

        // 6. Local header filename differs from Central Directory filename.
        let mut name_forged = base.clone();
        name_forged[30] = b'X';
        let name_err = decode_deterministic_stored_zip(&name_forged, evil_label).unwrap_err();
        assert!(
            name_err.contains("Local File Header filename differs"),
            "{name_err}"
        );
        assert!(!name_err.chars().any(char::is_control), "{name_err:?}");
        assert!(!name_err.as_bytes().contains(&0x60), "{name_err}");

        // 7. Oversize entry ceiling (> MAX_TIE_ENTRY_BYTES) in encode_deterministic_stored_zip.
        let oversize_payload = vec![b'a'; super::MAX_TIE_ENTRY_BYTES + 1];
        let enc_err = encode_deterministic_stored_zip(
            &[(backtick_entry.to_owned(), oversize_payload)],
            evil_label,
        )
        .unwrap_err();
        assert!(enc_err.contains("entry ceiling"), "{enc_err}");
        assert!(enc_err.contains("chip\\x60bad.bow"), "{enc_err}");
        assert!(!enc_err.chars().any(char::is_control), "{enc_err:?}");
        assert!(!enc_err.as_bytes().contains(&0x60), "{enc_err}");
    }

    // Issue #280 ([F-273-4]) regression: verify ArchivePathCollisionSet rejects
    // context-sensitive and one-way non-ASCII Unicode case-folding collisions
    // across both encode_deterministic_stored_zip and forged archives passed to
    // decode_deterministic_stored_zip while still admitting distinct UTF-8 paths.
    #[test]
    fn issue_280_archive_path_collision_set_rejects_unicode_case_folding_collisions() {
        // Positive control: distinct non-colliding Greek UTF-8 module names succeed.
        let distinct_ok = encode_deterministic_stored_zip(
            &[
                ("tie.toml".to_owned(), b"[tie]\nschema = 1\n".to_vec()),
                ("chip/\u{03b1}_clock.bow".to_owned(), b"// alpha\n".to_vec()),
                ("chip/\u{03b2}_timer.bow".to_owned(), b"// beta\n".to_vec()),
            ],
            "distinct_utf8.tie",
        )
        .unwrap();
        assert_eq!(
            decode_deterministic_stored_zip(&distinct_ok, "distinct_utf8.tie")
                .unwrap()
                .entries
                .len(),
            3
        );

        let collision_pairs: &[(&str, &str, &str)] = &[
            ("S.bow", "\u{017f}.bow", "Latin S vs long-s U+017F"),
            (
                "\u{039c}.bow",
                "\u{00b5}.bow",
                "Greek Capital Mu U+039C vs micro sign U+00B5",
            ),
            (
                "\u{03bc}.bow",
                "\u{00b5}.bow",
                "Greek Small Mu U+03BC vs micro sign U+00B5",
            ),
            (
                "\u{0391}\u{03a3}_x.bow",
                "\u{0391}\u{03c3}_x.bow",
                "Greek Final_Sigma file stem U+03A3 vs U+03C3",
            ),
            (
                "\u{0391}\u{03c2}_x.bow",
                "\u{0391}\u{03c3}_x.bow",
                "Greek final sigma U+03C2 vs medial sigma U+03C3",
            ),
            (
                "\u{0391}\u{03a3}/a.bow",
                "\u{0391}\u{03c3}/b.bow",
                "Greek Final_Sigma directory segment U+03A3 vs U+03C3",
            ),
            (
                "\u{1e9e}.bow",
                "\u{00df}.bow",
                "German Capital Sharp S U+1E9E vs Small Sharp S U+00DF",
            ),
            (
                "\u{1e9e}.bow",
                "SS.bow",
                "German Capital Sharp S U+1E9E vs ASCII SS",
            ),
        ];

        for &(left, right, desc) in collision_pairs {
            let enc_err = encode_deterministic_stored_zip(
                &[
                    (left.to_owned(), b"// 1\n".to_vec()),
                    (right.to_owned(), b"// 2\n".to_vec()),
                ],
                "unicode_collision.tie",
            )
            .expect_err(desc);
            assert!(
                enc_err.contains("case-colliding"),
                "{desc}: unexpected error '{enc_err}'"
            );
            assert!(!enc_err.chars().any(char::is_control), "{enc_err:?}");
            assert!(!enc_err.as_bytes().contains(&0x60), "{enc_err}");

            // Build a byte-valid forged STORED ZIP with sorted entries (first, second)
            // by encoding same-length distinct placeholders and patching Local + Central
            // filenames and UTF-8 general-purpose bit flags, proving the decoder rejects
            // pre-built forged archives directly.
            let (first, second) = if left.as_bytes() < right.as_bytes() {
                (left, right)
            } else {
                (right, left)
            };
            let p1 = format!("a{}", "x".repeat(first.len() - 1));
            let p2 = format!("z{}", "y".repeat(second.len() - 1));
            let mut forged = encode_deterministic_stored_zip(
                &[
                    (p1.clone(), b"// 1\n".to_vec()),
                    (p2.clone(), b"// 2\n".to_vec()),
                ],
                "forged_base.tie",
            )
            .unwrap();
            let cd0 = usize::try_from(u32::from_le_bytes(
                forged[forged.len() - 6..forged.len() - 2]
                    .try_into()
                    .unwrap(),
            ))
            .unwrap();
            let lh0 = 0usize;
            let lh1 = 30 + p1.len() + b"// 1\n".len();
            let cd1 = cd0 + 46 + p1.len();

            forged[lh0 + 30..lh0 + 30 + first.len()].copy_from_slice(first.as_bytes());
            forged[cd0 + 46..cd0 + 46 + first.len()].copy_from_slice(first.as_bytes());
            let f1: u16 = if first.is_ascii() {
                0
            } else {
                ZIP_FLAG_UTF8_PATH
            };
            forged[lh0 + 6..lh0 + 8].copy_from_slice(&f1.to_le_bytes());
            forged[cd0 + 8..cd0 + 10].copy_from_slice(&f1.to_le_bytes());

            forged[lh1 + 30..lh1 + 30 + second.len()].copy_from_slice(second.as_bytes());
            forged[cd1 + 46..cd1 + 46 + second.len()].copy_from_slice(second.as_bytes());
            let f2: u16 = if second.is_ascii() {
                0
            } else {
                ZIP_FLAG_UTF8_PATH
            };
            forged[lh1 + 6..lh1 + 8].copy_from_slice(&f2.to_le_bytes());
            forged[cd1 + 8..cd1 + 10].copy_from_slice(&f2.to_le_bytes());

            let dec_err =
                decode_deterministic_stored_zip(&forged, "forged_unicode.tie").expect_err(desc);
            assert!(
                dec_err.contains("case-colliding"),
                "{desc}: decoder accepted or misreported forged collision: '{dec_err}'"
            );
            assert!(!dec_err.chars().any(char::is_control), "{dec_err:?}");
            assert!(!dec_err.as_bytes().contains(&0x60), "{dec_err}");
        }
    }
}
