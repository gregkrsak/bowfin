//! Program-specific Direct LLVM IR (-O0) emitter over sealed ValidatedNativePlanV2.
//!
//! Consumes only ValidatedNativePlanV2 (never raw MIR or unvalidated
//! NativePlanV2) and emits self-contained textual LLVM IR targeting closed
//! NativeTarget descriptors (64-bit x86_64-unknown-linux-gnu hosted ELF,
//! 64-bit x86_64-pc-windows-gnu hosted PE-COFF, and 32-bit freestanding ARM
//! Cortex-M4F thumbv7em-none-eabihf ELF via llc-18, zero Clang frontend) with:
//! - explicit .note.GNU-stack non-executable stack section directives emitted
//!   only on (ObjectFormat::Elf, TargetEnvironment::HostedOs) and omitted on
//!   freestanding bare-metal ELF and Windows PE-COFF targets,
//! - target-driven pointer natural alignment (target.pointer_align(): 8 on
//!   64-bit x86_64 targets, 4 on 32-bit ARM AAPCS) across all ptr allocas,
//!   loads, stores, and pointer-only metadata aggregates while keeping 64-bit
//!   scalar i64 alignment at 8 bytes per AAPCS and x86_64 datalayouts,
//! - uniform BowfinAbiV2 v4 three-pointer entry signatures,
//! - recursive scalar-by-scalar transfers across records, linear Sensor
//!   resource handles, and two-payload tagged Result structs so -O0 codegen
//!   never synthesizes implicit memcpy or memset calls,
//! - stack-allocated BowfinCleanupFrameV2 LIFO custody frames, lexical and
//!   parameter cleanup::Flow release schedules, and sensor-demo trusted host
//!   bindings,
//! - zero raw libc symbols (only @bowfin_rt_v2_* runtime primitives and
//!   @bowfin_v2_module_meta static rodata tables).
//!
//! Per TC-001 (scripts/verify-rustc-164250.py), all structs and enums in this
//! module are concrete types with zero generic bounds.

use std::fmt::{self, Write as _};

use crate::hir::{
    FieldId, FunctionId, LocalId, ParameterId, Place, RangeTypeId, RecordId, ReferentType,
    ResultTag, ResultTypeId,
};

use super::abi::{
    NativeTarget, ObjectFormat, TargetEnvironment, BOWFIN_ABI_V2_VERSION, NO_RANGE_ID,
};
use super::emit_c::compute_reachable_blocks;
use super::plan::{
    NativePlanV2, NumericCmpOp, PlanFunctionV2, PlanOpV2, PlanRangeDeclV2, PlanRecordDeclV2,
    PlanResultDeclV2, PlanTerminatorV2, PlanTypeV2, TempId,
};
use super::validate::ValidatedNativePlanV2;

pub(in crate::execution) const BOWFIN_RET_KIND_VOID: u32 = 0;
pub(in crate::execution) const BOWFIN_RET_KIND_BOOL: u32 = 1;
pub(in crate::execution) const BOWFIN_RET_KIND_RANGE: u32 = 2;
pub(in crate::execution) const BOWFIN_RET_KIND_RECORD: u32 = 3;
pub(in crate::execution) const BOWFIN_RET_KIND_RESULT: u32 = 4;
pub(in crate::execution) const BOWFIN_RET_KIND_RESOURCE: u32 = 5;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::execution) struct LlvmEmitErrorV2 {
    function: Option<FunctionId>,
    message: &'static str,
}

impl LlvmEmitErrorV2 {
    fn new(function: Option<FunctionId>, message: &'static str) -> Self {
        Self { function, message }
    }

    pub(in crate::execution) fn message(&self) -> &'static str {
        self.message
    }
}

impl fmt::Display for LlvmEmitErrorV2 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.function {
            Some(fn_id) => write!(
                f,
                "Stage N2B-2a Direct LLVM emission failed in fn#{}: {}",
                fn_id.0, self.message
            ),
            None => write!(
                f,
                "Stage N2B-2a Direct LLVM emission failed: {}",
                self.message
            ),
        }
    }
}

#[derive(Clone, Copy)]
struct CallScratchSlot {
    ord: usize,
    callee: FunctionId,
    has_args: bool,
    has_ret: bool,
}

struct StringPoolLlvm {
    defs: String,
    entries: Vec<(String, usize, usize)>,
}

impl StringPoolLlvm {
    fn new() -> Self {
        Self {
            defs: String::new(),
            entries: Vec::new(),
        }
    }

    fn intern(&mut self, text: &str) -> (String, usize) {
        if let Some((_, sym, byte_len)) = self
            .entries
            .iter()
            .map(|(s, idx, len)| (s.as_str(), format!("@bowfin_v2_str_{idx}"), *len))
            .zip(self.entries.iter())
            .find_map(|((s, sym, len), _)| (s == text).then_some((s, sym, len)))
        {
            return (sym, byte_len);
        }
        let idx = self.entries.len();
        let sym = format!("@bowfin_v2_str_{idx}");
        let array_len = text.len() + 1;
        let escaped = escape_llvm_bytes(text.as_bytes());
        let _ = writeln!(
            self.defs,
            "{sym} = private unnamed_addr constant [{array_len} x i8] c\"{escaped}\\00\", align 1"
        );
        self.entries.push((text.to_owned(), idx, text.len()));
        (sym, text.len())
    }
}

fn escape_llvm_bytes(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() + 8);
    for &b in bytes {
        if (0x20..=0x7e).contains(&b) && b != b'"' && b != b'\\' {
            out.push(b as char);
        } else {
            let _ = write!(out, "\\{b:02X}");
        }
    }
    out
}

fn llvm_storage_type(ty: PlanTypeV2) -> Result<String, &'static str> {
    match ty {
        PlanTypeV2::Bool => Ok("i8".to_owned()),
        PlanTypeV2::IntLiteral | PlanTypeV2::Range(_) | PlanTypeV2::Resource(_) => {
            Ok("i64".to_owned())
        }
        PlanTypeV2::Record(rid) => Ok(format!("%BowfinRec_{}", rid.0)),
        PlanTypeV2::Result(res_id) => Ok(format!("%BowfinRes_{}", res_id.0)),
        PlanTypeV2::SharedRef(_) => Ok("ptr".to_owned()),
        PlanTypeV2::MutableRef(r) => {
            if matches!(r, ReferentType::Resource(_)) {
                return Err("Stage N2B-2a forbids mutable Resource references");
            }
            Ok("ptr".to_owned())
        }
    }
}

// Compute the target-accurate LLVM natural alignment in bytes for a PlanTypeV2:
// 1 byte for Bool, 8 bytes for 64-bit integer/range/record/resource storage
// (both x86_64 and 32-bit ARM AAPCS i64:64), ptr_align (8 on x86_64, 4 on
// 32-bit ARM AAPCS) for references, and the precomputed aggregate alignment
// for tagged Result structs.
fn llvm_type_align(
    plan: &NativePlanV2,
    ty: PlanTypeV2,
    ptr_align: u32,
    fn_id: Option<FunctionId>,
) -> Result<u32, LlvmEmitErrorV2> {
    match ty {
        PlanTypeV2::Bool => Ok(1),
        PlanTypeV2::IntLiteral
        | PlanTypeV2::Range(_)
        | PlanTypeV2::Record(_)
        | PlanTypeV2::Resource(_) => Ok(8),
        PlanTypeV2::SharedRef(_) | PlanTypeV2::MutableRef(_) => Ok(ptr_align),
        PlanTypeV2::Result(res_id) => Ok(find_result(plan, res_id, fn_id)?.align),
    }
}

pub(super) fn plan_type_contains_resource(
    plan: &NativePlanV2,
    ty: PlanTypeV2,
) -> Result<bool, &'static str> {
    match ty {
        PlanTypeV2::Resource(_) => Ok(true),
        PlanTypeV2::Result(res_id) => {
            let res = plan
                .results
                .iter()
                .find(|r| r.id == res_id)
                .ok_or("unregistered ResultTypeId in plan")?;
            Ok(plan_type_contains_resource(plan, res.ok_ty)?
                || plan_type_contains_resource(plan, res.err_ty)?)
        }
        _ => Ok(false),
    }
}

fn is_cleanup_local_owner(func: &PlanFunctionV2, lid: LocalId) -> bool {
    func.cleanup_scopes
        .iter()
        .any(|s| s.owners_lifo.contains(&lid))
}

fn is_cleanup_param_owner(func: &PlanFunctionV2, pid: ParameterId) -> bool {
    func.cleanup_params_lifo.contains(&pid)
}

fn find_range(
    plan: &NativePlanV2,
    range: RangeTypeId,
    fn_id: Option<FunctionId>,
) -> Result<&PlanRangeDeclV2, LlvmEmitErrorV2> {
    plan.ranges
        .iter()
        .find(|r| r.id == range)
        .ok_or_else(|| LlvmEmitErrorV2::new(fn_id, "unregistered RangeTypeId in plan"))
}

fn find_record(
    plan: &NativePlanV2,
    record: RecordId,
    fn_id: Option<FunctionId>,
) -> Result<&PlanRecordDeclV2, LlvmEmitErrorV2> {
    plan.records
        .iter()
        .find(|r| r.id == record)
        .ok_or_else(|| LlvmEmitErrorV2::new(fn_id, "unregistered RecordId in plan"))
}

fn find_result(
    plan: &NativePlanV2,
    result: ResultTypeId,
    fn_id: Option<FunctionId>,
) -> Result<&PlanResultDeclV2, LlvmEmitErrorV2> {
    plan.results
        .iter()
        .find(|r| r.id == result)
        .ok_or_else(|| LlvmEmitErrorV2::new(fn_id, "unregistered ResultTypeId in plan"))
}

fn find_field_decl_index(
    plan: &NativePlanV2,
    record: RecordId,
    field: FieldId,
    fn_id: Option<FunctionId>,
) -> Result<u32, LlvmEmitErrorV2> {
    let rec = find_record(plan, record, fn_id)?;
    rec.fields
        .iter()
        .find(|f| f.id == field)
        .map(|f| f.decl_index)
        .ok_or_else(|| LlvmEmitErrorV2::new(fn_id, "unknown FieldId in record layout"))
}

fn find_function(
    plan: &NativePlanV2,
    callee: FunctionId,
    fn_id: Option<FunctionId>,
) -> Result<&PlanFunctionV2, LlvmEmitErrorV2> {
    plan.functions
        .iter()
        .find(|f| f.id == callee)
        .ok_or_else(|| LlvmEmitErrorV2::new(fn_id, "callee missing from plan.functions"))
}

fn find_param_slot(
    func: &PlanFunctionV2,
    pid: ParameterId,
) -> Result<(usize, PlanTypeV2), LlvmEmitErrorV2> {
    func.parameters
        .iter()
        .enumerate()
        .find(|(_, p)| p.id == pid)
        .map(|(idx, p)| (idx, p.ty))
        .ok_or_else(|| LlvmEmitErrorV2::new(Some(func.id), "unknown ParameterId"))
}

fn find_local_slot(
    func: &PlanFunctionV2,
    lid: LocalId,
) -> Result<(usize, PlanTypeV2), LlvmEmitErrorV2> {
    func.locals
        .iter()
        .enumerate()
        .find(|(_, l)| l.id == lid)
        .map(|(idx, l)| (idx, l.ty))
        .ok_or_else(|| LlvmEmitErrorV2::new(Some(func.id), "unknown LocalId"))
}

fn resolve_place_ptr(
    func: &PlanFunctionV2,
    place: Place,
) -> Result<(String, PlanTypeV2), LlvmEmitErrorV2> {
    match place {
        Place::Parameter(pid) => {
            let (idx, ty) = find_param_slot(func, pid)?;
            Ok((format!("%param_{idx}"), ty))
        }
        Place::Local(lid) => {
            let (idx, ty) = find_local_slot(func, lid)?;
            Ok((format!("%local_{idx}"), ty))
        }
    }
}

fn resolve_temp_type(func: &PlanFunctionV2, tid: TempId) -> Result<PlanTypeV2, LlvmEmitErrorV2> {
    func.temps
        .get(tid.0 as usize)
        .map(|t| t.ty)
        .ok_or_else(|| LlvmEmitErrorV2::new(Some(func.id), "TempId out of bounds"))
}

struct SsaCounter {
    next: usize,
}

impl SsaCounter {
    fn new() -> Self {
        Self { next: 0 }
    }

    fn reg(&mut self, prefix: &str) -> String {
        let id = self.next;
        self.next += 1;
        format!("%{prefix}_{id}")
    }

    fn label(&mut self, prefix: &str) -> String {
        let id = self.next;
        self.next += 1;
        format!("{prefix}_{id}")
    }
}

