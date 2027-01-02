use std::fmt;

use crate::diagnostics::is_invisible_or_bidi_format_scalar;
use crate::output_path::sanitize_for_diagnostic;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub line: usize,
    pub column: usize,
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenKind {
    Ident(String),
    Number(u64),
    Type,
    Range,
    // Reserved qualifier marking an opt-in must-consume record declaration that
    // cannot be implicitly dropped or overwritten on any reachable path.
    Linear,
    Record,
    Verified,
    Fn,
    Return,
    While,
    Continue,
    Break,
    If,
    Else,
    Bool,
    Result,
    Ok,
    Error,
    Match,
    ReservedResult(String),
    Less,
    Greater,
    // Recognized so the parser can emit an explicit unsupported-operator
    // diagnostic with an exact two-character span for greater-than-or-equal
    // comparisons instead of splitting the operator into Greater and Equal.
    GreaterEqual,
    FatArrow,
    Arrow,
    Requires,
    Ensures,
    Let,
    Mut,
    Old,
    True,
    False,
    Not,
    // Recognized so the parser can emit an explicit unsupported-operator
    // diagnostic with an exact two-character span for inequality comparisons
    // instead of splitting the operator into Not and Equal.
    NotEqual,
    AndAnd,
    OrOr,
    Equal,
    EqualEqual,
    LessEqual,
    DotDot,
    MinusEqual,
    Minus,
    // Recognized so the parser can report compound addition assignment as an
    // explicit prototype boundary with an exact two-character span rather than
    // failing in the lexer with an unexpected-character error.
    PlusEqual,
    // Recognized so the parser can report addition and unary plus as explicit
    // prototype boundaries with an exact one-character span rather than failing
    // in the lexer with an unexpected-character error.
    Plus,
    LBrace,
    RBrace,
    LParen,
    RParen,
    Colon,
    Comma,
    Semicolon,
    Amp,
    Star,
    Dot,
    Eof,
}

impl TokenKind {
    /// Return a human-readable plain-text description of an observed token for
    /// parser diagnostics without leaking internal Rust enum names or Markdown
    /// backtick characters.
    pub fn describe(&self) -> String {
        match self {
            Self::Ident(name) => format!("identifier '{}'", sanitize_for_diagnostic(name)),
            Self::Number(value) => format!("integer literal '{value}'"),
            Self::Type => "keyword 'type'".into(),
            Self::Range => "keyword 'range'".into(),
            Self::Linear => "keyword 'linear'".into(),
            Self::Record => "keyword 'record'".into(),
            Self::Verified => "keyword 'verified'".into(),
            Self::Fn => "keyword 'function'".into(),
            Self::Return => "keyword 'return'".into(),
            Self::While => "keyword 'while'".into(),
            Self::Continue => "keyword 'continue'".into(),
            Self::Break => "keyword 'break'".into(),
            Self::If => "keyword 'if'".into(),
            Self::Else => "keyword 'else'".into(),
            Self::Bool => "type 'bool'".into(),
            Self::Result => "type 'Result'".into(),
            Self::Ok => "constructor 'Ok'".into(),
            Self::Error => "constructor 'Error'".into(),
            Self::Match => "keyword 'match'".into(),
            Self::ReservedResult(name) => {
                format!(
                    "reserved Result-family spelling '{}'",
                    sanitize_for_diagnostic(name)
                )
            }
            Self::Less => "'<'".into(),
            Self::Greater => "'>'".into(),
            Self::GreaterEqual => "'>='".into(),
            Self::FatArrow => "'=>'".into(),
            Self::Arrow => "'->'".into(),
            Self::Requires => "keyword 'requires'".into(),
            Self::Ensures => "keyword 'ensures'".into(),
            Self::Let => "keyword 'let'".into(),
            Self::Mut => "keyword 'mutable'".into(),
            Self::Old => "keyword 'old'".into(),
            Self::True => "boolean literal 'true'".into(),
            Self::False => "boolean literal 'false'".into(),
            Self::Not => "'!'".into(),
            Self::NotEqual => "'!='".into(),
            Self::AndAnd => "'&&'".into(),
            Self::OrOr => "'||'".into(),
            Self::Equal => "'='".into(),
            Self::EqualEqual => "'=='".into(),
            Self::LessEqual => "'<='".into(),
            Self::DotDot => "'..'".into(),
            Self::MinusEqual => "'-='".into(),
            Self::Minus => "'-'".into(),
            Self::PlusEqual => "'+='".into(),
            Self::Plus => "'+'".into(),
            Self::LBrace => "'{'".into(),
            Self::RBrace => "'}'".into(),
            Self::LParen => "'('".into(),
            Self::RParen => "')'".into(),
            Self::Colon => "':'".into(),
            Self::Comma => "','".into(),
            Self::Semicolon => "';'".into(),
            Self::Amp => "'&'".into(),
            Self::Star => "'*'".into(),
            Self::Dot => "'.'".into(),
            Self::Eof => "end of file".into(),
        }
    }

