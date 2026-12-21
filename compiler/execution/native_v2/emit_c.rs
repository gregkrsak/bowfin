//! Program-specific Restricted C17 (`-O0`) emitter over sealed [`ValidatedNativePlanV2`].
//!
//! Consumes only [`ValidatedNativePlanV2`] (never raw MIR or unvalidated
//! [`NativePlanV2`]) and emits self-contained C17 translation units targeting
//! authentic `gcc` with `-std=c17 -O0 -m64 -fPIC -fno-strict-aliasing -Wall -Wextra -Werror`:
//! - includes only `"bowfin_rt_v2.h"` (freestanding `<stddef.h>` / `<stdint.h>`),
//! - declares `__extension__ typedef __int128 bowfin_i128;`,
//! - uses canonical numeric C identifiers so Bowfin identifiers can never
//!   collide with C17 keywords or runtime symbols,
//! - performs field-by-field scalar record transfers and initializations so
//!   `gcc -O0` never synthesizes implicit `memcpy` or `memset` calls,
//! - invokes zero raw `libc` functions.
//!
//! Per TC-001 (`scripts/verify-rustc-164250.py`), all structs and enums in this
//! module are concrete types with zero generic bounds.

use std::fmt::{self, Write as _};

use crate::hir::{
    FieldId, FunctionId, LocalId, ParameterId, Place, RangeTypeId, RecordId, ReferentType,
};

use super::abi::{BOWFIN_ABI_V2_VERSION, TARGET_TRIPLE_X86_64_LINUX_GNU};
use super::emit_llvm::root_return_metadata;
use super::plan::{
    NativePlanV2, NumericCmpOp, PlanFunctionV2, PlanOpV2, PlanRangeDeclV2, PlanRecordDeclV2,
    PlanTerminatorV2, PlanTypeV2, TempId,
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
                "Stage N2A Restricted C17 emission failed in fn#{}: {}",
                fn_id.0, self.message
            ),
            None => write!(
                f,
                "Stage N2A Restricted C17 emission failed: {}",
                self.message
            ),
        }
    }
}

/// Format an `i64` as a strictly conforming C17 constant expression without
/// out-of-range negated signed integer literals on `i64::MIN`.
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
// grave accents / backticks (0x60) with underscores and breaking nested comment
// delimiters.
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

fn c_referent_ptr_type(referent: ReferentType) -> Result<String, &'static str> {
    match referent {
        ReferentType::Bool => Ok("uint8_t *".to_owned()),
        ReferentType::Range(_) => Ok("int64_t *".to_owned()),
        ReferentType::Record(rid) => Ok(format!("BowfinRec_{} *", rid.0)),
        ReferentType::Resource(_) => Err("Stage N2A excludes Resource referents"),
    }
}

fn c_storage_type(ty: PlanTypeV2) -> Result<String, &'static str> {
    match ty {
        PlanTypeV2::Bool => Ok("uint8_t".to_owned()),
        PlanTypeV2::IntLiteral | PlanTypeV2::Range(_) => Ok("int64_t".to_owned()),
        PlanTypeV2::Record(rid) => Ok(format!("BowfinRec_{}", rid.0)),
        PlanTypeV2::SharedRef(r) | PlanTypeV2::MutableRef(r) => c_referent_ptr_type(r),
    }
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
        ReferentType::Resource(_) => Err(CEmitErrorV2::new(
            fn_id,
            "Stage N2A excludes Resource referents",
        )),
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
        PlanTypeV2::SharedRef(_) | PlanTypeV2::MutableRef(_) => {
            let _ = writeln!(out, "{indent}{lhs_expr} = NULL;");
        }
        PlanTypeV2::Record(rid) => {
            let rec = find_record(plan, rid, Some(fn_id))?;
            for f_idx in 0..rec.fields.len() {
                let _ = writeln!(out, "{indent}{lhs_expr}.f_{f_idx} = INT64_C(0);");
            }
        }
    }
    Ok(())
}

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
    }
    Ok(())
}

