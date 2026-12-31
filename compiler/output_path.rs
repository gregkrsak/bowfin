//! Cross-platform output path safety boundary (ValidatedOutputPath) and shared
//! adversarial path matrix (Issue #267).
//!
//! Enforces portable filesystem and archive path hygiene across all host
//! operating systems (Linux, macOS, and Windows — never gated behind
//! target_os = "windows") before invoking external toolchains or staging any
//! temporary sibling files on disk:
//! - Rejects empty paths, non-UTF-8 paths, paths exceeding [MAX_OUTPUT_PATH_BYTES],
//!   paths ending with directory separators or "." / ".." directory components,
//!   Windows drive-relative path syntax (such as C:foo.elf or D:sub\out.exe),
//!   and Windows device or verbatim namespace prefixes (\\.\*, \\?\*, //./*,
//!   //?/*, and \??\*).
//! - Inspects every normal path component across host output paths and .tie
//!   archive entry paths via [validate_portable_path_component]:
//!   1. Rejects NUL bytes (0x00), ASCII C0 control bytes (0x00..=0x1F), ASCII
//!      DEL (0x7F), and Unicode C1 control characters (U+0080..=U+009F).
//!   2. Rejects invalid Windows and FAT filename characters (< > : " / \ | ? *).
//!   3. Rejects trailing ASCII spaces (' ') and trailing ASCII dots ('.') on
//!      every path component.
//!   4. Extracts the component stem prior to the first '.' character, trims any
//!      trailing ASCII spaces or dots from that stem, and rejects ASCII
//!      case-insensitive matches against all 24 reserved Windows DOS device
//!      stems ([WINDOWS_RESERVED_DEVICE_STEMS]: CON, PRN, AUX, NUL, COM1..COM9,
//!      LPT1..LPT9, CONIN$, and CONOUT$).
//! - Refuses overwriting non-regular destination filesystem nodes (directories,
//!   symbolic links, FIFOs, sockets, and character or block device nodes) and
//!   inspects every existing ancestor component via fs::symlink_metadata so
//!   non-directory ancestors, dangling symbolic-link parents, and symbolic-link
//!   parents resolving into non-portable or Windows-reserved directories fail
//!   closed before any external toolchain executes.
//! - Escapes all control scalars and Markdown backtick bytes (0x60) via
//!   [sanitize_for_diagnostic] before rendering any untrusted path or token into
//!   compiler diagnostics.
//!
//! Per TC-001 (scripts/verify-rustc-164250.py), all structs and enums in this
//! module are concrete types with zero generic parameters or trait bounds.
//! Zero Markdown backtick bytes (0x60) appear anywhere in source, comments, or
//! diagnostics.

use std::fmt;
use std::fs;
use std::path::{Component, Path, PathBuf, Prefix};

/// Hard upper bound on UTF-8 byte length of any validated output path (4 KiB).
pub const MAX_OUTPUT_PATH_BYTES: usize = 4096;

/// Maximum symbolic-link hops inspected when validating an ancestor directory
/// symbolic link so cyclic links fail closed deterministically.
const MAX_ANCESTOR_SYMLINK_HOPS: usize = 40;

/// Complete closed table of Windows and DOS reserved device stems rejected
/// case-insensitively across all path components on all host platforms.
pub const WINDOWS_RESERVED_DEVICE_STEMS: [&str; 24] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9", "CONIN$",
    "CONOUT$",
];

/// Render an arbitrary untrusted string safely for single-line plain-text
/// terminal diagnostics by escaping any Unicode control character (C0
/// U+0000..=U+001F, DEL U+007F, and C1 U+0080..=U+009F) via char::escape_default
/// and escaping literal Markdown backtick bytes (0x60) as \x60 while preserving
/// printable UTF-8 scalars.
pub fn sanitize_for_diagnostic(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch == '\x60' {
            out.push_str("\\x60");
        } else if ch.is_control() {
            for esc_ch in ch.escape_default() {
                out.push(esc_ch);
            }
        } else {
            out.push(ch);
        }
    }
    out
}

/// Return true if candidate matches any Windows reserved DOS device stem
/// (CON, PRN, AUX, NUL, COM1..=COM9, LPT1..=LPT9, CONIN$, CONOUT$) ignoring
/// ASCII letter case.
pub fn is_windows_reserved_device_stem(candidate: &str) -> bool {
    WINDOWS_RESERVED_DEVICE_STEMS
        .iter()
        .any(|reserved| candidate.eq_ignore_ascii_case(reserved))
}

/// Return true if ch is forbidden inside a single cross-platform filename or
/// directory component on Windows, FAT/UF2, Linux, or macOS.
pub const fn is_forbidden_portable_filename_char(ch: char) -> bool {
    matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
}

