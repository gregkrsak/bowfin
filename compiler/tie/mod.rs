//! Project manifest (bowfin.toml), Target Interface Encapsulation (tie.toml),
//! offline Board Tie (.tie) packager, and Tier-1 qualification validator.
//!
//! Implements Target #3 Phase 4 offline project and Board Tie management using
//! 100% Rust std with zero external crates and zero networking code (Issues #206,
//! #209, #261, and #262):
//! - [toml]: Strict zero-dependency minimal TOML subset parser.
//! - [zip]: Deterministic STORED ZIP (.tie) writer and in-memory CRC-32 reader.
//! - [TieManifest] and [TieMemorySpec]: Schema 1 tie.toml validation backed by
//!   [CortexM4fMemoryMap], optional non-zero UF2 family IDs (with 256-byte Flash
//!   row alignment verification), and optional Flash / static-SRAM byte ceilings.
//! - [verify_board_tie_bytes] and [verify_board_tie_file]: Tier-1 structural,
//!   CRC-32, schema, memory-map, and bundled .bow static frontend verification.
//! - [pack_board_tie_directory]: Deterministic single-layer or two-layer
//!   (--chip-dir) offline .tie packager with symlink rejection, self-verification
//!   prior to disk commit, and atomic sibling-temporary file replacement.
//! - [BowfinManifest] and [load_and_verify_bowfin_project]: bowfin.toml loader
//!   enforcing explicit trusted = true authorization, pre-parse NIST FIPS 202
//!   SHA3-256 digest verification before touching any ZIP structure, target
//!   triple equivalence, and project-root path containment.
//!
//! Per TC-001 (scripts/verify-rustc-164250.py), all structs and enums in this
//! module tree are concrete types with zero generic bounds. Zero Markdown
//! backticks appear anywhere in source, comments, or diagnostics.

pub mod toml;
pub mod zip;

use std::collections::BTreeMap;
use std::fs;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::bounded::AdmissionLimits;
use crate::compile_source;
use crate::execution::{paths_collide_normalized, CortexM4fMemoryMap, NativeBackend, NativeTarget};
use crate::hash::{
    format_sha3_256_hex, parse_sha3_256_hex, sha3_256, SHA3_256_DIGEST_BYTES, SHA3_256_HEX_BYTES,
};

use self::toml::{parse_toml_subset, MAX_TOML_DOCUMENT_BYTES};
use self::zip::{
    decode_deterministic_stored_zip, encode_deterministic_stored_zip, validate_tie_archive_path,
    StoredZipArchive, MAX_TIE_ARCHIVE_BYTES, MAX_TIE_ENTRIES, MAX_TIE_ENTRY_BYTES,
};

/// Canonical project manifest filename discovered in the working directory.
pub const BOWFIN_MANIFEST_FILENAME: &str = "bowfin.toml";

/// Canonical root manifest entry required inside every .tie archive.
pub const TIE_MANIFEST_ENTRY_NAME: &str = "tie.toml";

/// Supported tie.toml schema version integer.
pub const TIE_SCHEMA_VERSION_V1: u32 = 1;

/// Minimum Cortex-M4F Flash budget ceiling (16-entry 64-byte vector table + 4-byte Thumb-2 reset).
const MIN_TIE_FLASH_BUDGET_BYTES: u32 = 68;

/// Monotonic sequence counter for exclusive atomic sibling staging filenames.
static TIE_WRITE_SEQ: AtomicU64 = AtomicU64::new(0);

/// Bounded retry ceiling when creating exclusive sibling staging files.
const MAX_ATOMIC_STAGE_ATTEMPTS: usize = 256;

/// Validated \[memory\] section inside a tie.toml manifest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TieMemorySpec {
    pub memory_map: CortexM4fMemoryMap,
    pub uf2_family: Option<u32>,
    pub max_flash_bytes: Option<u32>,
    pub max_sram_bytes: Option<u32>,
}

/// Validated Schema 1 tie.toml Target Interface Encapsulation manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TieManifest {
    pub schema: u32,
    pub name: String,
    pub version: String,
    pub triple: NativeTarget,
    pub chip: String,
    pub memory: TieMemorySpec,
}

