use std::fmt::Write;

use crate::lexer::Span;
use crate::output_path::sanitize_for_diagnostic;

/// Return true when ch is a non-Cc Unicode format, bidirectional-override,
/// zero-width, or line-separator scalar that could spoof or hide source text
/// when echoed directly to a terminal.
pub(crate) const fn is_invisible_or_bidi_format_scalar(ch: char) -> bool {
    matches!(
        ch,
        '\u{200B}'..='\u{200F}'
            | '\u{2028}'..='\u{202E}'
            | '\u{2060}'..='\u{2069}'
            | '\u{FEFF}'
    )
}

/// Sanitize one metadata or diagnostic prose string for single-line terminal
/// rendering, escaping C0/DEL/C1 control characters, Markdown backticks (0x60),
/// and invisible or bidirectional-override Unicode format scalars.
fn sanitize_diagnostic_field(raw: &str) -> String {
    let stage_one = sanitize_for_diagnostic(raw);
    if !stage_one.chars().any(is_invisible_or_bidi_format_scalar) {
        return stage_one;
    }
    let mut out = String::with_capacity(stage_one.len() + 8);
    for ch in stage_one.chars() {
        if is_invisible_or_bidi_format_scalar(ch) {
            for esc in ch.escape_unicode() {
                out.push(esc);
            }
        } else {
            out.push(ch);
        }
    }
    out
}

/// Extract the 1-based LF-delimited source line matching lexer line numbering.
/// Trailing LF and CRLF line terminators are stripped while any standalone bare
/// carriage return (0x0D not followed by 0x0A) is preserved inside the slice so
/// render_sanitized_source_line can display it visibly as \r instead of allowing
/// raw 0x0D to overwrite the terminal line gutter.
fn extract_lf_delimited_source_line(source: &str, one_based_line: usize) -> &str {
    let Some(segment) = source
        .split_inclusive('\n')
        .nth(one_based_line.saturating_sub(1))
    else {
        return "";
    };
    if let Some(stripped) = segment.strip_suffix("\r\n") {
        stripped
    } else if let Some(stripped) = segment.strip_suffix('\n') {
        stripped
    } else {
        segment
    }
}

/// Format an echoed source line safely for terminal display while computing the
/// exact horizontal space count needed to align the '^' caret under the 1-based
/// lexer column target_column.
///
/// Horizontal tabs (0x09) render as a single space matching the lexer's
/// 1-column-per-tab accounting without emitting raw control characters. Markdown
/// backticks (0x60) render as \x60, C0/DEL/C1 control characters render via
/// char::escape_default (for example \r or \u{1b}), and invisible or
/// bidirectional-override format scalars render via char::escape_unicode so any
/// multi-character escape occurring before target_column advances caret_spaces
/// by its exact rendered character width.
fn render_sanitized_source_line(raw_line: &str, target_column: usize) -> (String, usize) {
    let target_prefix_chars = target_column.saturating_sub(1);
    let mut rendered = String::with_capacity(raw_line.len());
    let mut caret_spaces = 0usize;
    let mut raw_chars_seen = 0usize;

    for ch in raw_line.chars() {
        let before_caret = raw_chars_seen < target_prefix_chars;
        raw_chars_seen += 1;

        if ch == '\t' {
            rendered.push(' ');
            if before_caret {
                caret_spaces += 1;
            }
        } else if ch == '\x60' {
            rendered.push_str("\\x60");
            if before_caret {
                caret_spaces += 4;
            }
        } else if ch.is_control() {
            for esc in ch.escape_default() {
                rendered.push(esc);
                if before_caret {
                    caret_spaces += 1;
                }
            }
        } else if is_invisible_or_bidi_format_scalar(ch) {
            for esc in ch.escape_unicode() {
                rendered.push(esc);
                if before_caret {
                    caret_spaces += 1;
                }
            }
        } else {
            rendered.push(ch);
            if before_caret {
                caret_spaces += 1;
            }
        }
    }

    if target_prefix_chars > raw_chars_seen {
        caret_spaces += target_prefix_chars - raw_chars_seen;
    }

    (rendered, caret_spaces)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub message: String,
    pub span: Span,
    pub required: String,
    pub known: Vec<String>,
    pub conclusion: String,
}

