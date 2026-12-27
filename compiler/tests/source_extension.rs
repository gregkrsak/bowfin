//! Explicit M3 corpus expectations and canonical .bow CLI source-extension controls.
//! Filenames and fences grant no language, profile, or execution authority.
use bowfin_compiler::{compile_source, execution, mir, trusted, verify, FrontendError};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::atomic::{AtomicUsize, Ordering},
};

const COMMANDS: [&str; 1] = [env!("CARGO_BIN_EXE_bowfin")];
const UNSELECTED_ACCEPTED: [&str; 37] = [
    "battery",
    "battery_ok",
    "borrow_values",
    "conditional_value",
    "contextual_range_literals",
    "copy_field_assignment",
    "deref_mutation",
    "early_return",
    "early_return_move",
    "explicit_effects",
    "if_control_flow",
    "local_reassignment",
    "move_values",
    "multiple_field_records",
    "no_value_functions",
    "ordinary_records",
    "ordinary_run",
    "owned_replacement",
    "path_sensitive_borrowing",
    "reference_field_assignment",
    "reference_field_reads",
    "result_handling",
    "result_propagation",
    "value_flow",
    "while_break",
    "while_break_nested",
    "while_carried_mutable",
    "while_carried_nested",
    "while_carried_shared",
    "while_continue",
    "while_continue_nested",
    "while_copy",
    "while_iteration_borrow",
    "while_iteration_move",
    "while_iteration_move_borrow",
    "while_iteration_mut_borrow",
    "while_nested",
];

// These causes come from the source witnesses and their accepted boundaries,
// not from running an old or new interpreter and copying its observed result.
const FRONTEND_REJECTED: [(&str, &str, &str); 30] = [
    (
        "borrow_fail",
        "ownership",
        "cannot move ticket while it is shared-borrowed",
    ),
    (
        "conditional_value_move_fail",
        "ownership",
        "may have been moved on a previous control-flow path",
    ),
    (
        "contextual_range_literal_fail",
        "type",
        "literal outside named range Percent",
    ),
    (
        "copy_field_assignment_fail",
        "ownership",
        "cannot assign working.charge while it is borrowed",
    ),
    (
        "deref_mutation_fail",
        "ownership",
        "cannot replace non-Copy value Ticket",
    ),
    (
        "early_return_recurrent_fail",
        "ownership",
        "cannot assign owned while it is borrowed",
    ),
    ("effects", "lex", "unexpected character '#'"),
    ("explicit_effects_fail", "effects", "unadmitted effect io"),
    (
        "if_move_fail",
        "ownership",
        "may have been moved on a previous control-flow path",
    ),
    (
        "local_reassignment_borrow_fail",
        "ownership",
        "cannot assign current while it is borrowed",
    ),
    ("move_fail", "ownership", "use of moved value ticket"),
    (
        "multiple_field_record_move_fail",
        "ownership",
        "use of moved value ticket",
    ),
    (
        "no_value_call_fail",
        "ownership",
        "use of moved value ticket",
    ),
    (
        "no_value_recurrent_fail",
        "ownership",
        "cannot assign owned while it is borrowed",
    ),
    (
        "ordinary_record_condition_fail",
        "ownership",
        "record construction is unsupported in recurring while conditions",
    ),
    (
        "ordinary_record_move_fail",
        "ownership",
        "use of moved value battery",
    ),
    (
        "path_sensitive_borrowing_fail",
        "ownership",
        "cannot create exclusive borrow of owned while shared borrow is active",
    ),
    (
        "reference_field_assignment_fail",
        "ownership",
        "use of moved value access",
    ),
    (
        "reference_field_reads_fail",
        "ownership",
        "cannot assign working.health while it is borrowed",
    ),
    (
        "result_propagation_mismatch",
        "type",
        "or return failure payload type mismatch",
    ),
    (
        "result_unhandled_fail",
        "ownership",
        "unresolved Result outcome pending",
    ),
    (
        "while_break_recurrent_fail",
        "ownership",
        "cannot assign value while it is borrowed",
    ),
    (
        "while_carried_move_fail",
        "ownership",
        "cannot move pre-existing non-Copy value ticket in while loop",
    ),
    (
        "while_carried_reference_fail",
        "ownership",
        "cannot move loop-carried mutable reference access",
    ),
    (
        "while_continue_recurrent_fail",
        "ownership",
        "cannot assign value while it is borrowed",
    ),
    (
        "while_move_fail",
        "ownership",
        "cannot move pre-existing non-Copy value ticket in while loop",
    ),
    (
        "while_nested_carried_move_fail",
        "ownership",
        "cannot move pre-existing non-Copy value outer in while loop",
    ),
    (
        "while_nested_reference_fail",
        "ownership",
        "cannot move loop-carried mutable reference access",
    ),
    (
        "while_recurrent_borrow_fail",
        "ownership",
        "cannot assign owned while it is borrowed",
    ),
    (
        "while_reference_fail",
        "ownership",
        "cannot move loop-carried mutable reference access",
    ),
];

const PROOF_REJECTED: [(&str, usize, usize, &str); 3] = [
    (
        "battery_body_fail",
        0,
        0,
        "postcondition cannot be established",
    ),
    ("battery_fail", 1, 0, "precondition cannot be established"),
    (
        "battery_sequence_fail",
        1,
        1,
        "precondition cannot be established",
    ),
];
const SELECTED: [(&str, &str, Option<&str>); 5] = [
    ("sensor_finish", "sample", None),
    (
        "sensor_finish_live_loan_fail",
        "sample",
        Some("cannot move sensor while it is shared-borrowed"),
    ),
    (
        "sensor_finish_reuse_fail",
        "sample",
        Some("use of moved value sensor"),
    ),
    ("sentinel", "monitor", None),
    ("trusted_sensor", "sample", None),
];