impl TieManifest {
    /// Parse and validate a UTF-8 tie.toml document against Schema 1 rules.
    pub fn parse(source: &str, label: &str) -> Result<Self, String> {
        let doc = parse_toml_subset(source)
            .map_err(|err| format!("{label}:{}: {}", err.line, err.message))?;
        doc.ensure_only_tables(&["tie", "memory"], label)?;

        let tie_tbl = doc.require_table("tie", label)?;
        tie_tbl.ensure_only_keys(&["schema", "name", "version", "triple", "chip"], label)?;

        let (schema, schema_line) = tie_tbl.require_u32("schema", label)?;
        if schema != TIE_SCHEMA_VERSION_V1 {
            return Err(format!(
                "{label}:{schema_line}: unsupported tie.toml schema version {schema} (expected {TIE_SCHEMA_VERSION_V1})"
            ));
        }

        let (name, name_line) = tie_tbl.require_string("name", label)?;
        validate_slug_identifier(&name, "tie.name", label, name_line)?;

        let (version, version_line) = tie_tbl.require_string("version", label)?;
        validate_version_string(&version, "tie.version", label, version_line)?;

        let (triple_raw, triple_line) = tie_tbl.require_string("triple", label)?;
        let Some(triple) = NativeTarget::from_triple(&triple_raw) else {
            return Err(format!(
                "{label}:{triple_line}: unsupported target triple '{triple_raw}' in [tie]"
            ));
        };
        if triple != NativeTarget::Thumbv7emNoneEabihf {
            return Err(format!(
                "{label}:{triple_line}: Board Tie [memory] specification requires freestanding target 'thumbv7em-none-eabihf', found '{}'",
                triple.triple()
            ));
        }

        let (chip, chip_line) = tie_tbl.require_string("chip", label)?;
        validate_slug_identifier(&chip, "tie.chip", label, chip_line)?;

        let mem_tbl = doc.require_table("memory", label)?;
        mem_tbl.ensure_only_keys(
            &[
                "flash_origin",
                "flash_size",
                "sram_origin",
                "sram_size",
                "uf2_family",
                "max_flash_bytes",
                "max_sram_bytes",
            ],
            label,
        )?;

        let (flash_origin, _) = mem_tbl.require_u32("flash_origin", label)?;
        let (flash_size, _) = mem_tbl.require_u32("flash_size", label)?;
        let (sram_origin, _) = mem_tbl.require_u32("sram_origin", label)?;
        let (sram_size, _) = mem_tbl.require_u32("sram_size", label)?;

        let memory_map = CortexM4fMemoryMap {
            flash_origin,
            flash_size,
            sram_origin,
            sram_size,
        };
        memory_map
            .validate()
            .map_err(|reason| format!("{label}:{}: {reason}", mem_tbl.line))?;

        let uf2_family = match mem_tbl.optional_u32("uf2_family", label)? {
            Some((0, line)) => {
                return Err(format!(
                    "{label}:{line}: 'uf2_family' in [memory] must be non-zero"
                ));
            }
            Some((family, line)) => {
                if (memory_map.flash_origin & 0xFF) != 0 {
                    return Err(format!(
                        "{label}:{line}: 'uf2_family' (0x{family:08x}) requires a 256-byte-aligned 'flash_origin', found 0x{:08x}",
                        memory_map.flash_origin
                    ));
                }
                Some(family)
            }
            None => None,
        };

        let max_flash_bytes = match mem_tbl.optional_u32("max_flash_bytes", label)? {
            Some((budget, line)) => {
                if budget < MIN_TIE_FLASH_BUDGET_BYTES {
                    return Err(format!(
                        "{label}:{line}: 'max_flash_bytes' ({budget} bytes) must be at least {MIN_TIE_FLASH_BUDGET_BYTES} bytes"
                    ));
                }
                if budget > memory_map.flash_size {
                    return Err(format!(
                        "{label}:{line}: 'max_flash_bytes' ({budget} bytes) exceeds declared 'flash_size' ({} bytes)",
                        memory_map.flash_size
                    ));
                }
                Some(budget)
            }
            None => None,
        };

        let max_sram_bytes = match mem_tbl.optional_u32("max_sram_bytes", label)? {
            Some((budget, line)) => {
                if budget > memory_map.sram_size {
                    return Err(format!(
                        "{label}:{line}: 'max_sram_bytes' ({budget} bytes) exceeds declared 'sram_size' ({} bytes)",
                        memory_map.sram_size
                    ));
                }
                Some(budget)
            }
            None => None,
        };

        Ok(Self {
            schema,
            name,
            version,
            triple,
            chip,
            memory: TieMemorySpec {
                memory_map,
                uf2_family,
                max_flash_bytes,
                max_sram_bytes,
            },
        })
    }
}

/// Verified in-memory Board Tie (.tie) receipt returned by Tier-1 verification
/// and packaging operations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifiedBoardTie {
    pub sha3_256: [u8; SHA3_256_DIGEST_BYTES],
    pub manifest: TieManifest,
    pub archive: StoredZipArchive,
}

impl VerifiedBoardTie {
    /// Lowercase 64-character hexadecimal NIST FIPS 202 SHA3-256 digest of the .tie archive.
    pub fn sha3_256_hex(&self) -> String {
        format_sha3_256_hex(&self.sha3_256)
    }
}

/// Validated \[project\] table inside a bowfin.toml project manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BowfinProjectSpec {
    pub name: String,
    pub version: String,
    pub entry: String,
    pub function: Option<String>,
}

/// Optional validated Board Tie reference inside bowfin.toml \[target\].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BowfinTieBinding {
    pub tie_path: String,
    pub sha3_256: [u8; SHA3_256_DIGEST_BYTES],
    pub trusted: bool,
}

/// Validated \[target\] table inside a bowfin.toml project manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BowfinTargetSpec {
    pub triple: NativeTarget,
    pub backend: Option<NativeBackend>,
    pub tie_binding: Option<BowfinTieBinding>,
}

/// Validated bowfin.toml project manifest structure prior to filesystem loading.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BowfinManifest {
    pub project: BowfinProjectSpec,
    pub target: Option<BowfinTargetSpec>,
}

impl BowfinManifest {
    /// Parse and validate a UTF-8 bowfin.toml manifest document.
    pub fn parse(source: &str, label: &str) -> Result<Self, String> {
        let doc = parse_toml_subset(source)
            .map_err(|err| format!("{label}:{}: {}", err.line, err.message))?;
        doc.ensure_only_tables(&["project", "target"], label)?;

        let proj_tbl = doc.require_table("project", label)?;
        proj_tbl.ensure_only_keys(&["name", "version", "entry", "function"], label)?;

        let (name, name_line) = proj_tbl.require_string("name", label)?;
        validate_slug_identifier(&name, "project.name", label, name_line)?;

        let (version, version_line) = proj_tbl.require_string("version", label)?;
        validate_version_string(&version, "project.version", label, version_line)?;

        let (entry, entry_line) = proj_tbl.require_string("entry", label)?;
        validate_relative_bow_path(&entry, label, entry_line)?;

        let function = match proj_tbl.optional_string("function", label)? {
            Some((fn_name, fn_line)) => {
                validate_bowfin_function_identifier(&fn_name, label, fn_line)?;
                Some(fn_name)
            }
            None => None,
        };

        let target = if let Some(target_tbl) = doc.table("target") {
            target_tbl
                .ensure_only_keys(&["triple", "tie", "sha3_256", "trusted", "backend"], label)?;

            let (triple_raw, triple_line) = target_tbl.require_string("triple", label)?;
            let Some(triple) = NativeTarget::from_triple(&triple_raw) else {
                return Err(format!(
                    "{label}:{triple_line}: unsupported target triple '{triple_raw}' in [target] (expected x86_64-unknown-linux-gnu, x86_64-pc-windows-gnu, or thumbv7em-none-eabihf)"
                ));
            };

            let backend = match target_tbl.optional_string("backend", label)? {
                Some((raw_backend, b_line)) => match raw_backend.as_str() {
                    "llvm" => Some(NativeBackend::Llvm),
                    "c" => Some(NativeBackend::C),
                    _ => {
                        return Err(format!(
                            "{label}:{b_line}: unknown native backend '{raw_backend}' in [target] (expected 'llvm' or 'c')"
                        ));
                    }
                },
                None => None,
            };

            let tie_opt = target_tbl.optional_string("tie", label)?;
            let sha_opt = target_tbl.optional_string("sha3_256", label)?;
            let trusted_opt = target_tbl.optional_bool("trusted", label)?;

            let tie_binding = if let Some((tie_rel, tie_line)) = tie_opt {
                validate_relative_tie_path(&tie_rel, label, tie_line)?;

                match trusted_opt {
                    Some((true, _)) => {}
                    Some((false, tr_line)) => {
                        return Err(format!(
                            "{label}:{tr_line}: Board Tie '{tie_rel}' requires explicit 'trusted = true' authorization in [target] (found trusted = false)"
                        ));
                    }
                    None => {
                        return Err(format!(
                            "{label}:{}: Board Tie '{tie_rel}' requires explicit 'trusted = true' authorization in [target]",
                            target_tbl.line
                        ));
                    }
                }

                let Some((sha_hex, sha_line)) = sha_opt else {
                    return Err(format!(
                        "{label}:{}: Board Tie '{tie_rel}' requires a 64-character lowercase 'sha3_256' digest in [target]",
                        target_tbl.line
                    ));
                };
                let sha3_256 = parse_lowercase_sha3_256_hex(&sha_hex, label, sha_line)?;

                Some(BowfinTieBinding {
                    tie_path: tie_rel,
                    sha3_256,
                    trusted: true,
                })
            } else {
                if let Some((_, sha_line)) = sha_opt {
                    return Err(format!(
                        "{label}:{sha_line}: 'sha3_256' in [target] requires a 'tie' archive path"
                    ));
                }
                if let Some((_, tr_line)) = trusted_opt {
                    return Err(format!(
                        "{label}:{tr_line}: 'trusted' in [target] requires a 'tie' archive path"
                    ));
                }
                None
            };

            Some(BowfinTargetSpec {
                triple,
                backend,
                tie_binding,
            })
        } else {
            None
        };

        Ok(Self {
            project: BowfinProjectSpec {
                name,
                version,
                entry,
                function,
            },
            target,
        })
    }
}

