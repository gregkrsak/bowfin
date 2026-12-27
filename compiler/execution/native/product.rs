//! Partial coordinator-side product observations for N1.
//!
//! This module deliberately does **not** create an authenticated product or
//! permit native entry. It opens artifacts with `O_PATH` solely to inspect
//! metadata; it does not open or read their contents. P1 parsing/authentication,
//! safe readable reopen under immutable-mount custody, toolchain provenance,
//! relocation-aware object-to-entry proof, and the complete plan/replay seals
//! are unfinished prerequisites. A pathname observation cannot replace them.
//!
//! Linux/x86-64 is N1's selected host. `openat` is used only by the Rust
//! coordinator, never by generated native code. It adds one versioned libc
//! import that the existing final-import and rooted-call checks must inspect;
//! no exception to those checks is granted here.

use std::fs::{File, Metadata};
#[cfg(unix)]
use std::os::unix::fs::FileExt;
#[cfg(unix)]
use std::os::{
    fd::{AsRawFd, FromRawFd},
    raw::{c_char, c_int},
    unix::{ffi::OsStrExt, fs::MetadataExt},
};

use super::{
    carrier::N1AssociationV1,
    plan::{Backend, PlannedProduct, ProductEntry, ValidatedPlan},
    sha256,
};

// Linux UAPI asm-generic/fcntl.h constants used on the selected Unix host.
#[cfg(unix)]
const O_CLOEXEC: c_int = 0o2000000;
#[cfg(unix)]
const O_DIRECTORY: c_int = 0o200000;
#[cfg(unix)]
const O_NOFOLLOW: c_int = 0o400000;
#[cfg(unix)]
const O_PATH: c_int = 0o10000000;

#[cfg(unix)]
extern "C" {
    fn openat(dirfd: c_int, pathname: *const c_char, flags: c_int, ...) -> c_int;
}

// Win32 kernel32 handle metadata and path-resolution bindings used only when
// compiling the Stage N1 product-observation test suite on Windows hosts so
// NTFS 64-bit file-index identity, hard-link count, and reparse-point checks
// execute natively alongside the full workspace test inventory.
#[cfg(windows)]
const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
#[cfg(windows)]
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
#[cfg(windows)]
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;

#[cfg(windows)]
#[repr(C)]
struct WinByHandleFileInformation {
    file_attributes: u32,
    creation_time_low: u32,
    creation_time_high: u32,
    last_access_time_low: u32,
    last_access_time_high: u32,
    last_write_time_low: u32,
    last_write_time_high: u32,
    volume_serial_number: u32,
    file_size_high: u32,
    file_size_low: u32,
    number_of_links: u32,
    file_index_high: u32,
    file_index_low: u32,
}

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn GetFileInformationByHandle(
        file: *mut std::ffi::c_void,
        info: *mut WinByHandleFileInformation,
    ) -> i32;
    fn GetFinalPathNameByHandleW(
        file: *mut std::ffi::c_void,
        path: *mut u16,
        cch_file_path: u32,
        flags: u32,
    ) -> u32;
}

const PLAN_MAX: u64 = 65_536;

/// Finite physical/input bounds selected and justified by the eventual
/// workflow before inspection. These are *not* frozen semantic or plan limits.
/// No caller may silently expand them in response to a failed observation.
pub(super) struct PhysicalBounds {
    pub(super) p1: u64,
    pub(super) cargo_json: u64,
    pub(super) source: u64,
    pub(super) object: u64,
    pub(super) executable: u64,
    pub(super) work: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Profile {
    Dev,
    Release,
}
impl Profile {
    fn name(self) -> &'static str {
        match self {
            Self::Dev => "dev",
            Self::Release => "release",
        }
    }
    fn cargo_dir(self) -> &'static str {
        match self {
            Self::Dev => "debug",
            Self::Release => "release",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ExpectedBytes {
    pub(super) size: u64,
    pub(super) sha256: [u8; 32],
}

/// Untrusted metadata purportedly selected from the external P1 record.
/// Hashing those bytes does not establish that the selection really came from
/// that record; a strict decoder and independent P1/inspector custody proof
/// are still required before the information can have any authority.
pub(super) struct UntrustedSelection<'a> {
    pub(super) candidate: [u8; 20],
    pub(super) candidate_tree: [u8; 20],
    pub(super) profile: Profile,
    pub(super) entry: ProductEntry,
    /// The suffix selected by Cargo JSON, not an arbitrary path or symbol.
    pub(super) executable_suffix: &'a str,
    pub(super) p1: ExpectedBytes,
    pub(super) cargo_json: ExpectedBytes,
    pub(super) plan: ExpectedBytes,
    pub(super) product: ExpectedBytes,
    pub(super) source: ExpectedBytes,
    pub(super) intermediate: Option<ExpectedBytes>,
    pub(super) object: ExpectedBytes,
    pub(super) executable: ExpectedBytes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ProductObservationError {
    Scope,
    Resource,
    File,
    Changed,
    Association,
    Framing,
}

/// Limits belong to the product-inspection operation, not to an engine's
/// semantic comparison budget. The future coordinator must select and retain
/// them before decoding any untrusted bytes; exhausted limits fail closed.
pub(super) struct JsonLimits {
    pub(super) bytes: usize,
    pub(super) nodes: usize,
    pub(super) work: usize,
    pub(super) storage: usize,
    /// A proposed separately justified parser stack reservation. Source-level
    /// recursion bounds alone do not prove the pinned binary's frame sizes.
    pub(super) stack_reservation: usize,
}

enum Json<'a> {
    Null,
    Bool(bool),
    UInt(u64),
    String(&'a str),
    Array(Vec<Json<'a>>),
    Object(Vec<(&'a str, Json<'a>)>),
}

struct JsonParser<'a> {
    input: &'a [u8],
    position: usize,
    nodes: usize,
    limits: JsonLimits,
    work_left: usize,
    storage_left: usize,
    cargo: bool,
}

impl<'a> JsonParser<'a> {
    /// P1's fixed schema is ASCII JSON with unescaped strings, unsigned
    /// integers and null. Its deepest defined field is below eight nesting
    /// levels; each defined object/array has at most 64 direct children.
    /// Unrecognized representations fail closed rather than being normalized.
    fn new(input: &'a [u8], limits: JsonLimits) -> Result<Self, ProductObservationError> {
        if input.len() > limits.bytes || limits.nodes == 0 {
            return Err(ProductObservationError::Resource);
        }
        let initial_work = input
            .len()
            .checked_mul(2)
            .ok_or(ProductObservationError::Resource)?;
        let work_left = limits
            .work
            .checked_sub(initial_work)
            .ok_or(ProductObservationError::Resource)?;
        if !input.is_ascii() {
            return Err(ProductObservationError::Framing);
        }
        let minimum_stack = 9usize
            .checked_mul(std::mem::size_of::<Json<'_>>())
            .ok_or(ProductObservationError::Resource)?;
        if limits.stack_reservation < minimum_stack {
            return Err(ProductObservationError::Resource);
        }
        let storage_left = limits
            .storage
            .checked_sub(limits.stack_reservation)
            .ok_or(ProductObservationError::Resource)?;
        Ok(Self {
            input,
            position: 0,
            nodes: 0,
            limits,
            work_left,
            storage_left,
            cargo: false,
        })
    }

    // Cargo diagnostics may contain UTF-8 and escaped values. Escaped keys
    // remain excluded below so duplicate-key comparison cannot be bypassed
    // with an alternative spelling. Unsupported JSON forms fail closed.
    fn new_cargo(input: &'a [u8], limits: JsonLimits) -> Result<Self, ProductObservationError> {
        if input.len() > limits.bytes || limits.nodes == 0 {
            return Err(ProductObservationError::Resource);
        }
        // Account for whole-record UTF-8 validation, the lexical byte walk,
        // and validating borrowed string slices as UTF-8.
        let initial_work = input
            .len()
            .checked_mul(3)
            .ok_or(ProductObservationError::Resource)?;
        let work_left = limits
            .work
            .checked_sub(initial_work)
            .ok_or(ProductObservationError::Resource)?;
        let minimum_stack = 9usize
            .checked_mul(std::mem::size_of::<Json<'_>>())
            .ok_or(ProductObservationError::Resource)?;
        if limits.stack_reservation < minimum_stack {
            return Err(ProductObservationError::Resource);
        }
        let storage_left = limits
            .storage
            .checked_sub(limits.stack_reservation)
            .ok_or(ProductObservationError::Resource)?;
        std::str::from_utf8(input).map_err(|_| ProductObservationError::Framing)?;
        Ok(Self {
            input,
            position: 0,
            nodes: 0,
            limits,
            work_left,
            storage_left,
            cargo: true,
        })
    }

    fn spend(&mut self, n: usize) -> Result<(), ProductObservationError> {
        self.work_left = self
            .work_left
            .checked_sub(n)
            .ok_or(ProductObservationError::Resource)?;
        Ok(())
    }

    fn reserve<T>(&mut self, values: &mut Vec<T>) -> Result<(), ProductObservationError> {
        if values.len() >= 64 {
            return Err(ProductObservationError::Framing);
        }
        if values.capacity() == 0 {
            self.spend(1)?;
            let unit = std::mem::size_of::<T>();
            let bytes = 64usize
                .checked_mul(unit)
                .ok_or(ProductObservationError::Resource)?;
            if bytes > self.storage_left {
                return Err(ProductObservationError::Resource);
            }
            values
                .try_reserve_exact(64)
                .map_err(|_| ProductObservationError::Resource)?;
            // Cargo accounts the allocator-reported capacity, without assuming
            // try_reserve_exact exposes exactly the requested capacity. Keep
            // the pre-existing stricter P1 policy unchanged. Transient host
            // allocation still requires separate physical evidence.
            let actual = if self.cargo {
                values
                    .capacity()
                    .checked_mul(unit)
                    .ok_or(ProductObservationError::Resource)?
            } else {
                if values.capacity() != 64 {
                    return Err(ProductObservationError::Resource);
                }
                bytes
            };
            self.storage_left = self
                .storage_left
                .checked_sub(actual)
                .ok_or(ProductObservationError::Resource)?;
        }
        Ok(())
    }

    fn whitespace(&mut self) {
        while self.position < self.input.len()
            && matches!(self.input[self.position], b' ' | b'\t' | b'\r' | b'\n')
        {
            self.position += 1;
        }
    }

    fn byte(&mut self, expected: u8) -> Result<(), ProductObservationError> {
        if self.input.get(self.position) != Some(&expected) {
            return Err(ProductObservationError::Framing);
        }
        self.position += 1;
        Ok(())
    }

    fn string(&mut self) -> Result<&'a str, ProductObservationError> {
        self.byte(b'"')?;
        let start = self.position;
        while let Some(&byte) = self.input.get(self.position) {
            if byte == b'"' {
                let text = std::str::from_utf8(&self.input[start..self.position])
                    .map_err(|_| ProductObservationError::Framing)?;
                self.position += 1;
                return Ok(text);
            }
            if byte == b'\\' && self.cargo {
                self.position += 1;
                match self.input.get(self.position).copied() {
                    Some(b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't') => {
                        self.position += 1
                    }
                    Some(b'u') => {
                        let end = self
                            .position
                            .checked_add(5)
                            .ok_or(ProductObservationError::Resource)?;
                        let digits = self
                            .input
                            .get(self.position + 1..end)
                            .ok_or(ProductObservationError::Framing)?;
                        if !digits.iter().all(u8::is_ascii_hexdigit) {
                            return Err(ProductObservationError::Framing);
                        }
                        self.position = end;
                    }
                    _ => return Err(ProductObservationError::Framing),
                }
                continue;
            }
            if byte < 0x20 || (!self.cargo && !(0x20..=0x7e).contains(&byte)) || byte == b'\\' {
                return Err(ProductObservationError::Framing);
            }
            self.position += 1;
        }
        Err(ProductObservationError::Framing)
    }

    fn value(&mut self, depth: usize) -> Result<Json<'a>, ProductObservationError> {
        if depth > 8 {
            return Err(ProductObservationError::Framing);
        }
        self.spend(1)?;
        self.nodes = self
            .nodes
            .checked_add(1)
            .ok_or(ProductObservationError::Resource)?;
        if self.nodes > self.limits.nodes {
            return Err(ProductObservationError::Resource);
        }
        self.whitespace();
        match self.input.get(self.position).copied() {
            Some(b'"') => Ok(Json::String(self.string()?)),
            Some(b'n') => {
                if self
                    .input
                    .get(self.position..self.position.saturating_add(4))
                    != Some(&b"null"[..])
                {
                    return Err(ProductObservationError::Framing);
                }
                self.position += 4;
                Ok(Json::Null)
            }
            Some(b't')
                if self.cargo
                    && self
                        .input
                        .get(self.position..self.position.saturating_add(4))
                        == Some(&b"true"[..]) =>
            {
                self.position += 4;
                Ok(Json::Bool(true))
            }
            Some(b'f')
                if self.cargo
                    && self
                        .input
                        .get(self.position..self.position.saturating_add(5))
                        == Some(&b"false"[..]) =>
            {
                self.position += 5;
                Ok(Json::Bool(false))
            }
            Some(b'0'..=b'9') => {
                let start = self.position;
                let mut value = 0u64;
                while let Some(byte @ b'0'..=b'9') = self.input.get(self.position).copied() {
                    value = value
                        .checked_mul(10)
                        .and_then(|n| n.checked_add(u64::from(byte - b'0')))
                        .ok_or(ProductObservationError::Framing)?;
                    self.position += 1;
                }
                if self.position - start > 1 && self.input[start] == b'0' {
                    return Err(ProductObservationError::Framing);
                }
                Ok(Json::UInt(value))
            }
            Some(b'[') => {
                self.position += 1;
                let mut values = Vec::new();
                self.whitespace();
                if self.input.get(self.position) == Some(&b']') {
                    self.position += 1;
                    return Ok(Json::Array(values));
                }
                loop {
                    let value = self.value(depth + 1)?;
                    self.reserve(&mut values)?;
                    values.push(value);
                    self.whitespace();
                    match self.input.get(self.position) {
                        Some(b',') => {
                            self.position += 1;
                        }
                        Some(b']') => {
                            self.position += 1;
                            break;
                        }
                        _ => return Err(ProductObservationError::Framing),
                    }
                }
                Ok(Json::Array(values))
            }
            Some(b'{') => {
                self.position += 1;
                let mut values: Vec<(&'a str, Json<'a>)> = Vec::new();
                self.whitespace();
                if self.input.get(self.position) == Some(&b'}') {
                    self.position += 1;
                    return Ok(Json::Object(values));
                }
                loop {
                    self.whitespace();
                    let key = self.string()?;
                    if self.cargo {
                        self.spend(key.len())?;
                        if key.as_bytes().contains(&b'\\') {
                            return Err(ProductObservationError::Framing);
                        }
                    }
                    for (prior, _) in &values {
                        self.spend(
                            key.len()
                                .checked_add(prior.len())
                                .ok_or(ProductObservationError::Resource)?,
                        )?;
                        if *prior == key {
                            return Err(ProductObservationError::Framing);
                        }
                    }
                    self.whitespace();
                    self.byte(b':')?;
                    let value = self.value(depth + 1)?;
                    self.reserve(&mut values)?;
                    values.push((key, value));
                    self.whitespace();
                    match self.input.get(self.position) {
                        Some(b',') => {
                            self.position += 1;
                        }
                        Some(b'}') => {
                            self.position += 1;
                            break;
                        }
                        _ => return Err(ProductObservationError::Framing),
                    }
                }
                Ok(Json::Object(values))
            }
            _ => Err(ProductObservationError::Framing),
        }
    }

    fn parse(&mut self) -> Result<Json<'a>, ProductObservationError> {
        let result = self.value(0)?;
        self.whitespace();
        if self.position != self.input.len() {
            return Err(ProductObservationError::Framing);
        }
        Ok(result)
    }
}

fn object<'n, 'a>(
    value: &'n Json<'a>,
) -> Result<&'n [(&'a str, Json<'a>)], ProductObservationError> {
    match value {
        Json::Object(rows) => Ok(rows),
        _ => Err(ProductObservationError::Framing),
    }
}
fn array<'n, 'a>(value: &'n Json<'a>) -> Result<&'n [Json<'a>], ProductObservationError> {
    match value {
        Json::Array(rows) => Ok(rows),
        _ => Err(ProductObservationError::Framing),
    }
}
fn text<'a>(value: &Json<'a>) -> Result<&'a str, ProductObservationError> {
    match value {
        Json::String(value) => Ok(*value),
        _ => Err(ProductObservationError::Framing),
    }
}
fn number(value: &Json<'_>) -> Result<u64, ProductObservationError> {
    match value {
        Json::UInt(value) => Ok(*value),
        _ => Err(ProductObservationError::Framing),
    }
}
fn field<'n, 'a>(
    parser: &mut JsonParser<'a>,
    value: &'n Json<'a>,
    name: &str,
) -> Result<&'n Json<'a>, ProductObservationError> {
    for (key, item) in object(value)? {
        parser.spend(
            key.len()
                .checked_add(name.len())
                .ok_or(ProductObservationError::Resource)?,
        )?;
        if *key == name {
            return Ok(item);
        }
    }
    Err(ProductObservationError::Framing)
}
fn exact_keys<'a>(
    parser: &mut JsonParser<'a>,
    value: &Json<'a>,
    names: &[&str],
) -> Result<(), ProductObservationError> {
    if object(value)?.len() != names.len() {
        return Err(ProductObservationError::Framing);
    }
    for name in names {
        field(parser, value, name)?;
    }
    Ok(())
}
fn arguments<'a>(
    parser: &mut JsonParser<'a>,
    value: &Json<'a>,
    expected: &[&[&str]],
) -> Result<(), ProductObservationError> {
    let items = array(value)?;
    if items.len() != expected.len() {
        return Err(ProductObservationError::Association);
    }
    for (item, parts) in items.iter().zip(expected) {
        let actual = text(item)?;
        parser.spend(actual.len())?;
        if !fixed_path(actual, parts) {
            return Err(ProductObservationError::Association);
        }
    }
    Ok(())
}