    /// Return a human-readable plain-text description of an expected token class
    /// for parser expectation diagnostics without internal Rust enum names.
    pub fn expected_description(&self) -> &'static str {
        match self {
            Self::Ident(_) => "identifier",
            Self::Number(_) => "integer literal",
            Self::Type => "keyword 'type'",
            Self::Range => "keyword 'range'",
            Self::Linear => "keyword 'linear'",
            Self::Record => "keyword 'record'",
            Self::Verified => "keyword 'verified'",
            Self::Fn => "keyword 'function'",
            Self::Return => "keyword 'return'",
            Self::While => "keyword 'while'",
            Self::Continue => "keyword 'continue'",
            Self::Break => "keyword 'break'",
            Self::If => "keyword 'if'",
            Self::Else => "keyword 'else'",
            Self::Bool => "type 'bool'",
            Self::Result => "type 'Result'",
            Self::Ok => "constructor 'Ok'",
            Self::Error => "constructor 'Error'",
            Self::Match => "keyword 'match'",
            Self::ReservedResult(_) => "reserved Result-family keyword",
            Self::Less => "'<'",
            Self::Greater => "'>'",
            Self::GreaterEqual => "'>='",
            Self::FatArrow => "'=>'",
            Self::Arrow => "'->'",
            Self::Requires => "keyword 'requires'",
            Self::Ensures => "keyword 'ensures'",
            Self::Let => "keyword 'let'",
            Self::Mut => "keyword 'mutable'",
            Self::Old => "keyword 'old'",
            Self::True => "boolean literal 'true'",
            Self::False => "boolean literal 'false'",
            Self::Not => "'!'",
            Self::NotEqual => "'!='",
            Self::AndAnd => "'&&'",
            Self::OrOr => "'||'",
            Self::Equal => "'='",
            Self::EqualEqual => "'=='",
            Self::LessEqual => "'<='",
            Self::DotDot => "'..'",
            Self::MinusEqual => "'-='",
            Self::Minus => "'-'",
            Self::PlusEqual => "'+='",
            Self::Plus => "'+'",
            Self::LBrace => "'{'",
            Self::RBrace => "'}'",
            Self::LParen => "'('",
            Self::RParen => "')'",
            Self::Colon => "':'",
            Self::Comma => "','",
            Self::Semicolon => "';'",
            Self::Amp => "'&'",
            Self::Star => "'*'",
            Self::Dot => "'.'",
            Self::Eof => "end of file",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LexError {
    pub message: String,
    pub span: Span,
}

impl fmt::Display for LexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} at {}:{}",
            self.message, self.span.line, self.span.column
        )
    }
}

impl std::error::Error for LexError {}

