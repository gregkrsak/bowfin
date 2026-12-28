//! Program-specific Restricted C17 (-O0) emitter over sealed ValidatedNativePlanV2.
//!
//! Consumes only ValidatedNativePlanV2 (never raw MIR or unvalidated
//! NativePlanV2) and emits self-contained C17 translation units targeting
//! authentic GNU C17 compilers across 64-bit hosted x86_64 and 32-bit
//! freestanding ARM Cortex-M4F (thumbv7em-none-eabihf) targets:
//! - includes only bowfin_rt_v2.h (freestanding stddef.h and stdint.h),
//! - routes all 128-bit signed range conversions, additions, subtractions,
//!   bounds checks, and trap-witness extractions through portable bowfin_i128
//!   inline helpers (native 128-bit integers on 64-bit targets; freestanding
//!   two-limb { uint64_t lo; int64_t hi; } ISO C17 fallback on 32-bit targets
//!   or under BOWFIN_FORCE_PORTABLE_I128),
//! - uses canonical numeric C identifiers so Bowfin identifiers can never
//!   collide with C17 keywords or runtime symbols,
//! - performs recursive scalar-by-scalar transfers and zero-initializations
//!   across records, linear Sensor resource handles, and two-payload Result
//!   structs (without C17 unions) so -O0 compilation never synthesizes
//!   implicit memcpy or memset calls,
//! - manages stack-allocated BowfinCleanupFrameV2 LIFO custody nodes, lexical
//!   and parameter cleanup::Flow release schedules, and sensor-demo trusted
//!   host bindings,
//! - emits plain-English comments with zero raw Markdown backticks and invokes
//!   zero raw libc functions.
//!
//! Per TC-001 (scripts/verify-rustc-164250.py), all structs and enums in this
//! module are concrete types with zero generic bounds.

use std::fmt::{self, Write as _};

use crate::hir::{
    BorrowKind, FieldId, FunctionId, LocalId, ParameterId, Place, RangeTypeId, RecordId,
    ReferentType, ResultTag, ResultTypeId,
};

use super::abi::{NativeTarget, ObjectFormat, BOWFIN_ABI_V2_VERSION};
use super::emit_llvm::{plan_type_contains_resource, plan_type_meta_tag, root_return_metadata};
use super::plan::{
    NativePlanV2, NumericCmpOp, PlanFunctionV2, PlanOpV2, PlanRangeDeclV2, PlanRecordDeclV2,
    PlanResultDeclV2, PlanTerminatorV2, PlanTypeV2, TempId,
};
use super::validate::ValidatedNativePlanV2;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::execution) struct CEmitErrorV2 {
    function: Option<FunctionId>,
    message: &'static str,
}

impl CEmitErrorV2 {
    fn new(function: Option<FunctionId>, message: &'static str) -> Self {
        Self { function, message }
    }
}

impl fmt::Display for CEmitErrorV2 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.function {
            Some(fn_id) => write!(
                f,
                "Stage N2B-2a Restricted C17 emission failed in fn#{}: {}",
                fn_id.0, self.message
            ),
            None => write!(
                f,
                "Stage N2B-2a Restricted C17 emission failed: {}",
                self.message
            ),
        }
    }
}

/// Format an i64 as a strictly conforming C17 constant expression without
/// out-of-range negated signed integer literals on i64::MIN.
fn c_i64_literal(value: i64) -> String {
    if value == i64::MIN {
        "(-INT64_C(9223372036854775807) - INT64_C(1))".to_owned()
    } else if value < 0 {
        format!("(-INT64_C({}))", -value)
    } else {
        format!("INT64_C({value})")
    }
}

fn escape_c_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 4);
    out.push('"');
    for &b in text.as_bytes() {
        if (0x20..=0x7e).contains(&b) && b != b'"' && b != b'\\' && b != b'?' && b != 0x60 {
            out.push(b as char);
        } else {
            let _ = write!(out, "\\{:03o}", b);
        }
    }
    out.push('"');
    out
}

// Sanitize arbitrary text for inclusion inside a C17 block comment, replacing
// non-printable bytes, question marks (preventing C17 trigraphs), and ASCII
// grave accents or backticks (0x60) with underscores and breaking nested
// comment delimiters.
pub(super) fn sanitize_c_comment(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for &b in text.as_bytes() {
        let ch = if (0x20..=0x7e).contains(&b) && b != b'?' && b != 0x60 {
            b as char
        } else {
            '_'
        };
        if (out.ends_with('/') && ch == '*') || (out.ends_with('*') && ch == '/') {
            out.push(' ');
        }
        out.push(ch);
    }
    out
}

fn format_c_decl(c_ty: &str, ident: &str) -> String {
    if c_ty.ends_with('*') {
        format!("{c_ty}{ident}")
    } else {
        format!("{c_ty} {ident}")
    }
}

fn c_referent_ptr_type(kind: BorrowKind, referent: ReferentType) -> Result<String, &'static str> {
    match referent {
        ReferentType::Bool => Ok("uint8_t *".to_owned()),
        ReferentType::Range(_) => Ok("int64_t *".to_owned()),
        ReferentType::Record(rid) => Ok(format!("BowfinRec_{} *", rid.0)),
        ReferentType::Resource(_) => match kind {
            BorrowKind::Shared => Ok("const BowfinResourceHandleV2 *".to_owned()),
            BorrowKind::Mutable => Err("Stage N2B-2a forbids mutable Resource references"),
        },
    }
}

fn c_storage_type(ty: PlanTypeV2) -> Result<String, &'static str> {
    match ty {
        PlanTypeV2::Bool => Ok("uint8_t".to_owned()),
        PlanTypeV2::IntLiteral | PlanTypeV2::Range(_) => Ok("int64_t".to_owned()),
        PlanTypeV2::Record(rid) => Ok(format!("BowfinRec_{}", rid.0)),
        PlanTypeV2::Result(res_id) => Ok(format!("BowfinRes_{}", res_id.0)),
        PlanTypeV2::Resource(_) => Ok("BowfinResourceHandleV2".to_owned()),
        PlanTypeV2::SharedRef(r) => c_referent_ptr_type(BorrowKind::Shared, r),
        PlanTypeV2::MutableRef(r) => c_referent_ptr_type(BorrowKind::Mutable, r),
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
) -> Result<&PlanRangeDeclV2, CEmitErrorV2> {
    plan.ranges
        .iter()
        .find(|r| r.id == range)
        .ok_or_else(|| CEmitErrorV2::new(fn_id, "unregistered RangeTypeId in plan"))
}

fn find_record(
    plan: &NativePlanV2,
    record: RecordId,
    fn_id: Option<FunctionId>,
) -> Result<&PlanRecordDeclV2, CEmitErrorV2> {
    plan.records
        .iter()
        .find(|r| r.id == record)
        .ok_or_else(|| CEmitErrorV2::new(fn_id, "unregistered RecordId in plan"))
}

fn find_result(
    plan: &NativePlanV2,
    result: ResultTypeId,
    fn_id: Option<FunctionId>,
) -> Result<&PlanResultDeclV2, CEmitErrorV2> {
    plan.results
        .iter()
        .find(|r| r.id == result)
        .ok_or_else(|| CEmitErrorV2::new(fn_id, "unregistered ResultTypeId in plan"))
}

fn find_field_decl_and_label(
    plan: &NativePlanV2,
    record: RecordId,
    field: FieldId,
    fn_id: Option<FunctionId>,
) -> Result<(u32, String), CEmitErrorV2> {
    let rec = find_record(plan, record, fn_id)?;
    let f = rec
        .fields
        .iter()
        .find(|f| f.id == field)
        .ok_or_else(|| CEmitErrorV2::new(fn_id, "unknown FieldId in record layout"))?;
    let label = format!(
        "{}.{}",
        sanitize_c_comment(&rec.name),
        sanitize_c_comment(&f.name)
    );
    Ok((f.decl_index, label))
}

fn find_function(
    plan: &NativePlanV2,
    callee: FunctionId,
    fn_id: Option<FunctionId>,
) -> Result<&PlanFunctionV2, CEmitErrorV2> {
    plan.functions
        .iter()
        .find(|f| f.id == callee)
        .ok_or_else(|| CEmitErrorV2::new(fn_id, "callee missing from plan.functions"))
}

fn bowfin_referent_name(
    plan: &NativePlanV2,
    referent: ReferentType,
    fn_id: Option<FunctionId>,
) -> Result<String, CEmitErrorV2> {
    match referent {
        ReferentType::Bool => Ok("bool".to_owned()),
        ReferentType::Range(rid) => Ok(sanitize_c_comment(&find_range(plan, rid, fn_id)?.name)),
        ReferentType::Record(rid) => Ok(sanitize_c_comment(&find_record(plan, rid, fn_id)?.name)),
        ReferentType::Resource(res_ty) => {
            if plan
                .trusted_profile
                .as_ref()
                .is_some_and(|tp| tp.sensor_type == res_ty)
            {
                Ok("Sensor".to_owned())
            } else {
                Err(CEmitErrorV2::new(
                    fn_id,
                    "unapproved ResourceTypeId referent in Stage N2B-2a plan",
                ))
            }
        }
    }
}

fn bowfin_type_name(
    plan: &NativePlanV2,
    ty: PlanTypeV2,
    fn_id: Option<FunctionId>,
) -> Result<String, CEmitErrorV2> {
    match ty {
        PlanTypeV2::Bool => Ok("bool".to_owned()),
        PlanTypeV2::IntLiteral => Ok("int".to_owned()),
        PlanTypeV2::Range(rid) => Ok(sanitize_c_comment(&find_range(plan, rid, fn_id)?.name)),
        PlanTypeV2::Record(rid) => Ok(sanitize_c_comment(&find_record(plan, rid, fn_id)?.name)),
        PlanTypeV2::Resource(res_ty) => {
            if plan
                .trusted_profile
                .as_ref()
                .is_some_and(|tp| tp.sensor_type == res_ty)
            {
                Ok("Sensor".to_owned())
            } else {
                Err(CEmitErrorV2::new(
                    fn_id,
                    "unapproved ResourceTypeId in Stage N2B-2a plan",
                ))
            }
        }
        PlanTypeV2::Result(res_id) => {
            let res = find_result(plan, res_id, fn_id)?;
            let ok_name = bowfin_type_name(plan, res.ok_ty, fn_id)?;
            let err_name = bowfin_type_name(plan, res.err_ty, fn_id)?;
            Ok(format!("Result<success: {ok_name}, failure: {err_name}>"))
        }
        PlanTypeV2::SharedRef(r) => Ok(format!("&{}", bowfin_referent_name(plan, r, fn_id)?)),
        PlanTypeV2::MutableRef(r) => Ok(format!("&mut {}", bowfin_referent_name(plan, r, fn_id)?)),
    }
}

fn bowfin_fn_signature(plan: &NativePlanV2, func: &PlanFunctionV2) -> Result<String, CEmitErrorV2> {
    let mut sig = format!("fn {}(", sanitize_c_comment(&func.name));
    for (idx, p) in func.parameters.iter().enumerate() {
        if idx > 0 {
            sig.push_str(", ");
        }
        let ty_name = bowfin_type_name(plan, p.ty, Some(func.id))?;
        let _ = write!(sig, "{}: {}", sanitize_c_comment(&p.name), ty_name);
    }
    sig.push(')');
    if let Some(ret_ty) = func.return_type {
        let ret_name = bowfin_type_name(plan, ret_ty, Some(func.id))?;
        let _ = write!(sig, " -> {ret_name}");
    }
    Ok(sig)
}

fn describe_stop_site(
    plan: &NativePlanV2,
    site_id: u32,
    fn_id: Option<FunctionId>,
) -> Result<String, CEmitErrorV2> {
    let s = plan
        .stop_sites
        .get(site_id as usize)
        .ok_or_else(|| CEmitErrorV2::new(fn_id, "StopSiteId out of bounds"))?;
    if s.has_expr != 0 && (s.expr_line != s.op_line || s.expr_col != s.op_col) {
        Ok(format!(
            "stop_site#{site_id}, expr {}:{} in op {}:{}",
            s.expr_line, s.expr_col, s.op_line, s.op_col
        ))
    } else {
        Ok(format!(
            "stop_site#{site_id}, line {}:{}",
            s.op_line, s.op_col
        ))
    }
}