const RUSTFLAGS: &str = "-C linker=/usr/bin/gcc-14 -C target-cpu=x86-64 -C relocation-model=pic -C code-model=small -C lto=off -C debuginfo=0 -C codegen-units=16 -C link-arg=-B/usr/bin/ -C link-arg=-Wl,--build-id=none -C link-arg=-Wl,-z,relro -C link-arg=-Wl,-z,now -C link-arg=-Wl,-z,nodynamic-undefined-weak";

fn environment<'a>(
    parser: &mut JsonParser<'a>,
    value: &Json<'a>,
    profile: Profile,
    link: bool,
) -> Result<(), ProductObservationError> {
    const FIXED: &[(&str, &str)] = &[
        ("HOME", "/work/n1/home"),
        ("PATH", "/opt/n1-rust/bin:/usr/bin:/bin"),
        ("LC_ALL", "C"),
        ("LANG", "C"),
        ("TZ", "UTC"),
        ("SOURCE_DATE_EPOCH", "0"),
        ("CARGO_HOME", "/work/n1/cargo-home"),
        ("TMPDIR", "/work/n1/tmp"),
        ("CARGO_NET_OFFLINE", "true"),
        ("CARGO_INCREMENTAL", "0"),
        ("RUST_BACKTRACE", "0"),
        ("RUSTC", "/opt/n1-rust/bin/rustc"),
        ("RUSTDOC", "/opt/n1-rust/bin/rustdoc"),
        ("CC", "/usr/bin/gcc-14"),
        ("AR", "/usr/bin/x86_64-linux-gnu-ar"),
        (
            "CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER",
            "/usr/bin/gcc-14",
        ),
    ];
    if object(value)?.len() != FIXED.len() + 2 {
        return Err(ProductObservationError::Association);
    }
    for (name, expected) in FIXED {
        let actual = text(field(parser, value, name)?)?;
        parser.spend(actual.len())?;
        if actual != *expected {
            return Err(ProductObservationError::Association);
        }
    }
    let out = text(field(parser, value, "BOWFIN_N1_OUT")?)?;
    parser.spend(out.len())?;
    if !fixed_path(out, &["/work/n1/", profile.name()]) {
        return Err(ProductObservationError::Association);
    }
    let flags = text(field(parser, value, "RUSTFLAGS")?)?;
    parser.spend(flags.len())?;
    if !link {
        if flags != RUSTFLAGS {
            return Err(ProductObservationError::Association);
        }
    } else {
        let mut remaining = flags
            .strip_prefix(RUSTFLAGS)
            .ok_or(ProductObservationError::Association)?;
        for route in ["llvm", "c"] {
            for root in ["compute", "trap", "short", "wide_trap"] {
                remaining = tail(
                    remaining,
                    &[
                        " -C link-arg=/work/n1/",
                        profile.name(),
                        "/",
                        root,
                        ".",
                        route,
                        ".o",
                    ],
                )
                .ok_or(ProductObservationError::Association)?;
            }
        }
        if !remaining.is_empty() {
            return Err(ProductObservationError::Association);
        }
    }
    Ok(())
}

fn cargo_arguments<'a>(
    parser: &mut JsonParser<'a>,
    value: &Json<'a>,
    profile: Profile,
    link: bool,
) -> Result<(), ProductObservationError> {
    let target = if link {
        "bed_038_n1"
    } else {
        "bed_038_n1_emit"
    };
    if link {
        arguments(
            parser,
            value,
            &[
                &["/opt/n1-rust/bin/cargo"],
                &["test"],
                &["--manifest-path"],
                &["/work/bowfin/Cargo.toml"],
                &["--package"],
                &["bowfin-compiler"],
                &["--test"],
                &[target],
                &["--profile"],
                &[profile.name()],
                &["--target"],
                &["x86_64-unknown-linux-gnu"],
                &["--locked"],
                &["--offline"],
                &["--target-dir"],
                &["/work/target/", profile.name()],
                &["--no-run"],
                &["--message-format=json"],
            ],
        )
    } else {
        arguments(
            parser,
            value,
            &[
                &["/opt/n1-rust/bin/cargo"],
                &["test"],
                &["--manifest-path"],
                &["/work/bowfin/Cargo.toml"],
                &["--package"],
                &["bowfin-compiler"],
                &["--test"],
                &[target],
                &["--profile"],
                &[profile.name()],
                &["--target"],
                &["x86_64-unknown-linux-gnu"],
                &["--locked"],
                &["--offline"],
                &["--target-dir"],
                &["/work/target/", profile.name()],
                &["--"],
                &["--exact"],
                &["bed_038_n1_emit"],
                &["--nocapture"],
            ],
        )
    }
}