// Zero-initialize any scalar, pointer, Resource handle, record, or nested
// two-payload Result stack slot leaf-by-leaf without emitting @llvm.memset.
fn emit_zero_init_slot(
    out: &mut String,
    plan: &NativePlanV2,
    fn_id: FunctionId,
    slot_ptr: &str,
    ty: PlanTypeV2,
    ptr_align: u32,
    ssa: &mut SsaCounter,
) -> Result<(), LlvmEmitErrorV2> {
    match ty {
        PlanTypeV2::Bool => {
            let _ = writeln!(out, "  store i8 0, ptr {slot_ptr}, align 1");
        }
        PlanTypeV2::IntLiteral | PlanTypeV2::Range(_) | PlanTypeV2::Resource(_) => {
            let _ = writeln!(out, "  store i64 0, ptr {slot_ptr}, align 8");
        }
        PlanTypeV2::SharedRef(_) | PlanTypeV2::MutableRef(_) => {
            let _ = writeln!(out, "  store ptr null, ptr {slot_ptr}, align {ptr_align}");
        }
        PlanTypeV2::Record(rid) => {
            let rec = find_record(plan, rid, Some(fn_id))?;
            for f_idx in 0..rec.fields.len() {
                let fptr = ssa.reg("zrec");
                let _ = writeln!(
                    out,
                    "  {fptr} = getelementptr %BowfinRec_{}, ptr {slot_ptr}, i32 0, i32 {f_idx}",
                    rid.0
                );
                let _ = writeln!(out, "  store i64 0, ptr {fptr}, align 8");
            }
        }
        PlanTypeV2::Result(res_id) => {
            let res = find_result(plan, res_id, Some(fn_id))?;
            let tag_ptr = ssa.reg("zres_tag");
            let ok_ptr = ssa.reg("zres_ok");
            let err_ptr = ssa.reg("zres_err");
            let _ = writeln!(
                out,
                "  {tag_ptr} = getelementptr %{}, ptr {slot_ptr}, i32 0, i32 0",
                res.symbol
            );
            let _ = writeln!(out, "  store i8 0, ptr {tag_ptr}, align 1");
            let _ = writeln!(
                out,
                "  {ok_ptr} = getelementptr %{}, ptr {slot_ptr}, i32 0, i32 1",
                res.symbol
            );
            emit_zero_init_slot(out, plan, fn_id, &ok_ptr, res.ok_ty, ptr_align, ssa)?;
            let _ = writeln!(
                out,
                "  {err_ptr} = getelementptr %{}, ptr {slot_ptr}, i32 0, i32 2",
                res.symbol
            );
            emit_zero_init_slot(out, plan, fn_id, &err_ptr, res.err_ty, ptr_align, ssa)?;
        }
    }
    Ok(())
}

// Copy any scalar, pointer, Resource handle, record, or nested two-payload
// Result value between pointers leaf-by-leaf without emitting @llvm.memcpy.
#[allow(clippy::too_many_arguments)]
fn emit_copy_value_between_ptrs(
    out: &mut String,
    plan: &NativePlanV2,
    fn_id: FunctionId,
    src_ptr: &str,
    dst_ptr: &str,
    ty: PlanTypeV2,
    ptr_align: u32,
    ssa: &mut SsaCounter,
) -> Result<(), LlvmEmitErrorV2> {
    match ty {
        PlanTypeV2::Bool => {
            let v = ssa.reg("b");
            let _ = writeln!(out, "  {v} = load i8, ptr {src_ptr}, align 1");
            let _ = writeln!(out, "  store i8 {v}, ptr {dst_ptr}, align 1");
        }
        PlanTypeV2::IntLiteral | PlanTypeV2::Range(_) | PlanTypeV2::Resource(_) => {
            let v = ssa.reg("i");
            let _ = writeln!(out, "  {v} = load i64, ptr {src_ptr}, align 8");
            let _ = writeln!(out, "  store i64 {v}, ptr {dst_ptr}, align 8");
        }
        PlanTypeV2::SharedRef(_) | PlanTypeV2::MutableRef(_) => {
            let v = ssa.reg("p");
            let _ = writeln!(out, "  {v} = load ptr, ptr {src_ptr}, align {ptr_align}");
            let _ = writeln!(out, "  store ptr {v}, ptr {dst_ptr}, align {ptr_align}");
        }
        PlanTypeV2::Record(rid) => {
            let rec = find_record(plan, rid, Some(fn_id))?;
            for f_idx in 0..rec.fields.len() {
                let sfp = ssa.reg("srf");
                let dfp = ssa.reg("drf");
                let fv = ssa.reg("rfv");
                let _ = writeln!(
                    out,
                    "  {sfp} = getelementptr %BowfinRec_{}, ptr {src_ptr}, i32 0, i32 {f_idx}",
                    rid.0
                );
                let _ = writeln!(out, "  {fv} = load i64, ptr {sfp}, align 8");
                let _ = writeln!(
                    out,
                    "  {dfp} = getelementptr %BowfinRec_{}, ptr {dst_ptr}, i32 0, i32 {f_idx}",
                    rid.0
                );
                let _ = writeln!(out, "  store i64 {fv}, ptr {dfp}, align 8");
            }
        }
        PlanTypeV2::Result(res_id) => {
            let res = find_result(plan, res_id, Some(fn_id))?;
            let stag = ssa.reg("srt");
            let dtag = ssa.reg("drt");
            let vtag = ssa.reg("vrt");
            let sok = ssa.reg("sro");
            let dok = ssa.reg("dro");
            let serr = ssa.reg("sre");
            let derr = ssa.reg("dre");
            let _ = writeln!(
                out,
                "  {stag} = getelementptr %{}, ptr {src_ptr}, i32 0, i32 0",
                res.symbol
            );
            let _ = writeln!(out, "  {vtag} = load i8, ptr {stag}, align 1");
            let _ = writeln!(
                out,
                "  {dtag} = getelementptr %{}, ptr {dst_ptr}, i32 0, i32 0",
                res.symbol
            );
            let _ = writeln!(out, "  store i8 {vtag}, ptr {dtag}, align 1");
            let _ = writeln!(
                out,
                "  {sok} = getelementptr %{}, ptr {src_ptr}, i32 0, i32 1",
                res.symbol
            );
            let _ = writeln!(
                out,
                "  {dok} = getelementptr %{}, ptr {dst_ptr}, i32 0, i32 1",
                res.symbol
            );
            emit_copy_value_between_ptrs(out, plan, fn_id, &sok, &dok, res.ok_ty, ptr_align, ssa)?;
            let _ = writeln!(
                out,
                "  {serr} = getelementptr %{}, ptr {src_ptr}, i32 0, i32 2",
                res.symbol
            );
            let _ = writeln!(
                out,
                "  {derr} = getelementptr %{}, ptr {dst_ptr}, i32 0, i32 2",
                res.symbol
            );
            emit_copy_value_between_ptrs(
                out, plan, fn_id, &serr, &derr, res.err_ty, ptr_align, ssa,
            )?;
        }
    }
    Ok(())
}

/// Emit complete Direct LLVM IR (-O0) for a sealed ValidatedNativePlanV2.
pub(in crate::execution) fn emit_llvm_ir(
    validated: &ValidatedNativePlanV2<'_, '_>,
) -> Result<String, LlvmEmitErrorV2> {
    let plan = validated.plan();
    if plan.abi_version != BOWFIN_ABI_V2_VERSION {
        return Err(LlvmEmitErrorV2::new(
            None,
            "unsupported BowfinAbiV2 version",
        ));
    }
    // Resolve the closed NativeTarget from plan.target_triple and verify that
    // plan.llvm_datalayout matches that target's locked LLVM 18.1.7 datalayout.
    let Some(target) = NativeTarget::from_triple(&plan.target_triple) else {
        return Err(LlvmEmitErrorV2::new(None, "unsupported target triple"));
    };
    if plan.llvm_datalayout != target.llvm_datalayout() {
        return Err(LlvmEmitErrorV2::new(None, "unsupported LLVM datalayout"));
    }

    if validated
        .executable()
        .program
        .functions()
        .get(plan.root.entry.0)
        .is_none()
    {
        return Err(LlvmEmitErrorV2::new(
            None,
            "root entry missing from HIR program",
        ));
    }
    let root_fn = find_function(plan, plan.root.entry, None)?;
    if !root_fn.parameters.is_empty() {
        return Err(LlvmEmitErrorV2::new(
            Some(root_fn.id),
            "root entry function must take zero parameters",
        ));
    }

    let mut out = String::with_capacity(20_480);
    let _ = writeln!(
        out,
        "; BED-038 Stage N2B-2a Direct LLVM IR (BowfinAbiV2 v{})",
        plan.abi_version
    );
    let _ = writeln!(out, "target datalayout = \"{}\"", target.llvm_datalayout());
    let _ = writeln!(out, "target triple = \"{}\"\n", target.triple());
    // Emit hosted GNU non-executable stack ELF note directives strictly on
    // (ObjectFormat::Elf, TargetEnvironment::HostedOs). Bare-metal freestanding
    // ARM EABI ELF targets omit hosted Linux .note.GNU-stack notes (and ARM GAS
    // uses %progbits rather than @progbits), while Windows PE-COFF assemblers
    // reject ELF section directives altogether.
    match (target.object_format(), target.environment()) {
        (ObjectFormat::Elf, TargetEnvironment::HostedOs) => {
            let _ = writeln!(
                out,
                "module asm \".section \\22.note.GNU-stack\\22,\\22\\22,@progbits\""
            );
            let _ = writeln!(out, "module asm \".previous\"\n");
        }
        (ObjectFormat::Elf, TargetEnvironment::Freestanding)
        | (ObjectFormat::PeCoff, TargetEnvironment::HostedOs)
        | (ObjectFormat::PeCoff, TargetEnvironment::Freestanding) => {}
    }

    // Fixed ABI v4 and metadata struct declarations.
    let _ = writeln!(out, "%BowfinCleanupFrameV2 = type {{ ptr, i32, i32 }}");
    let _ = writeln!(
        out,
        "%BowfinStopSiteV2 = type {{ i32, i32, i32, i32, i32, i32 }}"
    );
    let _ = writeln!(out, "%BowfinCallSiteV2 = type {{ i32, i32, i32 }}");
    let _ = writeln!(
        out,
        "%BowfinRangeMetaV2 = type {{ i32, i32, ptr, i64, i64 }}"
    );
    let _ = writeln!(
        out,
        "%BowfinFieldMetaV2 = type {{ i32, i32, i32, i32, ptr }}"
    );
    let _ = writeln!(
        out,
        "%BowfinRecordMetaV2 = type {{ i32, i32, i32, i32, ptr, ptr }}"
    );
    let _ = writeln!(
        out,
        "%BowfinResultMetaV2 = type {{ i32, i32, i32, i32, i32, i32, i32, i32 }}"
    );
    let _ = writeln!(
        out,
        "%BowfinTrustedInvocationMetaV2 = type {{ i32, i32, i32, i32, i32, i32, i32, i32 }}"
    );
    let _ = writeln!(out, "%BowfinFunctionMetaV2 = type {{ i32, i32, ptr }}");
    let _ = writeln!(
        out,
        "%BowfinModuleMetaV2 = type {{ i32, i32, i32, i32, i32, i32, i32, i32, i32, i32, i32, i32, i32, i32, i32, i32, i32, i32, i32, i32, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr }}\n"
    );

    // Nominal record structs.
    for rec in &plan.records {
        if rec.fields.is_empty() {
            return Err(LlvmEmitErrorV2::new(
                None,
                "empty record in Stage N2B-2a plan",
            ));
        }
        let fields_ir = vec!["i64"; rec.fields.len()].join(", ");
        let _ = writeln!(out, "%BowfinRec_{} = type {{ {fields_ir} }}", rec.id.0);
    }

    // Two-payload tagged Result structs in topological ResultTypeId order.
    for res in &plan.results {
        let ok_ir = llvm_storage_type(res.ok_ty).map_err(|m| LlvmEmitErrorV2::new(None, m))?;
        let err_ir = llvm_storage_type(res.err_ty).map_err(|m| LlvmEmitErrorV2::new(None, m))?;
        let _ = writeln!(out, "%{} = type {{ i8, {ok_ir}, {err_ir} }}", res.symbol);
    }

    // Per-function BowfinArgs_<id> and BowfinRet_<id> structs.
    for func in &plan.functions {
        if func.parameters.is_empty() {
            let _ = writeln!(out, "%{} = type {{ i8 }}", func.args_symbol);
        } else {
            let mut param_tys = Vec::with_capacity(func.parameters.len());
            for p in &func.parameters {
                let ir_ty =
                    llvm_storage_type(p.ty).map_err(|m| LlvmEmitErrorV2::new(Some(func.id), m))?;
                param_tys.push(ir_ty);
            }
            let _ = writeln!(
                out,
                "%{} = type {{ {} }}",
                func.args_symbol,
                param_tys.join(", ")
            );
        }

        match func.return_type {
            None => {
                let _ = writeln!(out, "%{} = type {{ i8 }}", func.ret_symbol);
            }
            Some(ret_ty) => {
                let ir_ty = llvm_storage_type(ret_ty)
                    .map_err(|m| LlvmEmitErrorV2::new(Some(func.id), m))?;
                let _ = writeln!(out, "%{} = type {{ {ir_ty} }}", func.ret_symbol);
            }
        }
    }
    let _ = writeln!(out);

    // Runtime primitive declarations (bowfin_rt_v2 boundary only; zero raw libc).
    let _ = writeln!(
        out,
        "declare i32 @bowfin_rt_v2_charge_fuel(ptr, i32, i32) nounwind"
    );
    let _ = writeln!(
        out,
        "declare i32 @bowfin_rt_v2_check_expr_depth(ptr, i32, i32) nounwind"
    );
    let _ = writeln!(
        out,
        "declare i32 @bowfin_rt_v2_check_call_depth(ptr, i32) nounwind"
    );
    let _ = writeln!(out, "declare i32 @bowfin_rt_v2_enter_frame(ptr) nounwind");
    let _ = writeln!(
        out,
        "declare void @bowfin_rt_v2_leave_frame_ok(ptr) nounwind"
    );
    let _ = writeln!(
        out,
        "declare void @bowfin_rt_v2_leave_frame_err(ptr, i32) nounwind"
    );
    let _ = writeln!(
        out,
        "declare void @bowfin_rt_v2_note_return_site(ptr, i32) nounwind"
    );
    let _ = writeln!(
        out,
        "declare i32 @bowfin_rt_v2_trap_range(ptr, i32, i64, i64) nounwind"
    );
    let _ = writeln!(
        out,
        "declare i32 @bowfin_rt_v2_push_cleanup_frame(ptr, ptr, i32) nounwind"
    );
    let _ = writeln!(
        out,
        "declare i32 @bowfin_rt_v2_pop_cleanup_frame(ptr, ptr) nounwind"
    );
    let _ = writeln!(
        out,
        "declare i32 @bowfin_rt_v2_cleanup_sensor_slot(ptr, ptr, i32) nounwind"
    );
    let _ = writeln!(
        out,
        "declare i32 @bowfin_rt_v2_cleanup_transferred_result_slot(ptr, i8, i32) nounwind"
    );
    let _ = writeln!(
        out,
        "declare i32 @bowfin_rt_v2_trusted_open(ptr, ptr, i32, i32, ptr, ptr, ptr) nounwind"
    );
    let _ = writeln!(
        out,
        "declare i32 @bowfin_rt_v2_trusted_read(ptr, ptr, i32, i32, ptr, ptr, ptr, ptr) nounwind"
    );
    let _ = writeln!(
        out,
        "declare i32 @bowfin_rt_v2_trusted_finish(ptr, ptr, i32, i32, i64, ptr, ptr, ptr) nounwind\n"
    );

    let ptr_align = target.pointer_align();

    // Static rodata metadata tables (marking @bowfin_v2_module_meta dllexport on PeCoff).
    emit_rodata_metadata(&mut out, plan, root_fn, target.object_format(), ptr_align)?;

    // Emit every function in the transitive closure.
    for func in &plan.functions {
        emit_function_ir(&mut out, plan, func, ptr_align)?;
    }

    // Emit internal root thunk invoked by bowfin_rt_v2_invoke_root without C UB casts.
    let _ = writeln!(
        out,
        "define internal i32 @bowfin_v2_root_thunk(ptr %ctx, ptr %out_ret) nounwind {{"
    );
    let _ = writeln!(out, "entry:");
    if root_fn.return_type.is_some() {
        let _ = writeln!(
            out,
            "  %st = call i32 @{}(ptr %ctx, ptr null, ptr %out_ret)",
            root_fn.symbol
        );
    } else {
        let _ = writeln!(
            out,
            "  %st = call i32 @{}(ptr %ctx, ptr null, ptr null)",
            root_fn.symbol
        );
    }
    let _ = writeln!(out, "  ret i32 %st");
    let _ = writeln!(out, "}}");

    Ok(out)
}

