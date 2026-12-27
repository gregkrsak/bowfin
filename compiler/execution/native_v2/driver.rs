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

use super::abi::{NativeTarget, ObjectFormat};
use super::admit::{NativeAdmitError, NativeRejectionReport, RejectionReason};
use super::pe_audit::{
    audit_coff_object_bytes, audit_pe_coff_dll_bytes, audit_pe_coff_executable_bytes,
};
use super::{
    prepare_named_native_module_v2_for_target, NativePrepareErrorV2, PreparedNativeModuleV2,
    BOWFIN_RT_V2_C, BOWFIN_RT_V2_H,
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

    /// Consume the admitted session and materialize the requested artifact.
    pub fn finish(self, request: &NativeBuildRequest) -> Result<(), NativeBuildError> {
        match request.mode {
            NativeOutputMode::EmitLlvmIr => {
                let ir = self
                    .prepared
                    .emit_llvm_ir()
                    .map_err(|e| NativeBuildError::Internal(e.to_string()))?;
                write_file_atomically(&request.output_path, ir.as_bytes(), false)
            }
            NativeOutputMode::EmitC17 => {
                let c_src = self
                    .prepared
                    .emit_c17()
                    .map_err(|e| NativeBuildError::Internal(e.to_string()))?;
                write_file_atomically(&request.output_path, c_src.as_bytes(), false)
            }
            NativeOutputMode::Executable(backend) => {
                compile_native_executable(&self.prepared, backend, request)
            }
            NativeOutputMode::SharedObject(backend) => compile_prepared_shared_object(
                &self.prepared,
                backend,
                &request.output_path,
                request.llc_override.as_deref(),
                request.gcc_override.as_deref(),
            ),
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
// Audit a compiled module object in memory before invoking the linker when
// targeting Windows PE-COFF, ensuring COFF W^X section permissions and the
// strict bowfin_rt_v2_* / ___chkstk_ms undefined external symbol allowlist
// hold on production builds before any executable link step runs.
fn audit_compiled_module_object(
    object_format: ObjectFormat,
    module_obj: &Path,
) -> Result<(), NativeBuildError> {
    if object_format == ObjectFormat::PeCoff {
        let obj_bytes = fs::read(module_obj).map_err(|e| {
            NativeBuildError::Toolchain(format!(
                "failed to read compiled PE-COFF module object: {e}"
            ))
        })?;
        audit_coff_object_bytes(&obj_bytes, "bowfin_module_v2.o").map_err(|reason| {
            NativeBuildError::Toolchain(format!("PE-COFF object verification failed ({reason})"))
        })?;
    }
    Ok(())
}

// Audit linked executable bytes against PE32+ exploit-mitigation, W^X,
// console-subsystem, delay-import, and OS-only DLL import invariants when
// targeting Windows PE-COFF, writing output_path atomically only on success so
// non-compliant binaries never materialize at the requested destination.
fn audit_and_write_linked_executable(
    object_format: ObjectFormat,
    exe_bytes: &[u8],
    output_path: &Path,
) -> Result<(), NativeBuildError> {
    if object_format == ObjectFormat::PeCoff {
        audit_pe_coff_executable_bytes(exe_bytes, "linked Windows executable").map_err(
            |reason| {
                NativeBuildError::Toolchain(format!(
                    "PE-COFF executable hardening verification failed ({reason})"
                ))
            },
        )?;
    }
    write_file_atomically(output_path, exe_bytes, true)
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
    if object_format == ObjectFormat::PeCoff {
        audit_pe_coff_dll_bytes(so_bytes, "linked Windows shared library").map_err(|reason| {
            NativeBuildError::Toolchain(format!(
                "PE-COFF shared-library hardening verification failed ({reason})"
            ))
        })?;
    }
    write_file_atomically(output_path, so_bytes, true)
}

// Compile, link, audit, and atomically materialize a standalone native
// executable for the current host platform, delegating to
// compile_native_executable_with_host with NativeTarget::host().
fn compile_native_executable(
    prepared: &PreparedNativeModuleV2<'_>,
    backend: NativeBackend,
    request: &NativeBuildRequest,
) -> Result<(), NativeBuildError> {
    compile_native_executable_with_host(prepared, backend, request, NativeTarget::host())
}

// Compile and link a standalone native executable against an explicit
// host_target descriptor so cross-platform regression tests can exercise the
// production PE-COFF object and PE32+ executable hardening gates directly.
fn compile_native_executable_with_host(
    prepared: &PreparedNativeModuleV2<'_>,
    backend: NativeBackend,
    request: &NativeBuildRequest,
    host_target: Option<NativeTarget>,
) -> Result<(), NativeBuildError> {
    let target = prepared.target();
    if host_target != Some(target) {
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
            let llc = resolve_pinned_llc(request.llc_override.as_deref())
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

            compile_c17_object_for_format(
                &gcc,
                target.object_format(),
                &scratch.dir,
                &c_path,
                &module_obj,
                &[],
                "Restricted C17 module",
            )?;
        }
    }

    audit_compiled_module_object(target.object_format(), &module_obj)?;

    compile_c17_object_for_format(
        &gcc,
        target.object_format(),
        &scratch.dir,
        &rt_c,
        &rt_obj,
        &[],
        "bowfin_rt_v2 host runtime adapter",
    )?;

    let staged_exe = scratch
        .dir
        .join(format!("bowfin_native_exe{}", target.executable_suffix()));
    let link_flags: &[&str] = match target.object_format() {
        ObjectFormat::Elf => &["-m64", "-pie", "-Wl,-z,relro,-z,now,-z,noexecstack"],
        ObjectFormat::PeCoff => &[
            "-m64",
            "-static",
            "-Wl,--nxcompat,--dynamicbase,--high-entropy-va",
        ],
    };
    run_checked_tool(
        Command::new(&gcc)
            .args(link_flags)
            .arg(&module_obj)
            .arg(&rt_obj)
            .arg("-o")
            .arg(&staged_exe),
        "hardened native executable link",
    )?;

    let exe_bytes = fs::read(&staged_exe).map_err(|e| {
        NativeBuildError::Toolchain(format!("failed to read linked native executable: {e}"))
    })?;
    audit_and_write_linked_executable(target.object_format(), &exe_bytes, &request.output_path)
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
    let target = prepared.target();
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
    let rt_obj = scratch.dir.join("bowfin_rt_v2.o");
    fs::write(&rt_h, BOWFIN_RT_V2_H)
        .map_err(|e| NativeBuildError::Toolchain(format!("failed to stage bowfin_rt_v2.h: {e}")))?;
    fs::write(&rt_c, BOWFIN_RT_V2_C)
        .map_err(|e| NativeBuildError::Toolchain(format!("failed to stage bowfin_rt_v2.c: {e}")))?;

    let module_obj = scratch.dir.join("bowfin_module_v2.o");
    match backend {
        NativeBackend::Llvm => {
            let llc = resolve_pinned_llc(llc_override).map_err(NativeBuildError::Toolchain)?;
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

            compile_c17_object_for_format(
                &gcc,
                target.object_format(),
                &scratch.dir,
                &c_path,
                &module_obj,
                &[],
                "Restricted C17 shared-object module",
            )?;
        }
    }

    audit_compiled_module_object(target.object_format(), &module_obj)?;

    compile_c17_object_for_format(
        &gcc,
        target.object_format(),
        &scratch.dir,
        &rt_c,
        &rt_obj,
        &["-DBOWFIN_RT_V2_SHARED_OBJECT", "-DBOWFIN_RT_V2_NO_MAIN"],
        "bowfin_rt_v2 shared-object runtime adapter",
    )?;

    let staged_so = scratch.dir.join(format!(
        "{}bowfin_module_v2{}",
        target.shared_library_prefix(),
        target.shared_library_suffix()
    ));
    let link_flags: &[&str] = match target.object_format() {
        ObjectFormat::Elf => &[
            "-m64",
            "-shared",
            "-fPIC",
            "-Wl,-Bsymbolic,-z,relro,-z,now,-z,noexecstack",
        ],
        ObjectFormat::PeCoff => &[
            "-m64",
            "-shared",
            "-static",
            "-Wl,--nxcompat,--dynamicbase,--high-entropy-va",
        ],
    };
    run_checked_tool(
        Command::new(&gcc)
            .args(link_flags)
            .arg(&module_obj)
            .arg(&rt_obj)
            .arg("-o")
            .arg(&staged_so),
        "hardened native shared-object link",
    )?;

    let so_bytes = fs::read(&staged_so).map_err(|e| {
        NativeBuildError::Toolchain(format!("failed to read linked native shared object: {e}"))
    })?;
    audit_and_write_linked_shared_object(target.object_format(), &so_bytes, output_path)
}

// Compile a C17 translation unit with authentic GNU gcc, including -fPIC on
// ELF targets and omitting -fPIC on 64-bit Windows PE-COFF targets where x64
// code is inherently RIP-relative and -fPIC triggers MinGW warnings under -Werror.
fn compile_c17_object_for_format(
    gcc: &Path,
    object_format: ObjectFormat,
    include_dir: &Path,
    src_path: &Path,
    obj_path: &Path,
    extra_args: &[&str],
    unit_label: &str,
) -> Result<(), NativeBuildError> {
    let mut cmd = Command::new(gcc);
    cmd.args(["-std=c17", "-O0", "-m64"]);
    if object_format == ObjectFormat::Elf {
        cmd.arg("-fPIC");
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

fn write_file_atomically(
    output_path: &Path,
    bytes: &[u8],
    executable: bool,
) -> Result<(), NativeBuildError> {
    write_file_atomically_with_seq(output_path, bytes, executable, &DRIVER_SEQ)
}

fn write_file_atomically_with_seq(
    output_path: &Path,
    bytes: &[u8],
    #[cfg_attr(not(unix), allow(unused_variables))] executable: bool,
    seq_counter: &AtomicU64,
) -> Result<(), NativeBuildError> {
    if output_path.as_os_str().is_empty() {
        return Err(NativeBuildError::Toolchain("empty output path".to_owned()));
    }
    let parent = match output_path.parent() {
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
                    "failed to write output artifact '{}': {err}",
                    output_path.display()
                )));
            }
        }
    }
    let Some((staging, mut file)) = opened else {
        return Err(NativeBuildError::Toolchain(format!(
            "failed to write output artifact '{}': exhausted exclusive staging attempts",
            output_path.display()
        )));
    };

    let write_res = (|| -> Result<(), std::io::Error> {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        #[cfg(unix)]
        if executable {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&staging, fs::Permissions::from_mode(0o755))?;
        }
        fs::rename(&staging, output_path)?;
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = fs::remove_file(&staging);
        return Err(NativeBuildError::Toolchain(format!(
            "failed to write output artifact '{}': {err}",
            output_path.display()
        )));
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
pub(super) fn resolve_pinned_llc(cli_override: Option<&Path>) -> Result<PathBuf, String> {
    let env_override = env::var_os("BOWFIN_LLC").filter(|v| !v.is_empty());
    resolve_pinned_llc_with_env(cli_override, env_override.as_deref().map(Path::new))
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

fn resolve_pinned_llc_with_env(
    cli_override: Option<&Path>,
    env_override: Option<&Path>,
) -> Result<PathBuf, String> {
    if let Some(explicit) = cli_override {
        return verify_llc_candidate(explicit, false).map(|()| explicit.to_path_buf());
    }
    if let Some(from_env) = env_override {
        return verify_llc_candidate(from_env, false).map(|()| from_env.to_path_buf());
    }

    // 1. Probe explicit LLVM 18 binary names on PATH and standard Unix locations.
    for raw in [
        "llc-18",
        "llc-18.exe",
        "/usr/bin/llc-18",
        "/usr/lib/llvm-18/bin/llc",
    ] {
        let cand = Path::new(raw);
        if verify_llc_candidate(cand, true).is_ok() {
            return Ok(cand.to_path_buf());
        }
    }

    // 2. Probe <rustc --print sysroot>/lib/rustlib/<host>/bin/llc[.exe] from the
    //    pinned Rust 1.80.0 llvm-tools-preview component before unversioned PATH llc.
    for sysroot_cand in probe_rustc_sysroot_llc_candidates() {
        if verify_llc_candidate(&sysroot_cand, true).is_ok() {
            return Ok(sysroot_cand);
        }
    }

    // 3. Fallback to unversioned llc on PATH, still enforcing LLVM major version 18.
    for raw in ["llc", "llc.exe"] {
        let cand = Path::new(raw);
        if verify_llc_candidate(cand, true).is_ok() {
            return Ok(cand.to_path_buf());
        }
    }

    Err(
        "pinned LLVM 18 static compiler (llc-18) not found; install llvm-18 / rustup llvm-tools-preview or specify --llc <path> / BOWFIN_LLC"
            .to_owned(),
    )
}

// Validate an llc --version banner string for authenticity, x86-64 target
// registration, non-Clang identity, and optional pinned LLVM 18 major version.
fn verify_llc_version_banner(cand: &Path, text: &str, require_llvm_18: bool) -> Result<(), String> {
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
    if !text.contains("x86-64") {
        return Err(format!(
            "llc candidate '{}' does not list x86-64 in Registered Targets",
            cand.display()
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

fn verify_llc_candidate(cand: &Path, require_llvm_18: bool) -> Result<(), String> {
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
    verify_llc_version_banner(cand, &text, require_llvm_18)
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
    };

    for &raw in candidates {
        let cand = Path::new(raw);
        if verify_gcc_candidate_for_target(cand, target).is_ok() {
            return Ok(cand.to_path_buf());
        }
    }

    Err(format!(
        "authentic GNU gcc (non-Clang) for target {} not found; install gcc / MinGW-w64 or specify --gcc <path> / BOWFIN_GCC",
        target.triple()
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

    if !has_defined_c_macro(macros, "__x86_64__") {
        return Err(format!(
            "gcc candidate '{}' does not target 64-bit x86_64 (missing __x86_64__ macro)",
            cand.display()
        ));
    }

    match target {
        NativeTarget::X86_64UnknownLinuxGnu => {
            if !has_defined_c_macro(macros, "__linux__") {
                return Err(format!(
                    "gcc candidate '{}' does not target x86_64-unknown-linux-gnu (missing __linux__ macro)",
                    cand.display()
                ));
            }
        }
        NativeTarget::X86_64PcWindowsGnu => {
            if !has_defined_c_macro(macros, "__MINGW64__") {
                return Err(format!(
                    "gcc candidate '{}' does not target x86_64-pc-windows-gnu (missing __MINGW64__ macro)",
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

    let dm_out = output_retrying_etxtbsy(
        Command::new(cand)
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
mod tests {
    use std::fs;
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    use crate::execution::{prepare_execution, AdmissionLimits};

    use super::{
        admit_native_build, resolve_authentic_gcc_with_env, resolve_pinned_llc_with_env,
        NativeBackend, NativeBuildError, NativeBuildRequest, NativeOutputMode, ScratchWorkspace,
    };

    #[test]
    fn tool_free_emit_llvm_and_emit_c_succeed_even_with_broken_toolchain_overrides() {
        let source = include_str!("../../../examples/ordinary_run.bow");
        let exec = prepare_execution(source, AdmissionLimits::default()).expect("prepare");
        let scratch = ScratchWorkspace::new("tool-free-emit").expect("scratch");

        let nonexistent_llc = scratch.dir.join("missing-llc-18");
        let nonexistent_gcc = scratch.dir.join("missing-gcc");
        let out_ll = scratch.dir.join("ordinary_demo.ll");
        let out_c = scratch.dir.join("ordinary_demo.c");

        let session_ll = admit_native_build(&exec, "demo").expect("admit llvm");
        assert_eq!(session_ll.root_function_name(), "demo");
        session_ll
            .finish(&NativeBuildRequest {
                mode: NativeOutputMode::EmitLlvmIr,
                output_path: out_ll.clone(),
                llc_override: Some(nonexistent_llc.clone()),
                gcc_override: Some(nonexistent_gcc.clone()),
            })
            .expect("tool-free --emit-llvm must never probe llc or gcc");

        let ll_text = fs::read_to_string(&out_ll).expect("read .ll");
        assert!(ll_text.contains("target triple = \"x86_64-unknown-linux-gnu\""));
        assert!(ll_text.contains(".note.GNU-stack"));

        let session_c = admit_native_build(&exec, "demo").expect("admit c17");
        session_c
            .finish(&NativeBuildRequest {
                mode: NativeOutputMode::EmitC17,
                output_path: out_c.clone(),
                llc_override: Some(nonexistent_llc),
                gcc_override: Some(nonexistent_gcc),
            })
            .expect("tool-free --emit-c must never probe llc or gcc");

        let c_text = fs::read_to_string(&out_c).expect("read .c");
        assert!(
            !c_text.contains('`'),
            "emitted C17 must contain zero backticks"
        );
        for section in [
            "Section 1: Runtime Include & 128-Bit Integer Typedefs",
            "Section 2: Nominal Record Struct Definitions",
            "Section 3: Function ABI Structs & BowfinAbiV2 Prototypes",
            "Section 4: Function Definitions",
            "Section 5: Root Invocation Thunk & Static Rodata Metadata Tables",
        ] {
            assert!(
                c_text.contains(section),
                "emitted C17 missing 5-section banner `{section}`"
            );
        }
    }

    #[test]
    fn toolchain_probes_reject_clang_cc_non_18_llc_and_missing_overrides() {
        let scratch = ScratchWorkspace::new("probe-guards").expect("scratch");

        // Generic cc and cc.exe filenames must be rejected case-insensitively on all platforms.
        for alias in ["cc", "CC", "cc.exe", "CC.EXE", "Cc.Exe"] {
            let alias_path = scratch.dir.join(alias);
            let err = resolve_authentic_gcc_with_env(Some(&alias_path), None)
                .expect_err("reject generic cc/cc.exe alias");
            assert!(err.contains("generic cc alias"), "{err}");
            assert!(!err.as_bytes().contains(&0x60));
        }

        // Missing explicit overrides fail closed on all platforms without falling back to PATH.
        let missing = scratch.dir.join("does-not-exist");
        assert!(resolve_pinned_llc_with_env(None, Some(&missing)).is_err());
        assert!(resolve_authentic_gcc_with_env(None, Some(&missing)).is_err());

        #[cfg(unix)]
        {
            let write_script = |name: &str, body: &str| {
                let p = scratch.dir.join(name);
                fs::write(&p, body).expect("write fake tool script");
                fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).expect("chmod +x");
                p
            };

            // 1. Fake Clang pretending to be llc or gcc must be rejected.
            let fake_clang = write_script(
            "fake-clang",
            "#!/bin/sh\nif [ \"$1\" = \"--version\" ] || [ \"$1\" = \"-v\" ]; then\n  echo 'Debian clang version 18.1.8'\n  echo 'Registered Targets: x86-64'\n  exit 0\nfi\necho '#define __clang__ 1'\necho '#define __GNUC__ 4'\n",
        );
            let llc_clang_err = resolve_pinned_llc_with_env(Some(&fake_clang), None)
                .expect_err("reject clang as llc");
            assert!(llc_clang_err.contains("Clang frontend"));
            let gcc_clang_err = resolve_authentic_gcc_with_env(Some(&fake_clang), None)
                .expect_err("reject clang as gcc");
            assert!(gcc_clang_err.contains("not authentic GNU gcc"));

            // 2. Fake wrapper hiding clang in -v but defining __clang__ in -dM -E must be rejected.
            let sneaky_clang = write_script(
            "sneaky-gcc",
            "#!/bin/sh\nif [ \"$1\" = \"-v\" ]; then\n  echo 'gcc version 12.2.0'\n  exit 0\nfi\necho '#define __GNUC__ 12'\necho '#define __clang__ 1'\n",
        );
            let sneaky_err = resolve_authentic_gcc_with_env(Some(&sneaky_clang), None)
                .expect_err("reject sneaky __clang__ wrapper");
            assert!(sneaky_err.contains("__clang__"));

            // 3. Generic cc and cc.exe filenames must be rejected case-insensitively even as overrides.
            let cc_alias = write_script(
            "cc",
            "#!/bin/sh\nif [ \"$1\" = \"-v\" ]; then echo 'gcc version 12.2.0'; exit 0; fi\necho '#define __GNUC__ 12'\n",
        );
            let cc_err =
                resolve_authentic_gcc_with_env(Some(&cc_alias), None).expect_err("reject cc alias");
            assert!(cc_err.contains("generic cc alias"));

            // 4. Mock LLVM 16 llc is rejected under default LLVM 18 requirement,
            //    but accepted when explicitly supplied via --llc or BOWFIN_LLC.
            let fake_llc_16 = write_script(
            "fake-llc-16",
            "#!/bin/sh\necho 'Debian LLVM version 16.0.6'\necho '  Registered Targets:'\necho '    x86-64 - 64-bit X86'\n",
        );
            assert!(super::verify_llc_candidate(&fake_llc_16, true).is_err());
            assert!(resolve_pinned_llc_with_env(Some(&fake_llc_16), None).is_ok());
            assert!(resolve_pinned_llc_with_env(None, Some(&fake_llc_16)).is_ok());

            // 5. Missing explicit override fails closed without falling back to system binaries.
            let missing = scratch.dir.join("does-not-exist");
            assert!(resolve_pinned_llc_with_env(None, Some(&missing)).is_err());
            assert!(resolve_authentic_gcc_with_env(None, Some(&missing)).is_err());

            // 6. Executable build with invalid override returns NativeBuildError::Toolchain.
            let source = include_str!("../../../examples/ordinary_run.bow");
            let exec = prepare_execution(source, AdmissionLimits::default()).expect("prepare");
            let session = admit_native_build(&exec, "demo").expect("admit");
            let err = session
                .finish(&NativeBuildRequest {
                    mode: NativeOutputMode::Executable(NativeBackend::Llvm),
                    output_path: scratch.dir.join("never_created"),
                    llc_override: Some(fake_clang),
                    gcc_override: None,
                })
                .expect_err("must reject clang override in executable build");
            assert!(matches!(err, NativeBuildError::Toolchain(_)));
        }
    }

    #[test]
    fn rejection_summary_identifies_stage_n2b_and_function_coordinates() {
        // Stage N2B-2a admits explicit_effects.bow and sensor-demo programs while
        // populating Stage N2B guidance and function-scoped site summaries when
        // trusted profile metadata or ABI value ceilings are violated.
        let effects_source = include_str!("../../../examples/explicit_effects.bow");
        let effects_exec =
            prepare_execution(effects_source, AdmissionLimits::default()).expect("prepare effects");
        assert!(admit_native_build(&effects_exec, "demo").is_ok());

        let sensor_source = include_str!("../../../examples/trusted_sensor.bow");
        let sel = crate::trusted::Selection::sensor_demo(
            crate::trusted::Scenario::Sample,
            crate::trusted::Grants::ALL,
            &["sample"],
        )
        .expect("Selection::sensor_demo");
        let sensor_exec = crate::execution::prepare_execution_with_profile(
            sensor_source,
            AdmissionLimits::default(),
            &sel,
        )
        .expect("prepare trusted_sensor");
        assert!(admit_native_build(&sensor_exec, "sample").is_ok());

        // Synthetic unapproved resource fixture passes Contract::extract and
        // produces fail-closed Stage N2B resource rejections with coordinates.
        let unapproved_exec = crate::execution::prepare_synthetic(
            crate::hir::resources::fixture_with("fn sample(){let a=acquire();}"),
            AdmissionLimits::default(),
        )
        .expect("prepare synthetic resource fixture");
        let Err(NativeBuildError::Rejected(diag)) = admit_native_build(&unapproved_exec, "sample")
        else {
            panic!("unapproved resource fixture must reject in Stage N2B-2a");
        };
        assert!(diag.involves_stage_n2b);
        assert!(!diag.truncated);
        let rendered_rejection = NativeBuildError::Rejected(diag.clone()).to_string();
        assert!(
            rendered_rejection.starts_with("Stage N2B-2 native admission rejected at "),
            "unexpected driver rejection display: {rendered_rejection}"
        );
        assert!(!rendered_rejection.contains("Stage N2B-2a"));
        assert!(!diag.sites.is_empty());
        assert!(diag
            .sites
            .iter()
            .any(|s| s.function_name.as_deref() == Some("sample")));

        // An oversized 4344-byte nested Result in the call closure fails closed
        // with function coordinates and involves_stage_n2b == false.
        let l1 = "Result<success: Row16, failure: Row16>";
        let l2 = format!("Result<success: {l1}, failure: {l1}>");
        let l3 = format!("Result<success: {l2}, failure: {l2}>");
        let l4 = format!("Result<success: {l3}, failure: {l3}>");
        let l5 = format!("Result<success: {l4}, failure: {l4}>");
        let oversized_src = format!(
            "// Oversized 4344-byte Result fixture exceeding 4096 bytes.\n             type Small = range 0..10;\n             record Row16 {{ f0: Small, f1: Small, f2: Small, f3: Small, f4: Small, f5: Small, f6: Small, f7: Small, f8: Small, f9: Small, f10: Small, f11: Small, f12: Small, f13: Small, f14: Small, f15: Small }}\n             fn mk() -> Row16 {{ return Row16 {{ f0: 1, f1: 1, f2: 1, f3: 1, f4: 1, f5: 1, f6: 1, f7: 1, f8: 1, f9: 1, f10: 1, f11: 1, f12: 1, f13: 1, f14: 1, f15: 1 }}; }}\n             fn drop_l1(x: {l1}) -> bool {{ match x {{ Ok(a) => {{ return a.f0 == 1; }} Error(b) => {{ return b.f0 == 1; }} }} }}\n             fn drop_l2(x: {l2}) -> bool {{ match x {{ Ok(a) => {{ return drop_l1(a); }} Error(b) => {{ return drop_l1(b); }} }} }}\n             fn drop_l3(x: {l3}) -> bool {{ match x {{ Ok(a) => {{ return drop_l2(a); }} Error(b) => {{ return drop_l2(b); }} }} }}\n             fn drop_l4(x: {l4}) -> bool {{ match x {{ Ok(a) => {{ return drop_l3(a); }} Error(b) => {{ return drop_l3(b); }} }} }}\n             fn wide() -> {l5} {{ return Ok(Ok(Ok(Ok(Ok(mk()))))); }}\n             fn demo() -> bool {{ if false {{ match wide() {{ Ok(a) => {{ return drop_l4(a); }} Error(b) => {{ return drop_l4(b); }} }} }} return true; }}\n"
        );
        let wide_limits = AdmissionLimits {
            tokens: 2048,
            frontend_work: 10_000_000_000_000_000,
            working_storage: 1_073_741_824,
            diagnostic_storage: 4_194_304,
            ..AdmissionLimits::default()
        };
        let oversized_exec =
            prepare_execution(&oversized_src, wide_limits).expect("prepare oversized");
        let Err(NativeBuildError::Rejected(abi_diag)) = admit_native_build(&oversized_exec, "demo")
        else {
            panic!("oversized Result must reject at BowfinAbiV2 ceiling");
        };
        assert!(!abi_diag.involves_stage_n2b);
        assert!(abi_diag
            .sites
            .iter()
            .any(|s| s.function_name.as_deref() == Some("wide")));
    }

    #[test]
    fn exclusive_scratch_workspace_and_atomic_staging_resist_preexisting_collisions() {
        use std::sync::atomic::{AtomicU64, Ordering};

        let outer = ScratchWorkspace::new("exclusive-outer").expect("outer scratch");
        #[cfg(unix)]
        {
            let outer_mode = fs::metadata(&outer.dir)
                .expect("outer meta")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(
                outer_mode, 0o700,
                "ScratchWorkspace must create mode 0o700 on Unix"
            );
        }

        let pid = std::process::id();

        // 1. Pre-populate sequence 0 (directory) and sequence 1 (file or symlink) so
        //    ScratchWorkspace::new_in must retry exclusively onto sequence 2.
        let ws_seq = AtomicU64::new(0);
        let pre_dir_0 = outer.dir.join(format!("bowfin-n2a-driver-retry-{pid}-0"));
        let pre_entry_1 = outer.dir.join(format!("bowfin-n2a-driver-retry-{pid}-1"));
        fs::create_dir(&pre_dir_0).expect("pre-create seq 0 dir");
        fs::write(pre_dir_0.join("keep.txt"), "untouched").expect("seed keep.txt");
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(outer.dir.join("dangling-target"), &pre_entry_1)
                .expect("pre-create seq 1 symlink");
        }
        #[cfg(not(unix))]
        {
            fs::write(&pre_entry_1, "occupied").expect("pre-create seq 1 file");
        }

        let inner =
            ScratchWorkspace::new_in(&outer.dir, "retry", &ws_seq).expect("exclusive retry");
        assert_eq!(
            inner.dir,
            outer.dir.join(format!("bowfin-n2a-driver-retry-{pid}-2"))
        );
        assert_eq!(ws_seq.load(Ordering::Relaxed), 3);
        #[cfg(unix)]
        {
            let inner_mode = fs::metadata(&inner.dir)
                .expect("inner meta")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(inner_mode, 0o700);
        }
        assert_eq!(
            fs::read_to_string(pre_dir_0.join("keep.txt")).expect("keep.txt intact"),
            "untouched"
        );

        // 2. Pre-populate `.bowfin-stage-{pid}-0.tmp` (file) and `.bowfin-stage-{pid}-1.tmp`
        //    (symlink on Unix) and verify `write_file_atomically_with_seq` skips both without
        //    clobbering or following symlinks.
        let stage_seq = AtomicU64::new(0);
        let pre_stage_0 = outer.dir.join(format!(".bowfin-stage-{pid}-0.tmp"));
        let pre_stage_1 = outer.dir.join(format!(".bowfin-stage-{pid}-1.tmp"));
        let victim = outer.dir.join("victim.txt");
        fs::write(&pre_stage_0, "do-not-truncate").expect("seed pre_stage_0");
        fs::write(&victim, "victim-intact").expect("seed victim");
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&victim, &pre_stage_1).expect("symlink pre_stage_1");
        }
        #[cfg(not(unix))]
        {
            fs::write(&pre_stage_1, "do-not-truncate-1").expect("seed pre_stage_1");
        }

        let final_out = outer.dir.join("emitted_output.bin");
        super::write_file_atomically_with_seq(&final_out, b"atomic-payload", true, &stage_seq)
            .expect("atomic write after skipping collisions");
        assert_eq!(stage_seq.load(Ordering::Relaxed), 3);
        assert_eq!(
            fs::read(&final_out).expect("read final_out"),
            b"atomic-payload"
        );
        assert_eq!(
            fs::read_to_string(&pre_stage_0).expect("pre_stage_0 intact"),
            "do-not-truncate"
        );
        assert_eq!(
            fs::read_to_string(&victim).expect("victim intact"),
            "victim-intact"
        );
        #[cfg(unix)]
        {
            let out_mode = fs::metadata(&final_out)
                .expect("out meta")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(out_mode, 0o755);
        }
    }

    #[test]
    fn tool_stderr_summary_caps_oversized_diagnostics_on_utf8_char_boundaries() {
        assert_eq!(super::summarize_tool_stderr(b""), "non-zero exit status");
        assert_eq!(
            super::summarize_tool_stderr(b"   \n  llc-18: error: invalid instruction  \nsecond"),
            "llc-18: error: invalid instruction"
        );

        // Place a 3-byte UTF-8 smart quote (`\u{2018}` = E2 80 98) straddling byte 256.
        let mut long_line = "a".repeat(super::MAX_TOOL_STDERR_DETAIL_BYTES - 1);
        long_line.push('\u{2018}');
        long_line.push_str(&"b".repeat(4096));
        let summary = super::summarize_tool_stderr(long_line.as_bytes());
        assert!(summary.ends_with("..."));
        assert!(summary.len() <= super::MAX_TOOL_STDERR_DETAIL_BYTES + 3);
    }

    // Verify Phase 1 driver and session target boundaries: offline EmitLlvmIr
    // and EmitC17 succeed for NativeTarget::X86_64PcWindowsGnu without probing
    // llc or gcc, whereas PeCoff Executable linking, PeCoff SharedObject
    // linking, and PeCoff in-process session loading fail closed with plain,
    // human-readable diagnostics containing zero Markdown backticks.
    #[test]
    fn win64_driver_offline_emission_succeeds_and_pecoff_linking_and_sessions_fail_closed() {
        use super::super::abi::NativeTarget;
        use super::super::session::{validate_session_target, NativeSessionError};
        use super::admit_native_build_for_target;

        let source = include_str!("../../../examples/ordinary_run.bow");
        let exec = prepare_execution(source, AdmissionLimits::default()).expect("prepare");
        let scratch = ScratchWorkspace::new("win64-phase1").expect("scratch");

        let missing_llc = scratch.dir.join("missing-llc-18");
        let missing_gcc = scratch.dir.join("missing-gcc");
        let win_ll_path = scratch.dir.join("ordinary_win64.ll");
        let win_c_path = scratch.dir.join("ordinary_win64.c");

        let s_ll = admit_native_build_for_target(&exec, "demo", NativeTarget::X86_64PcWindowsGnu)
            .expect("admit win64 llvm");
        assert_eq!(s_ll.target(), NativeTarget::X86_64PcWindowsGnu);
        assert_eq!(s_ll.root_function_name(), "demo");
        s_ll.finish(&NativeBuildRequest {
            mode: NativeOutputMode::EmitLlvmIr,
            output_path: win_ll_path.clone(),
            llc_override: Some(missing_llc.clone()),
            gcc_override: Some(missing_gcc.clone()),
        })
        .expect("offline Win64 LLVM IR emission must not invoke host tools");

        let ll_bytes = fs::read(&win_ll_path).expect("read win64 .ll");
        assert!(!ll_bytes.contains(&0x60));
        let ll_text = String::from_utf8(ll_bytes).expect("utf8 .ll");
        assert!(ll_text.contains("target triple = \"x86_64-pc-windows-gnu\""));
        assert!(ll_text.contains("target datalayout = \"e-m:w-"));
        assert!(!ll_text.contains(".note.GNU-stack"));
        assert!(!ll_text.contains(".previous"));

        let s_c = admit_native_build_for_target(&exec, "demo", NativeTarget::X86_64PcWindowsGnu)
            .expect("admit win64 c17");
        s_c.finish(&NativeBuildRequest {
            mode: NativeOutputMode::EmitC17,
            output_path: win_c_path.clone(),
            llc_override: Some(missing_llc.clone()),
            gcc_override: Some(missing_gcc.clone()),
        })
        .expect("offline Win64 C17 emission must not invoke host tools");

        let c_bytes = fs::read(&win_c_path).expect("read win64 .c");
        assert!(!c_bytes.contains(&0x60));
        let c_text = String::from_utf8(c_bytes).expect("utf8 .c");
        assert!(c_text.contains("Target Triple  : x86_64-pc-windows-gnu"));

        // PeCoff Executable fails closed on non-Windows hosts (cross-target rejection)
        // and fails closed on Windows hosts when missing_gcc / missing_llc overrides are passed.
        for backend in [NativeBackend::Llvm, NativeBackend::C] {
            let never_out = scratch.dir.join("never_linked.exe");
            let session =
                admit_native_build_for_target(&exec, "demo", NativeTarget::X86_64PcWindowsGnu)
                    .expect("admit win64 exe check");
            let err = session
                .finish(&NativeBuildRequest {
                    mode: NativeOutputMode::Executable(backend),
                    output_path: never_out.clone(),
                    llc_override: Some(missing_llc.clone()),
                    gcc_override: Some(missing_gcc.clone()),
                })
                .expect_err("PeCoff Executable with cross-host or missing tools must fail closed");
            assert!(!never_out.exists());
            match &err {
                NativeBuildError::Toolchain(msg) => {
                    if NativeTarget::host() != Some(NativeTarget::X86_64PcWindowsGnu) {
                        assert!(msg.contains("x86_64-pc-windows-gnu"), "{msg}");
                        assert!(msg.contains("requires a matching host platform"), "{msg}");
                    } else {
                        assert!(msg.contains("missing-gcc"), "{msg}");
                    }
                    assert!(!msg.as_bytes().contains(&0x60));
                }
                other => panic!("expected NativeBuildError::Toolchain, got {other:?}"),
            }
            assert!(!err.to_string().as_bytes().contains(&0x60));
        }

        // PeCoff SharedObject linking fails closed on non-Windows hosts (cross-target
        // rejection) and fails closed on Windows hosts when missing tool overrides are passed.
        for backend in [NativeBackend::Llvm, NativeBackend::C] {
            let never_dll = scratch.dir.join("never_linked.dll");
            let session =
                admit_native_build_for_target(&exec, "demo", NativeTarget::X86_64PcWindowsGnu)
                    .expect("admit win64 shared-object check");
            let err = session
                .finish(&NativeBuildRequest {
                    mode: NativeOutputMode::SharedObject(backend),
                    output_path: never_dll.clone(),
                    llc_override: Some(missing_llc.clone()),
                    gcc_override: Some(missing_gcc.clone()),
                })
                .expect_err(
                    "PeCoff SharedObject with cross-host or missing tools must fail closed",
                );
            assert!(!never_dll.exists());
            match &err {
                NativeBuildError::Toolchain(msg) => {
                    if NativeTarget::host() != Some(NativeTarget::X86_64PcWindowsGnu) {
                        assert!(msg.contains("x86_64-pc-windows-gnu"), "{msg}");
                        assert!(msg.contains("requires a matching host platform"), "{msg}");
                    } else {
                        assert!(msg.contains("missing-gcc"), "{msg}");
                    }
                    assert!(!msg.as_bytes().contains(&0x60));
                }
                other => panic!("expected NativeBuildError::Toolchain, got {other:?}"),
            }
            assert!(!err.to_string().as_bytes().contains(&0x60));
        }

        // Session target validation succeeds for the running host target and fails
        // closed with UnsupportedPlatform (and zero backticks) for foreign targets.
        if NativeTarget::host() == Some(NativeTarget::X86_64PcWindowsGnu) {
            assert!(validate_session_target(NativeTarget::X86_64PcWindowsGnu).is_ok());
            let foreign_err = validate_session_target(NativeTarget::X86_64UnknownLinuxGnu)
                .expect_err("foreign Linux ELF session target must fail closed on Windows");
            assert!(matches!(
                foreign_err,
                NativeSessionError::UnsupportedPlatform(_)
            ));
            assert!(!foreign_err.to_string().as_bytes().contains(&0x60));
        } else {
            let sess_err = validate_session_target(NativeTarget::X86_64PcWindowsGnu)
                .expect_err("foreign PeCoff session target must fail closed on non-Windows host");
            match &sess_err {
                NativeSessionError::UnsupportedPlatform(msg) => {
                    assert!(msg.contains("PE-COFF"), "{msg}");
                    assert!(!msg.as_bytes().contains(&0x60));
                }
                other => panic!("expected UnsupportedPlatform, got {other:?}"),
            }
            assert!(!sess_err.to_string().as_bytes().contains(&0x60));
        }
    }

    // Verify Phase 3 production PE-COFF shared-object compilation audits both
    // the compiled COFF module object and the linked PE32+ DLL (including
    // IMAGE_FILE_DLL, NX_COMPAT/DYNAMIC_BASE/HIGH_ENTROPY_VA, OS-only DLL
    // imports, and all 9 BowfinAbiV2 exports) before materializing output_path,
    // failing closed with zero-backtick NativeBuildError::Toolchain and leaving
    // output_path absent on any violation.
    #[test]
    fn pecoff_production_shared_object_driver_audits_coff_and_dll_before_output_write() {
        use super::super::abi::ObjectFormat;
        use super::super::pe_audit::tests::{
            build_synthetic_pe32_plus_dll, default_required_dll_exports_sorted,
        };
        use super::audit_and_write_linked_shared_object;

        let scratch = ScratchWorkspace::new("phase3-pecoff-dll-gate").expect("scratch");
        let req_exports = default_required_dll_exports_sorted();

        let unhardened_dll = build_synthetic_pe32_plus_dll(
            0x0002 | 0x2000,
            0x0040 | 0x0020,
            &["KERNEL32.dll"],
            &req_exports,
        );
        let dyn_runtime_dll = build_synthetic_pe32_plus_dll(
            0x0002 | 0x2000,
            0x0100 | 0x0040 | 0x0020,
            &["KERNEL32.dll", "libwinpthread-1.dll"],
            &req_exports,
        );
        let missing_meta_exports: Vec<(&str, bool)> = req_exports
            .iter()
            .copied()
            .filter(|(name, _)| *name != "bowfin_v2_module_meta")
            .collect();
        let missing_meta_dll = build_synthetic_pe32_plus_dll(
            0x0002 | 0x2000,
            0x0100 | 0x0040 | 0x0020,
            &["KERNEL32.dll"],
            &missing_meta_exports,
        );

        for (idx, (bad_dll, needle)) in [
            (&unhardened_dll, "NX_COMPAT"),
            (&dyn_runtime_dll, "libwinpthread-1.dll"),
            (&missing_meta_dll, "bowfin_v2_module_meta"),
        ]
        .into_iter()
        .enumerate()
        {
            let never_dll = scratch.dir.join(format!("never_written_{idx}.dll"));
            let dll_err =
                audit_and_write_linked_shared_object(ObjectFormat::PeCoff, bad_dll, &never_dll)
                    .expect_err("non-compliant PE32+ DLL must fail closed");
            assert!(
                !never_dll.exists(),
                "non-compliant PE32+ DLL must never materialize output_path"
            );
            match &dll_err {
                NativeBuildError::Toolchain(msg) => {
                    assert!(
                        msg.contains("PE-COFF shared-library hardening verification failed"),
                        "{msg}"
                    );
                    assert!(msg.contains(needle), "{msg}");
                    assert!(!msg.as_bytes().contains(&0x60));
                }
                other => panic!("expected NativeBuildError::Toolchain, got {other:?}"),
            }
            assert!(!dll_err.to_string().as_bytes().contains(&0x60));
        }

        let valid_dll = build_synthetic_pe32_plus_dll(
            0x0002 | 0x2000,
            0x0100 | 0x0040 | 0x0020,
            &["KERNEL32.dll", "msvcrt.dll"],
            &req_exports,
        );
        let accepted_dll = scratch.dir.join("accepted_hardened.dll");
        audit_and_write_linked_shared_object(ObjectFormat::PeCoff, &valid_dll, &accepted_dll)
            .expect("compliant hardened PE32+ DLL must write atomically");
        assert_eq!(
            fs::read(&accepted_dll).expect("read accepted.dll"),
            valid_dll
        );

        #[cfg(unix)]
        {
            use super::super::abi::NativeTarget;
            use super::super::pe_audit::tests::build_synthetic_coff_object;
            use super::super::prepare_named_native_module_v2_for_target;
            use super::compile_prepared_shared_object_with_host;

            let source = include_str!("../../../examples/ordinary_run.bow");
            let exec = prepare_execution(source, AdmissionLimits::default()).expect("prepare");
            let prepared = prepare_named_native_module_v2_for_target(
                &exec,
                "demo",
                NativeTarget::X86_64PcWindowsGnu,
            )
            .expect("prepare win64 module");

            let bad_coff_bytes = build_synthetic_coff_object(&[
                ("bowfin_rt_v2_charge_fuel", 0, 2),
                ("memcpy", 0, 2),
            ]);
            let valid_coff_bytes = build_synthetic_coff_object(&[
                ("bowfin_fn_0", 1, 2),
                ("bowfin_rt_v2_charge_fuel", 0, 2),
                ("___chkstk_ms", 0, 2),
            ]);

            let bad_coff_fixture = scratch.dir.join("dll_fixture_bad.obj");
            let good_coff_fixture = scratch.dir.join("dll_fixture_good.obj");
            let bad_dll_fixture = scratch.dir.join("dll_fixture_bad.dll");
            let good_dll_fixture = scratch.dir.join("dll_fixture_good.dll");
            fs::write(&bad_coff_fixture, &bad_coff_bytes).unwrap();
            fs::write(&good_coff_fixture, &valid_coff_bytes).unwrap();
            fs::write(&bad_dll_fixture, &missing_meta_dll).unwrap();
            fs::write(&good_dll_fixture, &valid_dll).unwrap();

            let make_mock_mingw_dll_gcc =
                |name: &str, obj_fixture: &std::path::Path, dll_fixture: &std::path::Path| {
                    let script = scratch.dir.join(name);
                    let body = format!(
                        "#!/bin/sh\n\
if [ \"$1\" = \"-v\" ]; then\n\
  echo 'gcc version 16.2.0 (MinGW-W64)'\n\
  exit 0\n\
fi\n\
if [ \"$1\" = \"-x\" ]; then\n\
  echo '#define __GNUC__ 16'\n\
  echo '#define __x86_64__ 1'\n\
  echo '#define __MINGW64__ 1'\n\
  exit 0\n\
fi\n\
for arg in \"$@\"; do\n\
  if [ \"$arg\" = \"-fPIC\" ]; then\n\
    echo 'error: -fPIC must not be passed for PeCoff C17/DLL builds' >&2\n\
    exit 1\n\
  fi\n\
done\n\
is_c=0\n\
out=''\n\
prev=''\n\
for arg in \"$@\"; do\n\
  if [ \"$arg\" = \"-c\" ]; then is_c=1; fi\n\
  if [ \"$prev\" = \"-o\" ]; then out=\"$arg\"; fi\n\
  prev=\"$arg\"\n\
done\n\
if [ \"$is_c\" = \"1\" ]; then\n\
  cp '{}' \"$out\"\n\
else\n\
  cp '{}' \"$out\"\n\
fi\n",
                        obj_fixture.display(),
                        dll_fixture.display()
                    );
                    fs::write(&script, body).unwrap();
                    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
                    script
                };

            let mock_bad_coff = make_mock_mingw_dll_gcc(
                "mock-mingw-dll-bad-coff",
                &bad_coff_fixture,
                &bad_dll_fixture,
            );
            let never_dll_1 = scratch.dir.join("never_e2e_1.dll");
            let err_1 = compile_prepared_shared_object_with_host(
                &prepared,
                NativeBackend::C,
                &never_dll_1,
                None,
                Some(&mock_bad_coff),
                Some(NativeTarget::X86_64PcWindowsGnu),
            )
            .expect_err("forged COFF object must abort compile_prepared_shared_object");
            assert!(!never_dll_1.exists());
            assert!(err_1.to_string().contains("memcpy"), "{err_1}");
            assert!(!err_1.to_string().as_bytes().contains(&0x60));

            let mock_bad_dll = make_mock_mingw_dll_gcc(
                "mock-mingw-dll-missing-export",
                &good_coff_fixture,
                &bad_dll_fixture,
            );
            let never_dll_2 = scratch.dir.join("never_e2e_2.dll");
            let err_2 = compile_prepared_shared_object_with_host(
                &prepared,
                NativeBackend::C,
                &never_dll_2,
                None,
                Some(&mock_bad_dll),
                Some(NativeTarget::X86_64PcWindowsGnu),
            )
            .expect_err("DLL missing bowfin_v2_module_meta must abort before output write");
            assert!(!never_dll_2.exists());
            assert!(
                err_2.to_string().contains("bowfin_v2_module_meta"),
                "{err_2}"
            );
            assert!(!err_2.to_string().as_bytes().contains(&0x60));

            let mock_good_dll = make_mock_mingw_dll_gcc(
                "mock-mingw-dll-good",
                &good_coff_fixture,
                &good_dll_fixture,
            );
            let ok_dll = scratch.dir.join("ok_e2e.dll");
            compile_prepared_shared_object_with_host(
                &prepared,
                NativeBackend::C,
                &ok_dll,
                None,
                Some(&mock_good_dll),
                Some(NativeTarget::X86_64PcWindowsGnu),
            )
            .expect("compliant COFF + PE32+ DLL must succeed end-to-end");
            assert_eq!(fs::read(&ok_dll).unwrap(), valid_dll);
        }
    }

    // Verify F-257-01: production PE-COFF executable compilation audits both the
    // compiled COFF module object and the linked PE32+ executable before
    // materializing output_path, failing closed with NativeBuildError::Toolchain
    // (zero Markdown backticks) and leaving output_path absent on any violation.
    #[test]
    fn pecoff_production_executable_driver_audits_coff_and_pe_before_output_write() {
        use super::super::abi::ObjectFormat;
        use super::super::pe_audit::tests::{
            build_synthetic_coff_object, build_synthetic_pe32_plus,
        };
        use super::{audit_and_write_linked_executable, audit_compiled_module_object};

        let scratch = ScratchWorkspace::new("f257-01-pecoff-gate").expect("scratch");

        // 1. Non-compliant COFF module object (unauthorized undefined memcpy symbol)
        //    fails audit_compiled_module_object with zero-backtick Toolchain error.
        let bad_coff_bytes =
            build_synthetic_coff_object(&[("bowfin_rt_v2_charge_fuel", 0, 2), ("memcpy", 0, 2)]);
        let bad_coff_path = scratch.dir.join("bad_module.o");
        fs::write(&bad_coff_path, &bad_coff_bytes).expect("write bad COFF");
        let coff_err = audit_compiled_module_object(ObjectFormat::PeCoff, &bad_coff_path)
            .expect_err("COFF object with unauthorized memcpy symbol must fail closed");
        match &coff_err {
            NativeBuildError::Toolchain(msg) => {
                assert!(msg.contains("PE-COFF object verification failed"), "{msg}");
                assert!(msg.contains("memcpy"), "{msg}");
                assert!(!msg.as_bytes().contains(&0x60));
            }
            other => panic!("expected NativeBuildError::Toolchain, got {other:?}"),
        }
        assert!(!coff_err.to_string().as_bytes().contains(&0x60));

        let valid_coff_bytes = build_synthetic_coff_object(&[
            ("bowfin_fn_0", 1, 2),
            ("bowfin_rt_v2_charge_fuel", 0, 2),
            ("___chkstk_ms", 0, 2),
        ]);
        let valid_coff_path = scratch.dir.join("valid_module.o");
        fs::write(&valid_coff_path, &valid_coff_bytes).expect("write valid COFF");
        audit_compiled_module_object(ObjectFormat::PeCoff, &valid_coff_path)
            .expect("compliant COFF module object must pass");

        // 2. Non-compliant PE32+ executable bytes (missing NX_COMPAT, importing
        //    dynamic libwinpthread-1.dll, or zero AddressOfEntryPoint) fail closed
        //    before write_file_atomically and never create output_path.
        let unhardened_pe = build_synthetic_pe32_plus(
            0x8664,
            0x0002,
            0x020B,
            0x0040 | 0x0020,
            0x4000_0040,
            &["KERNEL32.dll"],
        );
        let dyn_runtime_pe = build_synthetic_pe32_plus(
            0x8664,
            0x0002,
            0x020B,
            0x0100 | 0x0040 | 0x0020,
            0x4000_0040,
            &["KERNEL32.dll", "libwinpthread-1.dll"],
        );
        for (idx, bad_pe) in [
            (&unhardened_pe, "NX_COMPAT"),
            (&dyn_runtime_pe, "libwinpthread-1.dll"),
        ]
        .into_iter()
        .enumerate()
        {
            let never_exe = scratch.dir.join(format!("never_written_{idx}.exe"));
            let pe_err =
                audit_and_write_linked_executable(ObjectFormat::PeCoff, bad_pe.0, &never_exe)
                    .expect_err("non-compliant PE32+ executable must fail closed");
            assert!(
                !never_exe.exists(),
                "non-compliant PE32+ executable must never materialize output_path"
            );
            match &pe_err {
                NativeBuildError::Toolchain(msg) => {
                    assert!(
                        msg.contains("PE-COFF executable hardening verification failed"),
                        "{msg}"
                    );
                    assert!(msg.contains(bad_pe.1), "{msg}");
                    assert!(!msg.as_bytes().contains(&0x60));
                }
                other => panic!("expected NativeBuildError::Toolchain, got {other:?}"),
            }
            assert!(!pe_err.to_string().as_bytes().contains(&0x60));
        }

        let valid_pe = build_synthetic_pe32_plus(
            0x8664,
            0x0002,
            0x020B,
            0x0100 | 0x0040 | 0x0020,
            0x4000_0040,
            &["KERNEL32.dll", "msvcrt.dll"],
        );
        let accepted_exe = scratch.dir.join("accepted_hardened.exe");
        audit_and_write_linked_executable(ObjectFormat::PeCoff, &valid_pe, &accepted_exe)
            .expect("compliant hardened PE32+ executable must write atomically");
        assert_eq!(
            fs::read(&accepted_exe).expect("read accepted.exe"),
            valid_pe
        );

        // 3. Drive the full end-to-end compile_native_executable_with_host pipeline
        //    on Unix with a synthetic MinGW gcc wrapper producing non-compliant COFF
        //    and non-compliant PE32+ outputs, proving output_path is never created.
        #[cfg(unix)]
        {
            use super::super::abi::NativeTarget;
            use super::super::prepare_named_native_module_v2_for_target;
            use super::compile_native_executable_with_host;

            let source = include_str!("../../../examples/ordinary_run.bow");
            let exec = prepare_execution(source, AdmissionLimits::default()).expect("prepare");
            let prepared = prepare_named_native_module_v2_for_target(
                &exec,
                "demo",
                NativeTarget::X86_64PcWindowsGnu,
            )
            .expect("prepare win64 module");

            let bad_coff_fixture = scratch.dir.join("fixture_bad.obj");
            let good_coff_fixture = scratch.dir.join("fixture_good.obj");
            let bad_pe_fixture = scratch.dir.join("fixture_bad.exe");
            fs::write(&bad_coff_fixture, &bad_coff_bytes).unwrap();
            fs::write(&good_coff_fixture, &valid_coff_bytes).unwrap();
            fs::write(&bad_pe_fixture, &dyn_runtime_pe).unwrap();

            let make_mock_mingw_gcc =
                |name: &str, obj_fixture: &std::path::Path, exe_fixture: &std::path::Path| {
                    let script = scratch.dir.join(name);
                    let body = format!(
                        r#"#!/bin/sh
if [ "$1" = "-v" ]; then
  echo 'gcc version 16.2.0 (MinGW-W64)'
  exit 0
fi
if [ "$1" = "-x" ]; then
  echo '#define __GNUC__ 16'
  echo '#define __x86_64__ 1'
  echo '#define __MINGW64__ 1'
  exit 0
fi
is_c=0
out=''
prev=''
for arg in "$@"; do
  if [ "$arg" = "-c" ]; then is_c=1; fi
  if [ "$prev" = "-o" ]; then out="$arg"; fi
  prev="$arg"
done
if [ "$is_c" = "1" ]; then
  cp '{}' "$out"
else
  cp '{}' "$out"
fi
"#,
                        obj_fixture.display(),
                        exe_fixture.display()
                    );
                    fs::write(&script, body).unwrap();
                    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
                    script
                };

            // 3a. Forged COFF object fails closed inside compile_native_executable_with_host.
            let mock_gcc_bad_coff = make_mock_mingw_gcc(
                "mock-mingw-bad-coff-gcc",
                &bad_coff_fixture,
                &bad_pe_fixture,
            );
            let never_e2e_1 = scratch.dir.join("never_e2e_1.exe");
            let e2e_err_1 = compile_native_executable_with_host(
                &prepared,
                NativeBackend::C,
                &NativeBuildRequest {
                    mode: NativeOutputMode::Executable(NativeBackend::C),
                    output_path: never_e2e_1.clone(),
                    llc_override: None,
                    gcc_override: Some(mock_gcc_bad_coff),
                },
                Some(NativeTarget::X86_64PcWindowsGnu),
            )
            .expect_err("forged COFF object must abort compile_native_executable");
            assert!(!never_e2e_1.exists());
            assert!(e2e_err_1.to_string().contains("memcpy"), "{e2e_err_1}");
            assert!(!e2e_err_1.to_string().as_bytes().contains(&0x60));

            // 3b. Valid COFF object + non-compliant linked PE32+ fails closed before output write.
            let mock_gcc_bad_pe =
                make_mock_mingw_gcc("mock-mingw-bad-pe-gcc", &good_coff_fixture, &bad_pe_fixture);
            let never_e2e_2 = scratch.dir.join("never_e2e_2.exe");
            let e2e_err_2 = compile_native_executable_with_host(
                &prepared,
                NativeBackend::C,
                &NativeBuildRequest {
                    mode: NativeOutputMode::Executable(NativeBackend::C),
                    output_path: never_e2e_2.clone(),
                    llc_override: None,
                    gcc_override: Some(mock_gcc_bad_pe),
                },
                Some(NativeTarget::X86_64PcWindowsGnu),
            )
            .expect_err("non-compliant linked PE32+ must abort compile_native_executable");
            assert!(!never_e2e_2.exists());
            assert!(
                e2e_err_2.to_string().contains("libwinpthread-1.dll"),
                "{e2e_err_2}"
            );
            assert!(!e2e_err_2.to_string().as_bytes().contains(&0x60));
        }
    }

    // Verify Phase 2 toolchain discovery helpers: rustc sysroot llvm-tools-preview
    // llc path derivation, case-insensitive cc/cc.exe rejection, and target-authentic
    // gcc predefined C macro validation for Linux (__linux__ + __x86_64__) and
    // Windows MinGW-w64 (__MINGW64__ + __x86_64__).
    #[test]
    fn phase2_sysroot_llc_paths_and_gcc_target_macro_authenticity_guards() {
        use super::super::abi::NativeTarget;
        use std::path::Path;

        let cands = super::build_rustc_sysroot_llc_candidates(
            "/opt/rust/toolchains/1.80.0\n",
            "rustc 1.80.0\nbinary: rustc\nhost: x86_64-pc-windows-msvc\nrelease: 1.80.0\n",
        );
        assert_eq!(cands.len(), 2);
        assert!(cands.iter().any(|p| p
            .ends_with("lib/rustlib/x86_64-pc-windows-msvc/bin/llc.exe")
            || p.ends_with(r"lib\rustlib\x86_64-pc-windows-msvc\bin\llc.exe")));
        assert!(
            super::build_rustc_sysroot_llc_candidates("", "host: x86_64-unknown-linux-gnu")
                .is_empty()
        );
        assert!(
            super::build_rustc_sysroot_llc_candidates("/sysroot", "release: 1.80.0").is_empty()
        );

        let gcc_path = Path::new("x86_64-w64-mingw32-gcc.exe");
        let valid_v =
            "Using built-in specs.\ngcc version 16.2.0 (MinGW-W64 x86_64-ucrt-posix-seh)\n";
        let linux_macros = "#define __GNUC__ 14\n#define __x86_64__ 1\n#define __linux__ 1\n";
        let win64_macros = "#define __GNUC__ 16\n#define __x86_64__ 1\n#define __MINGW64__ 1\n";
        let win32_macros = "#define __GNUC__ 16\n#define __i386__ 1\n#define __MINGW32__ 1\n#define __MINGW64_VERSION_MAJOR 14\n";

        assert!(super::verify_gcc_banners_and_macros(
            gcc_path,
            valid_v,
            linux_macros,
            NativeTarget::X86_64UnknownLinuxGnu
        )
        .is_ok());
        assert!(super::verify_gcc_banners_and_macros(
            gcc_path,
            valid_v,
            win64_macros,
            NativeTarget::X86_64PcWindowsGnu
        )
        .is_ok());

        // Linux macros fail closed when targeting Windows, and Windows macros fail closed when targeting Linux.
        let cross_err_1 = super::verify_gcc_banners_and_macros(
            gcc_path,
            valid_v,
            linux_macros,
            NativeTarget::X86_64PcWindowsGnu,
        )
        .unwrap_err();
        assert!(cross_err_1.contains("__MINGW64__"), "{cross_err_1}");
        assert!(!cross_err_1.as_bytes().contains(&0x60));

        let cross_err_2 = super::verify_gcc_banners_and_macros(
            gcc_path,
            valid_v,
            win64_macros,
            NativeTarget::X86_64UnknownLinuxGnu,
        )
        .unwrap_err();
        assert!(cross_err_2.contains("__linux__"), "{cross_err_2}");
        assert!(!cross_err_2.as_bytes().contains(&0x60));

        // 32-bit MinGW defining __MINGW64_VERSION_MAJOR without __x86_64__ or __MINGW64__ must fail closed.
        let win32_err = super::verify_gcc_banners_and_macros(
            gcc_path,
            valid_v,
            win32_macros,
            NativeTarget::X86_64PcWindowsGnu,
        )
        .unwrap_err();
        assert!(win32_err.contains("__x86_64__"), "{win32_err}");

        // Prefix-only __MINGW64_VERSION_MAJOR with __x86_64__ still fails closed without exact __MINGW64__.
        let prefix_only =
            "#define __GNUC__ 16\n#define __x86_64__ 1\n#define __MINGW64_VERSION_MAJOR 14\n";
        assert!(super::verify_gcc_banners_and_macros(
            gcc_path,
            valid_v,
            prefix_only,
            NativeTarget::X86_64PcWindowsGnu,
        )
        .unwrap_err()
        .contains("__MINGW64__"));
    }

    // Resolve an authentic pinned LLVM 18 utility binary (such as opt or llvm-nm)
    // across apt llvm-18 locations on ubuntu-latest, BOWFIN_LLC sibling directories,
    // the active rustc 1.80.0 llvm-tools sysroot directory, and PATH, verifying that
    // --version reports LLVM version 18. and is not a Clang driver wrapper.
    fn resolve_pinned_llvm18_tool(stem: &str, versioned_name: &str) -> std::path::PathBuf {
        use std::path::{Path, PathBuf};
        use std::process::Command;

        let exe_ext = std::env::consts::EXE_SUFFIX;
        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Some(llc_env) = std::env::var_os("BOWFIN_LLC").filter(|v| !v.is_empty()) {
            if let Some(parent) = Path::new(&llc_env).parent() {
                if !exe_ext.is_empty() {
                    candidates.push(parent.join(format!("{versioned_name}{exe_ext}")));
                    candidates.push(parent.join(format!("{stem}{exe_ext}")));
                }
                candidates.push(parent.join(versioned_name));
                candidates.push(parent.join(stem));
            }
        }
        if !exe_ext.is_empty() {
            candidates.push(PathBuf::from(format!("{versioned_name}{exe_ext}")));
        }
        candidates.push(PathBuf::from(versioned_name));
        candidates.push(PathBuf::from(format!("/usr/bin/{versioned_name}")));
        candidates.push(PathBuf::from(format!("/usr/lib/llvm-18/bin/{stem}")));

        if let (Ok(sysroot_out), Ok(vv_out)) = (
            Command::new("rustc").args(["--print", "sysroot"]).output(),
            Command::new("rustc").arg("-vV").output(),
        ) {
            if sysroot_out.status.success() && vv_out.status.success() {
                let sysroot = String::from_utf8_lossy(&sysroot_out.stdout)
                    .trim()
                    .to_owned();
                let vv = String::from_utf8_lossy(&vv_out.stdout);
                if let Some(host) = vv.lines().find_map(|l| l.strip_prefix("host: ")) {
                    let bin_dir = Path::new(&sysroot)
                        .join("lib")
                        .join("rustlib")
                        .join(host.trim())
                        .join("bin");
                    if !exe_ext.is_empty() {
                        candidates.push(bin_dir.join(format!("{stem}{exe_ext}")));
                    }
                    candidates.push(bin_dir.join(stem));
                }
            }
        }
        if !exe_ext.is_empty() {
            candidates.push(PathBuf::from(format!("{stem}{exe_ext}")));
        }
        candidates.push(PathBuf::from(stem));

        for cand in candidates {
            let Ok(out) = Command::new(&cand).arg("--version").output() else {
                continue;
            };
            if !out.status.success() {
                continue;
            }
            let banner = format!(
                "{}\n{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
            if !banner.to_ascii_lowercase().contains("clang version")
                && banner.contains("LLVM version 18.")
            {
                return cand;
            }
        }
        panic!(
            "pinned LLVM 18 utility {versioned_name} ({stem}) not found; install llvm-18 or rustup component llvm-tools-preview"
        );
    }

    // Verify Phase 1 of Issue #255 against authentic LLVM 18 tools on Linux:
    // (a) opt-18 -mtriple=x86_64-pc-windows-gnu -S -passes=no-op-module synthesizes
    //     the exact locked NativeTarget::X86_64PcWindowsGnu datalayout string; and
    // (b) emitted Win64 LLVM IR for examples/sentinel.bow compiles cleanly via
    //     llc-18 -O0 -filetype=obj -relocation-model=pic -mtriple=x86_64-pc-windows-gnu
    //     into an AMD64 COFF object whose undefined symbols reported by llvm-nm-18
    //     consist exclusively of expected bowfin_rt_v2_* runtime hooks plus ___chkstk_ms.
    #[test]
    #[ignore = "requires pinned LLVM 18 opt, llc, and llvm-nm; run with --ignored"]
    fn win64_llvm18_synthesized_datalayout_and_sentinel_coff_object_symbols_match_phase1_contract()
    {
        use std::collections::BTreeSet;
        use std::process::Command;

        use crate::execution::prepare_execution_with_profile;
        use crate::trusted::{Grants, Scenario, Selection};

        use super::super::abi::NativeTarget;
        use super::super::prepare_named_native_module_v2_for_target;
        use super::resolve_pinned_llc;

        let opt_bin = resolve_pinned_llvm18_tool("opt", "opt-18");
        let llc_bin = resolve_pinned_llc(None)
            .unwrap_or_else(|_| resolve_pinned_llvm18_tool("llc", "llc-18"));
        let nm_bin = resolve_pinned_llvm18_tool("llvm-nm", "llvm-nm-18");
        let scratch = ScratchWorkspace::new("win64-llvm18-coff").expect("scratch");

        // Part (a): Confirm LLVM 18 synthesizes the exact locked Win64 datalayout.
        let probe_in = scratch.dir.join("datalayout_probe.ll");
        fs::write(
            &probe_in,
            "define void @bowfin_dl_probe() {\n  ret void\n}\n",
        )
        .expect("write datalayout probe");
        let opt_out = Command::new(&opt_bin)
            .args([
                "-mtriple=x86_64-pc-windows-gnu",
                "-S",
                "-passes=no-op-module",
            ])
            .arg(&probe_in)
            .output()
            .expect("run opt-18 Win64 datalayout probe");
        assert!(
            opt_out.status.success(),
            "opt-18 failed on Win64 datalayout probe:\n{}",
            String::from_utf8_lossy(&opt_out.stderr)
        );
        let opt_ir = String::from_utf8_lossy(&opt_out.stdout);
        let synthesized_dl = opt_ir
            .lines()
            .find_map(|line| {
                line.trim()
                    .strip_prefix("target datalayout = \"")
                    .and_then(|rest| rest.strip_suffix('"'))
            })
            .unwrap_or_else(|| panic!("opt-18 output missing target datalayout:\n{opt_ir}"));
        assert_eq!(
            synthesized_dl,
            NativeTarget::X86_64PcWindowsGnu.llvm_datalayout(),
            "LLVM 18 synthesized Win64 datalayout drifted from NativeTarget::X86_64PcWindowsGnu"
        );

        // Part (b): Emit Win64 LLVM IR for examples/sentinel.bow (monitor), compile
        // to a 64-bit PE-COFF object with llc-18, and audit all undefined and
        // defined global symbols with llvm-nm-18.
        let sentinel_src = include_str!("../../../examples/sentinel.bow");
        let sentinel_limits = AdmissionLimits {
            tokens: 2048,
            frontend_work: 10_000_000_000_000_000,
            working_storage: 1_073_741_824,
            diagnostic_storage: 4_194_304,
            ..AdmissionLimits::default()
        };
        let selection = Selection::sensor_demo(Scenario::Warning, Grants::ALL, &["monitor"])
            .expect("selection")
            .with_sensor_limit(1)
            .expect("sensor limit");
        let sentinel_exec =
            prepare_execution_with_profile(sentinel_src, sentinel_limits, &selection)
                .expect("prepare examples/sentinel.bow");
        let prepared = prepare_named_native_module_v2_for_target(
            &sentinel_exec,
            "monitor",
            NativeTarget::X86_64PcWindowsGnu,
        )
        .expect("prepare sentinel.bow for x86_64-pc-windows-gnu");

        let win_ir = prepared
            .emit_llvm_ir()
            .expect("emit sentinel Win64 LLVM IR");
        assert!(!win_ir.as_bytes().contains(&0x60));
        assert!(!win_ir.contains(".note.GNU-stack"));
        assert!(!win_ir.contains(".previous"));

        let sentinel_ll = scratch.dir.join("sentinel_win64.ll");
        let sentinel_obj = scratch.dir.join("sentinel_win64.obj");
        fs::write(&sentinel_ll, win_ir.as_bytes()).expect("write sentinel_win64.ll");

        let llc_out = Command::new(&llc_bin)
            .args([
                "-O0",
                "-filetype=obj",
                "-relocation-model=pic",
                "-mtriple=x86_64-pc-windows-gnu",
            ])
            .arg(&sentinel_ll)
            .arg("-o")
            .arg(&sentinel_obj)
            .output()
            .expect("run llc-18 on sentinel_win64.ll");
        assert!(
            llc_out.status.success(),
            "llc-18 Win64 COFF compilation failed on sentinel.bow:\n{}",
            String::from_utf8_lossy(&llc_out.stderr)
        );

        // Verify COFF IMAGE_FILE_MACHINE_AMD64 (0x8664 little-endian) header magic
        // and audit COFF symbol and string tables directly via pure-Rust pe_audit.
        let obj_bytes = fs::read(&sentinel_obj).expect("read sentinel_win64.obj");
        assert!(
            obj_bytes.len() >= 20 && obj_bytes[0] == 0x64 && obj_bytes[1] == 0x86,
            "expected IMAGE_FILE_MACHINE_AMD64 (0x8664) COFF header, got {:?}",
            &obj_bytes[..obj_bytes.len().min(4)]
        );
        let audited_undef =
            super::super::pe_audit::audit_coff_object_bytes(&obj_bytes, "sentinel_win64.obj")
                .expect("pure-Rust COFF object symbol audit must pass on sentinel_win64.obj");
        assert!(!audited_undef.is_empty());

        let nm_undef = Command::new(&nm_bin)
            .arg("-u")
            .arg(&sentinel_obj)
            .output()
            .expect("run llvm-nm-18 -u on sentinel_win64.obj");
        assert!(
            nm_undef.status.success(),
            "llvm-nm-18 -u failed:\n{}",
            String::from_utf8_lossy(&nm_undef.stderr)
        );
        let undef_text = String::from_utf8_lossy(&nm_undef.stdout);
        let mut undef_syms = BTreeSet::new();
        for line in undef_text.lines() {
            if let Some(sym) = line.split_whitespace().last() {
                if !sym.is_empty() && sym != "U" {
                    undef_syms.insert(sym.to_owned());
                }
            }
        }
        assert!(
            !undef_syms.is_empty(),
            "expected undefined runtime symbols in sentinel_win64.obj, got empty output:\n{undef_text}"
        );
        for sym in &undef_syms {
            let allowed = sym == "___chkstk_ms" || sym.starts_with("bowfin_rt_v2_");
            assert!(
                allowed,
                "unexpected external COFF symbol {sym} in sentinel_win64.obj (full set: {undef_syms:?})"
            );
        }
        assert!(
            undef_syms.contains("___chkstk_ms"),
            "expected Win64 stack probe ___chkstk_ms on sentinel.bow monitor frame: {undef_syms:?}"
        );
        assert!(
            undef_syms.iter().any(|s| s.starts_with("bowfin_rt_v2_")),
            "expected bowfin_rt_v2_* runtime imports in sentinel_win64.obj: {undef_syms:?}"
        );

        let nm_def = Command::new(&nm_bin)
            .args(["--defined-only", "-g"])
            .arg(&sentinel_obj)
            .output()
            .expect("run llvm-nm-18 --defined-only -g on sentinel_win64.obj");
        assert!(nm_def.status.success());
        let def_text = String::from_utf8_lossy(&nm_def.stdout);
        assert!(
            def_text.contains("bowfin_v2_module_meta") && def_text.contains("bowfin_fn_0"),
            "expected unprefixed x64 PE-COFF module metadata and function symbols:\n{def_text}"
        );
        // Confirm LLVM 18 emits the COFF .drectve data-export directive for
        // dllexport @bowfin_v2_module_meta in lockstep with BOWFIN_RT_V2_SESSION_EXPORT.
        assert!(
            String::from_utf8_lossy(&obj_bytes).contains("-export:bowfin_v2_module_meta,data"),
            "expected COFF .drectve -export:bowfin_v2_module_meta,data in sentinel_win64.obj"
        );
    }
}
