//! Project manifest (bowfin.toml), Target Interface Encapsulation (tie.toml),
//! offline Board Tie (.tie) packager, and Tier-1 qualification validator.
//!
//! Implements Target #3 Phase 4 offline project and Board Tie management using
//! 100% Rust std with zero external crates and zero networking code (Issues #206,
//! #209, #261, and #262):
//! - [toml]: Strict zero-dependency minimal TOML subset parser with control-byte
//!   rejection and diagnostic sanitization.
//! - [zip]: Deterministic bijective STORED ZIP (.tie) writer and in-memory
//!   IEEE 802.3 CRC-32 reader.
//! - [TieManifest] and [TieMemorySpec]: Schema 1 tie.toml validation backed by
//!   [CortexM4fMemoryMap], optional non-zero UF2 family IDs (requiring 256-byte
//!   Flash origin alignment and at least one 256-byte UF2 Flash block in both
//!   flash_size and max_flash_bytes), and optional Flash / static-SRAM ceilings.
//! - [validate_board_tie_entry_path]: Strict closed .tie archive entry allowlist
//!   permitting only root tie.toml and lowercase .bow source files while
//!   rejecting dot-prefixed components, nested tie.toml files at any depth, and
//!   arbitrary binary or non-Bowfin entries.
//! - [verify_board_tie_bytes] and [verify_board_tie_file]: Tier-1 structural,
//!   CRC-32, closed-allowlist, schema, memory-map, and bundled .bow bounded
//!   frontend admission ([AdmissionLimits::MAX]) + unconditional release/debug
//!   MIR validation + verified-contract proof verification.
//! - [pack_board_tie_directory]: Deterministic single-layer or two-layer
//!   (--chip-dir) offline .tie packager with bidirectional source-directory
//!   overlap rejection, deepest-ancestor output containment, symlink/dotfile/
//!   allowlist rejection, self-verification prior to disk commit, and atomic
//!   sibling-temporary rename.
//! - [BowfinManifest], [require_toml_manifest_extension], and
//!   [load_and_verify_bowfin_project]: .toml project manifest loader enforcing
//!   explicit trusted = true authorization, pre-parse NIST FIPS 202 SHA3-256
//!   digest verification before touching any ZIP structure, target triple
//!   equivalence, and project-root path containment.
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
use crate::execution::{
    paths_collide_normalized, prepare_execution, CortexM4fMemoryMap, ErrorKind, ExecutionError,
    NativeBackend, NativeTarget, UF2_PAYLOAD_BYTES,
};
use crate::hash::{
    format_sha3_256_hex, parse_sha3_256_hex, sha3_256, SHA3_256_DIGEST_BYTES, SHA3_256_HEX_BYTES,
};
use crate::output_path::{is_windows_reserved_device_stem, ValidatedOutputPath};

use self::toml::{parse_toml_subset, sanitize_for_diagnostic, MAX_TOML_DOCUMENT_BYTES};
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

/// Minimum Flash region and Flash budget size (256 bytes = one UF2 payload row)
/// required whenever a Board Tie declares a UF2 bootloader family ID.
const MIN_UF2_FLASH_BYTES: u32 = 256;