fn emit_rodata_metadata(
    out: &mut String,
    plan: &NativePlanV2,
    root_fn: &PlanFunctionV2,
    object_format: ObjectFormat,
    ptr_align: u32,
) -> Result<(), LlvmEmitErrorV2> {
    let mut pool = StringPoolLlvm::new();

    let mut range_rows = Vec::with_capacity(plan.ranges.len());
    for r in &plan.ranges {
        let rid =
            u32::try_from(r.id.0).map_err(|_| LlvmEmitErrorV2::new(None, "range_id overflow"))?;
        let (sym, len) = pool.intern(&r.name);
        let nlen = u32::try_from(len)
            .map_err(|_| LlvmEmitErrorV2::new(None, "range name_len overflow"))?;
        range_rows.push(format!(
            "%BowfinRangeMetaV2 {{ i32 {rid}, i32 {nlen}, ptr {sym}, i64 {}, i64 {} }}",
            r.min, r.max
        ));
    }

    let mut field_tables = String::new();
    let mut record_rows = Vec::with_capacity(plan.records.len());
    for rec in &plan.records {
        let rec_id = u32::try_from(rec.id.0)
            .map_err(|_| LlvmEmitErrorV2::new(None, "record_id overflow"))?;
        let (rec_sym, rec_len) = pool.intern(&rec.name);
        let rec_nlen = u32::try_from(rec_len)
            .map_err(|_| LlvmEmitErrorV2::new(None, "record name_len overflow"))?;
        let mut f_rows = Vec::with_capacity(rec.fields.len());
        for f in &rec.fields {
            let fid = u32::try_from(f.id.0)
                .map_err(|_| LlvmEmitErrorV2::new(None, "field_id overflow"))?;
            let rid = u32::try_from(f.range.0)
                .map_err(|_| LlvmEmitErrorV2::new(None, "field range_id overflow"))?;
            let (fsym, flen) = pool.intern(&f.name);
            let fnlen = u32::try_from(flen)
                .map_err(|_| LlvmEmitErrorV2::new(None, "field name_len overflow"))?;
            f_rows.push(format!(
                "%BowfinFieldMetaV2 {{ i32 {fid}, i32 {}, i32 {rid}, i32 {fnlen}, ptr {fsym} }}",
                f.decl_index
            ));
        }
        let f_count = u32::try_from(rec.fields.len())
            .map_err(|_| LlvmEmitErrorV2::new(None, "field_count overflow"))?;
        let ftab_sym = format!("@bowfin_v2_rec_fields_{}", rec.id.0);
        let _ = writeln!(
            field_tables,
            "{ftab_sym} = private unnamed_addr constant [{} x %BowfinFieldMetaV2] [{}], align {ptr_align}",
            rec.fields.len(),
            f_rows.join(", ")
        );
        record_rows.push(format!(
            "%BowfinRecordMetaV2 {{ i32 {rec_id}, i32 {f_count}, i32 {rec_nlen}, i32 0, ptr {rec_sym}, ptr {ftab_sym} }}"
        ));
    }

    let mut fn_rows = Vec::with_capacity(plan.functions.len());
    for func in &plan.functions {
        let fid = u32::try_from(func.id.0)
            .map_err(|_| LlvmEmitErrorV2::new(Some(func.id), "function_id overflow"))?;
        let (sym, len) = pool.intern(&func.name);
        let nlen = u32::try_from(len)
            .map_err(|_| LlvmEmitErrorV2::new(Some(func.id), "function name_len overflow"))?;
        fn_rows.push(format!(
            "%BowfinFunctionMetaV2 {{ i32 {fid}, i32 {nlen}, ptr {sym} }}"
        ));
    }

    let mut result_rows = Vec::with_capacity(plan.results.len());
    for res in &plan.results {
        let res_id = u32::try_from(res.id.0)
            .map_err(|_| LlvmEmitErrorV2::new(None, "result_id overflow"))?;
        let (ok_kind, ok_type_id) = plan_type_meta_tag(res.ok_ty)?;
        let (err_kind, err_type_id) = plan_type_meta_tag(res.err_ty)?;
        result_rows.push(format!(
            "%BowfinResultMetaV2 {{ i32 {res_id}, i32 {}, i32 {ok_kind}, i32 {ok_type_id}, i32 {}, i32 {err_kind}, i32 {err_type_id}, i32 {} }}",
            res.byte_size, res.ok_offset, res.err_offset
        ));
    }

    out.push_str(&pool.defs);
    out.push_str(&field_tables);

    let ranges_ptr = if range_rows.is_empty() {
        "null".to_owned()
    } else {
        let _ = writeln!(
            out,
            "@bowfin_v2_ranges = private unnamed_addr constant [{} x %BowfinRangeMetaV2] [{}], align 8",
            range_rows.len(),
            range_rows.join(", ")
        );
        "@bowfin_v2_ranges".to_owned()
    };

    let records_ptr = if record_rows.is_empty() {
        "null".to_owned()
    } else {
        let _ = writeln!(
            out,
            "@bowfin_v2_records = private unnamed_addr constant [{} x %BowfinRecordMetaV2] [{}], align {ptr_align}",
            record_rows.len(),
            record_rows.join(", ")
        );
        "@bowfin_v2_records".to_owned()
    };

    let stop_sites_ptr = if plan.stop_sites.is_empty() {
        "null".to_owned()
    } else {
        let rows: Vec<String> = plan
            .stop_sites
            .iter()
            .map(|s| {
                format!(
                    "%BowfinStopSiteV2 {{ i32 {}, i32 {}, i32 {}, i32 {}, i32 {}, i32 {} }}",
                    s.op_line, s.op_col, s.expr_line, s.expr_col, s.has_expr, s.range_id
                )
            })
            .collect();
        let _ = writeln!(
            out,
            "@bowfin_v2_stop_sites = private unnamed_addr constant [{} x %BowfinStopSiteV2] [{}], align 4",
            rows.len(),
            rows.join(", ")
        );
        "@bowfin_v2_stop_sites".to_owned()
    };

    let call_sites_ptr = if plan.call_sites.is_empty() {
        "null".to_owned()
    } else {
        let rows: Vec<String> = plan
            .call_sites
            .iter()
            .map(|c| {
                format!(
                    "%BowfinCallSiteV2 {{ i32 {}, i32 {}, i32 {} }}",
                    c.callee_function_id, c.call_line, c.call_col
                )
            })
            .collect();
        let _ = writeln!(
            out,
            "@bowfin_v2_call_sites = private unnamed_addr constant [{} x %BowfinCallSiteV2] [{}], align 4",
            rows.len(),
            rows.join(", ")
        );
        "@bowfin_v2_call_sites".to_owned()
    };

    let functions_ptr = if fn_rows.is_empty() {
        "null".to_owned()
    } else {
        let _ = writeln!(
            out,
            "@bowfin_v2_functions = private unnamed_addr constant [{} x %BowfinFunctionMetaV2] [{}], align {ptr_align}",
            fn_rows.len(),
            fn_rows.join(", ")
        );
        "@bowfin_v2_functions".to_owned()
    };

    let results_ptr = if result_rows.is_empty() {
        "null".to_owned()
    } else {
        let _ = writeln!(
            out,
            "@bowfin_v2_results = private unnamed_addr constant [{} x %BowfinResultMetaV2] [{}], align 4",
            result_rows.len(),
            result_rows.join(", ")
        );
        "@bowfin_v2_results".to_owned()
    };

    let (
        has_trusted_profile,
        default_scenario,
        default_grants_mask,
        default_sensor_limit,
        program_trusted_invocation_count,
        trusted_invocation_count,
        trusted_invocations_ptr,
    ) = if let Some(tp) = &plan.trusted_profile {
        let inv_count = u32::try_from(tp.invocations.len())
            .map_err(|_| LlvmEmitErrorV2::new(None, "trusted_invocation_count overflow"))?;
        let ptr_str = if tp.invocations.is_empty() {
            "null".to_owned()
        } else {
            let rows: Vec<String> = tp
                .invocations
                .iter()
                .map(|row| {
                    format!(
                        "%BowfinTrustedInvocationMetaV2 {{ i32 {}, i32 {}, i32 {}, i32 {}, i32 {}, i32 {}, i32 {}, i32 {} }}",
                        row.ordinal,
                        row.function_id,
                        row.op_binding,
                        row.result_id,
                        row.call_stop_site_id,
                        row.cleanup_stop_site_id,
                        row.deliver_stop_site_id,
                        row.reserved_pad
                    )
                })
                .collect();
            let _ = writeln!(
                out,
                "@bowfin_v2_trusted_invocations = private unnamed_addr constant [{} x %BowfinTrustedInvocationMetaV2] [{}], align 4",
                rows.len(),
                rows.join(", ")
            );
            "@bowfin_v2_trusted_invocations".to_owned()
        };
        (
            1u32,
            tp.default_scenario,
            tp.default_grants_mask,
            tp.default_sensor_limit,
            tp.program_trusted_invocation_count,
            inv_count,
            ptr_str,
        )
    } else {
        (0, 0, 0, 0, 0, 0, "null".to_owned())
    };

    let (ret_kind, ret_type_id, ret_bytes) = root_return_metadata(plan, root_fn)?;
    let root_id = u32::try_from(plan.root.entry.0)
        .map_err(|_| LlvmEmitErrorV2::new(None, "root FunctionId overflow"))?;
    let range_count = u32::try_from(plan.ranges.len())
        .map_err(|_| LlvmEmitErrorV2::new(None, "range_count overflow"))?;
    let record_count = u32::try_from(plan.records.len())
        .map_err(|_| LlvmEmitErrorV2::new(None, "record_count overflow"))?;
    let stop_site_count = u32::try_from(plan.stop_sites.len())
        .map_err(|_| LlvmEmitErrorV2::new(None, "stop_site_count overflow"))?;
    let call_site_count = u32::try_from(plan.call_sites.len())
        .map_err(|_| LlvmEmitErrorV2::new(None, "call_site_count overflow"))?;
    let function_count = u32::try_from(plan.functions.len())
        .map_err(|_| LlvmEmitErrorV2::new(None, "function_count overflow"))?;
    let result_count = u32::try_from(plan.results.len())
        .map_err(|_| LlvmEmitErrorV2::new(None, "result_count overflow"))?;

    // On Windows PE-COFF, annotate @bowfin_v2_module_meta with dllexport in
    // lockstep with bowfin_rt_v2.h's BOWFIN_RT_V2_SESSION_EXPORT entrypoints
    // so MinGW-w64 ld exports bowfin_v2_module_meta in linked .dll images.
    let meta_export_qual = match object_format {
        ObjectFormat::Elf => "constant",
        ObjectFormat::PeCoff => "dllexport constant",
    };
    let _ = writeln!(
        out,
        "@bowfin_v2_module_meta = {meta_export_qual} %BowfinModuleMetaV2 {{ \
         i32 {}, i32 {root_id}, i32 {}, i32 {}, i32 {}, \
         i32 {ret_kind}, i32 {ret_type_id}, i32 {ret_bytes}, \
         i32 {range_count}, i32 {record_count}, i32 {stop_site_count}, i32 {call_site_count}, \
         i32 {function_count}, i32 {result_count}, \
         i32 {has_trusted_profile}, i32 {default_scenario}, i32 {default_grants_mask}, \
         i32 {default_sensor_limit}, i32 {program_trusted_invocation_count}, i32 {trusted_invocation_count}, \
         ptr @bowfin_v2_root_thunk, ptr {ranges_ptr}, ptr {records_ptr}, \
         ptr {stop_sites_ptr}, ptr {call_sites_ptr}, ptr {functions_ptr}, ptr {results_ptr}, \
         ptr {trusted_invocations_ptr} }}, align {ptr_align}\n",
        plan.abi_version, plan.root.fuel_site.0, plan.root.call_depth_site.0, plan.root.call_site.0
    );

    Ok(())
}