/// Return true when raw_str starts with a Win32 device-namespace or NT
/// verbatim-namespace prefix (\\.\*, \\?\*, //./*, //?/*, mixed-slash variants,
/// or \??\*), evaluated identically on Linux, macOS, and Windows.
fn has_windows_device_or_verbatim_prefix(raw_str: &str) -> bool {
    let raw_bytes = raw_str.as_bytes();
    let is_slash = |b: u8| b == b'/' || b == b'\\';
    (raw_bytes.len() >= 3
        && is_slash(raw_bytes[0])
        && is_slash(raw_bytes[1])
        && (raw_bytes[2] == b'.' || raw_bytes[2] == b'?')
        && (raw_bytes.len() == 3 || is_slash(raw_bytes[3])))
        || raw_str.starts_with(r"\??\")
}

/// Return true when raw_str starts with an ASCII drive letter and colon
/// (<A-Za-z>:) that is not immediately followed by an explicit root separator
/// ('/' or '\\'), rejecting Windows per-drive relative paths (such as C:foo.elf
/// or D:sub\out.exe) identically on Linux, macOS, and Windows while preserving
/// rooted Windows drive paths (C:\... or C:/...) on Windows hosts.
fn has_windows_drive_relative_prefix(raw_str: &str) -> bool {
    let raw_bytes = raw_str.as_bytes();
    let is_slash = |b: u8| b == b'/' || b == b'\\';
    raw_bytes.len() >= 2
        && raw_bytes[0].is_ascii_alphabetic()
        && raw_bytes[1] == b':'
        && (raw_bytes.len() == 2 || !is_slash(raw_bytes[2]))
}

/// Validate a single normal filename or directory path component under Bowfin's
/// cross-platform portability and safety rules (enforced identically on Linux,
/// macOS, Windows, and inside .tie archives):
/// 1. Must be non-empty.
/// 2. Must contain zero NUL bytes, ASCII C0 control bytes (0x00..=0x1F), DEL
///    (0x7F), or Unicode C1 control characters (U+0080..=U+009F).
/// 3. Must contain zero invalid Windows / FAT filename characters
///    (< > : " / \ | ? *).
/// 4. Must not end with an ASCII space (' ') or ASCII dot ('.').
/// 5. Its stem prior to the first '.' character (after trimming any trailing
///    ASCII spaces or dots from that stem) must not match any entry in
///    [WINDOWS_RESERVED_DEVICE_STEMS] case-insensitively.
pub fn validate_portable_path_component(component: &str, label: &str) -> Result<(), String> {
    if component.is_empty() {
        return Err(format!("{label}: path component must not be empty"));
    }

    if let Some(ctrl) = component.chars().find(|ch| ch.is_control()) {
        return Err(format!(
            "{label}: path component '{}' contains forbidden control character U+{:04X}",
            sanitize_for_diagnostic(component),
            u32::from(ctrl)
        ));
    }

    if let Some(bad_ch) = component
        .chars()
        .find(|&ch| is_forbidden_portable_filename_char(ch))
    {
        return Err(format!(
            "{label}: path component '{}' contains forbidden character '{}'",
            sanitize_for_diagnostic(component),
            sanitize_for_diagnostic(&bad_ch.to_string())
        ));
    }

    if component.ends_with(' ') || component.ends_with('.') {
        return Err(format!(
            "{label}: path component '{}' ends with a trailing space or dot",
            sanitize_for_diagnostic(component)
        ));
    }

    let raw_stem = component.split('.').next().unwrap_or("");
    let trimmed_stem = raw_stem.trim_end_matches([' ', '.']);
    if is_windows_reserved_device_stem(trimmed_stem) {
        return Err(format!(
            "{label}: path component '{}' uses Windows reserved device name '{}'",
            sanitize_for_diagnostic(component),
            trimmed_stem.to_ascii_uppercase()
        ));
    }

    Ok(())
}

/// Collect candidate host reference base prefixes (std::env::current_dir and
/// std::env::temp_dir in both canonicalized and raw forms) so symbolic-link
/// target validation can skip ambient OS-owned root, home, and system temporary
/// ancestor prefixes strictly above a clean workspace or temporary directory
/// consistently across Linux, macOS, and Windows.
fn collect_host_reference_bases() -> Vec<PathBuf> {
    let is_normalized_base = |p: &Path| {
        p.is_absolute()
            && p.components().all(|c| {
                matches!(
                    c,
                    Component::Prefix(_) | Component::RootDir | Component::Normal(_)
                )
            })
    };
    let mut host_bases: Vec<PathBuf> = Vec::with_capacity(4);
    if let Ok(cwd) = std::env::current_dir() {
        if let Ok(canon_cwd) = fs::canonicalize(&cwd) {
            host_bases.push(canon_cwd);
        }
        if is_normalized_base(&cwd) {
            host_bases.push(cwd);
        }
    }
    let tmp = std::env::temp_dir();
    if let Ok(canon_tmp) = fs::canonicalize(&tmp) {
        host_bases.push(canon_tmp);
    }
    if is_normalized_base(&tmp) {
        host_bases.push(tmp);
    }
    host_bases
}

/// Unit-test entry point collecting fresh host reference bases before delegating
/// to [validate_resolved_symlink_target_path_with_bases].
#[cfg(test)]
fn validate_resolved_symlink_target_path(
    target: &Path,
    allow_os_canonical_verbatim_disk: bool,
    validate_leaf_even_if_base_prefix: bool,
    label: &str,
) -> Result<(), String> {
    let host_bases = collect_host_reference_bases();
    validate_resolved_symlink_target_path_with_bases(
        target,
        allow_os_canonical_verbatim_disk,
        validate_leaf_even_if_base_prefix,
        &host_bases,
        label,
    )
}

/// Validate portable component hygiene across the segments introduced by an
/// ancestor symbolic-link target or canonicalized transit directory against
/// pre-collected host reference bases.
///
/// Relative link targets have every Component::Normal segment validated directly.
/// Absolute link targets and OS-canonicalized paths find the longest leading
/// component prefix shared with any base in host_bases (current_dir and temp_dir
/// in both canonicalized and raw forms) and validate every divergent
/// Component::Normal segment after that shared prefix, backing up across any net
/// upward Component::ParentDir traversal. When validate_leaf_even_if_base_prefix
/// is true (used for active symbolic-link targets and transited prefixes),
/// validation also includes the shared boundary directory itself
/// (best_shared_len - 1 - climb_back), ensuring that an explicit or indirect
/// boomerang symbolic link entering or transiting a reserved host_bases
/// directory (such as TMPDIR=/root/AUX, current_dir=/root/AUX, or climbing out
/// of current_dir=/root/AUX/nested_ws into /root/AUX) fails closed while
/// keeping ambient OS ancestor directories strictly above a clean workspace or
/// temporary base unpoliced.
fn validate_resolved_symlink_target_path_with_bases(
    target: &Path,
    allow_os_canonical_verbatim_disk: bool,
    validate_leaf_even_if_base_prefix: bool,
    host_bases: &[PathBuf],
    label: &str,
) -> Result<(), String> {
    let Some(raw_str) = target.to_str() else {
        let lossy = sanitize_for_diagnostic(&target.to_string_lossy());
        return Err(format!(
            "{label}: symbolic-link target '{lossy}' is not valid UTF-8"
        ));
    };
    if let Some(ctrl) = raw_str.chars().find(|ch| ch.is_control()) {
        return Err(format!(
            "{label}: symbolic-link target '{}' contains forbidden control character U+{:04X}",
            sanitize_for_diagnostic(raw_str),
            u32::from(ctrl)
        ));
    }
    if has_windows_drive_relative_prefix(raw_str) {
        return Err(format!(
            "{label}: symbolic-link target '{}' uses forbidden Windows drive-relative path syntax",
            sanitize_for_diagnostic(raw_str)
        ));
    }
    if !allow_os_canonical_verbatim_disk && has_windows_device_or_verbatim_prefix(raw_str) {
        return Err(format!(
            "{label}: symbolic-link target '{}' targets forbidden Windows device or verbatim namespace",
            sanitize_for_diagnostic(raw_str)
        ));
    }

    for comp in target.components() {
        if let Component::Prefix(prefix_comp) = comp {
            match prefix_comp.kind() {
                Prefix::DeviceNS(_) | Prefix::Verbatim(_) | Prefix::VerbatimUNC(_, _) => {
                    return Err(format!(
                        "{label}: symbolic-link target '{}' targets forbidden Windows device or verbatim namespace",
                        sanitize_for_diagnostic(raw_str)
                    ));
                }
                Prefix::VerbatimDisk(_) if !allow_os_canonical_verbatim_disk => {
                    return Err(format!(
                        "{label}: symbolic-link target '{}' targets forbidden Windows device or verbatim namespace",
                        sanitize_for_diagnostic(raw_str)
                    ));
                }
                Prefix::Disk(_) | Prefix::VerbatimDisk(_) | Prefix::UNC(_, _) => {}
            }
        }
    }

    if target.is_relative() {
        for comp in target.components() {
            if let Component::Normal(os_seg) = comp {
                let seg = os_seg.to_str().ok_or_else(|| {
                    format!(
                        "{label}: symbolic-link target '{}' contains non-UTF-8 component",
                        sanitize_for_diagnostic(raw_str)
                    )
                })?;
                validate_portable_path_component(seg, label)?;
            }
        }
        return Ok(());
    }

    // For absolute link targets and canonicalized paths, determine the longest
    // common leading component prefix shared between target and host_bases.
    let target_comps: Vec<Component<'_>> = target.components().collect();
    let mut best_shared_len: usize = 0;
    for base in host_bases {
        let shared_len = target_comps
            .iter()
            .zip(base.components())
            .take_while(|(lhs, rhs)| *lhs == rhs)
            .count();
        if shared_len > best_shared_len {
            best_shared_len = shared_len;
        }
    }

    // Account for any explicit '..' climb after best_shared_len, and when
    // validate_leaf_even_if_base_prefix is true, include the shared boundary
    // directory itself (best_shared_len - 1 - climb_back) so transiting or
    // entering a reserved host_bases directory (such as <root>/AUX) fails closed
    // while ambient ancestors strictly above that clean boundary remain untouched.
    let mut depth: isize = 0;
    let mut min_depth: isize = 0;
    for comp in &target_comps[best_shared_len..] {
        match comp {
            Component::ParentDir => {
                depth -= 1;
                if depth < min_depth {
                    min_depth = depth;
                }
            }
            Component::Normal(_) => {
                depth += 1;
            }
            Component::CurDir | Component::RootDir | Component::Prefix(_) => {}
        }
    }
    let climb_back = if min_depth < 0 {
        (-min_depth) as usize
    } else {
        0
    };
    let backup = climb_back + usize::from(validate_leaf_even_if_base_prefix);
    let start_idx = best_shared_len.saturating_sub(backup);

    for comp in &target_comps[start_idx..] {
        if let Component::Normal(os_seg) = comp {
            let seg = os_seg.to_str().ok_or_else(|| {
                format!(
                    "{label}: symbolic-link target '{}' contains non-UTF-8 component",
                    sanitize_for_diagnostic(raw_str)
                )
            })?;
            validate_portable_path_component(seg, label)?;
        }
    }

    Ok(())
}

/// Validate the basename of a directory reached via an upward Component::ParentDir
/// climb during step-by-step symbolic-link traversal. Root directories without a
/// normal file_name (such as '/' or 'C:') have no normal component to validate.
fn validate_climbed_directory_basename(dir: &Path, label: &str) -> Result<(), String> {
    if let Some(os_leaf) = dir.file_name() {
        let leaf = os_leaf.to_str().ok_or_else(|| {
            format!(
                "{label}: symbolic-link target '{}' transits non-UTF-8 directory",
                sanitize_for_diagnostic(&dir.to_string_lossy())
            )
        })?;
        validate_portable_path_component(leaf, label)?;
    }
    Ok(())
}

/// Inspect an existing symbolic-link ancestor component along an output path:
/// 1. Resolve the symbolic link step by step in OS left-to-right order under a
///    shared [MAX_ANCESTOR_SYMLINK_HOPS] budget via
///    [inspect_ancestor_symlink_with_budget], failing closed on dangling links,
///    non-directory targets, cyclic links, or chains exceeding 40 symbolic-link
///    dereferences.
/// 2. Validate the basename of every directory actively targeted or transited by
///    each symbolic-link hop (including upward '..' climbs into host_bases
///    ancestors and explicit absolute targets entering or boomeranging through
///    a host_bases directory) while leaving ambient OS ancestor directories
///    strictly above a clean workspace or temporary base unpoliced.
/// 3. Rebase each hop onto the already-validated canonical parent directory as
///    proper-prefix symbolic links are resolved so multi-segment symlink DAGs
///    expand in linear OS-hop count without exponential re-expansion.
fn inspect_ancestor_symlink(
    ancestor: &Path,
    safe_display: &str,
    label: &str,
) -> Result<(), String> {
    let top_safe_anc = sanitize_for_diagnostic(&ancestor.to_string_lossy());
    let host_bases = collect_host_reference_bases();
    let mut remaining_hops: usize = MAX_ANCESTOR_SYMLINK_HOPS;
    let resolved_dir = inspect_ancestor_symlink_with_budget(
        ancestor,
        &top_safe_anc,
        safe_display,
        label,
        &host_bases,
        &mut remaining_hops,
    )?;
    validate_resolved_symlink_target_path_with_bases(&resolved_dir, true, true, &host_bases, label)
}

/// Step-by-step left-to-right symbolic-link directory resolver sharing a single
/// total symbolic-link hop budget across leaf hops and interior proper-prefix
/// symbolic links, returning the validated canonicalized destination [PathBuf].
fn inspect_ancestor_symlink_with_budget(
    ancestor: &Path,
    top_safe_anc: &str,
    safe_display: &str,
    label: &str,
    host_bases: &[PathBuf],
    remaining_hops: &mut usize,
) -> Result<PathBuf, String> {
    let mut current_link = ancestor.to_path_buf();

    loop {
        if *remaining_hops == 0 {
            return Err(format!(
                "{label}: parent component '{top_safe_anc}' of output path '{safe_display}' exceeds symbolic-link hop limit"
            ));
        }
        *remaining_hops -= 1;

        let link_target = fs::read_link(&current_link).map_err(|err| {
            format!(
                "{label}: could not read symbolic link '{top_safe_anc}' on output path '{safe_display}': {}",
                sanitize_for_diagnostic(&err.to_string())
            )
        })?;
        validate_resolved_symlink_target_path_with_bases(
            &link_target,
            false,
            true,
            host_bases,
            label,
        )?;

        let target_comps: Vec<Component<'_>> = link_target.components().collect();
        if target_comps.is_empty() {
            return Err(format!(
                "{label}: parent component '{top_safe_anc}' of output path '{safe_display}' is a dangling or broken symbolic link, not a directory"
            ));
        }

        // Establish the canonical starting directory cursor and the slice of
        // components actively traversed by this symbolic-link hop:
        // - For relative targets, start at current_link's canonicalized parent
        //   directory (verifying that starting base boundary so relative links
        //   originating directly inside a reserved CWD such as <root>/AUX fail
        //   closed while ambient ancestors strictly above a clean workspace stay
        //   unpoliced) and walk every component of link_target.
        // - For absolute targets, anchor at the longest existing non-symlink
        //   shared prefix with host_bases (so ambient OS prefixes strictly above
        //   a clean workspace or system temp root, including macOS /var ->
        //   private/var, are canonicalized once without re-auditing ambient
        //   ancestors, while a reserved boundary directory at anchor_len - 1 is
        //   validated) and walk all remaining trailing components.
        let (mut cursor, walk_start): (PathBuf, usize) = if link_target.is_relative() {
            let raw_base = current_link
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."));
            let canon_base = fs::canonicalize(raw_base).map_err(|_| {
                format!(
                    "{label}: parent component '{top_safe_anc}' of output path '{safe_display}' is a dangling or broken symbolic link, not a directory"
                )
            })?;
            let base_meta = fs::metadata(&canon_base).map_err(|_| {
                format!(
                    "{label}: parent component '{top_safe_anc}' of output path '{safe_display}' is a dangling or broken symbolic link, not a directory"
                )
            })?;
            if !base_meta.is_dir() {
                return Err(format!(
                    "{label}: parent component '{top_safe_anc}' of output path '{safe_display}' is not a directory"
                ));
            }
            validate_resolved_symlink_target_path_with_bases(
                &canon_base,
                true,
                true,
                host_bases,
                label,
            )?;
            (canon_base, 0)
        } else {
            let root_len = target_comps
                .iter()
                .take_while(|c| matches!(c, Component::Prefix(_) | Component::RootDir))
                .count();
            let mut best_shared_len: usize = 0;
            for base in host_bases {
                let shared_len = target_comps
                    .iter()
                    .zip(base.components())
                    .take_while(|(lhs, rhs)| *lhs == rhs)
                    .count();
                if shared_len > best_shared_len {
                    best_shared_len = shared_len;
                }
            }
            let mut anchor_len = best_shared_len.max(root_len);
            while anchor_len > root_len {
                let probe: PathBuf = target_comps[..anchor_len]
                    .iter()
                    .map(|c| c.as_os_str())
                    .collect();
                match fs::symlink_metadata(&probe) {
                    Ok(meta) if !meta.file_type().is_symlink() => break,
                    _ => anchor_len -= 1,
                }
            }
            let anchor_path: PathBuf = target_comps[..anchor_len]
                .iter()
                .map(|c| c.as_os_str())
                .collect();
            let canon_anchor = fs::canonicalize(&anchor_path).map_err(|_| {
                format!(
                    "{label}: parent component '{top_safe_anc}' of output path '{safe_display}' is a dangling or broken symbolic link, not a directory"
                )
            })?;
            let anchor_meta = fs::metadata(&canon_anchor).map_err(|_| {
                format!(
                    "{label}: parent component '{top_safe_anc}' of output path '{safe_display}' is a dangling or broken symbolic link, not a directory"
                )
            })?;
            if !anchor_meta.is_dir() {
                return Err(format!(
                    "{label}: parent component '{top_safe_anc}' of output path '{safe_display}' is not a directory"
                ));
            }
            validate_resolved_symlink_target_path_with_bases(
                &canon_anchor,
                true,
                true,
                host_bases,
                label,
            )?;
            (canon_anchor, anchor_len)
        };

        let walk_comps = &target_comps[walk_start..];
        if walk_comps.is_empty() {
            return Ok(cursor);
        }

        let mut next_leaf_symlink: Option<PathBuf> = None;
        for (idx, comp) in walk_comps.iter().enumerate() {
            let is_last = idx + 1 == walk_comps.len();
            match comp {
                Component::Prefix(_) | Component::RootDir | Component::CurDir => {}
                Component::ParentDir => {
                    if let Some(parent) = cursor.parent() {
                        if !parent.as_os_str().is_empty() {
                            cursor = parent.to_path_buf();
                        }
                    }
                    validate_climbed_directory_basename(&cursor, label)?;
                }
                Component::Normal(os_seg) => {
                    let seg = os_seg.to_str().ok_or_else(|| {
                        format!(
                            "{label}: symbolic-link target '{}' contains non-UTF-8 component",
                            sanitize_for_diagnostic(&link_target.to_string_lossy())
                        )
                    })?;
                    validate_portable_path_component(seg, label)?;

                    let candidate_step = cursor.join(os_seg);
                    let step_meta = fs::symlink_metadata(&candidate_step).map_err(|_| {
                        format!(
                            "{label}: parent component '{top_safe_anc}' of output path '{safe_display}' is a dangling or broken symbolic link, not a directory"
                        )
                    })?;
                    let ft = step_meta.file_type();
                    if ft.is_symlink() {
                        if is_last {
                            // Rebase current_link onto the already-canonicalized
                            // cursor directory before continuing to the next leaf
                            // hop so proper-prefix symlinks are never re-expanded.
                            next_leaf_symlink = Some(candidate_step);
                        } else {
                            cursor = inspect_ancestor_symlink_with_budget(
                                &candidate_step,
                                top_safe_anc,
                                safe_display,
                                label,
                                host_bases,
                                remaining_hops,
                            )?;
                        }
                    } else if ft.is_dir() {
                        cursor = candidate_step;
                    } else {
                        return Err(format!(
                            "{label}: parent component '{top_safe_anc}' of output path '{safe_display}' is not a directory"
                        ));
                    }
                }
            }
        }

        if let Some(leaf_link) = next_leaf_symlink {
            current_link = leaf_link;
        } else {
            validate_resolved_symlink_target_path_with_bases(
                &cursor, true, true, host_bases, label,
            )?;
            return Ok(cursor);
        }
    }
}

/// Validated cross-platform destination file path witness.
///
/// The inner [PathBuf] is private so downstream atomic staging and commit
/// routines can require a &ValidatedOutputPath witness at compile time,
/// guaranteeing that every user-supplied or stem-derived output path passes
/// component, reserved-device, control-byte, prefix, ancestor-symlink, and
/// non-regular-destination checks before external tools run or temporary
/// sibling files are created.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidatedOutputPath {
    path: PathBuf,
}