fn producer_arguments<'a>(
    parser: &mut JsonParser<'a>,
    value: &Json<'a>,
    profile: Profile,
    root: &str,
    backend: Backend,
) -> Result<(), ProductObservationError> {
    let commands = array(value)?;
    let p = profile.name();
    match backend {
        Backend::DirectLlvm => {
            if commands.len() != 2 {
                return Err(ProductObservationError::Association);
            }
            arguments(
                parser,
                &commands[0],
                &[
                    &["/usr/bin/opt-18"],
                    &["-passes=default<O0>"],
                    &["-verify-each"],
                    &["-S"],
                    &["/work/n1/", p, "/", root, ".generated.ll"],
                    &["-o"],
                    &["/work/n1/", p, "/", root, ".optimized.ll"],
                ],
            )?;
            arguments(
                parser,
                &commands[1],
                &[
                    &["/usr/bin/llc-18"],
                    &["-O=0"],
                    &["-mtriple=x86_64-pc-linux-gnu"],
                    &["-mcpu=x86-64"],
                    &["-relocation-model=pic"],
                    &["-code-model=small"],
                    &["-filetype=obj"],
                    &["/work/n1/", p, "/", root, ".optimized.ll"],
                    &["-o"],
                    &["/work/n1/", p, "/", root, ".llvm.o"],
                ],
            )
        }
        Backend::RestrictedC => {
            if commands.len() != 1 {
                return Err(ProductObservationError::Association);
            }
            arguments(
                parser,
                &commands[0],
                &[
                    &["/usr/bin/gcc-14"],
                    &["-B/usr/bin/"],
                    &["-std=gnu17"],
                    &["-O0"],
                    &["-m64"],
                    &["-march=x86-64"],
                    &["-mtune=generic"],
                    &["-fPIC"],
                    &["-fno-common"],
                    &["-fno-strict-aliasing"],
                    &["-fvisibility=hidden"],
                    &["-fstack-protector-strong"],
                    &["-fcf-protection=full"],
                    &["-Wall"],
                    &["-Wextra"],
                    &["-Wconversion"],
                    &["-Werror"],
                    &["-c"],
                    &["/work/n1/", p, "/", root, ".generated.c"],
                    &["-o"],
                    &["/work/n1/", p, "/", root, ".c.o"],
                ],
            )
        }
    }
}
fn hex<const N: usize>(value: &str) -> Result<[u8; N], ProductObservationError> {
    if value.len() != N * 2 {
        return Err(ProductObservationError::Framing);
    }
    let mut result = [0u8; N];
    fn nibble(b: u8) -> Option<u8> {
        match b {
            b'0'..=b'9' => Some(b - b'0'),
            b'a'..=b'f' => Some(b - b'a' + 10),
            _ => None,
        }
    }
    for (index, pair) in value.as_bytes().chunks_exact(2).enumerate() {
        result[index] = (nibble(pair[0]).ok_or(ProductObservationError::Framing)? << 4)
            | nibble(pair[1]).ok_or(ProductObservationError::Framing)?;
    }
    Ok(result)
}
fn tail<'a>(value: &'a str, parts: &[&str]) -> Option<&'a str> {
    let mut rest = value;
    for part in parts {
        rest = rest.strip_prefix(part)?;
    }
    Some(rest)
}
fn fixed_path(value: &str, parts: &[&str]) -> bool {
    tail(value, parts) == Some("")
}

fn artifact<'a>(
    parser: &mut JsonParser<'a>,
    value: &Json<'a>,
    parts: &[&str],
) -> Result<ExpectedBytes, ProductObservationError> {
    exact_keys(parser, value, &["path", "size", "sha256"])?;
    let found = text(field(parser, value, "path")?)?;
    parser.spend(found.len())?;
    if !fixed_path(found, parts) {
        return Err(ProductObservationError::Scope);
    }
    Ok(ExpectedBytes {
        size: number(field(parser, value, "size")?)?,
        sha256: hex::<32>(text(field(parser, value, "sha256")?)?)?,
    })
}

type ShortShared = (
    ExpectedBytes,
    ExpectedBytes,
    Option<ExpectedBytes>,
    ExpectedBytes,
);

/// Decode and structurally reconcile a single selected P1 entry. This is only
/// an untrusted claim: Cargo JSON uniqueness, actual file bytes, external
/// inspection, mount custody and original approval are not established by
/// parsing. It deliberately returns no authority to enter.
pub(super) fn decode_p1<'a>(
    raw: &'a [u8],
    expected_p1: ExpectedBytes,
    expected_candidate: [u8; 20],
    expected_tree: [u8; 20],
    expected_toolchain: [u8; 32],
    profile: Profile,
    selected_root: usize,
    selected_backend: Backend,
    selected_entry: ProductEntry,
    physical: &PhysicalBounds,
    limits: JsonLimits,
) -> Result<UntrustedSelection<'a>, ProductObservationError> {
    if raw.len() as u64 != expected_p1.size || expected_p1.size > physical.p1 {
        return Err(ProductObservationError::Resource);
    }
    let mut parser = JsonParser::new(raw, limits)?;
    let record = parser.parse()?;
    // Hashing retains the parsed tree while the streaming SHA helper uses an
    // 8-KiB buffer. This is only a necessary lower bound; actual pinned-binary
    // stack-frame/peak evidence must still validate the reservation.
    let hash_stack_minimum = 8192usize
        .checked_add(9 * std::mem::size_of::<Json<'_>>())
        .ok_or(ProductObservationError::Resource)?;
    if parser.limits.stack_reservation < hash_stack_minimum {
        return Err(ProductObservationError::Resource);
    }
    // Each complete/padding block has 16 initial words, 48 schedule words and
    // 64 compression rounds. Reserve a conservative 8,192 source-work units
    // per block plus bytes copied/read and the bounded EOF/interruption
    // attempts. This is a source model, not measured machine instructions.
    let hash_blocks = raw
        .len()
        .checked_div(64)
        .and_then(|n| n.checked_add(2))
        .ok_or(ProductObservationError::Resource)?;
    let hash_work = hash_blocks
        .checked_mul(8192)
        .and_then(|n| {
            raw.len()
                .checked_mul(3)
                .and_then(|bytes| n.checked_add(bytes))
        })
        .and_then(|n| n.checked_add(17))
        .ok_or(ProductObservationError::Resource)?;
    parser.spend(hash_work)?;
    let mut bytes = std::io::Cursor::new(raw);
    let observed_digest = sha256::digest_reader_exact(&mut bytes, raw.len() as u64, physical.p1)
        .map_err(|_| ProductObservationError::Association)?;
    if observed_digest != expected_p1.sha256 {
        return Err(ProductObservationError::Association);
    }
    exact_keys(
        &mut parser,
        &record,
        &[
            "schema",
            "candidate",
            "tree",
            "profile",
            "material_sha256",
            "toolchain_observation_sha256",
            "emit_argv",
            "emit_environment",
            "link_argv",
            "link_environment",
            "cargo_json",
            "executable",
            "entries",
        ],
    )?;
    if text(field(&mut parser, &record, "schema")?)? != "n1-p1-bindings-v1"
        || hex::<20>(text(field(&mut parser, &record, "candidate")?)?)? != expected_candidate
        || hex::<20>(text(field(&mut parser, &record, "tree")?)?)? != expected_tree
        || text(field(&mut parser, &record, "profile")?)? != profile.name()
        || text(field(&mut parser, &record, "material_sha256")?)?
            != "4a731aca7e4fedf44c15ab8c650eb721c48471c0812bf5ce3aa578e24b182368"
        || hex::<32>(text(field(
            &mut parser,
            &record,
            "toolchain_observation_sha256",
        )?)?)?
            != expected_toolchain
    {
        return Err(ProductObservationError::Association);
    }
    let emit_argv = field(&mut parser, &record, "emit_argv")?;
    cargo_arguments(&mut parser, emit_argv, profile, false)?;
    let link_argv = field(&mut parser, &record, "link_argv")?;
    cargo_arguments(&mut parser, link_argv, profile, true)?;
    let emit_environment = field(&mut parser, &record, "emit_environment")?;
    environment(&mut parser, emit_environment, profile, false)?;
    let link_environment = field(&mut parser, &record, "link_environment")?;
    environment(&mut parser, link_environment, profile, true)?;
    let prof = profile.name();
    let cargo_record = field(&mut parser, &record, "cargo_json")?;
    let cargo = artifact(
        &mut parser,
        cargo_record,
        &["/work/n1/", prof, "/cargo-test.jsonl"],
    )?;
    let executable_record = field(&mut parser, &record, "executable")?;
    exact_keys(&mut parser, executable_record, &["path", "size", "sha256"])?;
    let executable_path = text(field(&mut parser, executable_record, "path")?)?;
    parser.spend(executable_path.len())?;
    let executable_suffix = tail(
        executable_path,
        &[
            "/work/target/",
            prof,
            "/x86_64-unknown-linux-gnu/",
            profile.cargo_dir(),
            "/deps/bed_038_n1-",
        ],
    )
    .ok_or(ProductObservationError::Scope)?;
    if !suffix_valid(executable_suffix) {
        return Err(ProductObservationError::Scope);
    }
    let executable = ExpectedBytes {
        size: number(field(&mut parser, executable_record, "size")?)?,
        sha256: hex::<32>(text(field(&mut parser, executable_record, "sha256")?)?)?,
    };
    let entries = array(field(&mut parser, &record, "entries")?)?;
    if entries.len() != 10 {
        return Err(ProductObservationError::Framing);
    }
    let mut seen = 0u16;
    let mut descriptors = [[0u8; 32]; 10];
    let mut descriptor_count = 0usize;
    let mut short: [Option<ShortShared>; 2] = [None, None];
    let mut chosen = None;
    // Fixed ten-entry uniqueness, descriptor and shared-object comparisons,
    // hex decoding, fixed entry-name checks and bounded schema overhead.
    parser.spend(10 * 10 * 32 + 16_384)?;
    for item in entries {
        exact_keys(
            &mut parser,
            item,
            &[
                "root",
                "route",
                "variant",
                "entry",
                "plan",
                "product",
                "source",
                "intermediate",
                "object",
                "producer_argv",
                "producer_environment",
            ],
        )?;
        let root = text(field(&mut parser, item, "root")?)?;
        let route = text(field(&mut parser, item, "route")?)?;
        let variant = text(field(&mut parser, item, "variant")?)?;
        let (root_index, root_id) = match root {
            "compute" => (0, 2),
            "trap" => (1, 3),
            "short" => (2, 4),
            "wide_trap" => (3, 6),
            _ => return Err(ProductObservationError::Scope),
        };
        let (route_index, backend, extension) = match route {
            "llvm" => (0, Backend::DirectLlvm, "ll"),
            "c" => (1, Backend::RestrictedC, "c"),
            _ => return Err(ProductObservationError::Scope),
        };
        let (index, entry) = match variant {
            "normal" => (root_index * 2 + route_index, ProductEntry::Normal),
            "short_rhs_control" if root_id == 4 => (8 + route_index, ProductEntry::ShortRhsControl),
            _ => return Err(ProductObservationError::Scope),
        };
        let bit = 1u16 << index;
        if seen & bit != 0 {
            return Err(ProductObservationError::Framing);
        }
        seen |= bit;
        let name = text(field(&mut parser, item, "entry")?)?;
        let name_tail = if entry == ProductEntry::Normal {
            root
        } else {
            "short_rhs_control"
        };
        if !fixed_path(name, &["b38_n1_", route, "_", name_tail]) {
            return Err(ProductObservationError::Scope);
        }
        let plan_record = field(&mut parser, item, "plan")?;
        let plan = artifact(
            &mut parser,
            plan_record,
            &["/work/n1/", prof, "/", root, ".", route, ".plan.bin"],
        )?;
        let product_record = field(&mut parser, item, "product")?;
        let product = artifact(
            &mut parser,
            product_record,
            &[
                "/work/n1/",
                prof,
                "/",
                root,
                ".",
                route,
                ".",
                variant,
                ".product.bin",
            ],
        )?;
        let source_record = field(&mut parser, item, "source")?;
        let source = artifact(
            &mut parser,
            source_record,
            &["/work/n1/", prof, "/", root, ".generated.", extension],
        )?;
        let object_record = field(&mut parser, item, "object")?;
        let object = artifact(
            &mut parser,
            object_record,
            &["/work/n1/", prof, "/", root, ".", route, ".o"],
        )?;
        let intermediate_value = field(&mut parser, item, "intermediate")?;
        let intermediate = if backend == Backend::DirectLlvm {
            Some(artifact(
                &mut parser,
                intermediate_value,
                &["/work/n1/", prof, "/", root, ".optimized.ll"],
            )?)
        } else if matches!(intermediate_value, Json::Null) {
            None
        } else {
            return Err(ProductObservationError::Framing);
        };
        let argv = field(&mut parser, item, "producer_argv")?;
        producer_arguments(&mut parser, argv, profile, root, backend)?;
        let producer_environment = field(&mut parser, item, "producer_environment")?;
        environment(&mut parser, producer_environment, profile, false)?;
        if descriptors[..descriptor_count].contains(&product.sha256) {
            return Err(ProductObservationError::Association);
        }
        descriptors[descriptor_count] = product.sha256;
        descriptor_count += 1;
        if root_id == 4 {
            let shared = (plan, source, intermediate, object);
            if short[route_index].is_some_and(|prior| prior != shared) {
                return Err(ProductObservationError::Association);
            }
            short[route_index] = Some(shared);
        }
        if root_id == selected_root && backend == selected_backend && entry == selected_entry {
            if chosen.is_some() {
                return Err(ProductObservationError::Association);
            }
            chosen = Some((plan, product, source, intermediate, object));
        }
    }
    if seen != (1u16 << 10) - 1 || descriptor_count != 10 {
        return Err(ProductObservationError::Framing);
    }
    let (plan, product, source, intermediate, object) =
        chosen.ok_or(ProductObservationError::Scope)?;
    Ok(UntrustedSelection {
        candidate: expected_candidate,
        candidate_tree: expected_tree,
        profile,
        entry: selected_entry,
        executable_suffix,
        p1: expected_p1,
        cargo_json: cargo,
        plan,
        product,
        source,
        intermediate,
        object,
        executable,
    })
}