fn examples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples")
}

fn source(name: &str) -> String {
    fs::read_to_string(examples().join(format!("{name}.bow"))).unwrap()
}

fn strip_line_comment(raw_line: &str) -> &str {
    match raw_line.find("//") {
        Some(pos) => &raw_line[..pos],
        None => raw_line,
    }
}

fn comment_slice_has_alnum_prose(comment_slice: &str) -> bool {
    let body = comment_slice.trim_start_matches(|ch: char| ch == '/' || ch.is_whitespace());
    body.bytes().any(|b| b.is_ascii_alphanumeric())
}

fn has_line_comment(text: &str) -> bool {
    for raw_line in text.lines() {
        let Some(pos) = raw_line.find("//") else {
            continue;
        };
        let prefix = &raw_line[..pos];
        if prefix.contains('"') || prefix.contains("/*") {
            continue;
        }
        if comment_slice_has_alnum_prose(&raw_line[pos..]) {
            return true;
        }
    }
    false
}

fn is_standalone_prose_comment_line(raw_line: &str) -> bool {
    let Some(pos) = raw_line.find("//") else {
        return false;
    };
    let prefix = &raw_line[..pos];
    if !prefix.trim().is_empty() || prefix.contains('"') || prefix.contains("/*") {
        return false;
    }
    comment_slice_has_alnum_prose(&raw_line[pos..])
}

fn is_attribute_line(raw_line: &str) -> bool {
    let code = strip_line_comment(raw_line).trim();
    code.starts_with("#[") && code.ends_with(']')
}

fn find_comment_structure_violation(file_name: &str, text: &str) -> Option<String> {
    let lines: Vec<&str> = text.lines().collect();
    if lines.is_empty() || !is_standalone_prose_comment_line(lines[0]) {
        return Some(format!(
            "examples/{file_name}:1: line 1 must start a genuine // prose header comment"
        ));
    }

    let mut header_end = 1;
    while header_end < lines.len() && is_standalone_prose_comment_line(lines[header_end]) {
        header_end += 1;
    }
    if header_end >= lines.len() || !lines[header_end].trim().is_empty() {
        let err_line = (header_end + 1).min(lines.len());
        return Some(format!(
            "examples/{file_name}:{err_line}: top-of-file // header comment must be followed by a blank line"
        ));
    }
    if !lines[header_end + 1..]
        .iter()
        .any(|line| !strip_line_comment(line).trim().is_empty())
    {
        return Some(format!(
            "examples/{file_name}:{}: missing declaration or code after top-of-file // header",
            header_end + 1
        ));
    }

    let mut brace_depth: usize = 0;
    let mut in_decl_header = false;

    for (offset, raw_line) in lines[header_end + 1..].iter().enumerate() {
        let line_idx = header_end + 1 + offset;
        let line_no = line_idx + 1;
        let code = strip_line_comment(raw_line);
        let bytes = code.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            match bytes[i] {
                b'{' => {
                    brace_depth += 1;
                    in_decl_header = false;
                    i += 1;
                }
                b'}' => {
                    brace_depth = brace_depth.saturating_sub(1);
                    i += 1;
                }
                b';' => {
                    if brace_depth == 0 {
                        in_decl_header = false;
                    }
                    i += 1;
                }
                b if b.is_ascii_alphabetic() || b == b'_' => {
                    let start = i;
                    i += 1;
                    while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_')
                    {
                        i += 1;
                    }
                    let ident = &code[start..i];
                    if brace_depth == 0
                        && !in_decl_header
                        && matches!(
                            ident,
                            "type"
                                | "record"
                                | "function"
                                | "fn"
                                | "verified"
                                | "public"
                                | "pub"
                                | "module"
                                | "mod"
                                | "implementation"
                                | "impl"
                                | "constant"
                                | "const"
                        )
                    {
                        in_decl_header = true;
                        let has_preceding_code_on_line = !code[..start].trim().is_empty();
                        let mut j = line_idx - 1;
                        while j > header_end && is_attribute_line(lines[j]) {
                            j -= 1;
                        }
                        if has_preceding_code_on_line
                            || j <= header_end
                            || !is_standalone_prose_comment_line(lines[j])
                        {
                            return Some(format!(
                                "examples/{file_name}:{line_no}: top-level {ident} declaration missing immediately preceding // prose comment"
                            ));
                        }
                    }
                }
                _ => {
                    i += 1;
                }
            }
        }
    }
    None
}

fn find_compact_keyword_violation(file_name: &str, text: &str) -> Option<String> {
    // Bowfin's lexer has no string literals; strip // line comments only so
    // unclosed quotes in negative lex-fail fixtures cannot mask compact aliases.
    for (line_idx, raw_line) in text.lines().enumerate() {
        let code = match raw_line.find("//") {
            Some(pos) => &raw_line[..pos],
            None => raw_line,
        };
        let bytes = code.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
                let start = i;
                i += 1;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                let ident = &code[start..i];
                if matches!(
                    ident,
                    "fn" | "mut" | "pub" | "mod" | "impl" | "const" | "Err"
                ) {
                    return Some(format!(
                        "examples/{file_name}:{}:{} contains compact keyword alias {ident} (amended BD-014 requires canonical explicit spelling across all public examples)",
                        line_idx + 1,
                        start + 1
                    ));
                }
            } else {
                i += 1;
            }
        }
    }
    None
}