/// Complete resolved and verified Bowfin project loaded from bowfin.toml,
/// including its project root directory, traversal-checked entry .bow path,
/// and (when configured) digest-verified and Tier-1-audited Board Tie.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadedBowfinProject {
    pub manifest_path: PathBuf,
    pub project_root: PathBuf,
    pub entry_path: PathBuf,
    pub manifest: BowfinManifest,
    pub verified_tie: Option<VerifiedBoardTie>,
}

/// Validate a non-empty ASCII slug identifier (1..=64 bytes, starting with an ASCII
/// letter or digit, followed by ASCII letters, digits, '_', or '-').
fn validate_slug_identifier(
    value: &str,
    field: &str,
    label: &str,
    line: usize,
) -> Result<(), String> {
    if value.is_empty() || value.len() > 64 {
        return Err(format!(
            "{label}:{line}: '{field}' must be between 1 and 64 characters"
        ));
    }
    let bytes = value.as_bytes();
    if !bytes[0].is_ascii_alphanumeric() {
        return Err(format!(
            "{label}:{line}: '{field}' ('{value}') must start with an ASCII letter or digit"
        ));
    }
    if !bytes
        .iter()
        .all(|&b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err(format!(
            "{label}:{line}: '{field}' ('{value}') may contain only ASCII letters, digits, '_', and '-'"
        ));
    }
    Ok(())
}

