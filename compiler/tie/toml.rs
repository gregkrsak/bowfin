//! Pure-Rust zero-dependency minimal TOML subset parser for bowfin.toml and tie.toml.
//!
//! Supports the exact deterministic configuration subset required by Bowfin project
//! manifests (bowfin.toml) and Target Interface Encapsulation manifests (tie.toml)
//! using 100% Rust std with zero external crates (Issues #261 and #262):
//! - Section headers of the form \[table\] with ASCII bare-key identifiers.
//! - Basic double-quoted UTF-8 string values ("...") with strict TOML 1.0 escape
//!   decoding (\", \\, \b, \f, \n, \r, \t, \uXXXX, \UXXXXXXXX) and control-character
//!   rejection.
//! - Unsigned integer literals in decimal or lowercase 0x hexadecimal notation with
//!   validated single-underscore digit separators and 64-bit / 32-bit overflow checks.
//! - Boolean literals (true and false).
//! - Hash (#) line and end-of-line comments.
//!
//! Fails closed on unscoped top-level assignments, duplicate tables, duplicate keys,
//! unknown tables or keys, trailing tokens, malformed escapes, leading-zero decimal
//! integers, bare carriage returns, invalid types, and integer overflow.
//!
//! Per TC-001 (scripts/verify-rustc-164250.py), all structs and enums in this module
//! are concrete types with zero generic bounds. Zero Markdown backticks appear
//! anywhere in source, comments, or diagnostics.

use std::collections::BTreeSet;
use std::fmt;

/// Hard upper bound on total UTF-8 byte length of a bowfin.toml or tie.toml document (256 KiB).
pub const MAX_TOML_DOCUMENT_BYTES: usize = 256 * 1024;

/// Maximum number of \[table\] sections permitted in a single TOML manifest.
pub const MAX_TOML_TABLES: usize = 64;

/// Maximum number of key = value assignments permitted in a single \[table\] section.
pub const MAX_TOML_KEYS_PER_TABLE: usize = 128;

/// Maximum decoded UTF-8 byte length of a single string literal value (64 KiB).
pub const MAX_TOML_STRING_BYTES: usize = 64 * 1024;

/// Parsed typed value from a key = value assignment in the minimal TOML subset.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TomlValue {
    /// Decoded UTF-8 basic string literal.
    String(String),
    /// Unsigned 64-bit integer literal parsed from decimal or 0x hexadecimal syntax.
    Integer(u64),
    /// Boolean literal (true or false).
    Boolean(bool),
}

impl TomlValue {
    /// Human-readable type name used in schema validation diagnostics.
    pub const fn kind_name(&self) -> &'static str {
        match self {
            Self::String(_) => "string",
            Self::Integer(_) => "integer",
            Self::Boolean(_) => "boolean",
        }
    }
}

/// Single key = value entry inside a \[table\] section with its 1-based source line number.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TomlEntry {
    pub key: String,
    pub value: TomlValue,
    pub line: usize,
}

/// Single \[table\] section containing deduplicated key = value assignments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TomlTable {
    pub name: String,
    pub line: usize,
    pub entries: Vec<TomlEntry>,
}

impl TomlTable {
    /// Look up an entry by exact key name within this table.
    pub fn entry(&self, key: &str) -> Option<&TomlEntry> {
        self.entries.iter().find(|entry| entry.key == key)
    }

    /// Reject any key in this table that does not appear in allowed_keys.
    pub fn ensure_only_keys(&self, allowed_keys: &[&str], label: &str) -> Result<(), String> {
        for entry in &self.entries {
            if !allowed_keys.contains(&entry.key.as_str()) {
                return Err(format!(
                    "{label}:{}: unknown key '{}' in [{}]",
                    entry.line, entry.key, self.name
                ));
            }
        }
        Ok(())
    }

    /// Require a string value for key, failing closed if missing or of another type.
    pub fn require_string(&self, key: &str, label: &str) -> Result<(String, usize), String> {
        let Some(entry) = self.entry(key) else {
            return Err(format!(
                "{label}:{}: missing required key '{}' in [{}]",
                self.line, key, self.name
            ));
        };
        match &entry.value {
            TomlValue::String(val) => Ok((val.clone(), entry.line)),
            other => Err(format!(
                "{label}:{}: expected string for '{}' in [{}], found {}",
                entry.line,
                key,
                self.name,
                other.kind_name()
            )),
        }
    }