/// Format an unexpected Unicode scalar value decoded from source[i..] without
/// casting UTF-8 lead bytes as Latin-1 or emitting raw Markdown backticks (0x60),
/// C0/DEL/C1 control characters, or invisible bidirectional-override format bytes.
fn format_unexpected_character_message(ch: char) -> String {
    if ch == '\u{FEFF}' {
        return "unexpected UTF-8 byte order mark (U+FEFF); save the .bow file as UTF-8 without BOM"
            .into();
    }
    if ch == '\x60' {
        return "unexpected character '\\x60' (U+0060)".into();
    }
    if ch.is_control() {
        let escaped: String = ch.escape_default().collect();
        return format!(
            "unexpected control character '{escaped}' (U+{:04X})",
            ch as u32
        );
    }
    if is_invisible_or_bidi_format_scalar(ch) {
        let escaped: String = ch.escape_unicode().collect();
        return format!("unexpected character '{escaped}' (U+{:04X})", ch as u32);
    }
    if ch.is_ascii() {
        return format!("unexpected character '{ch}'");
    }
    format!("unexpected character '{ch}' (U+{:04X})", ch as u32)
}

#[cfg(test)]
thread_local! {
    static SCANS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn with_scan_count<T>(f: impl FnOnce() -> T) -> (T, usize) {
    struct Restore(usize);
    impl Drop for Restore {
        fn drop(&mut self) {
            SCANS.with(|scans| scans.set(self.0));
        }
    }
    let _restore = Restore(SCANS.with(|scans| scans.replace(0)));
    let value = f();
    (value, SCANS.with(std::cell::Cell::get))
}

pub fn lex(source: &str) -> Result<Vec<Token>, LexError> {
    lex_with_comments(source, None).map(|(tokens, _)| tokens)
}
pub(crate) fn reserved_result_family(name: &str) -> Option<&'static str> {
    ["Result", "Ok", "Error", "Err", "match"]
        .into_iter()
        .find(|canonical| name.eq_ignore_ascii_case(canonical))
}
/// Shared lexical scan; the companion boolean never retains comment text.
pub(crate) fn lex_with_comments(
    source: &str,
    context: Option<&crate::bounded::Context>,
) -> Result<(Vec<Token>, bool), LexError> {
    #[cfg(test)]
    SCANS.with(|scans| scans.set(scans.get() + 1));
    let bytes = source.as_bytes();
    let mut tokens = Vec::new();
    let mut has_comment = false;
    let mut i = 0usize;
    let mut line = 1usize;
    let mut column = 1usize;

    while i < bytes.len() {
        let b = bytes[i];
        if let Some(c) = context {
            let span = Span {
                line,
                column,
                start: i,
                end: i,
            };
            let emits = !(matches!(b, b' ' | b'\t' | b'\r' | b'\n')
                || b == b'/' && bytes.get(i + 1) == Some(&b'/'));
            if emits
                && tokens
                    .len()
                    .checked_add(1)
                    .map_or(true, |n| n >= c.limits.tokens)
            {
                c.fail(crate::bounded::ResourceFailure::limit(
                    "token storage",
                    span,
                ));
                return Err(LexError {
                    message: "configured token limit exhausted".into(),
                    span,
                });
            }
            if emits && tokens.try_reserve(1).is_err() {
                c.fail(crate::bounded::ResourceFailure::host(
                    "token allocation",
                    span,
                ));
                return Err(LexError {
                    message: "token allocation failed".into(),
                    span,
                });
            }
        }
        match b {
            b' ' | b'\t' => {
                i += 1;
                column += 1;
            }
            // Accept canonical Windows CRLF line endings as a single line break
            // while rejecting standalone bare carriage returns fail-closed so raw
            // 0x0D bytes cannot desynchronize diagnostic columns or terminal output.
            b'\r' if bytes.get(i + 1) == Some(&b'\n') => {
                i += 2;
                line += 1;
                column = 1;
            }
            b'\r' => {
                return Err(LexError {
                    message:
                        "unexpected bare carriage return (U+000D); use LF or CRLF line endings"
                            .into(),
                    span: Span {
                        line,
                        column,
                        start: i,
                        end: i + 1,
                    },
                });
            }
            b'\n' => {
                i += 1;
                line += 1;
                column = 1;
            }
            // Advance through '//' line comments one UTF-8 scalar value at a time
            // so multi-byte characters increment column once per char rather than
            // once per byte, stop cleanly before LF or CRLF terminators, and fail
            // closed on any bare carriage return (0x0D not followed by 0x0A) so
            // subsequent source code can never be smuggled inside a single-line comment.
            b'/' if i + 1 < bytes.len() && bytes[i + 1] == b'/' => {
                has_comment = true;
                while i < bytes.len() {
                    let ch = source[i..]
                        .chars()
                        .next()
                        .expect("comment cursor always lies on a UTF-8 character boundary");
                    if ch == '\n' {
                        break;
                    }
                    if ch == '\r' {
                        if bytes.get(i + 1) == Some(&b'\n') {
                            break;
                        }
                        return Err(LexError {
                            message: "unexpected bare carriage return (U+000D) inside line comment; use LF or CRLF line endings".into(),
                            span: Span {
                                line,
                                column,
                                start: i,
                                end: i + 1,
                            },
                        });
                    }
                    i += ch.len_utf8();
                    column += 1;
                }
            }
            b'0'..=b'9' => {
                let start = i;
                let start_column = column;
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                    column += 1;
                }
                let text = &source[start..i];
                let value = text.parse::<u64>().map_err(|_| LexError {
                    message: if context.is_some() {
                        "integer literal is out of range".into()
                    } else {
                        format!("integer literal is out of range: {text}")
                    },
                    span: Span {
                        line,
                        column: start_column,
                        start,
                        end: i,
                    },
                })?;
                tokens.push(Token {
                    kind: TokenKind::Number(value),
                    span: Span {
                        line,
                        column: start_column,
                        start,
                        end: i,
                    },
                });
            }
            b'a'..=b'z' | b'A'..=b'Z' | b'_' => {
                let start = i;
                let start_column = column;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                    column += 1;
                }

                let text = &source[start..i];
                if let Some(c) = context {
                    if text.len() > c.limits.identifier_bytes {
                        let span = Span {
                            line,
                            column: start_column,
                            start,
                            end: i,
                        };
                        c.fail(crate::bounded::ResourceFailure::limit(
                            "identifier bytes",
                            span,
                        ));
                        return Err(LexError {
                            message: "configured identifier limit exhausted".into(),
                            span,
                        });
                    }
                }
                let kind = match text {
                    "type" => TokenKind::Type,
                    "range" => TokenKind::Range,
                    "linear" => TokenKind::Linear,
                    "record" => TokenKind::Record,
                    "verified" => TokenKind::Verified,
                    "fn" | "function" => TokenKind::Fn,
                    "return" => TokenKind::Return,
                    "while" => TokenKind::While,
                    "continue" => TokenKind::Continue,
                    "break" => TokenKind::Break,
                    "if" => TokenKind::If,
                    "else" => TokenKind::Else,
                    "bool" => TokenKind::Bool,
                    "requires" => TokenKind::Requires,
                    "ensures" => TokenKind::Ensures,
                    "let" => TokenKind::Let,
                    "mut" | "mutable" => TokenKind::Mut,
                    "old" => TokenKind::Old,
                    "true" => TokenKind::True,
                    "false" => TokenKind::False,
                    "Result" => TokenKind::Result,
                    "Ok" => TokenKind::Ok,
                    "Error" | "Err" => TokenKind::Error,
                    "match" => TokenKind::Match,
                    _ => {
                        let mut name = String::new();
                        if let Some(c) = context {
                            if name.try_reserve_exact(text.len()).is_err() {
                                let span = Span {
                                    line,
                                    column: start_column,
                                    start,
                                    end: i,
                                };
                                c.fail(crate::bounded::ResourceFailure::host(
                                    "identifier allocation",
                                    span,
                                ));
                                return Err(LexError {
                                    message: "identifier allocation failed".into(),
                                    span,
                                });
                            }
                        }
                        name.push_str(text);
                        if reserved_result_family(text).is_some() {
                            TokenKind::ReservedResult(name)
                        } else {
                            TokenKind::Ident(name)
                        }
                    }
                };

                tokens.push(Token {
                    kind,
                    span: Span {
                        line,
                        column: start_column,
                        start,
                        end: i,
                    },
                });
            }
            b'&' if i + 1 < bytes.len() && bytes[i + 1] == b'&' => {
                push_two(&mut tokens, TokenKind::AndAnd, line, column, i);
                i += 2;
                column += 2;
            }
            b'|' if i + 1 < bytes.len() && bytes[i + 1] == b'|' => {
                push_two(&mut tokens, TokenKind::OrOr, line, column, i);
                i += 2;
                column += 2;
            }
            // Match the two-character inequality token before single-character
            // logical negation so the parser receives one span covering both
            // characters when reporting that inequality is not yet supported.
            b'!' if i + 1 < bytes.len() && bytes[i + 1] == b'=' => {
                push_two(&mut tokens, TokenKind::NotEqual, line, column, i);
                i += 2;
                column += 2;
            }
            b'!' => push_one(
                &mut tokens,
                TokenKind::Not,
                line,
                column,
                &mut i,
                &mut column,
            ),
            b'<' if i + 1 < bytes.len() && bytes[i + 1] == b'=' => {
                push_two(&mut tokens, TokenKind::LessEqual, line, column, i);
                i += 2;
                column += 2;
            }
            b'<' => push_one(
                &mut tokens,
                TokenKind::Less,
                line,
                column,
                &mut i,
                &mut column,
            ),
            // Match greater-than-or-equal as a single two-character token while
            // intentionally leaving adjacent closing angle brackets separate so
            // nested Result type annotations ending with two closing angle
            // brackets continue to parse one delimiter per nesting level.
            b'>' if i + 1 < bytes.len() && bytes[i + 1] == b'=' => {
                push_two(&mut tokens, TokenKind::GreaterEqual, line, column, i);
                i += 2;
                column += 2;
            }
            b'>' => push_one(
                &mut tokens,
                TokenKind::Greater,
                line,
                column,
                &mut i,
                &mut column,
            ),
            b'=' if bytes.get(i + 1) == Some(&b'>') => {
                push_two(&mut tokens, TokenKind::FatArrow, line, column, i);
                i += 2;
                column += 2;
            }
            b'.' if i + 1 < bytes.len() && bytes[i + 1] == b'.' => {
                push_two(&mut tokens, TokenKind::DotDot, line, column, i);
                i += 2;
                column += 2;
            }
            b'-' if i + 1 < bytes.len() && bytes[i + 1] == b'>' => {
                push_two(&mut tokens, TokenKind::Arrow, line, column, i);
                i += 2;
                column += 2;
            }
            b'-' if i + 1 < bytes.len() && bytes[i + 1] == b'=' => {
                push_two(&mut tokens, TokenKind::MinusEqual, line, column, i);
                i += 2;
                column += 2;
            }
            b'=' if i + 1 < bytes.len() && bytes[i + 1] == b'=' => {
                push_two(&mut tokens, TokenKind::EqualEqual, line, column, i);
                i += 2;
                column += 2;
            }
            b'=' => push_one(
                &mut tokens,
                TokenKind::Equal,
                line,
                column,
                &mut i,
                &mut column,
            ),
            b'-' => push_one(
                &mut tokens,
                TokenKind::Minus,
                line,
                column,
                &mut i,
                &mut column,
            ),
            // Tokenize compound addition assignment and single-character plus so
            // the parser can explain that addition and compound addition are not
            // yet supported instead of rejecting the character during lexing.
            b'+' if i + 1 < bytes.len() && bytes[i + 1] == b'=' => {
                push_two(&mut tokens, TokenKind::PlusEqual, line, column, i);
                i += 2;
                column += 2;
            }
            b'+' => push_one(
                &mut tokens,
                TokenKind::Plus,
                line,
                column,
                &mut i,
                &mut column,
            ),
            b'{' => push_one(
                &mut tokens,
                TokenKind::LBrace,
                line,
                column,
                &mut i,
                &mut column,
            ),
            b'}' => push_one(
                &mut tokens,
                TokenKind::RBrace,
                line,
                column,
                &mut i,
                &mut column,
            ),
            b'(' => push_one(
                &mut tokens,
                TokenKind::LParen,
                line,
                column,
                &mut i,
                &mut column,
            ),
            b')' => push_one(
                &mut tokens,
                TokenKind::RParen,
                line,
                column,
                &mut i,
                &mut column,
            ),
            b':' => push_one(
                &mut tokens,
                TokenKind::Colon,
                line,
                column,
                &mut i,
                &mut column,
            ),
            b',' => push_one(
                &mut tokens,
                TokenKind::Comma,
                line,
                column,
                &mut i,
                &mut column,
            ),
            b';' => push_one(
                &mut tokens,
                TokenKind::Semicolon,
                line,
                column,
                &mut i,
                &mut column,
            ),
            b'*' => push_one(
                &mut tokens,
                TokenKind::Star,
                line,
                column,
                &mut i,
                &mut column,
            ),
            b'&' => push_one(
                &mut tokens,
                TokenKind::Amp,
                line,
                column,
                &mut i,
                &mut column,
            ),
            b'.' => push_one(
                &mut tokens,
                TokenKind::Dot,
                line,
                column,
                &mut i,
                &mut column,
            ),
            _ => {
                // Decode the full Unicode scalar value from source[i..] so
                // multi-byte UTF-8 characters (including leading UTF-8 BOM
                // U+FEFF, mathematical minus U+2212, and non-ASCII letters)
                // always produce char-boundary spans and sanitized messages.
                let ch = source[i..]
                    .chars()
                    .next()
                    .expect("lexer cursor always lies on a UTF-8 character boundary");
                return Err(LexError {
                    message: format_unexpected_character_message(ch),
                    span: Span {
                        line,
                        column,
                        start: i,
                        end: i + ch.len_utf8(),
                    },
                });
            }
        }
    }

    if let Some(c) = context {
        if tokens.try_reserve(1).is_err() {
            let span = Span {
                line,
                column,
                start: i,
                end: i,
            };
            c.fail(crate::bounded::ResourceFailure::host(
                "token allocation",
                span,
            ));
            return Err(LexError {
                message: "token allocation failed".into(),
                span,
            });
        }
    }
    tokens.push(Token {
        kind: TokenKind::Eof,
        span: Span {
            line,
            column,
            start: source.len(),
            end: source.len(),
        },
    });

    Ok((tokens, has_comment))
}

