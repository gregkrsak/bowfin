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

/// Validate portable component hygiene across the segments introduced by an
/// ancestor symbolic-link target or canonicalized ancestor directory.
///
/// Relative link targets have every normal segment validated directly. Absolute
/// link targets and OS-canonicalized paths strip the longest shared leading
/// component prefix against host reference bases (current_dir and temp_dir, in
/// both raw and canonicalized form) and then validate every divergent
/// Component::Normal segment in the remaining tail (backing up across any
/// Component::ParentDir traversal inside explicit link targets). This preserves
/// OS-owned system or home prefixes above the workspace and temp root (such as
/// macOS /var/folders/... or Windows fs::canonicalize \\?\C:\... prefixes) while
/// enforcing portable filename and Windows-reserved device rules across all
/// intermediate and leaf segments of out-of-workspace, out-of-temp_dir targets
/// (such as <root>/AUX/subdir referenced from <root>/ws).
/// Collect candidate host reference base prefixes (std::env::current_dir and
/// std::env::temp_dir in both canonicalized and raw forms) so symbolic-link
/// target validation strips OS-owned root, home, and system temporary prefixes
/// consistently across Linux, macOS, and Windows.
fn collect_host_reference_bases() -> Vec<PathBuf> {
    let mut host_bases: Vec<PathBuf> = Vec::with_capacity(4);
    if let Ok(cwd) = std::env::current_dir() {
        if let Ok(canon_cwd) = fs::canonicalize(&cwd) {
            host_bases.push(canon_cwd);
        }
        host_bases.push(cwd);
    }
    let tmp = std::env::temp_dir();
    if let Ok(canon_tmp) = fs::canonicalize(&tmp) {
        host_bases.push(canon_tmp);
    }
    host_bases.push(tmp);
    host_bases
}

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
/// ancestor symbolic-link target or canonicalized prefix against pre-collected
/// host reference bases.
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
    // common leading component prefix shared between target and host_bases
    // (current_dir and temp_dir, in both raw and canonicalized form). Every
    // divergent Component::Normal segment after that shared ancestor prefix—
    // both intermediate directories and the leaf directory—is validated through
    // validate_portable_path_component, closing out-of-tree absolute symlinks
    // (such as <root>/AUX/subdir from <root>/ws or disjoint /opt/AUX/subdir)
    // without policing pre-existing OS root/home prefixes.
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

    // If an explicit uncanonicalized absolute link target contains '..' segments
    // after the shared host-base prefix (for example, /root/ws/../AUX/subdir),
    // back start_idx up by the deepest net upward ParentDir climb so every
    // traversed workspace segment and divergent target segment is validated.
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
    let start_idx = if min_depth < 0 {
        best_shared_len.saturating_sub((-min_depth) as usize)
    } else {
        best_shared_len
    };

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

    // When target itself equals or is an ancestor prefix of a host base (so
    // start_idx == target_comps.len(), such as an explicit symlink directly
    // targeting a directory named AUX that happens to be an ancestor of
    // current_dir), still validate target's own leaf basename when requested.
    if validate_leaf_even_if_base_prefix && start_idx >= target_comps.len() {
        if let Some(leaf_os) = target.file_name() {
            let leaf = leaf_os.to_str().ok_or_else(|| {
                format!(
                    "{label}: symbolic-link target '{}' contains non-UTF-8 component",
                    sanitize_for_diagnostic(raw_str)
                )
            })?;
            validate_portable_path_component(leaf, label)?;
        }
    }

    Ok(())
}

/// Inspect an existing symbolic-link ancestor component along an output path:
/// 1. Verify via fs::metadata that the symbolic link resolves to an existing
///    directory (failing closed immediately on dangling symlinks, cyclic links,
///    or symlinks to files/devices before any external toolchain runs).
/// 2. Walk the fs::read_link hop chain under a shared [MAX_ANCESTOR_SYMLINK_HOPS]
///    budget, validating every hop's divergent target components and canonicalizing
///    progressive component prefixes of next_path (plus inspecting any divergent
///    proper-prefix symbolic links) so multi-segment indirect boomerang chains
///    transiting through Windows-reserved or non-portable directories fail closed
///    even when their final destination directory is clean-named.
/// 3. Validate the fully canonicalized ancestor directory delta so multi-hop
///    indirect symlinks cannot bypass portable component checks.
fn inspect_ancestor_symlink(
    ancestor: &Path,
    safe_display: &str,
    label: &str,
) -> Result<(), String> {
    let top_safe_anc = sanitize_for_diagnostic(&ancestor.to_string_lossy());
    let host_bases = collect_host_reference_bases();
    let mut remaining_hops: usize = MAX_ANCESTOR_SYMLINK_HOPS;
    inspect_ancestor_symlink_with_budget(
        ancestor,
        &top_safe_anc,
        safe_display,
        label,
        &host_bases,
        true,
        &mut remaining_hops,
    )
}