// Map an owned non-reference PlanTypeV2 to its (BowfinReturnKindV2, type_id)
// descriptor pair used in BowfinModuleMetaV2 and BowfinResultMetaV2.
pub(in crate::execution) fn plan_type_meta_tag(
    ty: PlanTypeV2,
) -> Result<(u32, u32), LlvmEmitErrorV2> {
    match ty {
        PlanTypeV2::Bool => Ok((BOWFIN_RET_KIND_BOOL, NO_RANGE_ID)),
        PlanTypeV2::Range(rid) => {
            let id = u32::try_from(rid.0)
                .map_err(|_| LlvmEmitErrorV2::new(None, "range_id overflow"))?;
            Ok((BOWFIN_RET_KIND_RANGE, id))
        }
        PlanTypeV2::Record(rec_id) => {
            let id = u32::try_from(rec_id.0)
                .map_err(|_| LlvmEmitErrorV2::new(None, "record_id overflow"))?;
            Ok((BOWFIN_RET_KIND_RECORD, id))
        }
        PlanTypeV2::Result(res_id) => {
            let id = u32::try_from(res_id.0)
                .map_err(|_| LlvmEmitErrorV2::new(None, "result_id overflow"))?;
            Ok((BOWFIN_RET_KIND_RESULT, id))
        }
        PlanTypeV2::Resource(res_ty) => {
            let id = u32::try_from(res_ty.0)
                .map_err(|_| LlvmEmitErrorV2::new(None, "resource_id overflow"))?;
            Ok((BOWFIN_RET_KIND_RESOURCE, id))
        }
        PlanTypeV2::IntLiteral | PlanTypeV2::SharedRef(_) | PlanTypeV2::MutableRef(_) => {
            Err(LlvmEmitErrorV2::new(None, "ineligible metadata value type"))
        }
    }
}

pub(in crate::execution) fn root_return_metadata(
    plan: &NativePlanV2,
    root_fn: &PlanFunctionV2,
) -> Result<(u32, u32, u32), LlvmEmitErrorV2> {
    match root_fn.return_type {
        None => Ok((BOWFIN_RET_KIND_VOID, NO_RANGE_ID, 0)),
        Some(PlanTypeV2::Bool) => Ok((BOWFIN_RET_KIND_BOOL, NO_RANGE_ID, 1)),
        Some(PlanTypeV2::Range(rid)) => {
            let id = u32::try_from(rid.0)
                .map_err(|_| LlvmEmitErrorV2::new(Some(root_fn.id), "range_id overflow"))?;
            Ok((BOWFIN_RET_KIND_RANGE, id, 8))
        }
        Some(PlanTypeV2::Record(rec_id)) => {
            let rec = find_record(plan, rec_id, Some(root_fn.id))?;
            let id = u32::try_from(rec_id.0)
                .map_err(|_| LlvmEmitErrorV2::new(Some(root_fn.id), "record_id overflow"))?;
            let bytes = u32::try_from(rec.fields.len().saturating_mul(8))
                .map_err(|_| LlvmEmitErrorV2::new(Some(root_fn.id), "record byte size overflow"))?;
            Ok((BOWFIN_RET_KIND_RECORD, id, bytes))
        }
        Some(PlanTypeV2::Result(res_id)) => {
            let res = find_result(plan, res_id, Some(root_fn.id))?;
            let id = u32::try_from(res_id.0)
                .map_err(|_| LlvmEmitErrorV2::new(Some(root_fn.id), "result_id overflow"))?;
            Ok((BOWFIN_RET_KIND_RESULT, id, res.byte_size))
        }
        Some(PlanTypeV2::Resource(_)) => Err(LlvmEmitErrorV2::new(
            Some(root_fn.id),
            "root entry cannot return a live Resource",
        )),
        Some(PlanTypeV2::IntLiteral | PlanTypeV2::SharedRef(_) | PlanTypeV2::MutableRef(_)) => Err(
            LlvmEmitErrorV2::new(Some(root_fn.id), "ineligible root return type"),
        ),
    }
}