fn find_param_slot(
    func: &PlanFunctionV2,
    pid: ParameterId,
) -> Result<(usize, PlanTypeV2), CEmitErrorV2> {
    func.parameters
        .iter()
        .enumerate()
        .find(|(_, p)| p.id == pid)
        .map(|(idx, p)| (idx, p.ty))
        .ok_or_else(|| CEmitErrorV2::new(Some(func.id), "unknown ParameterId"))
}

fn find_local_slot(
    func: &PlanFunctionV2,
    lid: LocalId,
) -> Result<(usize, PlanTypeV2), CEmitErrorV2> {
    func.locals
        .iter()
        .enumerate()
        .find(|(_, l)| l.id == lid)
        .map(|(idx, l)| (idx, l.ty))
        .ok_or_else(|| CEmitErrorV2::new(Some(func.id), "unknown LocalId"))
}

fn resolve_place_var(
    func: &PlanFunctionV2,
    place: Place,
) -> Result<(String, PlanTypeV2, String), CEmitErrorV2> {
    match place {
        Place::Parameter(pid) => {
            let (idx, ty) = find_param_slot(func, pid)?;
            let label = format!("param {}", sanitize_c_comment(&func.parameters[idx].name));
            Ok((format!("param_{idx}"), ty, label))
        }
        Place::Local(lid) => {
            let (idx, ty) = find_local_slot(func, lid)?;
            let label = format!("local {}", sanitize_c_comment(&func.locals[idx].name));
            Ok((format!("local_{idx}"), ty, label))
        }
    }
}

fn resolve_temp_type(func: &PlanFunctionV2, tid: TempId) -> Result<PlanTypeV2, CEmitErrorV2> {
    func.temps
        .get(tid.0 as usize)
        .map(|t| t.ty)
        .ok_or_else(|| CEmitErrorV2::new(Some(func.id), "TempId out of bounds"))
}

// Zero-initialize any scalar, pointer, Resource handle, record, or nested
// two-payload Result variable strictly leaf-by-leaf so gcc -O0 never emits
// implicit memset calls.
fn emit_c_zero_init(
    out: &mut String,
    plan: &NativePlanV2,
    fn_id: FunctionId,
    lhs_expr: &str,
    ty: PlanTypeV2,
    indent: &str,
) -> Result<(), CEmitErrorV2> {
    match ty {
        PlanTypeV2::Bool => {
            let _ = writeln!(out, "{indent}{lhs_expr} = 0u;");
        }
        PlanTypeV2::IntLiteral | PlanTypeV2::Range(_) => {
            let _ = writeln!(out, "{indent}{lhs_expr} = INT64_C(0);");
        }
        PlanTypeV2::Resource(_) => {
            let _ = writeln!(out, "{indent}{lhs_expr} = BOWFIN_V2_RESOURCE_HANDLE_NULL;");
        }
        PlanTypeV2::SharedRef(_) | PlanTypeV2::MutableRef(_) => {
            let _ = writeln!(out, "{indent}{lhs_expr} = NULL;");
        }
        PlanTypeV2::Record(rid) => {
            let rec = find_record(plan, rid, Some(fn_id))?;
            for f_idx in 0..rec.fields.len() {
                let _ = writeln!(out, "{indent}{lhs_expr}.f_{f_idx} = INT64_C(0);");
            }
        }
        PlanTypeV2::Result(res_id) => {
            let res = find_result(plan, res_id, Some(fn_id))?;
            let _ = writeln!(out, "{indent}{lhs_expr}.tag = 0u;");
            emit_c_zero_init(
                out,
                plan,
                fn_id,
                &format!("{lhs_expr}.ok_val"),
                res.ok_ty,
                indent,
            )?;
            emit_c_zero_init(
                out,
                plan,
                fn_id,
                &format!("{lhs_expr}.err_val"),
                res.err_ty,
                indent,
            )?;
        }
    }
    Ok(())
}

// Copy any scalar, pointer, Resource handle, record, or nested two-payload
// Result value strictly leaf-by-leaf so gcc -O0 never emits implicit memcpy.
fn emit_c_copy_value(
    out: &mut String,
    plan: &NativePlanV2,
    fn_id: FunctionId,
    dst_expr: &str,
    src_expr: &str,
    ty: PlanTypeV2,
    indent: &str,
) -> Result<(), CEmitErrorV2> {
    match ty {
        PlanTypeV2::Bool
        | PlanTypeV2::IntLiteral
        | PlanTypeV2::Range(_)
        | PlanTypeV2::Resource(_)
        | PlanTypeV2::SharedRef(_)
        | PlanTypeV2::MutableRef(_) => {
            let _ = writeln!(out, "{indent}{dst_expr} = {src_expr};");
        }
        PlanTypeV2::Record(rid) => {
            let rec = find_record(plan, rid, Some(fn_id))?;
            for f_idx in 0..rec.fields.len() {
                let _ = writeln!(out, "{indent}{dst_expr}.f_{f_idx} = {src_expr}.f_{f_idx};");
            }
        }
        PlanTypeV2::Result(res_id) => {
            let res = find_result(plan, res_id, Some(fn_id))?;
            let _ = writeln!(out, "{indent}{dst_expr}.tag = {src_expr}.tag;");
            emit_c_copy_value(
                out,
                plan,
                fn_id,
                &format!("{dst_expr}.ok_val"),
                &format!("{src_expr}.ok_val"),
                res.ok_ty,
                indent,
            )?;
            emit_c_copy_value(
                out,
                plan,
                fn_id,
                &format!("{dst_expr}.err_val"),
                &format!("{src_expr}.err_val"),
                res.err_ty,
                indent,
            )?;
        }
    }
    Ok(())
}

/// Emit complete Restricted C17 (-O0) source for a sealed ValidatedNativePlanV2.
pub(in crate::execution) fn emit_c17(
    validated: &ValidatedNativePlanV2<'_, '_>,
) -> Result<String, CEmitErrorV2> {
    let plan = validated.plan();
    if plan.abi_version != BOWFIN_ABI_V2_VERSION {
        return Err(CEmitErrorV2::new(None, "unsupported BowfinAbiV2 version"));
    }
    // Verify plan.target_triple resolves to a closed NativeTarget and carries
    // that target's locked LLVM 18.1.7 datalayout before emitting C17 source.
    let Some(target) = NativeTarget::from_triple(&plan.target_triple) else {
        return Err(CEmitErrorV2::new(None, "unsupported target triple"));
    };
    if plan.llvm_datalayout != target.llvm_datalayout() {
        return Err(CEmitErrorV2::new(None, "unsupported LLVM datalayout"));
    }

    if validated
        .executable()
        .program
        .functions()
        .get(plan.root.entry.0)
        .is_none()
    {
        return Err(CEmitErrorV2::new(
            None,
            "root entry missing from HIR program",
        ));
    }
    let root_fn = find_function(plan, plan.root.entry, None)?;
    if !root_fn.parameters.is_empty() {
        return Err(CEmitErrorV2::new(
            Some(root_fn.id),
            "root entry function must take zero parameters",
        ));
    }
    let root_sig = bowfin_fn_signature(plan, root_fn)?;

    let mut out = String::with_capacity(28_672);
    let _ = writeln!(
        out,
        "/* ==========================================================================\n \
         * Generated by Bowfin Stage N2B-2a Restricted C17 Emitter (BED-038)\n \
         *\n \
         * ABI Version    : BowfinAbiV2 (v{})\n \
         * Target Triple  : {}\n \
         * Root Entry     : {} (FunctionId({}) -> {})\n \
         * Runtime Header : \"bowfin_rt_v2.h\" (ISO C17 freestanding <stddef.h>, <stdint.h>)\n \
         * Runtime Model  : Freestanding / zero-libc contract via bowfin_rt_v2_*;\n \
         *                  recursive scalar record, Resource handle, and tagged\n \
         *                  Result transfers (zero unions, zero implicit memcpy/memset\n \
         *                  under -O0); stack cleanup frames, deterministic 128-bit\n \
         *                  trap witnesses, and static rodata descriptors.\n \
         * ========================================================================== */\n",
        plan.abi_version,
        sanitize_c_comment(target.triple()),
        root_sig,
        root_fn.id.0,
        root_fn.symbol
    );

    let _ = writeln!(
        out,
        "/* --------------------------------------------------------------------------\n \
         * Section 1: Runtime Include & 128-Bit Integer Typedefs\n \
         * -------------------------------------------------------------------------- */\n"
    );
    // On Windows PE-COFF targets, opt into explicit dllexport declaration and
    // definition of bowfin_v2_module_meta in lockstep with bowfin_rt_v2.h's
    // BOWFIN_RT_V2_SESSION_EXPORT symbols while keeping ELF C17 output unchanged.
    if target.object_format() == ObjectFormat::PeCoff {
        let _ = writeln!(out, "#define BOWFIN_V2_DEFINING_MODULE_META 1");
    }
    let _ = writeln!(out, "#include \"bowfin_rt_v2.h\"\n");
    // bowfin_rt_v2.h provides bowfin_i128 and bowfin_i128_* inline helpers
    // (native 128-bit integers when __SIZEOF_INT128__ is available, or pure
    // ISO C17 freestanding two-limb { uint64_t lo; int64_t hi; } math on
    // 32-bit targets and under BOWFIN_FORCE_PORTABLE_I128).
    let _ = writeln!(
        out,
        "_Static_assert(sizeof(bowfin_i128) == 16u, \"Stage N2B-2a requires 128-bit integer support\");\n"
    );
    if target.object_format() == ObjectFormat::PeCoff {
        let _ = writeln!(out, "#ifdef _WIN32");
        let _ = writeln!(
            out,
            "extern __declspec(dllexport) const BowfinModuleMetaV2 bowfin_v2_module_meta;"
        );
        let _ = writeln!(out, "#else");
        let _ = writeln!(
            out,
            "extern const BowfinModuleMetaV2 bowfin_v2_module_meta;"
        );
        let _ = writeln!(out, "#endif\n");
    }

    let _ = writeln!(
        out,
        "/* --------------------------------------------------------------------------\n \
         * Section 2: Nominal Record Struct Definitions\n \
         * -------------------------------------------------------------------------- */\n"
    );
    if plan.records.is_empty() && plan.results.is_empty() {
        let _ = writeln!(
            out,
            "/* No nominal records or tagged Result structs in reachable module closure. */\n"
        );
    } else {
        for rec in &plan.records {
            if rec.fields.is_empty() {
                return Err(CEmitErrorV2::new(None, "empty record in Stage N2B-2a plan"));
            }
            let _ = writeln!(
                out,
                "/* Bowfin record {} (RecordId({})) */",
                sanitize_c_comment(&rec.name),
                rec.id.0
            );
            let _ = writeln!(out, "typedef struct BowfinRec_{} {{", rec.id.0);
            for (f_idx, field) in rec.fields.iter().enumerate() {
                let r = find_range(plan, field.range, None)?;
                let _ = writeln!(
                    out,
                    "    int64_t f_{f_idx}; /* field {}: {} [{}..={}] */",
                    sanitize_c_comment(&field.name),
                    sanitize_c_comment(&r.name),
                    r.min,
                    r.max
                );
            }
            let _ = writeln!(out, "}} BowfinRec_{};\n", rec.id.0);
        }

        // Emit two-payload tagged Result structs in topological ResultTypeId
        // order alongside compile-time BowfinAbiV2 x86_64 layout assertions
        // (identical across SysV LP64 and Win64 LLP64 fixed-width storage).
        for res in &plan.results {
            let res_label = bowfin_type_name(plan, PlanTypeV2::Result(res.id), None)?;
            let ok_c = c_storage_type(res.ok_ty).map_err(|m| CEmitErrorV2::new(None, m))?;
            let err_c = c_storage_type(res.err_ty).map_err(|m| CEmitErrorV2::new(None, m))?;
            let ok_decl = format_c_decl(&ok_c, "ok_val");
            let err_decl = format_c_decl(&err_c, "err_val");
            let ok_label = bowfin_type_name(plan, res.ok_ty, None)?;
            let err_label = bowfin_type_name(plan, res.err_ty, None)?;
            let _ = writeln!(out, "/* Bowfin {res_label} (ResultTypeId({})) */", res.id.0);
            let _ = writeln!(out, "typedef struct {} {{", res.symbol);
            let _ = writeln!(out, "    uint8_t tag; /* 0u = Ok, 1u = Error */");
            let _ = writeln!(out, "    {ok_decl}; /* success: {ok_label} */");
            let _ = writeln!(out, "    {err_decl}; /* failure: {err_label} */");
            let _ = writeln!(out, "}} {};", res.symbol);
            let _ = writeln!(
                out,
                "_Static_assert(sizeof({}) == {}u, \"{} size\");",
                res.symbol, res.byte_size, res.symbol
            );
            let _ = writeln!(
                out,
                "_Static_assert(_Alignof({}) == {}u, \"{} align\");",
                res.symbol, res.align, res.symbol
            );
            let _ = writeln!(
                out,
                "_Static_assert(offsetof({}, ok_val) == {}u, \"{} ok_val offset\");",
                res.symbol, res.ok_offset, res.symbol
            );
            let _ = writeln!(
                out,
                "_Static_assert(offsetof({}, err_val) == {}u, \"{} err_val offset\");\n",
                res.symbol, res.err_offset, res.symbol
            );
        }
    }

    let _ = writeln!(
        out,
        "/* --------------------------------------------------------------------------\n \
         * Section 3: Function ABI Structs & BowfinAbiV2 Prototypes\n \
         * -------------------------------------------------------------------------- */\n"
    );
    for func in &plan.functions {
        let sig = bowfin_fn_signature(plan, func)?;
        let _ = writeln!(out, "/* Bowfin {sig} (FunctionId({})) */", func.id.0);
        let _ = writeln!(out, "typedef struct {} {{", func.args_symbol);
        if func.parameters.is_empty() {
            let _ = writeln!(
                out,
                "    uint8_t _unused; /* 0 parameters: BowfinAbiV2 requires args == NULL */"
            );
        } else {
            for (idx, p) in func.parameters.iter().enumerate() {
                let c_ty = c_storage_type(p.ty).map_err(|m| CEmitErrorV2::new(Some(func.id), m))?;
                let p_ty_name = bowfin_type_name(plan, p.ty, Some(func.id))?;
                let decl = format_c_decl(&c_ty, &format!("arg_{idx}"));
                let _ = writeln!(
                    out,
                    "    {decl}; /* param {}: {p_ty_name} */",
                    sanitize_c_comment(&p.name)
                );
            }
        }
        let _ = writeln!(out, "}} {};\n", func.args_symbol);

        let _ = writeln!(out, "typedef struct {} {{", func.ret_symbol);
        match func.return_type {
            None => {
                let _ = writeln!(
                    out,
                    "    uint8_t _unused; /* void return: BowfinAbiV2 requires out_ret == NULL */"
                );
            }
            Some(ret_ty) => {
                let c_ty =
                    c_storage_type(ret_ty).map_err(|m| CEmitErrorV2::new(Some(func.id), m))?;
                let ret_ty_name = bowfin_type_name(plan, ret_ty, Some(func.id))?;
                let decl = format_c_decl(&c_ty, "value");
                let _ = writeln!(
                    out,
                    "    {decl}; /* return: {ret_ty_name} (written on BOWFIN_STATUS_OK only) */"
                );
            }
        }
        let _ = writeln!(out, "}} {};\n", func.ret_symbol);

        let _ = writeln!(
            out,
            "BowfinStatus {}(\n    BowfinExecCtx *ctx,\n    const {} *args,\n    {} *out_ret\n);\n",
            func.symbol, func.args_symbol, func.ret_symbol
        );
    }

    let _ = writeln!(
        out,
        "/* --------------------------------------------------------------------------\n \
         * Section 4: Function Definitions\n \
         * -------------------------------------------------------------------------- */\n"
    );
    for func in &plan.functions {
        emit_function_c(&mut out, plan, func)?;
    }

    let _ = writeln!(
        out,
        "/* --------------------------------------------------------------------------\n \
         * Section 5: Root Invocation Thunk & Static Rodata Metadata Tables\n \
         * -------------------------------------------------------------------------- */\n"
    );

    // Emit strictly conforming C17 root thunk without function-pointer casts.
    let _ = writeln!(
        out,
        "/*\n \
         * Strictly conforming C17 root thunk for {} (FunctionId({}) -> {}).\n \
         * Invoked by bowfin_rt_v2_invoke_root after root preflight fuel & call-depth\n \
         * checks, avoiding ISO C17 6.3.2.3p8 function-pointer cast undefined behavior.\n \
         */",
        root_sig, root_fn.id.0, root_fn.symbol
    );
    let _ = writeln!(
        out,
        "static BowfinStatus bowfin_v2_root_thunk(BowfinExecCtx *ctx, void *out_ret) {{"
    );
    if root_fn.return_type.is_some() {
        let _ = writeln!(
            out,
            "    return {}(ctx, NULL, ({} *)out_ret);",
            root_fn.symbol, root_fn.ret_symbol
        );
    } else {
        let _ = writeln!(out, "    (void)out_ret;");
        let _ = writeln!(out, "    return {}(ctx, NULL, NULL);", root_fn.symbol);
    }
    let _ = writeln!(out, "}}\n");

    emit_rodata_metadata_c(&mut out, plan, root_fn, target.object_format())?;
    Ok(out)
}