fn collect_nested_sources(subdir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(subdir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if ft.is_symlink() {
            continue;
        }
        if ft.is_dir() {
            collect_nested_sources(&path, out);
        } else if ft.is_file() {
            if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
                if matches!(ext, "bow" | "klx") {
                    out.push(path);
                }
            }
        }
    }
}

fn collect_verified_examples_dir(dir: &Path) -> Result<BTreeSet<String>, String> {
    let mut actual = BTreeSet::new();
    let entries =
        fs::read_dir(dir).map_err(|e| format!("unable to read {}: {e}", dir.display()))?;
    for entry in entries {
        let entry =
            entry.map_err(|e| format!("directory entry error in {}: {e}", dir.display()))?;
        let path = entry.path();
        let file_type = entry
            .file_type()
            .map_err(|e| format!("unable to stat {}: {e}", path.display()))?;
        if file_type.is_symlink() {
            return Err(format!(
                "unexpected symlink in public examples directory: {}",
                path.display()
            ));
        }
        if file_type.is_dir() {
            let mut nested = Vec::new();
            collect_nested_sources(&path, &mut nested);
            nested.sort();
            let detail = if nested.is_empty() {
                String::new()
            } else {
                let joined: Vec<_> = nested.iter().map(|p| p.display().to_string()).collect();
                format!(" (nested source files: {})", joined.join(", "))
            };
            return Err(format!(
                "unexpected subdirectory in public examples directory: {}{}",
                path.display(),
                detail
            ));
        }
        if !file_type.is_file() {
            return Err(format!(
                "unexpected non-regular entry in public examples directory: {}",
                path.display()
            ));
        }
        let name = entry.file_name().into_string().map_err(|_| {
            format!(
                "non-UTF-8 filename in {}: {}",
                dir.display(),
                path.display()
            )
        })?;
        if name.ends_with(".klx") {
            return Err(format!(
                "unexpected legacy .klx file in public examples directory: {}",
                path.display()
            ));
        }
        if !name.ends_with(".bow") {
            return Err(format!(
                "unexpected non-.bow file in public examples directory: {}",
                path.display()
            ));
        }
        actual.insert(name);
    }

    for file_name in &actual {
        let content = fs::read_to_string(dir.join(file_name))
            .map_err(|e| format!("unable to read {}: {e}", dir.join(file_name).display()))?;
        if let Some(violation) = find_compact_keyword_violation(file_name, &content) {
            return Err(violation);
        }
        if let Some(violation) = find_comment_structure_violation(file_name, &content) {
            return Err(violation);
        }
    }
    Ok(actual)
}

fn phase(error: &FrontendError) -> &'static str {
    match error {
        FrontendError::Lex(_) => "lex",
        FrontendError::Parse(_) => "parse",
        FrontendError::Resolve(_) => "resolve",
        FrontendError::Type(_) => "type",
        FrontendError::Ownership(_) => "ownership",
        FrontendError::Effects(_) => "effects",
    }
}

fn invoke(binary: &str, command: &str, path: &Path, extra: &[&str]) -> Output {
    Command::new(binary)
        .arg(command)
        .arg(path)
        .args(extra)
        .output()
        .unwrap()
}

fn assert_result(output: &Output, expected: &str) {
    assert_eq!(output.status.code(), Some(0), "{:?}", output);
    assert_eq!(output.stdout, expected.as_bytes());
    assert!(output.stderr.is_empty());
}

fn assert_commentless_warning(output: &Output, path: &Path) {
    // Match compiler/lint_reporting.rs byte-level backslash escaping so Windows
    // directory separators in temporary test paths compare identically.
    let escaped = path.to_str().unwrap().replace('\\', "\\\\");
    assert_eq!(
        output.stderr,
        format!(
            "warning[commentless-source]: this source file contains no comments\n  --> {escaped}:1:1\nhelp: explain the file's purpose, domain meaning, or important assumptions\n"
        )
        .as_bytes()
    );
}

fn assert_result_with_warning(output: &Output, expected: &str, path: &Path) {
    assert_eq!(output.status.code(), Some(0), "{:?}", output);
    assert_eq!(output.stdout, expected.as_bytes());
    assert_commentless_warning(output, path);
}

fn selected_options<'a>(root: &'a str, scenario: &'a str) -> Vec<&'a str> {
    vec![
        "--function",
        root,
        "--profile",
        "sensor-demo",
        "--scenario",
        scenario,
        "--sensor-limit",
        "1",
        "--max-tokens",
        "2048",
        "--max-frontend-work",
        "10000000000000000",
        "--max-admission-storage",
        "1073741824",
        "--max-diagnostic-storage",
        "4194304",
    ]
}