fn emit_function_ir(
    out: &mut String,
    plan: &NativePlanV2,
    func: &PlanFunctionV2,
    ptr_align: u32,
) -> Result<(), LlvmEmitErrorV2> {
    let mut ssa = SsaCounter::new();
    let fn_id_u32 = u32::try_from(func.id.0)
        .map_err(|_| LlvmEmitErrorV2::new(Some(func.id), "function_id overflow"))?;
    let _ = writeln!(out, "; Bowfin fn {} (FunctionId({}))", func.name, func.id.0);
    let _ = writeln!(
        out,
        "define i32 @{}(ptr %ctx, ptr %args, ptr %out_ret) nounwind {{",
        func.symbol
    );
    let _ = writeln!(out, "entry:");

    if (func.entry_block.0 as usize) >= func.blocks.len() {
        return Err(LlvmEmitErrorV2::new(
            Some(func.id),
            "entry_block out of bounds",
        ));
    }
    let reachable = compute_reachable_blocks(func);

    // Pre-scan reachable call instructions so every scratch BowfinArgs and
    // BowfinRet slot is allocated once in entry (zero dynamic stack growth
    // inside loops).
    let mut call_slots = Vec::new();
    for (b_idx, block) in func.blocks.iter().enumerate() {
        if !reachable[b_idx] {
            continue;
        }
        for op in &block.ops {
            match op {
                PlanOpV2::CallValue { callee, args, .. } => {
                    let callee_fn = find_function(plan, *callee, Some(func.id))?;
                    if callee_fn.return_type.is_none() {
                        return Err(LlvmEmitErrorV2::new(
                            Some(func.id),
                            "CallValue targets no-value callee",
                        ));
                    }
                    call_slots.push(CallScratchSlot {
                        ord: call_slots.len(),
                        callee: *callee,
                        has_args: !args.is_empty(),
                        has_ret: true,
                    });
                }
                PlanOpV2::CallVoid { callee, args, .. } => {
                    let callee_fn = find_function(plan, *callee, Some(func.id))?;
                    if callee_fn.return_type.is_some() {
                        return Err(LlvmEmitErrorV2::new(
                            Some(func.id),
                            "CallVoid targets value-returning callee",
                        ));
                    }
                    call_slots.push(CallScratchSlot {
                        ord: call_slots.len(),
                        callee: *callee,
                        has_args: !args.is_empty(),
                        has_ret: false,
                    });
                }
                _ => {}
            }
        }
    }

    for (idx, p) in func.parameters.iter().enumerate() {
        let ir_ty = llvm_storage_type(p.ty).map_err(|m| LlvmEmitErrorV2::new(Some(func.id), m))?;
        let align = llvm_type_align(plan, p.ty, ptr_align, Some(func.id))?;
        let _ = writeln!(out, "  %param_{idx} = alloca {ir_ty}, align {align}");
    }
    for (idx, l) in func.locals.iter().enumerate() {
        let ir_ty = llvm_storage_type(l.ty).map_err(|m| LlvmEmitErrorV2::new(Some(func.id), m))?;
        let align = llvm_type_align(plan, l.ty, ptr_align, Some(func.id))?;
        let _ = writeln!(out, "  %local_{idx} = alloca {ir_ty}, align {align}");
    }
    for (idx, t) in func.temps.iter().enumerate() {
        let ir_ty = llvm_storage_type(t.ty).map_err(|m| LlvmEmitErrorV2::new(Some(func.id), m))?;
        let align = llvm_type_align(plan, t.ty, ptr_align, Some(func.id))?;
        let _ = writeln!(out, "  %tmp_{idx} = alloca {ir_ty}, align {align}");
    }
    for idx in 0..func.short_circuit_slots.len() {
        let _ = writeln!(out, "  %sc_{idx} = alloca i8, align 1");
    }
    for (idx, slot) in func.result_scrutinee_slots.iter().enumerate() {
        let slot_ty = PlanTypeV2::Result(slot.result);
        let ir_ty =
            llvm_storage_type(slot_ty).map_err(|m| LlvmEmitErrorV2::new(Some(func.id), m))?;
        let align = llvm_type_align(plan, slot_ty, ptr_align, Some(func.id))?;
        let _ = writeln!(out, "  %rslot_{idx} = alloca {ir_ty}, align {align}");
    }
    for idx in 0..func.temp_region_counters.len() {
        let _ = writeln!(out, "  %treg_{idx} = alloca i32, align 4");
    }
    if func.has_resource_custody_frame {
        let _ = writeln!(
            out,
            "  %cleanup_frame = alloca %BowfinCleanupFrameV2, align {ptr_align}"
        );
        for (idx, l) in func.locals.iter().enumerate() {
            if is_cleanup_local_owner(func, l.id) {
                let _ = writeln!(out, "  %cleanup_init_local_{idx} = alloca i8, align 1");
                let is_res_result = matches!(l.ty, PlanTypeV2::Result(_))
                    && plan_type_contains_resource(plan, l.ty)
                        .map_err(|m| LlvmEmitErrorV2::new(Some(func.id), m))?;
                if is_res_result {
                    let _ = writeln!(out, "  %cleanup_moved_local_{idx} = alloca i8, align 1");
                }
            }
        }
        for (idx, p) in func.parameters.iter().enumerate() {
            if is_cleanup_param_owner(func, p.id) {
                let is_res_result = matches!(p.ty, PlanTypeV2::Result(_))
                    && plan_type_contains_resource(plan, p.ty)
                        .map_err(|m| LlvmEmitErrorV2::new(Some(func.id), m))?;
                if is_res_result {
                    let _ = writeln!(out, "  %cleanup_moved_param_{idx} = alloca i8, align 1");
                }
            }
        }
    }
    for slot in &call_slots {
        let callee_fn = find_function(plan, slot.callee, Some(func.id))?;
        if slot.has_args {
            let _ = writeln!(
                out,
                "  %call_args_{} = alloca %{}, align 8",
                slot.ord, callee_fn.args_symbol
            );
        }
        if slot.has_ret {
            let _ = writeln!(
                out,
                "  %call_ret_{} = alloca %{}, align 8",
                slot.ord, callee_fn.ret_symbol
            );
        }
    }

    // Enforce BowfinAbiV2 three-pointer NULL and non-NULL contract at entry.
    let _ = writeln!(out, "  %ctx_bad = icmp eq ptr %ctx, null");
    if func.parameters.is_empty() {
        let _ = writeln!(out, "  %args_bad = icmp ne ptr %args, null");
    } else {
        let _ = writeln!(out, "  %args_bad = icmp eq ptr %args, null");
    }
    if func.return_type.is_none() {
        let _ = writeln!(out, "  %ret_bad = icmp ne ptr %out_ret, null");
    } else {
        let _ = writeln!(out, "  %ret_bad = icmp eq ptr %out_ret, null");
    }
    let _ = writeln!(out, "  %abi_bad_0 = or i1 %ctx_bad, %args_bad");
    let _ = writeln!(out, "  %abi_bad = or i1 %abi_bad_0, %ret_bad");
    let _ = writeln!(out, "  br i1 %abi_bad, label %abi_fail, label %abi_ok");
    let _ = writeln!(out, "abi_fail:");
    let _ = writeln!(out, "  ret i32 8");
    let _ = writeln!(out, "abi_ok:");

    // Deterministically zero-initialize locals, temps, merge slots, scrutinee
    // slots, region counters, and cleanup flags leaf-by-leaf.
    for (idx, l) in func.locals.iter().enumerate() {
        emit_zero_init_slot(
            out,
            plan,
            func.id,
            &format!("%local_{idx}"),
            l.ty,
            ptr_align,
            &mut ssa,
        )?;
    }
    for (idx, t) in func.temps.iter().enumerate() {
        emit_zero_init_slot(
            out,
            plan,
            func.id,
            &format!("%tmp_{idx}"),
            t.ty,
            ptr_align,
            &mut ssa,
        )?;
    }
    for idx in 0..func.short_circuit_slots.len() {
        let _ = writeln!(out, "  store i8 0, ptr %sc_{idx}, align 1");
    }
    for (idx, slot) in func.result_scrutinee_slots.iter().enumerate() {
        emit_zero_init_slot(
            out,
            plan,
            func.id,
            &format!("%rslot_{idx}"),
            PlanTypeV2::Result(slot.result),
            ptr_align,
            &mut ssa,
        )?;
    }
    for idx in 0..func.temp_region_counters.len() {
        let _ = writeln!(out, "  store i32 0, ptr %treg_{idx}, align 4");
    }

    // Unpack incoming parameters from const BowfinArgs_<id> *args.
    for (idx, p) in func.parameters.iter().enumerate() {
        let arg_gep = ssa.reg("arg_ptr");
        let _ = writeln!(
            out,
            "  {arg_gep} = getelementptr %{}, ptr %args, i32 0, i32 {idx}",
            func.args_symbol
        );
        emit_copy_value_between_ptrs(
            out,
            plan,
            func.id,
            &arg_gep,
            &format!("%param_{idx}"),
            p.ty,
            ptr_align,
            &mut ssa,
        )?;
    }

    if func.has_resource_custody_frame {
        let cf_prev = ssa.reg("cf_prev");
        let cf_fn = ssa.reg("cf_fn");
        let cf_pad = ssa.reg("cf_pad");
        let cf_st = ssa.reg("cf_st");
        let _ = writeln!(
            out,
            "  {cf_prev} = getelementptr %BowfinCleanupFrameV2, ptr %cleanup_frame, i32 0, i32 0"
        );
        let _ = writeln!(out, "  store ptr null, ptr {cf_prev}, align {ptr_align}");
        let _ = writeln!(
            out,
            "  {cf_fn} = getelementptr %BowfinCleanupFrameV2, ptr %cleanup_frame, i32 0, i32 1"
        );
        let _ = writeln!(out, "  store i32 0, ptr {cf_fn}, align 4");
        let _ = writeln!(
            out,
            "  {cf_pad} = getelementptr %BowfinCleanupFrameV2, ptr %cleanup_frame, i32 0, i32 2"
        );
        let _ = writeln!(out, "  store i32 0, ptr {cf_pad}, align 4");

        for (idx, l) in func.locals.iter().enumerate() {
            if is_cleanup_local_owner(func, l.id) {
                let _ = writeln!(out, "  store i8 0, ptr %cleanup_init_local_{idx}, align 1");
                if matches!(l.ty, PlanTypeV2::Result(_))
                    && plan_type_contains_resource(plan, l.ty)
                        .map_err(|m| LlvmEmitErrorV2::new(Some(func.id), m))?
                {
                    let _ = writeln!(out, "  store i8 0, ptr %cleanup_moved_local_{idx}, align 1");
                }
            }
        }
        for (idx, p) in func.parameters.iter().enumerate() {
            if is_cleanup_param_owner(func, p.id)
                && matches!(p.ty, PlanTypeV2::Result(_))
                && plan_type_contains_resource(plan, p.ty)
                    .map_err(|m| LlvmEmitErrorV2::new(Some(func.id), m))?
            {
                let _ = writeln!(out, "  store i8 0, ptr %cleanup_moved_param_{idx}, align 1");
            }
        }
        let _ = writeln!(
            out,
            "  {cf_st} = call i32 @bowfin_rt_v2_push_cleanup_frame(ptr %ctx, ptr %cleanup_frame, i32 {fn_id_u32})"
        );
        emit_status_guard(out, &cf_st, &mut ssa);
    }

    let _ = writeln!(out, "  br label %plan_bb_{}", func.entry_block.0);

    let mut next_call_ord = 0usize;
    for (b_idx, block) in func.blocks.iter().enumerate() {
        if !reachable[b_idx] {
            continue;
        }
        let _ = writeln!(out, "plan_bb_{}:", block.id.0);
        for op in &block.ops {
            emit_op_ir(
                out,
                plan,
                func,
                op,
                ptr_align,
                &call_slots,
                &mut next_call_ord,
                &mut ssa,
            )?;
        }
        emit_terminator_ir(out, plan, func, &block.terminator, ptr_align, &mut ssa)?;
    }

    let _ = writeln!(out, "}}\n");
    Ok(())
}

fn emit_status_guard(out: &mut String, status_reg: &str, ssa: &mut SsaCounter) {
    let ok_reg = ssa.reg("ok");
    let cont_lbl = ssa.label("cont");
    let fail_lbl = ssa.label("fail");
    let _ = writeln!(out, "  {ok_reg} = icmp eq i32 {status_reg}, 0");
    let _ = writeln!(
        out,
        "  br i1 {ok_reg}, label %{cont_lbl}, label %{fail_lbl}"
    );
    let _ = writeln!(out, "{fail_lbl}:");
    let _ = writeln!(out, "  ret i32 {status_reg}");
    let _ = writeln!(out, "{cont_lbl}:");
}

