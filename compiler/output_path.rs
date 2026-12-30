//! Cross-platform output path safety boundary (ValidatedOutputPath) and shared
//! adversarial path matrix (Issue #267).
//!
//! Enforces portable filesystem and archive path hygiene across all host
//! operating systems (Linux, macOS, and Windows — never gated behind
//! target_os = "windows") before invoking external toolchains or staging any
//! temporary sibling files on disk:
//! - Rejects empty paths, non-UTF-8 paths, paths exceeding [MAX_OUTPUT_PATH_BYTES],
//!   paths ending with directory separators or "." / ".." directory components,
//!   and Win32 device-namespace prefixes (\\.\...).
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
//!   rejects paths whose nearest existing ancestor is not a directory.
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

/// Validated cross-platform destination file path witness.
///
/// The inner [PathBuf] is private so downstream atomic staging and commit
/// routines can require a &ValidatedOutputPath witness at compile time,
/// guaranteeing that every user-supplied or stem-derived output path passes
/// component, reserved-device, control-byte, and non-regular-destination checks
/// before external tools run or temporary sibling files are created.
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

        for comp in candidate.components() {
            match comp {
                Component::Prefix(prefix_comp) => {
                    last_was_normal = false;
                    match prefix_comp.kind() {
                        Prefix::Disk(_) | Prefix::VerbatimDisk(_) => {}
                        Prefix::DeviceNS(_) => {
                            return Err(format!(
                                "{label}: output path '{safe_raw}' targets forbidden Windows device namespace"
                            ));
                        }
                        Prefix::UNC(server, share) | Prefix::VerbatimUNC(server, share) => {
                            let srv = server.to_str().ok_or_else(|| {
                                format!("{label}: output path '{safe_raw}' contains non-UTF-8 UNC server")
                            })?;
                            let shr = share.to_str().ok_or_else(|| {
                                format!("{label}: output path '{safe_raw}' contains non-UTF-8 UNC share")
                            })?;
                            validate_portable_path_component(srv, label)?;
                            validate_portable_path_component(shr, label)?;
                        }
                        Prefix::Verbatim(seg_os) => {
                            let seg = seg_os.to_str().ok_or_else(|| {
                                format!("{label}: output path '{safe_raw}' contains non-UTF-8 verbatim prefix")
                            })?;
                            validate_portable_path_component(seg, label)?;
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

    /// Re-verify that the destination does not resolve to an existing non-regular
    /// filesystem object (directory, symbolic link, FIFO, socket, or device node)
    /// and that its nearest existing ancestor is a directory.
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
                Ok(())
            }
            Err(err) => {
                for ancestor in self.path.ancestors().skip(1) {
                    if ancestor.as_os_str().is_empty() {
                        break;
                    }
                    if let Ok(anc_meta) = fs::metadata(ancestor) {
                        if !anc_meta.is_dir() {
                            let safe_anc = sanitize_for_diagnostic(&ancestor.to_string_lossy());
                            return Err(format!(
                                "{label}: parent component '{safe_anc}' of output path '{safe_display}' is not a directory"
                            ));
                        }
                        break;
                    }
                }
                if err.kind() == std::io::ErrorKind::NotFound {
                    Ok(())
                } else {
                    // When an intermediate path component is a regular file on Unix,
                    // symlink_metadata returns ENOTDIR (detected above by the
                    // ancestor check). Surface any other metadata inspection error
                    // (such as permission denied) fail-closed.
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
    /// Candidate relative output or archive path string under test.
    pub rel_path: &'static str,
    /// Required diagnostic substring proving rejection came from path validation.
    pub expected_reason_substring: &'static str,
    /// True when rel_path embeds an interior 0x00 NUL byte (exercised by all
    /// in-process Rust API and ZIP binary validators; skipped only when spawning
    /// OS child processes because execve / CreateProcessW forbid NUL in argv).
    pub contains_nul_byte: bool,
}

/// Canonical shared table-driven adversarial path matrix covering bare reserved
/// DOS stems, extension forms (.exe, .elf, .tie, .bin, .uf2, .ll, .c, .dll, .so,
/// compound extensions), mixed case, trailing spaces and dots (both component-
/// final and pre-extension forms such as "CON .exe"), invalid Win32 / FAT
/// characters, control / ANSI / backtick bytes, and reserved parent directory
/// segments ("AUX/out.exe").
#[doc(hidden)]
pub const ADVERSARIAL_OUTPUT_PATH_MATRIX: &[AdversarialOutputPathCase] = &[
    // 1. Bare reserved DOS device stems.
    AdversarialOutputPathCase {
        id: "bare_con",
        rel_path: "CON",
        expected_reason_substring: "Windows reserved device name 'CON'",
        contains_nul_byte: false,
    },
    AdversarialOutputPathCase {
        id: "bare_nul",
        rel_path: "NUL",
        expected_reason_substring: "Windows reserved device name 'NUL'",
        contains_nul_byte: false,
    },
    AdversarialOutputPathCase {
        id: "bare_aux",
        rel_path: "AUX",
        expected_reason_substring: "Windows reserved device name 'AUX'",
        contains_nul_byte: false,
    },
    AdversarialOutputPathCase {
        id: "bare_prn",
        rel_path: "PRN",
        expected_reason_substring: "Windows reserved device name 'PRN'",
        contains_nul_byte: false,
    },
    AdversarialOutputPathCase {
        id: "bare_com1",
        rel_path: "COM1",
        expected_reason_substring: "Windows reserved device name 'COM1'",
        contains_nul_byte: false,
    },
    AdversarialOutputPathCase {
        id: "bare_lpt9",
        rel_path: "LPT9",
        expected_reason_substring: "Windows reserved device name 'LPT9'",
        contains_nul_byte: false,
    },
    AdversarialOutputPathCase {
        id: "bare_conin_dollar",
        rel_path: "CONIN$",
        expected_reason_substring: "Windows reserved device name 'CONIN$'",
        contains_nul_byte: false,
    },
    AdversarialOutputPathCase {
        id: "bare_conout_dollar",
        rel_path: "CONOUT$",
        expected_reason_substring: "Windows reserved device name 'CONOUT$'",
        contains_nul_byte: false,
    },
    // 2. Extension-qualified reserved stems across all Bowfin artifact extensions.
    AdversarialOutputPathCase {
        id: "ext_con_exe",
        rel_path: "CON.exe",
        expected_reason_substring: "Windows reserved device name 'CON'",
        contains_nul_byte: false,
    },
    AdversarialOutputPathCase {
        id: "ext_nul_elf",
        rel_path: "NUL.elf",
        expected_reason_substring: "Windows reserved device name 'NUL'",
        contains_nul_byte: false,
    },
    AdversarialOutputPathCase {
        id: "ext_aux_tie",
        rel_path: "AUX.tie",
        expected_reason_substring: "Windows reserved device name 'AUX'",
        contains_nul_byte: false,
    },
    AdversarialOutputPathCase {
        id: "ext_com1_bin",
        rel_path: "COM1.bin",
        expected_reason_substring: "Windows reserved device name 'COM1'",
        contains_nul_byte: false,
    },
    AdversarialOutputPathCase {
        id: "ext_lpt1_uf2",
        rel_path: "LPT1.uf2",
        expected_reason_substring: "Windows reserved device name 'LPT1'",
        contains_nul_byte: false,
    },
    AdversarialOutputPathCase {
        id: "ext_prn_multi_dot",
        rel_path: "PRN.stage.ll",
        expected_reason_substring: "Windows reserved device name 'PRN'",
        contains_nul_byte: false,
    },
    // 3. Mixed-case reserved stems.
    AdversarialOutputPathCase {
        id: "mixed_case_con_exe",
        rel_path: "cOn.exe",
        expected_reason_substring: "Windows reserved device name 'CON'",
        contains_nul_byte: false,
    },
    AdversarialOutputPathCase {
        id: "mixed_case_nul_elf",
        rel_path: "nUl.elf",
        expected_reason_substring: "Windows reserved device name 'NUL'",
        contains_nul_byte: false,
    },
    AdversarialOutputPathCase {
        id: "mixed_case_com9_bin",
        rel_path: "cOm9.bin",
        expected_reason_substring: "Windows reserved device name 'COM9'",
        contains_nul_byte: false,
    },
    AdversarialOutputPathCase {
        id: "mixed_case_conout_tie",
        rel_path: "CoNoUt$.tie",
        expected_reason_substring: "Windows reserved device name 'CONOUT$'",
        contains_nul_byte: false,
    },
    // 4. Trailing spaces and trailing dots (both pre-extension and component-final).
    AdversarialOutputPathCase {
        id: "pre_ext_space_con",
        rel_path: "CON .exe",
        expected_reason_substring: "Windows reserved device name 'CON'",
        contains_nul_byte: false,
    },
    AdversarialOutputPathCase {
        id: "pre_ext_dots_nul",
        rel_path: "NUL..elf",
        expected_reason_substring: "Windows reserved device name 'NUL'",
        contains_nul_byte: false,
    },
    AdversarialOutputPathCase {
        id: "trailing_space_leaf",
        rel_path: "firmware.bin ",
        expected_reason_substring: "trailing space or dot",
        contains_nul_byte: false,
    },
    AdversarialOutputPathCase {
        id: "trailing_dot_leaf",
        rel_path: "firmware.uf2.",
        expected_reason_substring: "trailing space or dot",
        contains_nul_byte: false,
    },
    AdversarialOutputPathCase {
        id: "trailing_space_parent_dir",
        rel_path: "build_dir /out.elf",
        expected_reason_substring: "trailing space or dot",
        contains_nul_byte: false,
    },
    AdversarialOutputPathCase {
        id: "trailing_dot_parent_dir",
        rel_path: "build_dir./out.tie",
        expected_reason_substring: "trailing space or dot",
        contains_nul_byte: false,
    },
    // 5. Invalid Win32 / FAT filename characters (< > : " | ? *).
    AdversarialOutputPathCase {
        id: "win32_lt",
        rel_path: "bad<out.exe",
        expected_reason_substring: "forbidden character '<'",
        contains_nul_byte: false,
    },
    AdversarialOutputPathCase {
        id: "win32_gt",
        rel_path: "bad>out.elf",
        expected_reason_substring: "forbidden character '>'",
        contains_nul_byte: false,
    },
    AdversarialOutputPathCase {
        id: "win32_colon_ads",
        rel_path: "out.exe:stream",
        expected_reason_substring: "forbidden character ':'",
        contains_nul_byte: false,
    },
    AdversarialOutputPathCase {
        id: "win32_quote",
        rel_path: "bad\"out.tie",
        expected_reason_substring: "forbidden character '\"'",
        contains_nul_byte: false,
    },
    AdversarialOutputPathCase {
        id: "win32_pipe",
        rel_path: "bad|out.bin",
        expected_reason_substring: "forbidden character '|'",
        contains_nul_byte: false,
    },
    AdversarialOutputPathCase {
        id: "win32_question",
        rel_path: "bad?out.uf2",
        expected_reason_substring: "forbidden character '?'",
        contains_nul_byte: false,
    },
    AdversarialOutputPathCase {
        id: "win32_asterisk",
        rel_path: "bad*out.exe",
        expected_reason_substring: "forbidden character '*'",
        contains_nul_byte: false,
    },
    AdversarialOutputPathCase {
        id: "win32_with_backtick_sanitized",
        rel_path: "bad\x60<out.exe",
        expected_reason_substring: "forbidden character '<'",
        contains_nul_byte: false,
    },
    // 6. NUL, ASCII C0 control, DEL, and ANSI/C1 escape sequences.
    AdversarialOutputPathCase {
        id: "control_nul",
        rel_path: "bad\0out.exe",
        expected_reason_substring: "forbidden control character U+0000",
        contains_nul_byte: true,
    },
    AdversarialOutputPathCase {
        id: "control_bell",
        rel_path: "bad\x07out.elf",
        expected_reason_substring: "forbidden control character U+0007",
        contains_nul_byte: false,
    },
    AdversarialOutputPathCase {
        id: "control_ansi_esc",
        rel_path: "bad\x1b[31mspoof.tie",
        expected_reason_substring: "forbidden control character U+001B",
        contains_nul_byte: false,
    },
    AdversarialOutputPathCase {
        id: "control_unit_sep",
        rel_path: "bad\x1fout.bin",
        expected_reason_substring: "forbidden control character U+001F",
        contains_nul_byte: false,
    },
    AdversarialOutputPathCase {
        id: "control_del",
        rel_path: "bad\x7fout.uf2",
        expected_reason_substring: "forbidden control character U+007F",
        contains_nul_byte: false,
    },
    AdversarialOutputPathCase {
        id: "control_c1_csi",
        rel_path: "bad\u{009b}31mc1.exe",
        expected_reason_substring: "forbidden control character U+009B",
        contains_nul_byte: false,
    },
    // 7. Reserved parent directory segments.
    AdversarialOutputPathCase {
        id: "parent_aux_dir",
        rel_path: "AUX/out.exe",
        expected_reason_substring: "Windows reserved device name 'AUX'",
        contains_nul_byte: false,
    },
    AdversarialOutputPathCase {
        id: "parent_nested_lpt1_dir",
        rel_path: "sub/lpt1/out.elf",
        expected_reason_substring: "Windows reserved device name 'LPT1'",
        contains_nul_byte: false,
    },
    AdversarialOutputPathCase {
        id: "parent_com1_ext_dir",
        rel_path: "COM1.dir/out.tie",
        expected_reason_substring: "Windows reserved device name 'COM1'",
        contains_nul_byte: false,
    },
    AdversarialOutputPathCase {
        id: "parent_prn_space_dir",
        rel_path: "PRN .dir/out.uf2",
        expected_reason_substring: "Windows reserved device name 'PRN'",
        contains_nul_byte: false,
    },
];

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::{
        is_windows_reserved_device_stem, sanitize_for_diagnostic, validate_portable_path_component,
        ValidatedOutputPath, ADVERSARIAL_OUTPUT_PATH_MATRIX, MAX_OUTPUT_PATH_BYTES,
        WINDOWS_RESERVED_DEVICE_STEMS,
    };

    static TEST_SEQ: AtomicU64 = AtomicU64::new(0);

    //Verify every row of ADVERSARIAL_OUTPUT_PATH_MATRIX, exhaustive COM1..=COM9
    //and LPT1..=LPT9 device stems, all C0/DEL/C1 control characters, directory-
    //syntax and non-regular destinations, diagnostic sanitization (zero raw
    //control or 0x60 bytes), and valid near-miss positive controls.
    #[test]
    fn validated_output_path_enforces_shared_adversarial_matrix_and_non_regular_guards() {
        // 1. Run every row of the shared adversarial matrix through both
        //    ValidatedOutputPath::new and component validation.
        assert!(ADVERSARIAL_OUTPUT_PATH_MATRIX.len() >= 40);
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

        // 4. Reject empty, overlong, directory-syntax, root, ".", and ".." paths.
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
        //    regular-file, Unix symlink, and Unix FIFO) fail closed, while an
        //    existing regular file remains eligible for atomic replacement.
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
}