/// Validate a non-empty version string (1..=64 bytes of printable non-whitespace ASCII
/// version characters: letters, digits, '.', '_', '+', or '-').
fn validate_version_string(
    value: &str,
    field: &str,
    label: &str,
    line: usize,
) -> Result<(), String> {
    if value.is_empty() || value.len() > 64 {
        return Err(format!(
            "{label}:{line}: '{field}' must be between 1 and 64 characters"
        ));
    }
    let bytes = value.as_bytes();
    if !bytes[0].is_ascii_alphanumeric() {
        return Err(format!(
            "{label}:{line}: '{field}' ('{value}') must start with an ASCII letter or digit"
        ));
    }
    if !bytes
        .iter()
        .all(|&b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_' || b == b'-' || b == b'+')
    {
        return Err(format!(
            "{label}:{line}: '{field}' ('{value}') contains invalid version characters"
        ));
    }
    Ok(())
}

/// Validate a Bowfin function identifier in \[project\].function.
fn validate_bowfin_function_identifier(
    value: &str,
    label: &str,
    line: usize,
) -> Result<(), String> {
    let max_bytes = AdmissionLimits::MAX.identifier_bytes;
    if value.is_empty() || value.len() > max_bytes {
        return Err(format!(
            "{label}:{line}: 'function' in [project] must be between 1 and {max_bytes} bytes"
        ));
    }
    let bytes = value.as_bytes();
    if !(bytes[0].is_ascii_alphabetic() || bytes[0] == b'_')
        || !bytes
            .iter()
            .all(|&b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return Err(format!(
            "{label}:{line}: invalid Bowfin function identifier '{value}' in [project]"
        ));
    }
    Ok(())
}

/// Validate a relative forward-slash .bow path inside bowfin.toml \[project\].entry.
fn validate_relative_bow_path(rel_path: &str, label: &str, line: usize) -> Result<(), String> {
    validate_tie_archive_path(rel_path, &format!("{label}:{line}"))?;
    let path = Path::new(rel_path);
    let valid_ext = path.extension().and_then(|e| e.to_str()) == Some("bow");
    let valid_stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .is_some();
    if !valid_ext || !valid_stem {
        return Err(format!(
            "{label}:{line}: project entry path '{rel_path}' must carry the lowercase .bow extension"
        ));
    }
    Ok(())
}

/// Validate a relative forward-slash .tie path inside bowfin.toml \[target\].tie.
fn validate_relative_tie_path(rel_path: &str, label: &str, line: usize) -> Result<(), String> {
    validate_tie_archive_path(rel_path, &format!("{label}:{line}"))?;
    require_tie_file_extension(Path::new(rel_path), &format!("{label}:{line}"))
}

/// Require that a filesystem path ends with an exact lowercase .tie extension and
/// non-empty filename stem with no trailing directory separator.
pub fn require_tie_file_extension(path: &Path, label: &str) -> Result<(), String> {
    let raw = path.to_string_lossy();
    if raw.ends_with('/') || raw.ends_with(std::path::MAIN_SEPARATOR) {
        return Err(format!(
            "{label}: Board Tie path '{}' must use the lowercase .tie extension",
            path.display()
        ));
    }
    let valid_ext = path.extension().and_then(|e| e.to_str()) == Some("tie");
    let valid_stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .is_some();
    if !valid_ext || !valid_stem {
        return Err(format!(
            "{label}: Board Tie path '{}' must use the lowercase .tie extension",
            path.display()
        ));
    }
    Ok(())
}

/// Parse a strict 64-character lowercase ASCII hexadecimal SHA3-256 string.
fn parse_lowercase_sha3_256_hex(
    hex: &str,
    label: &str,
    line: usize,
) -> Result<[u8; SHA3_256_DIGEST_BYTES], String> {
    if hex.len() != SHA3_256_HEX_BYTES {
        return Err(format!(
            "{label}:{line}: 'sha3_256' must be a {SHA3_256_HEX_BYTES}-character lowercase hex string (found {} characters)",
            hex.len()
        ));
    }
    if !hex
        .bytes()
        .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
    {
        return Err(format!(
            "{label}:{line}: 'sha3_256' must contain only lowercase hexadecimal characters (0-9, a-f)"
        ));
    }
    parse_sha3_256_hex(hex).map_err(|reason| format!("{label}:{line}: {reason}"))
}

/// Read a regular file with a hard byte ceiling without trusting pre-open metadata
/// alone, rejecting symlinks, directories, FIFOs, and oversized inputs fail-closed.
fn read_bounded_regular_file(
    path: &Path,
    max_bytes: usize,
    label: &str,
) -> Result<Vec<u8>, String> {
    let meta = fs::symlink_metadata(path)
        .map_err(|err| format!("{label}: could not inspect '{}': {err}", path.display()))?;
    if meta.file_type().is_symlink() {
        return Err(format!(
            "{label}: symlink file '{}' is forbidden",
            path.display()
        ));
    }
    if !meta.is_file() {
        return Err(format!(
            "{label}: '{}' is not a regular file",
            path.display()
        ));
    }
    if meta.len() > u64::try_from(max_bytes).unwrap_or(u64::MAX) {
        return Err(format!(
            "{label}: '{}' ({} bytes) exceeds {max_bytes}-byte limit",
            path.display(),
            meta.len()
        ));
    }
    let file = fs::File::open(path)
        .map_err(|err| format!("{label}: could not open '{}': {err}", path.display()))?;
    let cap = u64::try_from(max_bytes)
        .unwrap_or(u64::MAX)
        .saturating_add(1);
    let mut buf = Vec::new();
    file.take(cap)
        .read_to_end(&mut buf)
        .map_err(|err| format!("{label}: could not read '{}': {err}", path.display()))?;
    if buf.len() > max_bytes {
        return Err(format!(
            "{label}: '{}' exceeds {max_bytes}-byte limit",
            path.display()
        ));
    }
    Ok(buf)
}

/// Resolve a validated forward-slash relative path step-by-step beneath canonical_root,
/// rejecting any symlink along intermediate directories or the target leaf and verifying
/// that the final canonicalized regular file stays strictly inside canonical_root.
fn resolve_contained_project_file(
    project_root: &Path,
    canonical_root: &Path,
    rel_forward_slash: &str,
    role: &str,
    label: &str,
) -> Result<PathBuf, String> {
    let mut display_path = project_root.to_path_buf();
    let mut check_cursor = canonical_root.to_path_buf();

    let segments: Vec<&str> = rel_forward_slash.split('/').collect();
    for (idx, seg) in segments.iter().enumerate() {
        display_path.push(seg);
        check_cursor.push(seg);
        let meta = fs::symlink_metadata(&check_cursor).map_err(|err| {
            format!(
                "{label}: could not resolve {role} '{}': {err}",
                display_path.display()
            )
        })?;
        if meta.file_type().is_symlink() {
            return Err(format!(
                "{label}: {role} '{}' traverses forbidden symlink '{}'",
                rel_forward_slash,
                display_path.display()
            ));
        }
        let is_last = idx + 1 == segments.len();
        if is_last {
            if !meta.is_file() {
                return Err(format!(
                    "{label}: {role} '{}' is not a regular file",
                    display_path.display()
                ));
            }
        } else if !meta.is_dir() {
            return Err(format!(
                "{label}: intermediate component '{}' of {role} '{}' is not a directory",
                display_path.display(),
                rel_forward_slash
            ));
        }
    }

    let canonical_leaf = fs::canonicalize(&check_cursor).map_err(|err| {
        format!(
            "{label}: could not canonicalize {role} '{}': {err}",
            display_path.display()
        )
    })?;
    if !canonical_leaf.starts_with(canonical_root) {
        return Err(format!(
            "{label}: {role} '{}' escapes project root '{}'",
            rel_forward_slash,
            project_root.display()
        ));
    }

    Ok(display_path)
}

/// Perform full Tier-1 validation over an in-memory .tie archive byte slice:
/// 1. Compute the 32-byte NIST FIPS 202 SHA3-256 digest.
/// 2. Verify deterministic STORED ZIP framing, Local/Central header parity,
///    zeroed 1980-01-01 timestamps, IEEE 802.3 CRC-32 checksums, strict
///    lexicographic ordering, and path-traversal/duplicate/slack absence.
/// 3. Require and validate the root tie.toml Schema 1 manifest and its
///    [CortexM4fMemoryMap], UF2 alignment, and Flash/SRAM budget ceilings.
/// 4. Statically compile-check (lex, parse, resolve, type, ownership, and
///    effect check) every bundled .bow file inside the archive.
pub fn verify_board_tie_bytes(bytes: &[u8], label: &str) -> Result<VerifiedBoardTie, String> {
    if bytes.len() > MAX_TIE_ARCHIVE_BYTES {
        return Err(format!(
            "{label}: .tie archive size ({} bytes) exceeds {MAX_TIE_ARCHIVE_BYTES}-byte ceiling",
            bytes.len()
        ));
    }
    let digest = sha3_256(bytes);
    let archive = decode_deterministic_stored_zip(bytes, label)?;

    let Some(tie_entry) = archive.entry(TIE_MANIFEST_ENTRY_NAME) else {
        return Err(format!(
            "{label}: .tie archive is missing required root '{TIE_MANIFEST_ENTRY_NAME}' manifest"
        ));
    };
    let tie_toml_str = std::str::from_utf8(&tie_entry.data).map_err(|_| {
        format!("{label}: '{TIE_MANIFEST_ENTRY_NAME}' inside .tie archive is not valid UTF-8")
    })?;
    let manifest_label = format!("{label}::{TIE_MANIFEST_ENTRY_NAME}");
    let manifest = TieManifest::parse(tie_toml_str, &manifest_label)?;

    // Tier-1 trusted-boundary static source gate: every .bow interface or
    // qualification program packaged inside the .tie archive must be valid UTF-8
    // and pass full Bowfin frontend type, ownership, and effect checking.
    for entry in &archive.entries {
        if Path::new(&entry.path)
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("bow"))
        {
            if Path::new(&entry.path).extension().and_then(|e| e.to_str()) != Some("bow") {
                return Err(format!(
                    "{label}: bundled Bowfin source '{}' must use lowercase .bow extension",
                    entry.path
                ));
            }
            let bow_src = std::str::from_utf8(&entry.data).map_err(|_| {
                format!(
                    "{label}: bundled Bowfin source '{}' is not valid UTF-8",
                    entry.path
                )
            })?;
            compile_source(bow_src).map_err(|err| {
                format!(
                    "{label}: bundled Bowfin source '{}' failed Tier-1 static check: {err}",
                    entry.path
                )
            })?;
        }
    }

    Ok(VerifiedBoardTie {
        sha3_256: digest,
        manifest,
        archive,
    })
}