    /// Read an optional string value for key, failing closed if present with a non-string type.
    pub fn optional_string(
        &self,
        key: &str,
        label: &str,
    ) -> Result<Option<(String, usize)>, String> {
        let Some(entry) = self.entry(key) else {
            return Ok(None);
        };
        match &entry.value {
            TomlValue::String(val) => Ok(Some((val.clone(), entry.line))),
            other => Err(format!(
                "{label}:{}: expected string for '{}' in [{}], found {}",
                entry.line,
                key,
                self.name,
                other.kind_name()
            )),
        }
    }

    /// Require an unsigned 32-bit integer value for key, failing closed on missing keys,
    /// non-integer types, or values exceeding u32::MAX.
    pub fn require_u32(&self, key: &str, label: &str) -> Result<(u32, usize), String> {
        let Some(entry) = self.entry(key) else {
            return Err(format!(
                "{label}:{}: missing required key '{}' in [{}]",
                self.line, key, self.name
            ));
        };
        match &entry.value {
            TomlValue::Integer(raw) => {
                let val = u32::try_from(*raw).map_err(|_| {
                    format!(
                        "{label}:{}: integer value {} for '{}' in [{}] exceeds 32-bit unsigned maximum ({})",
                        entry.line,
                        raw,
                        key,
                        self.name,
                        u32::MAX
                    )
                })?;
                Ok((val, entry.line))
            }
            other => Err(format!(
                "{label}:{}: expected unsigned 32-bit integer for '{}' in [{}], found {}",
                entry.line,
                key,
                self.name,
                other.kind_name()
            )),
        }
    }

    /// Read an optional unsigned 32-bit integer value for key, failing closed on non-integer
    /// types or values exceeding u32::MAX.
    pub fn optional_u32(&self, key: &str, label: &str) -> Result<Option<(u32, usize)>, String> {
        let Some(entry) = self.entry(key) else {
            return Ok(None);
        };
        match &entry.value {
            TomlValue::Integer(raw) => {
                let val = u32::try_from(*raw).map_err(|_| {
                    format!(
                        "{label}:{}: integer value {} for '{}' in [{}] exceeds 32-bit unsigned maximum ({})",
                        entry.line,
                        raw,
                        key,
                        self.name,
                        u32::MAX
                    )
                })?;
                Ok(Some((val, entry.line)))
            }
            other => Err(format!(
                "{label}:{}: expected unsigned 32-bit integer for '{}' in [{}], found {}",
                entry.line,
                key,
                self.name,
                other.kind_name()
            )),
        }
    }

    /// Read an optional boolean value for key, failing closed if present with a non-boolean type.
    pub fn optional_bool(&self, key: &str, label: &str) -> Result<Option<(bool, usize)>, String> {
        let Some(entry) = self.entry(key) else {
            return Ok(None);
        };
        match &entry.value {
            TomlValue::Boolean(val) => Ok(Some((*val, entry.line))),
            other => Err(format!(
                "{label}:{}: expected boolean (true or false) for '{}' in [{}], found {}",
                entry.line,
                key,
                self.name,
                other.kind_name()
            )),
        }
    }
}

/// Complete parsed TOML subset document consisting of deduplicated \[table\] sections.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TomlDocument {
    pub tables: Vec<TomlTable>,
}

impl TomlDocument {
    /// Look up a \[table\] section by exact name.
    pub fn table(&self, name: &str) -> Option<&TomlTable> {
        self.tables.iter().find(|table| table.name == name)
    }

    /// Require that a \[table\] section exists in the document.
    pub fn require_table(&self, name: &str, label: &str) -> Result<&TomlTable, String> {
        self.table(name)
            .ok_or_else(|| format!("{label}: missing required [{name}] table"))
    }

    /// Reject any \[table\] section in the document that does not appear in allowed_tables.
    pub fn ensure_only_tables(&self, allowed_tables: &[&str], label: &str) -> Result<(), String> {
        for table in &self.tables {
            if !allowed_tables.contains(&table.name.as_str()) {
                return Err(format!(
                    "{label}:{}: unknown table [{}]",
                    table.line, table.name
                ));
            }
        }
        Ok(())
    }
}