// Statically lock MIN_UF2_FLASH_BYTES to the UF2 block payload constant.
const _: () = assert!(MIN_UF2_FLASH_BYTES as usize == UF2_PAYLOAD_BYTES);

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
        let label_owned = sanitize_for_diagnostic(label);
        let label = label_owned.as_str();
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
                "{label}:{triple_line}: unsupported target triple '{}' in [tie]",
                sanitize_for_diagnostic(&triple_raw)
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
                if memory_map.flash_size < MIN_UF2_FLASH_BYTES {
                    return Err(format!(
                        "{label}:{line}: 'uf2_family' (0x{family:08x}) requires 'flash_size' ({} bytes) to be at least {MIN_UF2_FLASH_BYTES} bytes (one UF2 256-byte Flash payload block)",
                        memory_map.flash_size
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
                if let Some(family) = uf2_family {
                    if budget < MIN_UF2_FLASH_BYTES {
                        return Err(format!(
                            "{label}:{line}: 'max_flash_bytes' ({budget} bytes) must be at least {MIN_UF2_FLASH_BYTES} bytes when 'uf2_family' (0x{family:08x}) is configured"
                        ));
                    }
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
        let label_owned = sanitize_for_diagnostic(label);
        let label = label_owned.as_str();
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
                    "{label}:{triple_line}: unsupported target triple '{}' in [target] (expected x86_64-unknown-linux-gnu, x86_64-pc-windows-gnu, or thumbv7em-none-eabihf)",
                    sanitize_for_diagnostic(&triple_raw)
                ));
            };

            let backend = match target_tbl.optional_string("backend", label)? {
                Some((raw_backend, b_line)) => match raw_backend.as_str() {
                    "llvm" => Some(NativeBackend::Llvm),
                    "c" => Some(NativeBackend::C),
                    _ => {
                        return Err(format!(
                            "{label}:{b_line}: unknown native backend '{}' in [target] (expected 'llvm' or 'c')",
                            sanitize_for_diagnostic(&raw_backend)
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
                let safe_tie_rel = sanitize_for_diagnostic(&tie_rel);

                match trusted_opt {
                    Some((true, _)) => {}
                    Some((false, tr_line)) => {
                        return Err(format!(
                            "{label}:{tr_line}: Board Tie '{safe_tie_rel}' requires explicit 'trusted = true' authorization in [target] (found trusted = false)"
                        ));
                    }
                    None => {
                        return Err(format!(
                            "{label}:{}: Board Tie '{safe_tie_rel}' requires explicit 'trusted = true' authorization in [target]",
                            target_tbl.line
                        ));
                    }
                }

                let Some((sha_hex, sha_line)) = sha_opt else {
                    return Err(format!(
                        "{label}:{}: Board Tie '{safe_tie_rel}' requires a 64-character lowercase 'sha3_256' digest in [target]",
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
    if let Some(ctrl) = value.chars().find(|ch| ch.is_control()) {
        return Err(format!(
            "{label}:{line}: '{field}' contains forbidden control character U+{:04X}",
            u32::from(ctrl)
        ));
    }
    if value.is_empty() || value.len() > 64 {
        return Err(format!(
            "{label}:{line}: '{field}' must be between 1 and 64 characters"
        ));
    }
    let safe_value = sanitize_for_diagnostic(value);
    let bytes = value.as_bytes();
    if !bytes[0].is_ascii_alphanumeric() {
        return Err(format!(
            "{label}:{line}: '{field}' ('{safe_value}') must start with an ASCII letter or digit"
        ));
    }
    if !bytes
        .iter()
        .all(|&b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err(format!(
            "{label}:{line}: '{field}' ('{safe_value}') may contain only ASCII letters, digits, '_', and '-'"
        ));
    }
    if is_windows_reserved_device_stem(value) {
        return Err(format!(
            "{label}:{line}: '{field}' ('{safe_value}') uses Windows reserved device name '{}'",
            value.to_ascii_uppercase()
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
    if let Some(ctrl) = value.chars().find(|ch| ch.is_control()) {
        return Err(format!(
            "{label}:{line}: '{field}' contains forbidden control character U+{:04X}",
            u32::from(ctrl)
        ));
    }
    if value.is_empty() || value.len() > 64 {
        return Err(format!(
            "{label}:{line}: '{field}' must be between 1 and 64 characters"
        ));
    }
    let safe_value = sanitize_for_diagnostic(value);
    let bytes = value.as_bytes();
    if !bytes[0].is_ascii_alphanumeric() {
        return Err(format!(
            "{label}:{line}: '{field}' ('{safe_value}') must start with an ASCII letter or digit"
        ));
    }
    if !bytes
        .iter()
        .all(|&b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_' || b == b'-' || b == b'+')
    {
        return Err(format!(
            "{label}:{line}: '{field}' ('{safe_value}') contains invalid version characters"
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
    if let Some(ctrl) = value.chars().find(|ch| ch.is_control()) {
        return Err(format!(
            "{label}:{line}: 'function' in [project] contains forbidden control character U+{:04X}",
            u32::from(ctrl)
        ));
    }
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
            "{label}:{line}: invalid Bowfin function identifier '{}' in [project]",
            sanitize_for_diagnostic(value)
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
            "{label}:{line}: project entry path '{}' must carry the lowercase .bow extension",
            sanitize_for_diagnostic(rel_path)
        ));
    }
    Ok(())
}

/// Validate a relative forward-slash .tie path inside bowfin.toml \[target\].tie.
fn validate_relative_tie_path(rel_path: &str, label: &str, line: usize) -> Result<(), String> {
    validate_tie_archive_path(rel_path, &format!("{label}:{line}"))?;
    require_tie_file_extension(Path::new(rel_path), &format!("{label}:{line}"))
}

/// Enforce the closed archive entry allowlist for Board Tie (.tie) packages across
/// both directory packaging and in-memory archive verification:
/// 1. Path must satisfy [validate_tie_archive_path] (relative forward-slash UTF-8,
///    no traversal, no empty segments, no colons/backslashes, no control characters).
/// 2. No path component may start with '.' (forbids OS/editor dotfiles and hidden
///    directories such as .DS_Store, .swp, .board.bow.swp, or .git/...).
/// 3. tie.toml (matched case-insensitively) is permitted strictly at the archive
///    root under exact lowercase name "tie.toml"; nested tie.toml files (such as
///    sub/tie.toml or chip/tie.toml) and non-lowercase variants fail closed.
/// 4. Every entry other than root "tie.toml" (at the root or any subdirectory depth)
///    must be a Bowfin source file carrying a non-empty stem and exact lowercase
///    ".bow" extension (rejecting arbitrary binaries, scripts, or extra files).
pub fn validate_board_tie_entry_path(archive_path: &str, label: &str) -> Result<(), String> {
    let label_owned = sanitize_for_diagnostic(label);
    let label = label_owned.as_str();
    validate_tie_archive_path(archive_path, label)?;
    let safe_path = sanitize_for_diagnostic(archive_path);

    for segment in archive_path.split('/') {
        if segment.starts_with('.') {
            return Err(format!(
                "{label}: hidden or dot-prefixed path component '{}' in '{safe_path}' is forbidden in .tie archives",
                sanitize_for_diagnostic(segment)
            ));
        }
    }

    if archive_path == TIE_MANIFEST_ENTRY_NAME {
        return Ok(());
    }

    let file_name = archive_path.rsplit('/').next().unwrap_or(archive_path);
    if file_name.eq_ignore_ascii_case(TIE_MANIFEST_ENTRY_NAME) {
        if archive_path.contains('/') {
            return Err(format!(
                "{label}: nested manifest '{safe_path}' is forbidden; '{TIE_MANIFEST_ENTRY_NAME}' is permitted only at the .tie archive root"
            ));
        }
        return Err(format!(
            "{label}: manifest entry '{safe_path}' must use exact lowercase '{TIE_MANIFEST_ENTRY_NAME}'"
        ));
    }

    if let Some(stem) = file_name.strip_suffix(".bow") {
        if !stem.is_empty() {
            return Ok(());
        }
    }

    if Path::new(file_name)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("bow"))
    {
        return Err(format!(
            "{label}: bundled Bowfin source '{safe_path}' must use lowercase .bow extension"
        ));
    }

    Err(format!(
        "{label}: disallowed archive entry '{safe_path}'; .tie archives permit only root '{TIE_MANIFEST_ENTRY_NAME}' and lowercase .bow source files"
    ))
}

/// Render an untrusted filesystem path safely for compiler diagnostics,
/// escaping all C0/DEL/C1 control characters and 0x60 backtick bytes.
fn sanitize_path_for_diagnostic(path: &Path) -> String {
    sanitize_for_diagnostic(&path.to_string_lossy())
}

/// Render an OS io::Error safely for compiler diagnostics, escaping all
/// C0/DEL/C1 control characters and 0x60 backtick bytes.
fn sanitize_io_error(err: &std::io::Error) -> String {
    sanitize_for_diagnostic(&err.to_string())
}

/// Format a bounded frontend or admission [ExecutionError] into a sanitized,
/// plain-English Tier-1 static validation reason with source coordinates.
fn render_tie_bounded_admission_error(err: &ExecutionError) -> String {
    let detail = match &err.kind {
        ErrorKind::Frontend { phase, message } => {
            format!("{phase}: {}", sanitize_for_diagnostic(message))
        }
        ErrorKind::ConfiguredLimit(resource) => {
            format!(
                "configured tool limit exhausted: {}",
                sanitize_for_diagnostic(resource)
            )
        }
        ErrorKind::Integrity(reason) => {
            format!(
                "execution integrity failure: {}",
                sanitize_for_diagnostic(reason)
            )
        }
        ErrorKind::Host(reason) => {
            format!(
                "detected host/tool failure: {}",
                sanitize_for_diagnostic(reason)
            )
        }
        ErrorKind::RangeTrap {
            min, max, computed, ..
        } => {
            format!("named-range trap: inclusive {min}..{max}, computed {computed}")
        }
        ErrorKind::SyntheticConstructionFailure => "synthetic construction failure".to_owned(),
    };
    format!("{detail} at {}:{}", err.origin.line, err.origin.column)
}

/// Require that a filesystem path ends with an exact lowercase .tie extension and
/// non-empty filename stem with no trailing directory separator.
pub fn require_tie_file_extension(path: &Path, label: &str) -> Result<(), String> {
    let safe_label = sanitize_for_diagnostic(label);
    let raw = path.to_string_lossy();
    let safe_display = sanitize_for_diagnostic(&raw);
    if raw.ends_with('/') || raw.ends_with('\\') || raw.ends_with(std::path::MAIN_SEPARATOR) {
        return Err(format!(
            "{safe_label}: Board Tie path '{safe_display}' must use the lowercase .tie extension"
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
            "{safe_label}: Board Tie path '{safe_display}' must use the lowercase .tie extension"
        ));
    }
    Ok(())
}

/// Require that a project manifest filesystem path ends with an exact lowercase
/// .toml extension and non-empty filename stem with no trailing directory
/// separator (permitting both canonical bowfin.toml and multi-board profile
/// manifests such as feather.toml or matrix.toml on explicit --manifest paths
/// while rejecting non-.toml files, bare .toml dotfiles, uppercase .TOML
/// suffixes, and directory-terminated paths before touching disk).
pub fn require_toml_manifest_extension(path: &Path, label: &str) -> Result<(), String> {
    let safe_label = sanitize_for_diagnostic(label);
    let raw = path.to_string_lossy();
    let safe_display = sanitize_for_diagnostic(&raw);
    if raw.ends_with('/') || raw.ends_with('\\') || raw.ends_with(std::path::MAIN_SEPARATOR) {
        return Err(format!(
            "{safe_label}: project manifest path '{safe_display}' must use the lowercase .toml extension"
        ));
    }
    let valid_ext = path.extension().and_then(|e| e.to_str()) == Some("toml");
    let valid_stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .is_some();
    if !valid_ext || !valid_stem {
        return Err(format!(
            "{safe_label}: project manifest path '{safe_display}' must use the lowercase .toml extension"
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
    let safe_label = sanitize_for_diagnostic(label);
    let safe_path = sanitize_path_for_diagnostic(path);
    let meta = fs::symlink_metadata(path).map_err(|err| {
        format!(
            "{safe_label}: could not inspect '{safe_path}': {}",
            sanitize_io_error(&err)
        )
    })?;
    if meta.file_type().is_symlink() {
        return Err(format!(
            "{safe_label}: symlink file '{safe_path}' is forbidden"
        ));
    }
    if !meta.is_file() {
        return Err(format!("{safe_label}: '{safe_path}' is not a regular file"));
    }
    if meta.len() > u64::try_from(max_bytes).unwrap_or(u64::MAX) {
        return Err(format!(
            "{safe_label}: '{safe_path}' ({} bytes) exceeds {max_bytes}-byte limit",
            meta.len()
        ));
    }
    let file = fs::File::open(path).map_err(|err| {
        format!(
            "{safe_label}: could not open '{safe_path}': {}",
            sanitize_io_error(&err)
        )
    })?;
    let cap = u64::try_from(max_bytes)
        .unwrap_or(u64::MAX)
        .saturating_add(1);
    let mut buf = Vec::new();
    file.take(cap).read_to_end(&mut buf).map_err(|err| {
        format!(
            "{safe_label}: could not read '{safe_path}': {}",
            sanitize_io_error(&err)
        )
    })?;
    if buf.len() > max_bytes {
        return Err(format!(
            "{safe_label}: '{safe_path}' exceeds {max_bytes}-byte limit"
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
    let safe_label = sanitize_for_diagnostic(label);
    let safe_rel = sanitize_for_diagnostic(rel_forward_slash);
    let mut display_path = project_root.to_path_buf();
    let mut check_cursor = canonical_root.to_path_buf();

    let segments: Vec<&str> = rel_forward_slash.split('/').collect();
    for (idx, seg) in segments.iter().enumerate() {
        display_path.push(seg);
        check_cursor.push(seg);
        let safe_display = sanitize_path_for_diagnostic(&display_path);
        let meta = fs::symlink_metadata(&check_cursor).map_err(|err| {
            format!(
                "{safe_label}: could not resolve {role} '{safe_display}': {}",
                sanitize_io_error(&err)
            )
        })?;
        if meta.file_type().is_symlink() {
            return Err(format!(
                "{safe_label}: {role} '{safe_rel}' traverses forbidden symlink '{safe_display}'"
            ));
        }
        let is_last = idx + 1 == segments.len();
        if is_last {
            if !meta.is_file() {
                return Err(format!(
                    "{safe_label}: {role} '{safe_display}' is not a regular file"
                ));
            }
        } else if !meta.is_dir() {
            return Err(format!(
                "{safe_label}: intermediate component '{safe_display}' of {role} '{safe_rel}' is not a directory"
            ));
        }
    }

    let safe_display = sanitize_path_for_diagnostic(&display_path);
    let canonical_leaf = fs::canonicalize(&check_cursor).map_err(|err| {
        format!(
            "{safe_label}: could not canonicalize {role} '{safe_display}': {}",
            sanitize_io_error(&err)
        )
    })?;
    if !canonical_leaf.starts_with(canonical_root) {
        return Err(format!(
            "{safe_label}: {role} '{safe_rel}' escapes project root '{}'",
            sanitize_path_for_diagnostic(project_root)
        ));
    }

    Ok(display_path)
}

/// Perform full Tier-1 validation over an in-memory .tie archive byte slice:
/// 1. Compute the 32-byte NIST FIPS 202 SHA3-256 digest.
/// 2. Verify canonical deterministic STORED ZIP framing, Local/Central header
///    parity, zeroed 1980-01-01 timestamps, IEEE 802.3 CRC-32 checksums, strict
///    lexicographic ordering, and path-traversal/duplicate/slack absence.
/// 3. Enforce the closed Board Tie entry allowlist ([validate_board_tie_entry_path])
///    across every archive entry (rejecting dotfiles, nested tie.toml files,
///    binaries, and any non-.bow non-root files).
/// 4. Require and validate the root tie.toml Schema 1 manifest and its
///    [CortexM4fMemoryMap], UF2 alignment and 256-byte minimum Flash size, and
///    Flash/SRAM budget ceilings.
/// 5. Statically verify every bundled .bow file under bounded admission within
///    [AdmissionLimits::MAX] ([prepare_execution]), run explicit release-and-debug
///    MIR structural validation (MirFunction::validate_bounded), and
///    prove all verified-function contracts ([crate::verify::verify_report]),
///    failing closed if any limit, invariant, or diagnostic fails.
pub fn verify_board_tie_bytes(bytes: &[u8], label: &str) -> Result<VerifiedBoardTie, String> {
    let label_owned = sanitize_for_diagnostic(label);
    let label = label_owned.as_str();
    if bytes.len() > MAX_TIE_ARCHIVE_BYTES {
        return Err(format!(
            "{label}: .tie archive size ({} bytes) exceeds {MAX_TIE_ARCHIVE_BYTES}-byte ceiling",
            bytes.len()
        ));
    }
    let digest = sha3_256(bytes);
    let archive = decode_deterministic_stored_zip(bytes, label)?;

    for entry in &archive.entries {
        validate_board_tie_entry_path(&entry.path, label)?;
    }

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

    // Tier-1 trusted-boundary static source, bounded admission, MIR, and contract
    // proof gate: every non-manifest entry is guaranteed by
    // validate_board_tie_entry_path to be a lowercase .bow module and must pass
    // UTF-8 validation, bounded frontend/ownership/effect admission within
    // AdmissionLimits::MAX, explicit MIR structural validation in both release
    // and debug builds, and verified-function contract verification.
    let tier1_limits = AdmissionLimits::MAX;
    for entry in &archive.entries {
        if entry.path == TIE_MANIFEST_ENTRY_NAME {
            continue;
        }
        let safe_entry_path = sanitize_for_diagnostic(&entry.path);
        let bow_src = std::str::from_utf8(&entry.data).map_err(|_| {
            format!("{label}: bundled Bowfin source '{safe_entry_path}' is not valid UTF-8")
        })?;
        let executable = prepare_execution(bow_src, tier1_limits).map_err(|err| {
            format!(
                "{label}: bundled Bowfin source '{safe_entry_path}' failed Tier-1 static check: {}",
                render_tie_bounded_admission_error(&err)
            )
        })?;
        for mir_fn in executable.mir().functions() {
            mir_fn.validate_bounded().map_err(|plan_err| {
                let reason = match plan_err {
                    crate::hir::resources::PlanError::Integrity(msg)
                    | crate::hir::resources::PlanError::Limit(msg)
                    | crate::hir::resources::PlanError::Host(msg) => msg,
                };
                format!(
                    "{label}: bundled Bowfin source '{safe_entry_path}' failed Tier-1 MIR validation: {}",
                    sanitize_for_diagnostic(reason)
                )
            })?;
        }
        let report = crate::verify::verify_report(executable.program());
        if !report.diagnostics.is_empty() {
            let mut rendered = String::new();
            for (idx, diag) in report.diagnostics.iter().enumerate() {
                if idx > 0 {
                    rendered.push_str("; ");
                }
                rendered.push_str(&format!(
                    "{} at {}:{}",
                    sanitize_for_diagnostic(&diag.message),
                    diag.span.line,
                    diag.span.column
                ));
            }
            return Err(format!(
                "{label}: bundled Bowfin source '{safe_entry_path}' failed Tier-1 contract verification: {rendered}"
            ));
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
    let label = sanitize_path_for_diagnostic(path);
    require_tie_file_extension(path, "bowfin tie verify")?;
    let bytes = read_bounded_regular_file(path, MAX_TIE_ARCHIVE_BYTES, "bowfin tie verify")?;
    verify_board_tie_bytes(&bytes, &label)
}

/// Recursively collect all regular files inside root_dir without following symlinks,
/// rejecting dot-prefixed files and hidden subdirectories prior to recursion,
/// enforcing [validate_board_tie_entry_path] on every relative path, and mapping
/// each entry to forward-slash notation prefixed by optional_prefix.
fn collect_directory_entries_recursive(
    root_dir: &Path,
    current_dir: &Path,
    optional_prefix: Option<&str>,
    collected: &mut BTreeMap<String, Vec<u8>>,
    label: &str,
) -> Result<(), String> {
    let safe_label = sanitize_for_diagnostic(label);
    let safe_current = sanitize_path_for_diagnostic(current_dir);
    let dir_meta = fs::symlink_metadata(current_dir).map_err(|err| {
        format!(
            "{safe_label}: could not inspect '{safe_current}': {}",
            sanitize_io_error(&err)
        )
    })?;
    if dir_meta.file_type().is_symlink() {
        return Err(format!(
            "{safe_label}: symlink directory '{safe_current}' is forbidden when packaging a Board Tie"
        ));
    }
    if !dir_meta.is_dir() {
        return Err(format!("{safe_label}: '{safe_current}' is not a directory"));
    }

    let mut children: Vec<PathBuf> = Vec::new();
    let read_dir = fs::read_dir(current_dir).map_err(|err| {
        format!(
            "{safe_label}: could not read directory '{safe_current}': {}",
            sanitize_io_error(&err)
        )
    })?;
    for item in read_dir {
        let entry = item.map_err(|err| {
            format!(
                "{safe_label}: directory iteration error in '{safe_current}': {}",
                sanitize_io_error(&err)
            )
        })?;
        children.push(entry.path());
    }
    children.sort();

    for child_path in children {
        let safe_child = sanitize_path_for_diagnostic(&child_path);
        let meta = fs::symlink_metadata(&child_path).map_err(|err| {
            format!(
                "{safe_label}: could not inspect '{safe_child}': {}",
                sanitize_io_error(&err)
            )
        })?;
        if meta.file_type().is_symlink() {
            return Err(format!(
                "{safe_label}: symlink '{safe_child}' is forbidden inside a Board Tie source directory"
            ));
        }

        let child_name_os = child_path.file_name().ok_or_else(|| {
            format!("{safe_label}: missing filename component for '{safe_child}'")
        })?;
        let child_name = child_name_os.to_str().ok_or_else(|| {
            format!(
                "{safe_label}: non-UTF-8 filename '{safe_child}' cannot be packaged into a .tie archive"
            )
        })?;
        if child_name.starts_with('.') {
            return Err(format!(
                "{safe_label}: hidden or dot-prefixed entry '{}' ('{safe_child}') is forbidden inside a Board Tie source directory",
                sanitize_for_diagnostic(child_name)
            ));
        }

        if meta.is_dir() {
            collect_directory_entries_recursive(
                root_dir,
                &child_path,
                optional_prefix,
                collected,
                &safe_label,
            )?;
            continue;
        }
        if !meta.is_file() {
            return Err(format!(
                "{safe_label}: special non-regular file '{safe_child}' is forbidden inside a Board Tie source directory"
            ));
        }

        let rel = child_path.strip_prefix(root_dir).map_err(|_| {
            format!("{safe_label}: failed to compute relative path for '{safe_child}'")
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
                            "{safe_label}: non-UTF-8 filename '{safe_child}' cannot be packaged into a .tie archive"
                        )
                    })?;
                    rel_parts.push(seg_str.to_owned());
                }
                _ => {
                    return Err(format!(
                        "{safe_label}: unsupported relative path component in '{safe_child}'"
                    ));
                }
            }
        }
        let archive_path = rel_parts.join("/");
        validate_board_tie_entry_path(&archive_path, &safe_label)?;

        if collected.len() >= MAX_TIE_ENTRIES {
            return Err(format!(
                "{safe_label}: Board Tie source exceeds maximum of {MAX_TIE_ENTRIES} files"
            ));
        }
        let payload = read_bounded_regular_file(&child_path, MAX_TIE_ENTRY_BYTES, &safe_label)?;
        if collected.contains_key(&archive_path) {
            return Err(format!(
                "{safe_label}: duplicate packaged archive path '{}' between board and chip layers",
                sanitize_for_diagnostic(&archive_path)
            ));
        }
        collected.insert(archive_path, payload);
    }

    Ok(())
}

/// Write bytes atomically to a [ValidatedOutputPath] via an exclusive sibling
/// temporary file flushed with sync_all before fs::rename so interrupted or
/// failing runs never leave partial .tie artifacts or overwrite non-regular
/// destination files on disk.
fn write_tie_file_atomically(
    output_path: &ValidatedOutputPath,
    bytes: &[u8],
) -> Result<(), String> {
    let label = "bowfin tie pack";
    output_path.ensure_regular_destination_allowed(label)?;
    let dest = output_path.as_path();
    let parent = match dest.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    let file_name = dest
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
                        "{label}: failed to write temporary archive '{}': {}",
                        sanitize_path_for_diagnostic(&candidate),
                        sanitize_io_error(&err)
                    ));
                }
                staged_path = Some(candidate);
                break;
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => {
                return Err(format!(
                    "{label}: failed to create output in '{}': {}",
                    sanitize_path_for_diagnostic(parent),
                    sanitize_io_error(&err)
                ));
            }
        }
    }

    let Some(temp_path) = staged_path else {
        return Err(format!(
            "{label}: exhausted temporary file creation attempts in '{}'",
            sanitize_path_for_diagnostic(parent)
        ));
    };

    if let Err(guard_err) = output_path.ensure_regular_destination_allowed(label) {
        let _ = fs::remove_file(&temp_path);
        return Err(guard_err);
    }

    if let Err(err) = fs::rename(&temp_path, dest) {
        let _ = fs::remove_file(&temp_path);
        return Err(format!(
            "{label}: failed to commit '{output_path}': {}",
            sanitize_io_error(&err)
        ));
    }
    Ok(())
}

/// Normalize an existing or partially non-existent filesystem path against
/// std::env::current_dir(), collapsing '.' and '..' components while resolving
/// symlinks along the deepest existing ancestor prefix so trailing non-existent
/// subdirectory and filename segments remain intact for containment checks.
fn normalize_path_from_deepest_existing_ancestor(path: &Path) -> PathBuf {
    use std::path::Component;

    if path.as_os_str().is_empty() {
        return PathBuf::new();
    }
    if let Ok(canon) = fs::canonicalize(path) {
        return canon;
    }

    let joined = if path.is_absolute() {
        path.to_path_buf()
    } else if let Ok(cwd) = std::env::current_dir() {
        cwd.join(path)
    } else {
        path.to_path_buf()
    };

    if let Ok(canon) = fs::canonicalize(&joined) {
        return canon;
    }

    let mut acc = PathBuf::new();
    for comp in joined.components() {
        match comp {
            Component::Prefix(pre) => acc.push(pre.as_os_str()),
            Component::RootDir => {
                acc.push(Component::RootDir.as_os_str());
                if let Ok(canon) = fs::canonicalize(&acc) {
                    acc = canon;
                }
            }
            Component::CurDir => {}
            Component::ParentDir => {
                if let Ok(canon) = fs::canonicalize(&acc) {
                    acc = canon;
                }
                match acc.components().next_back() {
                    Some(Component::Normal(_)) => {
                        acc.pop();
                        if !acc.as_os_str().is_empty() {
                            if let Ok(canon) = fs::canonicalize(&acc) {
                                acc = canon;
                            }
                        }
                    }
                    Some(Component::RootDir) | Some(Component::Prefix(_)) => {}
                    None | Some(Component::ParentDir) | Some(Component::CurDir) => {
                        acc.push(Component::ParentDir.as_os_str());
                    }
                }
            }
            Component::Normal(seg) => {
                acc.push(seg);
                if let Ok(canon) = fs::canonicalize(&acc) {
                    acc = canon;
                }
            }
        }
    }
    acc
}

/// Return true if dir_a and dir_b overlap as ancestor and descendant in either
/// direction under deepest-existing-ancestor normalization.
fn source_directories_overlap(dir_a: &Path, dir_b: &Path) -> bool {
    let norm_a = normalize_path_from_deepest_existing_ancestor(dir_a);
    let norm_b = normalize_path_from_deepest_existing_ancestor(dir_b);
    if norm_a.as_os_str().is_empty() || norm_b.as_os_str().is_empty() {
        return false;
    }
    norm_a.starts_with(&norm_b) || norm_b.starts_with(&norm_a)
}

/// Return true if candidate_output resolves to or inside dir_path, including
/// when intermediate subdirectories of candidate_output do not yet exist on disk.
fn output_resides_inside_source_dir(candidate_output: &Path, dir_path: &Path) -> bool {
    if paths_collide_normalized(candidate_output, dir_path) {
        return true;
    }
    let norm_out = normalize_path_from_deepest_existing_ancestor(candidate_output);
    let norm_dir = normalize_path_from_deepest_existing_ancestor(dir_path);
    if norm_out.as_os_str().is_empty() || norm_dir.as_os_str().is_empty() {
        return false;
    }
    norm_out.starts_with(&norm_dir)
}

/// Package a board authoring directory (and optional shared --chip-dir directory
/// placed under chip/<relative_path>) into a deterministic STORED ZIP .tie
/// archive, enforcing bidirectional source-directory disjointness, deepest-ancestor
/// output containment, and the closed entry allowlist while self-verifying full
/// Tier-1 compliance in memory before atomically writing output_path.
pub fn pack_board_tie_directory(
    board_dir: &Path,
    chip_dir: Option<&Path>,
    output_path: &Path,
) -> Result<VerifiedBoardTie, String> {
    let label = "bowfin tie pack";
    let validated_output = ValidatedOutputPath::new(output_path, label)?;
    require_tie_file_extension(validated_output.as_path(), label)?;

    let safe_out = sanitize_path_for_diagnostic(output_path);
    let safe_board = sanitize_path_for_diagnostic(board_dir);

    if output_resides_inside_source_dir(output_path, board_dir) {
        return Err(format!(
            "{label}: output path '{safe_out}' must not collide with or reside inside board source directory '{safe_board}'"
        ));
    }
    if let Some(c_dir) = chip_dir {
        let safe_chip = sanitize_path_for_diagnostic(c_dir);
        if paths_collide_normalized(board_dir, c_dir) {
            return Err(format!(
                "{label}: --chip-dir '{safe_chip}' collides with board source directory '{safe_board}'"
            ));
        }
        if source_directories_overlap(board_dir, c_dir) {
            return Err(format!(
                "{label}: --chip-dir '{safe_chip}' and board source directory '{safe_board}' must not overlap or nest inside one another"
            ));
        }
        if output_resides_inside_source_dir(output_path, c_dir) {
            return Err(format!(
                "{label}: output path '{safe_out}' must not collide with or reside inside --chip-dir '{safe_chip}'"
            ));
        }
    }

    let mut collected: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    collect_directory_entries_recursive(board_dir, board_dir, None, &mut collected, label)?;
    if !collected.contains_key(TIE_MANIFEST_ENTRY_NAME) {
        return Err(format!(
            "{label}: board source directory '{safe_board}' is missing required '{TIE_MANIFEST_ENTRY_NAME}'"
        ));
    }

    if let Some(c_dir) = chip_dir {
        let safe_chip = sanitize_path_for_diagnostic(c_dir);
        let mut chip_entries: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        collect_directory_entries_recursive(c_dir, c_dir, Some("chip"), &mut chip_entries, label)?;
        if chip_entries.is_empty() {
            return Err(format!(
                "{label}: --chip-dir '{safe_chip}' contains zero regular files"
            ));
        }
        for (k, v) in chip_entries {
            if collected.contains_key(&k) {
                return Err(format!(
                    "{label}: archive path collision on '{}' between board directory and --chip-dir",
                    sanitize_for_diagnostic(&k)
                ));
            }
            collected.insert(k, v);
        }
    }

    let raw_entries: Vec<(String, Vec<u8>)> = collected.into_iter().collect();
    let zip_bytes = encode_deterministic_stored_zip(&raw_entries, label)?;
    let verified = verify_board_tie_bytes(&zip_bytes, &safe_out)?;
    write_tie_file_atomically(&validated_output, &zip_bytes)?;
    Ok(verified)
}

/// Load and validate a .toml Bowfin project manifest from manifest_path, resolving
/// project-contained source paths and (when \[target\].tie is present) enforcing:
/// 0. Exact lowercase .toml file extension ([require_toml_manifest_extension])
///    before touching the filesystem.
/// 1. Explicit trusted = true authorization in \[target\].
/// 2. Pre-parse NIST FIPS 202 SHA3-256 verification of the raw .tie bytes against
///    \[target\].sha3_256 BEFORE parsing any ZIP header or entry.
/// 3. Full Tier-1 in-memory .tie archive, CRC-32, closed entry allowlist, schema,
///    memory-map, and bundled .bow bounded frontend + release/debug MIR + contract
///    verification.
/// 4. Exact target triple match between project \[target\].triple and tie.toml \[tie\].triple.
pub fn load_and_verify_bowfin_project(manifest_path: &Path) -> Result<LoadedBowfinProject, String> {
    let label = sanitize_path_for_diagnostic(manifest_path);
    require_toml_manifest_extension(manifest_path, &label)?;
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
            "{label}: could not resolve project root '{}': {}",
            sanitize_path_for_diagnostic(&project_root),
            sanitize_io_error(&err)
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
            let safe_tie_rel = sanitize_for_diagnostic(&binding.tie_path);
            if !binding.trusted {
                return Err(format!(
                    "{label}: Board Tie '{safe_tie_rel}' requires explicit 'trusted = true' authorization"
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
                    "{label}: Board Tie SHA3-256 digest mismatch for '{safe_tie_rel}': bowfin.toml expected {}, computed {}",
                    format_sha3_256_hex(&binding.sha3_256),
                    format_sha3_256_hex(&actual_digest)
                ));
            }

            let tie_label = sanitize_path_for_diagnostic(&resolved_tie_path);
            let verified = verify_board_tie_bytes(&raw_tie_bytes, &tie_label)?;
            if verified.manifest.triple != target_spec.triple {
                return Err(format!(
                    "{label}: target triple mismatch: bowfin.toml [target].triple is '{}', but Board Tie '{safe_tie_rel}' targets '{}'",
                    target_spec.triple.triple(),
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

    use super::zip::encode_deterministic_stored_zip;
    use super::{
        load_and_verify_bowfin_project, pack_board_tie_directory, validate_board_tie_entry_path,
        verify_board_tie_bytes, verify_board_tie_file, BowfinManifest, TieManifest,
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

    const VALID_TIE_TOML: &str = "\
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

        fs::write(board_dir.join("tie.toml"), VALID_TIE_TOML).unwrap();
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
        fs::write(bad_board_dir.join("tie.toml"), VALID_TIE_TOML).unwrap();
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
            VALID_TIE_TOML.replace("schema = 1", "schema = 2"),
            VALID_TIE_TOML.replace("uf2_family = 0x55114460", "uf2_family = 0"),
            VALID_TIE_TOML.replace("flash_origin = 0x00004000", "flash_origin = 0x00004080"),
            VALID_TIE_TOML.replace("max_flash_bytes = 262144", "max_flash_bytes = 600000"),
            VALID_TIE_TOML.replace("max_flash_bytes = 262144", "max_flash_bytes = 32"),
            VALID_TIE_TOML.replace("max_sram_bytes = 32768", "max_sram_bytes = 300000"),
            VALID_TIE_TOML.replace("thumbv7em-none-eabihf", "x86_64-unknown-linux-gnu"),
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

    // F-266-01 regression: bundled .bow files inside a .tie archive must run
    // mir::lower and verify::verify_report so a refuted verified-function
    // contract is rejected by pack_board_tie_directory (writing zero output),
    // verify_board_tie_file / verify_board_tie_bytes, and load_and_verify_bowfin_project
    // while a valid proven verified-function contract succeeds.
    #[test]
    fn f266_01_bundled_bow_refuted_verified_contract_fails_pack_verify_and_project_load() {
        let scratch = TieScratch::new("f266-01-bundled-contracts");

        let refuted_bow = "\
// Bundled board module with a refuted verified contract (missing step <= ch.level).\n\
type Duty = range 0..100;\n\
record Channel { level: Duty }\n\
verified function broken_dim(ch: &mut Channel, step: Duty)\n\
    requires step <= 100\n\
    ensures ch.level == old(ch.level) - step\n\
{\n\
    ch.level -= step;\n\
}\n\
fn status_led() -> Duty {\n\
    return 13;\n\
}\n";

        let sound_bow = "\
// Bundled board module with a sound verified contract.\n\
type Duty = range 0..100;\n\
record Channel { level: Duty }\n\
verified function safe_dim(ch: &mut Channel, step: Duty)\n\
    requires step <= ch.level\n\
    ensures ch.level == old(ch.level) - step\n\
{\n\
    ch.level -= step;\n\
}\n\
fn status_led() -> Duty {\n\
    return 13;\n\
}\n";

        // 1. Positive control: a bundled .bow with a proven verified function passes pack & verify.
        let sound_dir = scratch.0.join("sound_board");
        fs::create_dir_all(&sound_dir).unwrap();
        fs::write(sound_dir.join("tie.toml"), VALID_TIE_TOML).unwrap();
        fs::write(sound_dir.join("board.bow"), sound_bow).unwrap();
        let sound_tie = scratch.0.join("sound.tie");
        pack_board_tie_directory(&sound_dir, None, &sound_tie).unwrap();
        verify_board_tie_file(&sound_tie).unwrap();

        // 2. pack_board_tie_directory rejects refuted verified contract and writes zero output.
        let refuted_dir = scratch.0.join("refuted_board");
        fs::create_dir_all(&refuted_dir).unwrap();
        fs::write(refuted_dir.join("tie.toml"), VALID_TIE_TOML).unwrap();
        fs::write(refuted_dir.join("board.bow"), refuted_bow).unwrap();
        let unpacked_out = scratch.0.join("refuted_pack_out.tie");
        let pack_err = pack_board_tie_directory(&refuted_dir, None, &unpacked_out).unwrap_err();
        assert!(
            pack_err.contains("failed Tier-1 contract verification") && !pack_err.contains('\x60'),
            "{pack_err}"
        );
        assert!(!unpacked_out.exists(), "failed pack must write zero output");

        // 3. Hand-encode a canonical STORED ZIP .tie carrying the refuted .bow source;
        //    verify_board_tie_bytes, verify_board_tie_file, and load_and_verify_bowfin_project
        //    (even with trusted = true and matching sha3_256) must all fail closed.
        let forged_bytes = encode_deterministic_stored_zip(
            &[
                ("tie.toml".to_owned(), VALID_TIE_TOML.as_bytes().to_vec()),
                ("board.bow".to_owned(), refuted_bow.as_bytes().to_vec()),
            ],
            "forged.tie",
        )
        .unwrap();
        let mem_err = verify_board_tie_bytes(&forged_bytes, "forged.tie").unwrap_err();
        assert!(
            mem_err.contains("failed Tier-1 contract verification") && !mem_err.contains('\x60'),
            "{mem_err}"
        );

        let proj_dir = scratch.0.join("proj");
        fs::create_dir_all(proj_dir.join("src")).unwrap();
        fs::create_dir_all(proj_dir.join("boards")).unwrap();
        let forged_tie_path = proj_dir.join("boards").join("forged.tie");
        fs::write(&forged_tie_path, &forged_bytes).unwrap();
        let file_err = verify_board_tie_file(&forged_tie_path).unwrap_err();
        assert!(file_err.contains("failed Tier-1 contract verification"));

        fs::write(
            proj_dir.join("src").join("main.bow"),
            "// Project entry.\ntype Code = range 0..10;\nfn main() -> Code { return 1; }\n",
        )
        .unwrap();
        let forged_sha3 = sha3_256_hex(&forged_bytes);
        let manifest_path = proj_dir.join("bowfin.toml");
        fs::write(
            &manifest_path,
            format!(
                "[project]\nname = \"app\"\nversion = \"0.1.0\"\nentry = \"src/main.bow\"\n\
                 [target]\ntriple = \"thumbv7em-none-eabihf\"\ntie = \"boards/forged.tie\"\n\
                 sha3_256 = \"{forged_sha3}\"\ntrusted = true\n"
            ),
        )
        .unwrap();
        let proj_err = load_and_verify_bowfin_project(&manifest_path).unwrap_err();
        assert!(
            proj_err.contains("failed Tier-1 contract verification") && !proj_err.contains('\x60'),
            "{proj_err}"
        );
    }

    // F-266-02 regression: enforce a strict closed archive entry allowlist in both
    // pack_board_tie_directory and verify_board_tie_bytes, rejecting dotfiles and
    // hidden directories (.DS_Store, .swp, .board.bow.swp, .hidden/), nested
    // tie.toml files at any depth (case-insensitively), and non-.bow binaries/files
    // (.exe, .bin, .sh, uppercase .BOW).
    #[test]
    fn f266_02_closed_tie_entry_allowlist_rejects_dotfiles_binaries_and_nested_tie_toml() {
        let scratch = TieScratch::new("f266-02-closed-allowlist");

        // Unit check validate_board_tie_entry_path directly.
        for allowed in [
            "tie.toml",
            "board.bow",
            "chip/clock.bow",
            "chip/sub/gpio.bow",
        ] {
            validate_board_tie_entry_path(allowed, "allow.tie")
                .unwrap_or_else(|e| panic!("expected '{allowed}' to be allowed: {e}"));
        }
        for forbidden in [
            ".DS_Store",
            "chip/.DS_Store",
            ".swp",
            ".board.bow.swp",
            "board.bow.swp",
            ".bow",
            ".hidden/clock.bow",
            "chip/.hidden/clock.bow",
            "payload.exe",
            "firmware.bin",
            "chip/blob.bin",
            "script.sh",
            "README.txt",
            "Board.BOW",
            "TIE.TOML",
            "Tie.toml",
            "sub/tie.toml",
            "sub/TIE.TOML",
            "chip/tie.toml",
            "chip/sub/Tie.Toml",
        ] {
            let err = validate_board_tie_entry_path(forbidden, "deny.tie")
                .expect_err(&format!("expected '{forbidden}' to be rejected"));
            assert!(!err.contains('\x60'), "{err}");
            assert!(!err.chars().any(char::is_control), "{err:?}");

            // Also verify verify_board_tie_bytes rejects forged archives containing each forbidden path.
            let entries = if forbidden.eq_ignore_ascii_case("tie.toml") {
                vec![(forbidden.to_owned(), VALID_TIE_TOML.as_bytes().to_vec())]
            } else {
                vec![
                    ("tie.toml".to_owned(), VALID_TIE_TOML.as_bytes().to_vec()),
                    (forbidden.to_owned(), b"MZ\x90\x00binary_or_junk".to_vec()),
                ]
            };
            let forged_zip = encode_deterministic_stored_zip(&entries, "forged.tie").unwrap();
            let ver_err = verify_board_tie_bytes(&forged_zip, "forged.tie")
                .expect_err(&format!("verify_board_tie_bytes must reject '{forbidden}'"));
            assert!(!ver_err.contains('\x60'), "{ver_err}");
        }

        // Verify pack_board_tie_directory rejects each filesystem pollution case without writing output.
        let pollution_cases: &[(&str, &[u8])] = &[
            (".DS_Store", b"\x00\x00\x00\x01Bud1"),
            (".board.bow.swp", b"b0VIM 9.0\x00"),
            (".swp", b"swap"),
            ("payload.exe", b"MZ\x90\x00\x03\x00"),
            ("blob.bin", b"\x7fELF\x01\x01\x01"),
            ("sub/tie.toml", b"NOT EVEN VALID TOML @@@"),
            ("sub/TIE.TOML", VALID_TIE_TOML.as_bytes()),
            (
                ".hidden_dir/helper.bow",
                b"// hidden\ntype A = range 0..1;\n",
            ),
        ];
        for (idx, (rel_path, payload)) in pollution_cases.iter().enumerate() {
            let dir = scratch.0.join(format!("polluted_{idx}"));
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("tie.toml"), VALID_TIE_TOML).unwrap();
            fs::write(
                dir.join("board.bow"),
                "// Valid board file.\ntype Pin = range 0..1;\nfn p() -> Pin { return 0; }\n",
            )
            .unwrap();
            let target = dir.join(rel_path);
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).unwrap();
            }
            fs::write(&target, payload).unwrap();

            let out_tie = scratch.0.join(format!("polluted_{idx}.tie"));
            let err = pack_board_tie_directory(&dir, None, &out_tie)
                .expect_err(&format!("pack must reject '{rel_path}'"));
            assert!(!err.contains('\x60'), "{err}");
            assert!(
                !out_tie.exists(),
                "failed pack for '{rel_path}' must write zero output"
            );
        }

        // Empty hidden directory inside board_dir (such as an empty .cache directory) also fails closed.
        let empty_dotdir_board = scratch.0.join("empty_dotdir_board");
        fs::create_dir_all(empty_dotdir_board.join(".cache")).unwrap();
        fs::write(empty_dotdir_board.join("tie.toml"), VALID_TIE_TOML).unwrap();
        let dotdir_out = scratch.0.join("dotdir.tie");
        assert!(pack_board_tie_directory(&empty_dotdir_board, None, &dotdir_out).is_err());
        assert!(!dotdir_out.exists());
    }

    // F-266-04 regression: TieManifest::parse rejects uf2_family whenever
    // flash_size < 256 or max_flash_bytes < 256, while accepting non-UF2 (SWD)
    // manifests with flash_size < 256 (provided flash_size >= 68).
    #[test]
    fn f266_04_tie_manifest_rejects_uf2_family_with_sub_256_flash_size_or_budget() {
        // 1. UF2 manifest with flash_size = 192 (< 256) fails closed.
        let sub_256_uf2 = "\
[tie]\n\
schema = 1\n\
name = \"tiny-uf2\"\n\
version = \"0.1.0\"\n\
triple = \"thumbv7em-none-eabihf\"\n\
chip = \"atsamd51\"\n\
[memory]\n\
flash_origin = 0x00004000\n\
flash_size = 192\n\
sram_origin = 0x20000000\n\
sram_size = 32768\n\
uf2_family = 0x55114460\n";
        let err = TieManifest::parse(sub_256_uf2, "tiny_uf2.toml").unwrap_err();
        assert!(
            err.contains("256 bytes") && err.contains("flash_size") && !err.contains('\x60'),
            "{err}"
        );

        // 2. UF2 manifest with flash_size = 507904 (>= 256) but max_flash_bytes = 128 (< 256) fails closed.
        let sub_256_uf2_budget =
            VALID_TIE_TOML.replace("max_flash_bytes = 262144", "max_flash_bytes = 128");
        let budget_err = TieManifest::parse(&sub_256_uf2_budget, "budget_uf2.toml").unwrap_err();
        assert!(
            budget_err.contains("256 bytes")
                && budget_err.contains("max_flash_bytes")
                && !budget_err.contains('\x60'),
            "{budget_err}"
        );

        // 3. Non-UF2 SWD manifest (uf2_family omitted) with flash_size = 192 and max_flash_bytes = 128 succeeds.
        let swd_small = "\
[tie]\n\
schema = 1\n\
name = \"swd-probe\"\n\
version = \"0.1.0\"\n\
triple = \"thumbv7em-none-eabihf\"\n\
chip = \"stm32f405\"\n\
[memory]\n\
flash_origin = 0x08000000\n\
flash_size = 192\n\
sram_origin = 0x20000000\n\
sram_size = 32768\n\
max_flash_bytes = 128\n";
        let parsed_swd = TieManifest::parse(swd_small, "swd.toml").unwrap();
        assert_eq!(parsed_swd.memory.uf2_family, None);
        assert_eq!(parsed_swd.memory.memory_map.flash_size, 192);
        assert_eq!(parsed_swd.memory.max_flash_bytes, Some(128));
    }

    // F-266-05 regression: untrusted tie.toml and bowfin.toml manifests containing
    // escaped or raw C0/DEL/C1 control sequences (\u001b, \u0007, \u0000, \b, \r,
    // \n, \u009b) never emit raw control characters in TieManifest::parse,
    // BowfinManifest::parse, or verify_board_tie_bytes diagnostics.
    #[test]
    fn f266_05_manifest_diagnostics_never_leak_raw_control_or_ansi_escape_bytes() {
        let evil_tie_manifests = [
            VALID_TIE_TOML.replace(
                "feather-m4-can",
                "\\u001b[31mSPOOFED_TERMINAL_OUTPUT\\u0007",
            ),
            VALID_TIE_TOML.replace("0.1.0", "0.1.0\\rSPOOF"),
            VALID_TIE_TOML.replace("thumbv7em-none-eabihf", "\\u001b[2J\\u0000"),
            VALID_TIE_TOML.replace("atsame51j19a", "chip\\b\\u009b31m"),
        ];

        for evil_toml in &evil_tie_manifests {
            let err = TieManifest::parse(evil_toml, "evil.tie::tie.toml").unwrap_err();
            assert!(
                !err.chars().any(char::is_control),
                "TieManifest diagnostic leaked control byte: {err:?}"
            );
            assert!(!err.contains('\x60'), "{err}");

            let zip_bytes = encode_deterministic_stored_zip(
                &[("tie.toml".to_owned(), evil_toml.as_bytes().to_vec())],
                "evil.tie",
            )
            .unwrap();
            let zip_err = verify_board_tie_bytes(&zip_bytes, "evil.tie").unwrap_err();
            assert!(
                !zip_err.chars().any(char::is_control),
                "verify_board_tie_bytes leaked control byte: {zip_err:?}"
            );
            assert!(!zip_err.contains('\x60'), "{zip_err}");
        }

        let evil_bowfin = "\
[project]\n\
name = \"\\u001b[31mSPOOF\\u0007\"\n\
version = \"0.1.0\"\n\
entry = \"src/main.bow\"\n";
        let bf_err = BowfinManifest::parse(evil_bowfin, "bowfin.toml").unwrap_err();
        assert!(
            !bf_err.chars().any(char::is_control),
            "BowfinManifest diagnostic leaked control byte: {bf_err:?}"
        );
        assert!(!bf_err.contains('\x60'), "{bf_err}");
    }

    // Issue #267 regression: verify pack_board_tie_directory output destination,
    // validate_board_tie_entry_path, and BowfinManifest / TieManifest parsers
    // enforce ValidatedOutputPath and ADVERSARIAL_OUTPUT_PATH_MATRIX fail-closed
    // without creating partial .tie files or sibling .bowfin-tmp-* staging files.
    #[test]
    fn issue_267_tie_pack_and_entry_allowlist_enforce_shared_adversarial_path_matrix() {
        use crate::output_path::ADVERSARIAL_OUTPUT_PATH_MATRIX;

        let scratch = TieScratch::new("issue267-tie-matrix");
        let valid_bow = "// minimal board module\ntype Pin = range 0..31;\nfunction board_led() -> Pin { return 13; }\n";
        let board_dir = scratch.0.join("valid_board");
        fs::create_dir_all(&board_dir).unwrap();
        fs::write(board_dir.join("tie.toml"), VALID_TIE_TOML).unwrap();
        fs::write(board_dir.join("board.bow"), valid_bow).unwrap();

        let clean_out_dir = scratch.0.join("clean_out");
        fs::create_dir_all(&clean_out_dir).unwrap();

        // 1. Every row in ADVERSARIAL_OUTPUT_PATH_MATRIX is rejected by
        //    pack_board_tie_directory via ValidatedOutputPath before reading or
        //    staging any temporary files, leaving clean_out_dir completely empty.
        for case in ADVERSARIAL_OUTPUT_PATH_MATRIX {
            let bad_dest = case.candidate_under(&clean_out_dir);
            let err = pack_board_tie_directory(&board_dir, None, &bad_dest).expect_err(case.id);
            assert!(
                err.contains(case.expected_reason_substring),
                "case '{}' ('{:?}'): expected '{}' in '{err}'",
                case.id,
                case.rel_path,
                case.expected_reason_substring
            );
            assert!(!err.chars().any(char::is_control), "{err:?}");
            assert!(!err.as_bytes().contains(&0x60), "{err}");
            assert!(
                fs::read_dir(&clean_out_dir).unwrap().next().is_none(),
                "case '{}' left unexpected files or temp staging artifacts in clean_out_dir",
                case.id
            );
        }

        // 2. Existing directory destination fails closed with zero temp files.
        let existing_dir_tie = scratch.0.join("dir_named.tie");
        fs::create_dir_all(&existing_dir_tie).unwrap();
        let dir_err = pack_board_tie_directory(&board_dir, None, &existing_dir_tie).unwrap_err();
        assert!(dir_err.contains("existing directory"), "{dir_err}");

        // 3. Every row in ADVERSARIAL_OUTPUT_PATH_MATRIX is rejected as a .tie
        //    archive entry path (both raw and .bow-suffixed).
        for case in ADVERSARIAL_OUTPUT_PATH_MATRIX {
            let trimmed_tail = case.rel_path.trim_end_matches([' ', '.']);
            let tail_pad = &case.rel_path[trimmed_tail.len()..];
            let bow_variant = format!("{trimmed_tail}.bow{tail_pad}");
            for candidate in [case.rel_path.to_owned(), bow_variant] {
                let err =
                    validate_board_tie_entry_path(&candidate, "entry-matrix").expect_err(case.id);
                assert!(!err.chars().any(char::is_control), "{err:?}");
                assert!(!err.as_bytes().contains(&0x60), "{err}");
            }
        }

        // 4. Reserved DOS device slugs in [project].name, [tie].name, [project].entry,
        //    and [target].tie fail closed during manifest parsing.
        let bad_proj_name =
            "[project]\nname = \"CON\"\nversion = \"0.1.0\"\nentry = \"src/main.bow\"\n";
        let pn_err = BowfinManifest::parse(bad_proj_name, "bowfin.toml").unwrap_err();
        assert!(
            pn_err.contains("Windows reserved device name 'CON'"),
            "{pn_err}"
        );

        let bad_tie_name = VALID_TIE_TOML.replace("feather-m4-can", "aux");
        let tn_err = TieManifest::parse(&bad_tie_name, "tie.toml").unwrap_err();
        assert!(
            tn_err.contains("Windows reserved device name 'AUX'"),
            "{tn_err}"
        );

        // 5. On case-sensitive Unix filesystems, packing a board directory with
        //    case-colliding subdirectories ("Drivers/a.bow" vs "drivers/b.bow")
        //    or a reserved filename ("CON.bow") fails closed with zero output.
        #[cfg(unix)]
        {
            let case_dir_board = scratch.0.join("case_dir_board");
            fs::create_dir_all(case_dir_board.join("Drivers")).unwrap();
            fs::create_dir_all(case_dir_board.join("drivers")).unwrap();
            fs::write(case_dir_board.join("tie.toml"), VALID_TIE_TOML).unwrap();
            fs::write(case_dir_board.join("Drivers/a.bow"), valid_bow).unwrap();
            fs::write(case_dir_board.join("drivers/b.bow"), valid_bow).unwrap();
            let never_case_tie = clean_out_dir.join("never_case.tie");
            let case_err =
                pack_board_tie_directory(&case_dir_board, None, &never_case_tie).unwrap_err();
            assert!(case_err.contains("case-colliding"), "{case_err}");
            assert!(fs::read_dir(&clean_out_dir).unwrap().next().is_none());

            let con_board = scratch.0.join("con_board");
            fs::create_dir_all(&con_board).unwrap();
            fs::write(con_board.join("tie.toml"), VALID_TIE_TOML).unwrap();
            fs::write(con_board.join("CON.bow"), valid_bow).unwrap();
            let never_con_tie = clean_out_dir.join("never_con.tie");
            let con_err = pack_board_tie_directory(&con_board, None, &never_con_tie).unwrap_err();
            assert!(
                con_err.contains("Windows reserved device name 'CON'"),
                "{con_err}"
            );
            assert!(fs::read_dir(&clean_out_dir).unwrap().next().is_none());
        }
    }

    // Issue #278 ([F-273-2]) regression: verify_board_tie_bytes, pack_board_tie_directory,
    // and load_and_verify_bowfin_project enforce AdmissionLimits::MAX across every
        // bundled .bow entry (rejecting oversized identifiers > 256 bytes, parser
    // traversal depth > 32, token count >= 4,096, and source size > 1 MiB) and
    // run MIR structural validation unconditionally in release and debug builds.
    #[test]
    fn issue_278_verify_board_tie_bytes_enforces_bounded_admission_limits_and_mir_validation() {
        use crate::bounded::AdmissionLimits;

        let scratch = TieScratch::new("issue278-bounded-admission");
        let max_limits = AdmissionLimits::MAX;

        // Positive control at exact 256-byte identifier boundary passes pack & verify.
        let ident_256 = "x".repeat(max_limits.identifier_bytes);
        let ok_boundary_bow = format!(
            "// Exact 256-byte identifier boundary control.\nfunction {ident_256}() -> bool {{ return true; }}\n"
        );
        let ok_dir = scratch.0.join("ok_boundary_board");
        fs::create_dir_all(&ok_dir).unwrap();
        fs::write(ok_dir.join("tie.toml"), VALID_TIE_TOML).unwrap();
        fs::write(ok_dir.join("driver.bow"), &ok_boundary_bow).unwrap();
        let ok_tie = scratch.0.join("ok_boundary.tie");
        pack_board_tie_directory(&ok_dir, None, &ok_tie).unwrap();
        verify_board_tie_file(&ok_tie).unwrap();

        // Case 1: 300-byte identifier (> AdmissionLimits::MAX.identifier_bytes = 256).
        let ident_300 = "x".repeat(300);
        let over_ident_bow = format!(
            "// 300-byte function identifier.\nfunction {ident_300}() -> bool {{ return true; }}\n"
        );

        // Case 2: 35-deep unary negation (> AdmissionLimits::MAX.traversal_depth = 32).
        let bangs_35 = "!".repeat(35);
        let over_depth_bow = format!(
            "// 35-deep prefix unary negation.\nfunction f() -> bool {{ return {bangs_35}true; }}\n"
        );

        // Case 3: > 4,096 tokens (> AdmissionLimits::MAX.tokens = 4,096).
        let mut over_tokens_bow = String::from("// Over 4,096 tokens.\nfunction f() -> bool {\n");
        for i in 0..1100 {
            over_tokens_bow.push_str(&format!("    let b_{i} = true;\n"));
        }
        over_tokens_bow.push_str("    return b_0;\n}\n");

        // Case 4: > 1,048,576 source bytes (> AdmissionLimits::MAX.source_bytes, < MAX_TIE_ENTRY_BYTES).
        let comment_pad = "a".repeat(max_limits.source_bytes + 64);
        let over_source_bytes_bow =
            format!("// {comment_pad}\nfunction f() -> bool {{ return true; }}\n");

        let cases: &[(&str, &str, &str)] = &[
            ("over_ident", &over_ident_bow, "identifier bytes"),
            ("over_depth", &over_depth_bow, "parser traversal depth"),
            ("over_tokens", &over_tokens_bow, "token storage"),
            ("over_source_bytes", &over_source_bytes_bow, "source bytes"),
        ];

        for &(tag, bow_payload, expected_limit) in cases {
            let board_dir = scratch.0.join(format!("board_{tag}"));
            fs::create_dir_all(&board_dir).unwrap();
            fs::write(board_dir.join("tie.toml"), VALID_TIE_TOML).unwrap();
            fs::write(board_dir.join("driver.bow"), bow_payload).unwrap();
            let never_tie = scratch.0.join(format!("never_{tag}.tie"));

            let pack_err = pack_board_tie_directory(&board_dir, None, &never_tie).expect_err(tag);
            assert!(
                pack_err.contains("failed Tier-1 static check")
                    && pack_err.contains(expected_limit),
                "{tag}: expected '{expected_limit}' in '{pack_err}'"
            );
            assert!(!pack_err.chars().any(char::is_control), "{pack_err:?}");
            assert!(!pack_err.as_bytes().contains(&0x60), "{pack_err}");
            assert!(
                !never_tie.exists(),
                "{tag}: failed pack must write zero output"
            );

            // Also verify pre-packaged / forged .tie archives fail verify_board_tie_bytes,
            // verify_board_tie_file, and load_and_verify_bowfin_project (with matching SHA3-256).
            let forged_bytes = encode_deterministic_stored_zip(
                &[
                    ("tie.toml".to_owned(), VALID_TIE_TOML.as_bytes().to_vec()),
                    ("driver.bow".to_owned(), bow_payload.as_bytes().to_vec()),
                ],
                "forged_limits.tie",
            )
            .unwrap();
            let mem_err =
                verify_board_tie_bytes(&forged_bytes, "forged_limits.tie").expect_err(tag);
            assert!(
                mem_err.contains("failed Tier-1 static check") && mem_err.contains(expected_limit),
                "{tag}: expected '{expected_limit}' in '{mem_err}'"
            );
            assert!(!mem_err.chars().any(char::is_control), "{mem_err:?}");
            assert!(!mem_err.as_bytes().contains(&0x60), "{mem_err}");

            let proj_dir = scratch.0.join(format!("proj_{tag}"));
            fs::create_dir_all(proj_dir.join("src")).unwrap();
            fs::create_dir_all(proj_dir.join("boards")).unwrap();
            let forged_file = proj_dir.join("boards").join("limits.tie");
            fs::write(&forged_file, &forged_bytes).unwrap();
            assert!(verify_board_tie_file(&forged_file)
                .unwrap_err()
                .contains(expected_limit));

            fs::write(
                proj_dir.join("src").join("main.bow"),
                "// App entry.\ntype Code = range 0..10;\nfunction main() -> Code { return 1; }\n",
            )
            .unwrap();
            let forged_sha = sha3_256_hex(&forged_bytes);
            let manifest_path = proj_dir.join("bowfin.toml");
            fs::write(
                &manifest_path,
                format!(
                    "[project]\nname = \"app\"\nversion = \"0.1.0\"\nentry = \"src/main.bow\"\n\
                     [target]\ntriple = \"thumbv7em-none-eabihf\"\ntie = \"boards/limits.tie\"\n\
                     sha3_256 = \"{forged_sha}\"\ntrusted = true\n"
                ),
            )
            .unwrap();
            let proj_err = load_and_verify_bowfin_project(&manifest_path).expect_err(tag);
            assert!(
                proj_err.contains(expected_limit)
                    && !proj_err.chars().any(char::is_control)
                    && !proj_err.as_bytes().contains(&0x60),
                "{tag}: '{proj_err}'"
            );
        }
    }

    // Issue #279 ([F-273-3]) & Issue #280 ([F-273-4]) unit regressions in compiler/tie/mod.rs:
    // verify filesystem error diagnostics escape all raw ANSI/control bytes (0x1B, C1)
    // and 0x60 backticks across pack_board_tie_directory, verify_board_tie_file, and
    // load_and_verify_bowfin_project, and verify on-disk Unicode case-folding collisions
    // fail closed during pack_board_tie_directory.
    #[test]
    fn issue_279_280_tie_filesystem_diagnostics_sanitize_control_and_backtick_bytes() {
        let scratch = TieScratch::new("issue279-280-fs-sanitize");
        let clean_out = scratch.0.join("out.tie");

        // 1. Backtick-named missing paths, dotfile entries, and non-directory inputs
        //    (valid on both Unix and Windows filesystems) never emit raw 0x60 bytes.
        let missing_bt_dir = scratch.0.join("missing\x60board");
        let miss_err = pack_board_tie_directory(&missing_bt_dir, None, &clean_out).unwrap_err();
        assert!(miss_err.contains("missing\\x60board"), "{miss_err}");
        assert!(!miss_err.chars().any(char::is_control), "{miss_err:?}");
        assert!(!miss_err.as_bytes().contains(&0x60), "{miss_err}");

        let dot_bt_board = scratch.0.join("dot\x60board");
        fs::create_dir_all(&dot_bt_board).unwrap();
        fs::write(dot_bt_board.join("tie.toml"), VALID_TIE_TOML).unwrap();
        fs::write(dot_bt_board.join(".evil\x60dot.bow"), b"// hidden\n").unwrap();
        let dot_err = pack_board_tie_directory(&dot_bt_board, None, &clean_out).unwrap_err();
        assert!(dot_err.contains(".evil\\x60dot.bow"), "{dot_err}");
        assert!(!dot_err.chars().any(char::is_control), "{dot_err:?}");
        assert!(!dot_err.as_bytes().contains(&0x60), "{dot_err}");

        let missing_bt_tie = scratch.0.join("forged\x60bad.tie");
        let ver_miss_err = verify_board_tie_file(&missing_bt_tie).unwrap_err();
        assert!(
            ver_miss_err.contains("forged\\x60bad.tie"),
            "{ver_miss_err}"
        );
        assert!(
            !ver_miss_err.chars().any(char::is_control),
            "{ver_miss_err:?}"
        );
        assert!(!ver_miss_err.as_bytes().contains(&0x60), "{ver_miss_err}");

        let missing_bt_manifest = scratch.0.join("dir\x60bad").join("bowfin.toml");
        let man_miss_err = load_and_verify_bowfin_project(&missing_bt_manifest).unwrap_err();
        assert!(man_miss_err.contains("dir\\x60bad"), "{man_miss_err}");
        assert!(
            !man_miss_err.chars().any(char::is_control),
            "{man_miss_err:?}"
        );
        assert!(!man_miss_err.as_bytes().contains(&0x60), "{man_miss_err}");

        // 2. Unix filesystem checks with literal ANSI escape sequences (0x1B, C1 U+009B)
        //    + 0x60 backticks in symlink/dotfile/project names and on-disk Unicode
        //    case-folding collisions.
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;

            let target_bow = scratch.0.join("outside.bow");
            fs::write(
                &target_bow,
                "// outside\ntype P = range 0..1;\nfunction p() -> P { return 0; }\n",
            )
            .unwrap();

            let ansi_board = scratch.0.join("board_\x1b[31m\x60ansi");
            fs::create_dir_all(&ansi_board).unwrap();
            fs::write(ansi_board.join("tie.toml"), VALID_TIE_TOML).unwrap();
            let evil_sym = ansi_board.join("evil\x1b[31m\x60spoof\u{009b}.bow");
            symlink(&target_bow, &evil_sym).unwrap();

            let sym_err = pack_board_tie_directory(&ansi_board, None, &clean_out).unwrap_err();
            assert!(sym_err.contains("symlink"), "{sym_err}");
            assert!(
                sym_err.contains("\\u{1b}") && sym_err.contains("\\u{9b}"),
                "{sym_err}"
            );
            assert!(sym_err.contains("\\x60"), "{sym_err}");
            assert!(!sym_err.chars().any(char::is_control), "{sym_err:?}");
            assert!(!sym_err.as_bytes().contains(&0x60), "{sym_err}");
            assert!(!clean_out.exists());

            // Project entry resolving through symlink inside an ANSI + backtick directory.
            let ansi_proj = scratch.0.join("proj_\x1b[33m\x60root");
            fs::create_dir_all(ansi_proj.join("src")).unwrap();
            symlink(&target_bow, ansi_proj.join("src").join("main.bow")).unwrap();
            let ansi_manifest = ansi_proj.join("bowfin.toml");
            fs::write(
                &ansi_manifest,
                "[project]\nname = \"app\"\nversion = \"0.1.0\"\nentry = \"src/main.bow\"\n",
            )
            .unwrap();
            let proj_sym_err = load_and_verify_bowfin_project(&ansi_manifest).unwrap_err();
            assert!(
                !proj_sym_err.chars().any(char::is_control),
                "{proj_sym_err:?}"
            );
            assert!(!proj_sym_err.as_bytes().contains(&0x60), "{proj_sym_err}");

            // Issue #280 on-disk case-sensitive Unix pack rejection across all 4 pairs.
            let valid_bow =
                "// valid\ntype Pin = range 0..31;\nfunction p() -> Pin { return 1; }\n";
            let unicode_pairs: &[(&str, &str)] = &[
                ("S.bow", "\u{017f}.bow"),
                ("\u{039c}.bow", "\u{00b5}.bow"),
                ("\u{0391}\u{03a3}_x.bow", "\u{0391}\u{03c3}_x.bow"),
                ("\u{0391}\u{03a3}/a.bow", "\u{0391}\u{03c3}/b.bow"),
            ];
            for (idx, &(f1, f2)) in unicode_pairs.iter().enumerate() {
                let udir = scratch.0.join(format!("unicode_pack_{idx}"));
                fs::create_dir_all(&udir).unwrap();
                fs::write(udir.join("tie.toml"), VALID_TIE_TOML).unwrap();
                let p1 = udir.join(f1);
                let p2 = udir.join(f2);
                if let Some(par) = p1.parent() {
                    fs::create_dir_all(par).unwrap();
                }
                if let Some(par) = p2.parent() {
                    fs::create_dir_all(par).unwrap();
                }
                fs::write(&p1, valid_bow).unwrap();
                fs::write(&p2, valid_bow).unwrap();
                let uout = scratch.0.join(format!("unicode_never_{idx}.tie"));
                let uerr = pack_board_tie_directory(&udir, None, &uout).unwrap_err();
                assert!(uerr.contains("case-colliding"), "{uerr}");
                assert!(!uerr.chars().any(char::is_control), "{uerr:?}");
                assert!(!uerr.as_bytes().contains(&0x60), "{uerr}");
                assert!(!uout.exists());
            }
        }
    }

    // Issue #281 ([F-273-5]) regression: pack_board_tie_directory rejects
    // ancestor/descendant overlap between board_dir and --chip-dir in BOTH
    // directions before traversing files, and rejects output paths under
    // non-existent subdirectories inside board_dir or --chip-dir upfront.
    #[test]
    fn issue_281_pack_board_tie_rejects_bidirectional_chip_dir_nesting_and_nonexistent_output_subdirs(
    ) {
        let scratch = TieScratch::new("issue281-nesting-and-containment");
        let valid_bow =
            "// clock contract\ntype Div = range 1..255;\nfunction div() -> Div { return 1; }\n";

        // 1. --chip-dir nested inside board_dir (board_nested/mcu).
        let board_nested = scratch.0.join("board_nested");
        let chip_inside_board = board_nested.join("mcu");
        fs::create_dir_all(&chip_inside_board).unwrap();
        fs::write(board_nested.join("tie.toml"), VALID_TIE_TOML).unwrap();
        fs::write(chip_inside_board.join("clock.bow"), valid_bow).unwrap();

        let out_nested_1 = scratch.0.join("nested_1.tie");
        let err_1 =
            pack_board_tie_directory(&board_nested, Some(&chip_inside_board), &out_nested_1)
                .unwrap_err();
        assert!(
            err_1.contains("must not overlap or nest inside one another"),
            "{err_1}"
        );
        assert!(!err_1.chars().any(char::is_control), "{err_1:?}");
        assert!(!err_1.as_bytes().contains(&0x60), "{err_1}");
        assert!(!out_nested_1.exists());

        // 2. board_dir nested inside --chip-dir (chip_outer/boards/feather).
        let chip_outer = scratch.0.join("chip_outer");
        let board_inside_chip = chip_outer.join("boards").join("feather");
        fs::create_dir_all(&board_inside_chip).unwrap();
        fs::write(chip_outer.join("clock.bow"), valid_bow).unwrap();
        fs::write(board_inside_chip.join("tie.toml"), VALID_TIE_TOML).unwrap();

        let out_nested_2 = scratch.0.join("nested_2.tie");
        let err_2 = pack_board_tie_directory(&board_inside_chip, Some(&chip_outer), &out_nested_2)
            .unwrap_err();
        assert!(
            err_2.contains("must not overlap or nest inside one another"),
            "{err_2}"
        );
        assert!(!err_2.chars().any(char::is_control), "{err_2:?}");
        assert!(!err_2.as_bytes().contains(&0x60), "{err_2}");
        assert!(!out_nested_2.exists());

        // 3. Output path inside non-existent child directories of board_dir or --chip-dir
        //    fails closed upfront with the containment diagnostic (even when board_dir is
        //    missing tie.toml, proving containment runs before directory traversal!).
        let empty_board = scratch.0.join("empty_board");
        let empty_chip = scratch.0.join("empty_chip");
        fs::create_dir_all(&empty_board).unwrap();
        fs::create_dir_all(&empty_chip).unwrap();

        let out_in_board_sub = empty_board
            .join("nonexistent_sub")
            .join("deep")
            .join("out.tie");
        let err_sub_board =
            pack_board_tie_directory(&empty_board, Some(&empty_chip), &out_in_board_sub)
                .unwrap_err();
        assert!(
            err_sub_board.contains("must not collide with or reside inside board source directory"),
            "{err_sub_board}"
        );
        assert!(
            !err_sub_board.chars().any(char::is_control),
            "{err_sub_board:?}"
        );
        assert!(!err_sub_board.as_bytes().contains(&0x60), "{err_sub_board}");

        let out_in_chip_sub = empty_chip.join("nonexistent_sub").join("out.tie");
        let err_sub_chip =
            pack_board_tie_directory(&empty_board, Some(&empty_chip), &out_in_chip_sub)
                .unwrap_err();
        assert!(
            err_sub_chip.contains("must not collide with or reside inside --chip-dir"),
            "{err_sub_chip}"
        );
        assert!(
            !err_sub_chip.chars().any(char::is_control),
            "{err_sub_chip:?}"
        );
        assert!(!err_sub_chip.as_bytes().contains(&0x60), "{err_sub_chip}");
    }

    // Issue #283 ([OBS-273-1]) regression: require_toml_manifest_extension and
    // load_and_verify_bowfin_project require a lowercase .toml extension with a
    // non-empty stem and no trailing separator, rejecting weird_name.txt,
    // main.bow, uppercase .TOML, bare .toml dotfiles, and trailing slashes while
    // accepting multi-board profile manifests such as feather.toml and matrix.toml.
    #[test]
    fn issue_283_load_and_verify_bowfin_project_requires_toml_extension_and_accepts_profile_manifests(
    ) {
        use super::require_toml_manifest_extension;
        use std::path::Path;

        let scratch = TieScratch::new("issue283-toml-extension");
        let proj_dir = scratch.0.join("multi_board_proj");
        fs::create_dir_all(proj_dir.join("src")).unwrap();
        fs::write(
            proj_dir.join("src").join("main.bow"),
            "// Multi-board entry.\ntype Code = range 0..10;\nfunction main() -> Code { return 7; }\n",
        )
        .unwrap();

        let manifest_body =
            "[project]\nname = \"multi-board\"\nversion = \"0.1.0\"\nentry = \"src/main.bow\"\n";

        // 1. Positive controls: bowfin.toml, feather.toml, and matrix.toml all load cleanly.
        for valid_name in ["bowfin.toml", "feather.toml", "matrix.toml"] {
            require_toml_manifest_extension(Path::new(valid_name), "manifest-check").unwrap();
            let mpath = proj_dir.join(valid_name);
            fs::write(&mpath, manifest_body).unwrap();
            let loaded = load_and_verify_bowfin_project(&mpath).unwrap();
            assert_eq!(loaded.manifest.project.name, "multi-board");
        }

        // 2. Negative controls: even when weird_name.txt contains valid manifest TOML on disk,
        //    load_and_verify_bowfin_project rejects it before reading TOML contents.
        let weird_txt = proj_dir.join("weird_name.txt");
        fs::write(&weird_txt, manifest_body).unwrap();
        for bad_path in [
            weird_txt.as_path(),
            proj_dir.join("src").join("main.bow").as_path(),
            Path::new("weird_name.txt"),
            Path::new("main.bow"),
            Path::new("bowfin.TOML"),
            Path::new("Feather.Toml"),
            Path::new("bowfin.toml.txt"),
            Path::new("bowfin"),
            Path::new(".toml"),
            Path::new("configs/.toml"),
            Path::new("bowfin.toml/"),
            Path::new("bowfin.toml\\"),
            Path::new("evil\x1b[31m\x60manifest.txt"),
        ] {
            let ext_err = require_toml_manifest_extension(bad_path, "manifest-check").unwrap_err();
            assert!(
                ext_err.contains("must use the lowercase .toml extension"),
                "{ext_err}"
            );
            assert!(!ext_err.chars().any(char::is_control), "{ext_err:?}");
            assert!(!ext_err.as_bytes().contains(&0x60), "{ext_err}");

            let load_err = load_and_verify_bowfin_project(bad_path).unwrap_err();
            assert!(
                load_err.contains("must use the lowercase .toml extension"),
                "{load_err}"
            );
            assert!(!load_err.chars().any(char::is_control), "{load_err:?}");
            assert!(!load_err.as_bytes().contains(&0x60), "{load_err}");
        }
    }
}