struct Scratch(PathBuf);
impl Scratch {
    fn new(label: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "bowfin-m3-{label}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn write(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, bytes).unwrap();
        path
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn m3_corpus_frontend_expectations_are_explicit() {
    let declared: Vec<_> = UNSELECTED_ACCEPTED
        .iter()
        .copied()
        .chain(FRONTEND_REJECTED.iter().map(|row| row.0))
        .chain(PROOF_REJECTED.iter().map(|row| row.0))
        .chain(SELECTED.iter().map(|row| row.0))
        .map(|name| format!("{name}.bow"))
        .collect();
    let expected: BTreeSet<_> = declared.iter().cloned().collect();
    assert_eq!(declared.len(), 75);
    assert_eq!(expected.len(), 75, "duplicate corpus expectation");
    let actual = collect_verified_examples_dir(&examples()).unwrap_or_else(|err| panic!("{err}"));
    assert_eq!(
        actual, expected,
        "missing, added, or unmigrated corpus source"
    );

    // Self-test fail-closed scanner invariants (//-only comment stripping, comment presence, flat examples/ layout).
    assert!(find_compact_keyword_violation(
        "quote_smuggle_fail.bow",
        "let bad = \"unclosed; fn smuggled(x: &mut T) { let mut z = Err(x); }\n",
    )
    .is_some());
    for (label, rejected) in [
        ("commentless", "function ok() -> bool { return true; }\n"),
        (
            "bare-slashes",
            "//\nfunction ok() -> bool { return true; }\n",
        ),
        (
            "whitespace-only",
            "//   \t  \nfunction ok() -> bool { return true; }\n",
        ),
        (
            "slashes-only",
            "////\nfunction ok() -> bool { return true; }\n",
        ),
        (
            "punctuation-only",
            "// ---\nfunction ok() -> bool { return true; }\n",
        ),
        (
            "quote-before-slashes",
            "function ok() -> bool {\n    let u = \"https://bowfin.dev\";\n    return true;\n}\n",
        ),
        (
            "block-comment-before-slashes",
            "function ok() -> bool {\n    /* block // prose */\n    return true;\n}\n",
        ),
    ] {
        assert!(!has_line_comment(rejected), "{label}");
        let scratch = Scratch::new(&format!("examples-guard-{label}"));
        scratch.write("vacuous.bow", rejected.as_bytes());
        assert!(
            collect_verified_examples_dir(&scratch.0).is_err(),
            "{label}"
        );
    }
    assert!(has_line_comment(
        "// Leading prose.\nfunction ok() -> bool { return true; }\n"
    ));
    assert!(has_line_comment(
        "function ok() -> bool {\n    return true; // inline prose\n}\n"
    ));
    for (label, rejected, expected_msg) in [
        (
            "missing-top-header",
            "\n// Blank line 1.\n\n// Item comment.\nfunction ok() -> bool { return true; }\n",
            "line 1 must start a genuine // prose header comment",
        ),
        (
            "missing-blank-after-header",
            "// Header prose without blank line.\nfunction ok() -> bool { return true; }\n",
            "top-of-file // header comment must be followed by a blank line",
        ),
        (
            "header-only-no-decl-comment",
            "// Header prose.\n\nfunction ok() -> bool { return true; }\n",
            "top-level function declaration missing immediately preceding // prose comment",
        ),
        (
            "uncommented-second-type",
            "// Header prose.\n\n// First type.\ntype A = range 0..1;\ntype B = range 0..1;\n",
            "top-level type declaration missing immediately preceding // prose comment",
        ),
        (
            "uncommented-record",
            "// Header prose.\n\n// First type.\ntype A = range 0..1;\n\nrecord R { x: A }\n",
            "top-level record declaration missing immediately preceding // prose comment",
        ),
        (
            "uncommented-verified-fn",
            "// Header prose.\n\n// First type.\ntype A = range 0..1;\n\nverified function f(x: A) requires x <= 1 {}\n",
            "top-level verified declaration missing immediately preceding // prose comment",
        ),
        (
            "uncommented-attributed-fn",
            "// Header prose.\n\n#[deny_effects(heap)]\nfunction f() {}\n",
            "top-level function declaration missing immediately preceding // prose comment",
        ),
        (
            "vacuous-decl-comment",
            "// Header prose.\n\n//   \t  \nfunction ok() -> bool { return true; }\n",
            "top-level function declaration missing immediately preceding // prose comment",
        ),
        (
            "two-decls-same-line",
            "// Header prose.\n\n// First type.\ntype A = range 0..1; type B = range 0..1;\n",
            "top-level type declaration missing immediately preceding // prose comment",
        ),
    ] {
        let scratch = Scratch::new(&format!("examples-guard-struct-{label}"));
        scratch.write("incomplete.bow", rejected.as_bytes());
        let err = collect_verified_examples_dir(&scratch.0).unwrap_err();
        assert!(err.contains(expected_msg), "{label}: {err}");
    }
    for (label, accepted) in [
        (
            "full-item-comments",
            "// Header prose.\n\n// Percentage range.\ntype Percent = range 0..100;\n\n// Battery record.\nrecord Battery { charge: Percent }\n\n// Return true.\nfunction ok() -> bool { return true; // inline prose\n}\n",
        ),
        (
            "attributed-item-comments",
            "// Header prose.\n\n// Attributed function.\n#[deny_effects(heap)]\nfunction ok() {}\n",
        ),
    ] {
        let scratch = Scratch::new(&format!("examples-guard-{label}"));
        scratch.write("commented.bow", accepted.as_bytes());
        assert_eq!(
            collect_verified_examples_dir(&scratch.0).unwrap().len(),
            1,
            "{label}"
        );
    }
    const VALID_OK_BOW: &[u8] =
        b"// Valid canonical fixture.\n\n// Return true.\nfunction ok() -> bool { return true; }\n";
    {
        let scratch = Scratch::new("examples-guard-subdir");
        scratch.write("ok.bow", VALID_OK_BOW);
        let sub = scratch.0.join("nested");
        fs::create_dir(&sub).unwrap();
        assert!(collect_verified_examples_dir(&scratch.0)
            .unwrap_err()
            .contains("unexpected subdirectory"));
        fs::write(sub.join("hidden.bow"), VALID_OK_BOW).unwrap();
        let err = collect_verified_examples_dir(&scratch.0).unwrap_err();
        assert!(err.contains("hidden.bow"), "{err}");
    }
    {
        let scratch = Scratch::new("examples-guard-klx");
        scratch.write("ok.bow", VALID_OK_BOW);
        scratch.write("legacy.klx", VALID_OK_BOW);
        assert!(collect_verified_examples_dir(&scratch.0)
            .unwrap_err()
            .contains("unexpected legacy .klx"));
    }

    for name in UNSELECTED_ACCEPTED {
        let program = compile_source(&source(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(
            mir::lower(&program)
                .functions()
                .iter()
                .all(|function| function.validate().is_ok()),
            "{name}"
        );
        let report = verify::verify_report(&program);
        assert!(
            report.diagnostics.is_empty(),
            "{name}: {:?}",
            report.diagnostics
        );
        let expected = match name {
            "battery" => (1, 0),
            "battery_ok" => (1, 1),
            _ => (0, 0),
        };
        assert_eq!(
            (report.functions_proven, report.calls_checked),
            expected,
            "{name}"
        );
    }
    for (name, expected_phase, cause) in FRONTEND_REJECTED {
        let error = compile_source(&source(name)).unwrap_err();
        assert_eq!(phase(&error), expected_phase, "{name}: {error}");
        assert!(error.to_string().contains(cause), "{name}: {error}");
    }
    for (name, proven, calls, cause) in PROOF_REJECTED {
        let program = compile_source(&source(name)).unwrap();
        let report = verify::verify_report(&program);
        assert_eq!(report.functions_proven, proven, "{name}");
        assert_eq!(report.calls_checked, calls, "{name}");
        assert_eq!(report.diagnostics.len(), 1, "{name}");
        assert!(report.diagnostics[0].message.contains(cause), "{name}");
    }
    for (name, root, cause) in SELECTED {
        let selection = trusted::Selection::sensor_demo(
            trusted::Scenario::Sample,
            trusted::Grants::ALL,
            &[root],
        )
        .unwrap();
        let admitted = execution::prepare_execution_with_profile(
            &source(name),
            execution::AdmissionLimits {
                tokens: 2048,
                frontend_work: 10_000_000_000_000_000,
                working_storage: 1_073_741_824,
                diagnostic_storage: 4_194_304,
                ..execution::AdmissionLimits::default()
            },
            &selection,
        );
        if let Some(cause) = cause {
            let Err(error) = admitted else {
                panic!("{name}: expected ownership rejection");
            };
            let execution::ErrorKind::Frontend { phase, message } = error.kind else {
                panic!("{name}: wrong rejection class: {error:?}");
            };
            assert_eq!(phase, "ownership", "{name}");
            assert!(message.contains(cause), "{name}: {message}");
        } else {
            let artifact = admitted.unwrap_or_else(|e| panic!("{name}: {e:?}"));
            assert!(artifact.entry(root).is_ok(), "{name}");
        }
    }
}

#[test]
fn m3_corpus_runs_and_audits_have_independent_outcomes() {
    // Parameterized-only examples are checked above, not granted invented public
    // entry arguments. These are all finite zero-parameter ordinary roots in
    // the accepted non-profile corpus; recursive factories have an explicit stop.
    for (name, root, expected) in [
        (
            "contextual_range_literals",
            "full",
            "Battery { charge: Percent(80), health: Percent(100) }\n",
        ),
        ("explicit_effects", "observe", "Bool(true)\n"),
        ("explicit_effects", "sample", "NoValue\n"),
        ("explicit_effects", "demo", "Bool(true)\n"),
        (
            "ordinary_run",
            "demo",
            "Pair { first: Percent(89), second: Percent(90) }\n",
        ),
        ("ordinary_run", "loop_demo", "Percent(0)\n"),
        (
            "owned_replacement",
            "demo",
            "Reading { value: Percent(59) }\n",
        ),
        ("result_handling", "sample", "Reading(42)\n"),
        ("result_handling", "read_error_code", "ErrorCode(1)\n"),
        ("result_handling", "demo", "Error(ErrorCode(1))\n"),
        ("result_handling", "success_demo", "Reading(42)\n"),
        ("result_propagation", "reading", "Reading(42)\n"),
        ("result_propagation", "problem", "ReadError(1)\n"),
        ("result_propagation", "demo", "Ok(Reading(42))\n"),
        (
            "result_propagation",
            "failure_demo",
            "Error(ReadError(1))\n",
        ),
        ("value_flow", "enabled", "Bool(true)\n"),
    ] {
        for binary in COMMANDS {
            let output = invoke(
                binary,
                "run",
                &examples().join(format!("{name}.bow")),
                &["--function", root],
            );
            assert_result(&output, expected);
        }
    }
    for (name, root, extra, cause) in [
        (
            "ordinary_run",
            "trap_demo",
            &[][..],
            "named-range trap: Percent, inclusive 0..100, computed -101",
        ),
        (
            "while_iteration_move",
            "make_ticket",
            &["--max-call-depth", "4"][..],
            "configured tool limit exhausted: call depth",
        ),
        (
            "while_iteration_move_borrow",
            "fresh_ticket",
            &["--max-call-depth", "4"][..],
            "configured tool limit exhausted: call depth",
        ),
    ] {
        for binary in COMMANDS {
            let mut options = vec!["--function", root];
            options.extend(extra);
            let output = invoke(
                binary,
                "run",
                &examples().join(format!("{name}.bow")),
                &options,
            );
            assert_eq!(output.status.code(), Some(1));
            assert!(output.stdout.is_empty());
            assert!(String::from_utf8(output.stderr).unwrap().contains(cause));
        }
    }
    for binary in COMMANDS {
        for (name, root, scenario, expected) in [
            ("trusted_sensor", "sample", "sample", "Ok(Reading(42))\n"),
            ("trusted_sensor", "sample", "no-sensor", "Error(SensorError(1))\n"),
            ("trusted_sensor", "sample", "no-sample", "Error(SensorError(2))\n"),
            ("sensor_finish", "sample", "sample", "Ok(Sample { reading: Reading(42), finished: FinishReceipt(1) })\n"),
            ("sensor_finish", "sample", "finish-io-failure", "Error(SensorError(3))\n"),
            ("sensor_finish", "sample", "finish-partial-io-failure", "Error(SensorError(3))\n"),
            ("sentinel", "monitor", "critical", "Ok(Report { observations: Count(2), warnings: Count(1), critical: Count(1), peak: Reading(90), disposition: Disposition(2), completed: Count(2) })\n"),
        ] {
            let output = invoke(binary, "run", &examples().join(format!("{name}.bow")), &selected_options(root, scenario));
            assert_result(&output, expected);
        }
        // Derive the expected authority-account compiler prefix dynamically
        // from CARGO_PKG_VERSION so corpus audit checks track manifest bumps
        // automatically while migration_tests.rs retains pinned M1 fixtures.
        let expected_audit_prefix = format!(
            "authority account v1\ntarget=bowfin.ordinary-mir.v1\ncompiler=bowfin-compiler/{}\n",
            env!("CARGO_PKG_VERSION")
        );
        for (name, root, finish) in [
            ("trusted_sensor", "sample", false),
            ("sensor_finish", "sample", true),
            ("sentinel", "monitor", true),
        ] {
            let output = invoke(
                binary,
                "audit",
                &examples().join(format!("{name}.bow")),
                &selected_options(root, "sample"),
            );
            assert_eq!(output.status.code(), Some(0));
            assert!(output.stderr.is_empty());
            let text = String::from_utf8(output.stdout).unwrap();
            assert!(text.starts_with(&expected_audit_prefix));
            assert!(text.contains(&format!("name={root}")));
            assert!(text.contains("cleanup-only-release="));
            assert_eq!(text.contains("possible finish protocol:"), finish);
            assert!(!text.contains("Ok(Report"));
            assert!(!text.ends_with("Error(SensorError(3))\n"));
        }
    }
}

// Assert that a rejected non-.bow CLI invocation fails closed with exit code 2,
// writes nothing to stdout, and emits the exact unsupported-extension diagnostic.
fn assert_rejected_extension_str(output: &Output, raw_path: &str) {
    assert_eq!(output.status.code(), Some(2), "{raw_path}: {output:?}");
    assert!(
        output.stdout.is_empty(),
        "{raw_path}: expected empty stdout on extension rejection"
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        format!(
            "error: unsupported source file extension for '{raw_path}'; Bowfin source files must use the .bow extension\n"
        ),
        "{raw_path}"
    );
}

// Delegate Path-based CLI extension-rejection assertions to the string-path helper.
fn assert_rejected_extension(output: &Output, path: &Path) {
    assert_rejected_extension_str(output, path.to_str().unwrap());
}

// Verify across check, verify, build, run, and audit that canonical .bow paths
// (including multi-dot and leading-dot stems) preserve all M3 command outcomes
// while legacy .klx files containing identical valid Bowfin source bytes fail
// closed with exit code 2 and empty stdout without creating build artifacts.
#[test]
fn m3_legacy_and_canonical_paths_preserve_command_outcomes() {
    let scratch = Scratch::new("canonical-and-legacy");
    for (name, root, expected, profile) in [
        ("ordinary_run", "loop_demo", "Percent(0)\n", false),
        ("trusted_sensor", "sample", "Ok(Reading(42))\n", true),
    ] {
        let bytes = source(name).into_bytes();
        let canonical = scratch.write(&format!("{name}.bow"), &bytes);
        let multi_dot = scratch.write(&format!("{name}.vendor.bow"), &bytes);
        let hidden_stem = scratch.write(&format!(".{name}.bow"), &bytes);
        let legacy = scratch.write(&format!("{name}.klx"), &bytes);
        assert_eq!(fs::read(&canonical).unwrap(), fs::read(&legacy).unwrap());
        let options = if profile {
            selected_options(root, "sample")
        } else {
            vec!["--function", root]
        };
        for binary in COMMANDS {
            for accepted in [&canonical, &multi_dot, &hidden_stem] {
                let current = invoke(binary, "run", accepted, &options);
                assert_result(&current, expected);
            }
            let rejected_run = invoke(binary, "run", &legacy, &options);
            assert_rejected_extension(&rejected_run, &legacy);

            if profile {
                for accepted in [&canonical, &multi_dot, &hidden_stem] {
                    let current = invoke(binary, "audit", accepted, &options);
                    assert_eq!(current.status.code(), Some(0));
                    assert!(current.stderr.is_empty());
                    assert!(String::from_utf8_lossy(&current.stdout)
                        .starts_with("authority account v1\n"));
                }
                let rejected_audit = invoke(binary, "audit", &legacy, &options);
                assert_rejected_extension(&rejected_audit, &legacy);
            } else {
                let emitted_c = scratch.0.join(format!("{name}_accepted.c"));
                let build_ok = invoke(
                    binary,
                    "build",
                    &canonical,
                    &[
                        "--function",
                        root,
                        "--experimental-native",
                        "--emit-c",
                        "-o",
                        emitted_c.to_str().unwrap(),
                    ],
                );
                assert_eq!(build_ok.status.code(), Some(0), "{build_ok:?}");
                assert!(build_ok.stdout.is_empty());
                assert!(build_ok.stderr.is_empty());
                assert!(emitted_c.is_file());

                let never_c = scratch.0.join(format!("{name}_rejected.c"));
                let rejected_build = invoke(
                    binary,
                    "build",
                    &legacy,
                    &[
                        "--function",
                        root,
                        "--experimental-native",
                        "--emit-c",
                        "-o",
                        never_c.to_str().unwrap(),
                    ],
                );
                assert_rejected_extension(&rejected_build, &legacy);
                assert!(!never_c.exists());
            }
        }
    }

    let bytes = source("battery_ok");
    let canonical_proof = scratch.write("proof.bow", bytes.as_bytes());
    let multi_dot_proof = scratch.write("proof.generated.bow", bytes.as_bytes());
    let legacy_proof = scratch.write("proof.klx", bytes.as_bytes());
    for binary in COMMANDS {
        for command in ["check", "verify"] {
            for accepted in [&canonical_proof, &multi_dot_proof] {
                let output = invoke(binary, command, accepted, &[]);
                assert_eq!(output.status.code(), Some(0));
                assert!(output.stderr.is_empty());
                let text = String::from_utf8(output.stdout).unwrap();
                assert!(text.contains(accepted.to_str().unwrap()));
                assert!(text.contains("function bodies proven: 1"));
                assert!(text.contains("calls checked: 1"));
            }
            let rejected = invoke(binary, command, &legacy_proof, &[]);
            assert_rejected_extension(&rejected, &legacy_proof);
        }
    }
}

// Verify that distinct explicit .bow files select their own actual bytes with no
// implicit stem fallback, while non-.bow siblings (.klx, .source, .txt, uppercase
// .BOW, mixed-case .Bow, compound .bow.txt, bare .bow dotfile, trailing-slash
// path, and extensionless plain) fail closed with exit code 2 across all five
// source-accepting CLI subcommands.
#[test]
fn m3_same_stem_and_other_explicit_paths_select_actual_bytes() {
    let scratch = Scratch::new("actual-path");
    let sub = scratch.0.join("alt");
    fs::create_dir(&sub).unwrap();
    let current = scratch.write("same.bow", b"fn demo()->bool{return true;}");
    let multi_dot = scratch.write("same.vendor.bow", b"fn demo()->bool{return false;}");
    let alt_same = sub.join("same.bow");
    fs::write(&alt_same, b"fn demo()->bool{return false;}").unwrap();

    let legacy = scratch.write("same.klx", b"fn demo()->bool{return false;}");
    let other = scratch.write("same.source", b"fn demo()->bool{return false;}");
    let txt = scratch.write("same.txt", b"fn demo()->bool{return false;}");
    // Place uppercase .BOW and mixed-case .Bow fixtures in dedicated subdirectories
    // so case-insensitive filesystems such as Windows NTFS do not overwrite same.bow.
    let upper_dir = scratch.0.join("upper_case");
    let mixed_dir = scratch.0.join("mixed_case");
    fs::create_dir(&upper_dir).unwrap();
    fs::create_dir(&mixed_dir).unwrap();
    let upper = upper_dir.join("same.BOW");
    let mixed = mixed_dir.join("same.Bow");
    fs::write(&upper, b"fn demo()->bool{return false;}").unwrap();
    fs::write(&mixed, b"fn demo()->bool{return false;}").unwrap();
    let compound = scratch.write("same.bow.txt", b"fn demo()->bool{return false;}");
    let bare_dotfile = scratch.write(".bow", b"fn demo()->bool{return false;}");
    let no_suffix = scratch.write("plain", b"fn demo()->bool{return true;}");

    for binary in COMMANDS {
        for (path, expected) in [
            (&current, "Bool(true)\n"),
            (&multi_dot, "Bool(false)\n"),
            (&alt_same, "Bool(false)\n"),
        ] {
            assert_result_with_warning(
                &invoke(binary, "run", path, &["--function", "demo"]),
                expected,
                path,
            );
        }

        for rejected_path in [
            &legacy,
            &other,
            &txt,
            &upper,
            &mixed,
            &compound,
            &bare_dotfile,
            &no_suffix,
        ] {
            for command in ["check", "verify"] {
                let out = invoke(binary, command, rejected_path, &[]);
                assert_rejected_extension(&out, rejected_path);
            }
            let out_run = invoke(binary, "run", rejected_path, &["--function", "demo"]);
            assert_rejected_extension(&out_run, rejected_path);

            let out_audit = invoke(
                binary,
                "audit",
                rejected_path,
                &["--function", "demo", "--profile", "sensor-demo"],
            );
            assert_rejected_extension(&out_audit, rejected_path);

            // Also verify build without -o (including extensionless plain, which
            // must fail on extension validation rather than default output collision).
            let out_build = invoke(
                binary,
                "build",
                rejected_path,
                &[
                    "--function",
                    "demo",
                    "--experimental-native",
                    "--backend",
                    "c",
                ],
            );
            assert_rejected_extension(&out_build, rejected_path);
        }

        // A trailing directory separator after a .bow filename must also fail closed.
        let trailing_sep = format!("{}/", current.display());
        let trailing_out = Command::new(binary)
            .args(["verify", &trailing_sep])
            .output()
            .unwrap();
        assert_rejected_extension_str(&trailing_out, &trailing_sep);
    }

    // Removing same.bow and creating a missing .bow path confirms missing .bow
    // reaches disk open and reports host source-input failure.
    let missing_bow = scratch.0.join("removed.bow");
    for binary in COMMANDS {
        let missing = invoke(binary, "run", &missing_bow, &["--function", "demo"]);
        assert_eq!(missing.status.code(), Some(2));
        assert!(missing.stdout.is_empty());
        assert_eq!(
            missing.stderr,
            b"error: detected host/tool failure: source input\n"
        );
    }
}

// Verify that equal-length .bow paths preserve exact diagnostic spans, missing
// .bow paths report honest filesystem read failures, and missing .klx or other
// non-.bow paths fail closed on the CLI extension check before attempting I/O.
#[test]
fn m3_missing_paths_and_diagnostic_spans_remain_honest() {
    let scratch = Scratch::new("diagnostics");
    let invalid = b"fn bad() -> bool {\n    return missing;\n}\n";
    let first = scratch.write("invalid_a.bow", invalid);
    let second = scratch.write("invalid_b.bow", invalid);
    assert_eq!(first.as_os_str().len(), second.as_os_str().len());
    for binary in COMMANDS {
        for command in ["check", "verify"] {
            let first_output = invoke(binary, command, &first, &[]);
            let second_output = invoke(binary, command, &second, &[]);
            for (path, output) in [(&first, &first_output), (&second, &second_output)] {
                assert_eq!(output.status.code(), Some(1));
                assert!(output.stdout.is_empty());
                let text = std::str::from_utf8(&output.stderr).unwrap();
                assert!(text.contains("error: unknown value missing"));
                assert!(text.contains(&format!("--> {}:2:12", path.display())));
                assert!(text.contains("return missing;"));
            }
            let text = String::from_utf8(first_output.stderr).unwrap();
            let from = first.to_str().unwrap();
            let to = second.to_str().unwrap();
            assert_eq!(text.matches(from).count(), 1);
            // Only this exact supplied-path occurrence may differ. No diagnostic
            // cause, source position, failure or authority field is normalized.
            assert_eq!(text.replacen(from, to, 1).as_bytes(), second_output.stderr);
        }

        let missing_bow = scratch.0.join("missing.bow");
        for command in ["check", "verify"] {
            let output = invoke(binary, command, &missing_bow, &[]);
            assert_eq!(output.status.code(), Some(2));
            assert!(output.stdout.is_empty());
            let text = String::from_utf8(output.stderr).unwrap();
            assert!(text.contains("could not read"));
            assert!(text.contains(missing_bow.to_str().unwrap()));
        }

        for non_bow_name in [
            "missing.klx",
            "missing.source",
            "missing.BOW",
            "missing.bow.txt",
            "missing",
            ".bow",
        ] {
            let missing_non_bow = scratch.0.join(non_bow_name);
            assert!(!missing_non_bow.exists());
            for command in ["check", "verify"] {
                let out = invoke(binary, command, &missing_non_bow, &[]);
                assert_rejected_extension(&out, &missing_non_bow);
            }
            let out_run = invoke(binary, "run", &missing_non_bow, &["--function", "demo"]);
            assert_rejected_extension(&out_run, &missing_non_bow);

            let out_audit = invoke(
                binary,
                "audit",
                &missing_non_bow,
                &["--function", "demo", "--profile", "sensor-demo"],
            );
            assert_rejected_extension(&out_audit, &missing_non_bow);

            let never_ll = scratch.0.join("never_emitted.ll");
            let out_build = invoke(
                binary,
                "build",
                &missing_non_bow,
                &[
                    "--function",
                    "demo",
                    "--experimental-native",
                    "--emit-llvm",
                    "-o",
                    never_ll.to_str().unwrap(),
                ],
            );
            assert_rejected_extension(&out_build, &missing_non_bow);
            assert!(!never_ll.exists());
        }
    }
}

// Verify that equal-length canonical .bow filenames preserve exact output-byte
// and source-byte neighbor boundaries while equal-length non-.bow filenames
// (.klx, .txt, .BOW) fail closed with exit code 2 before source admission.
#[test]
fn m3_equal_length_suffixes_preserve_actual_byte_neighbors() {
    let scratch = Scratch::new("bytes");
    let bytes = source("ordinary_run").into_bytes();
    for accepted_name in ["result_a.bow", "result.1.bow"] {
        let path = scratch.write(accepted_name, &bytes);
        for binary in COMMANDS {
            for (budget, status) in [("10", 0), ("9", 1)] {
                let output = invoke(
                    binary,
                    "run",
                    &path,
                    &["--function", "loop_demo", "--max-output-bytes", budget],
                );
                assert_eq!(output.status.code(), Some(status));
                if status == 0 {
                    assert_result(&output, "Percent(0)\n");
                } else {
                    assert!(output.stdout.is_empty());
                    assert_eq!(
                        output.stderr,
                        b"error: diagnostic rendering allowance exhausted [truncated]\n"
                    );
                }
            }
            let exact = bytes.len().to_string();
            let insufficient = (bytes.len() - 1).to_string();
            assert_result(
                &invoke(
                    binary,
                    "run",
                    &path,
                    &["--function", "loop_demo", "--max-source-bytes", &exact],
                ),
                "Percent(0)\n",
            );
            let short = invoke(
                binary,
                "run",
                &path,
                &[
                    "--function",
                    "loop_demo",
                    "--max-source-bytes",
                    &insufficient,
                ],
            );
            assert_eq!(short.status.code(), Some(1));
            assert!(short.stdout.is_empty());
            assert!(String::from_utf8(short.stderr)
                .unwrap()
                .contains("source bytes"));
        }
    }

    for rejected_name in ["result_a.klx", "result_a.txt", "result_a.BOW"] {
        let path = scratch.write(rejected_name, &bytes);
        for binary in COMMANDS {
            let rejected = invoke(
                binary,
                "run",
                &path,
                &["--function", "loop_demo", "--max-source-bytes", "1"],
            );
            assert_rejected_extension(&rejected, &path);
        }
    }
}