/// Line-addressed syntax or lexical failure returned by [parse_toml_subset].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TomlParseError {
    pub line: usize,
    pub message: String,
}

impl fmt::Display for TomlParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

/// Return true if byte is a horizontal TOML whitespace character (ASCII space or tab).
const fn is_toml_ws(byte: u8) -> bool {
    byte == b' ' || byte == b'\t'
}

/// Return true if byte is a valid TOML 1.0 bare-key character (ASCII alphanumeric,
/// underscore, or hyphen).
const fn is_bare_key_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-'
}

/// Validate a non-empty TOML bare identifier used for a \[table\] header or key name.
fn validate_bare_key(raw: &str, line: usize, role: &str) -> Result<(), TomlParseError> {
    if raw.is_empty() {
        return Err(TomlParseError {
            line,
            message: format!("empty {role} name"),
        });
    }
    if raw.len() > 128 {
        return Err(TomlParseError {
            line,
            message: format!("{role} name '{raw}' exceeds 128-byte limit"),
        });
    }
    for byte in raw.bytes() {
        if !is_bare_key_byte(byte) {
            return Err(TomlParseError {
                line,
                message: format!(
                    "invalid character in {role} name '{raw}' (expected ASCII letters, digits, '_', or '-')"
                ),
            });
        }
    }
    Ok(())
}

/// Reject forbidden ASCII control characters inside unquoted comment tails (TOML 1.0
/// permits tab 0x09 and printable UTF-8, while forbidding 0x00..=0x08, 0x0A..=0x1F, and 0x7F).
fn validate_comment_text(comment: &str, line: usize) -> Result<(), TomlParseError> {
    for ch in comment.chars() {
        let code = u32::from(ch);
        if (code <= 0x08) || (0x0A..=0x1F).contains(&code) || code == 0x7F {
            return Err(TomlParseError {
                line,
                message: format!("forbidden control character U+{code:04X} inside comment"),
            });
        }
    }
    Ok(())
}

/// Advance cursor past horizontal whitespace (spaces and tabs) and verify that the
/// remainder of the line is either empty or begins with a '#' comment.
fn expect_end_of_line(rest: &str, line: usize, context: &str) -> Result<(), TomlParseError> {
    let bytes = rest.as_bytes();
    let mut idx = 0;
    while idx < bytes.len() && is_toml_ws(bytes[idx]) {
        idx += 1;
    }
    if idx == bytes.len() {
        return Ok(());
    }
    if bytes[idx] == b'#' {
        return validate_comment_text(&rest[idx + 1..], line);
    }
    Err(TomlParseError {
        line,
        message: format!("unexpected trailing characters after {context}"),
    })
}

/// Parse a double-quoted basic string literal starting at raw[0] == b'"', returning
/// the decoded UTF-8 string and the remaining unparsed slice on the same line.
fn parse_basic_string(raw: &str, line: usize) -> Result<(String, &str), TomlParseError> {
    debug_assert!(raw.starts_with('"'));
    if raw.starts_with("\"\"\"") {
        return Err(TomlParseError {
            line,
            message: "multi-line basic strings are not supported in Bowfin TOML manifests"
                .to_owned(),
        });
    }
    let mut chars = raw[1..].char_indices();
    let mut out = String::new();

    while let Some((offset, ch)) = chars.next() {
        if ch == '"' {
            let after_quote = 1 + offset + 1;
            return Ok((out, &raw[after_quote..]));
        }
        if ch == '\\' {
            let Some((_, esc)) = chars.next() else {
                return Err(TomlParseError {
                    line,
                    message: "unterminated escape sequence in string literal".to_owned(),
                });
            };
            let decoded = match esc {
                '"' => '"',
                '\\' => '\\',
                'b' => '\u{0008}',
                'f' => '\u{000C}',
                'n' => '\n',
                'r' => '\r',
                't' => '\t',
                'u' => parse_unicode_escape(&mut chars, 4, line)?,
                'U' => parse_unicode_escape(&mut chars, 8, line)?,
                other => {
                    return Err(TomlParseError {
                        line,
                        message: format!(
                            "unsupported escape sequence '\\{other}' in string literal"
                        ),
                    });
                }
            };
            if out.len() + decoded.len_utf8() > MAX_TOML_STRING_BYTES {
                return Err(TomlParseError {
                    line,
                    message: format!(
                        "string literal exceeds {MAX_TOML_STRING_BYTES}-byte maximum length"
                    ),
                });
            }
            out.push(decoded);
            continue;
        }
        let code = u32::from(ch);
        if (code <= 0x08) || (0x0A..=0x1F).contains(&code) || code == 0x7F {
            return Err(TomlParseError {
                line,
                message: format!(
                    "unescaped control character U+{code:04X} is forbidden inside string literal"
                ),
            });
        }
        if out.len() + ch.len_utf8() > MAX_TOML_STRING_BYTES {
            return Err(TomlParseError {
                line,
                message: format!(
                    "string literal exceeds {MAX_TOML_STRING_BYTES}-byte maximum length"
                ),
            });
        }
        out.push(ch);
    }

    Err(TomlParseError {
        line,
        message: "unterminated string literal (missing closing '\"')".to_owned(),
    })
}

