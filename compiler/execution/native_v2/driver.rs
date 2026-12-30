//! Pinned `x86_64-unknown-linux-gnu` native compilation driver (`driver.rs`).
//!
//! Orchestrates:
//! - Stage N2A transitive fail-closed admission, ANF [`NativePlanV2`](super::plan::NativePlanV2)
//!   lowering, and 1-to-1 MIR correspondence validation via [`admit_native_build`].
//! - Tool-free `--emit-llvm` and `--emit-c` offline textual artifact emission
//!   (requiring zero installed `llc-18` or `gcc` binaries).
//! - Direct LLVM (`-O0`) object compilation via pinned `llc-18` (zero Clang
//!   frontend), linked as a hardened PIE with staged `bowfin_rt_v2.{h,c}` via
//!   authentic GNU `gcc` (`-pie -Wl,-z,relro,-z,now,-z,noexecstack`).
//! - Restricted C17 (`-O0`) compilation and hardened linking via authentic GNU
//!   `gcc` (`-std=c17 -O0 -m64 -fPIC -fno-strict-aliasing -Wall -Wextra -Werror`,
//!   probed via `-v` and `-dM -E` to reject `cc` or Clang wrappers).
//!
//! Per TC-001 (`scripts/verify-rustc-164250.py`), all structs and enums in this
//! module are concrete types with zero generic bounds.

use std::env;
use std::fmt;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::execution::{CheckedExecutable, ExecutionError};
use crate::hash::{sha3_256, SHA3_256_DIGEST_BYTES};
use crate::output_path::{sanitize_for_diagnostic, ValidatedOutputPath};

use super::abi::{NativeTarget, ObjectFormat, TargetEnvironment};
use super::admit::{NativeAdmitError, NativeRejectionReport, RejectionReason};
use super::elf_arm_audit::{
    audit_arm_cortex_m4f_elf_bytes_with_map,
    audit_arm_cortex_m4f_qemu_semihosting_elf_bytes_with_map, audit_arm_elf_object_bytes,
    audit_arm_elf_runtime_object_bytes, CortexM4fMemoryMap,
};
use super::emit_llvm::root_return_metadata;
use super::firmware::{
    audit_uf2_image_bytes, encode_uf2_image, extract_cortex_m4f_flat_binary,
    render_cortex_m4f_linker_script,
};
use super::pe_audit::{
    audit_coff_object_bytes, audit_pe_coff_dll_bytes, audit_pe_coff_executable_bytes,
};
use super::{
    prepare_named_native_module_v2_for_target, NativePrepareErrorV2, PreparedNativeModuleV2,
    BOWFIN_CM4F_QEMU_SEMIHOST_C, BOWFIN_CM4F_STARTUP_C, BOWFIN_RT_V2_C, BOWFIN_RT_V2_H,
    BOWFIN_RT_V2_SENSOR_DEMO_C,
};

static DRIVER_SEQ: AtomicU64 = AtomicU64::new(0);

/// Bounded retry ceiling when creating exclusive scratch directories or staging files.
const MAX_EXCLUSIVE_CREATE_ATTEMPTS: usize = 256;

/// Maximum UTF-8 bytes of first-line stderr detail captured from external tools.
const MAX_TOOL_STDERR_DETAIL_BYTES: usize = 256;

/// Pinned Stage N2A native compilation backend (`x86_64-unknown-linux-gnu`, `-O0`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeBackend {
    /// Direct LLVM IR (`-O0`) compiled via pinned `llc-18` (no Clang frontend)
    /// and linked with `bowfin_rt_v2.c` via authentic GNU `gcc`.
    Llvm,
    /// Human-readable 5-section Restricted C17 (`-O0`) compiled and linked via
    /// authentic GNU `gcc` (no `cc` inference or Clang substitution).
    C,
}

/// Requested output artifact mode for `bowfin build --experimental-native`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeOutputMode {
    /// Compile and link a standalone `x86_64-unknown-linux-gnu` native ELF binary.
    Executable(NativeBackend),
    /// Compile and link a hardened position-independent shared object (.so on
    /// Linux, .dll on Windows) for in-process session loading without an OS main
    /// entrypoint or global static custody buffer.
    SharedObject(NativeBackend),
    /// Emit Direct LLVM IR (`.ll`) offline without requiring `llc-18` or `gcc`.
    EmitLlvmIr,
    /// Emit 5-section Restricted C17 (`.c`) offline without requiring `gcc` or `llc-18`.
    EmitC17,
}

/// Concrete configuration for completing an admitted Stage N2A native build.
#[derive(Clone, Debug)]
pub struct NativeBuildRequest {
    pub mode: NativeOutputMode,
    pub output_path: PathBuf,
    pub llc_override: Option<PathBuf>,
    pub gcc_override: Option<PathBuf>,
}

/// Optional freestanding ARM Cortex-M4F memory-map and firmware packaging
/// parameters supplied alongside [NativeBuildRequest] via
/// [NativeBuildSession::finish_with_firmware].
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct CortexM4fFirmwareOptions {
    pub memory_map: CortexM4fMemoryMap,
    pub bin_output_path: Option<PathBuf>,
    pub uf2_output_path: Option<PathBuf>,
    pub uf2_family_id: Option<u32>,
}

impl CortexM4fFirmwareOptions {
    /// Return true when any non-default Cortex-M4F memory-map setting or
    /// firmware output (.bin, .uf2, or UF2 family ID) is requested.
    pub fn has_custom_settings(&self) -> bool {
        self.memory_map != CortexM4fMemoryMap::DEFAULT
            || self.bin_output_path.is_some()
            || self.uf2_output_path.is_some()
            || self.uf2_family_id.is_some()
    }
}

/// Optional freestanding ARM Cortex-M4F Flash and static-SRAM (.data + .bss)
/// byte ceilings supplied by a Board Tie (tie.toml \[memory\]) and enforced in
/// memory prior to committing any .elf, .bin, or .uf2 artifact to disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct CortexM4fMemoryBudgets {
    pub max_flash_bytes: Option<u32>,
    pub max_sram_bytes: Option<u32>,
}

impl CortexM4fMemoryBudgets {
    /// Return true when either a Flash or static-SRAM byte ceiling is configured.
    pub const fn has_ceilings(&self) -> bool {
        self.max_flash_bytes.is_some() || self.max_sram_bytes.is_some()
    }
}

/// Concrete receipt of materialized build artifacts and their verified 32-byte
/// NIST FIPS 202 SHA3-256 digests returned by
/// [NativeBuildSession::finish_with_firmware].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeBuildArtifactsSummary {
    pub primary_output_path: PathBuf,
    pub primary_sha3_256: [u8; SHA3_256_DIGEST_BYTES],
    pub bin_output_path: Option<PathBuf>,
    pub bin_sha3_256: Option<[u8; SHA3_256_DIGEST_BYTES]>,
    pub uf2_output_path: Option<PathBuf>,
    pub uf2_sha3_256: Option<[u8; SHA3_256_DIGEST_BYTES]>,
}

/// One source rejection coordinate inside [`NativeRejectionDiagnostic`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeRejectionSiteSummary {
    pub function_name: Option<String>,
    pub line: usize,
    pub column: usize,
    pub reason: &'static str,
}

/// Bounded Stage N2A fail-closed admission diagnostic surfaced to CLI callers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeRejectionDiagnostic {
    pub primary_line: usize,
    pub primary_column: usize,
    pub primary_reason: &'static str,
    pub sites: Vec<NativeRejectionSiteSummary>,
    pub truncated: bool,
    pub involves_stage_n2b: bool,
}

/// Outcome failure classification for Stage N2A native build preparation and driver execution.
#[derive(Debug)]
pub enum NativeBuildError {
    /// Entry lookup, contract extraction, or preparation integrity failure
    /// rendered via `run_reporting::execution_error` (exit code `1` or `2`).
    Execution(ExecutionError),
    /// Fail-closed Stage N2A rejection for Stage N2B or ineligible constructs (exit code `1`).
    Rejected(NativeRejectionDiagnostic),
    /// Internal plan-validation or emitter invariant failure (exit code `1`).
    Internal(String),
    /// Host toolchain resolution, compiler/linker invocation, or output I/O failure (exit code `2`).
    Toolchain(String),
}

impl fmt::Display for NativeBuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Execution(err) => write!(f, "{err}"),
            Self::Rejected(diag) => write!(
                f,
                "Stage N2B-2 native admission rejected at {}:{}: {}",
                diag.primary_line, diag.primary_column, diag.primary_reason
            ),
            Self::Internal(msg) => write!(f, "native codegen internal failure: {msg}"),
            Self::Toolchain(msg) => write!(f, "detected host/tool failure: {msg}"),
        }
    }
}

/// Linear single-use witness proving `executable` and `entry_name` passed full
/// Stage N2A fail-closed admission, ANF plan lowering, and 1-to-1 MIR validation.
pub struct NativeBuildSession<'a> {
    prepared: PreparedNativeModuleV2<'a>,
}

impl<'a> NativeBuildSession<'a> {
    /// Canonical root entry function name verified in the admitted closure.
    pub fn root_function_name(&self) -> &str {
        let entry_id = self.prepared.admitted().entry();
        debug_assert_eq!(self.prepared.plan().root.entry, entry_id);
        &self.prepared.plan().functions[0].name
    }

    // Closed NativeTarget stamped into this admitted build session.
    pub const fn target(&self) -> NativeTarget {
        self.prepared.target()
    }

    /// Consume the admitted session and materialize the requested artifact with
    /// default target settings.
    pub fn finish(self, request: &NativeBuildRequest) -> Result<(), NativeBuildError> {
        self.finish_with_firmware(request, &CortexM4fFirmwareOptions::default())
            .map(|_| ())
    }

    /// Consume the admitted session, validate target and firmware packaging
    /// parameters fail-closed, audit all produced artifacts in memory before
    /// writing to disk, and return each materialized path with its verified
    /// NIST FIPS 202 SHA3-256 digest.
    pub fn finish_with_firmware(
        self,
        request: &NativeBuildRequest,
        firmware: &CortexM4fFirmwareOptions,
    ) -> Result<NativeBuildArtifactsSummary, NativeBuildError> {
        self.finish_with_firmware_and_budgets(request, firmware, CortexM4fMemoryBudgets::default())
    }