impl ValidatedOutputPath {
    /// Validate candidate as a portable regular-file output destination under
    /// label, failing closed with a plain-text, sanitized diagnostic before
    /// touching external tools or creating temporary files.
    pub fn new(candidate: &Path, label: &str) -> Result<Self, String> {
        if candidate.as_os_str().is_empty() {
            return Err(format!("{label}: output path must not be empty"));
        }

        let Some(raw_str) = candidate.to_str() else {
            let lossy = sanitize_for_diagnostic(&candidate.to_string_lossy());
            return Err(format!("{label}: output path '{lossy}' is not valid UTF-8"));
        };

        if raw_str.len() > MAX_OUTPUT_PATH_BYTES {
            return Err(format!(
                "{label}: output path ({} bytes) exceeds {MAX_OUTPUT_PATH_BYTES}-byte limit",
                raw_str.len()
            ));
        }

        if let Some(ctrl) = raw_str.chars().find(|ch| ch.is_control()) {
            return Err(format!(
                "{label}: output path '{}' contains forbidden control character U+{:04X}",
                sanitize_for_diagnostic(raw_str),
                u32::from(ctrl)
            ));
        }

        let safe_raw = sanitize_for_diagnostic(raw_str);

        // Inspect raw leading prefixes before host-specific std::path::Path
        // component parsing so Windows device/verbatim namespaces (\\.\*,
        // \\?\*, //./*, //?/*, \??\*) and Windows drive-relative paths
        // (C:foo.elf, D:sub\out.exe) fail closed identically across Linux,
        // macOS, and Windows.
        if has_windows_device_or_verbatim_prefix(raw_str) {
            return Err(format!(
                "{label}: output path '{safe_raw}' targets forbidden Windows device or verbatim namespace"
            ));
        }
        if has_windows_drive_relative_prefix(raw_str) {
            return Err(format!(
                "{label}: output path '{safe_raw}' uses forbidden Windows drive-relative path syntax"
            ));
        }

        // Inspect raw trailing characters before std::path::Path normalizes away
        // trailing slashes or trailing "/." segments.
        if raw_str.ends_with('/') || raw_str.ends_with('\\') {
            return Err(format!(
                "{label}: output path '{safe_raw}' ends with a directory separator and does not name a regular file"
            ));
        }
        let raw_tail = raw_str.rsplit(['/', '\\']).next().unwrap_or(raw_str);
        if raw_tail.is_empty() || raw_tail == "." || raw_tail == ".." {
            return Err(format!(
                "{label}: output path '{safe_raw}' must name a regular file, not directory '{raw_tail}'"
            ));
        }

        let mut saw_normal_component = false;
        let mut last_was_normal = false;
        let mut pending_disk_root = false;

        for comp in candidate.components() {
            if pending_disk_root {
                if !matches!(comp, Component::RootDir) {
                    return Err(format!(
                        "{label}: output path '{safe_raw}' uses forbidden Windows drive-relative path syntax"
                    ));
                }
                pending_disk_root = false;
            }

            match comp {
                Component::Prefix(prefix_comp) => {
                    last_was_normal = false;
                    match prefix_comp.kind() {
                        Prefix::Disk(_) => {
                            pending_disk_root = true;
                        }
                        Prefix::DeviceNS(_)
                        | Prefix::Verbatim(_)
                        | Prefix::VerbatimDisk(_)
                        | Prefix::VerbatimUNC(_, _) => {
                            return Err(format!(
                                "{label}: output path '{safe_raw}' targets forbidden Windows device or verbatim namespace"
                            ));
                        }
                        Prefix::UNC(server, share) => {
                            let srv = server.to_str().ok_or_else(|| {
                                format!("{label}: output path '{safe_raw}' contains non-UTF-8 UNC server")
                            })?;
                            let shr = share.to_str().ok_or_else(|| {
                                format!("{label}: output path '{safe_raw}' contains non-UTF-8 UNC share")
                            })?;
                            validate_portable_path_component(srv, label)?;
                            validate_portable_path_component(shr, label)?;
                        }
                    }
                }
                Component::RootDir | Component::CurDir | Component::ParentDir => {
                    last_was_normal = false;
                }
                Component::Normal(os_seg) => {
                    let seg = os_seg.to_str().ok_or_else(|| {
                        format!("{label}: output path '{safe_raw}' contains non-UTF-8 component")
                    })?;
                    validate_portable_path_component(seg, label)?;
                    saw_normal_component = true;
                    last_was_normal = true;
                }
            }
        }

        if pending_disk_root {
            return Err(format!(
                "{label}: output path '{safe_raw}' uses forbidden Windows drive-relative path syntax"
            ));
        }

        if !saw_normal_component || !last_was_normal || candidate.file_name().is_none() {
            return Err(format!(
                "{label}: output path '{safe_raw}' does not name a regular file"
            ));
        }

        let validated = Self {
            path: candidate.to_path_buf(),
        };
        validated.ensure_regular_destination_allowed(label)?;
        Ok(validated)
    }

    /// Verify every existing ancestor along self.path via fs::symlink_metadata,
    /// rejecting non-directory parent nodes, dangling symbolic-link parents, and
    /// symbolic-link parents whose targets resolve through non-portable or
    /// Windows-reserved directory names.
    fn ensure_ancestors_allowed(&self, safe_display: &str, label: &str) -> Result<(), String> {
        let ancestors: Vec<&Path> = self
            .path
            .ancestors()
            .skip(1)
            .take_while(|anc| !anc.as_os_str().is_empty())
            .collect();
        for ancestor in ancestors.into_iter().rev() {
            if let Ok(anc_sym_meta) = fs::symlink_metadata(ancestor) {
                let ft = anc_sym_meta.file_type();
                if ft.is_symlink() {
                    inspect_ancestor_symlink(ancestor, safe_display, label)?;
                } else if !ft.is_dir() {
                    let safe_anc = sanitize_for_diagnostic(&ancestor.to_string_lossy());
                    return Err(format!(
                        "{label}: parent component '{safe_anc}' of output path '{safe_display}' is not a directory"
                    ));
                }
            }
        }
        Ok(())
    }

    /// Re-verify that the destination does not resolve to an existing non-regular
    /// filesystem object (directory, symbolic link, FIFO, socket, or device node)
    /// and that every existing ancestor along the path is a valid, portable
    /// directory (rejecting dangling symbolic links and symbolic links targeting
    /// reserved directory names).
    ///
    /// Called during construction in [Self::new] and again immediately prior to
    /// atomic temporary-file staging and final rename.
    pub fn ensure_regular_destination_allowed(&self, label: &str) -> Result<(), String> {
        let safe_display = sanitize_for_diagnostic(&self.path.to_string_lossy());
        match fs::symlink_metadata(&self.path) {
            Ok(meta) => {
                let ft = meta.file_type();
                if ft.is_dir() {
                    return Err(format!(
                        "{label}: output path '{safe_display}' is an existing directory, not a regular file"
                    ));
                }
                if ft.is_symlink() {
                    return Err(format!(
                        "{label}: output path '{safe_display}' is an existing symbolic link, not a regular file"
                    ));
                }
                if !ft.is_file() {
                    return Err(format!(
                        "{label}: output path '{safe_display}' is an existing non-regular special file"
                    ));
                }
                self.ensure_ancestors_allowed(&safe_display, label)
            }
            Err(err) => {
                self.ensure_ancestors_allowed(&safe_display, label)?;
                if err.kind() == std::io::ErrorKind::NotFound {
                    Ok(())
                } else {
                    // When an intermediate path component is a regular file on Unix,
                    // symlink_metadata returns ENOTDIR (detected above by
                    // ensure_ancestors_allowed). Surface any other metadata
                    // inspection error (such as permission denied) fail-closed.
                    Err(format!(
                        "{label}: could not inspect output path '{safe_display}': {}",
                        sanitize_for_diagnostic(&err.to_string())
                    ))
                }
            }
        }
    }