/// Decode a fixed-width 4-digit (\uXXXX) or 8-digit (\UXXXXXXXX) hexadecimal Unicode
/// scalar escape inside a TOML basic string.
fn parse_unicode_escape(
    chars: &mut std::str::CharIndices<'_>,
    digits: usize,
    line: usize,
) -> Result<char, TomlParseError> {
    let mut accum: u32 = 0;
    for _ in 0..digits {
        let Some((_, hex_ch)) = chars.next() else {
            return Err(TomlParseError {
                line,
                message: format!(
                    "incomplete {digits}-digit Unicode escape sequence in string literal"
                ),
            });
        };
        let Some(nibble) = hex_ch.to_digit(16) else {
            return Err(TomlParseError {
                line,
                message: format!("non-hexadecimal character '{hex_ch}' in Unicode escape sequence"),
            });
        };
        accum = (accum << 4) | nibble;
    }
    char::from_u32(accum).ok_or_else(|| TomlParseError {
        line,
        message: format!("Unicode escape U+{accum:04X} is not a valid Unicode scalar value"),
    })
}

/// Parse an unsigned 64-bit decimal or lowercase 0x hexadecimal integer token with
/// validated single-underscore digit separators.
fn parse_unsigned_integer(token: &str, line: usize) -> Result<u64, TomlParseError> {
    if token.is_empty() {
        return Err(TomlParseError {
            line,
            message: "empty integer literal".to_owned(),
        });
    }
    if token.starts_with('+') || token.starts_with('-') {
        return Err(TomlParseError {
            line,
            message: format!(
                "signed integer literal '{token}' is not supported (expected unsigned integer)"
            ),
        });
    }
    if token.starts_with("0X") || token.starts_with("0o") || token.starts_with("0b") {
        return Err(TomlParseError {
            line,
            message: format!(
                "unsupported integer prefix in '{token}' (use decimal or lowercase 0x hexadecimal)"
            ),
        });
    }

    if let Some(hex_body) = token.strip_prefix("0x") {
        let cleaned = strip_validated_underscores(hex_body, 16, token, line)?;
        u64::from_str_radix(&cleaned, 16).map_err(|_| TomlParseError {
            line,
            message: format!(
                "hexadecimal integer literal '{token}' overflows 64-bit unsigned range"
            ),
        })
    } else {
        if token.len() > 1 && token.starts_with('0') {
            return Err(TomlParseError {
                line,
                message: format!(
                    "leading zeros are forbidden on decimal integer literal '{token}' (use 0x for hexadecimal)"
                ),
            });
        }
        let cleaned = strip_validated_underscores(token, 10, token, line)?;
        cleaned.parse::<u64>().map_err(|_| TomlParseError {
            line,
            message: format!("decimal integer literal '{token}' overflows 64-bit unsigned range"),
        })
    }
}