fn push_one(
    tokens: &mut Vec<Token>,
    kind: TokenKind,
    line: usize,
    column: usize,
    i: &mut usize,
    current_column: &mut usize,
) {
    let start = *i;
    tokens.push(Token {
        kind,
        span: Span {
            line,
            column,
            start,
            end: start + 1,
        },
    });
    *i += 1;
    *current_column += 1;
}

fn push_two(tokens: &mut Vec<Token>, kind: TokenKind, line: usize, column: usize, start: usize) {
    tokens.push(Token {
        kind,
        span: Span {
            line,
            column,
            start,
            end: start + 2,
        },
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_compact_and_explicit_keyword_aliases() {
        let compact = lex("fn f(x: &mut T) { let mut y = Err(x); }").unwrap();
        let explicit = lex("function f(x: &mutable T) { let mutable y = Error(x); }").unwrap();

        let compact_kinds: Vec<_> = compact.into_iter().map(|token| token.kind).collect();
        let explicit_kinds: Vec<_> = explicit.into_iter().map(|token| token.kind).collect();

        assert_eq!(compact_kinds, explicit_kinds);
    }

    #[test]
    fn lexes_range_and_precondition_operators() {
        let tokens = lex("type Percent = range 0..100; requires amount <= battery.charge").unwrap();

        assert!(tokens.iter().any(|token| token.kind == TokenKind::DotDot));
        assert!(tokens
            .iter()
            .any(|token| token.kind == TokenKind::LessEqual));
    }

    // Verify that recognized but unimplemented multi-character and
    // single-character arithmetic and comparison operators carry exact byte and
    // column spans while leaving adjacent closing angle brackets separate for
    // nested Result type annotations and preserving lex errors on invalid punctuation.
    #[test]
    fn lexes_unsupported_operator_tokens_with_exact_spans_and_preserves_nested_angle_brackets() {
        let sample = "a != b >= c += d + e >> f";
        let tokens = lex(sample).unwrap();
        let kinds_and_slices: Vec<(TokenKind, &str)> = tokens
            .iter()
            .filter(|token| token.kind != TokenKind::Eof)
            .map(|token| {
                (
                    token.kind.clone(),
                    &sample[token.span.start..token.span.end],
                )
            })
            .collect();

        assert_eq!(
            kinds_and_slices,
            vec![
                (TokenKind::Ident("a".into()), "a"),
                (TokenKind::NotEqual, "!="),
                (TokenKind::Ident("b".into()), "b"),
                (TokenKind::GreaterEqual, ">="),
                (TokenKind::Ident("c".into()), "c"),
                (TokenKind::PlusEqual, "+="),
                (TokenKind::Ident("d".into()), "d"),
                (TokenKind::Plus, "+"),
                (TokenKind::Ident("e".into()), "e"),
                (TokenKind::Greater, ">"),
                (TokenKind::Greater, ">"),
                (TokenKind::Ident("f".into()), "f"),
            ]
        );

        let err = lex("a # b").unwrap_err();
        assert_eq!(err.message, "unexpected character '#'");
        assert_eq!((err.span.start, err.span.end), (2, 3));
    }

    // Regression coverage for Issue #292: reject bare carriage returns (0x0D not
    // immediately followed by 0x0A) both inside '//' line comments and in code
    // while continuing to accept standard CRLF line endings everywhere.
    #[test]
    fn rejects_bare_carriage_return_inside_and_outside_comments_while_preserving_crlf() {
        let comment_smuggle = "// header comment\rfunction main() { let bad: bool = 123; }\n";
        let comment_err = lex(comment_smuggle).unwrap_err();
        assert!(
            comment_err
                .message
                .contains("bare carriage return (U+000D)"),
            "{}",
            comment_err.message
        );
        assert_eq!(
            comment_err.span,
            Span {
                line: 1,
                column: 18,
                start: 17,
                end: 18,
            }
        );

        let outside_err = lex("function main() {\r    return;\n}\n").unwrap_err();
        assert!(
            outside_err
                .message
                .contains("bare carriage return (U+000D)"),
            "{}",
            outside_err.message
        );
        assert_eq!(
            outside_err.span,
            Span {
                line: 1,
                column: 18,
                start: 17,
                end: 18,
            }
        );

        let crlf_tokens = lex("// header comment\r\nfunction main() {\r\n    return;\r\n}\r\n")
            .expect("CRLF line endings must remain valid");
        assert_eq!(crlf_tokens[0].kind, TokenKind::Fn);
        assert_eq!(crlf_tokens[0].span.line, 2);
        assert_eq!(crlf_tokens[0].span.column, 1);
    }

    // Regression coverage for Issue #293: decode full UTF-8 scalar values on
    // unexpected bytes with valid char-boundary spans, escape backticks (0x60)
    // and ANSI control characters, and track '//' comment columns per char.
    #[test]
    fn unexpected_utf8_scalars_keep_char_boundaries_sanitize_controls_and_count_comment_chars() {
        let bom_source = "\u{FEFF}function main() {}\n";
        let bom_err = lex(bom_source).unwrap_err();
        assert!(
            bom_err.message.contains("UTF-8 byte order mark (U+FEFF)"),
            "{}",
            bom_err.message
        );
        assert_eq!(
            bom_err.span,
            Span {
                line: 1,
                column: 1,
                start: 0,
                end: 3,
            }
        );
        assert!(bom_source.is_char_boundary(bom_err.span.start));
        assert!(bom_source.is_char_boundary(bom_err.span.end));

        for (source, expected_glyph, expected_code) in [
            ("a \u{2212} b", "\u{2212}", "U+2212"),
            ("let \u{03B1} = 1;", "\u{03B1}", "U+03B1"),
        ] {
            let err = lex(source).unwrap_err();
            assert!(err.message.contains(expected_glyph), "{}", err.message);
            assert!(err.message.contains(expected_code), "{}", err.message);
            assert!(source.is_char_boundary(err.span.start));
            assert!(source.is_char_boundary(err.span.end));
            assert_eq!(&source[err.span.start..err.span.end], expected_glyph);
        }

        let backtick_err = lex("function \x60main\x60() {}").unwrap_err();
        assert!(!backtick_err.message.as_bytes().contains(&0x60));
        assert!(
            backtick_err.message.contains("\\x60") && backtick_err.message.contains("U+0060"),
            "{}",
            backtick_err.message
        );

        let ansi_err = lex("function \x1b[31mmain() {}").unwrap_err();
        assert!(!ansi_err.message.as_bytes().contains(&0x1B));
        assert!(
            ansi_err.message.contains("\\u{1b}") && ansi_err.message.contains("U+001B"),
            "{}",
            ansi_err.message
        );

        let utf8_comment = "function f() { // caf\u{00E9}\u{2615}";
        let tokens = lex(utf8_comment).unwrap();
        let eof = tokens.last().unwrap();
        assert_eq!(eof.kind, TokenKind::Eof);
        assert_eq!(eof.span.line, 1);
        assert_eq!(eof.span.column, utf8_comment.chars().count() + 1);
    }

    // Verify that TokenKind::describe and TokenKind::expected_description emit
    // plain-English token descriptions with zero internal Rust enum names and
    // zero Markdown backtick bytes (0x60) across every token variant.
    #[test]
    fn token_kind_descriptions_cover_all_variants_without_enum_names_or_backticks() {
        let all_variants = [
            TokenKind::Ident("sample_id".into()),
            TokenKind::Number(42),
            TokenKind::Type,
            TokenKind::Range,
            TokenKind::Linear,
            TokenKind::Record,
            TokenKind::Verified,
            TokenKind::Fn,
            TokenKind::Return,
            TokenKind::While,
            TokenKind::Continue,
            TokenKind::Break,
            TokenKind::If,
            TokenKind::Else,
            TokenKind::Bool,
            TokenKind::Result,
            TokenKind::Ok,
            TokenKind::Error,
            TokenKind::Match,
            TokenKind::ReservedResult("err".into()),
            TokenKind::Less,
            TokenKind::Greater,
            TokenKind::GreaterEqual,
            TokenKind::FatArrow,
            TokenKind::Arrow,
            TokenKind::Requires,
            TokenKind::Ensures,
            TokenKind::Let,
            TokenKind::Mut,
            TokenKind::Old,
            TokenKind::True,
            TokenKind::False,
            TokenKind::Not,
            TokenKind::NotEqual,
            TokenKind::AndAnd,
            TokenKind::OrOr,
            TokenKind::Equal,
            TokenKind::EqualEqual,
            TokenKind::LessEqual,
            TokenKind::DotDot,
            TokenKind::MinusEqual,
            TokenKind::Minus,
            TokenKind::PlusEqual,
            TokenKind::Plus,
            TokenKind::LBrace,
            TokenKind::RBrace,
            TokenKind::LParen,
            TokenKind::RParen,
            TokenKind::Colon,
            TokenKind::Comma,
            TokenKind::Semicolon,
            TokenKind::Amp,
            TokenKind::Star,
            TokenKind::Dot,
            TokenKind::Eof,
        ];
        let forbidden_enum_names = [
            "Ident(",
            "Number(",
            "ReservedResult(",
            "LBrace",
            "RBrace",
            "LParen",
            "RParen",
            "Semicolon",
            "PlusEqual",
            "MinusEqual",
            "GreaterEqual",
            "LessEqual",
            "EqualEqual",
            "NotEqual",
            "FatArrow",
            "DotDot",
            "AndAnd",
            "OrOr",
        ];
        for kind in &all_variants {
            let observed = kind.describe();
            let expected = kind.expected_description();
            assert!(!observed.is_empty());
            assert!(!expected.is_empty());
            assert!(!observed.as_bytes().contains(&0x60), "{observed}");
            assert!(!expected.as_bytes().contains(&0x60), "{expected}");
            for forbidden in forbidden_enum_names {
                assert!(!observed.contains(forbidden), "{observed}");
                assert!(!expected.contains(forbidden), "{expected}");
            }
        }
    }
}