/// Read a .tie archive file from disk and run full Tier-1 validation.
pub fn verify_board_tie_file(path: &Path) -> Result<VerifiedBoardTie, String> {
    let label = path.display().to_string();
    require_tie_file_extension(path, "bowfin tie verify")?;
    let bytes = read_bounded_regular_file(path, MAX_TIE_ARCHIVE_BYTES, "bowfin tie verify")?;
    verify_board_tie_bytes(&bytes, &label)
}

/// Recursively collect all regular files inside base_dir without following symlinks,
/// mapping each relative path to forward-slash notation prefixed by optional_prefix.
fn collect_directory_entries_recursive(
    root_dir: &Path,
    current_dir: &Path,
    optional_prefix: Option<&str>,
    collected: &mut BTreeMap<String, Vec<u8>>,
    label: &str,
) -> Result<(), String> {
    let dir_meta = fs::symlink_metadata(current_dir).map_err(|err| {
        format!(
            "{label}: could not inspect '{}': {err}",
            current_dir.display()
        )
    })?;
    if dir_meta.file_type().is_symlink() {
        return Err(format!(
            "{label}: symlink directory '{}' is forbidden when packaging a Board Tie",
            current_dir.display()
        ));
    }
    if !dir_meta.is_dir() {
        return Err(format!(
            "{label}: '{}' is not a directory",
            current_dir.display()
        ));
    }

    let mut children: Vec<PathBuf> = Vec::new();
    let read_dir = fs::read_dir(current_dir).map_err(|err| {
        format!(
            "{label}: could not read directory '{}': {err}",
            current_dir.display()
        )
    })?;
    for item in read_dir {
        let entry = item.map_err(|err| {
            format!(
                "{label}: directory iteration error in '{}': {err}",
                current_dir.display()
            )
        })?;
        children.push(entry.path());
    }
    children.sort();

    for child_path in children {
        let meta = fs::symlink_metadata(&child_path).map_err(|err| {
            format!(
                "{label}: could not inspect '{}': {err}",
                child_path.display()
            )
        })?;
        if meta.file_type().is_symlink() {
            return Err(format!(
                "{label}: symlink '{}' is forbidden inside a Board Tie source directory",
                child_path.display()
            ));
        }
        if meta.is_dir() {
            collect_directory_entries_recursive(
                root_dir,
                &child_path,
                optional_prefix,
                collected,
                label,
            )?;
            continue;
        }
        if !meta.is_file() {
            return Err(format!(
                "{label}: special non-regular file '{}' is forbidden inside a Board Tie source directory",
                child_path.display()
            ));
        }

        let rel = child_path.strip_prefix(root_dir).map_err(|_| {
            format!(
                "{label}: failed to compute relative path for '{}'",
                child_path.display()
            )
        })?;
        let mut rel_parts: Vec<String> = Vec::new();
        if let Some(prefix) = optional_prefix {
            rel_parts.push(prefix.to_owned());
        }
        for comp in rel.components() {
            match comp {
                std::path::Component::Normal(os_seg) => {
                    let seg_str = os_seg.to_str().ok_or_else(|| {
                        format!(
                            "{label}: non-UTF-8 filename '{}' cannot be packaged into a .tie archive",
                            child_path.display()
                        )
                    })?;
                    rel_parts.push(seg_str.to_owned());
                }
                _ => {
                    return Err(format!(
                        "{label}: unsupported relative path component in '{}'",
                        child_path.display()
                    ));
                }
            }
        }
        let archive_path = rel_parts.join("/");
        validate_tie_archive_path(&archive_path, label)?;

        if collected.len() >= MAX_TIE_ENTRIES {
            return Err(format!(
                "{label}: Board Tie source exceeds maximum of {MAX_TIE_ENTRIES} files"
            ));
        }
        let payload = read_bounded_regular_file(&child_path, MAX_TIE_ENTRY_BYTES, label)?;
        if collected.contains_key(&archive_path) {
            return Err(format!(
                "{label}: duplicate packaged archive path '{archive_path}' between board and chip layers"
            ));
        }
        collected.insert(archive_path, payload);
    }

    Ok(())
}

/// Write bytes atomically to output_path via an exclusive sibling temporary file
/// flushed with sync_all before fs::rename so interrupted or failing runs never
/// leave partial .tie artifacts on disk.
fn write_tie_file_atomically(output_path: &Path, bytes: &[u8]) -> Result<(), String> {
    if output_path.as_os_str().is_empty() {
        return Err("bowfin tie pack: output path is empty".to_owned());
    }
    if let Ok(meta) = fs::symlink_metadata(output_path) {
        if meta.is_dir() {
            return Err(format!(
                "bowfin tie pack: output path '{}' is an existing directory",
                output_path.display()
            ));
        }
    }
    let parent = match output_path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    let file_name = output_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("output.tie");
    let pid = std::process::id();

    let mut staged_path: Option<PathBuf> = None;
    for _ in 0..MAX_ATOMIC_STAGE_ATTEMPTS {
        let seq = TIE_WRITE_SEQ.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!(".{file_name}.bowfin-tmp-{pid}-{seq}"));
        let mut open_opts = fs::OpenOptions::new();
        open_opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            open_opts.mode(0o644);
        }
        match open_opts.open(&candidate) {
            Ok(mut file) => {
                if let Err(err) = file.write_all(bytes).and_then(|()| file.sync_all()) {
                    drop(file);
                    let _ = fs::remove_file(&candidate);
                    return Err(format!(
                        "bowfin tie pack: failed to write temporary archive '{}': {err}",
                        candidate.display()
                    ));
                }
                staged_path = Some(candidate);
                break;
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => {
                return Err(format!(
                    "bowfin tie pack: failed to create output in '{}': {err}",
                    parent.display()
                ));
            }
        }
    }

    let Some(temp_path) = staged_path else {
        return Err(format!(
            "bowfin tie pack: exhausted temporary file creation attempts in '{}'",
            parent.display()
        ));
    };

    if let Err(err) = fs::rename(&temp_path, output_path) {
        let _ = fs::remove_file(&temp_path);
        return Err(format!(
            "bowfin tie pack: failed to commit '{}': {err}",
            output_path.display()
        ));
    }
    Ok(())
}