/// Validate that underscores appear strictly between two valid radix digits (never
/// leading, trailing, or consecutive) and return the digit-only string.
fn strip_validated_underscores(
    digits: &str,
    radix: u32,
    full_token: &str,
    line: usize,
) -> Result<String, TomlParseError> {
    if digits.is_empty() {
        return Err(TomlParseError {
            line,
            message: format!("missing digits in integer literal '{full_token}'"),
        });
    }
    let bytes = digits.as_bytes();
    if bytes[0] == b'_' || bytes[bytes.len() - 1] == b'_' {
        return Err(TomlParseError {
            line,
            message: format!(
                "leading or trailing underscore is forbidden in integer literal '{full_token}'"
            ),
        });
    }
    let mut cleaned = String::with_capacity(digits.len());
    let mut prev_underscore = false;
    for ch in digits.chars() {
        if ch == '_' {
            if prev_underscore {
                return Err(TomlParseError {
                    line,
                    message: format!(
                        "consecutive underscores are forbidden in integer literal '{full_token}'"
                    ),
                });
            }
            prev_underscore = true;
            continue;
        }
        prev_underscore = false;
        if !ch.is_digit(radix) {
            return Err(TomlParseError {
                line,
                message: format!("invalid character '{ch}' in value '{full_token}'"),
            });
        }
        cleaned.push(ch);
    }
    Ok(cleaned)
}

/// Parse the right-hand side of a key = value assignment on a single line and verify
/// no trailing non-comment tokens follow the value.
fn parse_value_and_tail(raw_rhs: &str, line: usize) -> Result<TomlValue, TomlParseError> {
    let trimmed_start = raw_rhs.trim_start_matches([' ', '\t']);
    if trimmed_start.is_empty() || trimmed_start.starts_with('#') {
        return Err(TomlParseError {
            line,
            message: "missing value after '='".to_owned(),
        });
    }

    if trimmed_start.starts_with('"') {
        let (decoded, rest) = parse_basic_string(trimmed_start, line)?;
        expect_end_of_line(rest, line, "string literal")?;
        return Ok(TomlValue::String(decoded));
    }

    if trimmed_start.starts_with('\'') {
        return Err(TomlParseError {
            line,
            message: "single-quoted literal strings are not supported (use double-quoted \"...\" strings)".to_owned(),
        });
    }

    if trimmed_start.starts_with('[') || trimmed_start.starts_with('{') {
        return Err(TomlParseError {
            line,
            message: "arrays and inline tables are not supported in Bowfin TOML manifests"
                .to_owned(),
        });
    }

    // Split non-string scalar token at the first whitespace or '#' comment boundary.
    let token_end = trimmed_start
        .as_bytes()
        .iter()
        .position(|&b| is_toml_ws(b) || b == b'#')
        .unwrap_or(trimmed_start.len());
    let token = &trimmed_start[..token_end];
    let rest = &trimmed_start[token_end..];
    expect_end_of_line(rest, line, "value")?;

    if token == "true" {
        return Ok(TomlValue::Boolean(true));
    }
    if token == "false" {
        return Ok(TomlValue::Boolean(false));
    }
    let number = parse_unsigned_integer(token, line)?;
    Ok(TomlValue::Integer(number))
}