/// Recursive bounded worker for [inspect_ancestor_symlink] sharing a single
/// total symbolic-link hop budget across direct hop chains and intermediate
/// proper-prefix symbolic links encountered along multi-segment targets.
fn inspect_ancestor_symlink_with_budget(
    ancestor: &Path,
    top_safe_anc: &str,
    safe_display: &str,
    label: &str,
    host_bases: &[PathBuf],
    validate_leaf_if_base_prefix: bool,
    remaining_hops: &mut usize,
) -> Result<(), String> {
    match fs::metadata(ancestor) {
        Ok(resolved_meta) => {
            if !resolved_meta.is_dir() {
                return Err(format!(
                    "{label}: parent component '{top_safe_anc}' of output path '{safe_display}' is not a directory"
                ));
            }
        }
        Err(_) => {
            return Err(format!(
                "{label}: parent component '{top_safe_anc}' of output path '{safe_display}' is a dangling or broken symbolic link, not a directory"
            ));
        }
    }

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
            validate_leaf_if_base_prefix,
            host_bases,
            label,
        )?;

        let next_path = if link_target.is_absolute() {
            link_target
        } else {
            current_link
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."))
                .join(&link_target)
        };

        // Canonicalize and validate every progressive component prefix of
        // next_path (skipping bare drive prefixes and root separators) so a
        // multi-segment indirect boomerang symlink (for example,
        // ../ind_hop_a/escape_back_clean/subdir where ind_hop_a -> AUX and
        // AUX/escape_back_clean -> <root>/portable_out) fails closed on the
        // intermediate <root>/AUX transit prefix before escaping back out.
        // Also inspect any divergent proper-prefix component that is itself a
        // symbolic link so multi-hop nested escape links cannot hide an
        // intermediate reserved segment behind single-step canonicalization.
        let next_comps: Vec<Component<'_>> = next_path.components().collect();
        let mut prefix = PathBuf::new();
        for (idx, comp) in next_comps.iter().enumerate() {
            prefix.push(comp.as_os_str());
            if matches!(comp, Component::Prefix(_) | Component::RootDir) {
                continue;
            }
            if let Ok(canon_prefix) = fs::canonicalize(&prefix) {
                validate_resolved_symlink_target_path_with_bases(
                    &canon_prefix,
                    true,
                    false,
                    host_bases,
                    label,
                )?;
            }
            let is_proper_prefix = idx + 1 < next_comps.len();
            if is_proper_prefix && !host_bases.iter().any(|base| base.starts_with(&prefix)) {
                if let Ok(prefix_meta) = fs::symlink_metadata(&prefix) {
                    if prefix_meta.file_type().is_symlink() {
                        inspect_ancestor_symlink_with_budget(
                            &prefix,
                            top_safe_anc,
                            safe_display,
                            label,
                            host_bases,
                            false,
                            remaining_hops,
                        )?;
                    }
                }
            }
        }

        match fs::symlink_metadata(&next_path) {
            Ok(next_meta) if next_meta.file_type().is_symlink() => {
                current_link = next_path;
            }
            _ => break,
        }
    }

    if let Ok(canon_anc) = fs::canonicalize(ancestor) {
        validate_resolved_symlink_target_path_with_bases(
            &canon_anc,
            true,
            validate_leaf_if_base_prefix,
            host_bases,
            label,
        )?;
    }

    Ok(())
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
        for ancestor in self.path.ancestors().skip(1) {
            if ancestor.as_os_str().is_empty() {
                break;
            }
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
        is_windows_reserved_device_stem, sanitize_for_diagnostic, validate_portable_path_component,
        validate_resolved_symlink_target_path, ValidatedOutputPath, ADVERSARIAL_OUTPUT_PATH_MATRIX,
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

            // 5. Positive control: equivalent multi-segment indirect boomerang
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
}