/// Check actual retained Cargo JSONL bytes against the untrusted P1 selection.
/// This returns no authority: authenticated P1/source/tool custody, inspected
/// executable bytes, and the linked entry remain independent prerequisites.
///
/// This is a deliberately bounded JSON subset. It supports UTF-8 and escaped
/// values (as in Cargo diagnostics), booleans, unsigned integers, null,
/// arrays and objects. Escaped keys, other number forms, excessive depth or
/// width, and other unsupported forms fail closed. Relevant identity strings
/// must match the literal P1 names/paths, with no normalization of escapes.
/// The caller supplies finite physical/work/storage limits; the recursion
/// reservation is a source-level minimum, not a measured stack-frame proof.
// Match the current checkpoint's standalone Cargo selector bounds. These are
// helper policy, not additional frozen language or admission requirements.
const CARGO_JSON_MAX_BYTES: usize = 64 * 1024 * 1024;
const CARGO_JSON_MAX_LINE: usize = 4 * 1024 * 1024;

fn cargo_json_size_within_checkpoint_cap(bytes: usize) -> bool {
    bytes <= CARGO_JSON_MAX_BYTES
}

pub(super) fn check_cargo_json_selection(
    raw: &[u8],
    selection: &UntrustedSelection<'_>,
    physical: &PhysicalBounds,
    limits: JsonLimits,
) -> Result<(), ProductObservationError> {
    if !suffix_valid(selection.executable_suffix)
        || raw.len() as u64 != selection.cargo_json.size
        || selection.cargo_json.size > physical.cargo_json
        || raw.len() > limits.bytes
        || !cargo_json_size_within_checkpoint_cap(raw.len())
        || u64::try_from(limits.work).map_err(|_| ProductObservationError::Resource)?
            > physical.work
        || raw.last() != Some(&b'\n')
    {
        return Err(ProductObservationError::Resource);
    }
    let hash_stack_minimum = 8192usize
        .checked_add(9 * std::mem::size_of::<Json<'_>>())
        .ok_or(ProductObservationError::Resource)?;
    if limits.stack_reservation < hash_stack_minimum || limits.storage < limits.stack_reservation {
        return Err(ProductObservationError::Resource);
    }
    let blocks = raw
        .len()
        .checked_div(64)
        .and_then(|n| n.checked_add(2))
        .ok_or(ProductObservationError::Resource)?;
    let hash_work = blocks
        .checked_mul(8192)
        .and_then(|n| {
            raw.len()
                .checked_mul(3)
                .and_then(|bytes| n.checked_add(bytes))
        })
        .and_then(|n| n.checked_add(17))
        .ok_or(ProductObservationError::Resource)?;
    // Reserve a separate byte pass for splitting the retained JSONL records.
    let mut work = limits
        .work
        .checked_sub(hash_work)
        .and_then(|remaining| remaining.checked_sub(raw.len()))
        .ok_or(ProductObservationError::Resource)?;
    let digest = sha256::digest_reader_exact(
        &mut std::io::Cursor::new(raw),
        selection.cargo_json.size,
        physical.cargo_json,
    )
    .map_err(|_| ProductObservationError::Association)?;
    if digest != selection.cargo_json.sha256 {
        return Err(ProductObservationError::Association);
    }
    let mut storage = limits.storage;
    let mut nodes = limits.nodes;
    let mut matches = 0usize;
    for terminated in raw.split_inclusive(|byte| *byte == b'\n') {
        let line = terminated
            .strip_suffix(b"\n")
            .ok_or(ProductObservationError::Framing)?;
        // The existing, separately charged split pass visits these bytes;
        // checking the resulting slice length does not scan the line again.
        if line.len() > CARGO_JSON_MAX_LINE {
            return Err(ProductObservationError::Resource);
        }
        let mut parser = JsonParser::new_cargo(
            line,
            JsonLimits {
                bytes: limits.bytes,
                nodes,
                work,
                storage,
                stack_reservation: limits.stack_reservation,
            },
        )?;
        let record = parser.parse()?;
        // Every Cargo line must be an object. Missing or mistyped reason fails
        // closed; the pinned Cargo records always have this field.
        let reason = text(field(&mut parser, &record, "reason")?)?;
        parser.spend(
            reason
                .len()
                .checked_mul(2)
                .ok_or(ProductObservationError::Resource)?,
        )?;
        if reason.as_bytes().contains(&b'\\') {
            return Err(ProductObservationError::Framing);
        }
        if reason == "compiler-artifact" {
            let target = field(&mut parser, &record, "target")?;
            let name = text(field(&mut parser, target, "name")?)?;
            parser.spend(
                name.len()
                    .checked_mul(2)
                    .ok_or(ProductObservationError::Resource)?,
            )?;
            if name.as_bytes().contains(&b'\\') {
                return Err(ProductObservationError::Framing);
            }
            if name == "bed_038_n1" {
                matches = matches
                    .checked_add(1)
                    .ok_or(ProductObservationError::Resource)?;
                if matches != 1 {
                    return Err(ProductObservationError::Association);
                }
                let kinds = array(field(&mut parser, target, "kind")?)?;
                if kinds.len() != 1 || text(&kinds[0])? != "test" {
                    return Err(ProductObservationError::Association);
                }
                let profile = field(&mut parser, &record, "profile")?;
                if !matches!(field(&mut parser, profile, "test")?, Json::Bool(true)) {
                    return Err(ProductObservationError::Association);
                }
                let executable = text(field(&mut parser, &record, "executable")?)?;
                parser.spend(executable.len())?;
                if !fixed_path(
                    executable,
                    &[
                        "/work/target/",
                        selection.profile.name(),
                        "/x86_64-unknown-linux-gnu/",
                        selection.profile.cargo_dir(),
                        "/deps/bed_038_n1-",
                        selection.executable_suffix,
                    ],
                ) {
                    return Err(ProductObservationError::Association);
                }
            }
        }
        nodes = nodes
            .checked_sub(parser.nodes)
            .ok_or(ProductObservationError::Resource)?;
        work = parser.work_left;
        storage = parser.storage_left;
    }
    if matches != 1 {
        return Err(ProductObservationError::Association);
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp {
    device: u64,
    inode: u64,
    mode: u32,
    links: u64,
    uid: u32,
    gid: u32,
    size: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}

#[cfg(unix)]
fn stamp(meta: &Metadata) -> Stamp {
    Stamp {
        device: meta.dev(),
        inode: meta.ino(),
        mode: meta.mode(),
        links: meta.nlink(),
        uid: meta.uid(),
        gid: meta.gid(),
        size: meta.size(),
        modified: (meta.mtime(), meta.mtime_nsec()),
        changed: (meta.ctime(), meta.ctime_nsec()),
    }
}

// Compute a platform file-identity stamp from an open descriptor and metadata.
// Unix uses stat inode, device, mode, and timestamps directly; Windows queries
// GetFileInformationByHandle for volume serial number, 64-bit NTFS file index,
// link count, attributes, and FILETIME stamps.
#[cfg(unix)]
fn stamp_for_file(_file: &File, meta: &Metadata) -> Result<Stamp, ProductObservationError> {
    Ok(stamp(meta))
}

#[cfg(windows)]
fn query_windows_handle_info(
    file: &File,
) -> Result<WinByHandleFileInformation, ProductObservationError> {
    use std::os::windows::io::AsRawHandle;
    let mut info = WinByHandleFileInformation {
        file_attributes: 0,
        creation_time_low: 0,
        creation_time_high: 0,
        last_access_time_low: 0,
        last_access_time_high: 0,
        last_write_time_low: 0,
        last_write_time_high: 0,
        volume_serial_number: 0,
        file_size_high: 0,
        file_size_low: 0,
        number_of_links: 0,
        file_index_high: 0,
        file_index_low: 0,
    };
    // SAFETY: file owns a live Win32 HANDLE across this call and info points to
    // a writable stack-allocated BY_HANDLE_FILE_INFORMATION structure.
    let ok = unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) };
    if ok == 0 {
        return Err(ProductObservationError::File);
    }
    Ok(info)
}

#[cfg(windows)]
fn stamp_for_file(file: &File, meta: &Metadata) -> Result<Stamp, ProductObservationError> {
    use std::os::windows::fs::MetadataExt;
    let info = query_windows_handle_info(file)?;
    let inode = (u64::from(info.file_index_high) << 32) | u64::from(info.file_index_low);
    let size = (u64::from(info.file_size_high) << 32) | u64::from(info.file_size_low);
    Ok(Stamp {
        device: u64::from(info.volume_serial_number),
        inode,
        mode: info.file_attributes,
        links: u64::from(info.number_of_links),
        uid: 0,
        gid: 0,
        size: size.max(meta.file_size()),
        modified: (
            i64::from(info.last_write_time_high),
            i64::from(info.last_write_time_low),
        ),
        changed: (
            i64::from(info.creation_time_high),
            i64::from(info.creation_time_low),
        ),
    })
}

#[cfg(unix)]
fn has_single_hard_link(_file: &File, meta: &Metadata) -> bool {
    meta.nlink() == 1
}

#[cfg(windows)]
fn has_single_hard_link(file: &File, _meta: &Metadata) -> bool {
    query_windows_handle_info(file)
        .map(|info| info.number_of_links == 1)
        .unwrap_or(false)
}

#[cfg(unix)]
fn directory(meta: &Metadata) -> bool {
    meta.is_dir() && meta.uid() == 0 && meta.gid() == 0 && meta.mode() & 0o7022 == 0
}

#[cfg(windows)]
fn directory(meta: &Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    meta.is_dir() && (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) == 0
}

#[cfg(unix)]
fn regular_file(_file: &File, meta: &Metadata, expected: ExpectedBytes) -> bool {
    meta.is_file()
        && meta.uid() == 0
        && meta.gid() == 0
        && meta.nlink() == 1
        && meta.mode() & 0o7022 == 0
        && meta.size() == expected.size
}

#[cfg(windows)]
fn regular_file(file: &File, meta: &Metadata, expected: ExpectedBytes) -> bool {
    use std::os::windows::fs::MetadataExt;
    meta.is_file()
        && (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) == 0
        && has_single_hard_link(file, meta)
        && meta.file_size() == expected.size
}

// Open a directory handle suitable for descriptor-relative child lookup.
#[cfg(unix)]
fn open_directory_for_observation(path: &std::path::Path) -> std::io::Result<File> {
    File::open(path)
}

#[cfg(windows)]
fn open_directory_for_observation(path: &std::path::Path) -> std::io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    // Include FILE_FLAG_OPEN_REPARSE_POINT alongside FILE_FLAG_BACKUP_SEMANTICS
    // so directory(&root) inspects the root entry itself and refuses any
    // symlink or junction root symmetrically with child().
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

// Descriptor-relative opening prevents a symlink in any path component from
// being followed. On Unix, the stack buffer is NUL-terminated across openat
// with O_PATH and O_NOFOLLOW. On Windows, GetFinalPathNameByHandleW resolves
// the held directory handle and opens the direct child with
// FILE_FLAG_OPEN_REPARSE_POINT while rejecting any reparse-point target.
#[cfg(unix)]
fn child(parent: &File, name: &str, is_directory: bool) -> Result<File, ProductObservationError> {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.len() > 255
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        return Err(ProductObservationError::Scope);
    }
    let mut component = [0u8; 256];
    component[..name.len()].copy_from_slice(name.as_bytes());
    let flags = O_PATH | O_CLOEXEC | O_NOFOLLOW | if is_directory { O_DIRECTORY } else { 0 };
    // SAFETY: parent is a live owned descriptor; component is a valid
    // NUL-terminated byte string. No mode argument is required without
    // O_CREAT. openat returns a new descriptor or a negative error.
    let raw = unsafe {
        openat(
            parent.as_raw_fd(),
            component.as_ptr().cast::<c_char>(),
            flags,
        )
    };
    if raw < 0 {
        return Err(ProductObservationError::File);
    }
    // SAFETY: raw is a newly returned, nonnegative descriptor and no other
    // File owns it. File closes it on every subsequent failure path.
    Ok(unsafe { File::from_raw_fd(raw) })
}