    /// Borrow the underlying validated filesystem [Path].
    pub fn as_path(&self) -> &Path {
        &self.path
    }

    /// Consume the witness and return the owned [PathBuf].
    pub fn into_path_buf(self) -> PathBuf {
        self.path
    }
}

impl AsRef<Path> for ValidatedOutputPath {
    fn as_ref(&self) -> &Path {
        &self.path
    }
}

impl fmt::Display for ValidatedOutputPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}",
            sanitize_for_diagnostic(&self.path.to_string_lossy())
        )
    }
}

/// One row of Bowfin's shared cross-platform adversarial output-path test matrix.
///
/// Every output-producing CLI command, target triple, firmware sidecar option,
/// and .tie archive entry validator plugs into [ADVERSARIAL_OUTPUT_PATH_MATRIX]
/// so newly added commands or targets automatically inherit the complete suite.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AdversarialOutputPathCase {
    /// Stable human-readable case identifier for failure diagnostics.
    pub id: &'static str,
    /// Candidate output or archive path string under test.
    pub rel_path: &'static str,
    /// Required diagnostic substring proving rejection came from path validation.
    pub expected_reason_substring: &'static str,
    /// True when rel_path embeds an interior 0x00 NUL byte (exercised by all
    /// in-process Rust API and ZIP binary validators; skipped only when spawning
    /// OS child processes because execve / CreateProcessW forbid NUL in argv).
    pub contains_nul_byte: bool,
    /// True when rel_path tests a leading path prefix (Windows drive-relative
    /// syntax such as C:foo.elf or Windows device/verbatim namespaces such as
    /// \\.\NUL and \\?\...) that must be passed verbatim rather than joined onto
    /// a scratch directory prefix.
    pub tests_raw_prefix: bool,
}

impl AdversarialOutputPathCase {
    /// Build the candidate host output [PathBuf] under base_dir, preserving
    /// raw leading prefixes verbatim when [Self::tests_raw_prefix] is true so
    /// Path::join cannot turn a prefix into a relative child segment on POSIX or
    /// fold a same-drive C:foo.elf path into base_dir on Windows.
    pub fn candidate_under(&self, base_dir: &Path) -> PathBuf {
        if self.tests_raw_prefix {
            PathBuf::from(self.rel_path)
        } else {
            base_dir.join(self.rel_path)
        }
    }
}