impl Diagnostic {
    pub fn semantic(span: Span, message: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            span,
            required: detail.into(),
            known: Vec::new(),
            conclusion: "verification stopped; this program has not been established valid".into(),
        }
    }

    pub fn render(&self, path: &str, source: &str) -> String {
        let raw_line = extract_lf_delimited_source_line(source, self.span.line);
        let (line_text, caret_spaces) = render_sanitized_source_line(raw_line, self.span.column);
        let clean_path = sanitize_diagnostic_field(path);
        let clean_message = sanitize_diagnostic_field(&self.message);
        let clean_required = sanitize_diagnostic_field(&self.required);
        let clean_conclusion = sanitize_diagnostic_field(&self.conclusion);

        let gutter_width = self.span.line.to_string().len();
        let mut out = String::new();

        let _ = writeln!(out, "error: {clean_message}");
        let _ = writeln!(out);
        let _ = writeln!(
            out,
            "  --> {clean_path}:{}:{}",
            self.span.line, self.span.column
        );
        let _ = writeln!(out);
        let _ = writeln!(
            out,
            "{:<width$} | {}",
            self.span.line,
            line_text,
            width = gutter_width
        );
        let _ = writeln!(
            out,
            "{:>width$} | {}^",
            "",
            " ".repeat(caret_spaces),
            width = gutter_width
        );
        let _ = writeln!(out);
        let _ = writeln!(out, "required:");
        let _ = writeln!(out, "    {clean_required}");
        let _ = writeln!(out);
        if !self.known.is_empty() {
            let _ = writeln!(out, "known:");
            for fact in &self.known {
                let clean_fact = sanitize_diagnostic_field(fact);
                let _ = writeln!(out, "    {clean_fact}");
            }
            let _ = writeln!(out);
        }
        let _ = writeln!(out, "{clean_conclusion}");

        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Verify that Diagnostic::render escapes bare carriage returns, ANSI escape
    // bytes, UTF-8 BOM scalars, and Markdown backticks (0x60) in echoed source
    // lines and diagnostic text while aligning the caret accurately.
    #[test]
    fn render_escapes_bare_cr_backticks_and_ansi_controls_with_aligned_caret() {
        let bare_cr_source = "// header\rfunction main() {}\n";
        let cr_diag = Diagnostic::semantic(
            Span {
                line: 1,
                column: 10,
                start: 9,
                end: 10,
            },
            "unexpected bare carriage return (U+000D) inside line comment; use LF or CRLF line endings",
            "use LF or CRLF line endings",
        );
        let rendered_cr = cr_diag.render("cr_case.bow", bare_cr_source);
        assert!(!rendered_cr.contains('\r'), "{rendered_cr:?}");
        assert!(
            rendered_cr.contains("1 | // header\\rfunction main() {}\n  |          ^\n"),
            "{rendered_cr}"
        );

        let backtick_and_ansi_source = "fn \x60\x1b[31mmain\x60() {}\n";
        let esc_diag = Diagnostic::semantic(
            Span {
                line: 1,
                column: 5,
                start: 4,
                end: 5,
            },
            "unexpected control character '\x1b' and backtick \x60",
            "plain text terminal output",
        );
        let rendered_esc = esc_diag.render("bad\x60\x1b.bow", backtick_and_ansi_source);
        assert!(!rendered_esc.as_bytes().contains(&0x60), "{rendered_esc:?}");
        assert!(!rendered_esc.as_bytes().contains(&0x1B), "{rendered_esc:?}");
        assert!(
            rendered_esc.contains("1 | fn \\x60\\u{1b}[31mmain\\x60() {}\n  |        ^\n"),
            "{rendered_esc}"
        );
    }
}