#[cfg(windows)]
fn child(parent: &File, name: &str, is_directory: bool) -> Result<File, ProductObservationError> {
    use std::ffi::OsString;
    use std::os::windows::{
        ffi::OsStringExt,
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    };
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.len() > 255
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        return Err(ProductObservationError::Scope);
    }
    let mut wide_buf = vec![0u16; 4096];
    // SAFETY: parent owns a live Win32 directory HANDLE and wide_buf provides
    // writable storage for 4096 UTF-16 code units.
    let len = unsafe {
        GetFinalPathNameByHandleW(
            parent.as_raw_handle(),
            wide_buf.as_mut_ptr(),
            wide_buf.len() as u32,
            0,
        )
    } as usize;
    if len == 0 || len >= wide_buf.len() {
        return Err(ProductObservationError::File);
    }
    let parent_path = std::path::PathBuf::from(OsString::from_wide(&wide_buf[..len]));
    let target = parent_path.join(name);
    let flags = FILE_FLAG_OPEN_REPARSE_POINT
        | if is_directory {
            FILE_FLAG_BACKUP_SEMANTICS
        } else {
            0
        };
    let opened = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(flags)
        .open(&target)
        .map_err(|_| ProductObservationError::File)?;
    let meta = opened
        .metadata()
        .map_err(|_| ProductObservationError::File)?;
    if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
        return Err(ProductObservationError::File);
    }
    if is_directory != meta.is_dir() {
        return Err(ProductObservationError::File);
    }
    Ok(opened)
}

struct ObservedDirectory {
    file: File,
    initial: Stamp,
}

fn open_absolute(path: &str) -> Result<(File, Vec<ObservedDirectory>), ProductObservationError> {
    if !path.starts_with('/') || path.len() > 4096 || path.ends_with('/') {
        return Err(ProductObservationError::Scope);
    }
    let mut components = path[1..].split('/').peekable();
    let root_file = open_directory_for_observation(std::path::Path::new("/"))
        .map_err(|_| ProductObservationError::File)?;
    let root = root_file
        .metadata()
        .map_err(|_| ProductObservationError::File)?;
    if !directory(&root) {
        return Err(ProductObservationError::File);
    }
    let root_initial = stamp_for_file(&root_file, &root)?;
    let mut ancestors = Vec::new();
    ancestors
        .try_reserve_exact(16)
        .map_err(|_| ProductObservationError::Resource)?;
    ancestors.push(ObservedDirectory {
        file: root_file,
        initial: root_initial,
    });
    while let Some(name) = components.next() {
        let is_directory = components.peek().is_some();
        let parent = ancestors.last().ok_or(ProductObservationError::Scope)?;
        let next = child(&parent.file, name, is_directory)?;
        if is_directory {
            let meta = next.metadata().map_err(|_| ProductObservationError::File)?;
            if !directory(&meta) {
                return Err(ProductObservationError::File);
            }
            if ancestors.len() == 16 {
                return Err(ProductObservationError::Scope);
            }
            let next_initial = stamp_for_file(&next, &meta)?;
            ancestors.push(ObservedDirectory {
                file: next,
                initial: next_initial,
            });
        } else {
            return Ok((next, ancestors));
        }
    }
    Err(ProductObservationError::Scope)
}

fn path(parts: &[&str]) -> Result<String, ProductObservationError> {
    let size = parts
        .iter()
        .try_fold(0usize, |n, part| n.checked_add(part.len()))
        .ok_or(ProductObservationError::Resource)?;
    if size > 4096 {
        return Err(ProductObservationError::Scope);
    }
    let mut out = String::new();
    out.try_reserve_exact(size)
        .map_err(|_| ProductObservationError::Resource)?;
    for part in parts {
        out.push_str(part);
    }
    Ok(out)
}

struct ObservedFile {
    path: String,
    file: File,
    initial: Stamp,
    ancestors: Vec<ObservedDirectory>,
    expected: ExpectedBytes,
}

/// One bounded diagnostic byte observation of a readable descriptor matching
/// an already held object. Neither the opener nor immutable-mount, executable,
/// producer, tool, or linked-entry custody is established by this value.
/// The original held descriptor must outlive the retained readable descriptor.
struct RetainedDiagnosticBytes<'h> {
    _held: &'h File,
    _readable: File,
    _initial: Stamp,
    _digest: [u8; 32],
}

// `read_at` avoids changing the caller's file position. The digest reader
// supplies the exact-EOF test and limits interrupted reads. Every read attempt
// spends one local diagnostic work unit before entering the operating system.
struct PositionalRead<'f, 'w> {
    file: &'f File,
    offset: u64,
    work: &'w mut DiagnosticByteWork,
}

struct DiagnosticByteWork {
    remaining: u64,
    spent: u64,
    exhausted: bool,
}

impl DiagnosticByteWork {
    fn spend(&mut self, units: u64) -> Result<(), ProductObservationError> {
        if self.exhausted {
            return Err(ProductObservationError::Resource);
        }
        let Some(left) = self.remaining.checked_sub(units) else {
            self.exhausted = true;
            return Err(ProductObservationError::Resource);
        };
        let Some(spent) = self.spent.checked_add(units) else {
            self.exhausted = true;
            return Err(ProductObservationError::Resource);
        };
        self.remaining = left;
        self.spent = spent;
        Ok(())
    }
}

impl std::io::Read for PositionalRead<'_, '_> {
    fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
        self.work
            .spend(1)
            .map_err(|_| std::io::Error::from(std::io::ErrorKind::Other))?;
        #[cfg(unix)]
        let count = self.file.read_at(bytes, self.offset)?;
        #[cfg(windows)]
        let count = {
            // Win32 synchronous OVERLAPPED ReadFile updates the handle cursor, so
            // save and restore stream_position around seek_read to preserve the
            // caller's file offset identically to POSIX pread.
            use std::io::{Seek, SeekFrom};
            use std::os::windows::fs::FileExt;
            let mut handle_ref = self.file;
            let saved = handle_ref.stream_position()?;
            let result = handle_ref.seek_read(bytes, self.offset);
            let _ = handle_ref.seek(SeekFrom::Start(saved));
            result?
        };
        self.offset = self
            .offset
            .checked_add(count as u64)
            .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::InvalidData))?;
        Ok(count)
    }
}

/// `expected` and the caller's held descriptor are diagnostic inputs, not
/// approval. No pathname is opened here. The fixed hash reservation follows
/// the existing P1 source-work model; it is not a complete shared-account,
/// allocator, stack, or machine-instruction proof. `work` remains held by the
/// caller on every result, so already spent diagnostic units are not refunded.
fn retained_readable_bytes<'h>(
    held: &'h File,
    initial: Stamp,
    readable: File,
    expected: ExpectedBytes,
    maximum: u64,
    work: &mut DiagnosticByteWork,
) -> Result<RetainedDiagnosticBytes<'h>, ProductObservationError> {
    if expected.size > maximum {
        return Err(ProductObservationError::Resource);
    }
    if initial.size != expected.size {
        return Err(ProductObservationError::Association);
    }
    // The existing P1 model reserves a conservative per-block source-work
    // bound; it is deliberately identified as a reservation, not actual work.
    let Some(blocks) = expected.size.checked_div(64).and_then(|n| n.checked_add(2)) else {
        work.exhausted = true;
        return Err(ProductObservationError::Resource);
    };
    let Some(hash_reservation) = blocks
        .checked_mul(8192)
        .and_then(|n| expected.size.checked_mul(3).and_then(|b| n.checked_add(b)))
    else {
        work.exhausted = true;
        return Err(ProductObservationError::Resource);
    };
    work.spend(1)?;
    let before_held = held.metadata().map_err(|_| ProductObservationError::File)?;
    if !before_held.is_file()
        || !has_single_hard_link(held, &before_held)
        || stamp_for_file(held, &before_held)? != initial
    {
        return Err(ProductObservationError::Changed);
    }
    work.spend(1)?;
    let before_readable = readable
        .metadata()
        .map_err(|_| ProductObservationError::File)?;
    if !before_readable.is_file()
        || !has_single_hard_link(&readable, &before_readable)
        || stamp_for_file(&readable, &before_readable)? != initial
    {
        return Err(ProductObservationError::Association);
    }
    work.spend(hash_reservation)?;
    let mut reader = PositionalRead {
        file: &readable,
        offset: 0,
        work,
    };
    let digest =
        sha256::digest_reader_exact(&mut reader, expected.size, maximum).map_err(|error| {
            match error {
                sha256::ReadDigestError::Io(std::io::ErrorKind::Other) if reader.work.exhausted => {
                    ProductObservationError::Resource
                }
                _ => ProductObservationError::File,
            }
        })?;
    if digest != expected.sha256 {
        return Err(ProductObservationError::Association);
    }
    work.spend(1)?;
    let after_held = held.metadata().map_err(|_| ProductObservationError::File)?;
    work.spend(1)?;
    let after_readable = readable
        .metadata()
        .map_err(|_| ProductObservationError::File)?;
    if stamp_for_file(held, &after_held)? != initial
        || stamp_for_file(&readable, &after_readable)? != initial
    {
        return Err(ProductObservationError::Changed);
    }
    Ok(RetainedDiagnosticBytes {
        _held: held,
        _readable: readable,
        _initial: initial,
        _digest: digest,
    })
}