    /// Consume the admitted session, validate target, firmware packaging, and
    /// Board Tie Flash/SRAM budget ceilings fail-closed, audit all produced
    /// artifacts in memory before writing to disk, and return each materialized
    /// path with its verified NIST FIPS 202 SHA3-256 digest.
    pub fn finish_with_firmware_and_budgets(
        self,
        request: &NativeBuildRequest,
        firmware: &CortexM4fFirmwareOptions,
        budgets: CortexM4fMemoryBudgets,
    ) -> Result<NativeBuildArtifactsSummary, NativeBuildError> {
        let validated_primary =
            validate_firmware_options_and_budgets(self.target(), request, firmware, budgets)?;
        match request.mode {
            NativeOutputMode::EmitLlvmIr => {
                let ir = self
                    .prepared
                    .emit_llvm_ir()
                    .map_err(|e| NativeBuildError::Internal(e.to_string()))?;
                let digest = sha3_256(ir.as_bytes());
                write_file_atomically(&validated_primary, ir.as_bytes(), false)?;
                Ok(NativeBuildArtifactsSummary {
                    primary_output_path: validated_primary.into_path_buf(),
                    primary_sha3_256: digest,
                    bin_output_path: None,
                    bin_sha3_256: None,
                    uf2_output_path: None,
                    uf2_sha3_256: None,
                })
            }
            NativeOutputMode::EmitC17 => {
                let c_src = self
                    .prepared
                    .emit_c17()
                    .map_err(|e| NativeBuildError::Internal(e.to_string()))?;
                let digest = sha3_256(c_src.as_bytes());
                write_file_atomically(&validated_primary, c_src.as_bytes(), false)?;
                Ok(NativeBuildArtifactsSummary {
                    primary_output_path: validated_primary.into_path_buf(),
                    primary_sha3_256: digest,
                    bin_output_path: None,
                    bin_sha3_256: None,
                    uf2_output_path: None,
                    uf2_sha3_256: None,
                })
            }
            NativeOutputMode::Executable(backend) => {
                compile_native_executable_with_firmware_and_budgets(
                    &self.prepared,
                    backend,
                    request,
                    firmware,
                    budgets,
                )
            }
            NativeOutputMode::SharedObject(backend) => {
                compile_prepared_shared_object(
                    &self.prepared,
                    backend,
                    &request.output_path,
                    request.llc_override.as_deref(),
                    request.gcc_override.as_deref(),
                )?;
                let so_bytes = fs::read(&request.output_path).map_err(|e| {
                    NativeBuildError::Toolchain(format!(
                        "failed to hash materialized shared object '{}': {e}",
                        request.output_path.display()
                    ))
                })?;
                Ok(NativeBuildArtifactsSummary {
                    primary_output_path: request.output_path.clone(),
                    primary_sha3_256: sha3_256(&so_bytes),
                    bin_output_path: None,
                    bin_sha3_256: None,
                    uf2_output_path: None,
                    uf2_sha3_256: None,
                })
            }
        }
    }
}

/// Admit `entry_name` over `executable`, lower `NativePlanV2`, and verify 1-to-1
/// MIR correspondence before running any CLI lint gate or invoking host tools.
pub fn admit_native_build<'a>(
    executable: &'a CheckedExecutable,
    entry_name: &str,
) -> Result<NativeBuildSession<'a>, NativeBuildError> {
    admit_native_build_for_target(executable, entry_name, NativeTarget::X86_64UnknownLinuxGnu)
}

// Admit entry_name over executable for an explicit closed NativeTarget, lower
// NativePlanV2, and verify 1-to-1 MIR correspondence before invoking host tools.
pub fn admit_native_build_for_target<'a>(
    executable: &'a CheckedExecutable,
    entry_name: &str,
    target: NativeTarget,
) -> Result<NativeBuildSession<'a>, NativeBuildError> {
    let prepared = match prepare_named_native_module_v2_for_target(executable, entry_name, target) {
        Ok(prepared) => prepared,
        Err(NativePrepareErrorV2::Admit(NativeAdmitError::Entry(err)))
        | Err(NativePrepareErrorV2::Admit(NativeAdmitError::Integrity(err)))
        | Err(NativePrepareErrorV2::Lower(err)) => return Err(NativeBuildError::Execution(err)),
        Err(NativePrepareErrorV2::Admit(NativeAdmitError::Rejected(report))) => {
            return Err(NativeBuildError::Rejected(summarize_rejection(
                executable, &report,
            )));
        }
        Err(NativePrepareErrorV2::Validate(err)) => {
            return Err(NativeBuildError::Internal(err.to_string()));
        }
    };
    Ok(NativeBuildSession { prepared })
}

fn summarize_rejection(
    executable: &CheckedExecutable,
    report: &NativeRejectionReport,
) -> NativeRejectionDiagnostic {
    let primary = report.primary();
    let program = &executable.program;
    let sites = report
        .sites()
        .iter()
        .map(|site| {
            let function_name = site
                .function
                .and_then(|fn_id| program.functions().get(fn_id.0))
                .map(|f| f.name().to_owned());
            NativeRejectionSiteSummary {
                function_name,
                line: site.span.line,
                column: site.span.column,
                reason: site.reason.label(),
            }
        })
        .collect();

    // Identify rejections involving unapproved trusted profiles, synthetic
    // record-resource cleanup or temporaries, or unsupported resource
    // constructs so CLI reporting can direct callers to run in the reference
    // interpreter.
    let stage_n2b_reasons = [
        RejectionReason::TrustedProfile,
        RejectionReason::CleanupFlowPresent,
        RejectionReason::TemporariesFlowPresent,
        RejectionReason::ResourceType,
        RejectionReason::TrustedCall,
    ];
    let involves_stage_n2b = stage_n2b_reasons.iter().any(|r| report.has_reason(*r));

    NativeRejectionDiagnostic {
        primary_line: primary.span.line,
        primary_column: primary.span.column,
        primary_reason: primary.reason.label(),
        sites,
        truncated: report.truncated(),
        involves_stage_n2b,
    }
}

struct ScratchWorkspace {
    dir: PathBuf,
}

impl ScratchWorkspace {
    fn new(tag: &str) -> Result<Self, NativeBuildError> {
        Self::new_in(&env::temp_dir(), tag, &DRIVER_SEQ)
    }

    fn new_in(
        base_dir: &Path,
        tag: &str,
        seq_counter: &AtomicU64,
    ) -> Result<Self, NativeBuildError> {
        let pid = std::process::id();
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        for _ in 0..MAX_EXCLUSIVE_CREATE_ATTEMPTS {
            let seq = seq_counter.fetch_add(1, Ordering::Relaxed);
            let dir = base_dir.join(format!("bowfin-n2a-driver-{tag}-{pid}-{seq}"));
            match builder.create(&dir) {
                Ok(()) => return Ok(Self { dir }),
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(err) => {
                    return Err(NativeBuildError::Toolchain(format!(
                        "failed to create native build scratch workspace '{}': {err}",
                        dir.display()
                    )));
                }
            }
        }
        Err(NativeBuildError::Toolchain(format!(
            "failed to create native build scratch workspace in '{}': exhausted exclusive creation attempts",
            base_dir.display()
        )))
    }
}

impl Drop for ScratchWorkspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}
// Audit a compiled module object in memory before invoking the linker:
// - Windows PE-COFF: COFF W^X section permissions and bowfin_rt_v2_* / ___chkstk_ms
//   undefined external symbol allowlist.
// - Freestanding ARM Cortex-M4F ELF: ELF32 EM_ARM EABI5 headers, .ARM.attributes
//   hard-float VFP tags, mandatory SHT_SYMTAB, section W^X, zero bkpt 0xab traps,
//   and bowfin_rt_v2_* / freestanding ARM EABI memory-and-shift symbol allowlist.
fn audit_compiled_module_object(
    target: NativeTarget,
    module_obj: &Path,
) -> Result<(), NativeBuildError> {
    match (target.object_format(), target.environment()) {
        (ObjectFormat::PeCoff, _) => {
            let obj_bytes = fs::read(module_obj).map_err(|e| {
                NativeBuildError::Toolchain(format!(
                    "failed to read compiled PE-COFF module object: {e}"
                ))
            })?;
            audit_coff_object_bytes(&obj_bytes, "bowfin_module_v2.o").map_err(|reason| {
                NativeBuildError::Toolchain(format!(
                    "PE-COFF object verification failed ({reason})"
                ))
            })?;
        }
        (ObjectFormat::Elf, TargetEnvironment::Freestanding) => {
            let obj_bytes = fs::read(module_obj).map_err(|e| {
                NativeBuildError::Toolchain(format!(
                    "failed to read compiled ARM ELF module object: {e}"
                ))
            })?;
            audit_arm_elf_object_bytes(&obj_bytes, "bowfin_module_v2.o").map_err(|reason| {
                NativeBuildError::Toolchain(format!(
                    "ARM ELF object verification failed ({reason})"
                ))
            })?;
        }
        (ObjectFormat::Elf, TargetEnvironment::HostedOs) => {}
    }
    Ok(())
}

// Audit every non-module freestanding ARM ELF32 support object (core runtime,
// optional sensor-demo custody harness, Cortex-M4F startup/vector table, and
// optional Layer-A QEMU semihosting shim) before invoking the linker so every
// object entering the Cortex-M4F link satisfies ELF32, EABI5, .ARM.attributes
// Tag_ABI_VFP_args == 1 hard-float ABI, mandatory SHT_SYMTAB, section W^X, and
// zero-libc / zero-software-division invariants.
fn audit_compiled_runtime_object(
    target: NativeTarget,
    obj_path: &Path,
    allow_qemu_semihosting: bool,
    obj_label: &str,
) -> Result<(), NativeBuildError> {
    if let (ObjectFormat::Elf, TargetEnvironment::Freestanding) =
        (target.object_format(), target.environment())
    {
        let obj_bytes = fs::read(obj_path).map_err(|e| {
            NativeBuildError::Toolchain(format!(
                "failed to read compiled ARM ELF runtime object {obj_label}: {e}"
            ))
        })?;
        audit_arm_elf_runtime_object_bytes(&obj_bytes, allow_qemu_semihosting, obj_label).map_err(
            |reason| {
                NativeBuildError::Toolchain(format!(
                    "ARM ELF runtime object verification failed ({reason})"
                ))
            },
        )?;
    }
    Ok(())
}