/// Parse a UTF-8 TOML subset manifest (bowfin.toml or tie.toml) into a validated
/// [TomlDocument], rejecting duplicate tables, duplicate keys, unscoped assignments,
/// bare carriage returns, and malformed literals fail-closed.
pub fn parse_toml_subset(source: &str) -> Result<TomlDocument, TomlParseError> {
    if source.len() > MAX_TOML_DOCUMENT_BYTES {
        return Err(TomlParseError {
            line: 1,
            message: format!(
                "TOML document size ({} bytes) exceeds {MAX_TOML_DOCUMENT_BYTES}-byte limit",
                source.len()
            ),
        });
    }
    if source.starts_with('\u{FEFF}') {
        return Err(TomlParseError {
            line: 1,
            message: "UTF-8 byte-order mark (BOM) is not permitted at start of TOML manifest"
                .to_owned(),
        });
    }

    let mut tables: Vec<TomlTable> = Vec::new();
    let mut seen_tables: BTreeSet<String> = BTreeSet::new();
    let mut current_keys: BTreeSet<String> = BTreeSet::new();

    for (idx, raw_line) in source.split('\n').enumerate() {
        let line_no = idx + 1;
        let line_body = match raw_line.strip_suffix('\r') {
            Some(stripped) => stripped,
            None => raw_line,
        };
        if line_body.contains('\r') {
            return Err(TomlParseError {
                line: line_no,
                message: "bare carriage return (0x0D) without newline is forbidden in TOML"
                    .to_owned(),
            });
        }

        let trimmed = line_body.trim_start_matches([' ', '\t']);
        if trimmed.is_empty() {
            continue;
        }
        if let Some(comment) = trimmed.strip_prefix('#') {
            validate_comment_text(comment, line_no)?;
            continue;
        }

        // Parse [table] section header.
        if let Some(after_open) = trimmed.strip_prefix('[') {
            if after_open.starts_with('[') {
                return Err(TomlParseError {
                    line: line_no,
                    message: "array-of-tables headers ([[...]]) are not supported".to_owned(),
                });
            }
            let Some(close_pos) = after_open.find(']') else {
                return Err(TomlParseError {
                    line: line_no,
                    message: "unterminated [table] header (missing ']')".to_owned(),
                });
            };
            let table_name = after_open[..close_pos].trim_matches([' ', '\t']);
            validate_bare_key(table_name, line_no, "table")?;
            expect_end_of_line(&after_open[close_pos + 1..], line_no, "[table] header")?;

            if !seen_tables.insert(table_name.to_owned()) {
                return Err(TomlParseError {
                    line: line_no,
                    message: format!("duplicate table header [{table_name}]"),
                });
            }
            if tables.len() >= MAX_TOML_TABLES {
                return Err(TomlParseError {
                    line: line_no,
                    message: format!(
                        "TOML manifest exceeds maximum of {MAX_TOML_TABLES} [table] sections"
                    ),
                });
            }
            current_keys.clear();
            tables.push(TomlTable {
                name: table_name.to_owned(),
                line: line_no,
                entries: Vec::new(),
            });
            continue;
        }

        // Parse key = value assignment inside the active [table].
        let Some(eq_pos) = trimmed.find('=') else {
            return Err(TomlParseError {
                line: line_no,
                message: "expected [table] header or 'key = value' assignment".to_owned(),
            });
        };
        let key_raw = trimmed[..eq_pos].trim_end_matches([' ', '\t']);
        validate_bare_key(key_raw, line_no, "key")?;

        let Some(active_table) = tables.last_mut() else {
            return Err(TomlParseError {
                line: line_no,
                message: format!("key '{key_raw}' must appear inside an explicit [table] section"),
            });
        };
        if !current_keys.insert(key_raw.to_owned()) {
            return Err(TomlParseError {
                line: line_no,
                message: format!("duplicate key '{key_raw}' in [{}]", active_table.name),
            });
        }
        if active_table.entries.len() >= MAX_TOML_KEYS_PER_TABLE {
            return Err(TomlParseError {
                line: line_no,
                message: format!(
                    "table [{}] exceeds maximum of {MAX_TOML_KEYS_PER_TABLE} keys",
                    active_table.name
                ),
            });
        }

        let value = parse_value_and_tail(&trimmed[eq_pos + 1..], line_no)?;
        active_table.entries.push(TomlEntry {
            key: key_raw.to_owned(),
            value,
            line: line_no,
        });
    }

    Ok(TomlDocument { tables })
}

#[cfg(test)]
mod tests {
    use super::{parse_toml_subset, TomlValue};