/// Return true if candidate_output resolves to or inside dir_path.
fn output_resides_inside_source_dir(candidate_output: &Path, dir_path: &Path) -> bool {
    if paths_collide_normalized(candidate_output, dir_path) {
        return true;
    }
    let Ok(canon_dir) = fs::canonicalize(dir_path) else {
        return false;
    };
    let out_parent = match candidate_output.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    if let Ok(canon_out_parent) = fs::canonicalize(out_parent) {
        if canon_out_parent.starts_with(&canon_dir) {
            return true;
        }
    }
    false
}

/// Package a board authoring directory (and optional shared --chip-dir directory
/// placed under chip/<relative_path>) into a deterministic STORED ZIP .tie
/// archive, self-verifying full Tier-1 compliance in memory before atomically
/// writing output_path.
pub fn pack_board_tie_directory(
    board_dir: &Path,
    chip_dir: Option<&Path>,
    output_path: &Path,
) -> Result<VerifiedBoardTie, String> {
    let label = "bowfin tie pack";
    require_tie_file_extension(output_path, label)?;

    if output_resides_inside_source_dir(output_path, board_dir) {
        return Err(format!(
            "{label}: output path '{}' must not collide with or reside inside board source directory '{}'",
            output_path.display(),
            board_dir.display()
        ));
    }
    if let Some(c_dir) = chip_dir {
        if paths_collide_normalized(board_dir, c_dir) {
            return Err(format!(
                "{label}: --chip-dir '{}' collides with board source directory '{}'",
                c_dir.display(),
                board_dir.display()
            ));
        }
        if output_resides_inside_source_dir(output_path, c_dir) {
            return Err(format!(
                "{label}: output path '{}' must not collide with or reside inside --chip-dir '{}'",
                output_path.display(),
                c_dir.display()
            ));
        }
    }

    let mut collected: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    collect_directory_entries_recursive(board_dir, board_dir, None, &mut collected, label)?;
    if !collected.contains_key(TIE_MANIFEST_ENTRY_NAME) {
        return Err(format!(
            "{label}: board source directory '{}' is missing required '{TIE_MANIFEST_ENTRY_NAME}'",
            board_dir.display()
        ));
    }

    if let Some(c_dir) = chip_dir {
        let mut chip_entries: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        collect_directory_entries_recursive(c_dir, c_dir, Some("chip"), &mut chip_entries, label)?;
        if chip_entries.is_empty() {
            return Err(format!(
                "{label}: --chip-dir '{}' contains zero regular files",
                c_dir.display()
            ));
        }
        if chip_entries.contains_key("chip/tie.toml") {
            return Err(format!(
                "{label}: --chip-dir '{}' must not contain its own tie.toml manifest",
                c_dir.display()
            ));
        }
        for (k, v) in chip_entries {
            if collected.contains_key(&k) {
                return Err(format!(
                    "{label}: archive path collision on '{k}' between board directory and --chip-dir"
                ));
            }
            collected.insert(k, v);
        }
    }

    let raw_entries: Vec<(String, Vec<u8>)> = collected.into_iter().collect();
    let zip_bytes = encode_deterministic_stored_zip(&raw_entries, label)?;
    let verified = verify_board_tie_bytes(&zip_bytes, &output_path.display().to_string())?;
    write_tie_file_atomically(output_path, &zip_bytes)?;
    Ok(verified)
}