/// Canonical shared 48-row table-driven adversarial path matrix covering bare
/// reserved DOS stems, extension forms (.exe, .elf, .tie, .bin, .uf2, .ll, .c,
/// compound extensions), mixed case, trailing spaces and dots (both component-
/// final and pre-extension forms such as "CON .exe"), invalid Win32 / FAT
/// characters, control / ANSI / backtick bytes, reserved parent directory
/// segments ("AUX/out.exe"), Windows drive-relative paths ("C:foo.elf"), and
/// Windows device / verbatim namespace prefixes ("\\.\NUL", "\\?\...").
#[doc(hidden)]
pub const ADVERSARIAL_OUTPUT_PATH_MATRIX: &[AdversarialOutputPathCase] = &[
    // 1. Bare reserved DOS device stems.
    AdversarialOutputPathCase {
        id: "bare_con",
        rel_path: "CON",
        expected_reason_substring: "Windows reserved device name 'CON'",
        contains_nul_byte: false,
        tests_raw_prefix: false,
    },
    AdversarialOutputPathCase {
        id: "bare_nul",
        rel_path: "NUL",
        expected_reason_substring: "Windows reserved device name 'NUL'",
        contains_nul_byte: false,
        tests_raw_prefix: false,
    },
    AdversarialOutputPathCase {
        id: "bare_aux",
        rel_path: "AUX",
        expected_reason_substring: "Windows reserved device name 'AUX'",
        contains_nul_byte: false,
        tests_raw_prefix: false,
    },
    AdversarialOutputPathCase {
        id: "bare_prn",
        rel_path: "PRN",
        expected_reason_substring: "Windows reserved device name 'PRN'",
        contains_nul_byte: false,
        tests_raw_prefix: false,
    },
    AdversarialOutputPathCase {
        id: "bare_com1",
        rel_path: "COM1",
        expected_reason_substring: "Windows reserved device name 'COM1'",
        contains_nul_byte: false,
        tests_raw_prefix: false,
    },
    AdversarialOutputPathCase {
        id: "bare_lpt9",
        rel_path: "LPT9",
        expected_reason_substring: "Windows reserved device name 'LPT9'",
        contains_nul_byte: false,
        tests_raw_prefix: false,
    },
    AdversarialOutputPathCase {
        id: "bare_conin_dollar",
        rel_path: "CONIN$",
        expected_reason_substring: "Windows reserved device name 'CONIN$'",
        contains_nul_byte: false,
        tests_raw_prefix: false,
    },
    AdversarialOutputPathCase {
        id: "bare_conout_dollar",
        rel_path: "CONOUT$",
        expected_reason_substring: "Windows reserved device name 'CONOUT$'",
        contains_nul_byte: false,
        tests_raw_prefix: false,
    },
    // 2. Extension-qualified reserved stems across all Bowfin artifact extensions.
    AdversarialOutputPathCase {
        id: "ext_con_exe",
        rel_path: "CON.exe",
        expected_reason_substring: "Windows reserved device name 'CON'",
        contains_nul_byte: false,
        tests_raw_prefix: false,
    },
    AdversarialOutputPathCase {
        id: "ext_nul_elf",
        rel_path: "NUL.elf",
        expected_reason_substring: "Windows reserved device name 'NUL'",
        contains_nul_byte: false,
        tests_raw_prefix: false,
    },
    AdversarialOutputPathCase {
        id: "ext_aux_tie",
        rel_path: "AUX.tie",
        expected_reason_substring: "Windows reserved device name 'AUX'",
        contains_nul_byte: false,
        tests_raw_prefix: false,
    },
    AdversarialOutputPathCase {
        id: "ext_com1_bin",
        rel_path: "COM1.bin",
        expected_reason_substring: "Windows reserved device name 'COM1'",
        contains_nul_byte: false,
        tests_raw_prefix: false,
    },
    AdversarialOutputPathCase {
        id: "ext_lpt1_uf2",
        rel_path: "LPT1.uf2",
        expected_reason_substring: "Windows reserved device name 'LPT1'",
        contains_nul_byte: false,
        tests_raw_prefix: false,
    },
    AdversarialOutputPathCase {
        id: "ext_prn_multi_dot",
        rel_path: "PRN.stage.ll",
        expected_reason_substring: "Windows reserved device name 'PRN'",
        contains_nul_byte: false,
        tests_raw_prefix: false,
    },
    // 3. Mixed-case reserved stems.
    AdversarialOutputPathCase {
        id: "mixed_case_con_exe",
        rel_path: "cOn.exe",
        expected_reason_substring: "Windows reserved device name 'CON'",
        contains_nul_byte: false,
        tests_raw_prefix: false,
    },
    AdversarialOutputPathCase {
        id: "mixed_case_nul_elf",
        rel_path: "nUl.elf",
        expected_reason_substring: "Windows reserved device name 'NUL'",
        contains_nul_byte: false,
        tests_raw_prefix: false,
    },
    AdversarialOutputPathCase {
        id: "mixed_case_com9_bin",
        rel_path: "cOm9.bin",
        expected_reason_substring: "Windows reserved device name 'COM9'",
        contains_nul_byte: false,
        tests_raw_prefix: false,
    },
    AdversarialOutputPathCase {
        id: "mixed_case_conout_tie",
        rel_path: "CoNoUt$.tie",
        expected_reason_substring: "Windows reserved device name 'CONOUT$'",
        contains_nul_byte: false,
        tests_raw_prefix: false,
    },
    // 4. Trailing spaces and trailing dots (both pre-extension and component-final).
    AdversarialOutputPathCase {
        id: "pre_ext_space_con",
        rel_path: "CON .exe",
        expected_reason_substring: "Windows reserved device name 'CON'",
        contains_nul_byte: false,
        tests_raw_prefix: false,
    },
    AdversarialOutputPathCase {
        id: "pre_ext_dots_nul",
        rel_path: "NUL..elf",
        expected_reason_substring: "Windows reserved device name 'NUL'",
        contains_nul_byte: false,
        tests_raw_prefix: false,
    },
    AdversarialOutputPathCase {
        id: "trailing_space_leaf",
        rel_path: "firmware.bin ",
        expected_reason_substring: "trailing space or dot",
        contains_nul_byte: false,
        tests_raw_prefix: false,
    },
    AdversarialOutputPathCase {
        id: "trailing_dot_leaf",
        rel_path: "firmware.uf2.",
        expected_reason_substring: "trailing space or dot",
        contains_nul_byte: false,
        tests_raw_prefix: false,
    },
    AdversarialOutputPathCase {
        id: "trailing_space_parent_dir",
        rel_path: "build_dir /out.elf",
        expected_reason_substring: "trailing space or dot",
        contains_nul_byte: false,
        tests_raw_prefix: false,
    },
    AdversarialOutputPathCase {
        id: "trailing_dot_parent_dir",
        rel_path: "build_dir./out.tie",
        expected_reason_substring: "trailing space or dot",
        contains_nul_byte: false,
        tests_raw_prefix: false,
    },
    // 5. Invalid Win32 / FAT filename characters (< > : " | ? *).
    AdversarialOutputPathCase {
        id: "win32_lt",
        rel_path: "bad<out.exe",
        expected_reason_substring: "forbidden character '<'",
        contains_nul_byte: false,
        tests_raw_prefix: false,
    },
    AdversarialOutputPathCase {
        id: "win32_gt",
        rel_path: "bad>out.elf",
        expected_reason_substring: "forbidden character '>'",
        contains_nul_byte: false,
        tests_raw_prefix: false,
    },
    AdversarialOutputPathCase {
        id: "win32_colon_ads",
        rel_path: "out.exe:stream",
        expected_reason_substring: "forbidden character ':'",
        contains_nul_byte: false,
        tests_raw_prefix: false,
    },
    AdversarialOutputPathCase {
        id: "win32_quote",
        rel_path: "bad\"out.tie",
        expected_reason_substring: "forbidden character '\"'",
        contains_nul_byte: false,
        tests_raw_prefix: false,
    },
    AdversarialOutputPathCase {
        id: "win32_pipe",
        rel_path: "bad|out.bin",
        expected_reason_substring: "forbidden character '|'",
        contains_nul_byte: false,
        tests_raw_prefix: false,
    },
    AdversarialOutputPathCase {
        id: "win32_question",
        rel_path: "bad?out.uf2",
        expected_reason_substring: "forbidden character '?'",
        contains_nul_byte: false,
        tests_raw_prefix: false,
    },
    AdversarialOutputPathCase {
        id: "win32_asterisk",
        rel_path: "bad*out.exe",
        expected_reason_substring: "forbidden character '*'",
        contains_nul_byte: false,
        tests_raw_prefix: false,
    },
    AdversarialOutputPathCase {
        id: "win32_with_backtick_sanitized",
        rel_path: "bad\x60<out.exe",
        expected_reason_substring: "forbidden character '<'",
        contains_nul_byte: false,
        tests_raw_prefix: false,
    },
    // 6. NUL, ASCII C0 control, DEL, and ANSI/C1 escape sequences.
    AdversarialOutputPathCase {
        id: "control_nul",
        rel_path: "bad\0out.exe",
        expected_reason_substring: "forbidden control character U+0000",
        contains_nul_byte: true,
        tests_raw_prefix: false,
    },
    AdversarialOutputPathCase {
        id: "control_bell",
        rel_path: "bad\x07out.elf",
        expected_reason_substring: "forbidden control character U+0007",
        contains_nul_byte: false,
        tests_raw_prefix: false,
    },
    AdversarialOutputPathCase {
        id: "control_ansi_esc",
        rel_path: "bad\x1b[31mspoof.tie",
        expected_reason_substring: "forbidden control character U+001B",
        contains_nul_byte: false,
        tests_raw_prefix: false,
    },
    AdversarialOutputPathCase {
        id: "control_unit_sep",
        rel_path: "bad\x1fout.bin",
        expected_reason_substring: "forbidden control character U+001F",
        contains_nul_byte: false,
        tests_raw_prefix: false,
    },
    AdversarialOutputPathCase {
        id: "control_del",
        rel_path: "bad\x7fout.uf2",
        expected_reason_substring: "forbidden control character U+007F",
        contains_nul_byte: false,
        tests_raw_prefix: false,
    },
    AdversarialOutputPathCase {
        id: "control_c1_csi",
        rel_path: "bad\u{009b}31mc1.exe",
        expected_reason_substring: "forbidden control character U+009B",
        contains_nul_byte: false,
        tests_raw_prefix: false,
    },
    // 7. Reserved parent directory segments.
    AdversarialOutputPathCase {
        id: "parent_aux_dir",
        rel_path: "AUX/out.exe",
        expected_reason_substring: "Windows reserved device name 'AUX'",
        contains_nul_byte: false,
        tests_raw_prefix: false,
    },
    AdversarialOutputPathCase {
        id: "parent_nested_lpt1_dir",
        rel_path: "sub/lpt1/out.elf",
        expected_reason_substring: "Windows reserved device name 'LPT1'",
        contains_nul_byte: false,
        tests_raw_prefix: false,
    },
    AdversarialOutputPathCase {
        id: "parent_com1_ext_dir",
        rel_path: "COM1.dir/out.tie",
        expected_reason_substring: "Windows reserved device name 'COM1'",
        contains_nul_byte: false,
        tests_raw_prefix: false,
    },
    AdversarialOutputPathCase {
        id: "parent_prn_space_dir",
        rel_path: "PRN .dir/out.uf2",
        expected_reason_substring: "Windows reserved device name 'PRN'",
        contains_nul_byte: false,
        tests_raw_prefix: false,
    },
    // 8. Windows drive-relative paths and device / verbatim namespace prefixes
    //    ([F-268-02]: rejected identically across Linux, macOS, and Windows).
    AdversarialOutputPathCase {
        id: "win_drive_relative_c",
        rel_path: "C:foo.elf",
        expected_reason_substring: "Windows drive-relative path syntax",
        contains_nul_byte: false,
        tests_raw_prefix: true,
    },
    AdversarialOutputPathCase {
        id: "win_drive_relative_d_subdir",
        rel_path: "D:sub\\out.exe",
        expected_reason_substring: "Windows drive-relative path syntax",
        contains_nul_byte: false,
        tests_raw_prefix: true,
    },
    AdversarialOutputPathCase {
        id: "win_device_ns_backslash_nul",
        rel_path: "\\\\.\\NUL",
        expected_reason_substring: "Windows device or verbatim namespace",
        contains_nul_byte: false,
        tests_raw_prefix: true,
    },
    AdversarialOutputPathCase {
        id: "win_device_ns_forwardslash_nul",
        rel_path: "//./NUL",
        expected_reason_substring: "Windows device or verbatim namespace",
        contains_nul_byte: false,
        tests_raw_prefix: true,
    },
    AdversarialOutputPathCase {
        id: "win_verbatim_disk_c",
        rel_path: "\\\\?\\C:\\out.exe",
        expected_reason_substring: "Windows device or verbatim namespace",
        contains_nul_byte: false,
        tests_raw_prefix: true,
    },
    AdversarialOutputPathCase {
        id: "win_verbatim_globalroot_device_null",
        rel_path: "\\\\?\\GLOBALROOT\\Device\\Null",
        expected_reason_substring: "Windows device or verbatim namespace",
        contains_nul_byte: false,
        tests_raw_prefix: true,
    },
];

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::{
        inspect_ancestor_symlink_with_budget, is_windows_reserved_device_stem,
        sanitize_for_diagnostic, validate_portable_path_component,
        validate_resolved_symlink_target_path, validate_resolved_symlink_target_path_with_bases,
        ValidatedOutputPath, ADVERSARIAL_OUTPUT_PATH_MATRIX, MAX_ANCESTOR_SYMLINK_HOPS,
        MAX_OUTPUT_PATH_BYTES, WINDOWS_RESERVED_DEVICE_STEMS,
    };

    static TEST_SEQ: AtomicU64 = AtomicU64::new(0);

    // Verify every row of ADVERSARIAL_OUTPUT_PATH_MATRIX (48 rows), exhaustive
    // COM1..=COM9 and LPT1..=LPT9 device stems, all C0/DEL/C1 control characters,
    // Windows drive-relative and device/verbatim prefixes, directory-syntax and
    // non-regular destinations (including dangling-symlink parents and symlink
    // parents resolving into reserved directory names), diagnostic sanitization
    // (zero raw control or 0x60 bytes), and valid near-miss positive controls.
    #[test]
    fn validated_output_path_enforces_shared_adversarial_matrix_and_non_regular_guards() {
        // 1. Run every row of the shared 48-row adversarial matrix through
        //    ValidatedOutputPath::new.
        assert_eq!(ADVERSARIAL_OUTPUT_PATH_MATRIX.len(), 48);
        for case in ADVERSARIAL_OUTPUT_PATH_MATRIX {
            let err = ValidatedOutputPath::new(Path::new(case.rel_path), "matrix-unit")
                .expect_err(case.id);
            assert!(
                err.contains(case.expected_reason_substring),
                "case '{}' ('{:?}'): expected '{}' in '{err}'",
                case.id,
                case.rel_path,
                case.expected_reason_substring
            );
            assert!(
                !err.chars().any(|ch| ch.is_control()),
                "case '{}' leaked raw control char in diagnostic: {err:?}",
                case.id
            );
            assert!(
                !err.as_bytes().contains(&0x60),
                "case '{}' leaked 0x60 backtick in diagnostic: {err}",
                case.id
            );
        }

        // 2. Exhaustively check all 24 Windows reserved device stems in upper,
        //    lower, extension-qualified, and space/dot-padded stem forms.
        for stem in WINDOWS_RESERVED_DEVICE_STEMS {
            assert!(is_windows_reserved_device_stem(stem));
            assert!(is_windows_reserved_device_stem(&stem.to_ascii_lowercase()));
            for form in [
                stem.to_owned(),
                stem.to_ascii_lowercase(),
                format!("{stem}.exe"),
                format!("{}.elf", stem.to_ascii_lowercase()),
                format!("{stem} .bin"),
                format!("{stem}..uf2"),
                format!("{stem}/nested.tie"),
            ] {
                let err =
                    ValidatedOutputPath::new(Path::new(&form), "reserved-check").expect_err(&form);
                assert!(err.contains("Windows reserved device name"), "{err}");
                assert!(!err.as_bytes().contains(&0x60));
            }
        }

        // 3. Exhaustively reject all ASCII C0 control characters (0x00..=0x1F),
        //    DEL (0x7F), and C1 control characters (U+0080..=U+009F) without
        //    leaking raw control bytes into diagnostics.
        for code in (0x00u32..=0x1Fu32)
            .chain(std::iter::once(0x7Fu32))
            .chain(0x80u32..=0x9Fu32)
        {
            let ch = char::from_u32(code).unwrap();
            let candidate = format!("out_{ch}_file.elf");
            let err = ValidatedOutputPath::new(Path::new(&candidate), "ctrl-sweep")
                .expect_err("control scalar must fail closed");
            assert!(err.contains("forbidden control character"), "{err}");
            assert!(!err.chars().any(|c| c.is_control()), "{err:?}");
            assert!(!err.as_bytes().contains(&0x60));
        }

        // 4. Reject empty, overlong, directory-syntax, root, ".", "..", bare
        //    drive-letter ("C:"), and mixed-slash Windows verbatim/NT prefixes.
        let overlong = "a".repeat(MAX_OUTPUT_PATH_BYTES + 1);
        for bad_structural in [
            "",
            ".",
            "..",
            "/",
            "sub/",
            "sub\\",
            "sub/.",
            "sub/..",
            "C:",
            "z:relative.bin",
            "//?/C:/out.exe",
            "\\??\\GLOBALROOT\\Device\\Null",
            overlong.as_str(),
        ] {
            let err = ValidatedOutputPath::new(Path::new(bad_structural), "struct-check")
                .expect_err(bad_structural);
            assert!(!err.as_bytes().contains(&0x60));
        }

        // 5. Positive near-miss controls (CONSOLE, COM0, COM10, LPT0, LPT10,
        //    AUXILIARY, PRINTER, NULLABLE, interior spaces, hidden .local dir,
        //    relative ./ and ../ prefixes, and printable UTF-8) must succeed.
        for valid in [
            "CONSOLE.exe",
            "console",
            "COM0.bin",
            "COM10.bin",
            "LPT0.uf2",
            "LPT10.uf2",
            "AUXILIARY.tie",
            "PRINTER.elf",
            "NULLABLE.ll",
            "CONIN.exe",
            "CONOUT.exe",
            "./valid_out.elf",
            "sub/../valid_out.bin",
            ".local/bin/bowfin_app",
            "My Projects/feather firmware.uf2",
            "chip/\u{03b1}_firmware.elf",
        ] {
            assert!(
                ValidatedOutputPath::new(Path::new(valid), "positive-control").is_ok(),
                "expected valid output path '{valid}' to succeed"
            );
        }
        assert!(validate_portable_path_component("board_ok.bow", "comp").is_ok());

        // 6. Sanitizer escapes both control bytes and 0x60 backticks cleanly.
        let dirty = "a\x1b[31m\x07\x60z";
        let clean = sanitize_for_diagnostic(dirty);
        assert!(!clean.chars().any(|c| c.is_control()));
        assert!(!clean.as_bytes().contains(&0x60));
        assert!(clean.contains("\\x60"));

        // 7. Non-regular existing filesystem destinations (directory, parent-is-
        //    regular-file, Unix symlink, Unix dangling-symlink parent, Unix
        //    symlink parent resolving into reserved directory names, and Unix
        //    character devices) fail closed, while an existing regular file and
        //    an output inside a symlinked portable directory succeed.
        let scratch = std::env::temp_dir().join(format!(
            "bowfin-validated-outpath-{}-{}",
            std::process::id(),
            TEST_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&scratch).unwrap();

        let existing_dir = scratch.join("sub_dir");
        fs::create_dir(&existing_dir).unwrap();
        let dir_err = ValidatedOutputPath::new(&existing_dir, "fs-check")
            .expect_err("existing directory destination must fail closed");
        assert!(dir_err.contains("existing directory"), "{dir_err}");

        let existing_regular = scratch.join("regular.bin");
        fs::write(&existing_regular, b"old").unwrap();
        assert!(
            ValidatedOutputPath::new(&existing_regular, "fs-check").is_ok(),
            "existing regular file must remain overwritable via atomic rename"
        );

        let child_under_file = existing_regular.join("nested.elf");
        let parent_file_err = ValidatedOutputPath::new(&child_under_file, "fs-check")
            .expect_err("regular file used as parent directory must fail closed");
        assert!(
            parent_file_err.contains("not a directory"),
            "{parent_file_err}"
        );

        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            use std::os::unix::fs::symlink;

            let sym_dest = scratch.join("sym_out.elf");
            symlink(&existing_regular, &sym_dest).unwrap();
            let sym_err = ValidatedOutputPath::new(&sym_dest, "fs-check")
                .expect_err("existing symlink destination must fail closed");
            assert!(sym_err.contains("symbolic link"), "{sym_err}");

            // [F-268-03] Case A: dangling-symlink parent (direct and nested) and
            // symlink-to-regular-file parent must fail closed upfront.
            let dangling_dir = scratch.join("dangling_dir");
            symlink(scratch.join("does_not_exist_target"), &dangling_dir).unwrap();
            let dangling_err = ValidatedOutputPath::new(&dangling_dir.join("out.bin"), "fs-check")
                .expect_err("dangling-symlink parent must fail closed");
            assert!(
                dangling_err.contains("dangling or broken symbolic link"),
                "{dangling_err}"
            );
            let dangling_nested_err =
                ValidatedOutputPath::new(&dangling_dir.join("sub").join("out.bin"), "fs-check")
                    .expect_err("nested path under dangling-symlink parent must fail closed");
            assert!(
                dangling_nested_err.contains("dangling or broken symbolic link"),
                "{dangling_nested_err}"
            );

            let file_link_parent = scratch.join("file_link_parent");
            symlink(&existing_regular, &file_link_parent).unwrap();
            let file_link_err =
                ValidatedOutputPath::new(&file_link_parent.join("out.bin"), "fs-check")
                    .expect_err("symlink-to-file parent must fail closed");
            assert!(file_link_err.contains("not a directory"), "{file_link_err}");

            // [F-268-03] Case B: symlinked parent directory targeting AUX/ (both
            // relative and absolute, single-hop and multi-hop, and for both new
            // and pre-existing files inside AUX/) must fail closed, while a
            // symlinked parent targeting a portable directory succeeds.
            let aux_dir = scratch.join("AUX");
            fs::create_dir_all(aux_dir.join("sub")).unwrap();
            fs::write(aux_dir.join("existing.c"), b"/* old */\n").unwrap();

            let rel_alias_aux = scratch.join("alias_rel_aux");
            symlink(Path::new("AUX"), &rel_alias_aux).unwrap();
            let rel_aux_err = ValidatedOutputPath::new(&rel_alias_aux.join("out.c"), "fs-check")
                .expect_err("relative symlink parent targeting AUX must fail closed");
            assert!(
                rel_aux_err.contains("Windows reserved device name 'AUX'"),
                "{rel_aux_err}"
            );
            let rel_aux_existing_err =
                ValidatedOutputPath::new(&rel_alias_aux.join("existing.c"), "fs-check").expect_err(
                    "existing file under symlink parent targeting AUX must fail closed",
                );
            assert!(
                rel_aux_existing_err.contains("Windows reserved device name 'AUX'"),
                "{rel_aux_existing_err}"
            );

            let abs_alias_aux = scratch.join("alias_abs_aux");
            symlink(&aux_dir, &abs_alias_aux).unwrap();
            let abs_aux_err = ValidatedOutputPath::new(&abs_alias_aux.join("out.c"), "fs-check")
                .expect_err("absolute symlink parent targeting AUX must fail closed");
            assert!(
                abs_aux_err.contains("Windows reserved device name 'AUX'"),
                "{abs_aux_err}"
            );

            let multi_hop_alias = scratch.join("alias_multihop_aux");
            symlink(Path::new("alias_rel_aux/sub"), &multi_hop_alias).unwrap();
            let multihop_err = ValidatedOutputPath::new(&multi_hop_alias.join("out.c"), "fs-check")
                .expect_err("multi-hop symlink parent traversing AUX must fail closed");
            assert!(
                multihop_err.contains("Windows reserved device name 'AUX'"),
                "{multihop_err}"
            );

            let clean_dir_link = scratch.join("clean_dir_alias");
            symlink(&existing_dir, &clean_dir_link).unwrap();
            assert!(
                ValidatedOutputPath::new(&clean_dir_link.join("ok.elf"), "fs-check").is_ok(),
                "symlink parent targeting a valid portable directory must remain allowed"
            );

            let non_utf8 = scratch.join(std::ffi::OsStr::from_bytes(b"bad_\xff\x1b_non_utf8.elf"));
            let utf8_err = ValidatedOutputPath::new(&non_utf8, "fs-check")
                .expect_err("non-UTF-8 output path must fail closed");
            assert!(utf8_err.contains("not valid UTF-8"), "{utf8_err}");
            assert!(!utf8_err.chars().any(|c| c.is_control()));
            assert!(!utf8_err.as_bytes().contains(&0x60));

            if Path::new("/dev/null").exists() {
                let dev_err = ValidatedOutputPath::new(Path::new("/dev/null"), "fs-check")
                    .expect_err("/dev/null character device must fail closed");
                assert!(dev_err.contains("non-regular special file"), "{dev_err}");
            }
        }

        let _ = fs::remove_dir_all(&scratch);
    }

    // Regression suite for Issue #269 / Sarah [F-268-05]:
    // Verify that explicit absolute symbolic-link targets and canonicalized
    // symlink targets located strictly outside both std::env::current_dir() and
    // std::env::temp_dir() validate every intermediate divergent Component::Normal
    // segment (such as <root>/AUX/subdir, <root>/COM1/nested/clean,
    // <root>/bad.dir./subdir, and multi-hop indirect/boomerang aliases), failing
    // closed without regressing valid out-of-tree portable directories or OS
    // canonical prefixes.
    #[test]
    fn issue_269_out_of_tree_absolute_symlink_ancestors_validate_intermediate_segments() {
        let cwd = std::env::current_dir().unwrap();
        let canon_cwd = fs::canonicalize(&cwd).unwrap_or_else(|_| cwd.clone());
        let tmp = std::env::temp_dir();
        let canon_tmp = fs::canonicalize(&tmp).unwrap_or_else(|_| tmp.clone());

        // 1. Cross-platform direct unit checks on validate_resolved_symlink_target_path
        //    using sibling-of-current_dir and root-anchored paths strictly outside
        //    both current_dir() and temp_dir().
        let sibling_root = cwd
            .parent()
            .unwrap_or_else(|| Path::new("/"))
            .join("bowfin_issue_269_synthetic_outside");
        assert!(!sibling_root.starts_with(&cwd));
        assert!(!sibling_root.starts_with(&canon_cwd));
        assert!(!sibling_root.starts_with(&tmp));
        assert!(!sibling_root.starts_with(&canon_tmp));

        for (bad_target, expected_substr) in [
            (
                sibling_root.join("AUX").join("subdir"),
                "Windows reserved device name 'AUX'",
            ),
            (
                sibling_root.join("com1.ext").join("deep").join("clean"),
                "Windows reserved device name 'COM1'",
            ),
            (
                sibling_root.join("trailing_dot.").join("subdir"),
                "ends with a trailing space or dot",
            ),
            (
                sibling_root.join("trailing_space ").join("subdir"),
                "ends with a trailing space or dot",
            ),
            (
                sibling_root.join("bad*wild").join("subdir"),
                "contains forbidden character '*'",
            ),
        ] {
            for is_canon in [false, true] {
                let err = validate_resolved_symlink_target_path(
                    &bad_target,
                    is_canon,
                    true,
                    "issue-269-unit",
                )
                .expect_err("out-of-tree reserved/non-portable intermediate segment must fail");
                assert!(
                    err.contains(expected_substr),
                    "target '{}': expected '{expected_substr}' in '{err}'",
                    bad_target.display()
                );
                assert!(!err.as_bytes().contains(&0x60), "{err}");
                assert!(!err.chars().any(char::is_control), "{err:?}");
            }
        }

        let clean_outside = sibling_root.join("portable_ext").join("subdir");
        assert!(validate_resolved_symlink_target_path(
            &clean_outside,
            false,
            true,
            "issue-269-unit"
        )
        .is_ok());
        assert!(validate_resolved_symlink_target_path(
            &clean_outside,
            true,
            true,
            "issue-269-unit"
        )
        .is_ok());

        // 2. End-to-end POSIX filesystem symlink tests rooted in the workspace
        //    target/ directory (sibling of compiler/, strictly outside both
        //    current_dir() and std::env::temp_dir()).
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;

            let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .expect("workspace root parent of compiler/");
            let outside_root = workspace_root.join("target").join(format!(
                "bowfin-issue-269-unit-{}-{}",
                std::process::id(),
                TEST_SEQ.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&outside_root).unwrap();
            let canon_outside = fs::canonicalize(&outside_root).unwrap();

            // Prove the scratch tree is genuinely outside both current_dir()
            // and temp_dir() (raw and canonicalized) so pre-fix host_bases
            // strip_prefix would have left stripped_any_base == false.
            assert!(!outside_root.starts_with(&cwd));
            assert!(!canon_outside.starts_with(&canon_cwd));
            assert!(!outside_root.starts_with(&tmp));
            assert!(!canon_outside.starts_with(&canon_tmp));

            let ws_dir = canon_outside.join("ws");
            let aux_sub = canon_outside.join("AUX").join("subdir");
            let lpt9_sub = canon_outside.join("lpt9.dir").join("nested").join("leaf");
            let dot_sub = canon_outside.join("bad_dot.").join("subdir");
            let clean_sub = canon_outside.join("clean_outside").join("subdir");
            fs::create_dir_all(&ws_dir).unwrap();
            fs::create_dir_all(&aux_sub).unwrap();
            fs::create_dir_all(&lpt9_sub).unwrap();
            fs::create_dir_all(&dot_sub).unwrap();
            fs::create_dir_all(&clean_sub).unwrap();

            // Direct 1-hop absolute symlinks into clean-named subdirectories
            // beneath reserved or non-portable intermediate directories.
            let abs_aux_sub_link = ws_dir.join("abs_sub_alias");
            symlink(&aux_sub, &abs_aux_sub_link).unwrap();
            let err_aux = ValidatedOutputPath::new(&abs_aux_sub_link.join("out.c"), "issue-269-fs")
                .expect_err("out-of-tree absolute symlink under AUX/subdir must fail closed");
            assert!(
                err_aux.contains("Windows reserved device name 'AUX'"),
                "{err_aux}"
            );
            assert!(!err_aux.as_bytes().contains(&0x60), "{err_aux}");

            let abs_lpt9_link = ws_dir.join("abs_lpt9_sub_alias");
            symlink(&lpt9_sub, &abs_lpt9_link).unwrap();
            let err_lpt9 = ValidatedOutputPath::new(&abs_lpt9_link.join("out.elf"), "issue-269-fs")
                .expect_err("out-of-tree absolute symlink under lpt9.dir must fail closed");
            assert!(
                err_lpt9.contains("Windows reserved device name 'LPT9'"),
                "{err_lpt9}"
            );

            let abs_dot_link = ws_dir.join("abs_dot_sub_alias");
            symlink(&dot_sub, &abs_dot_link).unwrap();
            let err_dot = ValidatedOutputPath::new(&abs_dot_link.join("out.c"), "issue-269-fs")
                .expect_err("out-of-tree absolute symlink under bad_dot. must fail closed");
            assert!(
                err_dot.contains("ends with a trailing space or dot"),
                "{err_dot}"
            );

            // Multi-hop indirect symlink: ws/indirect_alias -> ../hop_to_aux/subdir
            // where <outside_root>/hop_to_aux -> AUX.
            let hop_to_aux = canon_outside.join("hop_to_aux");
            symlink(Path::new("AUX"), &hop_to_aux).unwrap();
            let indirect_alias = ws_dir.join("indirect_sub_alias");
            symlink(Path::new("../hop_to_aux/subdir"), &indirect_alias).unwrap();
            let err_indirect =
                ValidatedOutputPath::new(&indirect_alias.join("out.c"), "issue-269-fs")
                    .expect_err("multi-hop indirect out-of-tree symlink through AUX must fail");
            assert!(
                err_indirect.contains("Windows reserved device name 'AUX'"),
                "{err_indirect}"
            );

            // Multi-hop boomerang symlink: ws/boomerang_alias -> <outside_root>/AUX/back_hop
            // where <outside_root>/AUX/back_hop -> <outside_root>/clean_outside/subdir.
            let back_hop = canon_outside.join("AUX").join("back_hop");
            symlink(&clean_sub, &back_hop).unwrap();
            let boomerang_alias = ws_dir.join("boomerang_alias");
            symlink(&back_hop, &boomerang_alias).unwrap();
            let err_boomerang =
                ValidatedOutputPath::new(&boomerang_alias.join("out.c"), "issue-269-fs")
                    .expect_err("boomerang symlink traversing AUX must fail closed");
            assert!(
                err_boomerang.contains("Windows reserved device name 'AUX'"),
                "{err_boomerang}"
            );

            // Positive control: out-of-tree absolute symlink targeting a clean
            // portable subdirectory succeeds cleanly.
            let abs_clean_link = ws_dir.join("abs_clean_sub_alias");
            symlink(&clean_sub, &abs_clean_link).unwrap();
            assert!(
                ValidatedOutputPath::new(&abs_clean_link.join("out.c"), "issue-269-fs").is_ok(),
                "out-of-tree absolute symlink to clean portable directory must remain valid"
            );

            let _ = fs::remove_dir_all(&outside_root);
        }
    }

    // Regression suite for Sarah [O-270-01] (PR #270 comment 8245633434):
    // Verify progressive component-prefix canonicalization and proper-prefix
    // symlink inspection in inspect_ancestor_symlink so multi-segment indirect
    // boomerang symlink chains that transit through a Windows-reserved or
    // non-portable directory and exit back into a clean portable directory
    // (such as ind_hop_a -> AUX, AUX/escape_back_clean -> <root>/portable_out,
    // and ws/indirect_boomerang_clean -> ../ind_hop_a/escape_back_clean/subdir)
    // fail closed without regressing OS base prefixes or clean indirect chains.
    #[test]
    fn o270_01_multi_segment_indirect_boomerang_symlink_transit_fails_closed() {
        let cwd = std::env::current_dir().unwrap();

        // Cross-platform intermediate canonical-prefix checks: ancestor prefixes
        // of current_dir() pass when validate_leaf_even_if_base_prefix is false,
        // while a divergent intermediate sibling directory named AUX fails closed.
        for anc in cwd.ancestors() {
            if anc.as_os_str().is_empty() {
                continue;
            }
            assert!(
                validate_resolved_symlink_target_path(anc, true, false, "o270-01-unit").is_ok(),
                "host-base ancestor '{}' must remain valid",
                anc.display()
            );
        }

        let divergent_aux_prefix = cwd
            .parent()
            .unwrap_or_else(|| Path::new("/"))
            .join("bowfin_o270_01_outside")
            .join("AUX");
        let prefix_err = validate_resolved_symlink_target_path(
            &divergent_aux_prefix,
            true,
            false,
            "o270-01-unit",
        )
        .expect_err("divergent intermediate AUX prefix must fail closed");
        assert!(
            prefix_err.contains("Windows reserved device name 'AUX'"),
            "{prefix_err}"
        );
        assert!(!prefix_err.as_bytes().contains(&0x60), "{prefix_err}");

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;

            let canon_cwd = fs::canonicalize(&cwd).unwrap_or_else(|_| cwd.clone());
            let tmp = std::env::temp_dir();
            let canon_tmp = fs::canonicalize(&tmp).unwrap_or_else(|_| tmp.clone());

            let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .expect("workspace root parent of compiler/");
            let outside_root = workspace_root.join("target").join(format!(
                "bowfin-o270-01-unit-{}-{}",
                std::process::id(),
                TEST_SEQ.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&outside_root).unwrap();
            let canon_outside = fs::canonicalize(&outside_root).unwrap();
            assert!(!canon_outside.starts_with(&canon_cwd));
            assert!(!canon_outside.starts_with(&canon_tmp));

            let ws_dir = canon_outside.join("ws");
            let aux_dir = canon_outside.join("AUX");
            let portable_out = canon_outside.join("portable_out");
            let portable_sub = portable_out.join("subdir");
            let clean_mid = canon_outside.join("clean_mid");
            fs::create_dir_all(&ws_dir).unwrap();
            fs::create_dir_all(&aux_dir).unwrap();
            fs::create_dir_all(&portable_sub).unwrap();
            fs::create_dir_all(&clean_mid).unwrap();

            // 1. Exact [O-270-01] multi-segment indirect boomerang chain:
            //    <root>/ind_hop_a -> AUX
            //    <root>/AUX/escape_back_clean -> <root>/portable_out
            //    <root>/ws/indirect_boomerang_clean -> ../ind_hop_a/escape_back_clean/subdir
            symlink(Path::new("AUX"), canon_outside.join("ind_hop_a")).unwrap();
            symlink(&portable_out, aux_dir.join("escape_back_clean")).unwrap();
            let indirect_boomerang = ws_dir.join("indirect_boomerang_clean");
            symlink(
                Path::new("../ind_hop_a/escape_back_clean/subdir"),
                &indirect_boomerang,
            )
            .unwrap();
            let err_ib = ValidatedOutputPath::new(&indirect_boomerang.join("ib.c"), "o270-01-fs")
                .expect_err("multi-segment indirect boomerang through AUX must fail closed");
            assert!(
                err_ib.contains("Windows reserved device name 'AUX'"),
                "{err_ib}"
            );
            assert!(!err_ib.as_bytes().contains(&0x60), "{err_ib}");

            // 2. Nested proper-prefix symlink boomerang chain:
            //    <root>/ind_hop_b -> <root>/AUX/escape_back_clean (-> <root>/portable_out)
            //    <root>/ws/nested_boomerang_clean -> ../ind_hop_b/subdir
            symlink(
                aux_dir.join("escape_back_clean"),
                canon_outside.join("ind_hop_b"),
            )
            .unwrap();
            let nested_boomerang = ws_dir.join("nested_boomerang_clean");
            symlink(Path::new("../ind_hop_b/subdir"), &nested_boomerang).unwrap();
            let err_nb = ValidatedOutputPath::new(&nested_boomerang.join("ib.c"), "o270-01-fs")
                .expect_err("nested proper-prefix boomerang through AUX must fail closed");
            assert!(
                err_nb.contains("Windows reserved device name 'AUX'"),
                "{err_nb}"
            );
            assert!(!err_nb.as_bytes().contains(&0x60), "{err_nb}");

            // 3. ParentDir ('..') indirect boomerang chain:
            //    <root>/ws/dotdot_boomerang_clean -> ../ind_hop_a/../portable_out/subdir
            let dotdot_boomerang = ws_dir.join("dotdot_boomerang_clean");
            symlink(
                Path::new("../ind_hop_a/../portable_out/subdir"),
                &dotdot_boomerang,
            )
            .unwrap();
            let err_db = ValidatedOutputPath::new(&dotdot_boomerang.join("ib.c"), "o270-01-fs")
                .expect_err("ParentDir indirect boomerang through AUX must fail closed");
            assert!(
                err_db.contains("Windows reserved device name 'AUX'"),
                "{err_db}"
            );
            assert!(!err_db.as_bytes().contains(&0x60), "{err_db}");

            // 4. Double-boomerang chain bouncing back through <root>:
            //    <root>/AUX/back_to_root -> <root>
            //    <root>/ind_hop_c -> <root>/AUX/back_to_root
            //    <root>/ws/root_boomerang_clean -> ../ind_hop_c/portable_out/subdir
            symlink(&canon_outside, aux_dir.join("back_to_root")).unwrap();
            symlink(
                aux_dir.join("back_to_root"),
                canon_outside.join("ind_hop_c"),
            )
            .unwrap();
            let root_boomerang = ws_dir.join("root_boomerang_clean");
            symlink(
                Path::new("../ind_hop_c/portable_out/subdir"),
                &root_boomerang,
            )
            .unwrap();
            let err_rb = ValidatedOutputPath::new(&root_boomerang.join("ib.c"), "o270-01-fs")
                .expect_err("double-boomerang through AUX and <root> must fail closed");
            assert!(
                err_rb.contains("Windows reserved device name 'AUX'"),
                "{err_rb}"
            );
            assert!(!err_rb.as_bytes().contains(&0x60), "{err_rb}");

            // 5. [F-271-01] Direct host_bases simulation across TMPDIR=<root>/AUX,
            //    current_dir=<root>/AUX, and current_dir=<root>/AUX/nested_ws for
            //    both 1-hop absolute boomerang and 2-hop indirect boomerang links,
            //    plus ambient non-portable parent positive controls.
            symlink(&aux_dir, canon_outside.join("ind_hop_abs")).unwrap();
            let via_aux_abs = ws_dir.join("indirect_via_aux_abs");
            symlink(
                Path::new("../ind_hop_abs/escape_back_clean/subdir"),
                &via_aux_abs,
            )
            .unwrap();
            let abs_boomerang = ws_dir.join("abs_boomerang");
            symlink(
                aux_dir.join("escape_back_clean").join("subdir"),
                &abs_boomerang,
            )
            .unwrap();
            let from_aux_cwd_2hop = aux_dir.join("indirect_from_aux_cwd_abs");
            symlink(
                Path::new("../ind_hop_abs/escape_back_clean/subdir"),
                &from_aux_cwd_2hop,
            )
            .unwrap();
            let from_aux_cwd_1hop_rel = aux_dir.join("rel_from_aux_cwd");
            symlink(
                Path::new("escape_back_clean/subdir"),
                &from_aux_cwd_1hop_rel,
            )
            .unwrap();
            let nested_under_aux = aux_dir.join("nested_ws");
            fs::create_dir_all(&nested_under_aux).unwrap();
            let from_nested_2hop = nested_under_aux.join("indirect_from_nested_abs");
            symlink(
                Path::new("../../ind_hop_abs/escape_back_clean/subdir"),
                &from_nested_2hop,
            )
            .unwrap();
            let from_nested_1hop_rel = nested_under_aux.join("rel_climb_from_nested");
            symlink(
                Path::new("../escape_back_clean/subdir"),
                &from_nested_1hop_rel,
            )
            .unwrap();
            let from_nested_1hop_abs = nested_under_aux.join("abs_from_nested");
            symlink(
                aux_dir.join("escape_back_clean").join("subdir"),
                &from_nested_1hop_abs,
            )
            .unwrap();

            let clean_tmp = canon_outside.join("clean_tmp");
            fs::create_dir_all(&clean_tmp).unwrap();

            // Simulate the 3 [F-271-01] host_bases configurations without mutating
            // process-global current_dir() inside multi-threaded unit tests.
            let case12_bases = vec![ws_dir.clone(), aux_dir.clone()];
            let case3_bases = vec![aux_dir.clone(), clean_tmp.clone()];
            let case4_bases = vec![nested_under_aux.clone(), clean_tmp.clone()];

            for (case_label, bases, link_node) in [
                ("case1-tmpdir-aux-2hop-abs", &case12_bases, &via_aux_abs),
                (
                    "case1-tmpdir-aux-2hop-rel",
                    &case12_bases,
                    &indirect_boomerang,
                ),
                ("case2-tmpdir-aux-1hop-abs", &case12_bases, &abs_boomerang),
                ("case3-cwd-aux-2hop", &case3_bases, &from_aux_cwd_2hop),
                (
                    "case3-cwd-aux-1hop-rel",
                    &case3_bases,
                    &from_aux_cwd_1hop_rel,
                ),
                ("case3-cwd-aux-1hop-abs", &case3_bases, &abs_boomerang),
                ("case4-cwd-nested-2hop", &case4_bases, &from_nested_2hop),
                (
                    "case4-cwd-nested-1hop-rel",
                    &case4_bases,
                    &from_nested_1hop_rel,
                ),
                (
                    "case4-cwd-nested-1hop-abs",
                    &case4_bases,
                    &from_nested_1hop_abs,
                ),
            ] {
                let mut budget = MAX_ANCESTOR_SYMLINK_HOPS;
                let err = inspect_ancestor_symlink_with_budget(
                    link_node,
                    case_label,
                    case_label,
                    "f271-01-unit",
                    bases,
                    &mut budget,
                )
                .expect_err(case_label);
                assert!(
                    err.contains("Windows reserved device name 'AUX'"),
                    "{case_label}: expected AUX diagnostic, got '{err}'"
                );
                assert!(!err.as_bytes().contains(&0x60), "{err}");
            }

            // Also verify direct target check when <root>/AUX is in host_bases
            // and trailing clean components remain on an absolute boomerang path.
            let abs_boom_err = validate_resolved_symlink_target_path_with_bases(
                &aux_dir.join("escape_back_clean").join("subdir"),
                false,
                true,
                &case12_bases,
                "f271-01-unit",
            )
            .expect_err("1-hop absolute boomerang through TMPDIR=AUX must fail closed");
            assert!(
                abs_boom_err.contains("Windows reserved device name 'AUX'"),
                "{abs_boom_err}"
            );

            // Ambient non-portable parent directory strictly above a clean
            // workspace (<root>/jane.doe./project/ws with ../sub_out and
            // <root>/jane.doe./project/sub_out) must remain permitted.
            let ambient_bad_parent = canon_outside.join("jane.doe.");
            let ambient_project = ambient_bad_parent.join("project");
            let ambient_ws = ambient_project.join("ws");
            let ambient_sub_out = ambient_project.join("sub_out");
            fs::create_dir_all(&ambient_ws).unwrap();
            fs::create_dir_all(&ambient_sub_out).unwrap();

            let ambient_rel_link = ambient_ws.join("clean_rel_link");
            symlink(Path::new("../sub_out"), &ambient_rel_link).unwrap();
            let ambient_abs_link = ambient_ws.join("clean_abs_link");
            symlink(&ambient_sub_out, &ambient_abs_link).unwrap();

            let ambient_bases = vec![ambient_ws.clone(), clean_tmp.clone()];
            for (ok_label, link_node) in [
                ("ambient-rel-link", &ambient_rel_link),
                ("ambient-abs-link", &ambient_abs_link),
            ] {
                let mut budget = MAX_ANCESTOR_SYMLINK_HOPS;
                let resolved = inspect_ancestor_symlink_with_budget(
                    link_node,
                    ok_label,
                    ok_label,
                    "f271-01-ambient",
                    &ambient_bases,
                    &mut budget,
                )
                .unwrap_or_else(|e| panic!("{ok_label} unexpectedly failed: {e}"));
                assert_eq!(resolved, ambient_sub_out);
                assert!(validate_resolved_symlink_target_path_with_bases(
                    &resolved,
                    true,
                    true,
                    &ambient_bases,
                    "f271-01-ambient",
                )
                .is_ok());
            }

            // 6. Positive control: equivalent multi-segment indirect boomerang
            //    chain transiting exclusively clean portable directories succeeds.
            symlink(Path::new("clean_mid"), canon_outside.join("clean_hop_a")).unwrap();
            symlink(&portable_out, clean_mid.join("escape_back_clean")).unwrap();
            let clean_boomerang = ws_dir.join("clean_indirect_boomerang");
            symlink(
                Path::new("../clean_hop_a/escape_back_clean/subdir"),
                &clean_boomerang,
            )
            .unwrap();
            assert!(
                ValidatedOutputPath::new(&clean_boomerang.join("ib.c"), "o270-01-fs").is_ok(),
                "clean multi-segment indirect boomerang chain must remain allowed"
            );

            let _ = fs::remove_dir_all(&outside_root);
        }
    }

    // Regression suite for Sarah [F-271-03] (PR #271 comment 8248805526):
    // Verify that rebasing current_link onto the canonicalized parent directory
    // after resolving proper-prefix symbolic links prevents exponential O(2^k)
    // hop-budget inflation on clean multi-segment relative-leaf symlink DAGs
    // (tested at depth k = 8, 24 actual OS symlink hops <= 40, where un-rebased
    // proper-prefix recursion previously consumed 5 * 2^8 - 3 = 1,277 hops),
    // while preserving deterministic fail-closed hop-limit enforcement on
    // genuine > 40-hop linear chains and symbolic-link cycles.
    #[test]
    fn f271_03_multi_segment_relative_leaf_symlink_dag_avoids_exponential_hop_inflation() {
        // Cross-platform budget sanity check.
        assert_eq!(MAX_ANCESTOR_SYMLINK_HOPS, 40);

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;

            let cwd = std::env::current_dir().unwrap();
            let canon_cwd = fs::canonicalize(&cwd).unwrap_or_else(|_| cwd.clone());
            let tmp = std::env::temp_dir();
            let canon_tmp = fs::canonicalize(&tmp).unwrap_or_else(|_| tmp.clone());

            let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .expect("workspace root parent of compiler/");
            let outside_root = workspace_root.join("target").join(format!(
                "bowfin-f271-03-unit-{}-{}",
                std::process::id(),
                TEST_SEQ.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&outside_root).unwrap();
            let canon_outside = fs::canonicalize(&outside_root).unwrap();
            assert!(!canon_outside.starts_with(&canon_cwd));
            assert!(!canon_outside.starts_with(&canon_tmp));

            // 1. Clean multi-segment relative-leaf symlink DAG of depth k = 8
            //    (>= 6): a0/c -> d, a0/d -> ., and a_i -> a_{i-1}/c for i = 1..=8.
            //    OS path resolution traverses exactly 3 * 8 = 24 symlink hops
            //    (portable below macOS 32, Linux 40, and Windows 63 kernel limits).
            let dag_dir = canon_outside.join("dag");
            let a0 = dag_dir.join("a0");
            fs::create_dir_all(&a0).unwrap();
            symlink(Path::new("d"), a0.join("c")).unwrap();
            symlink(Path::new("."), a0.join("d")).unwrap();
            for depth in 1..=8usize {
                let target_rel = format!("a{}/c", depth - 1);
                let link_path = dag_dir.join(format!("a{depth}"));
                symlink(Path::new(&target_rel), &link_path).unwrap();
            }

            let dag_a8 = dag_dir.join("a8");
            let host_bases = super::collect_host_reference_bases();
            let mut budget = MAX_ANCESTOR_SYMLINK_HOPS;
            let resolved_dag = inspect_ancestor_symlink_with_budget(
                &dag_a8,
                "dag_a8",
                "dag_a8/out.c",
                "f271-03-dag",
                &host_bases,
                &mut budget,
            )
            .expect("clean k=8 (24-hop) relative-leaf symlink DAG must succeed");
            assert_eq!(resolved_dag, a0);
            assert_eq!(
                MAX_ANCESTOR_SYMLINK_HOPS - budget,
                24,
                "k=8 DAG must consume exactly 3 * 8 = 24 symlink hops"
            );
            assert!(
                ValidatedOutputPath::new(&dag_a8.join("out.c"), "f271-03-dag").is_ok(),
                "ValidatedOutputPath::new must accept clean k=8 symlink DAG"
            );

            // 2. Genuine 41-hop linear symlink chain (hop_41 -> hop_40 -> ... -> hop_0)
            //    must fail closed with the hop-limit diagnostic.
            let chain_dir = canon_outside.join("chain");
            let hop_0 = chain_dir.join("hop_0");
            fs::create_dir_all(&hop_0).unwrap();
            for i in 1..=41usize {
                let prev_name = format!("hop_{}", i - 1);
                symlink(Path::new(&prev_name), chain_dir.join(format!("hop_{i}"))).unwrap();
            }
            let hop_41_err =
                ValidatedOutputPath::new(&chain_dir.join("hop_41").join("out.c"), "f271-03-chain")
                    .expect_err("41-hop linear symlink chain must fail closed");
            assert!(
                hop_41_err.contains("exceeds symbolic-link hop limit"),
                "expected hop-limit diagnostic on 41-hop chain, got '{hop_41_err}'"
            );
            assert!(!hop_41_err.as_bytes().contains(&0x60), "{hop_41_err}");

            // 3. Mutual 2-node symlink cycle and self-cycle must fail closed with
            //    the hop-limit diagnostic.
            let cycle_dir = canon_outside.join("cycles");
            fs::create_dir_all(&cycle_dir).unwrap();
            symlink(Path::new("cyc_b"), cycle_dir.join("cyc_a")).unwrap();
            symlink(Path::new("cyc_a"), cycle_dir.join("cyc_b")).unwrap();
            symlink(Path::new("self_cyc"), cycle_dir.join("self_cyc")).unwrap();

            for cyc_name in ["cyc_a", "self_cyc"] {
                let cyc_err = ValidatedOutputPath::new(
                    &cycle_dir.join(cyc_name).join("out.c"),
                    "f271-03-cyc",
                )
                .expect_err("cyclic ancestor symlink must fail closed");
                assert!(
                    cyc_err.contains("exceeds symbolic-link hop limit"),
                    "expected hop-limit diagnostic on cycle '{cyc_name}', got '{cyc_err}'"
                );
                assert!(!cyc_err.as_bytes().contains(&0x60), "{cyc_err}");
            }

            let _ = fs::remove_dir_all(&outside_root);
        }
    }
}