#[allow(clippy::too_many_arguments)]
fn emit_checked_i128_range_store(
    out: &mut String,
    plan: &NativePlanV2,
    fn_id: FunctionId,
    val128_reg: &str,
    range: RangeTypeId,
    site_id: u32,
    dst: TempId,
    ssa: &mut SsaCounter,
) -> Result<(), LlvmEmitErrorV2> {
    let r = find_range(plan, range, Some(fn_id))?;
    let lt = ssa.reg("lt_min");
    let gt = ssa.reg("gt_max");
    let oob = ssa.reg("oob");
    let trap_lbl = ssa.label("range_trap");
    let ok_lbl = ssa.label("range_ok");
    let _ = writeln!(out, "  {lt} = icmp slt i128 {val128_reg}, {}", r.min);
    let _ = writeln!(out, "  {gt} = icmp sgt i128 {val128_reg}, {}", r.max);
    let _ = writeln!(out, "  {oob} = or i1 {lt}, {gt}");
    let _ = writeln!(out, "  br i1 {oob}, label %{trap_lbl}, label %{ok_lbl}");

    let _ = writeln!(out, "{trap_lbl}:");
    let lo = ssa.reg("trap_lo");
    let hi_sh = ssa.reg("trap_hi_sh");
    let hi = ssa.reg("trap_hi");
    let st = ssa.reg("trap_st");
    let _ = writeln!(out, "  {lo} = trunc i128 {val128_reg} to i64");
    let _ = writeln!(out, "  {hi_sh} = lshr i128 {val128_reg}, 64");
    let _ = writeln!(out, "  {hi} = trunc i128 {hi_sh} to i64");
    let _ = writeln!(
        out,
        "  {st} = call i32 @bowfin_rt_v2_trap_range(ptr %ctx, i32 {site_id}, i64 {lo}, i64 {hi})"
    );
    let _ = writeln!(out, "  ret i32 {st}");

    let _ = writeln!(out, "{ok_lbl}:");
    let narrowed = ssa.reg("rng64");
    let _ = writeln!(out, "  {narrowed} = trunc i128 {val128_reg} to i64");
    let _ = writeln!(out, "  store i64 {narrowed}, ptr %tmp_{}, align 8", dst.0);
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn emit_op_ir(
    out: &mut String,
    plan: &NativePlanV2,
    func: &PlanFunctionV2,
    op: &PlanOpV2,
    ptr_align: u32,
    call_slots: &[CallScratchSlot],
    next_call_ord: &mut usize,
    ssa: &mut SsaCounter,
) -> Result<(), LlvmEmitErrorV2> {
    let fn_id_u32 = u32::try_from(func.id.0)
        .map_err(|_| LlvmEmitErrorV2::new(Some(func.id), "function_id overflow"))?;
    match op {
        PlanOpV2::ChargeFuel { units, site } => {
            let st = ssa.reg("st");
            let _ = writeln!(
                out,
                "  {st} = call i32 @bowfin_rt_v2_charge_fuel(ptr %ctx, i32 {units}, i32 {})",
                site.0
            );
            emit_status_guard(out, &st, ssa);
        }
        PlanOpV2::CheckExprDepth { depth, site } => {
            let st = ssa.reg("st");
            let _ = writeln!(
                out,
                "  {st} = call i32 @bowfin_rt_v2_check_expr_depth(ptr %ctx, i32 {depth}, i32 {})",
                site.0
            );
            emit_status_guard(out, &st, ssa);
        }
        PlanOpV2::CheckCallDepth { site } => {
            let st = ssa.reg("st");
            let _ = writeln!(
                out,
                "  {st} = call i32 @bowfin_rt_v2_check_call_depth(ptr %ctx, i32 {})",
                site.0
            );
            emit_status_guard(out, &st, ssa);
        }
        PlanOpV2::ConstBool { dst, value } => {
            let byte = u8::from(*value);
            let _ = writeln!(out, "  store i8 {byte}, ptr %tmp_{}, align 1", dst.0);
        }
        PlanOpV2::ConstInt { dst, value } => {
            let _ = writeln!(out, "  store i64 {value}, ptr %tmp_{}, align 8", dst.0);
        }
        PlanOpV2::CheckedRangeConst {
            dst,
            range,
            value,
            site,
        } => {
            let v128 = ssa.reg("lit128");
            let _ = writeln!(out, "  {v128} = sext i64 {value} to i128");
            emit_checked_i128_range_store(out, plan, func.id, &v128, *range, site.0, *dst, ssa)?;
        }
        PlanOpV2::ReadPlace { dst, place } => {
            let (slot_ptr, ty) = resolve_place_ptr(func, *place)?;
            emit_copy_value_between_ptrs(
                out,
                plan,
                func.id,
                &slot_ptr,
                &format!("%tmp_{}", dst.0),
                ty,
                ptr_align,
                ssa,
            )?;
        }
        PlanOpV2::MovePlace { dst, place } => {
            let (slot_ptr, ty) = resolve_place_ptr(func, *place)?;
            emit_copy_value_between_ptrs(
                out,
                plan,
                func.id,
                &slot_ptr,
                &format!("%tmp_{}", dst.0),
                ty,
                ptr_align,
                ssa,
            )?;
            emit_zero_init_slot(out, plan, func.id, &slot_ptr, ty, ptr_align, ssa)?;
            if func.has_resource_custody_frame
                && matches!(ty, PlanTypeV2::Result(_))
                && plan_type_contains_resource(plan, ty)
                    .map_err(|m| LlvmEmitErrorV2::new(Some(func.id), m))?
            {
                match *place {
                    Place::Local(lid) if is_cleanup_local_owner(func, lid) => {
                        let (idx, _) = find_local_slot(func, lid)?;
                        let _ =
                            writeln!(out, "  store i8 1, ptr %cleanup_moved_local_{idx}, align 1");
                    }
                    Place::Parameter(pid) if is_cleanup_param_owner(func, pid) => {
                        let (idx, _) = find_param_slot(func, pid)?;
                        let _ =
                            writeln!(out, "  store i8 1, ptr %cleanup_moved_param_{idx}, align 1");
                    }
                    _ => {}
                }
            }
        }
        PlanOpV2::BorrowPlace { dst, place, .. } => {
            let (slot_ptr, _) = resolve_place_ptr(func, *place)?;
            let _ = writeln!(
                out,
                "  store ptr {slot_ptr}, ptr %tmp_{}, align {ptr_align}",
                dst.0
            );
        }
        PlanOpV2::DerefRead {
            dst,
            reference,
            referent,
        } => {
            let (ref_slot, _) = resolve_place_ptr(func, *reference)?;
            let target_ptr = ssa.reg("dptr");
            let _ = writeln!(
                out,
                "  {target_ptr} = load ptr, ptr {ref_slot}, align {ptr_align}"
            );
            match referent {
                ReferentType::Bool => {
                    let v = ssa.reg("db");
                    let _ = writeln!(out, "  {v} = load i8, ptr {target_ptr}, align 1");
                    let _ = writeln!(out, "  store i8 {v}, ptr %tmp_{}, align 1", dst.0);
                }
                ReferentType::Range(_) => {
                    let v = ssa.reg("di");
                    let _ = writeln!(out, "  {v} = load i64, ptr {target_ptr}, align 8");
                    let _ = writeln!(out, "  store i64 {v}, ptr %tmp_{}, align 8", dst.0);
                }
                ReferentType::Record(_) | ReferentType::Resource(_) => {
                    return Err(LlvmEmitErrorV2::new(
                        Some(func.id),
                        "non-scalar DerefRead in Stage N2B-2a plan",
                    ));
                }
            }
        }
        PlanOpV2::ReadField {
            dst,
            owner,
            record,
            field,
        } => {
            let (owner_ptr, _) = resolve_place_ptr(func, *owner)?;
            let decl_idx = find_field_decl_index(plan, *record, *field, Some(func.id))?;
            let fptr = ssa.reg("fptr");
            let fv = ssa.reg("fval");
            let _ = writeln!(
                out,
                "  {fptr} = getelementptr %BowfinRec_{}, ptr {owner_ptr}, i32 0, i32 {decl_idx}",
                record.0
            );
            let _ = writeln!(out, "  {fv} = load i64, ptr {fptr}, align 8");
            let _ = writeln!(out, "  store i64 {fv}, ptr %tmp_{}, align 8", dst.0);
        }
        PlanOpV2::ReadRefField {
            dst,
            reference,
            record,
            field,
        } => {
            let (ref_slot, _) = resolve_place_ptr(func, *reference)?;
            let rec_ptr = ssa.reg("rptr");
            let decl_idx = find_field_decl_index(plan, *record, *field, Some(func.id))?;
            let fptr = ssa.reg("rfptr");
            let fv = ssa.reg("rfval");
            let _ = writeln!(
                out,
                "  {rec_ptr} = load ptr, ptr {ref_slot}, align {ptr_align}"
            );
            let _ = writeln!(
                out,
                "  {fptr} = getelementptr %BowfinRec_{}, ptr {rec_ptr}, i32 0, i32 {decl_idx}",
                record.0
            );
            let _ = writeln!(out, "  {fv} = load i64, ptr {fptr}, align 8");
            let _ = writeln!(out, "  store i64 {fv}, ptr %tmp_{}, align 8", dst.0);
        }
        PlanOpV2::UnaryNot { dst, operand } => {
            let v = ssa.reg("ub");
            let inv = ssa.reg("unot");
            let _ = writeln!(out, "  {v} = load i8, ptr %tmp_{}, align 1", operand.0);
            let _ = writeln!(out, "  {inv} = xor i8 {v}, 1");
            let _ = writeln!(out, "  store i8 {inv}, ptr %tmp_{}, align 1", dst.0);
        }
        PlanOpV2::CheckedAdd {
            dst,
            left,
            right,
            range,
            site,
        } => {
            // Sign-extend both i64 operands to i128 prior to addition so range
            // checks and 128-bit trap witnesses match the interpreter and C17.
            let lv = ssa.reg("lhs64");
            let rv = ssa.reg("rhs64");
            let l128 = ssa.reg("lhs128");
            let r128 = ssa.reg("rhs128");
            let sum = ssa.reg("sum128");
            let _ = writeln!(out, "  {lv} = load i64, ptr %tmp_{}, align 8", left.0);
            let _ = writeln!(out, "  {rv} = load i64, ptr %tmp_{}, align 8", right.0);
            let _ = writeln!(out, "  {l128} = sext i64 {lv} to i128");
            let _ = writeln!(out, "  {r128} = sext i64 {rv} to i128");
            let _ = writeln!(out, "  {sum} = add i128 {l128}, {r128}");
            emit_checked_i128_range_store(out, plan, func.id, &sum, *range, site.0, *dst, ssa)?;
        }
        PlanOpV2::CheckedSub {
            dst,
            left,
            right,
            range,
            site,
        } => {
            let lv = ssa.reg("lhs64");
            let rv = ssa.reg("rhs64");
            let l128 = ssa.reg("lhs128");
            let r128 = ssa.reg("rhs128");
            let diff = ssa.reg("diff128");
            let _ = writeln!(out, "  {lv} = load i64, ptr %tmp_{}, align 8", left.0);
            let _ = writeln!(out, "  {rv} = load i64, ptr %tmp_{}, align 8", right.0);
            let _ = writeln!(out, "  {l128} = sext i64 {lv} to i128");
            let _ = writeln!(out, "  {r128} = sext i64 {rv} to i128");
            let _ = writeln!(out, "  {diff} = sub i128 {l128}, {r128}");
            emit_checked_i128_range_store(out, plan, func.id, &diff, *range, site.0, *dst, ssa)?;
        }
        PlanOpV2::CompareNumeric {
            dst,
            op,
            left,
            right,
        } => {
            let lv = ssa.reg("cl");
            let rv = ssa.reg("cr");
            let bit = ssa.reg("cmp1");
            let byte = ssa.reg("cmp8");
            let pred = match op {
                NumericCmpOp::LessEqual => "sle",
                NumericCmpOp::Equal => "eq",
            };
            let _ = writeln!(out, "  {lv} = load i64, ptr %tmp_{}, align 8", left.0);
            let _ = writeln!(out, "  {rv} = load i64, ptr %tmp_{}, align 8", right.0);
            let _ = writeln!(out, "  {bit} = icmp {pred} i64 {lv}, {rv}");
            let _ = writeln!(out, "  {byte} = zext i1 {bit} to i8");
            let _ = writeln!(out, "  store i8 {byte}, ptr %tmp_{}, align 1", dst.0);
        }
        PlanOpV2::CompareBoolEq { dst, left, right } => {
            let lv = ssa.reg("bl");
            let rv = ssa.reg("br");
            let bit = ssa.reg("bcmp1");
            let byte = ssa.reg("bcmp8");
            let _ = writeln!(out, "  {lv} = load i8, ptr %tmp_{}, align 1", left.0);
            let _ = writeln!(out, "  {rv} = load i8, ptr %tmp_{}, align 1", right.0);
            let _ = writeln!(out, "  {bit} = icmp eq i8 {lv}, {rv}");
            let _ = writeln!(out, "  {byte} = zext i1 {bit} to i8");
            let _ = writeln!(out, "  store i8 {byte}, ptr %tmp_{}, align 1", dst.0);
        }
        PlanOpV2::ConstructRecord {
            dst,
            record,
            fields_in_decl_order,
        } => {
            for (decl_idx, &(_, src_tid)) in fields_in_decl_order.iter().enumerate() {
                let fv = ssa.reg("cfv");
                let fp = ssa.reg("cfp");
                let _ = writeln!(out, "  {fv} = load i64, ptr %tmp_{}, align 8", src_tid.0);
                let _ = writeln!(
                    out,
                    "  {fp} = getelementptr %BowfinRec_{}, ptr %tmp_{}, i32 0, i32 {decl_idx}",
                    record.0, dst.0
                );
                let _ = writeln!(out, "  store i64 {fv}, ptr {fp}, align 8");
            }
        }
        PlanOpV2::ConstructResult {
            dst,
            result,
            tag,
            payload,
        } => {
            let res = find_result(plan, *result, Some(func.id))?;
            let tag_ptr = ssa.reg("cres_tag");
            let ok_ptr = ssa.reg("cres_ok");
            let err_ptr = ssa.reg("cres_err");
            let dst_ptr = format!("%tmp_{}", dst.0);
            let src_ptr = format!("%tmp_{}", payload.0);
            let tag_byte = match tag {
                ResultTag::Ok => 0u8,
                ResultTag::Error => 1u8,
            };
            let _ = writeln!(
                out,
                "  {tag_ptr} = getelementptr %{}, ptr {dst_ptr}, i32 0, i32 0",
                res.symbol
            );
            let _ = writeln!(out, "  store i8 {tag_byte}, ptr {tag_ptr}, align 1");
            let _ = writeln!(
                out,
                "  {ok_ptr} = getelementptr %{}, ptr {dst_ptr}, i32 0, i32 1",
                res.symbol
            );
            let _ = writeln!(
                out,
                "  {err_ptr} = getelementptr %{}, ptr {dst_ptr}, i32 0, i32 2",
                res.symbol
            );
            match tag {
                ResultTag::Ok => {
                    emit_copy_value_between_ptrs(
                        out, plan, func.id, &src_ptr, &ok_ptr, res.ok_ty, ptr_align, ssa,
                    )?;
                    emit_zero_init_slot(out, plan, func.id, &err_ptr, res.err_ty, ptr_align, ssa)?;
                }
                ResultTag::Error => {
                    emit_zero_init_slot(out, plan, func.id, &ok_ptr, res.ok_ty, ptr_align, ssa)?;
                    emit_copy_value_between_ptrs(
                        out, plan, func.id, &src_ptr, &err_ptr, res.err_ty, ptr_align, ssa,
                    )?;
                }
            }
        }
        PlanOpV2::CallValue {
            dst,
            callee,
            args,
            call_site,
            invoke_site,
        } => {
            let slot = call_slots[*next_call_ord];
            *next_call_ord += 1;
            emit_call_ir(
                out,
                plan,
                func,
                slot,
                *callee,
                args,
                call_site.0,
                invoke_site.0,
                Some(*dst),
                ptr_align,
                ssa,
            )?;
        }
        PlanOpV2::CallVoid {
            callee,
            args,
            call_site,
            invoke_site,
        } => {
            let slot = call_slots[*next_call_ord];
            *next_call_ord += 1;
            emit_call_ir(
                out,
                plan,
                func,
                slot,
                *callee,
                args,
                call_site.0,
                invoke_site.0,
                None,
                ptr_align,
                ssa,
            )?;
        }
        PlanOpV2::TrustedOpen {
            dst,
            ordinal,
            result,
            ..
        } => {
            let res = find_result(plan, *result, Some(func.id))?;
            let dst_ptr = format!("%tmp_{}", dst.0);
            let tag_ptr = ssa.reg("topen_tag");
            let ok_ptr = ssa.reg("topen_ok");
            let err_ptr = ssa.reg("topen_err");
            let st = ssa.reg("topen_st");
            let _ = writeln!(
                out,
                "  {tag_ptr} = getelementptr %{}, ptr {dst_ptr}, i32 0, i32 0",
                res.symbol
            );
            let _ = writeln!(
                out,
                "  {ok_ptr} = getelementptr %{}, ptr {dst_ptr}, i32 0, i32 1",
                res.symbol
            );
            let _ = writeln!(
                out,
                "  {err_ptr} = getelementptr %{}, ptr {dst_ptr}, i32 0, i32 2",
                res.symbol
            );
            let _ = writeln!(
                out,
                "  {st} = call i32 @bowfin_rt_v2_trusted_open(ptr %ctx, ptr @bowfin_v2_module_meta, i32 {ordinal}, i32 {fn_id_u32}, ptr {tag_ptr}, ptr {ok_ptr}, ptr {err_ptr})"
            );
            emit_status_guard(out, &st, ssa);
        }
        PlanOpV2::TrustedRead {
            dst,
            ordinal,
            result,
            sensor_ref,
            ..
        } => {
            let res = find_result(plan, *result, Some(func.id))?;
            let dst_ptr = format!("%tmp_{}", dst.0);
            let sref = ssa.reg("tread_ref");
            let tag_ptr = ssa.reg("tread_tag");
            let ok_ptr = ssa.reg("tread_ok");
            let err_ptr = ssa.reg("tread_err");
            let st = ssa.reg("tread_st");
            let _ = writeln!(
                out,
                "  {sref} = load ptr, ptr %tmp_{}, align {ptr_align}",
                sensor_ref.0
            );
            let _ = writeln!(
                out,
                "  {tag_ptr} = getelementptr %{}, ptr {dst_ptr}, i32 0, i32 0",
                res.symbol
            );
            let _ = writeln!(
                out,
                "  {ok_ptr} = getelementptr %{}, ptr {dst_ptr}, i32 0, i32 1",
                res.symbol
            );
            let _ = writeln!(
                out,
                "  {err_ptr} = getelementptr %{}, ptr {dst_ptr}, i32 0, i32 2",
                res.symbol
            );
            let _ = writeln!(
                out,
                "  {st} = call i32 @bowfin_rt_v2_trusted_read(ptr %ctx, ptr @bowfin_v2_module_meta, i32 {ordinal}, i32 {fn_id_u32}, ptr {sref}, ptr {tag_ptr}, ptr {ok_ptr}, ptr {err_ptr})"
            );
            emit_status_guard(out, &st, ssa);
        }
        PlanOpV2::TrustedFinish {
            dst,
            ordinal,
            result,
            sensor,
            ..
        } => {
            let res = find_result(plan, *result, Some(func.id))?;
            let dst_ptr = format!("%tmp_{}", dst.0);
            let sh = ssa.reg("tfin_h");
            let tag_ptr = ssa.reg("tfin_tag");
            let ok_ptr = ssa.reg("tfin_ok");
            let err_ptr = ssa.reg("tfin_err");
            let st = ssa.reg("tfin_st");
            let _ = writeln!(out, "  {sh} = load i64, ptr %tmp_{}, align 8", sensor.0);
            let _ = writeln!(
                out,
                "  {tag_ptr} = getelementptr %{}, ptr {dst_ptr}, i32 0, i32 0",
                res.symbol
            );
            let _ = writeln!(
                out,
                "  {ok_ptr} = getelementptr %{}, ptr {dst_ptr}, i32 0, i32 1",
                res.symbol
            );
            let _ = writeln!(
                out,
                "  {err_ptr} = getelementptr %{}, ptr {dst_ptr}, i32 0, i32 2",
                res.symbol
            );
            let _ = writeln!(
                out,
                "  {st} = call i32 @bowfin_rt_v2_trusted_finish(ptr %ctx, ptr @bowfin_v2_module_meta, i32 {ordinal}, i32 {fn_id_u32}, i64 {sh}, ptr {tag_ptr}, ptr {ok_ptr}, ptr {err_ptr})"
            );
            emit_status_guard(out, &st, ssa);
        }
        PlanOpV2::WriteLocal {
            local,
            src,
            is_init,
        } => {
            let (idx, ty) = find_local_slot(func, *local)?;
            emit_copy_value_between_ptrs(
                out,
                plan,
                func.id,
                &format!("%tmp_{}", src.0),
                &format!("%local_{idx}"),
                ty,
                ptr_align,
                ssa,
            )?;
            if *is_init
                && func.has_resource_custody_frame
                && is_cleanup_local_owner(func, *local)
                && matches!(ty, PlanTypeV2::Result(_))
                && plan_type_contains_resource(plan, ty)
                    .map_err(|m| LlvmEmitErrorV2::new(Some(func.id), m))?
            {
                let _ = writeln!(out, "  store i8 0, ptr %cleanup_moved_local_{idx}, align 1");
            }
        }
        PlanOpV2::ReplaceOwnedRecord { local, src, .. } => {
            let (idx, ty) = find_local_slot(func, *local)?;
            emit_copy_value_between_ptrs(
                out,
                plan,
                func.id,
                &format!("%tmp_{}", src.0),
                &format!("%local_{idx}"),
                ty,
                ptr_align,
                ssa,
            )?;
        }
        PlanOpV2::WriteField {
            owner,
            record,
            field,
            src,
        } => {
            let (owner_idx, _) = find_local_slot(func, *owner)?;
            let decl_idx = find_field_decl_index(plan, *record, *field, Some(func.id))?;
            let fv = ssa.reg("wfv");
            let fp = ssa.reg("wfp");
            let _ = writeln!(out, "  {fv} = load i64, ptr %tmp_{}, align 8", src.0);
            let _ = writeln!(
                out,
                "  {fp} = getelementptr %BowfinRec_{}, ptr %local_{owner_idx}, i32 0, i32 {decl_idx}",
                record.0
            );
            let _ = writeln!(out, "  store i64 {fv}, ptr {fp}, align 8");
        }
        PlanOpV2::WriteRefField {
            reference,
            record,
            field,
            src,
        } => {
            let (ref_slot, _) = resolve_place_ptr(func, *reference)?;
            let rec_ptr = ssa.reg("wrptr");
            let decl_idx = find_field_decl_index(plan, *record, *field, Some(func.id))?;
            let fv = ssa.reg("wrfv");
            let fp = ssa.reg("wrfp");
            let _ = writeln!(
                out,
                "  {rec_ptr} = load ptr, ptr {ref_slot}, align {ptr_align}"
            );
            let _ = writeln!(out, "  {fv} = load i64, ptr %tmp_{}, align 8", src.0);
            let _ = writeln!(
                out,
                "  {fp} = getelementptr %BowfinRec_{}, ptr {rec_ptr}, i32 0, i32 {decl_idx}",
                record.0
            );
            let _ = writeln!(out, "  store i64 {fv}, ptr {fp}, align 8");
        }
        PlanOpV2::DerefWrite {
            reference,
            referent,
            src,
        } => {
            let (ref_slot, _) = resolve_place_ptr(func, *reference)?;
            let target_ptr = ssa.reg("dwptr");
            let _ = writeln!(
                out,
                "  {target_ptr} = load ptr, ptr {ref_slot}, align {ptr_align}"
            );
            match referent {
                ReferentType::Bool => {
                    let v = ssa.reg("dwb");
                    let _ = writeln!(out, "  {v} = load i8, ptr %tmp_{}, align 1", src.0);
                    let _ = writeln!(out, "  store i8 {v}, ptr {target_ptr}, align 1");
                }
                ReferentType::Range(_) => {
                    let v = ssa.reg("dwi");
                    let _ = writeln!(out, "  {v} = load i64, ptr %tmp_{}, align 8", src.0);
                    let _ = writeln!(out, "  store i64 {v}, ptr {target_ptr}, align 8");
                }
                ReferentType::Record(_) | ReferentType::Resource(_) => {
                    return Err(LlvmEmitErrorV2::new(
                        Some(func.id),
                        "non-scalar DerefWrite in Stage N2B-2a plan",
                    ));
                }
            }
        }
        PlanOpV2::WriteShortCircuitSlot { slot, src } => {
            let v = ssa.reg("scw");
            let _ = writeln!(out, "  {v} = load i8, ptr %tmp_{}, align 1", src.0);
            let _ = writeln!(out, "  store i8 {v}, ptr %sc_{}, align 1", slot.0);
        }
        PlanOpV2::ReadShortCircuitSlot { dst, slot } => {
            let v = ssa.reg("scr");
            let _ = writeln!(out, "  {v} = load i8, ptr %sc_{}, align 1", slot.0);
            let _ = writeln!(out, "  store i8 {v}, ptr %tmp_{}, align 1", dst.0);
        }
        PlanOpV2::WriteResultScrutineeSlot { slot, result, src } => {
            emit_copy_value_between_ptrs(
                out,
                plan,
                func.id,
                &format!("%tmp_{}", src.0),
                &format!("%rslot_{}", slot.0),
                PlanTypeV2::Result(*result),
                ptr_align,
                ssa,
            )?;
        }
        PlanOpV2::BindResultPayload {
            local,
            slot,
            result,
            tag,
        } => {
            let (local_idx, local_ty) = find_local_slot(func, *local)?;
            let res = find_result(plan, *result, Some(func.id))?;
            let field_idx = match tag {
                ResultTag::Ok => 1u32,
                ResultTag::Error => 2u32,
            };
            let payload_ptr = ssa.reg("bpay");
            let _ = writeln!(
                out,
                "  {payload_ptr} = getelementptr %{}, ptr %rslot_{}, i32 0, i32 {field_idx}",
                res.symbol, slot.0
            );
            emit_copy_value_between_ptrs(
                out,
                plan,
                func.id,
                &payload_ptr,
                &format!("%local_{local_idx}"),
                local_ty,
                ptr_align,
                ssa,
            )?;
            if func.has_resource_custody_frame
                && is_cleanup_local_owner(func, *local)
                && matches!(local_ty, PlanTypeV2::Result(_))
                && plan_type_contains_resource(plan, local_ty)
                    .map_err(|m| LlvmEmitErrorV2::new(Some(func.id), m))?
            {
                let _ = writeln!(
                    out,
                    "  store i8 0, ptr %cleanup_moved_local_{local_idx}, align 1"
                );
            }
        }
        PlanOpV2::ForwardResultError {
            dst,
            slot,
            inner,
            outer,
        } => {
            let inner_res = find_result(plan, *inner, Some(func.id))?;
            let outer_res = find_result(plan, *outer, Some(func.id))?;
            let dst_ptr = format!("%tmp_{}", dst.0);
            let tag_ptr = ssa.reg("fwd_tag");
            let ok_ptr = ssa.reg("fwd_ok");
            let dst_err_ptr = ssa.reg("fwd_derr");
            let src_err_ptr = ssa.reg("fwd_serr");
            let _ = writeln!(
                out,
                "  {tag_ptr} = getelementptr %{}, ptr {dst_ptr}, i32 0, i32 0",
                outer_res.symbol
            );
            let _ = writeln!(out, "  store i8 1, ptr {tag_ptr}, align 1");
            let _ = writeln!(
                out,
                "  {ok_ptr} = getelementptr %{}, ptr {dst_ptr}, i32 0, i32 1",
                outer_res.symbol
            );
            emit_zero_init_slot(out, plan, func.id, &ok_ptr, outer_res.ok_ty, ptr_align, ssa)?;
            let _ = writeln!(
                out,
                "  {src_err_ptr} = getelementptr %{}, ptr %rslot_{}, i32 0, i32 2",
                inner_res.symbol, slot.0
            );
            let _ = writeln!(
                out,
                "  {dst_err_ptr} = getelementptr %{}, ptr {dst_ptr}, i32 0, i32 2",
                outer_res.symbol
            );
            emit_copy_value_between_ptrs(
                out,
                plan,
                func.id,
                &src_err_ptr,
                &dst_err_ptr,
                outer_res.err_ty,
                ptr_align,
                ssa,
            )?;
        }
        PlanOpV2::EnterCleanupScope { scope_id } => {
            let scope = func
                .cleanup_scopes
                .get(*scope_id as usize)
                .ok_or_else(|| LlvmEmitErrorV2::new(Some(func.id), "EnterCleanupScope OOB"))?;
            for &lid in &scope.owners_lifo {
                let (idx, _) = find_local_slot(func, lid)?;
                let _ = writeln!(out, "  store i8 0, ptr %cleanup_init_local_{idx}, align 1");
            }
        }
        PlanOpV2::MarkCleanupOwnerInit { local } => {
            let (idx, _) = find_local_slot(func, *local)?;
            let _ = writeln!(out, "  store i8 1, ptr %cleanup_init_local_{idx}, align 1");
        }
        PlanOpV2::CleanupLocalOwner { local, site } => {
            let (idx, lty) = find_local_slot(func, *local)?;
            let flag = ssa.reg("cl_flag");
            let is_init = ssa.reg("cl_init");
            let run_lbl = ssa.label("cl_run");
            let done_lbl = ssa.label("cl_done");
            let _ = writeln!(
                out,
                "  {flag} = load i8, ptr %cleanup_init_local_{idx}, align 1"
            );
            let _ = writeln!(out, "  {is_init} = icmp ne i8 {flag}, 0");
            let _ = writeln!(
                out,
                "  br i1 {is_init}, label %{run_lbl}, label %{done_lbl}"
            );
            let _ = writeln!(out, "{run_lbl}:");
            match lty {
                PlanTypeV2::Resource(_) => {
                    let st = ssa.reg("cl_st");
                    let _ = writeln!(
                        out,
                        "  {st} = call i32 @bowfin_rt_v2_cleanup_sensor_slot(ptr %ctx, ptr %local_{idx}, i32 {})",
                        site.0
                    );
                    emit_status_guard(out, &st, ssa);
                }
                PlanTypeV2::Result(_) => {
                    let moved = ssa.reg("cl_mvd");
                    let st = ssa.reg("cl_st");
                    let _ = writeln!(
                        out,
                        "  {moved} = load i8, ptr %cleanup_moved_local_{idx}, align 1"
                    );
                    let _ = writeln!(
                        out,
                        "  {st} = call i32 @bowfin_rt_v2_cleanup_transferred_result_slot(ptr %ctx, i8 {moved}, i32 {})",
                        site.0
                    );
                    emit_status_guard(out, &st, ssa);
                }
                _ => {
                    return Err(LlvmEmitErrorV2::new(
                        Some(func.id),
                        "CleanupLocalOwner targets non-resource local",
                    ));
                }
            }
            let _ = writeln!(out, "  store i8 0, ptr %cleanup_init_local_{idx}, align 1");
            let _ = writeln!(out, "  br label %{done_lbl}");
            let _ = writeln!(out, "{done_lbl}:");
        }
        PlanOpV2::CleanupParamOwner { param, site } => {
            let (idx, pty) = find_param_slot(func, *param)?;
            match pty {
                PlanTypeV2::Resource(_) => {
                    let st = ssa.reg("cp_st");
                    let _ = writeln!(
                        out,
                        "  {st} = call i32 @bowfin_rt_v2_cleanup_sensor_slot(ptr %ctx, ptr %param_{idx}, i32 {})",
                        site.0
                    );
                    emit_status_guard(out, &st, ssa);
                }
                PlanTypeV2::Result(_) => {
                    let moved = ssa.reg("cp_mvd");
                    let st = ssa.reg("cp_st");
                    let _ = writeln!(
                        out,
                        "  {moved} = load i8, ptr %cleanup_moved_param_{idx}, align 1"
                    );
                    let _ = writeln!(
                        out,
                        "  {st} = call i32 @bowfin_rt_v2_cleanup_transferred_result_slot(ptr %ctx, i8 {moved}, i32 {})",
                        site.0
                    );
                    emit_status_guard(out, &st, ssa);
                }
                _ => {
                    return Err(LlvmEmitErrorV2::new(
                        Some(func.id),
                        "CleanupParamOwner targets non-resource parameter",
                    ));
                }
            }
        }
        PlanOpV2::ResetTempRegionCounter { counter } => {
            let _ = writeln!(out, "  store i32 0, ptr %treg_{}, align 4", counter.0);
        }
        PlanOpV2::IncrementTempRegionCounter { counter } => {
            let cur = ssa.reg("tcur");
            let nxt = ssa.reg("tnxt");
            let _ = writeln!(out, "  {cur} = load i32, ptr %treg_{}, align 4", counter.0);
            let _ = writeln!(out, "  {nxt} = add i32 {cur}, 1");
            let _ = writeln!(out, "  store i32 {nxt}, ptr %treg_{}, align 4", counter.0);
        }
        PlanOpV2::RetireTempRegionOwners { counter, site } => {
            let hdr_lbl = ssa.label("tret_hdr");
            let body_lbl = ssa.label("tret_body");
            let exit_lbl = ssa.label("tret_exit");
            let cnt = ssa.reg("tcnt");
            let has = ssa.reg("thas");
            let st = ssa.reg("tst");
            let cnt2 = ssa.reg("tcnt2");
            let dec = ssa.reg("tdec");
            let _ = writeln!(out, "  br label %{hdr_lbl}");
            let _ = writeln!(out, "{hdr_lbl}:");
            let _ = writeln!(out, "  {cnt} = load i32, ptr %treg_{}, align 4", counter.0);
            let _ = writeln!(out, "  {has} = icmp ugt i32 {cnt}, 0");
            let _ = writeln!(out, "  br i1 {has}, label %{body_lbl}, label %{exit_lbl}");
            let _ = writeln!(out, "{body_lbl}:");
            let _ = writeln!(
                out,
                "  {st} = call i32 @bowfin_rt_v2_charge_fuel(ptr %ctx, i32 1, i32 {})",
                site.0
            );
            emit_status_guard(out, &st, ssa);
            let _ = writeln!(out, "  {cnt2} = load i32, ptr %treg_{}, align 4", counter.0);
            let _ = writeln!(out, "  {dec} = sub i32 {cnt2}, 1");
            let _ = writeln!(out, "  store i32 {dec}, ptr %treg_{}, align 4", counter.0);
            let _ = writeln!(out, "  br label %{hdr_lbl}");
            let _ = writeln!(out, "{exit_lbl}:");
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn emit_call_ir(
    out: &mut String,
    plan: &NativePlanV2,
    func: &PlanFunctionV2,
    slot: CallScratchSlot,
    callee: FunctionId,
    args: &[TempId],
    call_site_id: u32,
    invoke_site_id: u32,
    dst: Option<TempId>,
    ptr_align: u32,
    ssa: &mut SsaCounter,
) -> Result<(), LlvmEmitErrorV2> {
    let callee_fn = find_function(plan, callee, Some(func.id))?;
    let registered_temp_param_count = callee_fn
        .parameters
        .iter()
        .filter(|p| matches!(p.ty, PlanTypeV2::Result(_) | PlanTypeV2::Resource(_)))
        .count();
    let args_ptr = if args.is_empty() {
        "null".to_owned()
    } else {
        let scratch = format!("%call_args_{}", slot.ord);
        for (a_idx, &arg_tid) in args.iter().enumerate() {
            let arg_ty = resolve_temp_type(func, arg_tid)?;
            let gep = ssa.reg("carg");
            let _ = writeln!(
                out,
                "  {gep} = getelementptr %{}, ptr {scratch}, i32 0, i32 {a_idx}",
                callee_fn.args_symbol
            );
            emit_copy_value_between_ptrs(
                out,
                plan,
                func.id,
                &format!("%tmp_{}", arg_tid.0),
                &gep,
                arg_ty,
                ptr_align,
                ssa,
            )?;
        }
        scratch
    };

    let ret_ptr = if dst.is_some() {
        if callee_fn.return_type.is_none() {
            return Err(LlvmEmitErrorV2::new(
                Some(func.id),
                "CallValue targets no-value callee",
            ));
        }
        format!("%call_ret_{}", slot.ord)
    } else {
        if callee_fn.return_type.is_some() {
            return Err(LlvmEmitErrorV2::new(
                Some(func.id),
                "CallVoid targets value-returning callee",
            ));
        }
        "null".to_owned()
    };

    let st_enter = ssa.reg("st_enter");
    let _ = writeln!(
        out,
        "  {st_enter} = call i32 @bowfin_rt_v2_enter_frame(ptr %ctx)"
    );
    emit_status_guard(out, &st_enter, ssa);

    for _ in 0..registered_temp_param_count {
        let st_ptake = ssa.reg("st_ptake");
        let pt_ok = ssa.reg("pt_ok");
        let pt_cont = ssa.label("pt_cont");
        let pt_fail = ssa.label("pt_fail");
        let _ = writeln!(
            out,
            "  {st_ptake} = call i32 @bowfin_rt_v2_charge_fuel(ptr %ctx, i32 1, i32 {invoke_site_id})"
        );
        let _ = writeln!(out, "  {pt_ok} = icmp eq i32 {st_ptake}, 0");
        let _ = writeln!(out, "  br i1 {pt_ok}, label %{pt_cont}, label %{pt_fail}");
        let _ = writeln!(out, "{pt_fail}:");
        let _ = writeln!(
            out,
            "  call void @bowfin_rt_v2_leave_frame_err(ptr %ctx, i32 {call_site_id})"
        );
        let _ = writeln!(out, "  ret i32 {st_ptake}");
        let _ = writeln!(out, "{pt_cont}:");
    }

    let st_call = ssa.reg("st_call");
    let ok_reg = ssa.reg("call_ok");
    let ok_lbl = ssa.label("call_ok");
    let err_lbl = ssa.label("call_err");
    let _ = writeln!(
        out,
        "  {st_call} = call i32 @{}(ptr %ctx, ptr {args_ptr}, ptr {ret_ptr})",
        callee_fn.symbol
    );
    let _ = writeln!(out, "  {ok_reg} = icmp eq i32 {st_call}, 0");
    let _ = writeln!(out, "  br i1 {ok_reg}, label %{ok_lbl}, label %{err_lbl}");
    let _ = writeln!(out, "{err_lbl}:");
    let _ = writeln!(
        out,
        "  call void @bowfin_rt_v2_leave_frame_err(ptr %ctx, i32 {call_site_id})"
    );
    let _ = writeln!(out, "  ret i32 {st_call}");
    let _ = writeln!(out, "{ok_lbl}:");
    let _ = writeln!(out, "  call void @bowfin_rt_v2_leave_frame_ok(ptr %ctx)");

    if let Some(dst_tid) = dst {
        let dst_ty = resolve_temp_type(func, dst_tid)?;
        let ret_gep = ssa.reg("cret");
        let _ = writeln!(
            out,
            "  {ret_gep} = getelementptr %{}, ptr {ret_ptr}, i32 0, i32 0",
            callee_fn.ret_symbol
        );
        emit_copy_value_between_ptrs(
            out,
            plan,
            func.id,
            &ret_gep,
            &format!("%tmp_{}", dst_tid.0),
            dst_ty,
            ptr_align,
            ssa,
        )?;
    }

    Ok(())
}

fn emit_terminator_ir(
    out: &mut String,
    plan: &NativePlanV2,
    func: &PlanFunctionV2,
    term: &PlanTerminatorV2,
    ptr_align: u32,
    ssa: &mut SsaCounter,
) -> Result<(), LlvmEmitErrorV2> {
    match term {
        PlanTerminatorV2::Goto { target } => {
            let _ = writeln!(out, "  br label %plan_bb_{}", target.0);
        }
        PlanTerminatorV2::Branch {
            cond,
            then_target,
            else_target,
        } => {
            let cv = ssa.reg("cond8");
            let cb = ssa.reg("cond1");
            let _ = writeln!(out, "  {cv} = load i8, ptr %tmp_{}, align 1", cond.0);
            let _ = writeln!(out, "  {cb} = icmp ne i8 {cv}, 0");
            let _ = writeln!(
                out,
                "  br i1 {cb}, label %plan_bb_{}, label %plan_bb_{}",
                then_target.0, else_target.0
            );
        }
        PlanTerminatorV2::BranchResult {
            slot,
            result,
            ok_target,
            error_target,
        } => {
            let res = find_result(plan, *result, Some(func.id))?;
            let tag_ptr = ssa.reg("rtag_ptr");
            let tag_val = ssa.reg("rtag8");
            let is_ok = ssa.reg("ris_ok");
            let _ = writeln!(
                out,
                "  {tag_ptr} = getelementptr %{}, ptr %rslot_{}, i32 0, i32 0",
                res.symbol, slot.0
            );
            let _ = writeln!(out, "  {tag_val} = load i8, ptr {tag_ptr}, align 1");
            let _ = writeln!(out, "  {is_ok} = icmp eq i8 {tag_val}, 0");
            let _ = writeln!(
                out,
                "  br i1 {is_ok}, label %plan_bb_{}, label %plan_bb_{}",
                ok_target.0, error_target.0
            );
        }
        PlanTerminatorV2::ReturnValue { value, site } => {
            if func.has_resource_custody_frame {
                let pop_st = ssa.reg("cf_pop");
                let _ = writeln!(
                    out,
                    "  {pop_st} = call i32 @bowfin_rt_v2_pop_cleanup_frame(ptr %ctx, ptr %cleanup_frame)"
                );
                emit_status_guard(out, &pop_st, ssa);
            }
            let val_ty = resolve_temp_type(func, *value)?;
            let out_gep = ssa.reg("out_val");
            let _ = writeln!(
                out,
                "  {out_gep} = getelementptr %{}, ptr %out_ret, i32 0, i32 0",
                func.ret_symbol
            );
            emit_copy_value_between_ptrs(
                out,
                plan,
                func.id,
                &format!("%tmp_{}", value.0),
                &out_gep,
                val_ty,
                ptr_align,
                ssa,
            )?;
            let _ = writeln!(
                out,
                "  call void @bowfin_rt_v2_note_return_site(ptr %ctx, i32 {})",
                site.0
            );
            let _ = writeln!(out, "  ret i32 0");
        }
        PlanTerminatorV2::ReturnVoid => {
            if func.has_resource_custody_frame {
                let pop_st = ssa.reg("cf_pop");
                let _ = writeln!(
                    out,
                    "  {pop_st} = call i32 @bowfin_rt_v2_pop_cleanup_frame(ptr %ctx, ptr %cleanup_frame)"
                );
                emit_status_guard(out, &pop_st, ssa);
            }
            let _ = writeln!(out, "  ret i32 0");
        }
    }
    Ok(())
}