/// Emit complete Restricted C17 (`-O0`) source for a sealed [`ValidatedNativePlanV2`].
pub(in crate::execution) fn emit_c17(
    validated: &ValidatedNativePlanV2<'_, '_>,
) -> Result<String, CEmitErrorV2> {
    let plan = validated.plan();
    if plan.abi_version != BOWFIN_ABI_V2_VERSION {
        return Err(CEmitErrorV2::new(None, "unsupported BowfinAbiV2 version"));
    }
    if plan.target_triple != TARGET_TRIPLE_X86_64_LINUX_GNU {
        return Err(CEmitErrorV2::new(None, "unsupported target triple"));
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

    let mut out = String::with_capacity(24_576);
    let _ = writeln!(
        out,
        "/* ==========================================================================\n \
         * Generated by Bowfin Stage N2A Restricted C17 Emitter (BED-038)\n \
         *\n \
         * ABI Version    : BowfinAbiV2 (v{})\n \
         * Target Triple  : {}\n \
         * Root Entry     : {} (FunctionId({}) -> {})\n \
         * Runtime Header : \"bowfin_rt_v2.h\" (ISO C17 freestanding <stddef.h>, <stdint.h>)\n \
         * Runtime Model  : Freestanding / zero-libc contract via bowfin_rt_v2_*;\n \
         *                  field-by-field scalar record transfers (zero implicit\n \
         *                  memcpy/memset under -O0); deterministic 128-bit trap\n \
         *                  witnesses and static rodata stop/call-site descriptors.\n \
         * ========================================================================== */\n",
        plan.abi_version,
        sanitize_c_comment(&plan.target_triple),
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
    let _ = writeln!(out, "#include \"bowfin_rt_v2.h\"\n");
    let _ = writeln!(out, "__extension__ typedef __int128 bowfin_i128;");
    let _ = writeln!(
        out,
        "__extension__ typedef unsigned __int128 bowfin_u128;\n"
    );
    let _ = writeln!(
        out,
        "_Static_assert(sizeof(bowfin_i128) == 16u, \"Stage N2A requires 128-bit integer support\");\n"
    );

    let _ = writeln!(
        out,
        "/* --------------------------------------------------------------------------\n \
         * Section 2: Nominal Record Struct Definitions\n \
         * -------------------------------------------------------------------------- */\n"
    );
    if plan.records.is_empty() {
        let _ = writeln!(
            out,
            "/* No nominal records in reachable module closure. */\n"
        );
    } else {
        for rec in &plan.records {
            if rec.fields.is_empty() {
                return Err(CEmitErrorV2::new(None, "empty record in Stage N2A plan"));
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

    emit_rodata_metadata_c(&mut out, plan, root_fn)?;
    Ok(out)
}

fn emit_rodata_metadata_c(
    out: &mut String,
    plan: &NativePlanV2,
    root_fn: &PlanFunctionV2,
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

    let _ = writeln!(
        out,
        "/* Module entry & rodata manifest consumed by bowfin_rt_v2 host adapter */"
    );
    let _ = writeln!(out, "const BowfinModuleMetaV2 bowfin_v2_module_meta = {{");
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
    let _ = writeln!(out, "    0u, /* reserved_meta_pad */");
    let _ = writeln!(out, "    bowfin_v2_root_thunk,");
    let _ = writeln!(out, "    {ranges_ptr},");
    let _ = writeln!(out, "    {records_ptr},");
    let _ = writeln!(out, "    {stop_sites_ptr},");
    let _ = writeln!(out, "    {call_sites_ptr},");
    let _ = writeln!(out, "    {functions_ptr}");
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
    if !func.temps.is_empty() || !func.short_circuit_slots.is_empty() {
        let _ = writeln!(
            out,
            "    /* ANF evaluation temporaries and short-circuit merge slots */"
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

    // Enforce BowfinAbiV2 three-pointer NULL / non-NULL contract.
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

    // Zero-initialize all slots field-by-field (zero implicit memset) and mark
    // used so valid Bowfin unused `let` bindings never trigger -Werror.
    if !func.parameters.is_empty()
        || !func.locals.is_empty()
        || !func.temps.is_empty()
        || !func.short_circuit_slots.is_empty()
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
        PlanOpV2::WriteLocal { local, is_init, .. } => {
            let (idx, _) = find_local_slot(func, *local)?;
            let verb = if *is_init { "Bind" } else { "Assign" };
            let _ = writeln!(
                out,
                "    /* {verb} local {} (local_{idx}) */",
                sanitize_c_comment(&func.locals[idx].name)
            );
        }
        _ => {}
    }
    Ok(())
}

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
        "        if (v128 < (bowfin_i128){min_lit} || v128 > (bowfin_i128){max_lit}) {{"
    );
    let _ = writeln!(out, "            bowfin_u128 bits = (bowfin_u128)v128;");
    let _ = writeln!(out, "            uint64_t lo = (uint64_t)bits;");
    let _ = writeln!(
        out,
        "            int64_t hi = (int64_t)(uint64_t)(bits >> 64);"
    );
    let _ = writeln!(
        out,
        "            return bowfin_rt_v2_trap_range(ctx, UINT32_C({site_id}), lo, hi);"
    );
    let _ = writeln!(out, "        }}");
    let _ = writeln!(out, "        tmp_{} = (int64_t)v128;", dst.0);
    let _ = writeln!(out, "    }}");
    Ok(())
}

fn emit_op_c(
    out: &mut String,
    plan: &NativePlanV2,
    func: &PlanFunctionV2,
    op: &PlanOpV2,
) -> Result<(), CEmitErrorV2> {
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
            let expr = format!("(bowfin_i128){}", c_i64_literal(*value));
            emit_checked_i128_range_store_c(out, plan, func.id, &expr, *range, site.0, *dst)?;
        }
        PlanOpV2::ReadPlace { dst, place } => {
            let (var, ty, place_label) = resolve_place_var(func, *place)?;
            if matches!(ty, PlanTypeV2::Record(_)) {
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
        PlanOpV2::BorrowPlace {
            dst, kind, place, ..
        } => {
            let (var, _, place_label) = resolve_place_var(func, *place)?;
            let borrow_kw = match kind {
                crate::hir::BorrowKind::Shared => "&",
                crate::hir::BorrowKind::Mutable => "&mut ",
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
                    "non-scalar DerefRead in Stage N2A plan",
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
            // Widen both signed 64-bit operands to 128-bit integers before adding
            // so C17 signed overflow is impossible and trap witnesses are exact.
            let expr = format!(
                "((bowfin_i128)tmp_{} + (bowfin_i128)tmp_{})",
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
                "((bowfin_i128)tmp_{} - (bowfin_i128)tmp_{})",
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
        PlanOpV2::CallValue {
            dst,
            callee,
            args,
            call_site,
        } => {
            emit_call_c(out, plan, func, *callee, args, call_site.0, Some(*dst))?;
        }
        PlanOpV2::CallVoid {
            callee,
            args,
            call_site,
        } => {
            emit_call_c(out, plan, func, *callee, args, call_site.0, None)?;
        }
        PlanOpV2::WriteLocal { local, src, .. } => {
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
                    "non-scalar DerefWrite in Stage N2A plan",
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
    }
    Ok(())
}

fn emit_call_c(
    out: &mut String,
    plan: &NativePlanV2,
    func: &PlanFunctionV2,
    callee: FunctionId,
    args: &[TempId],
    call_site_id: u32,
    dst: Option<TempId>,
) -> Result<(), CEmitErrorV2> {
    let callee_fn = find_function(plan, callee, Some(func.id))?;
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
        PlanTerminatorV2::ReturnValue { value } => {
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
            let _ = writeln!(out, "    return BOWFIN_STATUS_OK;");
        }
        PlanTerminatorV2::ReturnVoid => {
            let _ = writeln!(out, "    return BOWFIN_STATUS_OK;");
        }
    }
    Ok(())
}