// Audit linked executable bytes against target binary-hardening invariants
// (PE32+ exploit mitigations and OS-only DLL imports on Windows PE-COFF;
// ELF32 EM_ARM EABI5 hard-float flags, strict W^X segments, all 16 Cortex-M4
// architectural vectors, mandatory SHT_SYMTAB hygiene, zero semihosting traps
// on production builds, and bounded SRAM footprint on freestanding ARM
// Cortex-M4F), writing output_path atomically only on success so non-compliant
// binaries never materialize at the requested destination.
// Normalize a candidate input or output path for pre-write collision detection
// even when the target file or intermediate subdirectories do not yet exist on
// disk (the normal clean-build state).
//
// Resolves relative paths against base_dir (current_dir), strips CurDir (.)
// segments, collapses ParentDir (..) segments against preceding normal
// components, and canonicalizes the deepest existing prefix at each step so
// symlinked parent directories (such as link_dir/fw.elf vs real_dir/fw.elf or
// link_dir/../sibling/fw.elf) and non-existent relative aliases (fw.elf vs
// ./fw.elf or sub/../fw.elf) normalize to an identical PathBuf.
fn normalize_path_for_collision_with_base(path: &Path, base_dir: Option<&Path>) -> PathBuf {
    use std::path::Component;

    if path.as_os_str().is_empty() {
        return PathBuf::new();
    }
    if let Ok(canon) = fs::canonicalize(path) {
        return canon;
    }

    let joined = if path.is_absolute() {
        path.to_path_buf()
    } else if let Some(cwd) = base_dir {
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

/// Determine whether two candidate input or output paths designate the same
/// filesystem location, handling non-existent target files on clean builds,
/// relative ./ and .. aliases, and symlinked ancestor directories.
#[doc(hidden)]
pub fn paths_collide_normalized(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    if a.as_os_str().is_empty() || b.as_os_str().is_empty() {
        return false;
    }
    if let (Ok(ca), Ok(cb)) = (fs::canonicalize(a), fs::canonicalize(b)) {
        return ca == cb;
    }
    let cwd = env::current_dir().ok();
    let na = normalize_path_for_collision_with_base(a, cwd.as_deref());
    let nb = normalize_path_for_collision_with_base(b, cwd.as_deref());
    na == nb
}

fn driver_paths_collide(a: &Path, b: &Path) -> bool {
    paths_collide_normalized(a, b)
}

#[cfg(test)]
fn validate_firmware_options(
    target: NativeTarget,
    request: &NativeBuildRequest,
    firmware: &CortexM4fFirmwareOptions,
) -> Result<(), NativeBuildError> {
    validate_firmware_options_and_budgets(
        target,
        request,
        firmware,
        CortexM4fMemoryBudgets::default(),
    )
    .map(|_| ())
}

fn validate_firmware_options_and_budgets(
    target: NativeTarget,
    request: &NativeBuildRequest,
    firmware: &CortexM4fFirmwareOptions,
    budgets: CortexM4fMemoryBudgets,
) -> Result<ValidatedOutputPath, NativeBuildError> {
    let validated_primary = ValidatedOutputPath::new(&request.output_path, "bowfin build")
        .map_err(NativeBuildError::Toolchain)?;
    if let Some(bin_p) = &firmware.bin_output_path {
        ValidatedOutputPath::new(bin_p, "bowfin build --bin-out")
            .map_err(NativeBuildError::Toolchain)?;
    }
    if let Some(uf2_p) = &firmware.uf2_output_path {
        ValidatedOutputPath::new(uf2_p, "bowfin build --uf2-out")
            .map_err(NativeBuildError::Toolchain)?;
    }
    if firmware.has_custom_settings() || budgets.has_ceilings() {
        if target != NativeTarget::Thumbv7emNoneEabihf {
            return Err(NativeBuildError::Toolchain(format!(
                "freestanding Cortex-M4F memory-map and .bin/.uf2 firmware options require target thumbv7em-none-eabihf (found {})",
                target.triple()
            )));
        }
        if !matches!(request.mode, NativeOutputMode::Executable(_)) {
            return Err(NativeBuildError::Toolchain(
                "freestanding Cortex-M4F memory-map and .bin/.uf2 firmware options require native executable linking via --backend <llvm|c>"
                    .to_owned(),
            ));
        }
    }

    if target == NativeTarget::Thumbv7emNoneEabihf
        && matches!(request.mode, NativeOutputMode::Executable(_))
    {
        firmware
            .memory_map
            .validate()
            .map_err(NativeBuildError::Toolchain)?;
        if firmware.uf2_family_id.is_some() && firmware.uf2_output_path.is_none() {
            return Err(NativeBuildError::Toolchain(
                "UF2 family ID (--uf2-family) requires a UF2 output path (--uf2-out <path>)"
                    .to_owned(),
            ));
        }
        if firmware.uf2_family_id == Some(0) {
            return Err(NativeBuildError::Toolchain(
                "UF2 family ID (--uf2-family) must be non-zero".to_owned(),
            ));
        }
        if firmware.uf2_output_path.is_some() && (firmware.memory_map.flash_origin & 0xFF) != 0 {
            return Err(NativeBuildError::Toolchain(format!(
                "UF2 firmware output requires a 256-byte-aligned Flash origin, found 0x{:08x}",
                firmware.memory_map.flash_origin
            )));
        }
        if let Some(bin_p) = &firmware.bin_output_path {
            if bin_p.as_os_str().is_empty() {
                return Err(NativeBuildError::Toolchain(
                    "empty .bin firmware output path".to_owned(),
                ));
            }
            if driver_paths_collide(&request.output_path, bin_p) {
                return Err(NativeBuildError::Toolchain(
                    ".bin output path collides with primary .elf output path".to_owned(),
                ));
            }
        }
        if let Some(uf2_p) = &firmware.uf2_output_path {
            if uf2_p.as_os_str().is_empty() {
                return Err(NativeBuildError::Toolchain(
                    "empty .uf2 firmware output path".to_owned(),
                ));
            }
            if driver_paths_collide(&request.output_path, uf2_p) {
                return Err(NativeBuildError::Toolchain(
                    ".uf2 output path collides with primary .elf output path".to_owned(),
                ));
            }
        }
        if let (Some(bin_p), Some(uf2_p)) = (&firmware.bin_output_path, &firmware.uf2_output_path) {
            if driver_paths_collide(bin_p, uf2_p) {
                return Err(NativeBuildError::Toolchain(
                    ".bin output path collides with .uf2 output path".to_owned(),
                ));
            }
        }
        if let Some(max_flash) = budgets.max_flash_bytes {
            if max_flash == 0 || max_flash > firmware.memory_map.flash_size {
                return Err(NativeBuildError::Toolchain(format!(
                    "Board Tie max_flash_bytes ceiling ({max_flash} bytes) must lie within 1..={} bytes",
                    firmware.memory_map.flash_size
                )));
            }
        }
        if let Some(max_sram) = budgets.max_sram_bytes {
            if max_sram > firmware.memory_map.sram_size {
                return Err(NativeBuildError::Toolchain(format!(
                    "Board Tie max_sram_bytes ceiling ({max_sram} bytes) exceeds configured SRAM size ({} bytes)",
                    firmware.memory_map.sram_size
                )));
            }
        }
    }
    Ok(validated_primary)
}

#[cfg(test)]
fn audit_and_write_linked_executable(
    target: NativeTarget,
    allow_sensor_demo_sram: bool,
    allow_qemu_semihosting: bool,
    exe_bytes: &[u8],
    output_path: &Path,
) -> Result<(), NativeBuildError> {
    audit_and_write_linked_executable_with_firmware(
        target,
        allow_sensor_demo_sram,
        allow_qemu_semihosting,
        exe_bytes,
        output_path,
        &CortexM4fFirmwareOptions::default(),
    )
    .map(|_| ())
}

#[cfg(test)]
fn audit_and_write_linked_executable_with_firmware(
    target: NativeTarget,
    allow_sensor_demo_sram: bool,
    allow_qemu_semihosting: bool,
    exe_bytes: &[u8],
    output_path: &Path,
    firmware: &CortexM4fFirmwareOptions,
) -> Result<NativeBuildArtifactsSummary, NativeBuildError> {
    audit_and_write_linked_executable_with_firmware_and_budgets(
        target,
        allow_sensor_demo_sram,
        allow_qemu_semihosting,
        exe_bytes,
        output_path,
        firmware,
        CortexM4fMemoryBudgets::default(),
    )
}

fn audit_and_write_linked_executable_with_firmware_and_budgets(
    target: NativeTarget,
    allow_sensor_demo_sram: bool,
    allow_qemu_semihosting: bool,
    exe_bytes: &[u8],
    output_path: &Path,
    firmware: &CortexM4fFirmwareOptions,
    budgets: CortexM4fMemoryBudgets,
) -> Result<NativeBuildArtifactsSummary, NativeBuildError> {
    let validated_primary = ValidatedOutputPath::new(output_path, "bowfin build")
        .map_err(NativeBuildError::Toolchain)?;
    let validated_bin_opt = match &firmware.bin_output_path {
        Some(p) => Some(
            ValidatedOutputPath::new(p, "bowfin build --bin-out")
                .map_err(NativeBuildError::Toolchain)?,
        ),
        None => None,
    };
    let validated_uf2_opt = match &firmware.uf2_output_path {
        Some(p) => Some(
            ValidatedOutputPath::new(p, "bowfin build --uf2-out")
                .map_err(NativeBuildError::Toolchain)?,
        ),
        None => None,
    };
    let mut staged_bin: Option<(ValidatedOutputPath, Vec<u8>, [u8; SHA3_256_DIGEST_BYTES])> = None;
    let mut staged_uf2: Option<(ValidatedOutputPath, Vec<u8>, [u8; SHA3_256_DIGEST_BYTES])> = None;

    match (target.object_format(), target.environment()) {
        (ObjectFormat::PeCoff, _) => {
            audit_pe_coff_executable_bytes(exe_bytes, "linked Windows executable").map_err(
                |reason| {
                    NativeBuildError::Toolchain(format!(
                        "PE-COFF executable hardening verification failed ({reason})"
                    ))
                },
            )?;
        }
        (ObjectFormat::Elf, TargetEnvironment::Freestanding) => {
            let audit_res = if allow_qemu_semihosting {
                audit_arm_cortex_m4f_qemu_semihosting_elf_bytes_with_map(
                    exe_bytes,
                    &firmware.memory_map,
                    allow_sensor_demo_sram,
                    "linked Cortex-M4F QEMU semihosting executable",
                )
            } else {
                audit_arm_cortex_m4f_elf_bytes_with_map(
                    exe_bytes,
                    &firmware.memory_map,
                    allow_sensor_demo_sram,
                    "linked Cortex-M4F executable",
                )
            };
            let elf_summary = audit_res.map_err(|reason| {
                NativeBuildError::Toolchain(format!(
                    "ARM Cortex-M4F ELF verification failed ({reason})"
                ))
            })?;

            // Enforce optional Board Tie static-SRAM and Flash load ceilings
            // in memory before extracting or committing any output files.
            if let Some(max_sram) = budgets.max_sram_bytes {
                if elf_summary.sram_static_bytes > max_sram {
                    return Err(NativeBuildError::Toolchain(format!(
                        "linked Cortex-M4F static SRAM footprint ({} bytes: .data={} B, .bss={} B) exceeds Board Tie max_sram_bytes ceiling ({max_sram} bytes)",
                        elf_summary.sram_static_bytes,
                        elf_summary.data_bytes,
                        elf_summary.bss_bytes
                    )));
                }
            }
            if let Some(max_flash) = budgets.max_flash_bytes {
                if elf_summary.flash_load_bytes > max_flash {
                    return Err(NativeBuildError::Toolchain(format!(
                        "linked Cortex-M4F Flash load footprint ({} bytes) exceeds Board Tie max_flash_bytes ceiling ({max_flash} bytes)",
                        elf_summary.flash_load_bytes
                    )));
                }
            }

            // Extract and round-trip audit optional .bin and .uf2 images (and
            // physical Flash LMA span whenever max_flash_bytes is configured)
            // in memory BEFORE writing any output artifact so a packaging,
            // UF2 audit, or Flash ceiling failure leaves zero partial files.
            let need_flat_binary = firmware.bin_output_path.is_some()
                || firmware.uf2_output_path.is_some()
                || (budgets.max_flash_bytes.is_some() && !allow_qemu_semihosting);
            if need_flat_binary {
                if (firmware.bin_output_path.is_some() || firmware.uf2_output_path.is_some())
                    && allow_qemu_semihosting
                {
                    return Err(NativeBuildError::Toolchain(
                        "production Cortex-M4F .bin/.uf2 packaging forbids QEMU semihosting shims"
                            .to_owned(),
                    ));
                }
                let bin_img = extract_cortex_m4f_flat_binary(
                    exe_bytes,
                    &firmware.memory_map,
                    allow_sensor_demo_sram,
                    "linked Cortex-M4F executable",
                )
                .map_err(|reason| {
                    NativeBuildError::Toolchain(format!(
                        "ARM Cortex-M4F flat binary extraction failed ({reason})"
                    ))
                })?;

                if let Some(max_flash) = budgets.max_flash_bytes {
                    let span_bytes = u32::try_from(bin_img.bytes.len()).unwrap_or(u32::MAX);
                    if span_bytes > max_flash {
                        return Err(NativeBuildError::Toolchain(format!(
                            "linked Cortex-M4F physical Flash image span ({span_bytes} bytes) exceeds Board Tie max_flash_bytes ceiling ({max_flash} bytes)"
                        )));
                    }
                }

                if let Some(uf2_valid) = validated_uf2_opt {
                    let uf2_bytes = encode_uf2_image(
                        bin_img.base_address,
                        &bin_img.bytes,
                        firmware.uf2_family_id,
                    )
                    .map_err(|reason| {
                        NativeBuildError::Toolchain(format!(
                            "ARM Cortex-M4F UF2 packaging failed ({reason})"
                        ))
                    })?;
                    let uf2_summary = audit_uf2_image_bytes(
                        &uf2_bytes,
                        &firmware.memory_map,
                        firmware.uf2_family_id,
                        &bin_img.bytes,
                        "emitted Cortex-M4F UF2 image",
                    )
                    .map_err(|reason| {
                        NativeBuildError::Toolchain(format!(
                            "ARM Cortex-M4F UF2 verification failed ({reason})"
                        ))
                    })?;
                    staged_uf2 = Some((uf2_valid, uf2_bytes, uf2_summary.sha3_256));
                }

                if let Some(bin_valid) = validated_bin_opt {
                    staged_bin = Some((bin_valid, bin_img.bytes, bin_img.sha3_256));
                }
            }
        }
        (ObjectFormat::Elf, TargetEnvironment::HostedOs) => {}
    }

    let primary_sha3 = sha3_256(exe_bytes);
    let mut batch: Vec<(&ValidatedOutputPath, &[u8], bool)> =
        vec![(&validated_primary, exe_bytes, true)];
    if let Some((ref vpath, ref bytes, _)) = staged_bin {
        batch.push((vpath, bytes.as_slice(), false));
    }
    if let Some((ref vpath, ref bytes, _)) = staged_uf2 {
        batch.push((vpath, bytes.as_slice(), false));
    }
    write_files_atomically(&batch)?;

    let (bin_output_path, bin_sha3_256) = match staged_bin {
        Some((vpath, _, digest)) => (Some(vpath.into_path_buf()), Some(digest)),
        None => (None, None),
    };
    let (uf2_output_path, uf2_sha3_256) = match staged_uf2 {
        Some((vpath, _, digest)) => (Some(vpath.into_path_buf()), Some(digest)),
        None => (None, None),
    };

    Ok(NativeBuildArtifactsSummary {
        primary_output_path: validated_primary.into_path_buf(),
        primary_sha3_256: primary_sha3,
        bin_output_path,
        bin_sha3_256,
        uf2_output_path,
        uf2_sha3_256,
    })
}

// Audit linked shared-object bytes against PE32+ DLL characteristics, exploit
// mitigations, W^X, delay-import ban, OS-only DLL imports, and all 9 required
// BowfinAbiV2 export symbols when targeting Windows PE-COFF, writing
// output_path atomically only on success so non-compliant DLLs never
// materialize at the requested destination.
fn audit_and_write_linked_shared_object(
    object_format: ObjectFormat,
    so_bytes: &[u8],
    output_path: &Path,
) -> Result<(), NativeBuildError> {
    let validated_so = ValidatedOutputPath::new(output_path, "bowfin build shared object")
        .map_err(NativeBuildError::Toolchain)?;
    if object_format == ObjectFormat::PeCoff {
        audit_pe_coff_dll_bytes(so_bytes, "linked Windows shared library").map_err(|reason| {
            NativeBuildError::Toolchain(format!(
                "PE-COFF shared-library hardening verification failed ({reason})"
            ))
        })?;
    }
    write_file_atomically(&validated_so, so_bytes, true)
}

// Compile, cross-link, and ELF32-audit an admitted freestanding ARM Cortex-M4F
// (thumbv7em-none-eabihf) executable with the test-only Layer-A QEMU
// semihosting entrypoint shim under the default Cortex-M4F memory map.
#[doc(hidden)]
pub fn compile_cortex_m4f_qemu_semihosting_elf(
    session: NativeBuildSession<'_>,
    backend: NativeBackend,
    request: &NativeBuildRequest,
) -> Result<(), NativeBuildError> {
    compile_cortex_m4f_qemu_semihosting_elf_with_map(
        session,
        backend,
        request,
        &CortexM4fMemoryMap::DEFAULT,
    )
}

// Compile, cross-link, and ELF32-audit an admitted freestanding ARM Cortex-M4F
// executable with the test-only Layer-A QEMU semihosting entrypoint shim under
// an explicit CortexM4fMemoryMap.
#[doc(hidden)]
pub fn compile_cortex_m4f_qemu_semihosting_elf_with_map(
    session: NativeBuildSession<'_>,
    backend: NativeBackend,
    request: &NativeBuildRequest,
    memory_map: &CortexM4fMemoryMap,
) -> Result<(), NativeBuildError> {
    if session.target() != NativeTarget::Thumbv7emNoneEabihf {
        return Err(NativeBuildError::Toolchain(format!(
            "QEMU Cortex-M4F semihosting ELF build requires target thumbv7em-none-eabihf, found {}",
            session.target().triple()
        )));
    }
    let firmware = CortexM4fFirmwareOptions {
        memory_map: *memory_map,
        ..CortexM4fFirmwareOptions::default()
    };
    compile_native_executable_internal_with_budgets(
        &session.prepared,
        backend,
        request,
        &firmware,
        CortexM4fMemoryBudgets::default(),
        NativeTarget::host(),
        true,
    )
    .map(|_| ())
}

// Encode a reference interpreter TrustedEvent into the canonical
// (kind, subject_id, aux) machine-receipt audit tuple produced by the native
// runtime custody journal, resolving TrustedOperationId through the approved
// trusted catalog without exposing private operation identifiers.
pub fn encode_trusted_audit_event(
    executable: &CheckedExecutable,
    event: crate::execution::TrustedEvent,
) -> Option<(u32, u64, u32)> {
    use crate::execution::TrustedEvent;
    use crate::hir::ResultTag;
    use crate::trusted::Binding;

    let map_binding = |binding: Binding| -> u32 {
        match binding {
            Binding::SensorOpenV1 => 0,
            Binding::SensorReadV1 => 1,
            Binding::SensorFinishV1 => 2,
            Binding::SensorReleaseV1 => 3,
        }
    };

    let approved = executable.trusted.as_ref()?;
    match event {
        TrustedEvent::Attempt(inv, op_id) => {
            let op = approved.catalog.operation(op_id)?;
            Some((0, inv, map_binding(op.binding)))
        }
        TrustedEvent::Received(inv, tag) => Some((1, inv, u32::from(tag))),
        TrustedEvent::Published(inv, tag) => {
            Some((2, inv, if tag == ResultTag::Ok { 0 } else { 1 }))
        }
        TrustedEvent::ReleaseAttempt(id, op_id) => {
            let op = approved.catalog.operation(op_id)?;
            Some((3, id, map_binding(op.binding)))
        }
        TrustedEvent::ReleaseComplete(id) => Some((4, id, 0)),
        TrustedEvent::ReleaseFailure(id) => Some((5, id, 0)),
        TrustedEvent::FinishPrefix(inv, units) => Some((6, inv, u32::from(units))),
        TrustedEvent::FinishProtected(inv, tag) => {
            Some((7, inv, if tag == ResultTag::Ok { 0 } else { 1 }))
        }
    }
}

fn compile_native_executable_with_firmware_and_budgets(
    prepared: &PreparedNativeModuleV2<'_>,
    backend: NativeBackend,
    request: &NativeBuildRequest,
    firmware: &CortexM4fFirmwareOptions,
    budgets: CortexM4fMemoryBudgets,
) -> Result<NativeBuildArtifactsSummary, NativeBuildError> {
    compile_native_executable_internal_with_budgets(
        prepared,
        backend,
        request,
        firmware,
        budgets,
        NativeTarget::host(),
        false,
    )
}

// Compile and link a standalone native executable against an explicit
// host_target descriptor so cross-platform regression tests can exercise the
// production PE-COFF and freestanding ARM Cortex-M4F ELF32 hardening gates.
#[cfg(test)]
fn compile_native_executable_with_host(
    prepared: &PreparedNativeModuleV2<'_>,
    backend: NativeBackend,
    request: &NativeBuildRequest,
    host_target: Option<NativeTarget>,
) -> Result<(), NativeBuildError> {
    compile_native_executable_internal(
        prepared,
        backend,
        request,
        &CortexM4fFirmwareOptions::default(),
        host_target,
        false,
    )
    .map(|_| ())
}

#[cfg(test)]
fn compile_native_executable_internal(
    prepared: &PreparedNativeModuleV2<'_>,
    backend: NativeBackend,
    request: &NativeBuildRequest,
    firmware: &CortexM4fFirmwareOptions,
    host_target: Option<NativeTarget>,
    link_qemu_semihost: bool,
) -> Result<NativeBuildArtifactsSummary, NativeBuildError> {
    compile_native_executable_internal_with_budgets(
        prepared,
        backend,
        request,
        firmware,
        CortexM4fMemoryBudgets::default(),
        host_target,
        link_qemu_semihost,
    )
}

fn compile_native_executable_internal_with_budgets(
    prepared: &PreparedNativeModuleV2<'_>,
    backend: NativeBackend,
    request: &NativeBuildRequest,
    firmware: &CortexM4fFirmwareOptions,
    budgets: CortexM4fMemoryBudgets,
    host_target: Option<NativeTarget>,
    link_qemu_semihost: bool,
) -> Result<NativeBuildArtifactsSummary, NativeBuildError> {
    let target = prepared.target();
    // Enforce cross-platform ValidatedOutputPath checks across primary and
    // firmware sidecar paths before checking host compatibility, resolving
    // external toolchains, or allocating ScratchWorkspace directories.
    validate_firmware_options_and_budgets(target, request, firmware, budgets)?;
    // Hosted OS targets require a matching host platform, whereas freestanding
    // bare-metal targets (such as thumbv7em-none-eabihf) cross-compile and
    // cross-link from any host OS when llc-18 and arm-none-eabi-gcc are installed.
    if target.environment() == TargetEnvironment::HostedOs && host_target != Some(target) {
        let host_desc = match host_target {
            Some(host) => host.triple(),
            None => "an unsupported host platform",
        };
        return Err(NativeBuildError::Toolchain(format!(
            "Stage N2B-2 native executable linking for target {} requires a matching host platform (current host is {}; use --emit-llvm or --emit-c for offline cross-target emission)",
            target.triple(),
            host_desc
        )));
    }
    if link_qemu_semihost && target != NativeTarget::Thumbv7emNoneEabihf {
        return Err(NativeBuildError::Toolchain(format!(
            "QEMU Cortex-M4F semihosting shim is supported only on thumbv7em-none-eabihf, found {}",
            target.triple()
        )));
    }

    let (_, _, root_ret_bytes) =
        root_return_metadata(prepared.plan(), &prepared.plan().functions[0])
            .map_err(|e| NativeBuildError::Internal(e.to_string()))?;
    let ret_bytes_define = format!("-DBOWFIN_RT_V2_ROOT_RET_BYTES={root_ret_bytes}");
    let needs_sensor_demo = prepared.plan().trusted_profile.is_some();

    let gcc = resolve_authentic_gcc_for_target(request.gcc_override.as_deref(), target)
        .map_err(NativeBuildError::Toolchain)?;

    let scratch = ScratchWorkspace::new(match backend {
        NativeBackend::Llvm => "llvm",
        NativeBackend::C => "c17",
    })?;

    let rt_h = scratch.dir.join("bowfin_rt_v2.h");
    let rt_c = scratch.dir.join("bowfin_rt_v2.c");
    let rt_obj = scratch.dir.join("bowfin_rt_v2.o");
    fs::write(&rt_h, BOWFIN_RT_V2_H)
        .map_err(|e| NativeBuildError::Toolchain(format!("failed to stage bowfin_rt_v2.h: {e}")))?;
    fs::write(&rt_c, BOWFIN_RT_V2_C)
        .map_err(|e| NativeBuildError::Toolchain(format!("failed to stage bowfin_rt_v2.c: {e}")))?;

    let module_obj = scratch.dir.join("bowfin_module_v2.o");
    match backend {
        NativeBackend::Llvm => {
            let llc = resolve_pinned_llc_for_target(request.llc_override.as_deref(), target)
                .map_err(NativeBuildError::Toolchain)?;
            let ir = prepared
                .emit_llvm_ir()
                .map_err(|e| NativeBuildError::Internal(e.to_string()))?;
            let ll_path = scratch.dir.join("bowfin_module_v2.ll");
            fs::write(&ll_path, ir.as_bytes()).map_err(|e| {
                NativeBuildError::Toolchain(format!("failed to stage emitted LLVM IR: {e}"))
            })?;

            let mtriple_arg = format!("-mtriple={}", target.triple());
            let mut llc_cmd = Command::new(&llc);
            llc_cmd.arg("-O0").arg(&mtriple_arg);
            match target {
                NativeTarget::X86_64UnknownLinuxGnu | NativeTarget::X86_64PcWindowsGnu => {
                    llc_cmd.args([
                        "-mcpu=x86-64",
                        "-relocation-model=pic",
                        "-code-model=small",
                        "-filetype=obj",
                    ]);
                }
                NativeTarget::Thumbv7emNoneEabihf => {
                    llc_cmd.args([
                        "-mcpu=cortex-m4",
                        "-relocation-model=static",
                        "-filetype=obj",
                    ]);
                }
            }
            run_checked_tool(
                llc_cmd.arg(&ll_path).arg("-o").arg(&module_obj),
                "llc-18 Direct LLVM object compilation",
            )?;
        }
        NativeBackend::C => {
            let c_src = prepared
                .emit_c17()
                .map_err(|e| NativeBuildError::Internal(e.to_string()))?;
            let c_path = scratch.dir.join("bowfin_module_v2.c");
            fs::write(&c_path, c_src.as_bytes()).map_err(|e| {
                NativeBuildError::Toolchain(format!("failed to stage emitted Restricted C17: {e}"))
            })?;

            compile_c17_object_for_target(
                &gcc,
                target,
                &scratch.dir,
                &c_path,
                &module_obj,
                &[],
                "Restricted C17 module",
            )?;
        }
    }

    audit_compiled_module_object(target, &module_obj)?;

    // Compile the lean core runtime adapter, sizing stack return storage to
    // root_ret_bytes and omitting the 82,016-byte sensor-demo custody harness
    // unless --profile sensor-demo was explicitly selected.
    let mut rt_extra_args: Vec<&str> = vec![ret_bytes_define.as_str()];
    if target.environment() == TargetEnvironment::Freestanding {
        rt_extra_args.push("-DBOWFIN_RT_V2_FREESTANDING");
        rt_extra_args.push("-DBOWFIN_RT_V2_NO_MAIN");
    }
    if needs_sensor_demo {
        rt_extra_args.push("-DBOWFIN_RT_V2_ENABLE_SENSOR_DEMO");
    }
    compile_c17_object_for_target(
        &gcc,
        target,
        &scratch.dir,
        &rt_c,
        &rt_obj,
        &rt_extra_args,
        "bowfin_rt_v2 lean core runtime adapter",
    )?;
    audit_compiled_runtime_object(target, &rt_obj, false, "bowfin_rt_v2.o")?;

    let sensor_demo_obj = if needs_sensor_demo {
        let sd_c = scratch.dir.join("bowfin_rt_v2_sensor_demo.c");
        let sd_obj = scratch.dir.join("bowfin_rt_v2_sensor_demo.o");
        fs::write(&sd_c, BOWFIN_RT_V2_SENSOR_DEMO_C).map_err(|e| {
            NativeBuildError::Toolchain(format!("failed to stage bowfin_rt_v2_sensor_demo.c: {e}"))
        })?;
        let sd_extra: &[&str] = if target.environment() == TargetEnvironment::Freestanding {
            &["-DBOWFIN_RT_V2_FREESTANDING"]
        } else {
            &[]
        };
        compile_c17_object_for_target(
            &gcc,
            target,
            &scratch.dir,
            &sd_c,
            &sd_obj,
            sd_extra,
            "bowfin_rt_v2_sensor_demo custody adapter",
        )?;
        audit_compiled_runtime_object(target, &sd_obj, false, "bowfin_rt_v2_sensor_demo.o")?;
        Some(sd_obj)
    } else {
        None
    };

    let staged_exe = scratch
        .dir
        .join(format!("bowfin_native_exe{}", target.executable_suffix()));

    match (target.object_format(), target.environment()) {
        (ObjectFormat::Elf, TargetEnvironment::HostedOs) => {
            let mut link_cmd = Command::new(&gcc);
            link_cmd
                .args(["-m64", "-pie", "-Wl,-z,relro,-z,now,-z,noexecstack"])
                .arg(&module_obj)
                .arg(&rt_obj);
            if let Some(sd_obj) = &sensor_demo_obj {
                link_cmd.arg(sd_obj);
            }
            run_checked_tool(
                link_cmd.arg("-o").arg(&staged_exe),
                "hardened native executable link",
            )?;
        }
        (ObjectFormat::PeCoff, TargetEnvironment::HostedOs) => {
            let mut link_cmd = Command::new(&gcc);
            link_cmd
                .args([
                    "-m64",
                    "-static",
                    "-Wl,--nxcompat,--dynamicbase,--high-entropy-va",
                ])
                .arg(&module_obj)
                .arg(&rt_obj);
            if let Some(sd_obj) = &sensor_demo_obj {
                link_cmd.arg(sd_obj);
            }
            run_checked_tool(
                link_cmd.arg("-o").arg(&staged_exe),
                "hardened native executable link",
            )?;
        }
        (ObjectFormat::Elf, TargetEnvironment::Freestanding) => {
            let ld_path = scratch.dir.join("bowfin_cm4f.ld");
            let startup_c = scratch.dir.join("bowfin_cm4f_startup.c");
            let startup_obj = scratch.dir.join("bowfin_cm4f_startup.o");
            let rendered_ld = render_cortex_m4f_linker_script(&firmware.memory_map)
                .map_err(NativeBuildError::Toolchain)?;
            fs::write(&ld_path, rendered_ld.as_bytes()).map_err(|e| {
                NativeBuildError::Toolchain(format!("failed to stage bowfin_cm4f.ld: {e}"))
            })?;
            fs::write(&startup_c, BOWFIN_CM4F_STARTUP_C).map_err(|e| {
                NativeBuildError::Toolchain(format!("failed to stage bowfin_cm4f_startup.c: {e}"))
            })?;

            let mut startup_defines: Vec<&str> =
                vec![ret_bytes_define.as_str(), "-DBOWFIN_RT_V2_FREESTANDING"];
            if needs_sensor_demo {
                startup_defines.push("-DBOWFIN_RT_V2_ENABLE_SENSOR_DEMO");
            }
            compile_c17_object_for_target(
                &gcc,
                target,
                &scratch.dir,
                &startup_c,
                &startup_obj,
                &startup_defines,
                "Cortex-M4F freestanding startup and vector table",
            )?;
            audit_compiled_runtime_object(target, &startup_obj, false, "bowfin_cm4f_startup.o")?;

            let qemu_semihost_obj = if link_qemu_semihost {
                let semi_c = scratch.dir.join("bowfin_cm4f_qemu_semihost.c");
                let semi_obj = scratch.dir.join("bowfin_cm4f_qemu_semihost.o");
                fs::write(&semi_c, BOWFIN_CM4F_QEMU_SEMIHOST_C).map_err(|e| {
                    NativeBuildError::Toolchain(format!(
                        "failed to stage bowfin_cm4f_qemu_semihost.c: {e}"
                    ))
                })?;
                compile_c17_object_for_target(
                    &gcc,
                    target,
                    &scratch.dir,
                    &semi_c,
                    &semi_obj,
                    &startup_defines,
                    "Cortex-M4F Layer-A QEMU semihosting shim",
                )?;
                audit_compiled_runtime_object(
                    target,
                    &semi_obj,
                    true,
                    "bowfin_cm4f_qemu_semihost.o",
                )?;
                Some(semi_obj)
            } else {
                None
            };

            let mut link_cmd = Command::new(&gcc);
            link_cmd
                .args([
                    "-mthumb",
                    "-mcpu=cortex-m4",
                    "-mfloat-abi=hard",
                    "-mfpu=fpv4-sp-d16",
                    "-ffreestanding",
                    "-fno-builtin",
                    "-nostdlib",
                    "-Wl,--gc-sections",
                    "-T",
                ])
                .arg(&ld_path)
                .arg(&module_obj)
                .arg(&rt_obj);
            if let Some(sd_obj) = &sensor_demo_obj {
                link_cmd.arg(sd_obj);
            }
            link_cmd.arg(&startup_obj);
            if let Some(semi_obj) = &qemu_semihost_obj {
                link_cmd.arg(semi_obj);
            }
            run_checked_tool(
                link_cmd.arg("-o").arg(&staged_exe),
                "freestanding Cortex-M4F ELF executable link",
            )?;
        }
        (ObjectFormat::PeCoff, TargetEnvironment::Freestanding) => {
            return Err(NativeBuildError::Toolchain(format!(
                "freestanding PE-COFF linking is not supported for target {}",
                target.triple()
            )));
        }
    }

    let exe_bytes = fs::read(&staged_exe).map_err(|e| {
        NativeBuildError::Toolchain(format!("failed to read linked native executable: {e}"))
    })?;
    validate_firmware_options_and_budgets(target, request, firmware, budgets)?;
    audit_and_write_linked_executable_with_firmware_and_budgets(
        target,
        needs_sensor_demo,
        link_qemu_semihost,
        &exe_bytes,
        &request.output_path,
        firmware,
        budgets,
    )
}

// Compile, link, audit, and atomically materialize a hardened native shared
// library (.so on Linux ELF, .dll on Windows PE-COFF) for the current host
// platform, omitting the standalone CLI main entrypoint and mutable static host
// custody buffer so concurrent in-process sessions never alias global memory.
pub(in crate::execution) fn compile_prepared_shared_object(
    prepared: &PreparedNativeModuleV2<'_>,
    backend: NativeBackend,
    output_path: &Path,
    llc_override: Option<&Path>,
    gcc_override: Option<&Path>,
) -> Result<(), NativeBuildError> {
    compile_prepared_shared_object_with_host(
        prepared,
        backend,
        output_path,
        llc_override,
        gcc_override,
        NativeTarget::host(),
    )
}

// Compile, link, and audit a hardened native shared library (.so or .dll)
// against an explicit host_target descriptor so cross-platform regression tests
// can exercise the production PE-COFF object and PE32+ DLL hardening gates.
fn compile_prepared_shared_object_with_host(
    prepared: &PreparedNativeModuleV2<'_>,
    backend: NativeBackend,
    output_path: &Path,
    llc_override: Option<&Path>,
    gcc_override: Option<&Path>,
    host_target: Option<NativeTarget>,
) -> Result<(), NativeBuildError> {
    let _validated_so = ValidatedOutputPath::new(output_path, "bowfin build shared object")
        .map_err(NativeBuildError::Toolchain)?;
    let target = prepared.target();
    // Bare-metal freestanding targets have no dynamic shared-library loader and
    // always reject SharedObject linking fail-closed.
    if target.environment() == TargetEnvironment::Freestanding {
        return Err(NativeBuildError::Toolchain(format!(
            "shared-object linking is not supported on freestanding target {}; use --emit-llvm or --emit-c for offline cross-target emission",
            target.triple()
        )));
    }
    if host_target != Some(target) {
        let host_desc = match host_target {
            Some(host) => host.triple(),
            None => "an unsupported host platform",
        };
        return Err(NativeBuildError::Toolchain(format!(
            "Stage N2B-2b shared-object linking for target {} requires a matching host platform (current host is {}; use --emit-llvm or --emit-c for offline cross-target emission)",
            target.triple(),
            host_desc
        )));
    }

    let gcc = resolve_authentic_gcc_for_target(gcc_override, target)
        .map_err(NativeBuildError::Toolchain)?;

    let scratch = ScratchWorkspace::new(match backend {
        NativeBackend::Llvm => "so-llvm",
        NativeBackend::C => "so-c17",
    })?;

    let rt_h = scratch.dir.join("bowfin_rt_v2.h");
    let rt_c = scratch.dir.join("bowfin_rt_v2.c");
    let rt_sd_c = scratch.dir.join("bowfin_rt_v2_sensor_demo.c");
    let rt_obj = scratch.dir.join("bowfin_rt_v2.o");
    let rt_sd_obj = scratch.dir.join("bowfin_rt_v2_sensor_demo.o");
    fs::write(&rt_h, BOWFIN_RT_V2_H)
        .map_err(|e| NativeBuildError::Toolchain(format!("failed to stage bowfin_rt_v2.h: {e}")))?;
    fs::write(&rt_c, BOWFIN_RT_V2_C)
        .map_err(|e| NativeBuildError::Toolchain(format!("failed to stage bowfin_rt_v2.c: {e}")))?;
    fs::write(&rt_sd_c, BOWFIN_RT_V2_SENSOR_DEMO_C).map_err(|e| {
        NativeBuildError::Toolchain(format!("failed to stage bowfin_rt_v2_sensor_demo.c: {e}"))
    })?;

    let module_obj = scratch.dir.join("bowfin_module_v2.o");
    match backend {
        NativeBackend::Llvm => {
            let llc = resolve_pinned_llc_for_target(llc_override, target)
                .map_err(NativeBuildError::Toolchain)?;
            let ir = prepared
                .emit_llvm_ir()
                .map_err(|e| NativeBuildError::Internal(e.to_string()))?;
            let ll_path = scratch.dir.join("bowfin_module_v2.ll");
            fs::write(&ll_path, ir.as_bytes()).map_err(|e| {
                NativeBuildError::Toolchain(format!("failed to stage emitted LLVM IR: {e}"))
            })?;

            let mtriple_arg = format!("-mtriple={}", target.triple());
            run_checked_tool(
                Command::new(&llc)
                    .arg("-O0")
                    .arg(&mtriple_arg)
                    .args([
                        "-mcpu=x86-64",
                        "-relocation-model=pic",
                        "-code-model=small",
                        "-filetype=obj",
                    ])
                    .arg(&ll_path)
                    .arg("-o")
                    .arg(&module_obj),
                "llc-18 Direct LLVM shared-object compilation",
            )?;
        }
        NativeBackend::C => {
            let c_src = prepared
                .emit_c17()
                .map_err(|e| NativeBuildError::Internal(e.to_string()))?;
            let c_path = scratch.dir.join("bowfin_module_v2.c");
            fs::write(&c_path, c_src.as_bytes()).map_err(|e| {
                NativeBuildError::Toolchain(format!("failed to stage emitted Restricted C17: {e}"))
            })?;

            compile_c17_object_for_target(
                &gcc,
                target,
                &scratch.dir,
                &c_path,
                &module_obj,
                &[],
                "Restricted C17 shared-object module",
            )?;
        }
    }

    audit_compiled_module_object(target, &module_obj)?;

    let so_defines = [
        "-DBOWFIN_RT_V2_SHARED_OBJECT",
        "-DBOWFIN_RT_V2_NO_MAIN",
        "-DBOWFIN_RT_V2_ENABLE_SENSOR_DEMO",
    ];
    compile_c17_object_for_target(
        &gcc,
        target,
        &scratch.dir,
        &rt_c,
        &rt_obj,
        &so_defines,
        "bowfin_rt_v2 shared-object core runtime adapter",
    )?;
    compile_c17_object_for_target(
        &gcc,
        target,
        &scratch.dir,
        &rt_sd_c,
        &rt_sd_obj,
        &so_defines,
        "bowfin_rt_v2_sensor_demo shared-object custody adapter",
    )?;

    let staged_so = scratch.dir.join(format!(
        "{}bowfin_module_v2{}",
        target.shared_library_prefix(),
        target.shared_library_suffix()
    ));
    let link_flags: &[&str] = match (target.object_format(), target.environment()) {
        (ObjectFormat::Elf, TargetEnvironment::HostedOs) => &[
            "-m64",
            "-shared",
            "-fPIC",
            "-Wl,-Bsymbolic,-z,relro,-z,now,-z,noexecstack",
        ],
        (ObjectFormat::PeCoff, TargetEnvironment::HostedOs) => &[
            "-m64",
            "-shared",
            "-static",
            "-Wl,--nxcompat,--dynamicbase,--high-entropy-va",
        ],
        (ObjectFormat::Elf, TargetEnvironment::Freestanding)
        | (ObjectFormat::PeCoff, TargetEnvironment::Freestanding) => {
            return Err(NativeBuildError::Toolchain(format!(
                "shared-object linking is not supported on freestanding target {}",
                target.triple()
            )));
        }
    };
    run_checked_tool(
        Command::new(&gcc)
            .args(link_flags)
            .arg(&module_obj)
            .arg(&rt_obj)
            .arg(&rt_sd_obj)
            .arg("-o")
            .arg(&staged_so),
        "hardened native shared-object link",
    )?;

    let so_bytes = fs::read(&staged_so).map_err(|e| {
        NativeBuildError::Toolchain(format!("failed to read linked native shared object: {e}"))
    })?;
    audit_and_write_linked_shared_object(target.object_format(), &so_bytes, output_path)
}

// Compile a C17 translation unit with authentic GNU gcc for a closed NativeTarget:
// - Hosted 64-bit Linux ELF: -std=c17 -O0 -m64 -fPIC
// - Hosted 64-bit Windows PE-COFF: -std=c17 -O0 -m64 (x64 RIP-relative)
// - Freestanding 32-bit ARM Cortex-M4F: -std=c17 -O0 -mthumb -mcpu=cortex-m4
//   -mfloat-abi=hard -mfpu=fpv4-sp-d16 -ffreestanding -fno-builtin
//   -ffunction-sections -fdata-sections
fn compile_c17_object_for_target(
    gcc: &Path,
    target: NativeTarget,
    include_dir: &Path,
    src_path: &Path,
    obj_path: &Path,
    extra_args: &[&str],
    unit_label: &str,
) -> Result<(), NativeBuildError> {
    let mut cmd = Command::new(gcc);
    match target {
        NativeTarget::X86_64UnknownLinuxGnu => {
            cmd.args(["-std=c17", "-O0", "-m64", "-fPIC"]);
        }
        NativeTarget::X86_64PcWindowsGnu => {
            cmd.args(["-std=c17", "-O0", "-m64"]);
        }
        NativeTarget::Thumbv7emNoneEabihf => {
            cmd.args([
                "-std=c17",
                "-O0",
                "-mthumb",
                "-mcpu=cortex-m4",
                "-mfloat-abi=hard",
                "-mfpu=fpv4-sp-d16",
                "-ffreestanding",
                "-fno-builtin",
                "-ffunction-sections",
                "-fdata-sections",
            ]);
        }
    }
    cmd.args(["-fno-strict-aliasing", "-I"])
        .arg(include_dir)
        .args(extra_args)
        .args(["-Wall", "-Wextra", "-Werror", "-c"])
        .arg(src_path)
        .arg("-o")
        .arg(obj_path);
    run_checked_tool(
        &mut cmd,
        &format!("authentic gcc C17 compilation ({unit_label})"),
    )
}

fn summarize_tool_stderr(stderr: &[u8]) -> String {
    let text = String::from_utf8_lossy(stderr);
    let detail = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("non-zero exit status");
    if detail.len() <= MAX_TOOL_STDERR_DETAIL_BYTES {
        return detail.to_owned();
    }
    let mut end = MAX_TOOL_STDERR_DETAIL_BYTES;
    while end > 0 && !detail.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}...", &detail[..end])
}

// Execute Command::output while retrying transient Linux ETXTBSY (errno 26)
// races that occur when an unrelated thread in the same multithreaded test
// binary calls fork() while a freshly written tool executable closes its FD.
fn output_retrying_etxtbsy(cmd: &mut Command) -> std::io::Result<std::process::Output> {
    for attempt in 0..16 {
        match cmd.output() {
            Err(err) if cfg!(unix) && err.raw_os_error() == Some(26) && attempt < 15 => {
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            other => return other,
        }
    }
    unreachable!()
}

fn run_checked_tool(cmd: &mut Command, step_label: &str) -> Result<(), NativeBuildError> {
    let out = output_retrying_etxtbsy(cmd)
        .map_err(|e| NativeBuildError::Toolchain(format!("failed to spawn {step_label}: {e}")))?;
    if !out.status.success() {
        let detail = summarize_tool_stderr(&out.stderr);
        return Err(NativeBuildError::Toolchain(format!(
            "{step_label} failed ({detail})"
        )));
    }
    Ok(())
}

// Concrete handle for an exclusively created, synced temporary sibling file
// staged inside its destination parent directory prior to final atomic rename.
struct StagedOutputFile {
    staging_path: PathBuf,
    destination_path: PathBuf,
}

fn stage_file_atomically_with_seq(
    output_path: &ValidatedOutputPath,
    bytes: &[u8],
    #[cfg_attr(not(unix), allow(unused_variables))] executable: bool,
    seq_counter: &AtomicU64,
) -> Result<StagedOutputFile, NativeBuildError> {
    output_path
        .ensure_regular_destination_allowed("bowfin build")
        .map_err(NativeBuildError::Toolchain)?;
    let dest = output_path.as_path();
    let parent = match dest.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    let pid = std::process::id();
    let mut open_opts = fs::OpenOptions::new();
    open_opts.write(true).create_new(true);

    let mut opened = None;
    for _ in 0..MAX_EXCLUSIVE_CREATE_ATTEMPTS {
        let seq = seq_counter.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!(".bowfin-stage-{pid}-{seq}.tmp"));
        match open_opts.open(&candidate) {
            Ok(file) => {
                opened = Some((candidate, file));
                break;
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => {
                return Err(NativeBuildError::Toolchain(format!(
                    "failed to write output artifact '{output_path}': {}",
                    sanitize_for_diagnostic(&err.to_string())
                )));
            }
        }
    }
    let Some((staging, mut file)) = opened else {
        return Err(NativeBuildError::Toolchain(format!(
            "failed to write output artifact '{output_path}': exhausted exclusive staging attempts"
        )));
    };

    let prep_res = (|| -> Result<(), std::io::Error> {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        #[cfg(unix)]
        if executable {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&staging, fs::Permissions::from_mode(0o755))?;
        }
        Ok(())
    })();

    if let Err(err) = prep_res {
        let _ = fs::remove_file(&staging);
        return Err(NativeBuildError::Toolchain(format!(
            "failed to write output artifact '{output_path}': {}",
            sanitize_for_diagnostic(&err.to_string())
        )));
    }

    Ok(StagedOutputFile {
        staging_path: staging,
        destination_path: dest.to_path_buf(),
    })
}

fn write_file_atomically(
    output_path: &ValidatedOutputPath,
    bytes: &[u8],
    executable: bool,
) -> Result<(), NativeBuildError> {
    write_file_atomically_with_seq(output_path, bytes, executable, &DRIVER_SEQ)
}

fn write_file_atomically_with_seq(
    output_path: &ValidatedOutputPath,
    bytes: &[u8],
    executable: bool,
    seq_counter: &AtomicU64,
) -> Result<(), NativeBuildError> {
    let staged = stage_file_atomically_with_seq(output_path, bytes, executable, seq_counter)?;
    if let Err(guard_err) = output_path.ensure_regular_destination_allowed("bowfin build") {
        let _ = fs::remove_file(&staged.staging_path);
        return Err(NativeBuildError::Toolchain(guard_err));
    }
    if let Err(err) = fs::rename(&staged.staging_path, &staged.destination_path) {
        let _ = fs::remove_file(&staged.staging_path);
        return Err(NativeBuildError::Toolchain(format!(
            "failed to write output artifact '{output_path}': {}",
            sanitize_for_diagnostic(&err.to_string())
        )));
    }
    Ok(())
}

// Stage and sync exclusive sibling temporary files for every requested output
// artifact BEFORE committing any final fs::rename so a missing parent
// directory, permission failure, non-regular destination, or I/O failure on a
// companion .bin or .uf2 artifact unlinks all staged temporary siblings and
// leaves zero newly created primary .elf or .bin files on disk.
fn write_files_atomically(
    targets: &[(&ValidatedOutputPath, &[u8], bool)],
) -> Result<(), NativeBuildError> {
    let mut staged: Vec<(&ValidatedOutputPath, StagedOutputFile)> =
        Vec::with_capacity(targets.len());
    for &(dest, bytes, executable) in targets {
        match stage_file_atomically_with_seq(dest, bytes, executable, &DRIVER_SEQ) {
            Ok(item) => staged.push((dest, item)),
            Err(err) => {
                for (_, prev) in &staged {
                    let _ = fs::remove_file(&prev.staging_path);
                }
                return Err(err);
            }
        }
    }
    for &(dest, _) in &staged {
        if let Err(guard_err) = dest.ensure_regular_destination_allowed("bowfin build") {
            for (_, prev) in &staged {
                let _ = fs::remove_file(&prev.staging_path);
            }
            return Err(NativeBuildError::Toolchain(guard_err));
        }
    }
    for (idx, (dest, item)) in staged.iter().enumerate() {
        if let Err(err) = fs::rename(&item.staging_path, &item.destination_path) {
            for (_, rem) in &staged[idx..] {
                let _ = fs::remove_file(&rem.staging_path);
            }
            return Err(NativeBuildError::Toolchain(format!(
                "failed to write output artifact '{dest}': {}",
                sanitize_for_diagnostic(&err.to_string())
            )));
        }
    }
    Ok(())
}

/// Resolve an authentic `llc` binary targeting `x86_64-unknown-linux-gnu`.
///
/// - Precedence: explicit `cli_override` (`--llc`) > `BOWFIN_LLC` env var >
///   pinned default LLVM 18 search (`llc-18`, `/usr/bin/llc-18`,
///   `/usr/lib/llvm-18/bin/llc`, `llc`).
/// - When neither `cli_override` nor `BOWFIN_LLC` is provided, the candidate
///   MUST report LLVM major version `18.` (`LLVM version 18.`).
/// - Explicit overrides are NEVER silently bypassed on failure and MUST still
///   be genuine `llc` binaries with `x86-64` registered (never `clang`).
#[cfg(test)]
pub(super) fn resolve_pinned_llc(cli_override: Option<&Path>) -> Result<PathBuf, String> {
    let target = NativeTarget::host().unwrap_or(NativeTarget::X86_64UnknownLinuxGnu);
    resolve_pinned_llc_for_target(cli_override, target)
}

pub(super) fn resolve_pinned_llc_for_target(
    cli_override: Option<&Path>,
    target: NativeTarget,
) -> Result<PathBuf, String> {
    let env_override = env::var_os("BOWFIN_LLC").filter(|v| !v.is_empty());
    resolve_pinned_llc_with_env_for_target(
        cli_override,
        env_override.as_deref().map(Path::new),
        target,
    )
}

// Construct rustup llvm-tools-preview llc binary paths (<sysroot>/lib/rustlib/<host>/bin/llc[.exe])
// from rustc --print sysroot and rustc -vV stdout strings.
fn build_rustc_sysroot_llc_candidates(sysroot_stdout: &str, vv_stdout: &str) -> Vec<PathBuf> {
    let sysroot = sysroot_stdout.trim();
    if sysroot.is_empty() {
        return Vec::new();
    }
    let Some(host) = vv_stdout
        .lines()
        .find_map(|line| line.strip_prefix("host: "))
        .map(str::trim)
        .filter(|h| !h.is_empty())
    else {
        return Vec::new();
    };
    let bin_dir = Path::new(sysroot)
        .join("lib")
        .join("rustlib")
        .join(host)
        .join("bin");
    if cfg!(windows) {
        vec![bin_dir.join("llc.exe"), bin_dir.join("llc")]
    } else {
        vec![bin_dir.join("llc"), bin_dir.join("llc.exe")]
    }
}

// Probe active rustc for its llvm-tools-preview bin directory when installed.
fn probe_rustc_sysroot_llc_candidates() -> Vec<PathBuf> {
    let (Ok(sysroot_out), Ok(vv_out)) = (
        Command::new("rustc")
            .args(["--print", "sysroot"])
            .stdin(Stdio::null())
            .output(),
        Command::new("rustc")
            .arg("-vV")
            .stdin(Stdio::null())
            .output(),
    ) else {
        return Vec::new();
    };
    if !sysroot_out.status.success() || !vv_out.status.success() {
        return Vec::new();
    }
    let sysroot_str = String::from_utf8_lossy(&sysroot_out.stdout);
    let vv_str = String::from_utf8_lossy(&vv_out.stdout);
    build_rustc_sysroot_llc_candidates(&sysroot_str, &vv_str)
}

#[cfg(test)]
fn resolve_pinned_llc_with_env(
    cli_override: Option<&Path>,
    env_override: Option<&Path>,
) -> Result<PathBuf, String> {
    let target = NativeTarget::host().unwrap_or(NativeTarget::X86_64UnknownLinuxGnu);
    resolve_pinned_llc_with_env_for_target(cli_override, env_override, target)
}

fn resolve_pinned_llc_with_env_for_target(
    cli_override: Option<&Path>,
    env_override: Option<&Path>,
    target: NativeTarget,
) -> Result<PathBuf, String> {
    if let Some(explicit) = cli_override {
        return verify_llc_candidate_for_target(explicit, false, target)
            .map(|()| explicit.to_path_buf());
    }
    if let Some(from_env) = env_override {
        return verify_llc_candidate_for_target(from_env, false, target)
            .map(|()| from_env.to_path_buf());
    }

    // 1. Probe explicit LLVM 18 binary names on PATH and standard Unix locations.
    for raw in [
        "llc-18",
        "llc-18.exe",
        "/usr/bin/llc-18",
        "/usr/lib/llvm-18/bin/llc",
    ] {
        let cand = Path::new(raw);
        if verify_llc_candidate_for_target(cand, true, target).is_ok() {
            return Ok(cand.to_path_buf());
        }
    }

    // 2. Probe <rustc --print sysroot>/lib/rustlib/<host>/bin/llc[.exe] from the
    //    pinned Rust 1.80.0 llvm-tools-preview component before unversioned PATH llc.
    for sysroot_cand in probe_rustc_sysroot_llc_candidates() {
        if verify_llc_candidate_for_target(&sysroot_cand, true, target).is_ok() {
            return Ok(sysroot_cand);
        }
    }

    // 3. Fallback to unversioned llc on PATH, still enforcing LLVM major version 18.
    for raw in ["llc", "llc.exe"] {
        let cand = Path::new(raw);
        if verify_llc_candidate_for_target(cand, true, target).is_ok() {
            return Ok(cand.to_path_buf());
        }
    }

    Err(
        "pinned LLVM 18 static compiler (llc-18) not found; install llvm-18 / rustup llvm-tools-preview or specify --llc <path> / BOWFIN_LLC"
            .to_owned(),
    )
}

// Validate an llc --version banner string for authenticity, target backend
// registration (thumb for Cortex-M4F, x86-64 for Linux/Windows x86_64),
// non-Clang identity, and optional pinned LLVM 18 major version.
fn verify_llc_version_banner_for_target(
    cand: &Path,
    text: &str,
    require_llvm_18: bool,
    target: NativeTarget,
) -> Result<(), String> {
    let lower = text.to_ascii_lowercase();
    if lower.contains("clang version") {
        return Err(format!(
            "llc candidate '{}' is a Clang frontend; Stage N2B-2 Direct LLVM forbids Clang",
            cand.display()
        ));
    }
    if !text.contains("LLVM version") || !text.contains("Registered Targets:") {
        return Err(format!(
            "llc candidate '{}' did not report an authentic LLVM llc --version banner",
            cand.display()
        ));
    }
    let required_backend = match target {
        NativeTarget::X86_64UnknownLinuxGnu | NativeTarget::X86_64PcWindowsGnu => "x86-64",
        NativeTarget::Thumbv7emNoneEabihf => "thumb",
    };
    if !text.contains(required_backend) {
        return Err(format!(
            "llc candidate '{}' does not list {} in Registered Targets for target {}",
            cand.display(),
            required_backend,
            target.triple()
        ));
    }
    if require_llvm_18 && !text.contains("LLVM version 18.") {
        return Err(format!(
            "llc candidate '{}' is not pinned LLVM 18",
            cand.display()
        ));
    }
    Ok(())
}

#[cfg(test)]
fn verify_llc_candidate(cand: &Path, require_llvm_18: bool) -> Result<(), String> {
    let target = NativeTarget::host().unwrap_or(NativeTarget::X86_64UnknownLinuxGnu);
    verify_llc_candidate_for_target(cand, require_llvm_18, target)
}

fn verify_llc_candidate_for_target(
    cand: &Path,
    require_llvm_18: bool,
    target: NativeTarget,
) -> Result<(), String> {
    let out = output_retrying_etxtbsy(Command::new(cand).arg("--version").stdin(Stdio::null()))
        .map_err(|e| format!("unable to execute llc candidate '{}': {e}", cand.display()))?;
    if !out.status.success() {
        return Err(format!(
            "llc candidate '{}' exited with non-zero status on --version",
            cand.display()
        ));
    }
    let text = format!(
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    verify_llc_version_banner_for_target(cand, &text, require_llvm_18, target)
}

// Resolve an authentic GNU gcc compiler and linker for the running host target.
#[cfg(test)]
pub(super) fn resolve_authentic_gcc(cli_override: Option<&Path>) -> Result<PathBuf, String> {
    let target = NativeTarget::host().unwrap_or(NativeTarget::X86_64UnknownLinuxGnu);
    resolve_authentic_gcc_for_target(cli_override, target)
}

// Resolve an authentic GNU gcc compiler and linker validated against target
// (rejecting cc/cc.exe inference, Clang wrappers, and mismatched target triples).
pub(super) fn resolve_authentic_gcc_for_target(
    cli_override: Option<&Path>,
    target: NativeTarget,
) -> Result<PathBuf, String> {
    let env_override = env::var_os("BOWFIN_GCC").filter(|v| !v.is_empty());
    resolve_authentic_gcc_with_env_for_target(
        cli_override,
        env_override.as_deref().map(Path::new),
        target,
    )
}

#[cfg(test)]
fn resolve_authentic_gcc_with_env(
    cli_override: Option<&Path>,
    env_override: Option<&Path>,
) -> Result<PathBuf, String> {
    let target = NativeTarget::host().unwrap_or(NativeTarget::X86_64UnknownLinuxGnu);
    resolve_authentic_gcc_with_env_for_target(cli_override, env_override, target)
}

fn resolve_authentic_gcc_with_env_for_target(
    cli_override: Option<&Path>,
    env_override: Option<&Path>,
    target: NativeTarget,
) -> Result<PathBuf, String> {
    if let Some(explicit) = cli_override {
        return verify_gcc_candidate_for_target(explicit, target).map(|()| explicit.to_path_buf());
    }
    if let Some(from_env) = env_override {
        return verify_gcc_candidate_for_target(from_env, target).map(|()| from_env.to_path_buf());
    }

    let candidates: &[&str] = match target {
        NativeTarget::X86_64UnknownLinuxGnu => &[
            "gcc",
            "/usr/bin/gcc",
            "gcc-14",
            "/usr/bin/gcc-14",
            "gcc-13",
            "/usr/bin/gcc-13",
            "gcc-12",
            "/usr/bin/gcc-12",
        ],
        NativeTarget::X86_64PcWindowsGnu => &[
            "gcc.exe",
            "gcc",
            r"C:\msys64\ucrt64\bin\gcc.exe",
            r"C:\msys64\mingw64\bin\gcc.exe",
            r"C:\mingw64\bin\gcc.exe",
        ],
        NativeTarget::Thumbv7emNoneEabihf => &[
            "arm-none-eabi-gcc",
            "arm-none-eabi-gcc.exe",
            "/usr/bin/arm-none-eabi-gcc",
            "/usr/local/bin/arm-none-eabi-gcc",
        ],
    };

    for &raw in candidates {
        let cand = Path::new(raw);
        if verify_gcc_candidate_for_target(cand, target).is_ok() {
            return Ok(cand.to_path_buf());
        }
    }

    let install_hint = match target {
        NativeTarget::Thumbv7emNoneEabihf => "install gcc-arm-none-eabi",
        NativeTarget::X86_64PcWindowsGnu => "install MinGW-w64 gcc",
        NativeTarget::X86_64UnknownLinuxGnu => "install GNU gcc",
    };
    Err(format!(
        "authentic GNU gcc (non-Clang) for target {} not found; {} or specify --gcc <path> / BOWFIN_GCC",
        target.triple(),
        install_hint
    ))
}

// Check whether a candidate path uses the generic cc or cc.exe alias name
// (matched case-insensitively across Unix and Windows filesystems).
fn is_generic_cc_alias_filename(cand: &Path) -> bool {
    let Some(name) = cand.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    name.eq_ignore_ascii_case("cc") || name.eq_ignore_ascii_case("cc.exe")
}

// Check whether a #define <macro_name> line appears in gcc -dM -E output with
// an exact identifier boundary (preventing prefix matches on longer macro names).
fn has_defined_c_macro(macros: &str, macro_name: &str) -> bool {
    for line in macros.lines() {
        let trimmed = line.trim_start();
        let Some(rest) = trimmed.strip_prefix("#define") else {
            continue;
        };
        let rest = rest.trim_start();
        if let Some(after) = rest.strip_prefix(macro_name) {
            if after.is_empty()
                || after.starts_with(' ')
                || after.starts_with('\t')
                || after.starts_with('(')
            {
                return true;
            }
        }
    }
    false
}

// Validate gcc -v banner text and -x c -E -dM - predefined macros for authentic
// non-Clang GNU GCC targeting the requested closed NativeTarget.
fn verify_gcc_banners_and_macros(
    cand: &Path,
    v_text: &str,
    macros: &str,
    target: NativeTarget,
) -> Result<(), String> {
    let v_lower = v_text.to_ascii_lowercase();
    if !v_lower.contains("gcc version")
        || v_lower.contains("clang version")
        || v_lower.contains("apple llvm")
    {
        return Err(format!(
            "gcc candidate '{}' is not authentic GNU gcc (Clang/cc substitution is forbidden)",
            cand.display()
        ));
    }

    if !has_defined_c_macro(macros, "__GNUC__") || has_defined_c_macro(macros, "__clang__") {
        return Err(format!(
            "gcc candidate '{}' defines __clang__ or lacks __GNUC__",
            cand.display()
        ));
    }

    match target {
        NativeTarget::X86_64UnknownLinuxGnu => {
            if !has_defined_c_macro(macros, "__x86_64__") {
                return Err(format!(
                    "gcc candidate '{}' does not target 64-bit x86_64 (missing __x86_64__ macro)",
                    cand.display()
                ));
            }
            if !has_defined_c_macro(macros, "__linux__") {
                return Err(format!(
                    "gcc candidate '{}' does not target x86_64-unknown-linux-gnu (missing __linux__ macro)",
                    cand.display()
                ));
            }
        }
        NativeTarget::X86_64PcWindowsGnu => {
            if !has_defined_c_macro(macros, "__x86_64__") {
                return Err(format!(
                    "gcc candidate '{}' does not target 64-bit x86_64 (missing __x86_64__ macro)",
                    cand.display()
                ));
            }
            if !has_defined_c_macro(macros, "__MINGW64__") {
                return Err(format!(
                    "gcc candidate '{}' does not target x86_64-pc-windows-gnu (missing __MINGW64__ macro)",
                    cand.display()
                ));
            }
        }
        NativeTarget::Thumbv7emNoneEabihf => {
            if has_defined_c_macro(macros, "__linux__") || has_defined_c_macro(macros, "_WIN32") {
                return Err(format!(
                    "gcc candidate '{}' targets a hosted OS rather than freestanding thumbv7em-none-eabihf",
                    cand.display()
                ));
            }
            if !has_defined_c_macro(macros, "__ARM_ARCH_7EM__") {
                return Err(format!(
                    "gcc candidate '{}' does not target ARMv7E-M Cortex-M4 (missing __ARM_ARCH_7EM__ macro)",
                    cand.display()
                ));
            }
            if !has_defined_c_macro(macros, "__thumb2__") {
                return Err(format!(
                    "gcc candidate '{}' does not emit Thumb-2 instructions (missing __thumb2__ macro)",
                    cand.display()
                ));
            }
            if !has_defined_c_macro(macros, "__ARM_PCS_VFP") {
                return Err(format!(
                    "gcc candidate '{}' does not use the hard-float VFP ABI (missing __ARM_PCS_VFP macro)",
                    cand.display()
                ));
            }
        }
    }
    Ok(())
}

fn verify_gcc_candidate_for_target(cand: &Path, target: NativeTarget) -> Result<(), String> {
    if is_generic_cc_alias_filename(cand) {
        return Err(format!(
            "gcc candidate '{}' uses generic cc alias; Stage N2B-2 requires authentic GNU gcc",
            cand.display()
        ));
    }

    let v_out = output_retrying_etxtbsy(Command::new(cand).arg("-v").stdin(Stdio::null()))
        .map_err(|e| format!("unable to execute gcc candidate '{}': {e}", cand.display()))?;
    if !v_out.status.success() {
        return Err(format!(
            "gcc candidate '{}' exited with non-zero status on -v",
            cand.display()
        ));
    }
    let v_text = format!(
        "{}\n{}",
        String::from_utf8_lossy(&v_out.stdout),
        String::from_utf8_lossy(&v_out.stderr)
    );

    let mut dm_cmd = Command::new(cand);
    if target == NativeTarget::Thumbv7emNoneEabihf {
        // Multilib arm-none-eabi-gcc defaults to armv4t soft-float unless the
        // Cortex-M4F target flags are supplied to the preprocessor probe.
        dm_cmd.args([
            "-mthumb",
            "-mcpu=cortex-m4",
            "-mfloat-abi=hard",
            "-mfpu=fpv4-sp-d16",
        ]);
    }
    let dm_out = output_retrying_etxtbsy(
        dm_cmd
            .args(["-x", "c", "-E", "-dM", "-"])
            .stdin(Stdio::null()),
    )
    .map_err(|e| {
        format!(
            "unable to probe predefined macros on gcc candidate '{}': {e}",
            cand.display()
        )
    })?;
    if !dm_out.status.success() {
        return Err(format!(
            "gcc candidate '{}' failed predefined C macro probe",
            cand.display()
        ));
    }
    let macros = String::from_utf8_lossy(&dm_out.stdout);
    verify_gcc_banners_and_macros(cand, &v_text, &macros, target)
}

#[cfg(test)]
mod tests;