impl ObservedFile {
    /// Diagnostic only. The caller supplies the already-open descriptor; the
    /// function never reopens a pathname or authenticates how it was opened.
    fn inspect_readable(
        &self,
        readable: File,
        maximum: u64,
        work: &mut DiagnosticByteWork,
    ) -> Result<RetainedDiagnosticBytes<'_>, ProductObservationError> {
        retained_readable_bytes(
            &self.file,
            self.initial,
            readable,
            self.expected,
            maximum,
            work,
        )
    }

    fn open(
        path: String,
        expected: ExpectedBytes,
        maximum: u64,
    ) -> Result<Self, ProductObservationError> {
        if expected.size > maximum {
            return Err(ProductObservationError::Resource);
        }
        let (file, ancestors) = open_absolute(&path)?;
        let before = file.metadata().map_err(|_| ProductObservationError::File)?;
        if !regular_file(&file, &before, expected) {
            return Err(ProductObservationError::File);
        }
        let before_stamp = stamp_for_file(&file, &before)?;
        let after = file.metadata().map_err(|_| ProductObservationError::File)?;
        if before_stamp != stamp_for_file(&file, &after)? {
            return Err(ProductObservationError::Changed);
        }
        Ok(Self {
            path,
            file,
            initial: before_stamp,
            ancestors,
            expected,
        })
    }

    /// Compare the held object and a freshly descriptor-walked pathname, then
    /// check its metadata. This detects observed replacement and metadata
    /// drift, not byte changes with identical metadata or change-and-restore.
    /// Readable reopen and continuous read-only mount/process custody remain
    /// independent prerequisites.
    fn recheck(&self) -> Result<(), ProductObservationError> {
        let held = self
            .file
            .metadata()
            .map_err(|_| ProductObservationError::File)?;
        if stamp_for_file(&self.file, &held)? != self.initial {
            return Err(ProductObservationError::Changed);
        }
        for ancestor in &self.ancestors {
            let held = ancestor
                .file
                .metadata()
                .map_err(|_| ProductObservationError::File)?;
            if !directory(&held) || stamp_for_file(&ancestor.file, &held)? != ancestor.initial {
                return Err(ProductObservationError::Changed);
            }
        }
        let (fresh, ancestors) = open_absolute(&self.path)?;
        if ancestors.len() != self.ancestors.len()
            || ancestors
                .iter()
                .zip(&self.ancestors)
                .any(|(a, b)| a.initial != b.initial)
        {
            return Err(ProductObservationError::Changed);
        }
        let before = fresh
            .metadata()
            .map_err(|_| ProductObservationError::File)?;
        if !regular_file(&fresh, &before, self.expected)
            || stamp_for_file(&fresh, &before)? != self.initial
        {
            return Err(ProductObservationError::Changed);
        }
        let after = fresh
            .metadata()
            .map_err(|_| ProductObservationError::File)?;
        if stamp_for_file(&fresh, &after)? != self.initial {
            return Err(ProductObservationError::Changed);
        }
        Ok(())
    }
}

fn root_name(id: usize) -> Result<&'static str, ProductObservationError> {
    match id {
        2 => Ok("compute"),
        3 => Ok("trap"),
        4 => Ok("short"),
        6 => Ok("wide_trap"),
        _ => Err(ProductObservationError::Scope),
    }
}

fn suffix_valid(suffix: &str) -> bool {
    (16..=64).contains(&suffix.len())
        && suffix
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Partial, held-descriptor observations only. No method returns a product
/// seal or a native function pointer, and LocalReplay cannot consume this as
/// authority. The required P1 parser/handoff, mount custody and linked-entry
/// proof have not been implemented in this module.
pub(super) struct PartialProductObservation<'g, 'p, 'a> {
    _validated: &'g ValidatedPlan<'p, 'a>,
    _product: &'g PlannedProduct<'p, 'a>,
    _candidate: [u8; 20],
    _candidate_tree: [u8; 20],
    _entry: ProductEntry,
    _association: N1AssociationV1,
    files: Vec<ObservedFile>,
    executable_index: usize,
    recheck_work: u64,
}

// Verify that the currently executing test binary matches the observed
// executable descriptor and path.
#[cfg(unix)]
fn verify_running_executable(executable: &ObservedFile) -> Result<(), ProductObservationError> {
    let actual = std::fs::metadata("/proc/self/exe").map_err(|_| ProductObservationError::File)?;
    let named = std::fs::read_link("/proc/self/exe").map_err(|_| ProductObservationError::File)?;
    if stamp(&actual) != executable.initial
        || named.as_os_str().as_bytes() != executable.path.as_bytes()
    {
        return Err(ProductObservationError::Association);
    }
    Ok(())
}

#[cfg(windows)]
fn verify_running_executable(executable: &ObservedFile) -> Result<(), ProductObservationError> {
    let named = std::env::current_exe().map_err(|_| ProductObservationError::File)?;
    let exe_file = File::open(&named).map_err(|_| ProductObservationError::File)?;
    let actual = exe_file
        .metadata()
        .map_err(|_| ProductObservationError::File)?;
    if stamp_for_file(&exe_file, &actual)? != executable.initial
        || named.to_str() != Some(executable.path.as_str())
    {
        return Err(ProductObservationError::Association);
    }
    Ok(())
}

impl PartialProductObservation<'_, '_, '_> {
    /// Recheck all fixed paths and their held metadata identities. The caller
    /// must reserve the same bounded work again before calling this method.
    pub(super) fn recheck(&self, maximum_work: u64) -> Result<(), ProductObservationError> {
        if maximum_work < self.recheck_work {
            return Err(ProductObservationError::Resource);
        }
        for file in &self.files {
            file.recheck()?;
        }
        let executable = self
            .files
            .get(self.executable_index)
            .ok_or(ProductObservationError::Scope)?;
        verify_running_executable(executable)
    }
}