    // Verify valid TOML subset parsing (tables, escaped UTF-8 strings, decimal and
    // 0x hex integers with single underscores, booleans, CRLF/LF endings, and '#'
    // comments) alongside fail-closed rejection of duplicate tables/keys, unknown
    // tables/keys, trailing garbage, malformed escapes, leading-zero decimals,
    // invalid underscore placement, type mismatches, and 32/64-bit overflows.
    #[test]
    fn toml_subset_parser_decodes_valid_manifests_and_rejects_malformed_inputs() {
        let valid = "\
# Leading manifest comment\r\n\
[project] # inline table comment\r\n\
name = \"pixel-dust\"\n\
version = \"0.1.0\"\n\
entry = \"src/main.bow\"\n\
notes = \"line1\\nline2\\t\\\"quoted\\\"\\\\slash\\u0041\\U000003A9\"\n\
\n\
[memory]\n\
flash_origin = 0x0000_4000 # 16 KiB UF2 bootloader offset\n\
flash_size = 507_904\n\
zero_val = 0\n\
max_u64 = 0xffff_ffff_ffff_ffff\n\
trusted = true\n\
disabled = false\n";

        let doc = parse_toml_subset(valid).expect("valid TOML subset should parse");
        doc.ensure_only_tables(&["project", "memory"], "test.toml")
            .unwrap();

        let proj = doc.require_table("project", "test.toml").unwrap();
        proj.ensure_only_keys(&["name", "version", "entry", "notes"], "test.toml")
            .unwrap();
        assert_eq!(
            proj.require_string("name", "test.toml").unwrap().0,
            "pixel-dust"
        );
        assert_eq!(
            proj.require_string("notes", "test.toml").unwrap().0,
            "line1\nline2\t\"quoted\"\\slashA\u{03A9}"
        );
        assert_eq!(proj.optional_string("absent", "test.toml").unwrap(), None);

        let mem = doc.require_table("memory", "test.toml").unwrap();
        assert_eq!(
            mem.require_u32("flash_origin", "test.toml").unwrap().0,
            0x0000_4000
        );
        assert_eq!(
            mem.require_u32("flash_size", "test.toml").unwrap().0,
            507_904
        );
        assert_eq!(mem.require_u32("zero_val", "test.toml").unwrap().0, 0);
        assert_eq!(
            mem.entry("max_u64").unwrap().value,
            TomlValue::Integer(u64::MAX)
        );
        assert!(mem.require_u32("max_u64", "test.toml").is_err());
        assert_eq!(
            mem.optional_bool("trusted", "test.toml").unwrap(),
            Some((true, 13))
        );
        assert_eq!(
            mem.optional_bool("disabled", "test.toml").unwrap(),
            Some((false, 14))
        );

        // Schema helpers reject unknown tables, unknown keys, missing keys, and wrong types.
        let unk_tbl = doc
            .ensure_only_tables(&["project"], "test.toml")
            .unwrap_err();
        assert!(unk_tbl.contains("unknown table [memory]") && !unk_tbl.contains('\x60'));
        let unk_key = proj.ensure_only_keys(&["name"], "test.toml").unwrap_err();
        assert!(unk_key.contains("unknown key 'version'") && !unk_key.contains('\x60'));
        assert!(proj.require_u32("name", "test.toml").is_err());
        assert!(mem.require_string("flash_size", "test.toml").is_err());
        assert!(proj.optional_bool("name", "test.toml").is_err());

        // Malformed syntax, escapes, numbers, duplicates, and trailing garbage fail closed.
        let invalid_inputs = [
            "orphan = \"top\"\n[project]\n",
            "[project]\na = 1\n[project]\nb = 2\n",
            "[project]\na = 1\na = 2\n",
            "[[project]]\na = 1\n",
            "[project\na = 1\n",
            "[]\na = 1\n",
            "[project.sub]\na = 1\n",
            "[project] trailing\na = 1\n",
            "[project]\nname = \"ok\" trailing\n",
            "[project]\ncount = 12 34\n",
            "[project]\nflag = true false\n",
            "[project]\nname = 'single'\n",
            "[project]\nname = \"\"\"multi\"\"\"\n",
            "[project]\narr = [1, 2]\n",
            "[project]\ntbl = { a = 1 }\n",
            "[project]\nname = \"unterminated\n",
            "[project]\nname = \"bad\\x41\"\n",
            "[project]\nname = \"short\\u12\"\n",
            "[project]\nname = \"surrogate\\uD800\"\n",
            "[project]\nname = \"ctrl\x01\"\n",
            "# control in comment \x07\n[project]\n",
            "[project]\rname = \"bare_cr\"\n",
            "\u{FEFF}[project]\nname = \"bom\"\n",
            "[project]\noctal_lookalike = 0123\n",
            "[project]\nsigned_pos = +1\n",
            "[project]\nsigned_neg = -1\n",
            "[project]\nupper_hex = 0X10\n",
            "[project]\nlead_under = _10\n",
            "[project]\ntrail_under = 10_\n",
            "[project]\ndouble_under = 10__00\n",
            "[project]\nhex_lead_under = 0x_10\n",
            "[project]\nempty_hex = 0x\n",
            "[project]\nu64_overflow = 18446744073709551616\n",
            "[project]\nhex_overflow = 0x1_0000_0000_0000_0000\n",
            "[project]\nmissing_val = \n",
            "[project]\nmissing_val_comment = # nothing\n",
        ];

        for bad in invalid_inputs {
            let err =
                parse_toml_subset(bad).expect_err(&format!("expected rejection for: {bad:?}"));
            let rendered = err.to_string();
            assert!(
                !rendered.contains('\x60'),
                "diagnostic must not contain backticks: {rendered}"
            );
        }
    }
}