fn emit_rodata_metadata_c(
    out: &mut String,
    plan: &NativePlanV2,
    root_fn: &PlanFunctionV2,
    object_format: ObjectFormat,
) -> Result<(), CEmitErrorV2> {
    let ranges_ptr = if plan.ranges.is_empty() {
        "NULL".to_owned()
    } else {
        let _ = writeln!(
            out,
            "/* Nominal range descriptors: {{ range_id, name_len, name, min_val, max_val }} */"
        );
        let _ = writeln!(
            out,
            "static const BowfinRangeMetaV2 bowfin_v2_ranges[{}] = {{",
            plan.ranges.len()
        );
        for (idx, r) in plan.ranges.iter().enumerate() {
            let rid =
                u32::try_from(r.id.0).map_err(|_| CEmitErrorV2::new(None, "range_id overflow"))?;
            let nlen = u32::try_from(r.name.len())
                .map_err(|_| CEmitErrorV2::new(None, "range name_len overflow"))?;
            let _ = writeln!(
                out,
                "    /* [{idx}] {} [{}..={}] */ {{ UINT32_C({rid}), UINT32_C({nlen}), {}, {}, {} }},",
                sanitize_c_comment(&r.name),
                r.min,
                r.max,
                escape_c_string(&r.name),
                c_i64_literal(r.min),
                c_i64_literal(r.max)
            );
        }
        let _ = writeln!(out, "}};\n");
        "bowfin_v2_ranges".to_owned()
    };

    let records_ptr = if plan.records.is_empty() {
        "NULL".to_owned()
    } else {
        let _ = writeln!(
            out,
            "/* Nominal record & field descriptors for canonical deterministic rendering */"
        );
        for rec in &plan.records {
            let _ = writeln!(
                out,
                "static const BowfinFieldMetaV2 bowfin_v2_rec_fields_{}[{}] = {{",
                rec.id.0,
                rec.fields.len()
            );
            for f in &rec.fields {
                let fid = u32::try_from(f.id.0)
                    .map_err(|_| CEmitErrorV2::new(None, "field_id overflow"))?;
                let rid = u32::try_from(f.range.0)
                    .map_err(|_| CEmitErrorV2::new(None, "field range_id overflow"))?;
                let fnlen = u32::try_from(f.name.len())
                    .map_err(|_| CEmitErrorV2::new(None, "field name_len overflow"))?;
                let _ = writeln!(
                    out,
                    "    {{ UINT32_C({fid}), UINT32_C({}), UINT32_C({rid}), UINT32_C({fnlen}), {} }},",
                    f.decl_index,
                    escape_c_string(&f.name)
                );
            }
            let _ = writeln!(out, "}};\n");
        }

        let _ = writeln!(
            out,
            "static const BowfinRecordMetaV2 bowfin_v2_records[{}] = {{",
            plan.records.len()
        );
        for rec in &plan.records {
            let rec_id = u32::try_from(rec.id.0)
                .map_err(|_| CEmitErrorV2::new(None, "record_id overflow"))?;
            let f_count = u32::try_from(rec.fields.len())
                .map_err(|_| CEmitErrorV2::new(None, "field_count overflow"))?;
            let nlen = u32::try_from(rec.name.len())
                .map_err(|_| CEmitErrorV2::new(None, "record name_len overflow"))?;
            let _ = writeln!(
                out,
                "    {{ UINT32_C({rec_id}), UINT32_C({f_count}), UINT32_C({nlen}), 0u, {}, bowfin_v2_rec_fields_{} }},",
                escape_c_string(&rec.name),
                rec.id.0
            );
        }
        let _ = writeln!(out, "}};\n");
        "bowfin_v2_records".to_owned()
    };

    let stop_sites_ptr = if plan.stop_sites.is_empty() {
        "NULL".to_owned()
    } else {
        let _ = writeln!(
            out,
            "/* Static stop-site table: {{ op_line, op_col, expr_line, expr_col, has_expr, range_id }} */"
        );
        let _ = writeln!(
            out,
            "static const BowfinStopSiteV2 bowfin_v2_stop_sites[{}] = {{",
            plan.stop_sites.len()
        );
        for (idx, s) in plan.stop_sites.iter().enumerate() {
            let _ = writeln!(
                out,
                "    /* [{idx}] */ {{ UINT32_C({}), UINT32_C({}), UINT32_C({}), UINT32_C({}), UINT32_C({}), UINT32_C({}) }},",
                s.op_line, s.op_col, s.expr_line, s.expr_col, s.has_expr, s.range_id
            );
        }
        let _ = writeln!(out, "}};\n");
        "bowfin_v2_stop_sites".to_owned()
    };

    let call_sites_ptr = if plan.call_sites.is_empty() {
        "NULL".to_owned()
    } else {
        let _ = writeln!(
            out,
            "/* Static call-site table: {{ callee_function_id, call_line, call_col }} */"
        );
        let _ = writeln!(
            out,
            "static const BowfinCallSiteV2 bowfin_v2_call_sites[{}] = {{",
            plan.call_sites.len()
        );
        for (idx, c) in plan.call_sites.iter().enumerate() {
            let callee = find_function(plan, FunctionId(c.callee_function_id as usize), None)?;
            let _ = writeln!(
                out,
                "    /* [{idx}] -> {} */ {{ UINT32_C({}), UINT32_C({}), UINT32_C({}) }},",
                sanitize_c_comment(&callee.name),
                c.callee_function_id,
                c.call_line,
                c.call_col
            );
        }
        let _ = writeln!(out, "}};\n");
        "bowfin_v2_call_sites".to_owned()
    };

    let functions_ptr = if plan.functions.is_empty() {
        "NULL".to_owned()
    } else {
        let _ = writeln!(
            out,
            "/* Reachable function symbol table: {{ function_id, name_len, name }} */"
        );
        let _ = writeln!(
            out,
            "static const BowfinFunctionMetaV2 bowfin_v2_functions[{}] = {{",
            plan.functions.len()
        );
        for func in &plan.functions {
            let fid = u32::try_from(func.id.0)
                .map_err(|_| CEmitErrorV2::new(Some(func.id), "function_id overflow"))?;
            let nlen = u32::try_from(func.name.len())
                .map_err(|_| CEmitErrorV2::new(Some(func.id), "function name_len overflow"))?;
            let _ = writeln!(
                out,
                "    {{ UINT32_C({fid}), UINT32_C({nlen}), {} }},",
                escape_c_string(&func.name)
            );
        }
        let _ = writeln!(out, "}};\n");
        "bowfin_v2_functions".to_owned()
    };

    let results_ptr = if plan.results.is_empty() {
        "NULL".to_owned()
    } else {
        let _ = writeln!(
            out,
            "/* Tagged Result descriptors: {{ result_id, byte_size, ok_kind, ok_type_id, ok_offset, err_kind, err_type_id, err_offset }} */"
        );
        let _ = writeln!(
            out,
            "static const BowfinResultMetaV2 bowfin_v2_results[{}] = {{",
            plan.results.len()
        );
        for (idx, res) in plan.results.iter().enumerate() {
            let res_id = u32::try_from(res.id.0)
                .map_err(|_| CEmitErrorV2::new(None, "result_id overflow"))?;
            let (ok_kind, ok_type_id) =
                plan_type_meta_tag(res.ok_ty).map_err(|e| CEmitErrorV2::new(None, e.message()))?;
            let (err_kind, err_type_id) =
                plan_type_meta_tag(res.err_ty).map_err(|e| CEmitErrorV2::new(None, e.message()))?;
            let _ = writeln!(
                out,
                "    /* [{idx}] {} */ {{ UINT32_C({res_id}), UINT32_C({}), UINT32_C({ok_kind}), UINT32_C({ok_type_id}), UINT32_C({}), UINT32_C({err_kind}), UINT32_C({err_type_id}), UINT32_C({}) }},",
                res.symbol,
                res.byte_size,
                res.ok_offset,
                res.err_offset
            );
        }
        let _ = writeln!(out, "}};\n");
        "bowfin_v2_results".to_owned()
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
            .map_err(|_| CEmitErrorV2::new(None, "trusted_invocation_count overflow"))?;
        let ptr_str = if tp.invocations.is_empty() {
            "NULL".to_owned()
        } else {
            let _ = writeln!(
                out,
                "/* Approved sensor-demo trusted invocation table indexed by ordinal */"
            );
            let _ = writeln!(
                out,
                "static const BowfinTrustedInvocationMetaV2 bowfin_v2_trusted_invocations[{}] = {{",
                tp.invocations.len()
            );
            for row in &tp.invocations {
                let _ = writeln!(
                    out,
                    "    /* [{}] fn#{} binding={} */ {{ UINT32_C({}), UINT32_C({}), UINT32_C({}), UINT32_C({}), UINT32_C({}), UINT32_C({}), UINT32_C({}), UINT32_C({}) }},",
                    row.ordinal,
                    row.function_id,
                    row.op_binding,
                    row.ordinal,
                    row.function_id,
                    row.op_binding,
                    row.result_id,
                    row.call_stop_site_id,
                    row.cleanup_stop_site_id,
                    row.deliver_stop_site_id,
                    row.reserved_pad
                );
            }
            let _ = writeln!(out, "}};\n");
            "bowfin_v2_trusted_invocations".to_owned()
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
        (0, 0, 0, 0, 0, 0, "NULL".to_owned())
    };

    let (ret_kind, ret_type_id, ret_bytes) = root_return_metadata(plan, root_fn)
        .map_err(|e| CEmitErrorV2::new(Some(root_fn.id), e.message()))?;
    let root_id = u32::try_from(plan.root.entry.0)
        .map_err(|_| CEmitErrorV2::new(None, "root FunctionId overflow"))?;
    let range_count = u32::try_from(plan.ranges.len())
        .map_err(|_| CEmitErrorV2::new(None, "range_count overflow"))?;
    let record_count = u32::try_from(plan.records.len())
        .map_err(|_| CEmitErrorV2::new(None, "record_count overflow"))?;
    let stop_site_count = u32::try_from(plan.stop_sites.len())
        .map_err(|_| CEmitErrorV2::new(None, "stop_site_count overflow"))?;
    let call_site_count = u32::try_from(plan.call_sites.len())
        .map_err(|_| CEmitErrorV2::new(None, "call_site_count overflow"))?;
    let function_count = u32::try_from(plan.functions.len())
        .map_err(|_| CEmitErrorV2::new(None, "function_count overflow"))?;
    let result_count = u32::try_from(plan.results.len())
        .map_err(|_| CEmitErrorV2::new(None, "result_count overflow"))?;

    let _ = writeln!(
        out,
        "/* Module entry & rodata manifest consumed by bowfin_rt_v2 host adapter */"
    );
    match object_format {
        ObjectFormat::Elf => {
            let _ = writeln!(out, "const BowfinModuleMetaV2 bowfin_v2_module_meta = {{");
        }
        ObjectFormat::PeCoff => {
            let _ = writeln!(out, "#ifdef _WIN32");
            let _ = writeln!(
                out,
                "__declspec(dllexport) const BowfinModuleMetaV2 bowfin_v2_module_meta = {{"
            );
            let _ = writeln!(out, "#else");
            let _ = writeln!(out, "const BowfinModuleMetaV2 bowfin_v2_module_meta = {{");
            let _ = writeln!(out, "#endif");
        }
    }
    let _ = writeln!(out, "    UINT32_C({}), /* abi_version */", plan.abi_version);
    let _ = writeln!(
        out,
        "    UINT32_C({root_id}), /* root_function_id ({}) */",
        sanitize_c_comment(&root_fn.name)
    );
    let _ = writeln!(
        out,
        "    UINT32_C({}), /* root_fuel_site */",
        plan.root.fuel_site.0
    );
    let _ = writeln!(
        out,
        "    UINT32_C({}), /* root_call_depth_site */",
        plan.root.call_depth_site.0
    );
    let _ = writeln!(
        out,
        "    UINT32_C({}), /* root_call_site */",
        plan.root.call_site.0
    );
    let _ = writeln!(out, "    UINT32_C({ret_kind}), /* return_kind */");
    let _ = writeln!(out, "    UINT32_C({ret_type_id}), /* return_type_id */");
    let _ = writeln!(out, "    UINT32_C({ret_bytes}), /* return_byte_size */");
    let _ = writeln!(out, "    UINT32_C({range_count}), /* range_count */");
    let _ = writeln!(out, "    UINT32_C({record_count}), /* record_count */");
    let _ = writeln!(
        out,
        "    UINT32_C({stop_site_count}), /* stop_site_count */"
    );
    let _ = writeln!(
        out,
        "    UINT32_C({call_site_count}), /* call_site_count */"
    );
    let _ = writeln!(out, "    UINT32_C({function_count}), /* function_count */");
    let _ = writeln!(out, "    UINT32_C({result_count}), /* result_count */");
    let _ = writeln!(
        out,
        "    UINT32_C({has_trusted_profile}), /* has_trusted_profile */"
    );
    let _ = writeln!(
        out,
        "    UINT32_C({default_scenario}), /* default_scenario */"
    );
    let _ = writeln!(
        out,
        "    UINT32_C({default_grants_mask}), /* default_grants_mask */"
    );
    let _ = writeln!(
        out,
        "    UINT32_C({default_sensor_limit}), /* default_sensor_limit */"
    );
    let _ = writeln!(
        out,
        "    UINT32_C({program_trusted_invocation_count}), /* program_trusted_invocation_count */"
    );
    let _ = writeln!(
        out,
        "    UINT32_C({trusted_invocation_count}), /* trusted_invocation_count */"
    );
    let _ = writeln!(out, "    bowfin_v2_root_thunk,");
    let _ = writeln!(out, "    {ranges_ptr},");
    let _ = writeln!(out, "    {records_ptr},");
    let _ = writeln!(out, "    {stop_sites_ptr},");
    let _ = writeln!(out, "    {call_sites_ptr},");
    let _ = writeln!(out, "    {functions_ptr},");
    let _ = writeln!(out, "    {results_ptr},");
    let _ = writeln!(out, "    {trusted_invocations_ptr}");
    let _ = writeln!(out, "}};");

    Ok(())
}

pub(super) fn compute_reachable_blocks(func: &PlanFunctionV2) -> Vec<bool> {
    let mut reachable = vec![false; func.blocks.len()];
    let entry = func.entry_block.0 as usize;
    if entry >= func.blocks.len() {
        return reachable;
    }
    let mut stack = vec![entry];
    reachable[entry] = true;
    while let Some(b_idx) = stack.pop() {
        match func.blocks[b_idx].terminator {
            PlanTerminatorV2::Goto { target } => {
                let t = target.0 as usize;
                if t < reachable.len() && !reachable[t] {
                    reachable[t] = true;
                    stack.push(t);
                }
            }
            PlanTerminatorV2::Branch {
                then_target,
                else_target,
                ..
            }
            | PlanTerminatorV2::BranchResult {
                ok_target: then_target,
                error_target: else_target,
                ..
            } => {
                for t in [then_target.0 as usize, else_target.0 as usize] {
                    if t < reachable.len() && !reachable[t] {
                        reachable[t] = true;
                        stack.push(t);
                    }
                }
            }
            PlanTerminatorV2::ReturnValue { .. } | PlanTerminatorV2::ReturnVoid => {}
        }
    }
    reachable
}

fn short_circuit_bypass_info(ops: &[PlanOpV2]) -> Option<(bool, u32)> {
    if let [PlanOpV2::ConstBool { value, .. }, PlanOpV2::WriteShortCircuitSlot { slot, .. }] = ops {
        Some((*value, slot.0))
    } else {
        None
    }
}

fn describe_plan_block_label(func: &PlanFunctionV2, b_idx: usize) -> String {
    let block = &func.blocks[b_idx];
    if block.id == func.entry_block {
        format!(
            "Basic block plan_bb_{} (MIR bb{}, function entry)",
            block.id.0, block.mir_block.0
        )
    } else if block.is_mir_entry {
        format!(
            "Basic block plan_bb_{} (MIR bb{})",
            block.id.0, block.mir_block.0
        )
    } else if let Some((val, slot_id)) = short_circuit_bypass_info(&block.ops) {
        format!(
            "Basic block plan_bb_{} (MIR bb{}, short-circuit bypass: {val} -> sc_{slot_id})",
            block.id.0, block.mir_block.0
        )
    } else if let Some(PlanOpV2::ReadShortCircuitSlot { slot, .. }) = block.ops.first() {
        format!(
            "Basic block plan_bb_{} (MIR bb{}, short-circuit join <- sc_{})",
            block.id.0, block.mir_block.0, slot.0
        )
    } else {
        format!(
            "Basic block plan_bb_{} (MIR bb{}, short-circuit RHS evaluation)",
            block.id.0, block.mir_block.0
        )
    }
}

fn emit_function_c(
    out: &mut String,
    plan: &NativePlanV2,
    func: &PlanFunctionV2,
) -> Result<(), CEmitErrorV2> {
    let fn_id_u32 = u32::try_from(func.id.0)
        .map_err(|_| CEmitErrorV2::new(Some(func.id), "function_id overflow"))?;
    let sig = bowfin_fn_signature(plan, func)?;
    let args_contract = if func.parameters.is_empty() {
        "MUST be NULL (0 parameters)".to_owned()
    } else {
        format!(
            "non-NULL const {} * ({} parameter{})",
            func.args_symbol,
            func.parameters.len(),
            if func.parameters.len() == 1 { "" } else { "s" }
        )
    };
    let ret_contract = if func.return_type.is_none() {
        "MUST be NULL (void return)".to_owned()
    } else {
        format!(
            "non-NULL {} * (written on BOWFIN_STATUS_OK only)",
            func.ret_symbol
        )
    };

    let _ = writeln!(
        out,
        "/*\n \
         * Bowfin function: {sig} (FunctionId({}), line {}:{})\n \
         * BowfinAbiV2 contract:\n \
         *   - ctx     : non-NULL execution context\n \
         *   - args    : {args_contract}\n \
         *   - out_ret : {ret_contract}\n \
         */",
        func.id.0, func.span.line, func.span.column
    );
    let _ = writeln!(
        out,
        "BowfinStatus {}(\n    BowfinExecCtx *ctx,\n    const {} *args,\n    {} *out_ret\n) {{",
        func.symbol, func.args_symbol, func.ret_symbol
    );

    // Frame variable declarations at C17 block start.
    for (idx, p) in func.parameters.iter().enumerate() {
        let c_ty = c_storage_type(p.ty).map_err(|m| CEmitErrorV2::new(Some(func.id), m))?;
        let p_ty_name = bowfin_type_name(plan, p.ty, Some(func.id))?;
        let decl = format_c_decl(&c_ty, &format!("param_{idx}"));
        let _ = writeln!(
            out,
            "    {decl}; /* param {}: {p_ty_name} */",
            sanitize_c_comment(&p.name)
        );
    }
    for (idx, l) in func.locals.iter().enumerate() {
        let c_ty = c_storage_type(l.ty).map_err(|m| CEmitErrorV2::new(Some(func.id), m))?;
        let l_ty_name = bowfin_type_name(plan, l.ty, Some(func.id))?;
        let mut_kw = if l.mutable { "mut " } else { "" };
        let decl = format_c_decl(&c_ty, &format!("local_{idx}"));
        let _ = writeln!(
            out,
            "    {decl}; /* local {mut_kw}{}: {l_ty_name} */",
            sanitize_c_comment(&l.name)
        );
    }
    if !func.temps.is_empty()
        || !func.short_circuit_slots.is_empty()
        || !func.result_scrutinee_slots.is_empty()
        || !func.temp_region_counters.is_empty()
        || func.has_resource_custody_frame
    {
        let _ = writeln!(
            out,
            "    /* ANF evaluation temporaries, merge slots, region counters, and custody flags */"
        );
    }
    for (idx, t) in func.temps.iter().enumerate() {
        let c_ty = c_storage_type(t.ty).map_err(|m| CEmitErrorV2::new(Some(func.id), m))?;
        let decl = format_c_decl(&c_ty, &format!("tmp_{idx}"));
        let _ = writeln!(out, "    {decl};");
    }
    for idx in 0..func.short_circuit_slots.len() {
        let _ = writeln!(out, "    uint8_t sc_{idx};");
    }
    for (idx, slot) in func.result_scrutinee_slots.iter().enumerate() {
        let c_ty = c_storage_type(PlanTypeV2::Result(slot.result))
            .map_err(|m| CEmitErrorV2::new(Some(func.id), m))?;
        let decl = format_c_decl(&c_ty, &format!("rslot_{idx}"));
        let _ = writeln!(out, "    {decl};");
    }
    for idx in 0..func.temp_region_counters.len() {
        let _ = writeln!(out, "    uint32_t treg_{idx};");
    }
    if func.has_resource_custody_frame {
        let _ = writeln!(out, "    BowfinCleanupFrameV2 cleanup_frame;");
        for (idx, l) in func.locals.iter().enumerate() {
            if is_cleanup_local_owner(func, l.id) {
                let _ = writeln!(out, "    uint8_t cleanup_init_local_{idx};");
                if matches!(l.ty, PlanTypeV2::Result(_))
                    && plan_type_contains_resource(plan, l.ty)
                        .map_err(|m| CEmitErrorV2::new(Some(func.id), m))?
                {
                    let _ = writeln!(out, "    uint8_t cleanup_moved_local_{idx};");
                }
            }
        }
        for (idx, p) in func.parameters.iter().enumerate() {
            if is_cleanup_param_owner(func, p.id)
                && matches!(p.ty, PlanTypeV2::Result(_))
                && plan_type_contains_resource(plan, p.ty)
                    .map_err(|m| CEmitErrorV2::new(Some(func.id), m))?
            {
                let _ = writeln!(out, "    uint8_t cleanup_moved_param_{idx};");
            }
        }
    }

    // Enforce BowfinAbiV2 three-pointer NULL and non-NULL contract.
    let args_check = if func.parameters.is_empty() {
        "args != NULL"
    } else {
        "args == NULL"
    };
    let ret_check = if func.return_type.is_none() {
        "out_ret != NULL"
    } else {
        "out_ret == NULL"
    };
    let _ = writeln!(
        out,
        "\n    /* Enforce BowfinAbiV2 three-pointer NULL / non-NULL entry contract */"
    );
    let _ = writeln!(
        out,
        "    if (ctx == NULL || {args_check} || {ret_check}) {{\n        return BOWFIN_STATUS_INTERNAL_INTEGRITY;\n    }}"
    );

    // Zero-initialize all slots scalar-by-scalar (zero implicit memset) and mark
    // used so valid Bowfin unused let bindings never trigger -Werror.
    if !func.parameters.is_empty()
        || !func.locals.is_empty()
        || !func.temps.is_empty()
        || !func.short_circuit_slots.is_empty()
        || !func.result_scrutinee_slots.is_empty()
        || !func.temp_region_counters.is_empty()
        || func.has_resource_custody_frame
    {
        let _ = writeln!(
            out,
            "\n    /* Unpack parameters and zero-initialize frame slots scalar-by-scalar (zero memset) */"
        );
    }
    for (idx, p) in func.parameters.iter().enumerate() {
        emit_c_copy_value(
            out,
            plan,
            func.id,
            &format!("param_{idx}"),
            &format!("args->arg_{idx}"),
            p.ty,
            "    ",
        )?;
        let _ = writeln!(out, "    (void)param_{idx};");
    }
    for (idx, l) in func.locals.iter().enumerate() {
        emit_c_zero_init(out, plan, func.id, &format!("local_{idx}"), l.ty, "    ")?;
        let _ = writeln!(out, "    (void)local_{idx};");
    }
    for (idx, t) in func.temps.iter().enumerate() {
        emit_c_zero_init(out, plan, func.id, &format!("tmp_{idx}"), t.ty, "    ")?;
        let _ = writeln!(out, "    (void)tmp_{idx};");
    }
    for idx in 0..func.short_circuit_slots.len() {
        let _ = writeln!(out, "    sc_{idx} = 0u;");
        let _ = writeln!(out, "    (void)sc_{idx};");
    }
    for (idx, slot) in func.result_scrutinee_slots.iter().enumerate() {
        emit_c_zero_init(
            out,
            plan,
            func.id,
            &format!("rslot_{idx}"),
            PlanTypeV2::Result(slot.result),
            "    ",
        )?;
        let _ = writeln!(out, "    (void)rslot_{idx};");
    }
    for idx in 0..func.temp_region_counters.len() {
        let _ = writeln!(out, "    treg_{idx} = 0u;");
        let _ = writeln!(out, "    (void)treg_{idx};");
    }
    if func.has_resource_custody_frame {
        let _ = writeln!(out, "    cleanup_frame.prev = NULL;");
        let _ = writeln!(out, "    cleanup_frame.function_id = UINT32_C(0);");
        let _ = writeln!(out, "    cleanup_frame.reserved_pad = UINT32_C(0);");
        for (idx, l) in func.locals.iter().enumerate() {
            if is_cleanup_local_owner(func, l.id) {
                let _ = writeln!(out, "    cleanup_init_local_{idx} = 0u;");
                let _ = writeln!(out, "    (void)cleanup_init_local_{idx};");
                if matches!(l.ty, PlanTypeV2::Result(_))
                    && plan_type_contains_resource(plan, l.ty)
                        .map_err(|m| CEmitErrorV2::new(Some(func.id), m))?
                {
                    let _ = writeln!(out, "    cleanup_moved_local_{idx} = 0u;");
                    let _ = writeln!(out, "    (void)cleanup_moved_local_{idx};");
                }
            }
        }
        for (idx, p) in func.parameters.iter().enumerate() {
            if is_cleanup_param_owner(func, p.id)
                && matches!(p.ty, PlanTypeV2::Result(_))
                && plan_type_contains_resource(plan, p.ty)
                    .map_err(|m| CEmitErrorV2::new(Some(func.id), m))?
            {
                let _ = writeln!(out, "    cleanup_moved_param_{idx} = 0u;");
                let _ = writeln!(out, "    (void)cleanup_moved_param_{idx};");
            }
        }
        let _ = writeln!(
            out,
            "    {{ BowfinStatus st = bowfin_rt_v2_push_cleanup_frame(ctx, &cleanup_frame, UINT32_C({fn_id_u32})); if (st != BOWFIN_STATUS_OK) {{ return st; }} }}"
        );
    }

    let reachable = compute_reachable_blocks(func);
    let _ = writeln!(
        out,
        "\n    goto plan_bb_{}; /* enter MIR bb{} */",
        func.entry_block.0, func.blocks[func.entry_block.0 as usize].mir_block.0
    );

    for (b_idx, block) in func.blocks.iter().enumerate() {
        if !reachable[b_idx] {
            continue;
        }
        let block_label = describe_plan_block_label(func, b_idx);
        let _ = writeln!(out, "\n    /* {block_label} */");
        let _ = writeln!(out, "plan_bb_{}: ;", block.id.0);
        for (op_idx, op) in block.ops.iter().enumerate() {
            emit_op_comment_c(out, plan, func, &block.ops, op_idx)?;
            emit_op_c(out, plan, func, op)?;
        }
        emit_terminator_c(out, plan, func, &block.terminator)?;
    }

    let _ = writeln!(out, "}}\n");
    Ok(())
}

fn emit_op_comment_c(
    out: &mut String,
    plan: &NativePlanV2,
    func: &PlanFunctionV2,
    ops: &[PlanOpV2],
    op_idx: usize,
) -> Result<(), CEmitErrorV2> {
    let prev = op_idx.checked_sub(1).and_then(|idx| ops.get(idx));
    let next = ops.get(op_idx + 1);
    let after_next = ops.get(op_idx + 2);

    match &ops[op_idx] {
        PlanOpV2::ChargeFuel { units, site } => {
            let site_desc = describe_stop_site(plan, site.0, Some(func.id))?;
            if matches!(next, Some(PlanOpV2::CheckCallDepth { .. })) {
                let callee_suffix = match after_next {
                    Some(
                        PlanOpV2::CallValue { callee, .. } | PlanOpV2::CallVoid { callee, .. },
                    ) => {
                        let callee_fn = find_function(plan, *callee, Some(func.id))?;
                        format!(" for {}", sanitize_c_comment(&callee_fn.name))
                    }
                    _ => String::new(),
                };
                let _ = writeln!(
                    out,
                    "    /* Pre-frame fuel debit ({units} unit) & call-depth check{callee_suffix} ({site_desc}) */"
                );
            } else if let Some(PlanOpV2::CheckExprDepth { depth, .. }) = next {
                let _ = writeln!(
                    out,
                    "    /* Expression fuel debit ({units} unit) & expr-depth check (depth={depth}, {site_desc}) */"
                );
            } else {
                let _ = writeln!(
                    out,
                    "    /* MIR step fuel debit ({units} unit, {site_desc}) */"
                );
            }
        }
        PlanOpV2::CheckExprDepth { depth, site } => {
            if !matches!(prev, Some(PlanOpV2::ChargeFuel { .. })) {
                let site_desc = describe_stop_site(plan, site.0, Some(func.id))?;
                let _ = writeln!(
                    out,
                    "    /* Expression-depth check (depth={depth}, {site_desc}) */"
                );
            }
        }
        PlanOpV2::CheckCallDepth { site } => {
            if !matches!(prev, Some(PlanOpV2::ChargeFuel { .. })) {
                let site_desc = describe_stop_site(plan, site.0, Some(func.id))?;
                let _ = writeln!(out, "    /* Pre-frame call-depth check ({site_desc}) */");
            }
        }
        PlanOpV2::CheckedRangeConst {
            range, value, site, ..
        } => {
            let r = find_range(plan, *range, Some(func.id))?;
            let site_desc = describe_stop_site(plan, site.0, Some(func.id))?;
            let _ = writeln!(
                out,
                "    /* Checked range-literal trap guard: {value} in {} [{}..={}] ({site_desc}) */",
                sanitize_c_comment(&r.name),
                r.min,
                r.max
            );
        }
        PlanOpV2::CheckedAdd { range, site, .. } => {
            let r = find_range(plan, *range, Some(func.id))?;
            let site_desc = describe_stop_site(plan, site.0, Some(func.id))?;
            let _ = writeln!(
                out,
                "    /* Checked 128-bit addition & range trap guard: {} [{}..={}] ({site_desc}) */",
                sanitize_c_comment(&r.name),
                r.min,
                r.max
            );
        }
        PlanOpV2::CheckedSub { range, site, .. } => {
            let r = find_range(plan, *range, Some(func.id))?;
            let site_desc = describe_stop_site(plan, site.0, Some(func.id))?;
            let _ = writeln!(
                out,
                "    /* Checked 128-bit subtraction & range trap guard: {} [{}..={}] ({site_desc}) */",
                sanitize_c_comment(&r.name),
                r.min,
                r.max
            );
        }
        PlanOpV2::ConstructRecord { record, .. } => {
            let rec = find_record(plan, *record, Some(func.id))?;
            let _ = writeln!(
                out,
                "    /* Assemble record {} in canonical field declaration order */",
                sanitize_c_comment(&rec.name)
            );
        }
        PlanOpV2::ConstructResult { result, tag, .. } => {
            let variant = match tag {
                ResultTag::Ok => "Ok",
                ResultTag::Error => "Error",
            };
            let _ = writeln!(
                out,
                "    /* Assemble tagged Result variant {variant} (BowfinRes_{}) */",
                result.0
            );
        }
        PlanOpV2::CallValue {
            callee, call_site, ..
        }
        | PlanOpV2::CallVoid {
            callee, call_site, ..
        } => {
            let callee_fn = find_function(plan, *callee, Some(func.id))?;
            let cs = plan
                .call_sites
                .get(call_site.0 as usize)
                .ok_or_else(|| CEmitErrorV2::new(Some(func.id), "CallSiteId out of bounds"))?;
            let _ = writeln!(
                out,
                "    /* Invoke Bowfin function {} ({}, call_site#{}, line {}:{}) */",
                sanitize_c_comment(&callee_fn.name),
                callee_fn.symbol,
                call_site.0,
                cs.call_line,
                cs.call_col
            );
        }
        PlanOpV2::TrustedOpen { ordinal, .. } => {
            let _ = writeln!(
                out,
                "    /* Invoke approved sensor-demo SensorOpenV1 binding (ordinal {ordinal}) */"
            );
        }
        PlanOpV2::TrustedRead { ordinal, .. } => {
            let _ = writeln!(
                out,
                "    /* Invoke approved sensor-demo SensorReadV1 binding (ordinal {ordinal}) */"
            );
        }
        PlanOpV2::TrustedFinish { ordinal, .. } => {
            let _ = writeln!(
                out,
                "    /* Invoke approved sensor-demo SensorFinishV1 completion binding (ordinal {ordinal}) */"
            );
        }
        PlanOpV2::WriteLocal { local, is_init, .. } => {
            let (idx, _) = find_local_slot(func, *local)?;
            let verb = if *is_init { "Bind" } else { "Assign" };
            let _ = writeln!(
                out,
                "    /* {verb} local {} (local_{idx}) */",
                sanitize_c_comment(&func.locals[idx].name)
            );
        }
        PlanOpV2::ReplaceOwnedRecord { local, record, .. } => {
            let (idx, _) = find_local_slot(func, *local)?;
            let rec = find_record(plan, *record, Some(func.id))?;
            let _ = writeln!(
                out,
                "    /* Replace owned record {} in local {} (local_{idx}) */",
                sanitize_c_comment(&rec.name),
                sanitize_c_comment(&func.locals[idx].name)
            );
        }
        PlanOpV2::BindResultPayload { local, tag, .. } => {
            let (idx, _) = find_local_slot(func, *local)?;
            let variant = match tag {
                ResultTag::Ok => "Ok",
                ResultTag::Error => "Error",
            };
            let _ = writeln!(
                out,
                "    /* Bind matched {variant} payload into local {} (local_{idx}) */",
                sanitize_c_comment(&func.locals[idx].name)
            );
        }
        PlanOpV2::ForwardResultError { inner, outer, .. } => {
            let _ = writeln!(
                out,
                "    /* Forward propagated Error payload from BowfinRes_{} to BowfinRes_{} */",
                inner.0, outer.0
            );
        }
        PlanOpV2::CleanupLocalOwner { local, site } => {
            let (idx, _) = find_local_slot(func, *local)?;
            let site_desc = describe_stop_site(plan, site.0, Some(func.id))?;
            let _ = writeln!(
                out,
                "    /* Lexical LIFO cleanup check for local {} (local_{idx}, {site_desc}) */",
                sanitize_c_comment(&func.locals[idx].name)
            );
        }
        PlanOpV2::CleanupParamOwner { param, site } => {
            let (idx, _) = find_param_slot(func, *param)?;
            let site_desc = describe_stop_site(plan, site.0, Some(func.id))?;
            let _ = writeln!(
                out,
                "    /* Return LIFO cleanup check for param {} (param_{idx}, {site_desc}) */",
                sanitize_c_comment(&func.parameters[idx].name)
            );
        }
        _ => {}
    }
    Ok(())
}

// Emit a portable 128-bit range check and narrowing assignment in C17, routing
// comparisons, trap-witness limb extraction, and int64_t narrowing exclusively
// through bowfin_i128_* inline helpers so emitted C17 compiles identically both
// with native __int128 and with the pure C17 32-bit two-limb struct fallback.
fn emit_checked_i128_range_store_c(
    out: &mut String,
    plan: &NativePlanV2,
    fn_id: FunctionId,
    val128_expr: &str,
    range: RangeTypeId,
    site_id: u32,
    dst: TempId,
) -> Result<(), CEmitErrorV2> {
    let r = find_range(plan, range, Some(fn_id))?;
    let min_lit = c_i64_literal(r.min);
    let max_lit = c_i64_literal(r.max);
    let _ = writeln!(out, "    {{");
    let _ = writeln!(out, "        bowfin_i128 v128 = {val128_expr};");
    let _ = writeln!(
        out,
        "        if (bowfin_i128_cmp(v128, bowfin_i128_from_i64({min_lit})) < 0 || bowfin_i128_cmp(v128, bowfin_i128_from_i64({max_lit})) > 0) {{"
    );
    let _ = writeln!(out, "            uint64_t lo = bowfin_i128_lo(v128);");
    let _ = writeln!(out, "            int64_t hi = bowfin_i128_hi(v128);");
    let _ = writeln!(
        out,
        "            return bowfin_rt_v2_trap_range(ctx, UINT32_C({site_id}), lo, hi);"
    );
    let _ = writeln!(out, "        }}");
    let _ = writeln!(out, "        tmp_{} = bowfin_i128_to_i64(v128);", dst.0);
    let _ = writeln!(out, "    }}");
    Ok(())
}

fn emit_op_c(
    out: &mut String,
    plan: &NativePlanV2,
    func: &PlanFunctionV2,
    op: &PlanOpV2,
) -> Result<(), CEmitErrorV2> {
    let fn_id_u32 = u32::try_from(func.id.0)
        .map_err(|_| CEmitErrorV2::new(Some(func.id), "function_id overflow"))?;
    match op {
        PlanOpV2::ChargeFuel { units, site } => {
            let _ = writeln!(
                out,
                "    {{ BowfinStatus st = bowfin_rt_v2_charge_fuel(ctx, UINT32_C({units}), UINT32_C({})); if (st != BOWFIN_STATUS_OK) {{ return st; }} }}",
                site.0
            );
        }
        PlanOpV2::CheckExprDepth { depth, site } => {
            let _ = writeln!(
                out,
                "    {{ BowfinStatus st = bowfin_rt_v2_check_expr_depth(ctx, UINT32_C({depth}), UINT32_C({})); if (st != BOWFIN_STATUS_OK) {{ return st; }} }}",
                site.0
            );
        }
        PlanOpV2::CheckCallDepth { site } => {
            let _ = writeln!(
                out,
                "    {{ BowfinStatus st = bowfin_rt_v2_check_call_depth(ctx, UINT32_C({})); if (st != BOWFIN_STATUS_OK) {{ return st; }} }}",
                site.0
            );
        }
        PlanOpV2::ConstBool { dst, value } => {
            let lit = if *value { "1u" } else { "0u" };
            let _ = writeln!(out, "    tmp_{} = {lit};", dst.0);
        }
        PlanOpV2::ConstInt { dst, value } => {
            let _ = writeln!(out, "    tmp_{} = {};", dst.0, c_i64_literal(*value));
        }
        PlanOpV2::CheckedRangeConst {
            dst,
            range,
            value,
            site,
        } => {
            let expr = format!("bowfin_i128_from_i64({})", c_i64_literal(*value));
            emit_checked_i128_range_store_c(out, plan, func.id, &expr, *range, site.0, *dst)?;
        }
        PlanOpV2::ReadPlace { dst, place } => {
            let (var, ty, place_label) = resolve_place_var(func, *place)?;
            if matches!(ty, PlanTypeV2::Record(_) | PlanTypeV2::Result(_)) {
                let _ = writeln!(out, "    /* Copy {place_label} */");
                emit_c_copy_value(
                    out,
                    plan,
                    func.id,
                    &format!("tmp_{}", dst.0),
                    &var,
                    ty,
                    "    ",
                )?;
            } else {
                let _ = writeln!(out, "    tmp_{} = {var}; /* {place_label} */", dst.0);
            }
        }
        PlanOpV2::MovePlace { dst, place } => {
            let (var, ty, place_label) = resolve_place_var(func, *place)?;
            let _ = writeln!(out, "    /* Move linear ownership from {place_label} */");
            emit_c_copy_value(
                out,
                plan,
                func.id,
                &format!("tmp_{}", dst.0),
                &var,
                ty,
                "    ",
            )?;
            emit_c_zero_init(out, plan, func.id, &var, ty, "    ")?;
            if func.has_resource_custody_frame
                && matches!(ty, PlanTypeV2::Result(_))
                && plan_type_contains_resource(plan, ty)
                    .map_err(|m| CEmitErrorV2::new(Some(func.id), m))?
            {
                match *place {
                    Place::Local(lid) if is_cleanup_local_owner(func, lid) => {
                        let (idx, _) = find_local_slot(func, lid)?;
                        let _ = writeln!(out, "    cleanup_moved_local_{idx} = 1u;");
                    }
                    Place::Parameter(pid) if is_cleanup_param_owner(func, pid) => {
                        let (idx, _) = find_param_slot(func, pid)?;
                        let _ = writeln!(out, "    cleanup_moved_param_{idx} = 1u;");
                    }
                    _ => {}
                }
            }
        }
        PlanOpV2::BorrowPlace {
            dst, kind, place, ..
        } => {
            let (var, _, place_label) = resolve_place_var(func, *place)?;
            let borrow_kw = match kind {
                BorrowKind::Shared => "&",
                BorrowKind::Mutable => "&mut ",
            };
            let _ = writeln!(
                out,
                "    tmp_{} = &{var}; /* borrow {borrow_kw}{place_label} */",
                dst.0
            );
        }
        PlanOpV2::DerefRead {
            dst,
            reference,
            referent,
        } => {
            if !matches!(referent, ReferentType::Bool | ReferentType::Range(_)) {
                return Err(CEmitErrorV2::new(
                    Some(func.id),
                    "non-scalar DerefRead in Stage N2B-2a plan",
                ));
            }
            let (ref_var, _, place_label) = resolve_place_var(func, *reference)?;
            let _ = writeln!(
                out,
                "    tmp_{} = *({ref_var}); /* deref {place_label} */",
                dst.0
            );
        }
        PlanOpV2::ReadField {
            dst,
            owner,
            record,
            field,
        } => {
            let (owner_var, _, place_label) = resolve_place_var(func, *owner)?;
            let (decl_idx, field_label) =
                find_field_decl_and_label(plan, *record, *field, Some(func.id))?;
            let _ = writeln!(
                out,
                "    tmp_{} = {owner_var}.f_{decl_idx}; /* {place_label} -> {field_label} */",
                dst.0
            );
        }
        PlanOpV2::ReadRefField {
            dst,
            reference,
            record,
            field,
        } => {
            let (ref_var, _, place_label) = resolve_place_var(func, *reference)?;
            let (decl_idx, field_label) =
                find_field_decl_and_label(plan, *record, *field, Some(func.id))?;
            let _ = writeln!(
                out,
                "    tmp_{} = ({ref_var})->f_{decl_idx}; /* {place_label} -> {field_label} */",
                dst.0
            );
        }
        PlanOpV2::UnaryNot { dst, operand } => {
            let _ = writeln!(
                out,
                "    tmp_{} = (uint8_t)(tmp_{} == 0u ? 1u : 0u);",
                dst.0, operand.0
            );
        }
        PlanOpV2::CheckedAdd {
            dst,
            left,
            right,
            range,
            site,
        } => {
            let expr = format!(
                "bowfin_i128_add(bowfin_i128_from_i64(tmp_{}), bowfin_i128_from_i64(tmp_{}))",
                left.0, right.0
            );
            emit_checked_i128_range_store_c(out, plan, func.id, &expr, *range, site.0, *dst)?;
        }
        PlanOpV2::CheckedSub {
            dst,
            left,
            right,
            range,
            site,
        } => {
            let expr = format!(
                "bowfin_i128_sub(bowfin_i128_from_i64(tmp_{}), bowfin_i128_from_i64(tmp_{}))",
                left.0, right.0
            );
            emit_checked_i128_range_store_c(out, plan, func.id, &expr, *range, site.0, *dst)?;
        }
        PlanOpV2::CompareNumeric {
            dst,
            op,
            left,
            right,
        } => {
            let sym = match op {
                NumericCmpOp::LessEqual => "<=",
                NumericCmpOp::Equal => "==",
            };
            let _ = writeln!(
                out,
                "    tmp_{} = (uint8_t)(tmp_{} {sym} tmp_{} ? 1u : 0u);",
                dst.0, left.0, right.0
            );
        }
        PlanOpV2::CompareBoolEq { dst, left, right } => {
            let _ = writeln!(
                out,
                "    tmp_{} = (uint8_t)(tmp_{} == tmp_{} ? 1u : 0u);",
                dst.0, left.0, right.0
            );
        }
        PlanOpV2::ConstructRecord {
            dst,
            fields_in_decl_order,
            ..
        } => {
            for (decl_idx, &(_, src_tid)) in fields_in_decl_order.iter().enumerate() {
                let _ = writeln!(out, "    tmp_{}.f_{decl_idx} = tmp_{};", dst.0, src_tid.0);
            }
        }
        PlanOpV2::ConstructResult {
            dst,
            result,
            tag,
            payload,
        } => {
            let res = find_result(plan, *result, Some(func.id))?;
            match tag {
                ResultTag::Ok => {
                    let _ = writeln!(out, "    tmp_{}.tag = 0u;", dst.0);
                    emit_c_copy_value(
                        out,
                        plan,
                        func.id,
                        &format!("tmp_{}.ok_val", dst.0),
                        &format!("tmp_{}", payload.0),
                        res.ok_ty,
                        "    ",
                    )?;
                    emit_c_zero_init(
                        out,
                        plan,
                        func.id,
                        &format!("tmp_{}.err_val", dst.0),
                        res.err_ty,
                        "    ",
                    )?;
                }
                ResultTag::Error => {
                    let _ = writeln!(out, "    tmp_{}.tag = 1u;", dst.0);
                    emit_c_zero_init(
                        out,
                        plan,
                        func.id,
                        &format!("tmp_{}.ok_val", dst.0),
                        res.ok_ty,
                        "    ",
                    )?;
                    emit_c_copy_value(
                        out,
                        plan,
                        func.id,
                        &format!("tmp_{}.err_val", dst.0),
                        &format!("tmp_{}", payload.0),
                        res.err_ty,
                        "    ",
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
            emit_call_c(
                out,
                plan,
                func,
                *callee,
                args,
                call_site.0,
                invoke_site.0,
                Some(*dst),
            )?;
        }
        PlanOpV2::CallVoid {
            callee,
            args,
            call_site,
            invoke_site,
        } => {
            emit_call_c(
                out,
                plan,
                func,
                *callee,
                args,
                call_site.0,
                invoke_site.0,
                None,
            )?;
        }
        PlanOpV2::TrustedOpen {
            dst,
            ordinal,
            result,
            ..
        } => {
            let _ = find_result(plan, *result, Some(func.id))?;
            let _ = writeln!(
                out,
                "    {{ BowfinStatus st = bowfin_rt_v2_trusted_open(ctx, &bowfin_v2_module_meta, UINT32_C({ordinal}), UINT32_C({fn_id_u32}), &tmp_{0}.tag, &tmp_{0}.ok_val, &tmp_{0}.err_val); if (st != BOWFIN_STATUS_OK) {{ return st; }} }}",
                dst.0
            );
        }
        PlanOpV2::TrustedRead {
            dst,
            ordinal,
            result,
            sensor_ref,
            ..
        } => {
            let _ = find_result(plan, *result, Some(func.id))?;
            let _ = writeln!(
                out,
                "    {{ BowfinStatus st = bowfin_rt_v2_trusted_read(ctx, &bowfin_v2_module_meta, UINT32_C({ordinal}), UINT32_C({fn_id_u32}), tmp_{1}, &tmp_{0}.tag, &tmp_{0}.ok_val, &tmp_{0}.err_val); if (st != BOWFIN_STATUS_OK) {{ return st; }} }}",
                dst.0, sensor_ref.0
            );
        }
        PlanOpV2::TrustedFinish {
            dst,
            ordinal,
            result,
            sensor,
            ..
        } => {
            let _ = find_result(plan, *result, Some(func.id))?;
            let _ = writeln!(
                out,
                "    {{ BowfinStatus st = bowfin_rt_v2_trusted_finish(ctx, &bowfin_v2_module_meta, UINT32_C({ordinal}), UINT32_C({fn_id_u32}), tmp_{1}, &tmp_{0}.tag, &tmp_{0}.ok_val, &tmp_{0}.err_val); if (st != BOWFIN_STATUS_OK) {{ return st; }} }}",
                dst.0, sensor.0
            );
        }
        PlanOpV2::WriteLocal {
            local,
            src,
            is_init,
        } => {
            let (idx, ty) = find_local_slot(func, *local)?;
            emit_c_copy_value(
                out,
                plan,
                func.id,
                &format!("local_{idx}"),
                &format!("tmp_{}", src.0),
                ty,
                "    ",
            )?;
            if *is_init
                && func.has_resource_custody_frame
                && is_cleanup_local_owner(func, *local)
                && matches!(ty, PlanTypeV2::Result(_))
                && plan_type_contains_resource(plan, ty)
                    .map_err(|m| CEmitErrorV2::new(Some(func.id), m))?
            {
                let _ = writeln!(out, "    cleanup_moved_local_{idx} = 0u;");
            }
        }
        PlanOpV2::ReplaceOwnedRecord { local, src, .. } => {
            let (idx, ty) = find_local_slot(func, *local)?;
            emit_c_copy_value(
                out,
                plan,
                func.id,
                &format!("local_{idx}"),
                &format!("tmp_{}", src.0),
                ty,
                "    ",
            )?;
        }
        PlanOpV2::WriteField {
            owner,
            record,
            field,
            src,
        } => {
            let (owner_idx, _) = find_local_slot(func, *owner)?;
            let (decl_idx, field_label) =
                find_field_decl_and_label(plan, *record, *field, Some(func.id))?;
            let _ = writeln!(
                out,
                "    local_{owner_idx}.f_{decl_idx} = tmp_{}; /* local {} -> {field_label} */",
                src.0,
                sanitize_c_comment(&func.locals[owner_idx].name)
            );
        }
        PlanOpV2::WriteRefField {
            reference,
            record,
            field,
            src,
        } => {
            let (ref_var, _, place_label) = resolve_place_var(func, *reference)?;
            let (decl_idx, field_label) =
                find_field_decl_and_label(plan, *record, *field, Some(func.id))?;
            let _ = writeln!(
                out,
                "    ({ref_var})->f_{decl_idx} = tmp_{}; /* {place_label} -> {field_label} */",
                src.0
            );
        }
        PlanOpV2::DerefWrite {
            reference,
            referent,
            src,
        } => {
            if !matches!(referent, ReferentType::Bool | ReferentType::Range(_)) {
                return Err(CEmitErrorV2::new(
                    Some(func.id),
                    "non-scalar DerefWrite in Stage N2B-2a plan",
                ));
            }
            let (ref_var, _, place_label) = resolve_place_var(func, *reference)?;
            let _ = writeln!(
                out,
                "    *({ref_var}) = tmp_{}; /* deref-assign {place_label} */",
                src.0
            );
        }
        PlanOpV2::WriteShortCircuitSlot { slot, src } => {
            let _ = writeln!(
                out,
                "    sc_{} = tmp_{}; /* store short-circuit outcome */",
                slot.0, src.0
            );
        }
        PlanOpV2::ReadShortCircuitSlot { dst, slot } => {
            let _ = writeln!(
                out,
                "    tmp_{} = sc_{}; /* read short-circuit outcome */",
                dst.0, slot.0
            );
        }
        PlanOpV2::WriteResultScrutineeSlot { slot, result, src } => {
            emit_c_copy_value(
                out,
                plan,
                func.id,
                &format!("rslot_{}", slot.0),
                &format!("tmp_{}", src.0),
                PlanTypeV2::Result(*result),
                "    ",
            )?;
        }
        PlanOpV2::BindResultPayload {
            local,
            slot,
            result,
            tag,
        } => {
            let (local_idx, local_ty) = find_local_slot(func, *local)?;
            let _ = find_result(plan, *result, Some(func.id))?;
            let src_field = match tag {
                ResultTag::Ok => format!("rslot_{}.ok_val", slot.0),
                ResultTag::Error => format!("rslot_{}.err_val", slot.0),
            };
            emit_c_copy_value(
                out,
                plan,
                func.id,
                &format!("local_{local_idx}"),
                &src_field,
                local_ty,
                "    ",
            )?;
            if func.has_resource_custody_frame
                && is_cleanup_local_owner(func, *local)
                && matches!(local_ty, PlanTypeV2::Result(_))
                && plan_type_contains_resource(plan, local_ty)
                    .map_err(|m| CEmitErrorV2::new(Some(func.id), m))?
            {
                let _ = writeln!(out, "    cleanup_moved_local_{local_idx} = 0u;");
            }
        }
        PlanOpV2::ForwardResultError {
            dst,
            slot,
            inner,
            outer,
        } => {
            let _ = find_result(plan, *inner, Some(func.id))?;
            let outer_res = find_result(plan, *outer, Some(func.id))?;
            let _ = writeln!(out, "    tmp_{}.tag = 1u;", dst.0);
            emit_c_zero_init(
                out,
                plan,
                func.id,
                &format!("tmp_{}.ok_val", dst.0),
                outer_res.ok_ty,
                "    ",
            )?;
            emit_c_copy_value(
                out,
                plan,
                func.id,
                &format!("tmp_{}.err_val", dst.0),
                &format!("rslot_{}.err_val", slot.0),
                outer_res.err_ty,
                "    ",
            )?;
        }
        PlanOpV2::EnterCleanupScope { scope_id } => {
            let scope = func
                .cleanup_scopes
                .get(*scope_id as usize)
                .ok_or_else(|| CEmitErrorV2::new(Some(func.id), "EnterCleanupScope OOB"))?;
            for &lid in &scope.owners_lifo {
                let (idx, _) = find_local_slot(func, lid)?;
                let _ = writeln!(out, "    cleanup_init_local_{idx} = 0u;");
            }
        }
        PlanOpV2::MarkCleanupOwnerInit { local } => {
            let (idx, _) = find_local_slot(func, *local)?;
            let _ = writeln!(out, "    cleanup_init_local_{idx} = 1u;");
        }
        PlanOpV2::CleanupLocalOwner { local, site } => {
            let (idx, lty) = find_local_slot(func, *local)?;
            let _ = writeln!(out, "    if (cleanup_init_local_{idx} != 0u) {{");
            match lty {
                PlanTypeV2::Resource(_) => {
                    let _ = writeln!(
                        out,
                        "        BowfinStatus st = bowfin_rt_v2_cleanup_sensor_slot(ctx, &local_{idx}, UINT32_C({}));",
                        site.0
                    );
                }
                PlanTypeV2::Result(_) => {
                    let _ = writeln!(
                        out,
                        "        BowfinStatus st = bowfin_rt_v2_cleanup_transferred_result_slot(ctx, cleanup_moved_local_{idx}, UINT32_C({}));",
                        site.0
                    );
                }
                _ => {
                    return Err(CEmitErrorV2::new(
                        Some(func.id),
                        "CleanupLocalOwner targets non-resource local",
                    ));
                }
            }
            let _ = writeln!(out, "        if (st != BOWFIN_STATUS_OK) {{ return st; }}");
            let _ = writeln!(out, "        cleanup_init_local_{idx} = 0u;");
            let _ = writeln!(out, "    }}");
        }
        PlanOpV2::CleanupParamOwner { param, site } => {
            let (idx, pty) = find_param_slot(func, *param)?;
            match pty {
                PlanTypeV2::Resource(_) => {
                    let _ = writeln!(
                        out,
                        "    {{ BowfinStatus st = bowfin_rt_v2_cleanup_sensor_slot(ctx, &param_{idx}, UINT32_C({})); if (st != BOWFIN_STATUS_OK) {{ return st; }} }}",
                        site.0
                    );
                }
                PlanTypeV2::Result(_) => {
                    let _ = writeln!(
                        out,
                        "    {{ BowfinStatus st = bowfin_rt_v2_cleanup_transferred_result_slot(ctx, cleanup_moved_param_{idx}, UINT32_C({})); if (st != BOWFIN_STATUS_OK) {{ return st; }} }}",
                        site.0
                    );
                }
                _ => {
                    return Err(CEmitErrorV2::new(
                        Some(func.id),
                        "CleanupParamOwner targets non-resource parameter",
                    ));
                }
            }
        }
        PlanOpV2::ResetTempRegionCounter { counter } => {
            let _ = writeln!(out, "    treg_{} = 0u;", counter.0);
        }
        PlanOpV2::IncrementTempRegionCounter { counter } => {
            let _ = writeln!(out, "    treg_{} += 1u;", counter.0);
        }
        PlanOpV2::RetireTempRegionOwners { counter, site } => {
            let _ = writeln!(out, "    while (treg_{} > 0u) {{", counter.0);
            let _ = writeln!(
                out,
                "        BowfinStatus st = bowfin_rt_v2_charge_fuel(ctx, UINT32_C(1), UINT32_C({}));",
                site.0
            );
            let _ = writeln!(out, "        if (st != BOWFIN_STATUS_OK) {{ return st; }}");
            let _ = writeln!(out, "        treg_{} -= 1u;", counter.0);
            let _ = writeln!(out, "    }}");
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn emit_call_c(
    out: &mut String,
    plan: &NativePlanV2,
    func: &PlanFunctionV2,
    callee: FunctionId,
    args: &[TempId],
    call_site_id: u32,
    invoke_site_id: u32,
    dst: Option<TempId>,
) -> Result<(), CEmitErrorV2> {
    let callee_fn = find_function(plan, callee, Some(func.id))?;
    let registered_temp_param_count = callee_fn
        .parameters
        .iter()
        .filter(|p| matches!(p.ty, PlanTypeV2::Result(_) | PlanTypeV2::Resource(_)))
        .count();
    let _ = writeln!(out, "    {{");
    let _ = writeln!(out, "        BowfinStatus st;");
    let args_expr = if args.is_empty() {
        "NULL".to_owned()
    } else {
        let _ = writeln!(out, "        {} call_args;", callee_fn.args_symbol);
        for (a_idx, &arg_tid) in args.iter().enumerate() {
            let arg_ty = resolve_temp_type(func, arg_tid)?;
            emit_c_copy_value(
                out,
                plan,
                func.id,
                &format!("call_args.arg_{a_idx}"),
                &format!("tmp_{}", arg_tid.0),
                arg_ty,
                "        ",
            )?;
        }
        "&call_args".to_owned()
    };

    let ret_expr = if let Some(dst_tid) = dst {
        if callee_fn.return_type.is_none() {
            return Err(CEmitErrorV2::new(
                Some(func.id),
                "CallValue targets no-value callee",
            ));
        }
        let dst_ty = resolve_temp_type(func, dst_tid)?;
        let _ = writeln!(out, "        {} call_ret;", callee_fn.ret_symbol);
        emit_c_zero_init(out, plan, func.id, "call_ret.value", dst_ty, "        ")?;
        "&call_ret".to_owned()
    } else {
        if callee_fn.return_type.is_some() {
            return Err(CEmitErrorV2::new(
                Some(func.id),
                "CallVoid targets value-returning callee",
            ));
        }
        "NULL".to_owned()
    };

    let _ = writeln!(out, "        st = bowfin_rt_v2_enter_frame(ctx);");
    let _ = writeln!(out, "        if (st != BOWFIN_STATUS_OK) {{ return st; }}");
    // Match Machine::enter parameter temporary_take charges after pushing the
    // callee frame so fuel exhaustion unwinds with the callee on trace_call_sites.
    for _ in 0..registered_temp_param_count {
        let _ = writeln!(
            out,
            "        st = bowfin_rt_v2_charge_fuel(ctx, UINT32_C(1), UINT32_C({invoke_site_id}));"
        );
        let _ = writeln!(out, "        if (st != BOWFIN_STATUS_OK) {{");
        let _ = writeln!(
            out,
            "            bowfin_rt_v2_leave_frame_err(ctx, UINT32_C({call_site_id}));"
        );
        let _ = writeln!(out, "            return st;");
        let _ = writeln!(out, "        }}");
    }
    let _ = writeln!(
        out,
        "        st = {}(ctx, {args_expr}, {ret_expr});",
        callee_fn.symbol
    );
    let _ = writeln!(out, "        if (st != BOWFIN_STATUS_OK) {{");
    let _ = writeln!(
        out,
        "            bowfin_rt_v2_leave_frame_err(ctx, UINT32_C({call_site_id}));"
    );
    let _ = writeln!(out, "            return st;");
    let _ = writeln!(out, "        }}");
    let _ = writeln!(out, "        bowfin_rt_v2_leave_frame_ok(ctx);");

    if let Some(dst_tid) = dst {
        let dst_ty = resolve_temp_type(func, dst_tid)?;
        emit_c_copy_value(
            out,
            plan,
            func.id,
            &format!("tmp_{}", dst_tid.0),
            "call_ret.value",
            dst_ty,
            "        ",
        )?;
    }
    let _ = writeln!(out, "    }}");
    Ok(())
}

fn emit_terminator_c(
    out: &mut String,
    plan: &NativePlanV2,
    func: &PlanFunctionV2,
    term: &PlanTerminatorV2,
) -> Result<(), CEmitErrorV2> {
    match term {
        PlanTerminatorV2::Goto { target } => {
            let target_blk = &func.blocks[target.0 as usize];
            if target_blk.is_mir_entry {
                let _ = writeln!(
                    out,
                    "    goto plan_bb_{}; /* -> MIR bb{} */",
                    target.0, target_blk.mir_block.0
                );
            } else {
                let _ = writeln!(
                    out,
                    "    goto plan_bb_{}; /* -> short-circuit join */",
                    target.0
                );
            }
        }
        PlanTerminatorV2::Branch {
            cond,
            then_target,
            else_target,
        } => {
            let then_blk = &func.blocks[then_target.0 as usize];
            let else_blk = &func.blocks[else_target.0 as usize];
            if !then_blk.is_mir_entry && !else_blk.is_mir_entry {
                if let Some((false, slot_id)) = short_circuit_bypass_info(&else_blk.ops) {
                    let _ = writeln!(
                        out,
                        "    /* Short-circuit logical-and branch: RHS -> plan_bb_{}, bypass (false -> sc_{slot_id}) -> plan_bb_{} */",
                        then_target.0, else_target.0
                    );
                } else if let Some((true, slot_id)) = short_circuit_bypass_info(&then_blk.ops) {
                    let _ = writeln!(
                        out,
                        "    /* Short-circuit logical-or branch: bypass (true -> sc_{slot_id}) -> plan_bb_{}, RHS -> plan_bb_{} */",
                        then_target.0, else_target.0
                    );
                } else {
                    let _ = writeln!(out, "    /* Short-circuit conditional branch */");
                }
            } else {
                let _ = writeln!(
                    out,
                    "    /* MIR conditional branch: true -> plan_bb_{} (MIR bb{}), false -> plan_bb_{} (MIR bb{}) */",
                    then_target.0, then_blk.mir_block.0, else_target.0, else_blk.mir_block.0
                );
            }
            let _ = writeln!(
                out,
                "    if (tmp_{} != 0u) {{ goto plan_bb_{}; }} else {{ goto plan_bb_{}; }}",
                cond.0, then_target.0, else_target.0
            );
        }
        PlanTerminatorV2::BranchResult {
            slot,
            ok_target,
            error_target,
            ..
        } => {
            let ok_blk = &func.blocks[ok_target.0 as usize];
            let err_blk = &func.blocks[error_target.0 as usize];
            let _ = writeln!(
                out,
                "    /* Result tag dispatch on rslot_{}: Ok -> plan_bb_{} (MIR bb{}), Error -> plan_bb_{} (MIR bb{}) */",
                slot.0, ok_target.0, ok_blk.mir_block.0, error_target.0, err_blk.mir_block.0
            );
            let _ = writeln!(
                out,
                "    if (rslot_{}.tag == 0u) {{ goto plan_bb_{}; }} else {{ goto plan_bb_{}; }}",
                slot.0, ok_target.0, error_target.0
            );
        }
        PlanTerminatorV2::ReturnValue { value, site } => {
            if func.has_resource_custody_frame {
                let _ = writeln!(
                    out,
                    "    {{ BowfinStatus st = bowfin_rt_v2_pop_cleanup_frame(ctx, &cleanup_frame); if (st != BOWFIN_STATUS_OK) {{ return st; }} }}"
                );
            }
            let val_ty = resolve_temp_type(func, *value)?;
            let _ = writeln!(
                out,
                "    /* Commit return value to *out_ret on BOWFIN_STATUS_OK */"
            );
            emit_c_copy_value(
                out,
                plan,
                func.id,
                "out_ret->value",
                &format!("tmp_{}", value.0),
                val_ty,
                "    ",
            )?;
            let _ = writeln!(
                out,
                "    bowfin_rt_v2_note_return_site(ctx, UINT32_C({}));",
                site.0
            );
            let _ = writeln!(out, "    return BOWFIN_STATUS_OK;");
        }
        PlanTerminatorV2::ReturnVoid => {
            if func.has_resource_custody_frame {
                let _ = writeln!(
                    out,
                    "    {{ BowfinStatus st = bowfin_rt_v2_pop_cleanup_frame(ctx, &cleanup_frame); if (st != BOWFIN_STATUS_OK) {{ return st; }} }}"
                );
            }
            let _ = writeln!(out, "    return BOWFIN_STATUS_OK;");
        }
    }
    Ok(())
}