/// Observe only metadata for the fixed selected product files with
/// caller-supplied finite bounds. P1 metadata is still untrusted here. This
/// rejects inconsistent in-memory plan/P0 identities, paths, file sizes and
/// running-file identity, but never reads or authenticates product bytes and
/// cannot authorize even a successful observation.
pub(super) fn observe<'g, 'p, 'a>(
    validated: &'g ValidatedPlan<'p, 'a>,
    product: &'g PlannedProduct<'p, 'a>,
    claim: &UntrustedSelection<'_>,
    bounds: &PhysicalBounds,
) -> Result<PartialProductObservation<'g, 'p, 'a>, ProductObservationError> {
    if !suffix_valid(claim.executable_suffix) {
        return Err(ProductObservationError::Scope);
    }
    let plan = validated.plan();
    let root = root_name(plan.root.0)?;
    let selected = plan
        .association
        .as_ref()
        .ok_or(ProductObservationError::Association)?;
    let route = match selected.backend {
        Backend::DirectLlvm => "llvm",
        Backend::RestrictedC => "c",
    };
    let extension = match selected.backend {
        Backend::DirectLlvm => "ll",
        Backend::RestrictedC => "c",
    };
    let variant = match claim.entry {
        ProductEntry::Normal => "normal",
        ProductEntry::ShortRhsControl if root == "short" => "short_rhs_control",
        _ => return Err(ProductObservationError::Scope),
    };
    if (selected.backend == Backend::DirectLlvm) != claim.intermediate.is_some() {
        return Err(ProductObservationError::Scope);
    }
    let (canonical, plan_digest) =
        super::canonical::proposal(plan).map_err(|_| ProductObservationError::Association)?;
    let (p0, association) = product
        .require_entry(validated, claim.entry)
        .map_err(|_| ProductObservationError::Association)?;
    if canonical.len() as u64 != claim.plan.size
        || plan_digest != claim.plan.sha256
        || association.plan != plan_digest
        || p0.len() as u64 != claim.product.size
        || sha256::digest(p0) != Some(claim.product.sha256)
        || association.product != claim.product.sha256
    {
        return Err(ProductObservationError::Association);
    }
    let profile = claim.profile.name();
    let specs = [
        (
            path(&["/work/n1/", profile, "/auth/product-bindings.json"])?,
            claim.p1,
            bounds.p1,
        ),
        (
            path(&["/work/n1/", profile, "/cargo-test.jsonl"])?,
            claim.cargo_json,
            bounds.cargo_json,
        ),
        (
            path(&["/work/n1/", profile, "/", root, ".", route, ".plan.bin"])?,
            claim.plan,
            PLAN_MAX,
        ),
        (
            path(&[
                "/work/n1/",
                profile,
                "/",
                root,
                ".",
                route,
                ".",
                variant,
                ".product.bin",
            ])?,
            claim.product,
            PLAN_MAX,
        ),
        (
            path(&["/work/n1/", profile, "/", root, ".generated.", extension])?,
            claim.source,
            bounds.source,
        ),
        (
            path(&["/work/n1/", profile, "/", root, ".", route, ".o"])?,
            claim.object,
            bounds.object,
        ),
        (
            path(&[
                "/work/target/",
                profile,
                "/x86_64-unknown-linux-gnu/",
                claim.profile.cargo_dir(),
                "/deps/bed_038_n1-",
                claim.executable_suffix,
            ])?,
            claim.executable,
            bounds.executable,
        ),
    ];
    // Bound pathname traversal and serializer setup. Byte/hash work is not
    // performed by this partial O_PATH-only observation and must be charged
    // by the future readable-custody path before any actual reads.
    let work = (2 * PLAN_MAX)
        .checked_add(4096 * 9)
        .ok_or(ProductObservationError::Resource)?;
    for (_, expected, cap) in &specs {
        if expected.size > *cap {
            return Err(ProductObservationError::Resource);
        }
    }
    if let Some(expected) = claim.intermediate {
        if expected.size > bounds.source {
            return Err(ProductObservationError::Resource);
        }
    }
    if work > bounds.work {
        return Err(ProductObservationError::Resource);
    }
    let mut files = Vec::new();
    files
        .try_reserve_exact(specs.len() + if claim.intermediate.is_some() { 1 } else { 0 })
        .map_err(|_| ProductObservationError::Resource)?;
    for (fixed_path, expected, cap) in specs {
        files.push(ObservedFile::open(fixed_path, expected, cap)?);
    }
    let executable_index = files.len() - 1;
    if let Some(expected) = claim.intermediate {
        let fixed_path = path(&["/work/n1/", profile, "/", root, ".optimized.ll"])?;
        files.push(ObservedFile::open(fixed_path, expected, bounds.source)?);
    }
    let executable = files
        .get(executable_index)
        .ok_or(ProductObservationError::Scope)?;
    verify_running_executable(executable)?;
    Ok(PartialProductObservation {
        _validated: validated,
        _product: product,
        _candidate: claim.candidate,
        _candidate_tree: claim.candidate_tree,
        _entry: claim.entry,
        _association: association,
        files,
        executable_index,
        recheck_work: work,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retained_byte_observation_binds_open_inode_and_fails_closed() {
        use std::io::{Seek, SeekFrom, Write};
        use std::sync::atomic::{AtomicU64, Ordering};

        static SEQUENCE: AtomicU64 = AtomicU64::new(0);
        struct Directory(std::path::PathBuf);
        impl Drop for Directory {
            fn drop(&mut self) {
                #[cfg(windows)]
                #[allow(clippy::permissions_set_readonly_false)]
                if let Ok(entries) = std::fs::read_dir(&self.0) {
                    for entry in entries.flatten() {
                        if let Ok(meta) = entry.metadata() {
                            let mut perms = meta.permissions();
                            if perms.readonly() {
                                perms.set_readonly(false);
                                let _ = std::fs::set_permissions(entry.path(), perms);
                            }
                        }
                    }
                }
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let mut root = None;
        for _ in 0..32 {
            let id = SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let path =
                std::env::temp_dir().join(format!("n1-retained-{}-{id}", std::process::id()));
            match std::fs::create_dir(&path) {
                Ok(()) => {
                    root = Some(Directory(path));
                    break;
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => (),
                Err(error) => panic!("cannot create observation fixture: {error}"),
            }
        }
        let root = root.expect("unique observation fixture directory");
        for name in ["original", "copy"] {
            let mut file = std::fs::File::create(root.0.join(name)).unwrap();
            file.write_all(b"same bytes, separately allocated").unwrap();
            file.sync_all().unwrap();
        }
        let parent = open_directory_for_observation(&root.0).unwrap();
        let held = child(&parent, "original", false).unwrap();
        let initial = stamp_for_file(&held, &held.metadata().unwrap()).unwrap();
        let bytes = b"same bytes, separately allocated";
        let expected = ExpectedBytes {
            size: bytes.len() as u64,
            sha256: sha256::digest(bytes).unwrap(),
        };
        // A size exceeding the physical cap is rejected before any rooted
        // pathname is opened, independent of the supplied path.
        assert!(matches!(
            ObservedFile::open(String::new(), expected, expected.size - 1),
            Err(ProductObservationError::Resource)
        ));
        // This fixture constructs only the private observation wrapper; it
        // does not claim that the temporary directory has N1 mount custody.
        let held = ObservedFile {
            path: root.0.join("original").to_str().unwrap().into(),
            file: held,
            initial,
            ancestors: Vec::new(),
            expected,
        };
        // A wrapper without the retained parent chain must never pass the
        // separate rooted-path recheck, regardless of matching file bytes.
        assert!(held.recheck().is_err());
        let mut work = DiagnosticByteWork {
            remaining: 1_000_000,
            spent: 0,
            exhausted: false,
        };
        let mut readable = File::open(root.0.join("original")).unwrap();
        readable.seek(SeekFrom::Start(4)).unwrap();
        let mut observed = held.inspect_readable(readable, 4096, &mut work).unwrap();
        assert_eq!(observed._readable.stream_position().unwrap(), 4);
        assert!(work.spent > 0);
        drop(observed);

        let spent = work.spent;
        let foreign = File::open(root.0.join("copy")).unwrap();
        assert!(matches!(
            held.inspect_readable(foreign, 4096, &mut work),
            Err(ProductObservationError::Association)
        ));
        assert!(work.spent > spent);
        let mut bad_digest = expected;
        bad_digest.sha256[0] ^= 1;
        let readable = File::open(root.0.join("original")).unwrap();
        assert!(matches!(
            retained_readable_bytes(&held.file, initial, readable, bad_digest, 4096, &mut work),
            Err(ProductObservationError::Association)
        ));
        let readable = File::open(root.0.join("original")).unwrap();
        assert!(matches!(
            held.inspect_readable(readable, expected.size - 1, &mut work),
            Err(ProductObservationError::Resource)
        ));
        let readable = File::open(root.0.join("original")).unwrap();
        let mut tiny = DiagnosticByteWork {
            remaining: 2,
            spent: 0,
            exhausted: false,
        };
        assert!(matches!(
            held.inspect_readable(readable, 4096, &mut tiny),
            Err(ProductObservationError::Resource)
        ));
        assert_eq!(tiny.spent, 2);

        assert!(tiny.exhausted);
        let readable = File::open(root.0.join("original")).unwrap();
        assert!(matches!(
            held.inspect_readable(readable, 4096, &mut tiny),
            Err(ProductObservationError::Resource)
        ));
        assert_eq!(tiny.spent, 2);

        // Deliberate permission drift makes the metadata difference
        // deterministic even on coarse-timestamp filesystems. The content is
        // also changed, but this does not prove the bytes alone were detected.
        // This is not a change-and-restore or immutable-custody proof.
        let mut writer = std::fs::OpenOptions::new()
            .write(true)
            .open(root.0.join("original"))
            .unwrap();
        let mut permissions = writer.metadata().unwrap().permissions();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            permissions.set_mode(permissions.mode() ^ 0o100);
        }
        #[cfg(windows)]
        {
            // Flipping FILE_ATTRIBUTE_READONLY deterministically alters the
            // observed Win32 file-attributes stamp on an already-open writable
            // handle even within a single NTFS timestamp quantum.
            permissions.set_readonly(true);
        }
        writer.set_permissions(permissions).unwrap();
        writer.write_all(b"X").unwrap();
        writer.sync_all().unwrap();
        assert_ne!(
            stamp_for_file(&held.file, &held.file.metadata().unwrap()).unwrap(),
            initial
        );
        let readable = File::open(root.0.join("original")).unwrap();
        assert!(matches!(
            held.inspect_readable(readable, 4096, &mut work),
            Err(ProductObservationError::Changed)
        ));
    }

    #[test]
    fn diagnostic_reader_bounds_lengths_and_sticky_work_overflow() {
        use std::io::Write;
        use std::sync::atomic::{AtomicU64, Ordering};
        static SEQUENCE: AtomicU64 = AtomicU64::new(0);
        struct TemporaryFile(std::path::PathBuf);
        impl Drop for TemporaryFile {
            fn drop(&mut self) {
                let _ = std::fs::remove_file(&self.0);
            }
        }
        let mut pair = None;
        for _ in 0..32 {
            let id = SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!("n1-reader-{}-{id}", std::process::id()));
            match std::fs::OpenOptions::new()
                .write(true)
                .read(true)
                .create_new(true)
                .open(&path)
            {
                Ok(file) => {
                    pair = Some((TemporaryFile(path), file));
                    break;
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => (),
                Err(error) => panic!("cannot create reader fixture: {error}"),
            }
        }
        let (_path, mut file) = pair.expect("unique reader fixture");
        file.write_all(b"abc").unwrap();
        let mut work = DiagnosticByteWork {
            remaining: 100,
            spent: 0,
            exhausted: false,
        };
        {
            let mut reader = PositionalRead {
                file: &file,
                offset: 0,
                work: &mut work,
            };
            assert_eq!(
                sha256::digest_reader_exact(&mut reader, 4, 4),
                Err(sha256::ReadDigestError::Truncated)
            );
        }
        let before = work.spent;
        {
            let mut reader = PositionalRead {
                file: &file,
                offset: 0,
                work: &mut work,
            };
            assert_eq!(
                sha256::digest_reader_exact(&mut reader, 2, 2),
                Err(sha256::ReadDigestError::Excess)
            );
        }
        assert!(work.spent > before);
        drop(file);

        let mut overflow = DiagnosticByteWork {
            remaining: 2,
            spent: u64::MAX,
            exhausted: false,
        };
        assert!(matches!(
            overflow.spend(1),
            Err(ProductObservationError::Resource)
        ));
        assert!(overflow.exhausted);
        assert_eq!((overflow.remaining, overflow.spent), (2, u64::MAX));
        assert!(matches!(
            overflow.spend(0),
            Err(ProductObservationError::Resource)
        ));
    }

    fn json_limits() -> JsonLimits {
        JsonLimits {
            bytes: 4096,
            nodes: 128,
            work: 100_000,
            storage: 65_536,
            stack_reservation: 4096,
        }
    }

    fn parsed(input: &[u8], limits: JsonLimits) -> Result<(), ProductObservationError> {
        let mut parser = JsonParser::new(input, limits)?;
        parser.parse().map(|_| ())
    }

    fn cargo_selection(raw: &[u8]) -> UntrustedSelection<'static> {
        let ignored = ExpectedBytes {
            size: 0,
            sha256: [0; 32],
        };
        UntrustedSelection {
            candidate: [1; 20],
            candidate_tree: [2; 20],
            profile: Profile::Dev,
            entry: ProductEntry::Normal,
            executable_suffix: "0123456789abcdef",
            p1: ignored,
            cargo_json: ExpectedBytes {
                size: raw.len() as u64,
                sha256: sha256::digest_reader_exact(
                    &mut std::io::Cursor::new(raw),
                    raw.len() as u64,
                    raw.len() as u64,
                )
                .unwrap(),
            },
            plan: ignored,
            product: ignored,
            source: ignored,
            intermediate: None,
            object: ignored,
            executable: ignored,
        }
    }

    fn cargo_limits() -> JsonLimits {
        JsonLimits {
            bytes: 65_536,
            nodes: 4096,
            work: 100_000_000,
            storage: 16 * 1024 * 1024,
            stack_reservation: 16_384,
        }
    }

    fn cargo_physical() -> PhysicalBounds {
        PhysicalBounds {
            p1: 65_536,
            cargo_json: 65_536,
            source: 65_536,
            object: 65_536,
            executable: 65_536,
            work: 100_000_000,
        }
    }

    #[test]
    fn cargo_selection_checks_retained_bytes_and_unique_artifact() {
        let diagnostic = concat!(
            r#"{"reason":"compiler-message","message":{"text":"café \"quoted\" \n","flag":true}}"#,
            "\n"
        );
        let artifact = "{\"reason\":\"compiler-artifact\",\"target\":{\"name\":\"bed_038_n1\",\"kind\":[\"test\"]},\"profile\":{\"test\":true},\"executable\":\"/work/target/dev/x86_64-unknown-linux-gnu/debug/deps/bed_038_n1-0123456789abcdef\"}\n";
        let data =
            format!("{diagnostic}{artifact}{{\"reason\":\"build-finished\",\"success\":true}}\n");
        let expected = cargo_selection(data.as_bytes());
        assert_eq!(
            check_cargo_json_selection(
                data.as_bytes(),
                &expected,
                &cargo_physical(),
                cargo_limits()
            ),
            Ok(())
        );
        let mut crossed = cargo_selection(data.as_bytes());
        crossed.cargo_json.sha256[0] ^= 1;
        assert_eq!(
            check_cargo_json_selection(
                data.as_bytes(),
                &crossed,
                &cargo_physical(),
                cargo_limits()
            ),
            Err(ProductObservationError::Association)
        );
        let duplicate = format!("{data}{artifact}");
        assert_eq!(
            check_cargo_json_selection(
                duplicate.as_bytes(),
                &cargo_selection(duplicate.as_bytes()),
                &cargo_physical(),
                cargo_limits()
            ),
            Err(ProductObservationError::Association)
        );
        for bad in [
            artifact.replace("\"name\":\"bed_038_n1\"", "\"name\":\"other\""),
            artifact.replace("\"test\":true", "\"test\":false"),
            artifact.replace("/target/dev/", "/target/release/"),
            artifact.replace("0123456789abcdef", "0123456789abcdee"),
        ] {
            assert_eq!(
                check_cargo_json_selection(
                    bad.as_bytes(),
                    &cargo_selection(bad.as_bytes()),
                    &cargo_physical(),
                    cargo_limits()
                ),
                Err(ProductObservationError::Association)
            );
        }
    }

    #[test]
    fn cargo_selection_rejects_duplicate_encoded_or_malformed_identities() {
        let artifact = "{\"reason\":\"compiler-artifact\",\"target\":{\"name\":\"bed_038_n1\",\"kind\":[\"test\"]},\"profile\":{\"test\":true},\"executable\":\"/work/target/dev/x86_64-unknown-linux-gnu/debug/deps/bed_038_n1-0123456789abcdef\"}\n";
        for bad in [
            artifact.replace(
                "\"reason\":\"compiler-artifact\"",
                "\"reason\":\"compiler-artifact\",\"reason\":\"compiler-artifact\"",
            ),
            artifact.replace("compiler-artifact", "compiler-\\u0061rtifact"),
            artifact.replace("bed_038_n1\",\"kind", "bed_038_\\u006e1\",\"kind"),
            artifact.replace("\"reason\"", "\"re\\u0061son\""),
            artifact.replace("compiler-artifact", "compiler-\\qartifact"),
        ] {
            let data = format!("{artifact}{bad}");
            assert_eq!(
                check_cargo_json_selection(
                    data.as_bytes(),
                    &cargo_selection(data.as_bytes()),
                    &cargo_physical(),
                    cargo_limits()
                ),
                Err(ProductObservationError::Framing)
            );
        }
        let expected = cargo_selection(artifact.as_bytes());
        assert_eq!(
            check_cargo_json_selection(
                artifact.as_bytes(),
                &expected,
                &cargo_physical(),
                JsonLimits {
                    work: 1,
                    ..cargo_limits()
                }
            ),
            Err(ProductObservationError::Resource)
        );
        assert_eq!(
            check_cargo_json_selection(
                artifact.as_bytes(),
                &expected,
                &cargo_physical(),
                JsonLimits {
                    stack_reservation: 8,
                    ..cargo_limits()
                }
            ),
            Err(ProductObservationError::Resource)
        );
    }

    #[test]
    fn cargo_parser_accounts_reported_capacity_and_rejects_short_storage() {
        let mut parser = JsonParser::new_cargo(b"{}", cargo_limits()).unwrap();
        let before = parser.storage_left;
        let mut values: Vec<u8> = Vec::new();
        parser.reserve(&mut values).unwrap();
        assert!(values.capacity() >= 64);
        assert_eq!(
            before.checked_sub(parser.storage_left),
            Some(values.capacity())
        );

        let limits = JsonLimits {
            bytes: 2,
            nodes: 1,
            work: 10,
            storage: 16_384 + 63,
            stack_reservation: 16_384,
        };
        let mut parser = JsonParser::new_cargo(b"{}", limits).unwrap();
        let mut values: Vec<u8> = Vec::new();
        assert_eq!(
            parser.reserve(&mut values),
            Err(ProductObservationError::Resource)
        );
        assert_eq!(values.capacity(), 0);
    }

    #[test]
    fn cargo_selection_enforces_checkpoint_byte_and_line_caps() {
        assert!(cargo_json_size_within_checkpoint_cap(CARGO_JSON_MAX_BYTES));
        assert!(!cargo_json_size_within_checkpoint_cap(
            CARGO_JSON_MAX_BYTES + 1
        ));
        let artifact = b"{\"reason\":\"compiler-artifact\",\"target\":{\"name\":\"bed_038_n1\",\"kind\":[\"test\"]},\"profile\":{\"test\":true},\"executable\":\"/work/target/dev/x86_64-unknown-linux-gnu/debug/deps/bed_038_n1-0123456789abcdef\"}";
        let mut exact = artifact.to_vec();
        exact.resize(CARGO_JSON_MAX_LINE, b' ');
        exact.push(b'\n');
        let mut limits = cargo_limits();
        limits.bytes = CARGO_JSON_MAX_BYTES;
        limits.work = 2_000_000_000;
        let mut physical = cargo_physical();
        physical.cargo_json = CARGO_JSON_MAX_BYTES as u64;
        physical.work = limits.work as u64;
        assert_eq!(
            check_cargo_json_selection(&exact, &cargo_selection(&exact), &physical, limits),
            Ok(())
        );

        let mut overlong = artifact.to_vec();
        overlong.resize(CARGO_JSON_MAX_LINE + 1, b' ');
        overlong.push(b'\n');
        let limits = JsonLimits {
            bytes: CARGO_JSON_MAX_BYTES,
            nodes: 4096,
            work: 2_000_000_000,
            storage: 16 * 1024 * 1024,
            stack_reservation: 16_384,
        };
        assert_eq!(
            check_cargo_json_selection(&overlong, &cargo_selection(&overlong), &physical, limits),
            Err(ProductObservationError::Resource)
        );

        // A too-large total is rejected at the top-level byte gate, before
        // hashing or line traversal. No allocator-capacity assumption follows.
        let mut oversized = vec![b' '; CARGO_JSON_MAX_BYTES + 1];
        *oversized.last_mut().unwrap() = b'\n';
        let mut selection = cargo_selection(b"");
        selection.cargo_json.size = oversized.len() as u64;
        let limits = JsonLimits {
            bytes: oversized.len(),
            nodes: 4096,
            work: 2_000_000_000,
            storage: 16 * 1024 * 1024,
            stack_reservation: 16_384,
        };
        physical.cargo_json = oversized.len() as u64;
        assert_eq!(
            check_cargo_json_selection(&oversized, &selection, &physical, limits),
            Err(ProductObservationError::Resource)
        );
    }

    #[test]
    fn fixed_names_and_scopes_are_closed() {
        assert_eq!(root_name(2), Ok("compute"));
        assert_eq!(root_name(6), Ok("wide_trap"));
        assert_eq!(root_name(0), Err(ProductObservationError::Scope));
        assert!(suffix_valid("0123456789abcdef"));
        assert!(!suffix_valid("0123456789abcdeF"));
        assert!(!suffix_valid("0123456789abcde/"));
        assert!(!suffix_valid("0123456789abcde"));
        assert_eq!(
            path(&["/work/n1/", "dev", "/short.llvm.o"]).unwrap(),
            "/work/n1/dev/short.llvm.o"
        );
    }

    #[test]
    fn p1_json_subset_rejects_ambiguous_or_noncanonical_forms() {
        assert!(parsed(
            br#"{"a":[1,0,null,{"x":"literal"}],"b":"abc"}"#,
            json_limits()
        )
        .is_ok());
        for bad in [
            &br#"{"a":1,"a":2}"#[..],
            &br#"{"a":"escaped\\n"}"#[..],
            &b"{\"a\":\"\xc3\xa9\"}"[..],
            &br#"{"a":true}"#[..],
            &br#"{"a":-1}"#[..],
            &br#"{"a":1.0}"#[..],
            &br#"{"a":01}"#[..],
            &br#"{"a":1,}"#[..],
            &br#"{"a":[1,]}"#[..],
            &br#"{"a":1} trailing"#[..],
            &br#"{"a":18446744073709551616}"#[..],
        ] {
            assert!(parsed(bad, json_limits()).is_err());
        }
        assert_eq!(
            parsed(
                br#"{"a":1}"#,
                JsonLimits {
                    bytes: 1,
                    ..json_limits()
                }
            ),
            Err(ProductObservationError::Resource)
        );
        assert_eq!(
            parsed(
                br#"{"a":1}"#,
                JsonLimits {
                    nodes: 1,
                    ..json_limits()
                }
            ),
            Err(ProductObservationError::Resource)
        );
        assert_eq!(
            parsed(
                br#"{"a":1}"#,
                JsonLimits {
                    work: 1,
                    ..json_limits()
                }
            ),
            Err(ProductObservationError::Resource)
        );
        assert_eq!(
            parsed(
                br#"{"a":1}"#,
                JsonLimits {
                    storage: 1,
                    ..json_limits()
                }
            ),
            Err(ProductObservationError::Resource)
        );
        assert!(parsed(b"[[[[[[[[[0]]]]]]]]]", json_limits()).is_err());
        let too_many = ["[", &vec!["0"; 65].join(","), "]"].concat();
        assert!(parsed(too_many.as_bytes(), json_limits()).is_err());
    }

    #[test]
    fn fixed_cargo_argv_is_profile_sensitive() {
        let input = br#"["/opt/n1-rust/bin/cargo","test","--manifest-path","/work/bowfin/Cargo.toml","--package","bowfin-compiler","--test","bed_038_n1_emit","--profile","dev","--target","x86_64-unknown-linux-gnu","--locked","--offline","--target-dir","/work/target/dev","--","--exact","bed_038_n1_emit","--nocapture"]"#;
        let mut parser = JsonParser::new(input, json_limits()).unwrap();
        let value = parser.parse().unwrap();
        assert!(cargo_arguments(&mut parser, &value, Profile::Dev, false).is_ok());
        assert_eq!(
            cargo_arguments(&mut parser, &value, Profile::Release, false),
            Err(ProductObservationError::Association)
        );
        assert_eq!(
            cargo_arguments(&mut parser, &value, Profile::Dev, true),
            Err(ProductObservationError::Association)
        );
    }

    #[test]
    fn fixed_build_environment_rejects_extra_keys_and_wrong_profile() {
        let input = br#"{"HOME":"/work/n1/home","PATH":"/opt/n1-rust/bin:/usr/bin:/bin","LC_ALL":"C","LANG":"C","TZ":"UTC","SOURCE_DATE_EPOCH":"0","CARGO_HOME":"/work/n1/cargo-home","TMPDIR":"/work/n1/tmp","CARGO_NET_OFFLINE":"true","CARGO_INCREMENTAL":"0","RUST_BACKTRACE":"0","RUSTC":"/opt/n1-rust/bin/rustc","RUSTDOC":"/opt/n1-rust/bin/rustdoc","CC":"/usr/bin/gcc-14","AR":"/usr/bin/x86_64-linux-gnu-ar","CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER":"/usr/bin/gcc-14","RUSTFLAGS":"-C linker=/usr/bin/gcc-14 -C target-cpu=x86-64 -C relocation-model=pic -C code-model=small -C lto=off -C debuginfo=0 -C codegen-units=16 -C link-arg=-B/usr/bin/ -C link-arg=-Wl,--build-id=none -C link-arg=-Wl,-z,relro -C link-arg=-Wl,-z,now -C link-arg=-Wl,-z,nodynamic-undefined-weak","BOWFIN_N1_OUT":"/work/n1/dev"}"#;
        let mut parser = JsonParser::new(input, json_limits()).unwrap();
        let value = parser.parse().unwrap();
        assert!(environment(&mut parser, &value, Profile::Dev, false).is_ok());
        assert_eq!(
            environment(&mut parser, &value, Profile::Release, false),
            Err(ProductObservationError::Association)
        );
        assert_eq!(
            environment(&mut parser, &value, Profile::Dev, true),
            Err(ProductObservationError::Association)
        );
        let mut extra = String::from_utf8(input.to_vec()).unwrap();
        assert_eq!(extra.pop(), Some('}'));
        extra.push_str(",\"EXTRA\":\"x\"}");
        let mut parser = JsonParser::new(extra.as_bytes(), json_limits()).unwrap();
        let value = parser.parse().unwrap();
        assert_eq!(
            environment(&mut parser, &value, Profile::Dev, false),
            Err(ProductObservationError::Association)
        );
    }
}