/// Load and validate a bowfin.toml project manifest from manifest_path, resolving
/// project-contained source paths and (when \[target\].tie is present) enforcing:
/// 1. Explicit trusted = true authorization in \[target\].
/// 2. Pre-parse NIST FIPS 202 SHA3-256 verification of the raw .tie bytes against
///    \[target\].sha3_256 BEFORE parsing any ZIP header or entry.
/// 3. Full Tier-1 in-memory .tie archive, CRC-32, schema, memory-map, and bundled
///    .bow verification.
/// 4. Exact target triple match between bowfin.toml \[target\].triple and tie.toml \[tie\].triple.
pub fn load_and_verify_bowfin_project(manifest_path: &Path) -> Result<LoadedBowfinProject, String> {
    let label = manifest_path.display().to_string();
    let raw_manifest_bytes =
        read_bounded_regular_file(manifest_path, MAX_TOML_DOCUMENT_BYTES, &label)?;
    let manifest_text = std::str::from_utf8(&raw_manifest_bytes)
        .map_err(|_| format!("{label}: manifest file is not valid UTF-8"))?;

    let manifest = BowfinManifest::parse(manifest_text, &label)?;

    let project_root = match manifest_path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => PathBuf::from("."),
    };
    let canonical_root = fs::canonicalize(&project_root).map_err(|err| {
        format!(
            "{label}: could not resolve project root '{}': {err}",
            project_root.display()
        )
    })?;

    let entry_path = resolve_contained_project_file(
        &project_root,
        &canonical_root,
        &manifest.project.entry,
        "project entry",
        &label,
    )?;

    let mut verified_tie: Option<VerifiedBoardTie> = None;
    if let Some(target_spec) = &manifest.target {
        if let Some(binding) = &target_spec.tie_binding {
            if !binding.trusted {
                return Err(format!(
                    "{label}: Board Tie '{}' requires explicit 'trusted = true' authorization",
                    binding.tie_path
                ));
            }
            let resolved_tie_path = resolve_contained_project_file(
                &project_root,
                &canonical_root,
                &binding.tie_path,
                "Board Tie archive",
                &label,
            )?;

            // Pre-parse cryptographic integrity gate: compute SHA3-256 over the
            // raw .tie bytes and fail closed BEFORE decoding any ZIP structure
            // unless the digest matches bowfin.toml [target].sha3_256 byte-for-byte.
            let raw_tie_bytes =
                read_bounded_regular_file(&resolved_tie_path, MAX_TIE_ARCHIVE_BYTES, &label)?;
            let actual_digest = sha3_256(&raw_tie_bytes);
            if actual_digest != binding.sha3_256 {
                return Err(format!(
                    "{label}: Board Tie SHA3-256 digest mismatch for '{}': bowfin.toml expected {}, computed {}",
                    binding.tie_path,
                    format_sha3_256_hex(&binding.sha3_256),
                    format_sha3_256_hex(&actual_digest)
                ));
            }

            let tie_label = resolved_tie_path.display().to_string();
            let verified = verify_board_tie_bytes(&raw_tie_bytes, &tie_label)?;
            if verified.manifest.triple != target_spec.triple {
                return Err(format!(
                    "{label}: target triple mismatch: bowfin.toml [target].triple is '{}', but Board Tie '{}' targets '{}'",
                    target_spec.triple.triple(),
                    binding.tie_path,
                    verified.manifest.triple.triple()
                ));
            }
            verified_tie = Some(verified);
        }
    }

    Ok(LoadedBowfinProject {
        manifest_path: manifest_path.to_path_buf(),
        project_root,
        entry_path,
        manifest,
        verified_tie,
    })
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    use crate::hash::sha3_256_hex;

    use super::{
        load_and_verify_bowfin_project, pack_board_tie_directory, verify_board_tie_file,
        BowfinManifest, TieManifest,
    };

    static TEST_SEQ: AtomicU64 = AtomicU64::new(0);

    struct TieScratch(std::path::PathBuf);

    impl TieScratch {
        fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "bowfin-tie-unit-{tag}-{}-{}",
                std::process::id(),
                TEST_SEQ.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TieScratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    // Verify DRY two-layer Board Tie packaging (--chip-dir), byte-identical
    // determinism, bundled .bow Tier-1 frontend checking, tie.toml schema/memory
    // boundaries, bowfin.toml trusted = true enforcement, pre-parse SHA3-256
    // verification (before ZIP header parsing), target triple matching, and
    // project-root path/symlink containment.
    #[test]
    fn board_tie_packager_manifest_loader_and_trust_sha3_gates_fail_closed() {
        let scratch = TieScratch::new("packager-and-gates");
        let chip_dir = scratch.0.join("chips").join("atsame51j19a");
        let board_dir = scratch.0.join("boards_src").join("feather-m4-can");
        fs::create_dir_all(&chip_dir).unwrap();
        fs::create_dir_all(&board_dir).unwrap();

        fs::write(
            chip_dir.join("clock.bow"),
            "// Shared ATSAME51J19A bounded GCLK divider contract.\ntype GclkDiv = range 1..255;\nfn default_div() -> GclkDiv { return 1; }\n",
        )
        .unwrap();

        let valid_tie_toml = "\
[tie]\n\
schema = 1\n\
name = \"feather-m4-can\"\n\
version = \"0.1.0\"\n\
triple = \"thumbv7em-none-eabihf\"\n\
chip = \"atsame51j19a\"\n\
\n\
[memory]\n\
flash_origin = 0x00004000\n\
flash_size = 507904\n\
sram_origin = 0x20000000\n\
sram_size = 196608\n\
uf2_family = 0x55114460\n\
max_flash_bytes = 262144\n\
max_sram_bytes = 32768\n";
        fs::write(board_dir.join("tie.toml"), valid_tie_toml).unwrap();
        fs::write(
            board_dir.join("board.bow"),
            "// Feather M4 CAN safe pin index range.\ntype PinIndex = range 0..31;\nfn status_led_pin() -> PinIndex { return 13; }\n",
        )
        .unwrap();

        let out_a = scratch.0.join("feather-a.tie");
        let out_b = scratch.0.join("feather-b.tie");
        let packed_a = pack_board_tie_directory(&board_dir, Some(&chip_dir), &out_a).unwrap();
        let packed_b = pack_board_tie_directory(&board_dir, Some(&chip_dir), &out_b).unwrap();
        assert_eq!(packed_a.sha3_256, packed_b.sha3_256);
        assert_eq!(fs::read(&out_a).unwrap(), fs::read(&out_b).unwrap());

        let verified = verify_board_tie_file(&out_a).unwrap();
        assert_eq!(verified.sha3_256, packed_a.sha3_256);
        assert!(verified.archive.entry("chip/clock.bow").is_some());
        assert!(verified.archive.entry("board.bow").is_some());
        assert_eq!(verified.manifest.memory.uf2_family, Some(0x5511_4460));
        assert_eq!(verified.manifest.memory.max_flash_bytes, Some(262_144));
        assert_eq!(verified.manifest.memory.max_sram_bytes, Some(32_768));

        // Bundled .bow syntax/type error inside a Board Tie fails Tier-1 pack before writing disk.
        let bad_board_dir = scratch.0.join("bad_board");
        fs::create_dir_all(&bad_board_dir).unwrap();
        fs::write(bad_board_dir.join("tie.toml"), valid_tie_toml).unwrap();
        fs::write(
            bad_board_dir.join("broken.bow"),
            "// Invalid type mismatch.\ntype Small = range 0..5;\nfn bad() -> Small { return true; }\n",
        )
        .unwrap();
        let never_written = scratch.0.join("never_written.tie");
        assert!(pack_board_tie_directory(&bad_board_dir, None, &never_written).is_err());
        assert!(!never_written.exists());

        // tie.toml schema and memory-map validation failures.
        for bad_tie in [
            valid_tie_toml.replace("schema = 1", "schema = 2"),
            valid_tie_toml.replace("uf2_family = 0x55114460", "uf2_family = 0"),
            valid_tie_toml.replace("flash_origin = 0x00004000", "flash_origin = 0x00004080"),
            valid_tie_toml.replace("max_flash_bytes = 262144", "max_flash_bytes = 600000"),
            valid_tie_toml.replace("max_flash_bytes = 262144", "max_flash_bytes = 32"),
            valid_tie_toml.replace("max_sram_bytes = 32768", "max_sram_bytes = 300000"),
            valid_tie_toml.replace("thumbv7em-none-eabihf", "x86_64-unknown-linux-gnu"),
        ] {
            let err = TieManifest::parse(&bad_tie, "bad_tie.toml").unwrap_err();
            assert!(!err.contains('\x60'), "{err}");
        }

        // Construct a Bowfin project directory with src/main.bow and boards/feather.tie.
        let proj_dir = scratch.0.join("proj");
        fs::create_dir_all(proj_dir.join("src")).unwrap();
        fs::create_dir_all(proj_dir.join("boards")).unwrap();
        fs::write(
            proj_dir.join("src").join("main.bow"),
            "// Minimal Cortex-M4F project entry.\ntype Code = range 0..100;\nfn main() -> Code { return 42; }\n",
        )
        .unwrap();
        let proj_tie_path = proj_dir.join("boards").join("feather-m4-can-0.1.0.tie");
        fs::copy(&out_a, &proj_tie_path).unwrap();
        let tie_hex = verified.sha3_256_hex();

        let manifest_path = proj_dir.join("bowfin.toml");
        let valid_bowfin_toml = format!(
            "[project]\n\
             name = \"pixel-dust\"\n\
             version = \"0.1.0\"\n\
             entry = \"src/main.bow\"\n\
             \n\
             [target]\n\
             triple = \"thumbv7em-none-eabihf\"\n\
             tie = \"boards/feather-m4-can-0.1.0.tie\"\n\
             sha3_256 = \"{tie_hex}\"\n\
             trusted = true\n"
        );
        fs::write(&manifest_path, &valid_bowfin_toml).unwrap();

        let loaded = load_and_verify_bowfin_project(&manifest_path).unwrap();
        assert_eq!(loaded.manifest.project.name, "pixel-dust");
        assert_eq!(
            loaded.verified_tie.as_ref().unwrap().sha3_256,
            verified.sha3_256
        );

        // 1. Missing trusted or trusted = false fails closed.
        let no_trusted = valid_bowfin_toml.replace("trusted = true\n", "");
        assert!(BowfinManifest::parse(&no_trusted, "bowfin.toml")
            .unwrap_err()
            .contains("trusted = true"));
        let false_trusted = valid_bowfin_toml.replace("trusted = true", "trusted = false");
        assert!(BowfinManifest::parse(&false_trusted, "bowfin.toml")
            .unwrap_err()
            .contains("trusted = false"));

        // 2. Uppercase hex in sha3_256 fails closed.
        let upper_sha = valid_bowfin_toml.replace(&tie_hex, &tie_hex.to_ascii_uppercase());
        assert!(BowfinManifest::parse(&upper_sha, "bowfin.toml")
            .unwrap_err()
            .contains("lowercase"));

        // 3. Pre-parse SHA3-256 gate rejects untrusted non-ZIP garbage BEFORE parsing ZIP headers.
        let garbage_tie = proj_dir.join("boards").join("untrusted.tie");
        let garbage_bytes = b"NOT_A_ZIP_ARCHIVE_AT_ALL_0123456789";
        fs::write(&garbage_tie, garbage_bytes).unwrap();
        let wrong_hex = "0".repeat(64);
        fs::write(
            &manifest_path,
            format!(
                "[project]\nname = \"p\"\nversion = \"0.1.0\"\nentry = \"src/main.bow\"\n\
                 [target]\ntriple = \"thumbv7em-none-eabihf\"\ntie = \"boards/untrusted.tie\"\n\
                 sha3_256 = \"{wrong_hex}\"\ntrusted = true\n"
            ),
        )
        .unwrap();
        let preparse_err = load_and_verify_bowfin_project(&manifest_path).unwrap_err();
        assert!(
            preparse_err.contains("SHA3-256 digest mismatch"),
            "pre-parse digest gate must fire before ZIP EOCD inspection: {preparse_err}"
        );

        // When sha3_256 matches the non-ZIP bytes, ZIP header verification subsequently rejects it.
        let garbage_hex = sha3_256_hex(garbage_bytes);
        fs::write(
            &manifest_path,
            format!(
                "[project]\nname = \"p\"\nversion = \"0.1.0\"\nentry = \"src/main.bow\"\n\
                 [target]\ntriple = \"thumbv7em-none-eabihf\"\ntie = \"boards/untrusted.tie\"\n\
                 sha3_256 = \"{garbage_hex}\"\ntrusted = true\n"
            ),
        )
        .unwrap();
        let zip_err = load_and_verify_bowfin_project(&manifest_path).unwrap_err();
        assert!(zip_err.contains("End of Central Directory"), "{zip_err}");

        // 4. Target triple mismatch between bowfin.toml and tie.toml fails closed.
        let triple_mismatch =
            valid_bowfin_toml.replace("thumbv7em-none-eabihf", "x86_64-unknown-linux-gnu");
        fs::write(&manifest_path, &triple_mismatch).unwrap();
        let triple_err = load_and_verify_bowfin_project(&manifest_path).unwrap_err();
        assert!(
            triple_err.contains("target triple mismatch") && !triple_err.contains('\x60'),
            "{triple_err}"
        );

        // 5. Path traversal and Unix symlink escapes outside project_root fail closed.
        assert!(BowfinManifest::parse(
            &valid_bowfin_toml.replace("src/main.bow", "../outside.bow"),
            "bowfin.toml"
        )
        .is_err());
        assert!(BowfinManifest::parse(
            &valid_bowfin_toml.replace("boards/feather-m4-can-0.1.0.tie", "../outside.tie"),
            "bowfin.toml"
        )
        .is_err());

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let outside_bow = scratch.0.join("outside.bow");
            fs::write(
                &outside_bow,
                "// Outside file.\ntype X = range 0..1;\nfn main() -> X { return 0; }\n",
            )
            .unwrap();
            let link_bow = proj_dir.join("src").join("escaped.bow");
            symlink(&outside_bow, &link_bow).unwrap();
            fs::write(
                &manifest_path,
                valid_bowfin_toml.replace("src/main.bow", "src/escaped.bow"),
            )
            .unwrap();
            let sym_err = load_and_verify_bowfin_project(&manifest_path).unwrap_err();
            assert!(sym_err.contains("symlink"), "{sym_err}");

            // Symlink inside Board Tie authoring directory also fails closed during pack.
            let sym_in_board = bad_board_dir.join("sneaky.bow");
            symlink(&outside_bow, &sym_in_board).unwrap();
            let pack_sym_err =
                pack_board_tie_directory(&bad_board_dir, None, &never_written).unwrap_err();
            assert!(pack_sym_err.contains("symlink"), "{pack_sym_err}");
        }
    }
}
