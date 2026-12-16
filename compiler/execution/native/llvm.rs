//! Direct LLVM backend: fixed target-side carrier declarations.
//!
//! This is only the IR declaration prefix. Semantic instructions, event/cut
//! emission, entry points, and independent target-layout checks must still be
//! generated from a validated NativePlanV1 before any product is usable.

pub(super) const ABI_DECLARATIONS: &str = r#"target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
target triple = "x86_64-pc-linux-gnu"

%N1HeaderV1 = type { [8 x i8], i32, i32, i32, i32, i32, i32, i32, i32, i32, i32, i64, i64, i64, i64, i32, i32, i32, i32, i32, i32, i32, i32, i32, i32, i64, i64, i64, i32, i32, i64 }
%N1InputV1 = type { [8 x i8], i32, i32, i32, i32, i32, i32, i64, i64, i32, i32, i64 }
%N1AssociationV1 = type { [32 x i8], [32 x i8], [32 x i8], [32 x i8], [0 x i64] }
%N1SlotV1 = type { i32, i32, i16, i16, i16, i16, i32, i32, i32, i32, i64, i64 }
%N1EventV1 = type { i64, i32, i32, i32, i32, i32, i32, i64, i64 }
%N1CarrierV1 = type { %N1HeaderV1, %N1InputV1, %N1AssociationV1, [16 x %N1SlotV1], [16384 x %N1EventV1] }
; Private call bookkeeping only; no values, plan cursor or evidence authority.
%N1CallState = type { i32, i32, i32, i32, i64, i64, i64, i64, i64, i64, i64, i32, i32, i32, i32, i32, i32, i32 }
"#;

/// Generate the independent LLVM target-layout predicates inline in the
/// entry. A false result reaches the bounded malformed no-work rejection;
/// no extra runtime helper or library call is introduced.
pub(super) fn layout_check_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
) -> Result<String, &'static str> {
    use std::fmt::Write;
    if validated.plan().association.as_ref().map(|a| a.backend)
        != Some(super::plan::Backend::DirectLlvm)
    {
        return Err("wrong backend association");
    }
    const TYPES: &[(&str, u64, &[u64])] = &[
        (
            "N1HeaderV1",
            160,
            &[
                0, 8, 12, 16, 20, 24, 28, 32, 36, 40, 44, 48, 56, 64, 72, 80, 84, 88, 92, 96, 100,
                104, 108, 112, 116, 120, 128, 136, 144, 148, 152,
            ],
        ),
        (
            "N1InputV1",
            64,
            &[0, 8, 12, 16, 20, 24, 28, 32, 40, 48, 52, 56],
        ),
        ("N1AssociationV1", 128, &[0, 32, 64, 96]),
        (
            "N1SlotV1",
            48,
            &[0, 4, 8, 10, 12, 14, 16, 20, 24, 28, 32, 40],
        ),
        ("N1EventV1", 48, &[0, 8, 12, 16, 20, 24, 28, 32, 40]),
        ("N1CarrierV1", 787552, &[0, 160, 224, 352, 1120]),
    ];
    let mut out = String::new();
    let mut index = 0usize;
    for (name, size, fields) in TYPES {
        writeln!(out, "  %n1_layout_{index} = icmp eq i64 ptrtoint (ptr getelementptr (%{name}, ptr null, i32 1) to i64), {size}").map_err(|_| "layout formatting")?;
        index += 1;
        writeln!(out, "  %n1_layout_{index} = icmp eq i64 ptrtoint (ptr getelementptr ({{ i8, %{name} }}, ptr null, i32 0, i32 1) to i64), 8").map_err(|_| "layout formatting")?;
        index += 1;
        for (field, offset) in fields.iter().enumerate() {
            writeln!(out, "  %n1_layout_{index} = icmp eq i64 ptrtoint (ptr getelementptr (%{name}, ptr null, i32 0, i32 {field}) to i64), {offset}").map_err(|_| "layout formatting")?;
            index += 1;
        }
    }
    // Every predicate is part of the final conjunction; none can be omitted.
    for n in 1..index {
        let previous = if n == 1 {
            "%n1_layout_0".to_owned()
        } else {
            format!("%n1_layout_all_{}", n - 1)
        };
        writeln!(
            out,
            "  %n1_layout_all_{n} = and i1 {previous}, %n1_layout_{n}"
        )
        .map_err(|_| "layout formatting")?;
    }
    writeln!(
        out,
        "  br i1 %n1_layout_all_{}, label %n1_layout_accepted, label %n1_layout_reject",
        index - 1
    )
    .map_err(|_| "layout formatting")?;
    Ok(out)
}

/// Generate only the required zero-nonce no-work admission branch. All other
/// input and association checks must run before any generated semantic work.
pub(super) fn zero_nonce_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
) -> Result<String, &'static str> {
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(super::plan::Backend::DirectLlvm) {
        return Err("wrong backend association");
    }
    Ok(
        r#"  %n1_nonce_ptr = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 1, i32 11
  %n1_nonce = load i64, ptr %n1_nonce_ptr, align 8
  %n1_nonce_zero = icmp eq i64 %n1_nonce, 0
  br i1 %n1_nonce_zero, label %n1_zero_nonce, label %n1_nonce_ok
n1_zero_nonce:
  %n1_h_magic = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 0, i32 0
  store i64 3553978132804294466, ptr %n1_h_magic, align 8
  %n1_h_version = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 0, i32 1
  store i32 1, ptr %n1_h_version, align 4
  %n1_h_bytes = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 0, i32 2
  store i32 160, ptr %n1_h_bytes, align 4
  %n1_h_total = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 0, i32 3
  store i32 787552, ptr %n1_h_total, align 4
  %n1_h_root = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 0, i32 7
  store i32 -1, ptr %n1_h_root, align 4
  %n1_h_function = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 0, i32 8
  store i32 -1, ptr %n1_h_function, align 4
  %n1_h_block = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 0, i32 9
  store i32 -1, ptr %n1_h_block, align 4
  %n1_h_flags = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 0, i32 6
  store i32 1, ptr %n1_h_flags, align 4
  %n1_h_reason = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 0, i32 24
  store i32 1, ptr %n1_h_reason, align 4
  %n1_h_evidence = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 0, i32 5
  store i32 5, ptr %n1_h_evidence, align 4
  ret void
n1_nonce_ok:
"#
        .to_owned(),
    )
}

/// Input-only generated admission. The caller must additionally validate the
/// exact association digests and plan/product binding before entering work.
pub(super) fn input_admission_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
) -> Result<String, &'static str> {
    use std::fmt::Write;
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(super::plan::Backend::DirectLlvm) {
        return Err("wrong backend association");
    }
    let root = u32::try_from(plan.root.0).map_err(|_| "root identity overflow")?;
    let mut out = String::new();
    for (name, index, ty) in [
        ("magic", 0, "i64"),
        ("version", 1, "i32"),
        ("bytes", 2, "i32"),
        ("root", 3, "i32"),
        ("slots", 4, "i32"),
        ("events", 5, "i32"),
        ("reserved", 6, "i32"),
        ("fuel", 7, "i64"),
        ("storage", 8, "i64"),
        ("call", 9, "i32"),
        ("expression", 10, "i32"),
        ("nonce", 11, "i64"),
    ] {
        writeln!(out, "  %n1_in_{name}_ptr = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 1, i32 {index}\n  %n1_in_{name} = load {ty}, ptr %n1_in_{name}_ptr, align {}", if ty == "i64" { 8 } else { 4 }).map_err(|_| "input formatting")?;
    }
    write!(
        out,
        r#"  %n1_in_nonce_bad = icmp eq i64 %n1_in_nonce, 0
  %n1_in_magic_bad = icmp ne i64 %n1_in_magic, 3553426182262118210
  %n1_in_version_bad = icmp ne i32 %n1_in_version, 1
  %n1_in_bytes_bad = icmp ne i32 %n1_in_bytes, 64
  %n1_in_size_bad = or i1 %n1_in_version_bad, %n1_in_bytes_bad
  %n1_in_reserved_bad = icmp ne i32 %n1_in_reserved, 0
  %n1_in_root_bad = icmp ne i32 %n1_in_root, {root}
  %n1_in_slots_bad = icmp ne i32 %n1_in_slots, 16
  %n1_in_events_zero = icmp eq i32 %n1_in_events, 0
  %n1_in_events_big = icmp ugt i32 %n1_in_events, 16384
  %n1_in_fuel_bad = icmp eq i64 %n1_in_fuel, 0
  %n1_in_storage_bad = icmp eq i64 %n1_in_storage, 0
  %n1_in_call_bad = icmp eq i32 %n1_in_call, 0
  %n1_in_expression_bad = icmp eq i32 %n1_in_expression, 0
  %n1_in_b0 = or i1 %n1_in_root_bad, %n1_in_slots_bad
  %n1_in_b1 = or i1 %n1_in_events_zero, %n1_in_events_big
  %n1_in_b2 = or i1 %n1_in_fuel_bad, %n1_in_storage_bad
  %n1_in_b3 = or i1 %n1_in_call_bad, %n1_in_expression_bad
  %n1_in_b4 = or i1 %n1_in_b0, %n1_in_b1
  %n1_in_b5 = or i1 %n1_in_b2, %n1_in_b3
  %n1_in_budget_bad = or i1 %n1_in_b4, %n1_in_b5
  %n1_in_reason5 = select i1 %n1_in_budget_bad, i32 5, i32 0
  %n1_in_reason4 = select i1 %n1_in_reserved_bad, i32 4, i32 %n1_in_reason5
  %n1_in_reason3 = select i1 %n1_in_size_bad, i32 3, i32 %n1_in_reason4
  %n1_in_reason2 = select i1 %n1_in_magic_bad, i32 2, i32 %n1_in_reason3
  %n1_in_reason = select i1 %n1_in_nonce_bad, i32 1, i32 %n1_in_reason2
  %n1_in_rejected = icmp ne i32 %n1_in_reason, 0
  br i1 %n1_in_rejected, label %n1_in_reject, label %n1_in_accepted
n1_in_reject:
"#
    )
    .map_err(|_| "input formatting")?;
    for (name, index, ty, value) in [
        ("magic", 0, "i64", "3553978132804294466"),
        ("version", 1, "i32", "1"),
        ("bytes", 2, "i32", "160"),
        ("total", 3, "i32", "787552"),
        ("root", 7, "i32", "-1"),
        ("function", 8, "i32", "-1"),
        ("block", 9, "i32", "-1"),
        ("flags", 6, "i32", "1"),
        ("reason", 24, "i32", "%n1_in_reason"),
        ("evidence", 5, "i32", "5"),
    ] {
        writeln!(out, "  %n1_in_header_{name} = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 0, i32 {index}\n  store {ty} {value}, ptr %n1_in_header_{name}, align {}", if ty == "i64" { 8 } else { 4 }).map_err(|_| "input formatting")?;
    }
    out.push_str("  ret void\nn1_in_accepted:\n");
    Ok(out)
}

/// Emit fixed association byte checks for this sealed plan's planned product.
/// Authentication of generated source, object, and executable remains a
/// separate coordinator gate. The generated IR performs no plan lookup,
/// digest helper call, or runtime reconstruction of the product record.
pub(super) fn association_admission_fragment<'p, 'a>(
    validated: &super::plan::ValidatedPlan<'p, 'a>,
    product: &super::plan::PlannedProduct<'p, 'a>,
) -> Result<String, &'static str> {
    use std::fmt::Write;
    if validated.plan().association.as_ref().map(|a| a.backend)
        != Some(super::plan::Backend::DirectLlvm)
    {
        return Err("wrong backend association");
    }
    let (_, association) = product
        .for_plan(validated)
        .map_err(|_| "plan/product mismatch")?;
    let mut out = String::new();
    let mut count = 0usize;
    for (field, bytes) in [
        association.fixture,
        association.plan,
        association.product,
        association.contract,
    ]
    .iter()
    .enumerate()
    {
        for (index, value) in bytes.iter().enumerate() {
            writeln!(out, "  %n1_assoc_ptr{count} = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 2, i32 {field}, i32 {index}\n\
                           %n1_assoc_byte{count} = load i8, ptr %n1_assoc_ptr{count}, align 1\n\
                           %n1_assoc_bad{count} = icmp ne i8 %n1_assoc_byte{count}, {value}")
                .map_err(|_| "association formatting")?;
            let previous = if count == 0 {
                "false".to_owned()
            } else {
                format!("%n1_assoc_any{}", count - 1)
            };
            writeln!(
                out,
                "  %n1_assoc_any{count} = or i1 {previous}, %n1_assoc_bad{count}"
            )
            .map_err(|_| "association formatting")?;
            count += 1;
        }
    }
    if count != 128 {
        return Err("association length");
    }
    out.push_str("  br i1 %n1_assoc_any127, label %n1_assoc_reject, label %n1_assoc_accepted\nn1_assoc_reject:\n");
    for (name, index, ty, value) in [
        ("magic", 0, "i64", "3553978132804294466"),
        ("version", 1, "i32", "1"),
        ("bytes", 2, "i32", "160"),
        ("total", 3, "i32", "787552"),
        ("root", 7, "i32", "-1"),
        ("function", 8, "i32", "-1"),
        ("block", 9, "i32", "-1"),
        ("flags", 6, "i32", "1"),
        ("reason", 24, "i32", "6"),
        ("evidence", 5, "i32", "5"),
    ] {
        let align = if ty == "i64" { 8 } else { 4 };
        writeln!(out, "  %n1_assoc_header_{name} = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 0, i32 {index}\n  store {ty} {value}, ptr %n1_assoc_header_{name}, align {align}")
            .map_err(|_| "association formatting")?;
    }
    out.push_str("  ret void\nn1_assoc_accepted:\n");
    Ok(out)
}

/// Inline publication after all generated input and association checks.
/// The initial carrier is coordinator-zeroed. The accepted nonce precedes the
/// final RUNNING store; this fragment performs no admission or semantic work.
pub(super) fn running_header_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
) -> Result<String, &'static str> {
    use std::fmt::Write;
    if validated.plan().association.as_ref().map(|a| a.backend)
        != Some(super::plan::Backend::DirectLlvm)
    {
        return Err("wrong backend association");
    }
    let mut out = String::new();
    for (name, index, ty, value) in [
        ("magic", 0, "i64", "3553978132804294466"),
        ("version", 1, "i32", "1"),
        ("bytes", 2, "i32", "160"),
        ("total", 3, "i32", "787552"),
        ("terminal_function", 8, "i32", "-1"),
        ("terminal_block", 9, "i32", "-1"),
        ("slot_capacity", 20, "i32", "16"),
        ("schedule", 30, "i64", "1"),
    ] {
        writeln!(out, "  %n1_run_{name}_ptr = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 0, i32 {index}\n  store {ty} {value}, ptr %n1_run_{name}_ptr, align {}", if ty == "i64" { 8 } else { 4 }).map_err(|_| "header formatting")?;
    }
    for (name, input_index, header_index, ty) in [
        ("root", 3, 7, "i32"),
        ("fuel", 7, 11, "i64"),
        ("storage", 8, 13, "i64"),
        ("call", 9, 15, "i32"),
        ("expression", 10, 17, "i32"),
        ("event_capacity", 5, 22, "i32"),
        ("nonce", 11, 27, "i64"),
    ] {
        let align = if ty == "i64" { 8 } else { 4 };
        writeln!(out, "  %n1_run_{name}_input = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 1, i32 {input_index}\n  %n1_run_{name}_value = load {ty}, ptr %n1_run_{name}_input, align {align}\n  %n1_run_{name}_header = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 0, i32 {header_index}\n  store {ty} %n1_run_{name}_value, ptr %n1_run_{name}_header, align {align}").map_err(|_| "header formatting")?;
    }
    out.push_str("  %n1_run_primary_ptr = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 0, i32 4\n  store i32 1, ptr %n1_run_primary_ptr, align 4\n");
    Ok(out)
}

/// The selected terminal edge supplies a fixed primary. The surrounding
/// lowering must first handle the exact event/census/location obligations.
pub(super) fn terminal_primary_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    site: usize,
    primary: u32,
) -> Result<String, &'static str> {
    if validated.plan().association.as_ref().map(|a| a.backend)
        != Some(super::plan::Backend::DirectLlvm)
        || !(2..=7).contains(&primary)
    {
        return Err("invalid terminal primary");
    }
    Ok(format!("  %n1_primary_{site} = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 0, i32 4\n  store i32 {primary}, ptr %n1_primary_{site}, align 4\n"))
}

/// Seal observation status after every semantic, terminal and event write.
pub(super) fn evidence_seal_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    site: usize,
) -> Result<String, &'static str> {
    if validated.plan().association.as_ref().map(|a| a.backend)
        != Some(super::plan::Backend::DirectLlvm)
    {
        return Err("wrong backend association");
    }
    Ok(format!("  %n1_seal_dropped_ptr_{site} = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 0, i32 23\n\
      %n1_seal_dropped_{site} = load i32, ptr %n1_seal_dropped_ptr_{site}, align 4\n\
      %n1_seal_exhausted_{site} = icmp ne i32 %n1_seal_dropped_{site}, 0\n\
      %n1_seal_tag_{site} = select i1 %n1_seal_exhausted_{site}, i32 4, i32 1\n\
      %n1_seal_evidence_ptr_{site} = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 0, i32 5\n\
      store i32 %n1_seal_tag_{site}, ptr %n1_seal_evidence_ptr_{site}, align 4\n  ret void\n"))
}

/// Emit only an approved expression's directly representable scalar
/// computation. The enclosing lowering must supply the validated ordered
/// events, storage and depth cuts, slot changes, and control-flow edges.
pub(super) fn scalar_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    ordinal: usize,
) -> Result<String, &'static str> {
    use crate::hir::{BinaryOp, ExprKind, ExprType};
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(super::plan::Backend::DirectLlvm) {
        return Err("wrong backend association");
    }
    let operation = plan.operations.get(ordinal).ok_or("missing operation")?;
    operation
        .facts
        .as_ref()
        .ok_or("missing validated operation facts")?;
    let expr = operation.expression.as_ref().ok_or("not an expression")?;
    let id = u32::try_from(ordinal).map_err(|_| "operation identity overflow")?;
    match &expr.kind {
        ExprKind::BoolLiteral(value) if operation.children.is_empty() => Ok(format!(
            "  %n1_v{id} = or i1 false, {}\n",
            if *value { "true" } else { "false" }
        )),
        ExprKind::IntegerLiteral(value) | ExprKind::FormedRangeLiteral(value)
            if operation.children.is_empty() =>
        {
            Ok(format!("  %n1_v{id} = add i64 0, {value}\n"))
        }
        ExprKind::Binary { op, .. } if operation.children.len() == 2 => {
            let left =
                u32::try_from(operation.children[0]).map_err(|_| "child identity overflow")?;
            let right =
                u32::try_from(operation.children[1]).map_err(|_| "child identity overflow")?;
            let left_expr = plan
                .operations
                .get(operation.children[0])
                .and_then(|child| child.expression.as_ref())
                .ok_or("missing left expression")?;
            let right_expr = plan
                .operations
                .get(operation.children[1])
                .and_then(|child| child.expression.as_ref())
                .ok_or("missing right expression")?;
            let numeric = |ty| matches!(ty, ExprType::Range(_) | ExprType::IntegerLiteral);
            match op {
                BinaryOp::Subtract => {
                    if !numeric(left_expr.ty) || !numeric(right_expr.ty) {
                        return Err("unsupported subtraction operands");
                    }
                    let ExprType::Range(range) = expr.ty else {
                        return Err("subtraction lacks nominal range");
                    };
                    let bounds = plan.executable.program.range(range);
                    checked_sub_fragment(id, left, right, bounds.min, bounds.max)
                }
                BinaryOp::LessEqual if numeric(left_expr.ty) && numeric(right_expr.ty) => {
                    Ok(numeric_compare_fragment(id, left, right, "sle"))
                }
                BinaryOp::Equal if numeric(left_expr.ty) && numeric(right_expr.ty) => {
                    Ok(numeric_compare_fragment(id, left, right, "eq"))
                }
                BinaryOp::Equal
                    if left_expr.ty == ExprType::Bool && right_expr.ty == ExprType::Bool =>
                {
                    Ok(format!(
                        "  %n1_v{id} = icmp eq i1 %n1_v{left}, %n1_v{right}\n"
                    ))
                }
                _ => Err("scalar control flow requires structured lowering"),
            }
        }
        _ => Err("expression requires structured lowering"),
    }
}

/// Publish a directly evaluated literal after its independently selected
/// storage cut. Slot reservation and its SLOT_WRITE observation remain the
/// caller's responsibility; no semantic state is reconstructed here.
pub(super) fn literal_publication_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    ordinal: usize,
    slot_index: usize,
) -> Result<String, &'static str> {
    use super::plan::{SlotRole, SlotValueKind};
    use crate::hir::{ExprKind, ExprType};
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(super::plan::Backend::DirectLlvm) {
        return Err("wrong backend association");
    }
    let op = plan.operations.get(ordinal).ok_or("missing operation")?;
    let expr = op.expression.as_ref().ok_or("not an expression")?;
    let slot = op
        .facts
        .as_ref()
        .and_then(|f| f.slots.get(slot_index))
        .ok_or("missing slot site")?;
    let subject = u32::try_from(ordinal).map_err(|_| "operation identity overflow")?;
    if slot.operation != ordinal
        || slot.subject != subject
        || slot.owner_function != op.function
        || slot.color >= 16
    {
        return Err("literal slot identity mismatch");
    }
    let value = match (&expr.kind, expr.ty) {
        (ExprKind::IntegerLiteral(_), ExprType::IntegerLiteral)
            if slot.role == SlotRole::Expression
                && slot.value_kind == SlotValueKind::Range
                && slot.nominal_type == 0xffff_fffd =>
        {
            format!("i64 %n1_v{ordinal}")
        }
        (ExprKind::FormedRangeLiteral(_), ExprType::Range(range))
            if matches!(slot.role, SlotRole::Expression | SlotRole::CallArgument)
                && slot.value_kind == SlotValueKind::Range
                && range.0 < 3
                && u32::try_from(range.0).ok() == Some(slot.nominal_type) =>
        {
            format!("i64 %n1_v{ordinal}")
        }
        (ExprKind::BoolLiteral(_), ExprType::Bool)
            if matches!(slot.role, SlotRole::Expression | SlotRole::ControlValue)
                && slot.value_kind == SlotValueKind::Bool
                && slot.nominal_type == 0xffff_fffe =>
        {
            format!("i64 %n1_lit_wide{ordinal}_{slot_index}")
        }
        _ => return Err("literal kind or nominal mismatch"),
    };
    let bool_cast = if matches!(&expr.kind, ExprKind::BoolLiteral(_)) {
        format!("  %n1_lit_wide{ordinal}_{slot_index} = zext i1 %n1_v{ordinal} to i64\n")
    } else {
        String::new()
    };
    Ok(format!("{bool_cast}  %n1_lit_lo{ordinal}_{slot_index} = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 3, i32 {slot}, i32 10\n\
      store {value}, ptr %n1_lit_lo{ordinal}_{slot_index}, align 8\n\
      %n1_lit_hi{ordinal}_{slot_index} = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 3, i32 {slot}, i32 11\n\
      store i64 0, ptr %n1_lit_hi{ordinal}_{slot_index}, align 8\n\
      %n1_lit_mask{ordinal}_{slot_index} = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 3, i32 {slot}, i32 5\n\
      store i16 0, ptr %n1_lit_mask{ordinal}_{slot_index}, align 2\n\
      %n1_lit_state{ordinal}_{slot_index} = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 3, i32 {slot}, i32 3\n\
      store i16 3, ptr %n1_lit_state{ordinal}_{slot_index}, align 2\n", slot = slot.color))
}

/// Reserve the authoritative slot chosen by the sealed liveness table.
/// `%n1_slot{site}_activation` and `%n1_slot{site}_generation` are the actual
/// generated i32 occurrence values. The caller emits the successful cut and
/// corresponding reserve event; this primitive performs no runtime lookup.
pub(super) fn slot_reserve_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    ordinal: usize,
    slot_index: usize,
    site: u32,
) -> Result<String, &'static str> {
    use super::plan::{Backend, SlotRole, SlotValueKind};
    use std::fmt::Write;
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(Backend::DirectLlvm) {
        return Err("wrong backend association");
    }
    let op = plan.operations.get(ordinal).ok_or("missing operation")?;
    let slot = op
        .facts
        .as_ref()
        .and_then(|facts| facts.slots.get(slot_index))
        .ok_or("missing slot site")?;
    if slot.operation != ordinal || slot.owner_function != op.function || slot.color >= 16 {
        return Err("slot reservation identity mismatch");
    }
    let owner = u32::try_from(slot.owner_function.0).map_err(|_| "owner overflow")?;
    let role = match slot.role {
        SlotRole::Parameter => 1u16,
        SlotRole::Local => 2,
        SlotRole::Expression => 3,
        SlotRole::RecordBuild => 4,
        SlotRole::CallArgument => 5,
        SlotRole::CallResult => 6,
        SlotRole::ReturnDelivery => 7,
        SlotRole::TrapOperand => 8,
        SlotRole::ControlValue => 9,
    };
    let kind = match slot.value_kind {
        SlotValueKind::Bool => 1u16,
        SlotValueKind::Range => 2,
        SlotValueKind::State => 3,
        SlotValueKind::WideSigned => 4,
    };
    let mut out = format!("  %n1_slot{site}_ptr = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 3, i32 {}\n", slot.color);
    let fields = [
        (0, "i32", owner.to_string(), 4),
        (1, "i32", slot.subject.to_string(), 4),
        (2, "i16", role.to_string(), 2),
        (3, "i16", "1".to_owned(), 2),
        (4, "i16", kind.to_string(), 2),
        (5, "i16", "0".to_owned(), 2),
        (6, "i32", slot.nominal_type.to_string(), 4),
        (7, "i32", format!("%n1_slot{site}_activation"), 4),
        (8, "i32", format!("%n1_slot{site}_generation"), 4),
        (9, "i32", "0".to_owned(), 4),
        (10, "i64", "0".to_owned(), 8),
        (11, "i64", "0".to_owned(), 8),
    ];
    for (index, ty, value, align) in fields {
        writeln!(out, "  %n1_slot{site}_field{index} = getelementptr %N1SlotV1, ptr %n1_slot{site}_ptr, i32 0, i32 {index}\n  store {ty} {value}, ptr %n1_slot{site}_field{index}, align {align}")
            .map_err(|_| "slot formatting")?;
    }
    let prefix = u32::from(slot.color) + 1;
    writeln!(out, "  %n1_slot{site}_used_ptr = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 0, i32 19\n\
                   %n1_slot{site}_used = load i32, ptr %n1_slot{site}_used_ptr, align 4\n\
                   %n1_slot{site}_grow = icmp ult i32 %n1_slot{site}_used, {prefix}\n\
                   %n1_slot{site}_prefix = select i1 %n1_slot{site}_grow, i32 {prefix}, i32 %n1_slot{site}_used\n\
                   store i32 %n1_slot{site}_prefix, ptr %n1_slot{site}_used_ptr, align 4")
        .map_err(|_| "slot formatting")?;
    Ok(out)
}

/// Reserve a row and emit metadata read from that actual row. A successful
/// planned storage cut must have already occurred in generated control flow.
pub(super) fn slot_reserve_with_event_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    event_operation: usize,
    template_index: usize,
    slot_operation: usize,
    slot_index: usize,
    site: u32,
) -> Result<String, &'static str> {
    use super::plan::{EventKind, SlotAction};
    let plan = validated.plan();
    let mut out = slot_reserve_fragment(validated, slot_operation, slot_index, site)?;
    let step = plan
        .operations
        .get(event_operation)
        .and_then(|op| op.facts.as_ref())
        .and_then(|facts| facts.template.get(template_index))
        .ok_or("missing reserve template")?;
    let slot = plan
        .operations
        .get(slot_operation)
        .and_then(|op| op.facts.as_ref())
        .and_then(|facts| facts.slots.get(slot_index))
        .ok_or("missing reserve slot")?;
    if step.kind != EventKind::SlotWrite
        || step.slot_action != Some(SlotAction::Reserve)
        || !matches!((step.source_slot, step.destination_slot),
            (Some(color), None) | (None, Some(color)) if color == slot.color)
    {
        return Err("reserve event identity mismatch");
    }
    let subject = u32::from(slot.color) | (1 << 16);
    out.push_str(&format!("  %n1_ev{site}_activation = load i32, ptr %n1_slot{site}_field7, align 4\n\
                           %n1_ev{site}_subject = or i32 0, {subject}\n\
                           %n1_ev{site}_gen = load i32, ptr %n1_slot{site}_field8, align 4\n\
                           %n1_ev{site}_role = load i16, ptr %n1_slot{site}_field2, align 2\n\
                           %n1_ev{site}_state = load i16, ptr %n1_slot{site}_field3, align 2\n\
                           %n1_ev{site}_slot_subject = load i32, ptr %n1_slot{site}_field1, align 4\n\
                           %n1_ev{site}_nominal = load i32, ptr %n1_slot{site}_field6, align 4\n\
                           %n1_ev{site}_gen64 = zext i32 %n1_ev{site}_gen to i64\n\
                           %n1_ev{site}_role64 = zext i16 %n1_ev{site}_role to i64\n\
                           %n1_ev{site}_state64 = zext i16 %n1_ev{site}_state to i64\n\
                           %n1_ev{site}_role_hi = shl i64 %n1_ev{site}_role64, 32\n\
                           %n1_ev{site}_state_hi = shl i64 %n1_ev{site}_state64, 48\n\
                           %n1_ev{site}_gen_role = or i64 %n1_ev{site}_gen64, %n1_ev{site}_role_hi\n\
                           %n1_ev{site}_payload0 = or i64 %n1_ev{site}_gen_role, %n1_ev{site}_state_hi\n\
                           %n1_ev{site}_subject64 = zext i32 %n1_ev{site}_slot_subject to i64\n\
                           %n1_ev{site}_nominal64 = zext i32 %n1_ev{site}_nominal to i64\n\
                           %n1_ev{site}_nominal_hi = shl i64 %n1_ev{site}_nominal64, 32\n\
                           %n1_ev{site}_payload1 = or i64 %n1_ev{site}_subject64, %n1_ev{site}_nominal_hi\n"));
    out.push_str(&planned_event_fragment(
        validated,
        event_operation,
        template_index,
        site,
    )?);
    Ok(out)
}

/// Emit the actual committed PARTIAL/AVAILABLE slot value, after generated
/// code has performed the write and the plan-selected mask transition.
pub(super) fn slot_value_event_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    operation: usize,
    template_index: usize,
    site: u32,
) -> Result<String, &'static str> {
    use super::plan::{Backend, EventKind, SlotAction};
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(Backend::DirectLlvm) {
        return Err("wrong backend association");
    }
    let step = plan
        .operations
        .get(operation)
        .and_then(|op| op.facts.as_ref())
        .and_then(|facts| facts.template.get(template_index))
        .ok_or("missing value template")?;
    if step.kind != EventKind::SlotWrite {
        return Err("not a slot write");
    }
    let action = match step.slot_action {
        Some(SlotAction::Partial) => 2u32,
        Some(SlotAction::Available) => 3u32,
        _ => return Err("not a value publication"),
    };
    let color = match (step.source_slot, step.destination_slot) {
        (Some(color), None) | (None, Some(color)) if color < 16 => color,
        _ => return Err("invalid value slot"),
    };
    let subject = u32::from(color) | (action << 16);
    let mut out = format!("  %n1_ev{site}_value_slot = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 3, i32 {color}\n\
                           %n1_ev{site}_value_act_ptr = getelementptr %N1SlotV1, ptr %n1_ev{site}_value_slot, i32 0, i32 7\n\
                           %n1_ev{site}_activation = load i32, ptr %n1_ev{site}_value_act_ptr, align 4\n\
                           %n1_ev{site}_subject = or i32 0, {subject}\n\
                           %n1_ev{site}_value_lo_ptr = getelementptr %N1SlotV1, ptr %n1_ev{site}_value_slot, i32 0, i32 10\n\
                           %n1_ev{site}_value_hi_ptr = getelementptr %N1SlotV1, ptr %n1_ev{site}_value_slot, i32 0, i32 11\n\
                           %n1_ev{site}_payload0 = load i64, ptr %n1_ev{site}_value_lo_ptr, align 8\n\
                           %n1_ev{site}_payload1 = load i64, ptr %n1_ev{site}_value_hi_ptr, align 8\n");
    out.push_str(&planned_event_fragment(
        validated,
        operation,
        template_index,
        site,
    )?);
    Ok(out)
}

/// Perform the selected assignment as one source-bound operation.  This is
/// intentionally private and unwired: an owning assembler must bind the two
/// generation variables to these exact semantic reservation sites on the
/// validated control-flow path before this fragment can be used in a product.
/// The source remains live until after the committed destination observation.
fn assignment_pair_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    source_site: u32,
    destination_site: u32,
    write_site: u32,
    vacancy_site: u32,
) -> Result<String, &'static str> {
    use std::fmt::Write;
    if validated.plan().association.as_ref().map(|a| a.backend)
        != Some(super::plan::Backend::DirectLlvm)
        || source_site == destination_site
        || write_site == vacancy_site
    {
        return Err("invalid assignment backend or sites");
    }
    let p = super::c::assignment_pair_selection(validated)?;
    let range = validated
        .plan()
        .executable
        .program
        .ranges
        .get(0)
        .ok_or("missing assignment range")?;
    if range.min > range.max {
        return Err("invalid assignment range");
    }
    let source = p.source;
    let destination = p.destination;
    let tag = write_site;
    let mut out = format!("  %n1_asgn{tag}_s = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 3, i32 {source}\n\
        %n1_asgn{tag}_d = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 3, i32 {destination}\n");
    // Exact site identities are selected from the locally validated MIR and
    // template; generation and activation are this invocation's own values.
    let checks: Vec<(&str, u8, &str, String)> = vec![
        ("so", 0, "i32", p.owner.to_string()),
        ("ss", 1, "i32", p.source_subject.to_string()),
        ("sr", 2, "i16", "3".into()),
        ("st", 3, "i16", "3".into()),
        ("sk", 4, "i16", "2".into()),
        ("sm", 5, "i16", "0".into()),
        ("sn", 6, "i32", "0".into()),
        ("sa", 7, "i32", "%n1_root_activation".into()),
        ("sg", 8, "i32", format!("%n1_slot{source_site}_generation")),
        ("sz", 9, "i32", "0".into()),
        ("sh", 11, "i64", "0".into()),
        ("do", 0, "i32", p.owner.to_string()),
        ("ds", 1, "i32", p.destination_subject.to_string()),
        ("dr", 2, "i16", "2".into()),
        ("dt", 3, "i16", "3".into()),
        ("dk", 4, "i16", "3".into()),
        ("dm", 5, "i16", "3".into()),
        ("dn", 6, "i32", "2147483648".into()),
        ("da", 7, "i32", "%n1_root_activation".into()),
        (
            "dg",
            8,
            "i32",
            format!("%n1_slot{destination_site}_generation"),
        ),
        ("dz", 9, "i32", "0".into()),
    ];
    let mut guards = Vec::new();
    guards
        .try_reserve_exact(checks.len() + 6)
        .map_err(|_| "assignment guard allocation")?;
    for (name, field, ty, expected) in checks {
        let row = if name.starts_with('s') { "s" } else { "d" };
        let align = if ty == "i16" {
            2
        } else if ty == "i64" {
            8
        } else {
            4
        };
        writeln!(out, "  %n1_asgn{tag}_{name}_ptr = getelementptr %N1SlotV1, ptr %n1_asgn{tag}_{row}, i32 0, i32 {field}\n  %n1_asgn{tag}_{name} = load {ty}, ptr %n1_asgn{tag}_{name}_ptr, align {align}\n  %n1_asgn{tag}_{name}_ok = icmp eq {ty} %n1_asgn{tag}_{name}, {expected}")
            .map_err(|_| "assignment guard formatting")?;
        guards.push(format!("%n1_asgn{tag}_{name}_ok"));
    }
    writeln!(out, "  %n1_asgn{tag}_source_gen_nonzero = icmp ne i32 %n1_slot{source_site}_generation, 0\n  %n1_asgn{tag}_destination_gen_nonzero = icmp ne i32 %n1_slot{destination_site}_generation, 0\n\
        %n1_asgn{tag}_activation_nonzero = icmp ne i32 %n1_root_activation, 0\n\
        %n1_asgn{tag}_activation_nonsentinel = icmp ne i32 %n1_root_activation, -1\n\
        %n1_asgn{tag}_range_ptr = getelementptr %N1SlotV1, ptr %n1_asgn{tag}_s, i32 0, i32 10\n\
        %n1_asgn{tag}_range_value = load i64, ptr %n1_asgn{tag}_range_ptr, align 8\n\
        %n1_asgn{tag}_range_low = icmp sge i64 %n1_asgn{tag}_range_value, {min}\n\
        %n1_asgn{tag}_range_high = icmp sle i64 %n1_asgn{tag}_range_value, {max}", min=range.min, max=range.max)
        .map_err(|_| "assignment generation formatting")?;
    guards.push(format!("%n1_asgn{tag}_source_gen_nonzero"));
    guards.push(format!("%n1_asgn{tag}_destination_gen_nonzero"));
    guards.push(format!("%n1_asgn{tag}_activation_nonzero"));
    guards.push(format!("%n1_asgn{tag}_activation_nonsentinel"));
    guards.push(format!("%n1_asgn{tag}_range_low"));
    guards.push(format!("%n1_asgn{tag}_range_high"));
    let mut cumulative = guards.first().ok_or("empty assignment guards")?.clone();
    for (index, guard) in guards.iter().enumerate().skip(1) {
        writeln!(
            out,
            "  %n1_asgn{tag}_all{index} = and i1 {cumulative}, {guard}"
        )
        .map_err(|_| "assignment guard formatting")?;
        cumulative = format!("%n1_asgn{tag}_all{index}");
    }
    writeln!(out, "  br i1 {cumulative}, label %n1_asgn{tag}_copy, label %n1_internal_invalid\nn1_asgn{tag}_copy:\n\
        %n1_asgn{tag}_value_ptr = getelementptr %N1SlotV1, ptr %n1_asgn{tag}_s, i32 0, i32 10\n\
        %n1_asgn{tag}_value = load i64, ptr %n1_asgn{tag}_value_ptr, align 8\n\
        %n1_asgn{tag}_target = getelementptr %N1SlotV1, ptr %n1_asgn{tag}_d, i32 0, i32 {target}\n\
        store i64 %n1_asgn{tag}_value, ptr %n1_asgn{tag}_target, align 8\n\
        %n1_ev{write_site}_activation = load i32, ptr %n1_asgn{tag}_da_ptr, align 4\n\
        %n1_ev{write_site}_subject = or i32 0, {subject}\n\
        %n1_asgn{tag}_lo_ptr = getelementptr %N1SlotV1, ptr %n1_asgn{tag}_d, i32 0, i32 10\n\
        %n1_asgn{tag}_hi_ptr = getelementptr %N1SlotV1, ptr %n1_asgn{tag}_d, i32 0, i32 11\n\
        %n1_ev{write_site}_payload0 = load i64, ptr %n1_asgn{tag}_lo_ptr, align 8\n\
        %n1_ev{write_site}_payload1 = load i64, ptr %n1_asgn{tag}_hi_ptr, align 8",
        target = 10 + u32::from(p.field), subject = u32::from(destination) | (3u32 << 16))
        .map_err(|_| "assignment copy formatting")?;
    out.push_str(&planned_event_fragment(
        validated,
        p.operation,
        p.write_index,
        write_site,
    )?);
    out.push_str(&slot_vacate_with_event_fragment(
        validated,
        p.operation,
        p.vacancy_index,
        p.source_operation,
        0,
        vacancy_site,
    )?);
    Ok(out)
}

/// Emit one plan-selected FA6 field Copy, builder PARTIAL and child VACATE.
/// This remains module-private and unwired: before use, an owning assembler
/// must bind both generation variables to the exact reservations on the same
/// validated control-flow path. No product or plan seal is created here.
fn fa6_field_pair_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    ordinal: usize,
    builder_site: u32,
    child_site: u32,
    partial_site: u32,
    vacancy_site: u32,
) -> Result<String, &'static str> {
    use super::plan::Backend;
    use std::fmt::Write;
    if validated.plan().association.as_ref().map(|a| a.backend) != Some(Backend::DirectLlvm)
        || partial_site == vacancy_site
    {
        return Err("invalid FA6 backend or event sites");
    }
    let shape =
        super::plan::trap_structure(validated.plan()).map_err(|_| "invalid trap structure")?;
    let p = super::c::fa6_field_pair_selection(validated, ordinal)?;
    let b = p.builder;
    let c = p.child;
    let tag = partial_site;
    let owner = p.owner;
    let nominal = p.nominal;
    let builder_subject =
        u32::try_from(shape.seed_record).map_err(|_| "constructor identity overflow")?;
    let child_subject = u32::try_from(p.child_operation).map_err(|_| "child identity overflow")?;
    let state = if p.before == 0 { 1 } else { 2 };
    let mut out = format!(
        "  %n1_fa6{tag}_b = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 3, i32 {b}\n\
        %n1_fa6{tag}_c = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 3, i32 {c}\n"
    );
    // Each comparison is generated statically from the sealed plan or from
    // this invocation's own reservation/activation, never from peer values.
    let checks: Vec<(&str, u8, &str, String)> = vec![
        ("co", 0, "i32", owner.to_string()),
        ("cs", 1, "i32", child_subject.to_string()),
        ("cr", 2, "i16", "3".into()),
        ("ct", 3, "i16", "3".into()),
        ("ck", 4, "i16", "2".into()),
        ("cm", 5, "i16", "0".into()),
        ("cn", 6, "i32", nominal.to_string()),
        ("ca", 7, "i32", "%n1_callee_activation".into()),
        ("cg", 8, "i32", format!("%n1_slot{child_site}_generation")),
        ("cz", 9, "i32", "0".into()),
        ("ch", 11, "i64", "0".into()),
        ("bo", 0, "i32", owner.to_string()),
        ("bs", 1, "i32", builder_subject.to_string()),
        ("br", 2, "i16", "4".into()),
        ("bt", 3, "i16", state.to_string()),
        ("bk", 4, "i16", "3".into()),
        ("bm", 5, "i16", p.before.to_string()),
        ("bn", 6, "i32", "2147483648".into()),
        ("ba", 7, "i32", "%n1_callee_activation".into()),
        ("bg", 8, "i32", format!("%n1_slot{builder_site}_generation")),
        ("bz", 9, "i32", "0".into()),
        ("bl", 10, "i64", "0".into()),
    ];
    let mut guards = Vec::new();
    guards
        .try_reserve_exact(checks.len() + 3)
        .map_err(|_| "FA6 guard allocation")?;
    for (name, field, ty, expected) in checks {
        let row = if name.starts_with('c') { "c" } else { "b" };
        let align = if ty == "i16" {
            2
        } else if ty == "i64" {
            8
        } else {
            4
        };
        writeln!(out, "  %n1_fa6{tag}_{name}_ptr = getelementptr %N1SlotV1, ptr %n1_fa6{tag}_{row}, i32 0, i32 {field}\n  %n1_fa6{tag}_{name} = load {ty}, ptr %n1_fa6{tag}_{name}_ptr, align {align}\n  %n1_fa6{tag}_{name}_ok = icmp eq {ty} %n1_fa6{tag}_{name}, {expected}")
            .map_err(|_| "FA6 guard formatting")?;
        guards.push(format!("%n1_fa6{tag}_{name}_ok"));
    }
    if ordinal == 0 {
        writeln!(out, "  %n1_fa6{tag}_bh_ptr = getelementptr %N1SlotV1, ptr %n1_fa6{tag}_b, i32 0, i32 11\n  %n1_fa6{tag}_bh = load i64, ptr %n1_fa6{tag}_bh_ptr, align 8\n  %n1_fa6{tag}_bh_ok = icmp eq i64 %n1_fa6{tag}_bh, 0")
            .map_err(|_| "FA6 guard formatting")?;
        guards.push(format!("%n1_fa6{tag}_bh_ok"));
    }
    writeln!(out, "  %n1_fa6{tag}_child_gen_nonzero = icmp ne i32 %n1_slot{child_site}_generation, 0\n  %n1_fa6{tag}_builder_gen_nonzero = icmp ne i32 %n1_slot{builder_site}_generation, 0")
        .map_err(|_| "FA6 generation formatting")?;
    guards.push(format!("%n1_fa6{tag}_child_gen_nonzero"));
    guards.push(format!("%n1_fa6{tag}_builder_gen_nonzero"));
    let mut cumulative = guards.first().ok_or("empty FA6 guards")?.clone();
    for (index, guard) in guards.iter().enumerate().skip(1) {
        writeln!(
            out,
            "  %n1_fa6{tag}_all{index} = and i1 {cumulative}, {guard}"
        )
        .map_err(|_| "FA6 guard formatting")?;
        cumulative = format!("%n1_fa6{tag}_all{index}");
    }
    writeln!(out, "  br i1 {cumulative}, label %n1_fa6{tag}_copy, label %n1_internal_invalid\nn1_fa6{tag}_copy:\n\
        %n1_fa6{tag}_child_value_ptr = getelementptr %N1SlotV1, ptr %n1_fa6{tag}_c, i32 0, i32 10\n\
        %n1_fa6{tag}_child_value = load i64, ptr %n1_fa6{tag}_child_value_ptr, align 8\n\
        %n1_fa6{tag}_target = getelementptr %N1SlotV1, ptr %n1_fa6{tag}_b, i32 0, i32 {target}\n\
        store i64 %n1_fa6{tag}_child_value, ptr %n1_fa6{tag}_target, align 8\n\
        store i16 {after}, ptr %n1_fa6{tag}_bm_ptr, align 2\n\
        store i16 2, ptr %n1_fa6{tag}_bt_ptr, align 2\n\
        %n1_ev{partial_site}_activation = load i32, ptr %n1_fa6{tag}_ba_ptr, align 4\n\
        %n1_ev{partial_site}_subject = or i32 0, {subject}\n\
        %n1_ev{partial_site}_payload0 = load i64, ptr %n1_fa6{tag}_bl_ptr, align 8\n\
        %n1_fa6{tag}_payload1_ptr = getelementptr %N1SlotV1, ptr %n1_fa6{tag}_b, i32 0, i32 11\n\
        %n1_ev{partial_site}_payload1 = load i64, ptr %n1_fa6{tag}_payload1_ptr, align 8",
        target=10 + u32::from(p.field), after=p.after, subject=u32::from(b) | (2u32 << 16))
        .map_err(|_| "FA6 copy formatting")?;
    out.push_str(&planned_event_fragment(
        validated,
        shape.seed_record,
        p.partial_index,
        partial_site,
    )?);
    out.push_str(&slot_vacate_with_event_fragment(
        validated,
        shape.seed_record,
        p.vacancy_index,
        p.child_operation,
        0,
        vacancy_site,
    )?);
    Ok(out)
}

/// Commit the literal into its actual reserved row, then record that row's
/// value. The preceding plan-selected storage cut remains the caller's duty.
pub(super) fn literal_with_event_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    ordinal: usize,
    slot_index: usize,
    template_index: usize,
    site: u32,
) -> Result<String, &'static str> {
    let plan = validated.plan();
    let slot = plan
        .operations
        .get(ordinal)
        .and_then(|op| op.facts.as_ref())
        .and_then(|facts| facts.slots.get(slot_index))
        .ok_or("missing literal slot")?;
    let step = plan
        .operations
        .get(ordinal)
        .and_then(|op| op.facts.as_ref())
        .and_then(|facts| facts.template.get(template_index))
        .ok_or("missing literal event")?;
    if step.slot_action != Some(super::plan::SlotAction::Available)
        || !matches!((step.source_slot, step.destination_slot),
            (Some(color), None) | (None, Some(color)) if color == slot.color)
    {
        return Err("literal event identity mismatch");
    }
    let mut out = literal_publication_fragment(validated, ordinal, slot_index)?;
    out.push_str(&slot_value_event_fragment(
        validated,
        ordinal,
        template_index,
        site,
    )?);
    Ok(out)
}

/// Publish a checked in-range arithmetic result, then observe the actual row.
pub(super) fn range_result_with_event_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    ordinal: usize,
    slot_index: usize,
    template_index: usize,
    site: u32,
) -> Result<String, &'static str> {
    let plan = validated.plan();
    let slot = plan
        .operations
        .get(ordinal)
        .and_then(|op| op.facts.as_ref())
        .and_then(|facts| facts.slots.get(slot_index))
        .ok_or("missing result slot")?;
    let step = plan
        .operations
        .get(ordinal)
        .and_then(|op| op.facts.as_ref())
        .and_then(|facts| facts.template.get(template_index))
        .ok_or("missing result event")?;
    if step.slot_action != Some(super::plan::SlotAction::Available)
        || !matches!((step.source_slot, step.destination_slot),
            (Some(color), None) | (None, Some(color)) if color == slot.color)
    {
        return Err("result event identity mismatch");
    }
    let mut out = range_result_publication_fragment(validated, ordinal, slot_index)?;
    out.push_str(&slot_value_event_fragment(
        validated,
        ordinal,
        template_index,
        site,
    )?);
    Ok(out)
}

/// Commit an actual i1 Bool result and observe its available carrier row.
pub(super) fn bool_result_with_event_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    ordinal: usize,
    slot_index: usize,
    template_index: usize,
    site: u32,
) -> Result<String, &'static str> {
    let plan = validated.plan();
    let slot = plan
        .operations
        .get(ordinal)
        .and_then(|op| op.facts.as_ref())
        .and_then(|facts| facts.slots.get(slot_index))
        .ok_or("missing Bool slot")?;
    let step = plan
        .operations
        .get(ordinal)
        .and_then(|op| op.facts.as_ref())
        .and_then(|facts| facts.template.get(template_index))
        .ok_or("missing Bool event")?;
    if step.slot_action != Some(super::plan::SlotAction::Available)
        || !matches!((step.source_slot, step.destination_slot),
            (Some(color), None) | (None, Some(color)) if color == slot.color)
    {
        return Err("Bool event identity mismatch");
    }
    let mut out = bool_result_publication_fragment(validated, ordinal, slot_index)?;
    out.push_str(&slot_value_event_fragment(
        validated,
        ordinal,
        template_index,
        site,
    )?);
    Ok(out)
}

/// Commit the actual widened trap operand, then observe its actual slot.
pub(super) fn trap_operand_with_event_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    ordinal: usize,
    slot_index: usize,
    template_index: usize,
    site: u32,
) -> Result<String, &'static str> {
    let plan = validated.plan();
    let slot = plan
        .operations
        .get(ordinal)
        .and_then(|op| op.facts.as_ref())
        .and_then(|facts| facts.slots.get(slot_index))
        .ok_or("missing trap slot")?;
    let step = plan
        .operations
        .get(ordinal)
        .and_then(|op| op.facts.as_ref())
        .and_then(|facts| facts.template.get(template_index))
        .ok_or("missing trap event")?;
    if step.slot_action != Some(super::plan::SlotAction::Available)
        || !matches!((step.source_slot, step.destination_slot),
            (Some(color), None) | (None, Some(color)) if color == slot.color)
    {
        return Err("trap event identity mismatch");
    }
    let mut out = trap_operand_publication_fragment(validated, ordinal, slot_index)?;
    out.push_str(&slot_value_event_fragment(
        validated,
        ordinal,
        template_index,
        site,
    )?);
    Ok(out)
}

/// Observe the actual retained wide trap slot. The caller must already have
/// committed its full i128 halves and the matching header fields.
pub(super) fn range_trap_event_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    ordinal: usize,
    slot_index: usize,
    template_index: usize,
    site: u32,
) -> Result<String, &'static str> {
    use super::plan::{Backend, EventKind, EventOperand, SlotRole, SlotValueKind};
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(Backend::DirectLlvm) {
        return Err("wrong backend association");
    }
    let op = plan
        .operations
        .get(ordinal)
        .ok_or("missing trap operation")?;
    let facts = op.facts.as_ref().ok_or("missing trap facts")?;
    let slot = facts.slots.get(slot_index).ok_or("missing trap slot")?;
    let step = facts
        .template
        .get(template_index)
        .ok_or("missing trap template")?;
    if slot.operation != ordinal
        || slot.owner_function != op.function
        || slot.color >= 16
        || slot.role != SlotRole::TrapOperand
        || slot.value_kind != SlotValueKind::WideSigned
        || step.kind != EventKind::RangeTrap
        || step.source_slot != Some(slot.color)
        || !matches!(&step.subject, EventOperand::Constant(value) if *value == u64::from(slot.color))
        || !matches!(&step.payload0, EventOperand::TrapLow)
        || !matches!(&step.payload1, EventOperand::TrapHigh)
    {
        return Err("trap event mismatch");
    }
    let color = slot.color;
    let mut out = format!("  %n1_ev{site}_trap_slot = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 3, i32 {color}\n\
                           %n1_ev{site}_trap_act_ptr = getelementptr %N1SlotV1, ptr %n1_ev{site}_trap_slot, i32 0, i32 7\n\
                           %n1_ev{site}_activation = load i32, ptr %n1_ev{site}_trap_act_ptr, align 4\n\
                           %n1_ev{site}_subject = or i32 0, {color}\n\
                           %n1_ev{site}_trap_lo_ptr = getelementptr %N1SlotV1, ptr %n1_ev{site}_trap_slot, i32 0, i32 10\n\
                           %n1_ev{site}_trap_hi_ptr = getelementptr %N1SlotV1, ptr %n1_ev{site}_trap_slot, i32 0, i32 11\n\
                           %n1_ev{site}_payload0 = load i64, ptr %n1_ev{site}_trap_lo_ptr, align 8\n\
                           %n1_ev{site}_payload1 = load i64, ptr %n1_ev{site}_trap_hi_ptr, align 8\n");
    out.push_str(&planned_event_fragment(
        validated,
        ordinal,
        template_index,
        site,
    )?);
    Ok(out)
}

/// Observe actual committed terminal state; the caller seals evidence last.
pub(super) fn terminal_event_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    ordinal: usize,
    template_index: usize,
    site: u32,
) -> Result<String, &'static str> {
    use super::plan::{Backend, EventKind};
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(Backend::DirectLlvm) {
        return Err("wrong backend association");
    }
    let step = plan
        .operations
        .get(ordinal)
        .and_then(|op| op.facts.as_ref())
        .and_then(|facts| facts.template.get(template_index))
        .ok_or("missing terminal template")?;
    if step.kind != EventKind::Terminal {
        return Err("not a terminal event");
    }
    let mut out = format!("  %n1_ev{site}_terminal_primary_ptr = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 0, i32 4\n\
                           %n1_ev{site}_terminal_fuel_ptr = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 0, i32 12\n\
                           %n1_ev{site}_terminal_storage_ptr = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 0, i32 14\n\
                           %n1_ev{site}_subject = load i32, ptr %n1_ev{site}_terminal_primary_ptr, align 4\n\
                           %n1_ev{site}_payload0 = load i64, ptr %n1_ev{site}_terminal_fuel_ptr, align 8\n\
                           %n1_ev{site}_payload1 = load i64, ptr %n1_ev{site}_terminal_storage_ptr, align 8\n");
    out.push_str(&planned_event_fragment(
        validated,
        ordinal,
        template_index,
        site,
    )?);
    Ok(out)
}

/// Observe the actual And condition on the false edge and identify only its
/// direct skipped RHS operation, not a descendant or a ledger prediction.
pub(super) fn short_circuit_event_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    ordinal: usize,
    template_index: usize,
    site: u32,
) -> Result<String, &'static str> {
    use super::plan::{Backend, EventKind, EventOperand};
    use crate::{ast::BinaryOp, hir::ExprKind};
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(Backend::DirectLlvm) {
        return Err("wrong backend association");
    }
    let op = plan
        .operations
        .get(ordinal)
        .ok_or("missing And operation")?;
    let facts = op.facts.as_ref().ok_or("missing And facts")?;
    let step = facts
        .template
        .get(template_index)
        .ok_or("missing short-circuit template")?;
    if !matches!(
        op.expression.as_ref().map(|expr| &expr.kind),
        Some(ExprKind::Binary {
            op: BinaryOp::And,
            ..
        })
    ) || op.children.len() != 2
        || step.kind != EventKind::ShortCircuit
    {
        return Err("not a short-circuit event");
    }
    let skipped = u32::try_from(op.children[1]).map_err(|_| "short-circuit child overflow")?;
    let mut incoming = plan
        .relationships
        .iter()
        .filter(|row| row.operation as usize == ordinal && row.operand_ordinal != u16::MAX);
    let relation = *incoming.next().ok_or("missing And parent")?;
    if incoming.next().is_some()
        || !super::plan::relationship_matches(plan, relation)
        || !matches!(&step.subject, EventOperand::Constant(value) if *value == u64::from(skipped))
        || !matches!(&step.payload1, EventOperand::Constant(value) if *value == u64::from(relation.parent_operation))
    {
        return Err("short-circuit relationship mismatch");
    }
    let continuation = relation.parent_operation;
    let mut out = format!(
        "  %n1_ev{site}_subject = or i32 0, {skipped}\n\
                           %n1_ev{site}_payload0 = zext i1 %n1_and{ordinal}_condition to i64\n\
                           %n1_ev{site}_payload1 = or i64 0, {continuation}\n"
    );
    out.push_str(&planned_event_fragment(
        validated,
        ordinal,
        template_index,
        site,
    )?);
    Ok(out)
}

/// Emit actual activation IDs and statically checked callee/call constants.
pub(super) fn activation_enter_event_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    operation: usize,
    incoming: super::plan::ReachRelationship,
    template_index: usize,
    site: u32,
) -> Result<String, &'static str> {
    if validated.plan().association.as_ref().map(|a| a.backend)
        != Some(super::plan::Backend::DirectLlvm)
    {
        return Err("wrong backend association");
    }
    let (payload0, payload1) =
        super::short::activation_enter_constants(validated, operation, incoming, template_index)?;
    let mut out = format!(
        "  %n1_ev{site}_activation = or i32 %n1_enter{site}_parent, 0\n\
                           %n1_ev{site}_subject = or i32 %n1_enter{site}_child, 0\n\
                           %n1_ev{site}_payload0 = or i64 0, {payload0}\n\
                           %n1_ev{site}_payload1 = or i64 0, {payload1}\n"
    );
    out.push_str(&planned_event_fragment(
        validated,
        operation,
        template_index,
        site,
    )?);
    Ok(out)
}

/// Emit a disposition-specific leave from actual generated activation IDs;
/// replay proves ancestry and the independently validated leave order.
pub(super) fn activation_leave_event_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    operation: usize,
    template_index: usize,
    site: u32,
) -> Result<String, &'static str> {
    use super::plan::{Backend, EventKind, EventOperand};
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(Backend::DirectLlvm) {
        return Err("wrong backend association");
    }
    let step = plan
        .operations
        .get(operation)
        .and_then(|op| op.facts.as_ref())
        .and_then(|facts| facts.template.get(template_index))
        .ok_or("missing leave template")?;
    if step.kind != EventKind::ActivationLeave
        || !matches!(
            &step.subject,
            EventOperand::ActivationId | EventOperand::ParentActivationId
        )
    {
        return Err("invalid leave template");
    }
    let payload0 = super::short::packed_constant(&step.payload0)?;
    let payload1 = super::short::packed_constant(&step.payload1)?;
    let mut out = format!(
        "  %n1_ev{site}_activation = or i32 %n1_leave{site}_parent, 0\n\
                           %n1_ev{site}_subject = or i32 %n1_leave{site}_child, 0\n\
                           %n1_ev{site}_payload0 = or i64 0, {payload0}\n\
                           %n1_ev{site}_payload1 = or i64 0, {payload1}\n"
    );
    out.push_str(&planned_event_fragment(
        validated,
        operation,
        template_index,
        site,
    )?);
    Ok(out)
}

/// Observe the actual root-delivery or call-result row after transfer.
pub(super) fn return_delivery_event_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    operation: usize,
    slot_operation: usize,
    slot_index: usize,
    template_index: usize,
    site: u32,
) -> Result<String, &'static str> {
    use super::plan::{Backend, EventKind, EventOperand, SlotRole};
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(Backend::DirectLlvm) {
        return Err("wrong backend association");
    }
    let slot = plan
        .operations
        .get(slot_operation)
        .and_then(|op| op.facts.as_ref())
        .and_then(|facts| facts.slots.get(slot_index))
        .ok_or("missing delivery slot")?;
    let step = plan
        .operations
        .get(operation)
        .and_then(|op| op.facts.as_ref())
        .and_then(|facts| facts.template.get(template_index))
        .ok_or("missing delivery template")?;
    if !matches!(slot.role, SlotRole::ReturnDelivery | SlotRole::CallResult)
        || slot.operation != slot_operation
        || slot.color >= 16
        || step.kind != EventKind::ReturnDeliver
        || !matches!(&step.subject, EventOperand::Constant(value) if *value == u64::from(slot.color))
    {
        return Err("delivery slot mismatch");
    }
    let color = slot.color;
    let mut out = format!("  %n1_ev{site}_delivery_slot = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 3, i32 {color}\n\
                           %n1_ev{site}_delivery_act_ptr = getelementptr %N1SlotV1, ptr %n1_ev{site}_delivery_slot, i32 0, i32 7\n\
                           %n1_ev{site}_activation = load i32, ptr %n1_ev{site}_delivery_act_ptr, align 4\n\
                           %n1_ev{site}_subject = or i32 0, {color}\n\
                           %n1_ev{site}_delivery_lo_ptr = getelementptr %N1SlotV1, ptr %n1_ev{site}_delivery_slot, i32 0, i32 10\n\
                           %n1_ev{site}_delivery_hi_ptr = getelementptr %N1SlotV1, ptr %n1_ev{site}_delivery_slot, i32 0, i32 11\n\
                           %n1_ev{site}_payload0 = load i64, ptr %n1_ev{site}_delivery_lo_ptr, align 8\n\
                           %n1_ev{site}_payload1 = load i64, ptr %n1_ev{site}_delivery_hi_ptr, align 8\n");
    out.push_str(&planned_event_fragment(
        validated,
        operation,
        template_index,
        site,
    )?);
    Ok(out)
}

/// Transfer the actual source row into an already-reserved destination while
/// preserving that destination's semantic identity. Only value bits, mask,
/// and state change; a Move marks the source generation transferred directly.
pub(super) fn slot_transfer_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    operation: usize,
    template_index: usize,
    source_operation: usize,
    source_index: usize,
    destination_operation: usize,
    destination_index: usize,
    site: u32,
) -> Result<String, &'static str> {
    use super::plan::{Backend, EventKind, Transfer};
    use std::fmt::Write;
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(Backend::DirectLlvm) {
        return Err("wrong backend association");
    }
    let step = plan
        .operations
        .get(operation)
        .and_then(|op| op.facts.as_ref())
        .and_then(|facts| facts.template.get(template_index))
        .ok_or("missing transfer template")?;
    if step.kind != EventKind::SlotTransfer {
        return Err("not a transfer event");
    }
    let source = plan
        .operations
        .get(source_operation)
        .and_then(|op| op.facts.as_ref())
        .and_then(|facts| facts.slots.get(source_index))
        .ok_or("missing source slot")?;
    let destination = plan
        .operations
        .get(destination_operation)
        .and_then(|op| op.facts.as_ref())
        .and_then(|facts| facts.slots.get(destination_index))
        .ok_or("missing destination slot")?;
    if source.operation != source_operation
        || destination.operation != destination_operation
        || source.color >= 16
        || destination.color >= 16
        || source.color == destination.color
        || step.source_slot != Some(source.color)
        || step.destination_slot != Some(destination.color)
        || source.value_kind != destination.value_kind
        || source.nominal_type != destination.nominal_type
    {
        return Err("transfer slot identity mismatch");
    }
    let moved = match step.transfer {
        Some(Transfer::Copy) => false,
        Some(Transfer::Move) => true,
        None => return Err("missing transfer kind"),
    };
    let mut out = format!("  %n1_xfer{site}_from = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 3, i32 {}\n\
                           %n1_xfer{site}_to = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 3, i32 {}\n", source.color, destination.color);
    for (field, ty, align) in [(5, "i16", 2), (10, "i64", 8), (11, "i64", 8)] {
        writeln!(out, "  %n1_xfer{site}_src{field} = getelementptr %N1SlotV1, ptr %n1_xfer{site}_from, i32 0, i32 {field}\n\
                       %n1_xfer{site}_value{field} = load {ty}, ptr %n1_xfer{site}_src{field}, align {align}\n\
                       %n1_xfer{site}_dst{field} = getelementptr %N1SlotV1, ptr %n1_xfer{site}_to, i32 0, i32 {field}\n\
                       store {ty} %n1_xfer{site}_value{field}, ptr %n1_xfer{site}_dst{field}, align {align}")
            .map_err(|_| "transfer formatting")?;
    }
    writeln!(out, "  %n1_xfer{site}_dst_state = getelementptr %N1SlotV1, ptr %n1_xfer{site}_to, i32 0, i32 3\n\
                   store i16 3, ptr %n1_xfer{site}_dst_state, align 2")
        .map_err(|_| "transfer formatting")?;
    if moved {
        writeln!(out, "  %n1_xfer{site}_src_state = getelementptr %N1SlotV1, ptr %n1_xfer{site}_from, i32 0, i32 3\n\
                       store i16 4, ptr %n1_xfer{site}_src_state, align 2")
            .map_err(|_| "transfer formatting")?;
    }
    Ok(out)
}

/// Perform a direct transfer, then form the event from the actual carrier's
/// generation and activation fields. The caller supplies the current actual
/// activation as `%n1_ev{site}_activation`.
pub(super) fn slot_transfer_with_event_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    operation: usize,
    template_index: usize,
    source_operation: usize,
    source_index: usize,
    destination_operation: usize,
    destination_index: usize,
    site: u32,
) -> Result<String, &'static str> {
    use super::plan::Transfer;
    let plan = validated.plan();
    let mut out = slot_transfer_fragment(
        validated,
        operation,
        template_index,
        source_operation,
        source_index,
        destination_operation,
        destination_index,
        site,
    )?;
    let step = plan
        .operations
        .get(operation)
        .and_then(|op| op.facts.as_ref())
        .and_then(|facts| facts.template.get(template_index))
        .ok_or("missing transfer template")?;
    let source = step.source_slot.ok_or("missing source color")?;
    let destination = step.destination_slot.ok_or("missing destination color")?;
    let kind = match step.transfer {
        Some(Transfer::Copy) => 1u32,
        Some(Transfer::Move) => 2,
        None => return Err("missing transfer kind"),
    };
    let subject = u32::from(source) | (u32::from(destination) << 16);
    let kind_high = u64::from(kind) << 32;
    out.push_str(&format!("  %n1_ev{site}_subject = or i32 0, {subject}\n\
                           %n1_ev{site}_src_gen_ptr = getelementptr %N1SlotV1, ptr %n1_xfer{site}_from, i32 0, i32 8\n\
                           %n1_ev{site}_dst_gen_ptr = getelementptr %N1SlotV1, ptr %n1_xfer{site}_to, i32 0, i32 8\n\
                           %n1_ev{site}_dst_act_ptr = getelementptr %N1SlotV1, ptr %n1_xfer{site}_to, i32 0, i32 7\n\
                           %n1_ev{site}_src_gen = load i32, ptr %n1_ev{site}_src_gen_ptr, align 4\n\
                           %n1_ev{site}_dst_gen = load i32, ptr %n1_ev{site}_dst_gen_ptr, align 4\n\
                           %n1_ev{site}_dst_act = load i32, ptr %n1_ev{site}_dst_act_ptr, align 4\n\
                           %n1_ev{site}_src_gen64 = zext i32 %n1_ev{site}_src_gen to i64\n\
                           %n1_ev{site}_dst_gen64 = zext i32 %n1_ev{site}_dst_gen to i64\n\
                           %n1_ev{site}_dst_shift = shl i64 %n1_ev{site}_dst_gen64, 32\n\
                           %n1_ev{site}_payload0 = or i64 %n1_ev{site}_src_gen64, %n1_ev{site}_dst_shift\n\
                           %n1_ev{site}_dst_act64 = zext i32 %n1_ev{site}_dst_act to i64\n\
                           %n1_ev{site}_payload1 = or i64 %n1_ev{site}_dst_act64, {kind_high}\n"));
    out.push_str(&planned_event_fragment(
        validated,
        operation,
        template_index,
        site,
    )?);
    Ok(out)
}

/// Mark the actual available row vacant at a sealed plan site. A moved row is
/// terminal at transfer and must never be sent through this operation.
pub(super) fn slot_vacate_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    operation: usize,
    template_index: usize,
    source_operation: usize,
    source_index: usize,
    site: u32,
) -> Result<String, &'static str> {
    use super::plan::{Backend, EventKind, SlotAction};
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(Backend::DirectLlvm) {
        return Err("wrong backend association");
    }
    let step = plan
        .operations
        .get(operation)
        .and_then(|op| op.facts.as_ref())
        .and_then(|facts| facts.template.get(template_index))
        .ok_or("missing vacancy template")?;
    let source = plan
        .operations
        .get(source_operation)
        .and_then(|op| op.facts.as_ref())
        .and_then(|facts| facts.slots.get(source_index))
        .ok_or("missing vacancy slot")?;
    if step.kind != EventKind::SlotWrite
        || step.slot_action != Some(SlotAction::Vacate)
        || source.operation != source_operation
        || source.color >= 16
        || !matches!((step.source_slot, step.destination_slot),
            (Some(color), None) | (None, Some(color)) if color == source.color)
    {
        return Err("vacancy identity mismatch");
    }
    Ok(format!("  %n1_vacate{site}_slot = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 3, i32 {}\n\
                %n1_vacate{site}_payload0 = getelementptr %N1SlotV1, ptr %n1_vacate{site}_slot, i32 0, i32 10\n\
                %n1_vacate{site}_payload1 = getelementptr %N1SlotV1, ptr %n1_vacate{site}_slot, i32 0, i32 11\n\
                store i64 0, ptr %n1_vacate{site}_payload0, align 8\n\
                store i64 0, ptr %n1_vacate{site}_payload1, align 8\n\
                %n1_vacate{site}_state = getelementptr %N1SlotV1, ptr %n1_vacate{site}_slot, i32 0, i32 3\n\
                store i16 5, ptr %n1_vacate{site}_state, align 2\n", source.color))
}

pub(super) fn slot_vacate_with_event_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    operation: usize,
    template_index: usize,
    source_operation: usize,
    source_index: usize,
    site: u32,
) -> Result<String, &'static str> {
    let mut out = slot_vacate_fragment(
        validated,
        operation,
        template_index,
        source_operation,
        source_index,
        site,
    )?;
    let plan = validated.plan();
    let source = plan
        .operations
        .get(source_operation)
        .and_then(|op| op.facts.as_ref())
        .and_then(|facts| facts.slots.get(source_index))
        .ok_or("missing vacancy slot")?;
    let subject = u32::from(source.color) | (4 << 16);
    out.push_str(&format!("  %n1_ev{site}_vacate_act_ptr = getelementptr %N1SlotV1, ptr %n1_vacate{site}_slot, i32 0, i32 7\n\
                           %n1_ev{site}_activation = load i32, ptr %n1_ev{site}_vacate_act_ptr, align 4\n\
                           %n1_ev{site}_subject = or i32 0, {subject}\n\
                           %n1_ev{site}_payload0 = or i64 0, 0\n\
                           %n1_ev{site}_payload1 = or i64 0, 0\n"));
    out.push_str(&planned_event_fragment(
        validated,
        operation,
        template_index,
        site,
    )?);
    Ok(out)
}

/// Store the already checked, narrowed range result after the plan-selected
/// publication cut. It remains an ordinary RANGE, not a widened trap slot.
pub(super) fn range_result_publication_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    ordinal: usize,
    slot_index: usize,
) -> Result<String, &'static str> {
    use super::plan::{SlotRole, SlotValueKind};
    use crate::{
        ast::BinaryOp,
        hir::{ExprKind, ExprType},
    };
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(super::plan::Backend::DirectLlvm) {
        return Err("wrong backend association");
    }
    let op = plan.operations.get(ordinal).ok_or("missing operation")?;
    let expr = op.expression.as_ref().ok_or("not an expression")?;
    let slot = op
        .facts
        .as_ref()
        .and_then(|f| f.slots.get(slot_index))
        .ok_or("missing slot site")?;
    let ExprType::Range(range) = expr.ty else {
        return Err("missing result range");
    };
    if !matches!(
        &expr.kind,
        ExprKind::Binary {
            op: BinaryOp::Subtract,
            ..
        }
    ) || !matches!(slot.role, SlotRole::Expression | SlotRole::CallArgument)
        || slot.operation != ordinal
        || u32::try_from(ordinal).ok() != Some(slot.subject)
        || slot.owner_function != op.function
        || slot.color >= 16
        || range.0 >= 3
        || slot.value_kind != SlotValueKind::Range
        || u32::try_from(range.0).ok() != Some(slot.nominal_type)
    {
        return Err("arithmetic result slot mismatch");
    }
    Ok(format!("  %n1_result_lo{ordinal}_{slot_index} = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 3, i32 {slot}, i32 10\n\
      store i64 %n1_v{ordinal}, ptr %n1_result_lo{ordinal}_{slot_index}, align 8\n\
      %n1_result_hi{ordinal}_{slot_index} = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 3, i32 {slot}, i32 11\n\
      store i64 0, ptr %n1_result_hi{ordinal}_{slot_index}, align 8\n\
      %n1_result_mask{ordinal}_{slot_index} = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 3, i32 {slot}, i32 5\n\
      store i16 0, ptr %n1_result_mask{ordinal}_{slot_index}, align 2\n\
      %n1_result_state{ordinal}_{slot_index} = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 3, i32 {slot}, i32 3\n\
      store i16 3, ptr %n1_result_state{ordinal}_{slot_index}, align 2\n", slot = slot.color))
}

/// Publish the actual generated i1 result into its canonical Bool row.
pub(super) fn bool_result_publication_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    ordinal: usize,
    slot_index: usize,
) -> Result<String, &'static str> {
    use super::plan::{Backend, SlotRole, SlotValueKind};
    use crate::{
        ast::BinaryOp,
        hir::{ExprKind, ExprType},
    };
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(Backend::DirectLlvm) {
        return Err("wrong backend association");
    }
    let op = plan
        .operations
        .get(ordinal)
        .ok_or("missing Bool operation")?;
    let expr = op.expression.as_ref().ok_or("missing Bool expression")?;
    let slot = op
        .facts
        .as_ref()
        .and_then(|facts| facts.slots.get(slot_index))
        .ok_or("missing Bool slot")?;
    if expr.ty != ExprType::Bool
        || !matches!(
            &expr.kind,
            ExprKind::Binary {
                op: BinaryOp::And | BinaryOp::Equal | BinaryOp::LessEqual,
                ..
            }
        )
        || slot.operation != ordinal
        || slot.owner_function != op.function
        || usize::try_from(slot.subject).ok() != Some(ordinal)
        || slot.color >= 16
        || !matches!(slot.role, SlotRole::Expression | SlotRole::ControlValue)
        || slot.value_kind != SlotValueKind::Bool
        || slot.nominal_type != 0xffff_fffe
    {
        return Err("Bool result identity mismatch");
    }
    let color = slot.color;
    Ok(format!("  %n1_bool{ordinal}_bits = zext i1 %n1_v{ordinal} to i64\n\
                %n1_bool{ordinal}_lo = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 3, i32 {color}, i32 10\n\
                store i64 %n1_bool{ordinal}_bits, ptr %n1_bool{ordinal}_lo, align 8\n\
                %n1_bool{ordinal}_hi = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 3, i32 {color}, i32 11\n\
                store i64 0, ptr %n1_bool{ordinal}_hi, align 8\n\
                %n1_bool{ordinal}_mask = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 3, i32 {color}, i32 5\n\
                store i16 0, ptr %n1_bool{ordinal}_mask, align 2\n\
                %n1_bool{ordinal}_state = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 3, i32 {color}, i32 3\n\
                store i16 3, ptr %n1_bool{ordinal}_state, align 2\n"))
}

/// Store the actual widened subtraction only on its failing range-check path.
/// Reservation, observations, and terminal publication remain generated flow.
pub(super) fn trap_operand_publication_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    ordinal: usize,
    slot_index: usize,
) -> Result<String, &'static str> {
    use super::plan::{SlotRole, SlotValueKind};
    use crate::{
        ast::BinaryOp,
        hir::{ExprKind, ExprType},
    };
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(super::plan::Backend::DirectLlvm) {
        return Err("wrong backend association");
    }
    let op = plan.operations.get(ordinal).ok_or("missing operation")?;
    let expr = op.expression.as_ref().ok_or("not an expression")?;
    let slot = op
        .facts
        .as_ref()
        .and_then(|f| f.slots.get(slot_index))
        .ok_or("missing slot site")?;
    let ExprType::Range(range) = expr.ty else {
        return Err("missing checked range");
    };
    if !matches!(
        &expr.kind,
        ExprKind::Binary {
            op: BinaryOp::Subtract,
            ..
        }
    ) || slot.role != SlotRole::TrapOperand
        || slot.value_kind != SlotValueKind::WideSigned
        || slot.operation != ordinal
        || u32::try_from(ordinal).ok() != Some(slot.subject)
        || slot.owner_function != op.function
        || slot.color >= 16
        || range.0 >= 3
        || u32::try_from(range.0).ok() != Some(slot.nominal_type)
    {
        return Err("trap operand slot mismatch");
    }
    Ok(format!("  %n1_trap_lo{ordinal} = trunc i128 %n1_w{ordinal} to i64\n\
      %n1_trap_shift{ordinal} = lshr i128 %n1_w{ordinal}, 64\n\
      %n1_trap_hi{ordinal} = trunc i128 %n1_trap_shift{ordinal} to i64\n\
      %n1_trap_slot_lo{ordinal} = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 3, i32 {slot}, i32 10\n\
      store i64 %n1_trap_lo{ordinal}, ptr %n1_trap_slot_lo{ordinal}, align 8\n\
      %n1_trap_slot_hi{ordinal} = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 3, i32 {slot}, i32 11\n\
      store i64 %n1_trap_hi{ordinal}, ptr %n1_trap_slot_hi{ordinal}, align 8\n\
      %n1_trap_slot_mask{ordinal} = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 3, i32 {slot}, i32 5\n\
      store i16 0, ptr %n1_trap_slot_mask{ordinal}, align 2\n\
      %n1_trap_slot_state{ordinal} = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 3, i32 {slot}, i32 3\n\
      store i16 3, ptr %n1_trap_slot_state{ordinal}, align 2\n\
      %n1_trap_header_lo{ordinal} = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 0, i32 25\n\
      store i64 %n1_trap_lo{ordinal}, ptr %n1_trap_header_lo{ordinal}, align 8\n\
      %n1_trap_header_hi{ordinal} = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 0, i32 26\n\
      store i64 %n1_trap_hi{ordinal}, ptr %n1_trap_header_hi{ordinal}, align 8\n", slot = slot.color))
}

/// The exact `wide_trap` computations as direct SSA operations and calls.
/// Required plan-derived cuts, observations and transfers are not implicit.
pub(super) fn wide_semantic_pieces(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    call_result_slot: usize,
    trap_slot: usize,
) -> Result<super::wide::SemanticPieces, &'static str> {
    let sites = super::wide::select(validated)?;
    Ok(super::wide::SemanticPieces {
        seed_literal: scalar_fragment(validated, sites.seed_literal)?,
        call: direct_call_fragment(validated, sites.call)?,
        call_value: scalar_slot_load(validated, sites.call, call_result_slot)?,
        right_literal: scalar_fragment(validated, sites.right)?,
        subtraction: scalar_fragment(validated, sites.binary)?,
        trap_operand: trap_operand_publication_fragment(validated, sites.binary, trap_slot)?,
    })
}

/// Select source-derived short-circuit and RHS/callee computations. These are
/// direct IR pieces only; the enclosing root must preserve every validated
/// control, cut, observation, and terminal transition.
pub(super) fn short_semantic_pieces(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    call_result_slot: usize,
    parameter_slot: usize,
    trap_slot: usize,
) -> Result<super::short::SemanticPieces, &'static str> {
    let sites = super::short::select(validated)?;
    Ok(super::short::SemanticPieces {
        left_false: scalar_fragment(validated, sites.left_false)?,
        and_branch: short_circuit_branch(validated, sites.and)?,
        argument: scalar_fragment(validated, sites.step_argument)?,
        call: direct_call_fragment(validated, sites.step_call)?,
        call_result: scalar_slot_load(validated, sites.step_call, call_result_slot)?,
        zero_literal: scalar_fragment(validated, sites.zero_literal)?,
        equality: scalar_fragment(validated, sites.equality)?,
        step_parameter: scalar_slot_load(validated, sites.step_parameter, parameter_slot)?,
        step_minus_three: scalar_fragment(validated, sites.step_minus_three)?,
        step_subtract: scalar_fragment(validated, sites.step_subtract)?,
        step_trap: trap_operand_publication_fragment(validated, sites.step_subtract, trap_slot)?,
    })
}

/// Begin the exact `short` direct-LLVM entry. This is deliberately only a
/// prefix: complete CFG, actual cuts/slots/events, every stop suffix, the
/// internal callee body, and the closing definition must be generated before
/// any source product can be accepted.
fn root_entry_prefix<'p, 'a>(
    validated: &super::plan::ValidatedPlan<'p, 'a>,
    product: &super::plan::PlannedProduct<'p, 'a>,
    symbol: &str,
) -> Result<String, &'static str> {
    use std::fmt::Write;
    let mut out = String::from(ABI_DECLARATIONS);
    out.push_str(&format!(
        "\ndefine void @{symbol}(ptr %n1_carrier) {{\nentry:\n"
    ));
    out.push_str(&layout_check_fragment(validated)?);
    out.push_str("n1_layout_reject:\n");
    for (name, index, ty, value) in [
        ("magic", 0, "i64", "3553978132804294466"),
        ("version", 1, "i32", "1"),
        ("bytes", 2, "i32", "160"),
        ("total", 3, "i32", "787552"),
        ("primary", 4, "i32", "8"),
        ("root", 7, "i32", "-1"),
        ("function", 8, "i32", "-1"),
        ("block", 9, "i32", "-1"),
        ("evidence", 5, "i32", "3"),
    ] {
        let align = if ty == "i64" { 8 } else { 4 };
        writeln!(out, "  %n1_layout_reject_{name} = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 0, i32 {index}\n  store {ty} {value}, ptr %n1_layout_reject_{name}, align {align}")
            .map_err(|_| "layout rejection formatting")?;
    }
    out.push_str("  ret void\nn1_layout_accepted:\n");
    out.push_str(&input_admission_fragment(validated)?);
    out.push_str(&association_admission_fragment(validated, product)?);
    out.push_str(&running_header_fragment(validated)?);
    Ok(out)
}

pub(super) fn short_entry_prefix<'p, 'a>(
    validated: &super::plan::ValidatedPlan<'p, 'a>,
    product: &super::plan::PlannedProduct<'p, 'a>,
) -> Result<String, &'static str> {
    let _ = super::short::select(validated)?;
    product
        .require_entry(validated, super::plan::ProductEntry::Normal)
        .map_err(|_| "wrong product entry")?;
    root_entry_prefix(validated, product, "b38_n1_llvm_short")
}

pub(super) fn wide_entry_prefix<'p, 'a>(
    validated: &super::plan::ValidatedPlan<'p, 'a>,
    product: &super::plan::PlannedProduct<'p, 'a>,
) -> Result<String, &'static str> {
    let _ = super::wide::select(validated)?;
    product
        .require_entry(validated, super::plan::ProductEntry::Normal)
        .map_err(|_| "wrong product entry")?;
    root_entry_prefix(validated, product, "b38_n1_llvm_wide_trap")
}

/// Source-only prefixes for the three-function closures. These inventories
/// do not establish the complete independently validated plan or authority
/// to enter a product; those gates remain mandatory.
pub(super) fn trap_entry_prefix<'p, 'a>(
    validated: &super::plan::ValidatedPlan<'p, 'a>,
    product: &super::plan::PlannedProduct<'p, 'a>,
) -> Result<String, &'static str> {
    product
        .require_entry(validated, super::plan::ProductEntry::Normal)
        .map_err(|_| "wrong product entry")?;
    let _ = super::plan::trap_structure(validated.plan()).map_err(|_| "invalid trap structure")?;
    root_entry_prefix(validated, product, "b38_n1_llvm_trap")
}

pub(super) fn compute_entry_prefix<'p, 'a>(
    validated: &super::plan::ValidatedPlan<'p, 'a>,
    product: &super::plan::PlannedProduct<'p, 'a>,
) -> Result<String, &'static str> {
    product
        .require_entry(validated, super::plan::ProductEntry::Normal)
        .map_err(|_| "wrong product entry")?;
    let _ = super::compute_plan::structure(validated.plan())
        .map_err(|_| "invalid compute structure")?;
    root_entry_prefix(validated, product, "b38_n1_llvm_compute")
}

pub(super) fn trap_initial_flow_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
) -> Result<String, &'static str> {
    let sites =
        super::plan::trap_structure(validated.plan()).map_err(|_| "invalid trap structure")?;
    root_initial_flow_fragment(validated, sites.root_entry)
}

pub(super) fn compute_initial_flow_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
) -> Result<String, &'static str> {
    let sites = super::compute_plan::structure(validated.plan())
        .map_err(|_| "invalid compute structure")?;
    root_initial_flow_fragment(validated, sites.root_entry)
}

/// Reuse the exact root entry's layout/input/association protocol while
/// omitting duplicate module ABI declarations for the same-object control.
pub(super) fn short_rhs_control_entry_prefix<'p, 'a>(
    validated: &super::plan::ValidatedPlan<'p, 'a>,
    product: &super::plan::PlannedProduct<'p, 'a>,
) -> Result<String, &'static str> {
    let _ = super::short::select(validated)?;
    product
        .require_entry(validated, super::plan::ProductEntry::ShortRhsControl)
        .map_err(|_| "wrong control entry")?;
    let complete = root_entry_prefix(validated, product, "b38_n1_llvm_short_rhs_control")?;
    complete
        .strip_prefix(ABI_DECLARATIONS)
        .map(str::to_owned)
        .ok_or("missing ABI prefix")
}

/// Compose the first direct root-entry transitions using actual local
/// counters. This is an incomplete IR fragment: the complete generated root
/// must still provide body CFG, limit labels/suffixes, callee and terminal.
fn root_initial_flow_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    root_entry: usize,
) -> Result<String, &'static str> {
    use super::plan::{CutKind, EventKind, EventOperand};
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(super::plan::Backend::DirectLlvm) {
        return Err("wrong backend association");
    }
    let assoc = plan.association.as_ref().ok_or("missing association")?;
    if assoc.schedule != [88, 136, 48, 64, 56, 24, 40, 48] {
        return Err("unexpected logical schedule");
    }
    let facts = plan.operations[root_entry]
        .facts
        .as_ref()
        .ok_or("missing root facts")?;
    if facts.template.len() < 6
        || facts.template[0].cut != Some(CutKind::Fuel)
        || facts.template[1].kind != EventKind::OpReached
        || facts.template[2].cut != Some(CutKind::CallDepth)
        || facts.template[3].cut != Some(CutKind::LogicalStorage)
        || facts.template[4].kind != EventKind::ActivationEnter
        || facts.template[5].cut != Some(CutKind::LogicalStorage)
        || facts.template[..5]
            .iter()
            .any(|step| step.activation != EventOperand::Constant(0))
        || facts.template[5].activation != EventOperand::ActivationId
    {
        return Err("unsupported root entry template");
    }
    let root_relation =
        super::plan::root_relationship(plan).map_err(|_| "missing root relation")?;
    if root_relation.operation as usize != root_entry {
        return Err("root entry mismatch");
    }
    let mut out = String::from(
        "  %n1_state = alloca %N1CallState, align 8\n\
        %n1_next_work_ptr = alloca i32, align 4\n\
        store i32 1, ptr %n1_next_work_ptr, align 4\n\
        %n1_root_work = or i32 0, 1\n\
        %n1_next_activation_ptr = alloca i32, align 4\n\
        store i32 0, ptr %n1_next_activation_ptr, align 4\n\
        %n1_call_depth_ptr = alloca i32, align 4\n\
        store i32 0, ptr %n1_call_depth_ptr, align 4\n\
        %n1_expression_depth_ptr = alloca i32, align 4\n\
        store i32 0, ptr %n1_expression_depth_ptr, align 4\n\
        %n1_logical_storage_ptr = alloca i64, align 8\n\
        store i64 0, ptr %n1_logical_storage_ptr, align 8\n\
        %n1_frame_len_ptr = alloca i64, align 8\n\
        %n1_frame_cap_ptr = alloca i64, align 8\n\
        %n1_task_len_ptr = alloca i64, align 8\n\
        %n1_task_cap_ptr = alloca i64, align 8\n\
        %n1_value_len_ptr = alloca i64, align 8\n\
        %n1_value_cap_ptr = alloca i64, align 8\n\
        store i64 0, ptr %n1_frame_len_ptr, align 8\n\
        store i64 0, ptr %n1_frame_cap_ptr, align 8\n\
        store i64 0, ptr %n1_task_len_ptr, align 8\n\
        store i64 0, ptr %n1_task_cap_ptr, align 8\n\
        store i64 0, ptr %n1_value_len_ptr, align 8\n\
        store i64 0, ptr %n1_value_cap_ptr, align 8\n\
        %n1_ev100_activation = or i32 0, 0\n",
    );
    out.push_str(&fuel_cut_event_fragment(validated, root_entry, 0, 100)?);
    out.push_str(
        "  %n1_ev101_activation = or i32 0, 0\n  %n1_ev101_subject = or i32 %n1_root_work, 0\n",
    );
    out.push_str(&reached_event_fragment(validated, root_relation, 1, 101)?);
    out.push_str(&fuel_commit_fragment(validated, 100)?);
    out.push_str(
        "  %n1_depth102_current = load i32, ptr %n1_call_depth_ptr, align 4\n\
                  %n1_ev102_activation = or i32 0, 0\n",
    );
    out.push_str(&depth_cut_fragment(validated, root_entry, 2, 102)?);
    out.push_str(
        "  %n1_call_depth_after = trunc i64 %n1_cut102_after to i32\n\
                  store i32 %n1_call_depth_after, ptr %n1_call_depth_ptr, align 4\n\
                  %n1_storage103_current = load i64, ptr %n1_logical_storage_ptr, align 8\n\
                  %n1_frame_len = load i64, ptr %n1_frame_len_ptr, align 8\n\
                  %n1_frame_cap = load i64, ptr %n1_frame_cap_ptr, align 8\n\
                  %n1_frame_grows = icmp eq i64 %n1_frame_len, %n1_frame_cap\n\
                  %n1_storage103_growth = select i1 %n1_frame_grows, i64 88, i64 0\n\
                  %n1_ev103_activation = or i32 0, 0\n",
    );
    out.push_str(&storage_cut_fragment(validated, root_entry, 3, 103)?);
    out.push_str("  store i64 %n1_cut103_after, ptr %n1_logical_storage_ptr, align 8\n\
                  %n1_frame_growth = zext i1 %n1_frame_grows to i64\n\
                  %n1_frame_cap_after = add i64 %n1_frame_cap, %n1_frame_growth\n\
                  %n1_frame_len_after = add i64 %n1_frame_len, 1\n\
                  store i64 %n1_frame_cap_after, ptr %n1_frame_cap_ptr, align 8\n\
                  store i64 %n1_frame_len_after, ptr %n1_frame_len_ptr, align 8\n\
                  %n1_activation_before = load i32, ptr %n1_next_activation_ptr, align 4\n\
                  %n1_root_activation_full = icmp uge i32 %n1_activation_before, -2\n  br i1 %n1_root_activation_full, label %n1_internal_invalid, label %n1_root_activation_allocate\nn1_root_activation_allocate:\n  %n1_root_activation = add i32 %n1_activation_before, 1\n\
                  store i32 %n1_root_activation, ptr %n1_next_activation_ptr, align 4\n\
                  %n1_enter104_parent = or i32 0, 0\n\
                  %n1_enter104_child = or i32 %n1_root_activation, 0\n");
    out.push_str(&activation_enter_event_fragment(
        validated,
        root_entry,
        root_relation,
        4,
        104,
    )?);
    out.push_str("  %n1_task_len_first = load i64, ptr %n1_task_len_ptr, align 8\n\
                  %n1_task_cap_first = load i64, ptr %n1_task_cap_ptr, align 8\n\
                  %n1_task_first_grows = icmp eq i64 %n1_task_len_first, %n1_task_cap_first\n\
                  br i1 %n1_task_first_grows, label %n1_task_first_growth, label %n1_internal_invalid\n\
                n1_task_first_growth:\n\
                  %n1_storage105_current = load i64, ptr %n1_logical_storage_ptr, align 8\n\
                  %n1_storage105_growth = or i64 0, 136\n\
                  %n1_ev105_activation = or i32 %n1_root_activation, 0\n");
    out.push_str(&storage_cut_fragment(validated, root_entry, 5, 105)?);
    out.push_str(
        "  store i64 %n1_cut105_after, ptr %n1_logical_storage_ptr, align 8\n\
                  %n1_task_cap_after = add i64 %n1_task_cap_first, 1\n\
                  store i64 %n1_task_cap_after, ptr %n1_task_cap_ptr, align 8\n\
                  %n1_task_pushed = add i64 %n1_task_len_first, 1\n\
                  store i64 %n1_task_pushed, ptr %n1_task_len_ptr, align 8\n\
                  %n1_task_after_drive = sub i64 %n1_task_pushed, 1\n\
                  store i64 %n1_task_after_drive, ptr %n1_task_len_ptr, align 8\n",
    );
    Ok(out)
}

pub(super) fn short_initial_flow_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
) -> Result<String, &'static str> {
    let sites = super::short::select(validated)?;
    root_initial_flow_fragment(validated, sites.root_entry)
}

pub(super) fn wide_initial_flow_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
) -> Result<String, &'static str> {
    let sites = super::wide::select(validated)?;
    root_initial_flow_fragment(validated, sites.root_entry)
}

/// Continue with the selected root Return and its direct And suspension.
/// This fragment assumes the entry-flow allocas, but does not provide a full
/// root: all failed-cut suffixes, operand CFG, callee and terminal remain.
fn root_return_start_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    root_entry: usize,
    root_return: usize,
    child: usize,
) -> Result<String, &'static str> {
    use super::plan::{CutKind, EventKind, EventOperand};
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(super::plan::Backend::DirectLlvm) {
        return Err("wrong backend association");
    }
    let facts = plan.operations[root_return]
        .facts
        .as_ref()
        .ok_or("missing Return facts")?;
    if facts.template.len() < 4
        || facts.template[0].cut != Some(CutKind::Fuel)
        || facts.template[1].kind != EventKind::OpReached
        || facts.template[2].cut != Some(CutKind::LogicalStorage)
        || facts.template[3].kind != EventKind::OpSuspend
        || facts.template[3].child != Some(child)
        || facts.template[..4]
            .iter()
            .any(|step| step.activation != EventOperand::ActivationId)
    {
        return Err("unsupported Return entry template");
    }
    let incoming =
        super::plan::contained_relationship(plan, root_entry, root_entry, root_return, None)
            .map_err(|_| "missing Return relation")?;
    let mut out = String::from("  %n1_return_work_before = load i32, ptr %n1_next_work_ptr, align 4\n\
        %n1_return_work_full = icmp uge i32 %n1_return_work_before, -2\n  br i1 %n1_return_work_full, label %n1_internal_invalid, label %n1_return_work_allocate\nn1_return_work_allocate:\n  %n1_return_work = add i32 %n1_return_work_before, 1\n\
        store i32 %n1_return_work, ptr %n1_next_work_ptr, align 4\n\
        %n1_ev110_activation = or i32 %n1_root_activation, 0\n");
    out.push_str(&fuel_cut_event_fragment(validated, root_return, 0, 110)?);
    out.push_str(
        "  %n1_ev111_activation = or i32 %n1_root_activation, 0\n\
                  %n1_ev111_subject = or i32 %n1_return_work, 0\n\
                  %n1_ev111_parent_work = or i32 %n1_root_work, 0\n",
    );
    out.push_str(&reached_event_fragment(validated, incoming, 1, 111)?);
    out.push_str(&fuel_commit_fragment(validated, 110)?);
    out.push_str("  %n1_ret_task_len0 = load i64, ptr %n1_task_len_ptr, align 8\n\
                  %n1_ret_task_cap0 = load i64, ptr %n1_task_cap_ptr, align 8\n\
                  %n1_ret_first_room = icmp ult i64 %n1_ret_task_len0, %n1_ret_task_cap0\n\
                  br i1 %n1_ret_first_room, label %n1_ret_first_push, label %n1_internal_invalid\n\
                n1_ret_first_push:\n\
                  %n1_ret_task_len1 = add i64 %n1_ret_task_len0, 1\n\
                  store i64 %n1_ret_task_len1, ptr %n1_task_len_ptr, align 8\n\
                  %n1_ret_second_grows = icmp eq i64 %n1_ret_task_len1, %n1_ret_task_cap0\n\
                  br i1 %n1_ret_second_grows, label %n1_ret_second_growth, label %n1_internal_invalid\n\
                n1_ret_second_growth:\n\
                  %n1_storage112_current = load i64, ptr %n1_logical_storage_ptr, align 8\n\
                  %n1_storage112_growth = or i64 0, 136\n\
                  %n1_ev112_activation = or i32 %n1_root_activation, 0\n");
    out.push_str(&storage_cut_fragment(validated, root_return, 2, 112)?);
    out.push_str("  store i64 %n1_cut112_after, ptr %n1_logical_storage_ptr, align 8\n\
                  %n1_ret_task_cap1 = add i64 %n1_ret_task_cap0, 1\n\
                  store i64 %n1_ret_task_cap1, ptr %n1_task_cap_ptr, align 8\n\
                  %n1_ret_task_len2 = add i64 %n1_ret_task_len1, 1\n\
                  %n1_ret_task_after_select = sub i64 %n1_ret_task_len2, 1\n\
                  store i64 %n1_ret_task_after_select, ptr %n1_task_len_ptr, align 8\n\
                  %n1_and_work_before = load i32, ptr %n1_next_work_ptr, align 4\n\
                  %n1_and_work_full = icmp uge i32 %n1_and_work_before, -2\n  br i1 %n1_and_work_full, label %n1_internal_invalid, label %n1_and_work_allocate\nn1_and_work_allocate:\n  %n1_and_work = add i32 %n1_and_work_before, 1\n\
                  store i32 %n1_and_work, ptr %n1_next_work_ptr, align 4\n\
                  %n1_ev113_activation = or i32 %n1_root_activation, 0\n\
                  %n1_ev113_subject = or i32 %n1_return_work, 0\n\
                  %n1_ev113_child_work = or i32 %n1_and_work, 0\n");
    out.push_str(&suspend_event_fragment(validated, root_return, 3, 113)?);
    Ok(out)
}

pub(super) fn short_return_start_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
) -> Result<String, &'static str> {
    let sites = super::short::select(validated)?;
    root_return_start_fragment(validated, sites.root_entry, sites.root_return, sites.and)
}

pub(super) fn wide_return_start_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
) -> Result<String, &'static str> {
    let sites = super::wide::select(validated)?;
    Ok(
        root_return_start_fragment(validated, sites.root_entry, sites.root_return, sites.binary)?
            .replace("n1_and_work", "n1_binary_work"),
    )
}

/// Start the wide Binary and its left Call with actual work and task state.
pub(super) fn wide_binary_call_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
) -> Result<String, &'static str> {
    use super::plan::{CutKind, EventKind};
    let sites = super::wide::select(validated)?;
    let plan = validated.plan();
    let binary = plan.operations[sites.binary]
        .facts
        .as_ref()
        .ok_or("missing wide Binary")?;
    if binary.template.len() != 20
        || binary.template[0].cut != Some(CutKind::Fuel)
        || binary.template[1].kind != EventKind::OpReached
        || binary.template[2].cut != Some(CutKind::ExpressionDepth)
        || binary.template[3].cut != Some(CutKind::LogicalStorage)
        || binary.template[4].cut != Some(CutKind::LogicalStorage)
        || binary.template[5].kind != EventKind::OpSuspend
        || binary.template[5].child != Some(sites.call)
    {
        return Err("unsupported wide Binary prefix");
    }
    let incoming = super::plan::operand_relationship(plan, sites.root_return, 0)
        .map_err(|_| "missing Binary relation")?;
    if incoming.operation as usize != sites.binary {
        return Err("wide Binary relation mismatch");
    }
    let ret = &plan.operations[sites.root_return];
    let call = &plan.operations[sites.call];
    if call.function != ret.function
        || call.block != ret.block
        || call.origin_kind != ret.origin_kind
    {
        return Err("wide call task origin mismatch");
    }
    let origin = match ret.origin_kind {
        crate::mir::OriginKind::FunctionBoundary => 1u32,
        crate::mir::OriginKind::Statement => 2,
        crate::mir::OriginKind::If => 3,
        crate::mir::OriginKind::While => 4,
        _ => return Err("unsupported wide task origin"),
    };
    let ordinal = sites.call;
    let mut out = String::from("  %n1_ev120_activation = or i32 %n1_root_activation, 0\n");
    out.push_str(&fuel_cut_event_fragment(validated, sites.binary, 0, 120)?);
    out.push_str("  %n1_ev121_activation = or i32 %n1_root_activation, 0\n  %n1_ev121_subject = or i32 %n1_binary_work, 0\n  %n1_ev121_parent_work = or i32 %n1_return_work, 0\n");
    out.push_str(&reached_event_fragment(validated, incoming, 1, 121)?);
    out.push_str(&fuel_commit_fragment(validated, 120)?);
    out.push_str("  %n1_depth122_current = load i32, ptr %n1_expression_depth_ptr, align 4\n  %n1_ev122_activation = or i32 %n1_root_activation, 0\n");
    out.push_str(&depth_cut_fragment(validated, sites.binary, 2, 122)?);
    out.push_str("  %n1_wide_binary_depth = trunc i64 %n1_cut122_after to i32\n  store i32 %n1_wide_binary_depth, ptr %n1_expression_depth_ptr, align 4\n\
        %n1_wide_binary_tasks = load i64, ptr %n1_task_len_ptr, align 8\n\
        %n1_wide_binary_cap = load i64, ptr %n1_task_cap_ptr, align 8\n\
        %n1_wide_binary_space = icmp ult i64 %n1_wide_binary_tasks, %n1_wide_binary_cap\n\
        br i1 %n1_wide_binary_space, label %n1_wide_binary_first_push, label %n1_internal_invalid\n\
      n1_wide_binary_first_push:\n\
        %n1_wide_binary_pushed = add i64 %n1_wide_binary_tasks, 1\n\
        store i64 %n1_wide_binary_pushed, ptr %n1_task_len_ptr, align 8\n");
    for (template_index, site) in [(3, 123), (4, 124)] {
        out.push_str(&format!("  %n1_wide{site}_task_len = load i64, ptr %n1_task_len_ptr, align 8\n\
            %n1_wide{site}_task_cap = load i64, ptr %n1_task_cap_ptr, align 8\n\
            %n1_wide{site}_task_full = icmp eq i64 %n1_wide{site}_task_len, %n1_wide{site}_task_cap\n\
            br i1 %n1_wide{site}_task_full, label %n1_wide{site}_task_growth, label %n1_internal_invalid\n\
          n1_wide{site}_task_growth:\n\
            %n1_storage{site}_current = load i64, ptr %n1_logical_storage_ptr, align 8\n\
            %n1_storage{site}_growth = or i64 0, 136\n\
            %n1_ev{site}_activation = or i32 %n1_root_activation, 0\n"));
        out.push_str(&storage_cut_fragment(
            validated,
            sites.binary,
            template_index,
            site,
        )?);
        out.push_str(&format!(
            "  store i64 %n1_cut{site}_after, ptr %n1_logical_storage_ptr, align 8\n\
            %n1_wide{site}_new_cap = add i64 %n1_wide{site}_task_cap, 1\n\
            %n1_wide{site}_new_len = add i64 %n1_wide{site}_task_len, 1\n\
            store i64 %n1_wide{site}_new_cap, ptr %n1_task_cap_ptr, align 8\n\
            store i64 %n1_wide{site}_new_len, ptr %n1_task_len_ptr, align 8\n"
        ));
    }
    out.push_str(&format!("  %n1_wide_tasks_before_call = load i64, ptr %n1_task_len_ptr, align 8\n\
        %n1_wide_tasks_after_pop = sub i64 %n1_wide_tasks_before_call, 1\n\
        store i64 %n1_wide_tasks_after_pop, ptr %n1_task_len_ptr, align 8\n\
        %n1_wide_call_prior_work = load i32, ptr %n1_next_work_ptr, align 4\n\
        %n1_wide_call_work_exhausted = icmp uge i32 %n1_wide_call_prior_work, -2\n\
        br i1 %n1_wide_call_work_exhausted, label %n1_internal_invalid, label %n1_wide_call_allocate\n\
      n1_wide_call_allocate:\n\
        %n1_call{ordinal}_work = add i32 %n1_wide_call_prior_work, 1\n\
        store i32 %n1_call{ordinal}_work, ptr %n1_next_work_ptr, align 4\n\
        %n1_call{ordinal}_parent_work = or i32 %n1_binary_work, 0\n\
        %n1_call{ordinal}_activation = or i32 %n1_root_activation, 0\n\
        %n1_call{ordinal}_origin = or i32 0, {origin}\n\
        %n1_ev125_activation = or i32 %n1_root_activation, 0\n\
        %n1_ev125_subject = or i32 %n1_binary_work, 0\n\
        %n1_ev125_child_work = or i32 %n1_call{ordinal}_work, 0\n"));
    out.push_str(&suspend_event_fragment(validated, sites.binary, 5, 125)?);
    out.push_str(&wide_direct_call_fragment(validated)?);
    Ok(out)
}

/// Resume the wide Binary and evaluate its raw right operand. The rejected
/// storage edge precedes every publication and completion of that operand.
pub(super) fn wide_right_literal_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
) -> Result<String, &'static str> {
    use super::plan::{CutKind, EventKind, GenerationRule};
    let sites = super::wide::select(validated)?;
    let plan = validated.plan();
    let binary = plan.operations[sites.binary]
        .facts
        .as_ref()
        .ok_or("missing wide Binary")?;
    let call = plan.operations[sites.call]
        .facts
        .as_ref()
        .ok_or("missing wide Call")?;
    let right = plan.operations[sites.right]
        .facts
        .as_ref()
        .ok_or("missing wide right")?;
    if binary.template.len() != 20
        || binary.template[6].kind != EventKind::OpSuspend
        || binary.template[6].child != Some(sites.right)
        || call.template.len() != 5
        || call.template[4].kind != EventKind::OpComplete
        || right.template.len() != 7
        || right.template[0].cut != Some(CutKind::Fuel)
        || right.template[1].kind != EventKind::OpReached
        || right.template[2].cut != Some(CutKind::ExpressionDepth)
        || right.template[3].cut != Some(CutKind::LogicalStorage)
        || right.template[6].kind != EventKind::OpComplete
        || right.slots.len() != 1
        || right.slots[0].generation != GenerationRule::FirstForSemanticIdentity
    {
        return Err("unsupported wide right template");
    }
    let call_relation = super::plan::operand_relationship(plan, sites.binary, 0)
        .map_err(|_| "missing Call relation")?;
    let right_relation = super::plan::operand_relationship(plan, sites.binary, 1)
        .map_err(|_| "missing right relation")?;
    if call_relation.operation as usize != sites.call
        || right_relation.operation as usize != sites.right
    {
        return Err("wide operand relation mismatch");
    }
    let ordinal = sites.call;
    let mut out = format!("  %n1_ev130_activation = or i32 %n1_root_activation, 0\n  %n1_ev130_subject = or i32 %n1_call{ordinal}_work, 0\n  %n1_ev130_next_work = or i32 %n1_binary_work, 0\n");
    out.push_str(&complete_event_fragment(
        validated,
        sites.call,
        call_relation,
        4,
        130,
    )?);
    out.push_str(&scalar_slot_load(validated, sites.call, 0)?);
    out.push_str("  %n1_wide_after_call_depth = load i32, ptr %n1_expression_depth_ptr, align 4\n\
        %n1_wide_after_call_tasks = load i64, ptr %n1_task_len_ptr, align 8\n\
        %n1_wide_after_call_depth_ok = icmp ne i32 %n1_wide_after_call_depth, 0\n\
        %n1_wide_after_call_tasks_ok = icmp ne i64 %n1_wide_after_call_tasks, 0\n\
        %n1_wide_after_call_ok = and i1 %n1_wide_after_call_depth_ok, %n1_wide_after_call_tasks_ok\n\
        br i1 %n1_wide_after_call_ok, label %n1_wide_after_call_resume, label %n1_internal_invalid\n\
      n1_wide_after_call_resume:\n\
        %n1_wide_resumed_depth = sub i32 %n1_wide_after_call_depth, 1\n\
        %n1_wide_resumed_tasks = sub i64 %n1_wide_after_call_tasks, 1\n\
        store i32 %n1_wide_resumed_depth, ptr %n1_expression_depth_ptr, align 4\n\
        store i64 %n1_wide_resumed_tasks, ptr %n1_task_len_ptr, align 8\n\
        %n1_wide_right_prior_work = load i32, ptr %n1_next_work_ptr, align 4\n\
        %n1_wide_right_work_exhausted = icmp uge i32 %n1_wide_right_prior_work, -2\n\
        br i1 %n1_wide_right_work_exhausted, label %n1_internal_invalid, label %n1_wide_right_allocate\n\
      n1_wide_right_allocate:\n\
        %n1_wide_right_work = add i32 %n1_wide_right_prior_work, 1\n\
        store i32 %n1_wide_right_work, ptr %n1_next_work_ptr, align 4\n\
        %n1_ev131_activation = or i32 %n1_root_activation, 0\n  %n1_ev131_subject = or i32 %n1_binary_work, 0\n\
        %n1_ev131_child_work = or i32 %n1_wide_right_work, 0\n");
    out.push_str(&suspend_event_fragment(validated, sites.binary, 6, 131)?);
    out.push_str("  %n1_ev140_activation = or i32 %n1_root_activation, 0\n");
    out.push_str(&fuel_cut_event_fragment(validated, sites.right, 0, 140)?);
    out.push_str("  %n1_ev141_activation = or i32 %n1_root_activation, 0\n  %n1_ev141_subject = or i32 %n1_wide_right_work, 0\n  %n1_ev141_parent_work = or i32 %n1_binary_work, 0\n");
    out.push_str(&reached_event_fragment(validated, right_relation, 1, 141)?);
    out.push_str(&fuel_commit_fragment(validated, 140)?);
    out.push_str("  %n1_depth142_current = load i32, ptr %n1_expression_depth_ptr, align 4\n  %n1_ev142_activation = or i32 %n1_root_activation, 0\n");
    out.push_str(&depth_cut_fragment(validated, sites.right, 2, 142)?);
    out.push_str("  %n1_wide_right_depth = trunc i64 %n1_cut142_after to i32\n  store i32 %n1_wide_right_depth, ptr %n1_expression_depth_ptr, align 4\n\
        %n1_storage143_current = load i64, ptr %n1_logical_storage_ptr, align 8\n\
        %n1_wide_right_values = load i64, ptr %n1_value_len_ptr, align 8\n\
        %n1_wide_right_capacity = load i64, ptr %n1_value_cap_ptr, align 8\n\
        %n1_wide_right_grows = icmp eq i64 %n1_wide_right_values, %n1_wide_right_capacity\n\
        %n1_storage143_growth = select i1 %n1_wide_right_grows, i64 48, i64 0\n\
        %n1_ev143_activation = or i32 %n1_root_activation, 0\n");
    out.push_str(&storage_cut_fragment(validated, sites.right, 3, 143)?);
    out.push_str("  store i64 %n1_cut143_after, ptr %n1_logical_storage_ptr, align 8\n\
        %n1_wide_right_growth_bit = zext i1 %n1_wide_right_grows to i64\n\
        %n1_wide_right_new_capacity = add i64 %n1_wide_right_capacity, %n1_wide_right_growth_bit\n\
        %n1_wide_right_new_values = add i64 %n1_wide_right_values, 1\n\
        store i64 %n1_wide_right_new_capacity, ptr %n1_value_cap_ptr, align 8\n\
        store i64 %n1_wide_right_new_values, ptr %n1_value_len_ptr, align 8\n\
        %n1_slot144_generation = or i32 0, 1\n  %n1_slot144_activation = or i32 %n1_root_activation, 0\n");
    out.push_str(&slot_reserve_with_event_fragment(
        validated,
        sites.right,
        4,
        sites.right,
        0,
        144,
    )?);
    out.push_str(&scalar_fragment(validated, sites.right)?);
    out.push_str(&literal_with_event_fragment(
        validated,
        sites.right,
        0,
        5,
        145,
    )?);
    out.push_str("  %n1_ev146_activation = or i32 %n1_root_activation, 0\n  %n1_ev146_subject = or i32 %n1_wide_right_work, 0\n  %n1_ev146_next_work = or i32 %n1_binary_work, 0\n");
    out.push_str(&complete_event_fragment(
        validated,
        sites.right,
        right_relation,
        6,
        146,
    )?);
    out.push_str(
        "  %n1_wide_right_depth_before_leave = load i32, ptr %n1_expression_depth_ptr, align 4\n\
        %n1_wide_right_depth_ok = icmp ne i32 %n1_wide_right_depth_before_leave, 0\n\
        br i1 %n1_wide_right_depth_ok, label %n1_wide_right_leave, label %n1_internal_invalid\n\
      n1_wide_right_leave:\n\
        %n1_wide_right_depth_after_leave = sub i32 %n1_wide_right_depth_before_leave, 1\n\
        store i32 %n1_wide_right_depth_after_leave, ptr %n1_expression_depth_ptr, align 4\n",
    );
    Ok(out)
}

/// Resume Binary with its actual retained operands; scalar_fragment emits
/// signed widening of both operands before subtraction and the range branch.
pub(super) fn wide_arithmetic_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
) -> Result<String, &'static str> {
    let sites = super::wide::select(validated)?;
    let mut out = String::from(
        "  %n1_wide_binary_tasks_before = load i64, ptr %n1_task_len_ptr, align 8\n\
        %n1_wide_binary_values_before = load i64, ptr %n1_value_len_ptr, align 8\n\
        %n1_wide_binary_tasks_ok = icmp ne i64 %n1_wide_binary_tasks_before, 0\n\
        %n1_wide_binary_values_ok = icmp uge i64 %n1_wide_binary_values_before, 2\n\
        %n1_wide_binary_queue_ok = and i1 %n1_wide_binary_tasks_ok, %n1_wide_binary_values_ok\n\
        br i1 %n1_wide_binary_queue_ok, label %n1_wide_binary_pop, label %n1_internal_invalid\n\
      n1_wide_binary_pop:\n\
        %n1_wide_binary_tasks_after = sub i64 %n1_wide_binary_tasks_before, 1\n\
        %n1_wide_binary_values_after = sub i64 %n1_wide_binary_values_before, 2\n\
        store i64 %n1_wide_binary_tasks_after, ptr %n1_task_len_ptr, align 8\n\
        store i64 %n1_wide_binary_values_after, ptr %n1_value_len_ptr, align 8\n",
    );
    out.push_str(&scalar_fragment(validated, sites.binary)?);
    Ok(out)
}

/// Publish only the dynamically in-range Binary value before parent resume.
pub(super) fn wide_binary_success_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
) -> Result<String, &'static str> {
    use super::plan::{CutKind, EventKind, GenerationRule, SlotRole};
    let sites = super::wide::select(validated)?;
    let plan = validated.plan();
    let facts = plan.operations[sites.binary]
        .facts
        .as_ref()
        .ok_or("missing Binary facts")?;
    if facts.slots.len() != 2
        || facts.slots[0].role != SlotRole::Expression
        || facts.slots[0].generation != GenerationRule::FirstForSemanticIdentity
        || facts.template.len() != 20
        || facts.template[14].kind != EventKind::SlotWrite
        || facts.template[15].kind != EventKind::SlotWrite
        || facts.template[16].cut != Some(CutKind::LogicalStorage)
        || facts.template[17].kind != EventKind::SlotWrite
        || facts.template[18].kind != EventKind::SlotWrite
        || facts.template[19].kind != EventKind::OpComplete
    {
        return Err("unsupported wide success template");
    }
    let relation = super::plan::operand_relationship(plan, sites.root_return, 0)
        .map_err(|_| "missing Binary relation")?;
    let mut out =
        slot_vacate_with_event_fragment(validated, sites.binary, 14, sites.right, 0, 170)?;
    out.push_str(&slot_vacate_with_event_fragment(
        validated,
        sites.binary,
        15,
        sites.call,
        0,
        171,
    )?);
    out.push_str(
        "  %n1_storage172_current = load i64, ptr %n1_logical_storage_ptr, align 8\n\
        %n1_wide_result_values = load i64, ptr %n1_value_len_ptr, align 8\n\
        %n1_wide_result_capacity = load i64, ptr %n1_value_cap_ptr, align 8\n\
        %n1_wide_result_grows = icmp eq i64 %n1_wide_result_values, %n1_wide_result_capacity\n\
        %n1_storage172_growth = select i1 %n1_wide_result_grows, i64 48, i64 0\n\
        %n1_ev172_activation = or i32 %n1_root_activation, 0\n",
    );
    out.push_str(&storage_cut_fragment(validated, sites.binary, 16, 172)?);
    out.push_str("  store i64 %n1_cut172_after, ptr %n1_logical_storage_ptr, align 8\n\
        %n1_wide_result_growth_bit = zext i1 %n1_wide_result_grows to i64\n\
        %n1_wide_result_new_capacity = add i64 %n1_wide_result_capacity, %n1_wide_result_growth_bit\n\
        %n1_wide_result_new_values = add i64 %n1_wide_result_values, 1\n\
        store i64 %n1_wide_result_new_capacity, ptr %n1_value_cap_ptr, align 8\n\
        store i64 %n1_wide_result_new_values, ptr %n1_value_len_ptr, align 8\n\
        %n1_slot173_generation = or i32 0, 1\n  %n1_slot173_activation = or i32 %n1_root_activation, 0\n");
    out.push_str(&slot_reserve_with_event_fragment(
        validated,
        sites.binary,
        17,
        sites.binary,
        0,
        173,
    )?);
    out.push_str(&range_result_with_event_fragment(
        validated,
        sites.binary,
        0,
        18,
        174,
    )?);
    out.push_str("  %n1_ev175_activation = or i32 %n1_root_activation, 0\n  %n1_ev175_subject = or i32 %n1_binary_work, 0\n  %n1_ev175_next_work = or i32 %n1_return_work, 0\n");
    out.push_str(&complete_event_fragment(
        validated,
        sites.binary,
        relation,
        19,
        175,
    )?);
    out.push_str(
        "  %n1_wide_success_depth = load i32, ptr %n1_expression_depth_ptr, align 4\n\
        %n1_wide_success_depth_ok = icmp ne i32 %n1_wide_success_depth, 0\n\
        br i1 %n1_wide_success_depth_ok, label %n1_wide_success_leave, label %n1_internal_invalid\n\
      n1_wide_success_leave:\n\
        %n1_wide_success_depth_after = sub i32 %n1_wide_success_depth, 1\n\
        store i32 %n1_wide_success_depth_after, ptr %n1_expression_depth_ptr, align 4\n",
    );
    Ok(out)
}

/// Seal only the actual range-trap edge; the full root also requires the
/// separately validated successful-value and semantic-limit paths.
pub(super) fn wide_trap_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
) -> Result<String, &'static str> {
    use super::plan::{EventKind, GenerationRule, SlotRole};
    let sites = super::wide::select(validated)?;
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(super::plan::Backend::DirectLlvm) {
        return Err("wrong backend association");
    }
    let op = &plan.operations[sites.binary];
    let facts = op.facts.as_ref().ok_or("missing Binary facts")?;
    if facts.slots.len() != 2
        || facts.slots[1].role != SlotRole::TrapOperand
        || facts.slots[1].generation != GenerationRule::FirstForSemanticIdentity
        || facts.template.len() != 20
        || facts.template[7].kind != EventKind::SlotWrite
        || facts.template[8].kind != EventKind::SlotWrite
        || facts.template[9].kind != EventKind::SlotWrite
        || facts.template[10].kind != EventKind::SlotWrite
        || facts.template[11].kind != EventKind::RangeTrap
        || facts.template[12].kind != EventKind::ActivationLeave
        || facts.template[13].kind != EventKind::Terminal
    {
        return Err("unsupported wide trap template");
    }
    let function = u32::try_from(op.function.0).map_err(|_| "function overflow")?;
    let block = u32::try_from(op.block.0).map_err(|_| "block overflow")?;
    let origin = match op.origin_kind {
        crate::mir::OriginKind::FunctionBoundary => 1u32,
        crate::mir::OriginKind::Statement => 2,
        crate::mir::OriginKind::If => 3,
        crate::mir::OriginKind::While => 4,
        _ => return Err("unsupported wide trap origin"),
    };
    let mut out = format!("n1_trap{}:\n  %n1_slot160_generation = or i32 0, 1\n  %n1_slot160_activation = or i32 %n1_root_activation, 0\n", sites.binary);
    out.push_str(&slot_reserve_with_event_fragment(
        validated,
        sites.binary,
        7,
        sites.binary,
        1,
        160,
    )?);
    out.push_str(&trap_operand_with_event_fragment(
        validated,
        sites.binary,
        1,
        8,
        161,
    )?);
    out.push_str(&slot_vacate_with_event_fragment(
        validated,
        sites.binary,
        9,
        sites.right,
        0,
        162,
    )?);
    out.push_str(&slot_vacate_with_event_fragment(
        validated,
        sites.binary,
        10,
        sites.call,
        0,
        163,
    )?);
    out.push_str(&range_trap_event_fragment(
        validated,
        sites.binary,
        1,
        11,
        164,
    )?);
    out.push_str("  %n1_leave165_parent = or i32 0, 0\n  %n1_leave165_child = or i32 %n1_root_activation, 0\n");
    out.push_str(&activation_leave_event_fragment(
        validated,
        sites.binary,
        12,
        165,
    )?);
    out.push_str(
        "  %n1_wide_trap_frames = load i64, ptr %n1_frame_len_ptr, align 8\n\
        %n1_wide_trap_values = load i64, ptr %n1_value_len_ptr, align 8\n\
        %n1_wide_trap_tasks = load i64, ptr %n1_task_len_ptr, align 8\n\
        %n1_wide_trap_call_depth = load i32, ptr %n1_call_depth_ptr, align 4\n\
        %n1_wide_trap_expr_depth = load i32, ptr %n1_expression_depth_ptr, align 4\n\
        %n1_wide_trap_frames_fit = icmp eq i64 %n1_wide_trap_frames, 1\n\
        %n1_wide_trap_values_fit = icmp eq i64 %n1_wide_trap_values, 0\n\
        %n1_wide_trap_tasks_fit = icmp eq i64 %n1_wide_trap_tasks, 1\n\
        %n1_wide_trap_call_fit = icmp eq i32 %n1_wide_trap_call_depth, 1\n\
        %n1_wide_trap_expr_fit = icmp eq i32 %n1_wide_trap_expr_depth, 1\n\
        %n1_wide_trap_activation_fit = icmp eq i32 %n1_root_activation, 1\n\
        %n1_wide_trap_a = and i1 %n1_wide_trap_frames_fit, %n1_wide_trap_values_fit\n\
        %n1_wide_trap_b = and i1 %n1_wide_trap_tasks_fit, %n1_wide_trap_call_fit\n\
        %n1_wide_trap_c = and i1 %n1_wide_trap_expr_fit, %n1_wide_trap_activation_fit\n\
        %n1_wide_trap_ab = and i1 %n1_wide_trap_a, %n1_wide_trap_b\n\
        %n1_wide_trap_counts_fit = and i1 %n1_wide_trap_ab, %n1_wide_trap_c\n\
        br i1 %n1_wide_trap_counts_fit, label %n1_wide_trap_census, label %n1_internal_invalid\n\
      n1_wide_trap_census:\n\
        %n1_wide_trap_frames32 = trunc i64 %n1_wide_trap_frames to i32\n\
        %n1_wide_trap_values32 = trunc i64 %n1_wide_trap_values to i32\n",
    );
    for (name, index, value) in [
        ("function", 8, function.to_string()),
        ("block", 9, block.to_string()),
        ("origin", 10, origin.to_string()),
        ("frames", 28, "%n1_wide_trap_frames32".to_owned()),
        ("values", 29, "%n1_wide_trap_values32".to_owned()),
    ] {
        out.push_str(&format!("  %n1_wide_trap_{name}_ptr = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 0, i32 {index}\n  store i32 {value}, ptr %n1_wide_trap_{name}_ptr, align 4\n"));
    }
    out.push_str(&terminal_primary_fragment(validated, 166, 3)?);
    out.push_str("  %n1_ev166_activation = or i32 %n1_root_activation, 0\n");
    out.push_str(&terminal_event_fragment(validated, sites.binary, 13, 166)?);
    out.push_str(&evidence_seal_fragment(validated, 167)?);
    Ok(out)
}

/// Enter the And and schedule its original left operand using actual queue,
/// depth, work and storage counters. Remaining edges are emitted separately.
pub(super) fn short_and_start_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
) -> Result<String, &'static str> {
    use super::plan::{CutKind, EventKind, EventOperand};
    let sites = super::short::select(validated)?;
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(super::plan::Backend::DirectLlvm) {
        return Err("wrong backend association");
    }
    let facts = plan.operations[sites.and]
        .facts
        .as_ref()
        .ok_or("missing And facts")?;
    if facts.template.len() < 5
        || facts.template[0].cut != Some(CutKind::Fuel)
        || facts.template[1].kind != EventKind::OpReached
        || facts.template[2].cut != Some(CutKind::ExpressionDepth)
        || facts.template[3].cut != Some(CutKind::LogicalStorage)
        || facts.template[4].kind != EventKind::OpSuspend
        || facts.template[4].child != Some(sites.left_false)
        || facts.template[..5]
            .iter()
            .any(|step| step.activation != EventOperand::ActivationId)
    {
        return Err("unsupported And entry template");
    }
    let incoming = super::plan::operand_relationship(plan, sites.root_return, 0)
        .map_err(|_| "missing And relation")?;
    let mut out = String::from("  %n1_ev120_activation = or i32 %n1_root_activation, 0\n");
    out.push_str(&fuel_cut_event_fragment(validated, sites.and, 0, 120)?);
    out.push_str(
        "  %n1_ev121_activation = or i32 %n1_root_activation, 0\n\
                  %n1_ev121_subject = or i32 %n1_and_work, 0\n\
                  %n1_ev121_parent_work = or i32 %n1_return_work, 0\n",
    );
    out.push_str(&reached_event_fragment(validated, incoming, 1, 121)?);
    out.push_str(&fuel_commit_fragment(validated, 120)?);
    out.push_str(
        "  %n1_depth122_current = load i32, ptr %n1_expression_depth_ptr, align 4\n\
                  %n1_ev122_activation = or i32 %n1_root_activation, 0\n",
    );
    out.push_str(&depth_cut_fragment(validated, sites.and, 2, 122)?);
    out.push_str("  %n1_and_depth = trunc i64 %n1_cut122_after to i32\n\
                  store i32 %n1_and_depth, ptr %n1_expression_depth_ptr, align 4\n\
                  %n1_and_task_len0 = load i64, ptr %n1_task_len_ptr, align 8\n\
                  %n1_and_task_cap0 = load i64, ptr %n1_task_cap_ptr, align 8\n\
                  %n1_and_first_room = icmp ult i64 %n1_and_task_len0, %n1_and_task_cap0\n\
                  br i1 %n1_and_first_room, label %n1_and_first_push, label %n1_internal_invalid\n\
                n1_and_first_push:\n\
                  %n1_and_task_len1 = add i64 %n1_and_task_len0, 1\n\
                  store i64 %n1_and_task_len1, ptr %n1_task_len_ptr, align 8\n\
                  %n1_and_second_grows = icmp eq i64 %n1_and_task_len1, %n1_and_task_cap0\n\
                  br i1 %n1_and_second_grows, label %n1_and_second_growth, label %n1_internal_invalid\n\
                n1_and_second_growth:\n\
                  %n1_storage123_current = load i64, ptr %n1_logical_storage_ptr, align 8\n\
                  %n1_storage123_growth = or i64 0, 136\n\
                  %n1_ev123_activation = or i32 %n1_root_activation, 0\n");
    out.push_str(&storage_cut_fragment(validated, sites.and, 3, 123)?);
    out.push_str("  store i64 %n1_cut123_after, ptr %n1_logical_storage_ptr, align 8\n\
                  %n1_and_task_cap1 = add i64 %n1_and_task_cap0, 1\n\
                  store i64 %n1_and_task_cap1, ptr %n1_task_cap_ptr, align 8\n\
                  %n1_and_task_len2 = add i64 %n1_and_task_len1, 1\n\
                  %n1_and_task_after_select = sub i64 %n1_and_task_len2, 1\n\
                  store i64 %n1_and_task_after_select, ptr %n1_task_len_ptr, align 8\n\
                  %n1_lhs_work_before = load i32, ptr %n1_next_work_ptr, align 4\n\
                  %n1_lhs_work_full = icmp uge i32 %n1_lhs_work_before, -2\n  br i1 %n1_lhs_work_full, label %n1_internal_invalid, label %n1_lhs_work_allocate\nn1_lhs_work_allocate:\n  %n1_lhs_work = add i32 %n1_lhs_work_before, 1\n\
                  store i32 %n1_lhs_work, ptr %n1_next_work_ptr, align 4\n\
                  %n1_ev124_activation = or i32 %n1_root_activation, 0\n\
                  %n1_ev124_subject = or i32 %n1_and_work, 0\n\
                  %n1_ev124_child_work = or i32 %n1_lhs_work, 0\n");
    out.push_str(&suspend_event_fragment(validated, sites.and, 4, 124)?);
    Ok(out)
}

/// Evaluate the actual left literal, branch on its committed Bool row and
/// complete only the short edge. The RHS label and Return join remain caller
/// duties; this fragment is not a complete executable product.
fn short_literal_and_false_for_branch(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    branch: &str,
) -> Result<String, &'static str> {
    use super::plan::{CutKind, EventKind, EventOperand};
    let sites = super::short::select(validated)?;
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(super::plan::Backend::DirectLlvm) {
        return Err("wrong backend association");
    }
    let lhs = plan.operations[sites.left_false]
        .facts
        .as_ref()
        .ok_or("missing literal facts")?;
    let and = plan.operations[sites.and]
        .facts
        .as_ref()
        .ok_or("missing And facts")?;
    if lhs.slots.len() != 1
        || and.slots.len() != 1
        || lhs.template.len() < 7
        || and.template.len() < 11
        || lhs.template[0].cut != Some(CutKind::Fuel)
        || lhs.template[1].kind != EventKind::OpReached
        || lhs.template[2].cut != Some(CutKind::ExpressionDepth)
        || lhs.template[3].cut != Some(CutKind::LogicalStorage)
        || lhs.template[6].kind != EventKind::OpComplete
        || and.template[6].kind != EventKind::ShortCircuit
        || and.template[7].cut != Some(CutKind::LogicalStorage)
        || and.template[10].kind != EventKind::OpComplete
        || lhs
            .template
            .iter()
            .chain(and.template[5..].iter())
            .any(|step| step.activation != EventOperand::ActivationId)
    {
        return Err("unsupported short-edge template");
    }
    let lhs_relation = super::plan::operand_relationship(plan, sites.and, 0)
        .map_err(|_| "missing lhs relation")?;
    let and_relation = super::plan::operand_relationship(plan, sites.root_return, 0)
        .map_err(|_| "missing And relation")?;
    let mut out = String::from("  %n1_ev130_activation = or i32 %n1_root_activation, 0\n");
    out.push_str(&fuel_cut_event_fragment(
        validated,
        sites.left_false,
        0,
        130,
    )?);
    out.push_str(
        "  %n1_ev131_activation = or i32 %n1_root_activation, 0\n\
                  %n1_ev131_subject = or i32 %n1_lhs_work, 0\n\
                  %n1_ev131_parent_work = or i32 %n1_and_work, 0\n",
    );
    out.push_str(&reached_event_fragment(validated, lhs_relation, 1, 131)?);
    out.push_str(&fuel_commit_fragment(validated, 130)?);
    out.push_str(
        "  %n1_depth132_current = load i32, ptr %n1_expression_depth_ptr, align 4\n\
                  %n1_ev132_activation = or i32 %n1_root_activation, 0\n",
    );
    out.push_str(&depth_cut_fragment(validated, sites.left_false, 2, 132)?);
    out.push_str(
        "  %n1_lhs_depth = trunc i64 %n1_cut132_after to i32\n\
                  store i32 %n1_lhs_depth, ptr %n1_expression_depth_ptr, align 4\n\
                  %n1_storage133_current = load i64, ptr %n1_logical_storage_ptr, align 8\n\
                  %n1_lhs_value_len0 = load i64, ptr %n1_value_len_ptr, align 8\n\
                  %n1_lhs_value_cap0 = load i64, ptr %n1_value_cap_ptr, align 8\n\
                  %n1_lhs_value_grows = icmp eq i64 %n1_lhs_value_len0, %n1_lhs_value_cap0\n\
                  %n1_storage133_growth = select i1 %n1_lhs_value_grows, i64 48, i64 0\n\
                  %n1_ev133_activation = or i32 %n1_root_activation, 0\n",
    );
    out.push_str(&storage_cut_fragment(validated, sites.left_false, 3, 133)?);
    out.push_str(
        "  store i64 %n1_cut133_after, ptr %n1_logical_storage_ptr, align 8\n\
                  %n1_lhs_value_delta = zext i1 %n1_lhs_value_grows to i64\n\
                  %n1_lhs_value_cap1 = add i64 %n1_lhs_value_cap0, %n1_lhs_value_delta\n\
                  %n1_lhs_value_len1 = add i64 %n1_lhs_value_len0, 1\n\
                  store i64 %n1_lhs_value_cap1, ptr %n1_value_cap_ptr, align 8\n\
                  store i64 %n1_lhs_value_len1, ptr %n1_value_len_ptr, align 8\n\
                  %n1_lhs_generation_ptr = alloca i32, align 4\n\
                  store i32 0, ptr %n1_lhs_generation_ptr, align 4\n\
                  %n1_lhs_generation_before = load i32, ptr %n1_lhs_generation_ptr, align 4\n\
                  %n1_slot134_generation = add i32 %n1_lhs_generation_before, 1\n\
                  store i32 %n1_slot134_generation, ptr %n1_lhs_generation_ptr, align 4\n\
                  %n1_slot134_activation = or i32 %n1_root_activation, 0\n",
    );
    out.push_str(&slot_reserve_with_event_fragment(
        validated,
        sites.left_false,
        4,
        sites.left_false,
        0,
        134,
    )?);
    out.push_str(&scalar_fragment(validated, sites.left_false)?);
    out.push_str(&literal_with_event_fragment(
        validated,
        sites.left_false,
        0,
        5,
        135,
    )?);
    out.push_str(
        "  %n1_ev136_activation = or i32 %n1_root_activation, 0\n\
                  %n1_ev136_subject = or i32 %n1_lhs_work, 0\n\
                  %n1_ev136_next_work = or i32 %n1_and_work, 0\n",
    );
    out.push_str(&complete_event_fragment(
        validated,
        sites.left_false,
        lhs_relation,
        6,
        136,
    )?);
    out.push_str(
        "  %n1_after_lhs_depth = load i32, ptr %n1_expression_depth_ptr, align 4\n\
                  %n1_after_lhs_tasks = load i64, ptr %n1_task_len_ptr, align 8\n\
                  %n1_after_lhs_values = load i64, ptr %n1_value_len_ptr, align 8\n\
                  %n1_after_lhs_depth_ok = icmp ne i32 %n1_after_lhs_depth, 0\n\
                  %n1_after_lhs_tasks_ok = icmp ne i64 %n1_after_lhs_tasks, 0\n\
                  %n1_after_lhs_values_ok = icmp ne i64 %n1_after_lhs_values, 0\n\
                  %n1_after_lhs_ok1 = and i1 %n1_after_lhs_depth_ok, %n1_after_lhs_tasks_ok\n\
                  %n1_after_lhs_ok = and i1 %n1_after_lhs_ok1, %n1_after_lhs_values_ok\n\
                  br i1 %n1_after_lhs_ok, label %n1_after_lhs_pop, label %n1_internal_invalid\n\
                n1_after_lhs_pop:\n\
                  %n1_after_lhs_depth1 = sub i32 %n1_after_lhs_depth, 1\n\
                  %n1_after_lhs_tasks1 = sub i64 %n1_after_lhs_tasks, 1\n\
                  %n1_after_lhs_values1 = sub i64 %n1_after_lhs_values, 1\n\
                  store i32 %n1_after_lhs_depth1, ptr %n1_expression_depth_ptr, align 4\n\
                  store i64 %n1_after_lhs_tasks1, ptr %n1_task_len_ptr, align 8\n\
                  store i64 %n1_after_lhs_values1, ptr %n1_value_len_ptr, align 8\n",
    );
    out.push_str(branch);
    out.push_str(&format!("n1_and_short{}:\n", sites.and));
    out.push_str(&slot_vacate_with_event_fragment(
        validated,
        sites.and,
        5,
        sites.left_false,
        0,
        137,
    )?);
    out.push_str("  %n1_ev138_activation = or i32 %n1_root_activation, 0\n");
    out.push_str(&short_circuit_event_fragment(validated, sites.and, 6, 138)?);
    out.push_str(&short_result_fragment(validated, sites.and)?);
    out.push_str(
        "  %n1_storage140_current = load i64, ptr %n1_logical_storage_ptr, align 8\n\
                  %n1_and_value_len0 = load i64, ptr %n1_value_len_ptr, align 8\n\
                  %n1_and_value_cap0 = load i64, ptr %n1_value_cap_ptr, align 8\n\
                  %n1_and_value_grows = icmp eq i64 %n1_and_value_len0, %n1_and_value_cap0\n\
                  %n1_storage140_growth = select i1 %n1_and_value_grows, i64 48, i64 0\n\
                  %n1_ev140_activation = or i32 %n1_root_activation, 0\n",
    );
    out.push_str(&storage_cut_fragment(validated, sites.and, 7, 140)?);
    out.push_str(
        "  store i64 %n1_cut140_after, ptr %n1_logical_storage_ptr, align 8\n\
                  %n1_and_value_delta = zext i1 %n1_and_value_grows to i64\n\
                  %n1_and_value_cap1 = add i64 %n1_and_value_cap0, %n1_and_value_delta\n\
                  %n1_and_value_len1 = add i64 %n1_and_value_len0, 1\n\
                  store i64 %n1_and_value_cap1, ptr %n1_value_cap_ptr, align 8\n\
                  store i64 %n1_and_value_len1, ptr %n1_value_len_ptr, align 8\n\
                  %n1_and_generation_ptr = alloca i32, align 4\n\
                  store i32 0, ptr %n1_and_generation_ptr, align 4\n\
                  %n1_and_generation_before = load i32, ptr %n1_and_generation_ptr, align 4\n\
                  %n1_slot141_generation = add i32 %n1_and_generation_before, 1\n\
                  store i32 %n1_slot141_generation, ptr %n1_and_generation_ptr, align 4\n\
                  %n1_slot141_activation = or i32 %n1_root_activation, 0\n",
    );
    out.push_str(&slot_reserve_with_event_fragment(
        validated, sites.and, 8, sites.and, 0, 141,
    )?);
    out.push_str(&bool_result_with_event_fragment(
        validated, sites.and, 0, 9, 142,
    )?);
    out.push_str(
        "  %n1_ev143_activation = or i32 %n1_root_activation, 0\n\
                  %n1_ev143_subject = or i32 %n1_and_work, 0\n\
                  %n1_ev143_next_work = or i32 %n1_return_work, 0\n",
    );
    out.push_str(&complete_event_fragment(
        validated,
        sites.and,
        and_relation,
        10,
        143,
    )?);
    out.push_str("  %n1_after_and_depth = load i32, ptr %n1_expression_depth_ptr, align 4\n\
                  %n1_after_and_depth_ok = icmp ne i32 %n1_after_and_depth, 0\n\
                  br i1 %n1_after_and_depth_ok, label %n1_after_and_pop, label %n1_internal_invalid\n\
                n1_after_and_pop:\n\
                  %n1_after_and_depth1 = sub i32 %n1_after_and_depth, 1\n\
                  store i32 %n1_after_and_depth1, ptr %n1_expression_depth_ptr, align 4\n");
    Ok(out)
}

pub(super) fn short_literal_and_false_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
) -> Result<String, &'static str> {
    let sites = super::short::select(validated)?;
    let branch = short_circuit_branch(validated, sites.and)?;
    short_literal_and_false_for_branch(validated, &branch)
}

/// Control-only branch defect. Its distinct sealed descriptor is mandatory;
/// the actual false value and subsequent RHS execution remain real evidence.
pub(super) fn short_rhs_control_literal_fragment<'p, 'a>(
    validated: &super::plan::ValidatedPlan<'p, 'a>,
    product: &super::plan::PlannedProduct<'p, 'a>,
) -> Result<String, &'static str> {
    let sites = super::short::select(validated)?;
    product
        .require_entry(validated, super::plan::ProductEntry::ShortRhsControl)
        .map_err(|_| "wrong control entry")?;
    let branch = short_circuit_branch(validated, sites.and)?;
    let original = format!(
        "label %n1_and_rhs{}, label %n1_and_short{}",
        sites.and, sites.and
    );
    let defect = format!(
        "label %n1_and_short{}, label %n1_and_rhs{}",
        sites.and, sites.and
    );
    if branch.matches(&original).count() != 1 {
        return Err("unexpected short branch shape");
    }
    let faulty = branch.replacen(&original, &defect, 1);
    short_literal_and_false_for_branch(validated, &faulty)
}

/// Generate actual And->RHS evaluation through its direct Step call. Reaching
/// this true-branch body after false is the separately bound control fault.
fn short_rhs_call_for_entry<'p, 'a>(
    validated: &super::plan::ValidatedPlan<'p, 'a>,
    product: &super::plan::PlannedProduct<'p, 'a>,
    entry: super::plan::ProductEntry,
) -> Result<String, &'static str> {
    use super::plan::{
        CutKind, EventCondition, EventKind, EventOperand, GenerationRule, ProductEntry,
        SuspensionReason,
    };
    product
        .require_entry(validated, entry)
        .map_err(|_| "wrong RHS entry")?;
    let sites = super::short::select(validated)?;
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(super::plan::Backend::DirectLlvm) {
        return Err("wrong backend association");
    }
    let eq = plan.operations[sites.equality]
        .facts
        .as_ref()
        .ok_or("missing RHS equality")?;
    let call = plan.operations[sites.step_call]
        .facts
        .as_ref()
        .ok_or("missing RHS call")?;
    let arg = plan.operations[sites.step_argument]
        .facts
        .as_ref()
        .ok_or("missing RHS argument")?;
    if eq.template.len() != 13
        || eq.template[0].cut != Some(CutKind::Fuel)
        || eq.template[2].cut != Some(CutKind::ExpressionDepth)
        || eq.template[3].cut != Some(CutKind::LogicalStorage)
        || eq.template[5].kind != EventKind::OpSuspend
        || eq.template[5].child != Some(sites.step_call)
        || call.template.len() != 7
        || call.template[0].cut != Some(CutKind::Fuel)
        || call.template[2].cut != Some(CutKind::ExpressionDepth)
        || call.template[3].cut != Some(CutKind::LogicalStorage)
        || call.template[4].kind != EventKind::OpSuspend
        || call.template[4].child != Some(sites.step_argument)
        || call.template[5].kind != EventKind::OpSuspend
        || call.template[5].child != Some(sites.step_entry)
        || arg.template.len() != 7
        || arg.template[0].cut != Some(CutKind::Fuel)
        || arg.template[2].cut != Some(CutKind::ExpressionDepth)
        || arg.template[3].cut != Some(CutKind::LogicalStorage)
        || arg.slots.len() != 1
        || arg.slots[0].generation != GenerationRule::FirstForSemanticIdentity
    {
        return Err("unsupported RHS control closure");
    }
    let eq_relation = super::plan::operand_relationship(plan, sites.and, 1)
        .map_err(|_| "missing RHS relation")?;
    let call_relation = super::plan::operand_relationship(plan, sites.equality, 0)
        .map_err(|_| "missing call relation")?;
    let arg_relation = super::plan::operand_relationship(plan, sites.step_call, 0)
        .map_err(|_| "missing argument relation")?;
    if eq_relation.operation as usize != sites.equality
        || call_relation.operation as usize != sites.step_call
        || arg_relation.operation as usize != sites.step_argument
    {
        return Err("wrong RHS relation");
    }
    let and = u32::try_from(sites.and).map_err(|_| "And overflow")?;
    let rhs = u32::try_from(sites.equality).map_err(|_| "RHS overflow")?;
    let suspension = match entry {
        ProductEntry::Normal => super::plan::short_rhs_structural_suspend(validated, sites.and),
        ProductEntry::ShortRhsControl => {
            super::plan::short_rhs_fault_suspend(validated, product, sites.and)
        }
    }
    .map_err(|_| "invalid RHS source binding")?;
    if suspension.kind != EventKind::OpSuspend
        || suspension.condition != EventCondition::OnSuccess
        || suspension.cut.is_some()
        || suspension.child != Some(sites.equality)
        || suspension.suspension_reason != Some(SuspensionReason::Control)
        || suspension.completion.is_some()
        || suspension.source_slot.is_some()
        || suspension.destination_slot.is_some()
        || suspension.transfer.is_some()
        || suspension.slot_action.is_some()
        || suspension.growth_component.is_some()
        || suspension.activation != EventOperand::ActivationId
        || suspension.subject != EventOperand::WorkId
        || suspension.payload0
            != EventOperand::Pack32(
                Box::new(EventOperand::ChildWorkId),
                Box::new(EventOperand::Constant(u64::from(rhs))),
            )
        || suspension.payload1
            != EventOperand::Pack32(
                Box::new(EventOperand::Constant(u64::from(and))),
                Box::new(EventOperand::Constant(3)),
            )
    {
        return Err("RHS suspension binding mismatch");
    }
    let function =
        u32::try_from(plan.operations[sites.and].function.0).map_err(|_| "function overflow")?;
    let block = u32::try_from(plan.operations[sites.and].block.0).map_err(|_| "block overflow")?;
    let origin = match plan.operations[sites.root_return].origin_kind {
        crate::mir::OriginKind::FunctionBoundary => 1u32,
        crate::mir::OriginKind::Statement => 2,
        crate::mir::OriginKind::If => 3,
        crate::mir::OriginKind::While => 4,
        _ => return Err("unsupported RHS task origin"),
    };
    let ordinal = sites.step_call;
    let mut out = format!("n1_and_rhs{and}:\n");
    out.push_str(&slot_vacate_with_event_fragment(
        validated,
        sites.and,
        5,
        sites.left_false,
        0,
        178,
    )?);
    out.push_str("  %n1_fault_tasks = load i64, ptr %n1_task_len_ptr, align 8\n\
        %n1_fault_task_cap = load i64, ptr %n1_task_cap_ptr, align 8\n\
        %n1_fault_task_room = icmp ult i64 %n1_fault_tasks, %n1_fault_task_cap\n\
        br i1 %n1_fault_task_room, label %n1_fault_rhs_push, label %n1_internal_invalid\n\
      n1_fault_rhs_push:\n\
        %n1_fault_pushed = add i64 %n1_fault_tasks, 1\n  store i64 %n1_fault_pushed, ptr %n1_task_len_ptr, align 8\n\
        store i64 %n1_fault_tasks, ptr %n1_task_len_ptr, align 8\n\
        %n1_fault_prev_work = load i32, ptr %n1_next_work_ptr, align 4\n\
        %n1_fault_work_full = icmp uge i32 %n1_fault_prev_work, -2\n\
        br i1 %n1_fault_work_full, label %n1_internal_invalid, label %n1_fault_rhs_allocate\n\
      n1_fault_rhs_allocate:\n\
        %n1_rhs_work = add i32 %n1_fault_prev_work, 1\n  store i32 %n1_rhs_work, ptr %n1_next_work_ptr, align 4\n\
        %n1_ev180_activation = or i32 %n1_root_activation, 0\n  %n1_ev180_subject = or i32 %n1_and_work, 0\n\
        %n1_fault_rhs64 = zext i32 %n1_rhs_work to i64\n");
    let target = u64::from(rhs) << 32;
    let continuation = u64::from(and) | (3u64 << 32);
    out.push_str(&format!("  %n1_ev180_payload0 = or i64 %n1_fault_rhs64, {target}\n  %n1_ev180_payload1 = or i64 0, {continuation}\n"));
    out.push_str(&event_fragment(180, 3, function, block, and));
    out.push_str("  %n1_ev190_activation = or i32 %n1_root_activation, 0\n");
    out.push_str(&fuel_cut_event_fragment(validated, sites.equality, 0, 190)?);
    out.push_str("  %n1_ev191_activation = or i32 %n1_root_activation, 0\n  %n1_ev191_subject = or i32 %n1_rhs_work, 0\n  %n1_ev191_parent_work = or i32 %n1_and_work, 0\n");
    out.push_str(&reached_event_fragment(validated, eq_relation, 1, 191)?);
    out.push_str(&fuel_commit_fragment(validated, 190)?);
    out.push_str("  %n1_depth192_current = load i32, ptr %n1_expression_depth_ptr, align 4\n  %n1_ev192_activation = or i32 %n1_root_activation, 0\n");
    out.push_str(&depth_cut_fragment(validated, sites.equality, 2, 192)?);
    out.push_str("  %n1_rhs_depth = trunc i64 %n1_cut192_after to i32\n  store i32 %n1_rhs_depth, ptr %n1_expression_depth_ptr, align 4\n\
        %n1_eq_tasks = load i64, ptr %n1_task_len_ptr, align 8\n  %n1_eq_cap = load i64, ptr %n1_task_cap_ptr, align 8\n\
        %n1_eq_cap_ok = icmp uge i64 %n1_eq_cap, 2\n  %n1_eq_expected_tasks = sub i64 %n1_eq_cap, 2\n\
        %n1_eq_tasks_ok = icmp eq i64 %n1_eq_tasks, %n1_eq_expected_tasks\n  %n1_eq_push_ok = and i1 %n1_eq_cap_ok, %n1_eq_tasks_ok\n\
        br i1 %n1_eq_push_ok, label %n1_eq_two_pushes, label %n1_internal_invalid\n\
      n1_eq_two_pushes:\n\
        %n1_eq_pushed = add i64 %n1_eq_tasks, 2\n  store i64 %n1_eq_pushed, ptr %n1_task_len_ptr, align 8\n\
        %n1_storage193_current = load i64, ptr %n1_logical_storage_ptr, align 8\n  %n1_storage193_growth = or i64 0, 136\n\
        %n1_ev193_activation = or i32 %n1_root_activation, 0\n");
    out.push_str(&storage_cut_fragment(validated, sites.equality, 3, 193)?);
    out.push_str(&format!("  store i64 %n1_cut193_after, ptr %n1_logical_storage_ptr, align 8\n\
        %n1_eq_new_cap = add i64 %n1_eq_cap, 1\n  store i64 %n1_eq_new_cap, ptr %n1_task_cap_ptr, align 8\n\
        %n1_eq_third_push = add i64 %n1_eq_pushed, 1\n  store i64 %n1_eq_third_push, ptr %n1_task_len_ptr, align 8\n\
        store i64 %n1_eq_pushed, ptr %n1_task_len_ptr, align 8\n\
        %n1_rhs_call_prev = load i32, ptr %n1_next_work_ptr, align 4\n  %n1_rhs_call_full = icmp uge i32 %n1_rhs_call_prev, -2\n\
        br i1 %n1_rhs_call_full, label %n1_internal_invalid, label %n1_rhs_call_allocate\n\
      n1_rhs_call_allocate:\n\
        %n1_call{ordinal}_work = add i32 %n1_rhs_call_prev, 1\n  store i32 %n1_call{ordinal}_work, ptr %n1_next_work_ptr, align 4\n\
        %n1_call{ordinal}_parent_work = or i32 %n1_rhs_work, 0\n  %n1_call{ordinal}_activation = or i32 %n1_root_activation, 0\n\
        %n1_call{ordinal}_origin = or i32 0, {origin}\n  %n1_ev194_activation = or i32 %n1_root_activation, 0\n\
        %n1_ev194_subject = or i32 %n1_rhs_work, 0\n  %n1_ev194_child_work = or i32 %n1_call{ordinal}_work, 0\n"));
    out.push_str(&suspend_event_fragment(validated, sites.equality, 5, 194)?);
    out.push_str("  %n1_ev200_activation = or i32 %n1_root_activation, 0\n");
    out.push_str(&fuel_cut_event_fragment(
        validated,
        sites.step_call,
        0,
        200,
    )?);
    out.push_str(&format!("  %n1_ev201_activation = or i32 %n1_root_activation, 0\n  %n1_ev201_subject = or i32 %n1_call{ordinal}_work, 0\n  %n1_ev201_parent_work = or i32 %n1_rhs_work, 0\n"));
    out.push_str(&reached_event_fragment(validated, call_relation, 1, 201)?);
    out.push_str(&fuel_commit_fragment(validated, 200)?);
    out.push_str("  %n1_depth202_current = load i32, ptr %n1_expression_depth_ptr, align 4\n  %n1_ev202_activation = or i32 %n1_root_activation, 0\n");
    out.push_str(&depth_cut_fragment(validated, sites.step_call, 2, 202)?);
    out.push_str("  %n1_rhs_call_depth = trunc i64 %n1_cut202_after to i32\n  store i32 %n1_rhs_call_depth, ptr %n1_expression_depth_ptr, align 4\n\
        %n1_rhs_call_tasks = load i64, ptr %n1_task_len_ptr, align 8\n  %n1_rhs_call_cap = load i64, ptr %n1_task_cap_ptr, align 8\n\
        %n1_rhs_call_room = icmp ult i64 %n1_rhs_call_tasks, %n1_rhs_call_cap\n\
        br i1 %n1_rhs_call_room, label %n1_rhs_call_push, label %n1_internal_invalid\n\
      n1_rhs_call_push:\n\
        %n1_rhs_call_pushed = add i64 %n1_rhs_call_tasks, 1\n  store i64 %n1_rhs_call_pushed, ptr %n1_task_len_ptr, align 8\n\
        %n1_rhs_call_full_cap = icmp eq i64 %n1_rhs_call_pushed, %n1_rhs_call_cap\n\
        br i1 %n1_rhs_call_full_cap, label %n1_rhs_call_growth, label %n1_internal_invalid\n\
      n1_rhs_call_growth:\n\
        %n1_storage203_current = load i64, ptr %n1_logical_storage_ptr, align 8\n  %n1_storage203_growth = or i64 0, 136\n\
        %n1_ev203_activation = or i32 %n1_root_activation, 0\n");
    out.push_str(&storage_cut_fragment(validated, sites.step_call, 3, 203)?);
    out.push_str(&format!("  store i64 %n1_cut203_after, ptr %n1_logical_storage_ptr, align 8\n\
        %n1_rhs_call_new_cap = add i64 %n1_rhs_call_cap, 1\n  store i64 %n1_rhs_call_new_cap, ptr %n1_task_cap_ptr, align 8\n\
        %n1_rhs_call_second = add i64 %n1_rhs_call_pushed, 1\n  store i64 %n1_rhs_call_second, ptr %n1_task_len_ptr, align 8\n\
        store i64 %n1_rhs_call_pushed, ptr %n1_task_len_ptr, align 8\n\
        %n1_arg_prev = load i32, ptr %n1_next_work_ptr, align 4\n  %n1_arg_full = icmp uge i32 %n1_arg_prev, -2\n\
        br i1 %n1_arg_full, label %n1_internal_invalid, label %n1_arg_allocate\n\
      n1_arg_allocate:\n\
        %n1_arg_work = add i32 %n1_arg_prev, 1\n  store i32 %n1_arg_work, ptr %n1_next_work_ptr, align 4\n\
        %n1_ev204_activation = or i32 %n1_root_activation, 0\n  %n1_ev204_subject = or i32 %n1_call{ordinal}_work, 0\n\
        %n1_ev204_child_work = or i32 %n1_arg_work, 0\n"));
    out.push_str(&suspend_event_fragment(validated, sites.step_call, 4, 204)?);
    out.push_str("  %n1_ev210_activation = or i32 %n1_root_activation, 0\n");
    out.push_str(&fuel_cut_event_fragment(
        validated,
        sites.step_argument,
        0,
        210,
    )?);
    out.push_str(&format!("  %n1_ev211_activation = or i32 %n1_root_activation, 0\n  %n1_ev211_subject = or i32 %n1_arg_work, 0\n  %n1_ev211_parent_work = or i32 %n1_call{ordinal}_work, 0\n"));
    out.push_str(&reached_event_fragment(validated, arg_relation, 1, 211)?);
    out.push_str(&fuel_commit_fragment(validated, 210)?);
    out.push_str("  %n1_depth212_current = load i32, ptr %n1_expression_depth_ptr, align 4\n  %n1_ev212_activation = or i32 %n1_root_activation, 0\n");
    out.push_str(&depth_cut_fragment(validated, sites.step_argument, 2, 212)?);
    out.push_str("  %n1_rhs_arg_depth = trunc i64 %n1_cut212_after to i32\n  store i32 %n1_rhs_arg_depth, ptr %n1_expression_depth_ptr, align 4\n\
        %n1_storage213_current = load i64, ptr %n1_logical_storage_ptr, align 8\n\
        %n1_arg_values = load i64, ptr %n1_value_len_ptr, align 8\n  %n1_arg_cap = load i64, ptr %n1_value_cap_ptr, align 8\n\
        %n1_arg_grows = icmp eq i64 %n1_arg_values, %n1_arg_cap\n\
        %n1_storage213_growth = select i1 %n1_arg_grows, i64 48, i64 0\n\
        %n1_ev213_activation = or i32 %n1_root_activation, 0\n");
    out.push_str(&storage_cut_fragment(
        validated,
        sites.step_argument,
        3,
        213,
    )?);
    out.push_str("  store i64 %n1_cut213_after, ptr %n1_logical_storage_ptr, align 8\n\
        %n1_arg_growth_bit = zext i1 %n1_arg_grows to i64\n  %n1_arg_new_cap = add i64 %n1_arg_cap, %n1_arg_growth_bit\n\
        %n1_arg_new_values = add i64 %n1_arg_values, 1\n  store i64 %n1_arg_new_cap, ptr %n1_value_cap_ptr, align 8\n\
        store i64 %n1_arg_new_values, ptr %n1_value_len_ptr, align 8\n\
        %n1_slot214_generation = or i32 0, 1\n  %n1_slot214_activation = or i32 %n1_root_activation, 0\n");
    out.push_str(&slot_reserve_with_event_fragment(
        validated,
        sites.step_argument,
        4,
        sites.step_argument,
        0,
        214,
    )?);
    out.push_str(&scalar_fragment(validated, sites.step_argument)?);
    out.push_str(&literal_with_event_fragment(
        validated,
        sites.step_argument,
        0,
        5,
        215,
    )?);
    out.push_str(&format!("  %n1_ev216_activation = or i32 %n1_root_activation, 0\n  %n1_ev216_subject = or i32 %n1_arg_work, 0\n  %n1_ev216_next_work = or i32 %n1_call{ordinal}_work, 0\n"));
    out.push_str(&complete_event_fragment(
        validated,
        sites.step_argument,
        arg_relation,
        6,
        216,
    )?);
    out.push_str(&format!("  %n1_arg_depth_before = load i32, ptr %n1_expression_depth_ptr, align 4\n  %n1_arg_tasks_before = load i64, ptr %n1_task_len_ptr, align 8\n\
        %n1_arg_depth_ok = icmp ne i32 %n1_arg_depth_before, 0\n  %n1_arg_tasks_ok = icmp ne i64 %n1_arg_tasks_before, 0\n\
        %n1_arg_resume_ok = and i1 %n1_arg_depth_ok, %n1_arg_tasks_ok\n\
        br i1 %n1_arg_resume_ok, label %n1_arg_resume, label %n1_internal_invalid\n\
      n1_arg_resume:\n\
        %n1_arg_depth_after = sub i32 %n1_arg_depth_before, 1\n  %n1_arg_tasks_after = sub i64 %n1_arg_tasks_before, 1\n\
        store i32 %n1_arg_depth_after, ptr %n1_expression_depth_ptr, align 4\n  store i64 %n1_arg_tasks_after, ptr %n1_task_len_ptr, align 8\n\
        %n1_step_entry_prev = load i32, ptr %n1_next_work_ptr, align 4\n  %n1_step_entry_full = icmp uge i32 %n1_step_entry_prev, -2\n\
        br i1 %n1_step_entry_full, label %n1_internal_invalid, label %n1_step_entry_allocate\n\
      n1_step_entry_allocate:\n\
        %n1_call{ordinal}_child_work = add i32 %n1_step_entry_prev, 1\n  store i32 %n1_call{ordinal}_child_work, ptr %n1_next_work_ptr, align 4\n\
        %n1_ev218_activation = or i32 %n1_root_activation, 0\n  %n1_ev218_subject = or i32 %n1_call{ordinal}_work, 0\n\
        %n1_ev218_child_work = or i32 %n1_call{ordinal}_child_work, 0\n"));
    out.push_str(&suspend_event_fragment(validated, sites.step_call, 5, 218)?);
    out.push_str(&direct_call_fragment(validated, sites.step_call)?);
    // The selected literal is 999 and the approved Step necessarily traps.
    // An unexpected return is handled by the enclosing unsealed guard.
    Ok(out)
}

pub(super) fn short_rhs_normal_call_fragment<'p, 'a>(
    validated: &super::plan::ValidatedPlan<'p, 'a>,
    product: &super::plan::PlannedProduct<'p, 'a>,
) -> Result<String, &'static str> {
    short_rhs_call_for_entry(validated, product, super::plan::ProductEntry::Normal)
}

pub(super) fn short_rhs_control_call_fragment<'p, 'a>(
    validated: &super::plan::ValidatedPlan<'p, 'a>,
    product: &super::plan::PlannedProduct<'p, 'a>,
) -> Result<String, &'static str> {
    short_rhs_call_for_entry(
        validated,
        product,
        super::plan::ProductEntry::ShortRhsControl,
    )
}

/// Direct Step entry with the combined frame/parameter cut and actual Copy.
pub(super) fn short_step_entry_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
) -> Result<String, &'static str> {
    use super::plan::{CutKind, EventKind, EventOperand, GenerationRule};
    let sites = super::short::select(validated)?;
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(super::plan::Backend::DirectLlvm) {
        return Err("wrong backend association");
    }
    let facts = plan.operations[sites.step_entry]
        .facts
        .as_ref()
        .ok_or("missing Step entry")?;
    if facts.template.len() != 9
        || facts.slots.len() != 1
        || facts.slots[0].generation != GenerationRule::FirstForSemanticIdentity
        || facts.template[0].cut != Some(CutKind::Fuel)
        || facts.template[1].kind != EventKind::OpReached
        || facts.template[2].cut != Some(CutKind::CallDepth)
        || facts.template[3].cut != Some(CutKind::LogicalStorage)
        || facts.template[4].kind != EventKind::ActivationEnter
        || facts.template[5].kind != EventKind::SlotWrite
        || facts.template[6].kind != EventKind::SlotTransfer
        || facts.template[7].kind != EventKind::SlotWrite
        || facts.template[..5]
            .iter()
            .any(|step| step.activation != EventOperand::ParentActivationId)
    {
        return Err("unsupported Step entry");
    }
    let incoming = super::plan::contained_relationship(
        plan,
        sites.step_call,
        sites.step_call,
        sites.step_entry,
        None,
    )
    .map_err(|_| "missing Step relation")?;
    let function = plan.operations[sites.step_entry].function.0;
    let mut out = format!(
        "define internal void @n1_f{function}(ptr %n1_carrier, ptr %n1_state) {{\nentry:\n"
    );
    out.push_str(&direct_callee_state_prologue_fragment(validated)?);
    out.push_str("  %n1_callee_activation_ptr = alloca i32, align 4\n  store i32 0, ptr %n1_callee_activation_ptr, align 4\n  %n1_ev320_activation = or i32 %n1_parent_activation, 0\n");
    out.push_str(&fuel_cut_event_fragment(
        validated,
        sites.step_entry,
        0,
        320,
    )?);
    out.push_str("  %n1_ev321_activation = or i32 %n1_parent_activation, 0\n  %n1_ev321_subject = or i32 %n1_callee_work, 0\n  %n1_ev321_parent_work = or i32 %n1_parent_work, 0\n");
    out.push_str(&reached_event_fragment(validated, incoming, 1, 321)?);
    out.push_str(&fuel_commit_fragment(validated, 320)?);
    out.push_str("  %n1_depth322_current = load i32, ptr %n1_call_depth_ptr, align 4\n  %n1_ev322_activation = or i32 %n1_parent_activation, 0\n");
    out.push_str(&depth_cut_fragment(validated, sites.step_entry, 2, 322)?);
    out.push_str("  %n1_step_call_depth = trunc i64 %n1_cut322_after to i32\n  store i32 %n1_step_call_depth, ptr %n1_call_depth_ptr, align 4\n\
        %n1_step_arg_values = load i64, ptr %n1_value_len_ptr, align 8\n\
        %n1_step_arg_present = icmp ne i64 %n1_step_arg_values, 0\n\
        br i1 %n1_step_arg_present, label %n1_step_frame_cut, label %n1_internal_invalid\n\
      n1_step_frame_cut:\n\
        %n1_storage323_current = load i64, ptr %n1_logical_storage_ptr, align 8\n\
        %n1_step_frames = load i64, ptr %n1_frame_len_ptr, align 8\n\
        %n1_step_frame_capacity = load i64, ptr %n1_frame_cap_ptr, align 8\n\
        %n1_step_frame_growth = icmp eq i64 %n1_step_frames, %n1_step_frame_capacity\n\
        %n1_step_frame_bytes = select i1 %n1_step_frame_growth, i64 88, i64 0\n\
        %n1_storage323_growth = add i64 %n1_step_frame_bytes, 64\n\
        %n1_ev323_activation = or i32 %n1_parent_activation, 0\n");
    out.push_str(&storage_cut_fragment(validated, sites.step_entry, 3, 323)?);
    out.push_str("  store i64 %n1_cut323_after, ptr %n1_logical_storage_ptr, align 8\n\
        %n1_step_growth_bit = zext i1 %n1_step_frame_growth to i64\n\
        %n1_step_new_capacity = add i64 %n1_step_frame_capacity, %n1_step_growth_bit\n\
        store i64 %n1_step_new_capacity, ptr %n1_frame_cap_ptr, align 8\n\
        %n1_step_new_frames = add i64 %n1_step_frames, 1\n  store i64 %n1_step_new_frames, ptr %n1_frame_len_ptr, align 8\n\
        %n1_step_prior_activation = load i32, ptr %n1_next_activation_ptr, align 4\n\
        %n1_step_activation_exhausted = icmp uge i32 %n1_step_prior_activation, -2\n\
        br i1 %n1_step_activation_exhausted, label %n1_internal_invalid, label %n1_step_activate\n\
      n1_step_activate:\n\
        %n1_callee_activation = add i32 %n1_step_prior_activation, 1\n\
        store i32 %n1_callee_activation, ptr %n1_next_activation_ptr, align 4\n\
        store i32 %n1_callee_activation, ptr %n1_callee_activation_ptr, align 4\n\
        %n1_enter324_parent = or i32 %n1_parent_activation, 0\n  %n1_enter324_child = or i32 %n1_callee_activation, 0\n");
    out.push_str(&activation_enter_event_fragment(
        validated,
        sites.step_entry,
        incoming,
        4,
        324,
    )?);
    out.push_str("  %n1_slot325_generation = or i32 0, 1\n  %n1_slot325_activation = or i32 %n1_callee_activation, 0\n");
    out.push_str(&slot_reserve_with_event_fragment(
        validated,
        sites.step_entry,
        5,
        sites.step_entry,
        0,
        325,
    )?);
    out.push_str("  %n1_ev326_activation = or i32 %n1_callee_activation, 0\n");
    out.push_str(&slot_transfer_with_event_fragment(
        validated,
        sites.step_entry,
        6,
        sites.step_argument,
        0,
        sites.step_entry,
        0,
        326,
    )?);
    out.push_str(&slot_vacate_with_event_fragment(
        validated,
        sites.step_entry,
        7,
        sites.step_argument,
        0,
        327,
    )?);
    out.push_str("  %n1_step_values_after = sub i64 %n1_step_arg_values, 1\n  store i64 %n1_step_values_after, ptr %n1_value_len_ptr, align 8\n\
        %n1_step_tasks = load i64, ptr %n1_task_len_ptr, align 8\n  %n1_step_task_cap = load i64, ptr %n1_task_cap_ptr, align 8\n\
        %n1_step_task_room = icmp ult i64 %n1_step_tasks, %n1_step_task_cap\n\
        br i1 %n1_step_task_room, label %n1_step_drive, label %n1_internal_invalid\n\
      n1_step_drive:\n\
        %n1_step_task_pushed = add i64 %n1_step_tasks, 1\n  store i64 %n1_step_task_pushed, ptr %n1_task_len_ptr, align 8\n\
        store i64 %n1_step_tasks, ptr %n1_task_len_ptr, align 8\n");
    Ok(out)
}

/// Step Return and Binary through the actual parameter Copy and raw -3
/// literal; the complete CFG must still append both arithmetic outcomes.
pub(super) fn short_step_arithmetic_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
) -> Result<String, &'static str> {
    use super::plan::{CutKind, EventKind, GenerationRule};
    let sites = super::short::select(validated)?;
    let plan = validated.plan();
    let ret = plan.operations[sites.step_return]
        .facts
        .as_ref()
        .ok_or("missing Step Return")?;
    let binary = plan.operations[sites.step_subtract]
        .facts
        .as_ref()
        .ok_or("missing Step Binary")?;
    let param = plan.operations[sites.step_parameter]
        .facts
        .as_ref()
        .ok_or("missing parameter read")?;
    let raw = plan.operations[sites.step_minus_three]
        .facts
        .as_ref()
        .ok_or("missing raw literal")?;
    if ret.template.len() != 11
        || ret.template[0].cut != Some(CutKind::Fuel)
        || ret.template[3].kind != EventKind::OpSuspend
        || ret.template[3].child != Some(sites.step_subtract)
        || binary.template.len() != 21
        || binary.template[0].cut != Some(CutKind::Fuel)
        || binary.template[2].cut != Some(CutKind::ExpressionDepth)
        || binary.template[3].cut != Some(CutKind::LogicalStorage)
        || binary.template[4].cut != Some(CutKind::LogicalStorage)
        || binary.template[5].child != Some(sites.step_parameter)
        || binary.template[6].child != Some(sites.step_minus_three)
        || param.template.len() != 7
        || raw.template.len() != 7
        || param.slots.len() != 1
        || raw.slots.len() != 1
        || param.slots[0].generation != GenerationRule::FirstForSemanticIdentity
        || raw.slots[0].generation != GenerationRule::FirstForSemanticIdentity
    {
        return Err("unsupported Step arithmetic closure");
    }
    let ret_relation = super::plan::contained_relationship(
        plan,
        sites.step_entry,
        sites.step_entry,
        sites.step_return,
        None,
    )
    .map_err(|_| "missing Step Return relation")?;
    let binary_relation = super::plan::operand_relationship(plan, sites.step_return, 0)
        .map_err(|_| "missing Step Binary relation")?;
    let param_relation = super::plan::operand_relationship(plan, sites.step_subtract, 0)
        .map_err(|_| "missing parameter relation")?;
    let raw_relation = super::plan::operand_relationship(plan, sites.step_subtract, 1)
        .map_err(|_| "missing raw relation")?;
    let mut out = String::from(
        "  %n1_step_ret_prev = load i32, ptr %n1_next_work_ptr, align 4\n\
        %n1_step_ret_full = icmp uge i32 %n1_step_ret_prev, -2\n\
        br i1 %n1_step_ret_full, label %n1_internal_invalid, label %n1_step_ret_allocate\n\
      n1_step_ret_allocate:\n\
        %n1_step_return_work = add i32 %n1_step_ret_prev, 1\n\
        store i32 %n1_step_return_work, ptr %n1_next_work_ptr, align 4\n\
        %n1_ev330_activation = or i32 %n1_callee_activation, 0\n",
    );
    out.push_str(&fuel_cut_event_fragment(
        validated,
        sites.step_return,
        0,
        330,
    )?);
    out.push_str("  %n1_ev331_activation = or i32 %n1_callee_activation, 0\n  %n1_ev331_subject = or i32 %n1_step_return_work, 0\n  %n1_ev331_parent_work = or i32 %n1_callee_work, 0\n");
    out.push_str(&reached_event_fragment(validated, ret_relation, 1, 331)?);
    out.push_str(&fuel_commit_fragment(validated, 330)?);
    out.push_str("  %n1_step_ret_tasks = load i64, ptr %n1_task_len_ptr, align 8\n  %n1_step_ret_cap = load i64, ptr %n1_task_cap_ptr, align 8\n\
        %n1_step_ret_cap_ok = icmp uge i64 %n1_step_ret_cap, 2\n  %n1_step_ret_room = sub i64 %n1_step_ret_cap, %n1_step_ret_tasks\n\
        %n1_step_ret_room_ok = icmp uge i64 %n1_step_ret_room, 2\n  %n1_step_ret_order_ok = icmp ule i64 %n1_step_ret_tasks, %n1_step_ret_cap\n\
        %n1_step_ret_room_pair = and i1 %n1_step_ret_cap_ok, %n1_step_ret_room_ok\n  %n1_step_ret_push_ok = and i1 %n1_step_ret_room_pair, %n1_step_ret_order_ok\n\
        br i1 %n1_step_ret_push_ok, label %n1_step_ret_push, label %n1_internal_invalid\n\
      n1_step_ret_push:\n\
        %n1_step_ret_first = add i64 %n1_step_ret_tasks, 1\n  store i64 %n1_step_ret_first, ptr %n1_task_len_ptr, align 8\n\
        %n1_step_ret_second = add i64 %n1_step_ret_first, 1\n  store i64 %n1_step_ret_second, ptr %n1_task_len_ptr, align 8\n\
        store i64 %n1_step_ret_first, ptr %n1_task_len_ptr, align 8\n\
        %n1_step_binary_prev = load i32, ptr %n1_next_work_ptr, align 4\n  %n1_step_binary_full = icmp uge i32 %n1_step_binary_prev, -2\n\
        br i1 %n1_step_binary_full, label %n1_internal_invalid, label %n1_step_binary_allocate\n\
      n1_step_binary_allocate:\n\
        %n1_step_binary_work = add i32 %n1_step_binary_prev, 1\n  store i32 %n1_step_binary_work, ptr %n1_next_work_ptr, align 4\n\
        %n1_ev333_activation = or i32 %n1_callee_activation, 0\n  %n1_ev333_subject = or i32 %n1_step_return_work, 0\n  %n1_ev333_child_work = or i32 %n1_step_binary_work, 0\n");
    out.push_str(&suspend_event_fragment(
        validated,
        sites.step_return,
        3,
        333,
    )?);
    out.push_str("  %n1_ev340_activation = or i32 %n1_callee_activation, 0\n");
    out.push_str(&fuel_cut_event_fragment(
        validated,
        sites.step_subtract,
        0,
        340,
    )?);
    out.push_str("  %n1_ev341_activation = or i32 %n1_callee_activation, 0\n  %n1_ev341_subject = or i32 %n1_step_binary_work, 0\n  %n1_ev341_parent_work = or i32 %n1_step_return_work, 0\n");
    out.push_str(&reached_event_fragment(validated, binary_relation, 1, 341)?);
    out.push_str(&fuel_commit_fragment(validated, 340)?);
    out.push_str("  %n1_depth342_current = load i32, ptr %n1_expression_depth_ptr, align 4\n  %n1_ev342_activation = or i32 %n1_callee_activation, 0\n");
    out.push_str(&depth_cut_fragment(validated, sites.step_subtract, 2, 342)?);
    out.push_str("  %n1_step_binary_depth = trunc i64 %n1_cut342_after to i32\n  store i32 %n1_step_binary_depth, ptr %n1_expression_depth_ptr, align 4\n\
        %n1_step_binary_tasks = load i64, ptr %n1_task_len_ptr, align 8\n  %n1_step_binary_cap = load i64, ptr %n1_task_cap_ptr, align 8\n\
        %n1_step_binary_room = icmp ult i64 %n1_step_binary_tasks, %n1_step_binary_cap\n\
        br i1 %n1_step_binary_room, label %n1_step_binary_push, label %n1_internal_invalid\n\
      n1_step_binary_push:\n\
        %n1_step_binary_first = add i64 %n1_step_binary_tasks, 1\n  store i64 %n1_step_binary_first, ptr %n1_task_len_ptr, align 8\n");
    for (index, site) in [(3, 343), (4, 344)] {
        out.push_str(&format!("  %n1_step{site}_task_len = load i64, ptr %n1_task_len_ptr, align 8\n\
            %n1_step{site}_task_cap = load i64, ptr %n1_task_cap_ptr, align 8\n\
            %n1_step{site}_task_full = icmp eq i64 %n1_step{site}_task_len, %n1_step{site}_task_cap\n\
            br i1 %n1_step{site}_task_full, label %n1_step{site}_growth, label %n1_internal_invalid\n\
          n1_step{site}_growth:\n\
            %n1_storage{site}_current = load i64, ptr %n1_logical_storage_ptr, align 8\n\
            %n1_storage{site}_growth = or i64 0, 136\n  %n1_ev{site}_activation = or i32 %n1_callee_activation, 0\n"));
        out.push_str(&storage_cut_fragment(
            validated,
            sites.step_subtract,
            index,
            site,
        )?);
        out.push_str(&format!(
            "  store i64 %n1_cut{site}_after, ptr %n1_logical_storage_ptr, align 8\n\
            %n1_step{site}_new_cap = add i64 %n1_step{site}_task_cap, 1\n\
            %n1_step{site}_new_len = add i64 %n1_step{site}_task_len, 1\n\
            store i64 %n1_step{site}_new_cap, ptr %n1_task_cap_ptr, align 8\n\
            store i64 %n1_step{site}_new_len, ptr %n1_task_len_ptr, align 8\n"
        ));
    }
    out.push_str("  %n1_param_tasks_before = load i64, ptr %n1_task_len_ptr, align 8\n\
        %n1_param_tasks_after = sub i64 %n1_param_tasks_before, 1\n  store i64 %n1_param_tasks_after, ptr %n1_task_len_ptr, align 8\n\
        %n1_param_prev = load i32, ptr %n1_next_work_ptr, align 4\n  %n1_param_full = icmp uge i32 %n1_param_prev, -2\n\
        br i1 %n1_param_full, label %n1_internal_invalid, label %n1_param_allocate\n\
      n1_param_allocate:\n\
        %n1_param_work = add i32 %n1_param_prev, 1\n  store i32 %n1_param_work, ptr %n1_next_work_ptr, align 4\n\
        %n1_ev345_activation = or i32 %n1_callee_activation, 0\n  %n1_ev345_subject = or i32 %n1_step_binary_work, 0\n  %n1_ev345_child_work = or i32 %n1_param_work, 0\n");
    out.push_str(&suspend_event_fragment(
        validated,
        sites.step_subtract,
        5,
        345,
    )?);
    out.push_str("  %n1_ev350_activation = or i32 %n1_callee_activation, 0\n");
    out.push_str(&fuel_cut_event_fragment(
        validated,
        sites.step_parameter,
        0,
        350,
    )?);
    out.push_str("  %n1_ev351_activation = or i32 %n1_callee_activation, 0\n  %n1_ev351_subject = or i32 %n1_param_work, 0\n  %n1_ev351_parent_work = or i32 %n1_step_binary_work, 0\n");
    out.push_str(&reached_event_fragment(validated, param_relation, 1, 351)?);
    out.push_str(&fuel_commit_fragment(validated, 350)?);
    out.push_str("  %n1_depth352_current = load i32, ptr %n1_expression_depth_ptr, align 4\n  %n1_ev352_activation = or i32 %n1_callee_activation, 0\n");
    out.push_str(&depth_cut_fragment(
        validated,
        sites.step_parameter,
        2,
        352,
    )?);
    out.push_str("  %n1_param_depth = trunc i64 %n1_cut352_after to i32\n  store i32 %n1_param_depth, ptr %n1_expression_depth_ptr, align 4\n\
        %n1_storage353_current = load i64, ptr %n1_logical_storage_ptr, align 8\n  %n1_param_values = load i64, ptr %n1_value_len_ptr, align 8\n\
        %n1_param_cap = load i64, ptr %n1_value_cap_ptr, align 8\n  %n1_param_grows = icmp eq i64 %n1_param_values, %n1_param_cap\n\
        %n1_storage353_growth = select i1 %n1_param_grows, i64 48, i64 0\n  %n1_ev353_activation = or i32 %n1_callee_activation, 0\n");
    out.push_str(&storage_cut_fragment(
        validated,
        sites.step_parameter,
        3,
        353,
    )?);
    out.push_str("  store i64 %n1_cut353_after, ptr %n1_logical_storage_ptr, align 8\n\
        %n1_param_growth_bit = zext i1 %n1_param_grows to i64\n  %n1_param_new_cap = add i64 %n1_param_cap, %n1_param_growth_bit\n\
        %n1_param_new_values = add i64 %n1_param_values, 1\n  store i64 %n1_param_new_cap, ptr %n1_value_cap_ptr, align 8\n\
        store i64 %n1_param_new_values, ptr %n1_value_len_ptr, align 8\n\
        %n1_slot354_generation = or i32 0, 1\n  %n1_slot354_activation = or i32 %n1_callee_activation, 0\n");
    out.push_str(&slot_reserve_with_event_fragment(
        validated,
        sites.step_parameter,
        4,
        sites.step_parameter,
        0,
        354,
    )?);
    out.push_str("  %n1_ev355_activation = or i32 %n1_callee_activation, 0\n");
    out.push_str(&slot_transfer_with_event_fragment(
        validated,
        sites.step_parameter,
        5,
        sites.step_entry,
        0,
        sites.step_parameter,
        0,
        355,
    )?);
    out.push_str(&scalar_slot_load(validated, sites.step_parameter, 0)?);
    out.push_str("  %n1_ev356_activation = or i32 %n1_callee_activation, 0\n  %n1_ev356_subject = or i32 %n1_param_work, 0\n  %n1_ev356_next_work = or i32 %n1_step_binary_work, 0\n");
    out.push_str(&complete_event_fragment(
        validated,
        sites.step_parameter,
        param_relation,
        6,
        356,
    )?);
    out.push_str("  %n1_param_depth_before = load i32, ptr %n1_expression_depth_ptr, align 4\n  %n1_param_task_before = load i64, ptr %n1_task_len_ptr, align 8\n\
        %n1_param_depth_ok = icmp ne i32 %n1_param_depth_before, 0\n  %n1_param_task_ok = icmp ne i64 %n1_param_task_before, 0\n\
        %n1_param_resume_ok = and i1 %n1_param_depth_ok, %n1_param_task_ok\n\
        br i1 %n1_param_resume_ok, label %n1_param_resume, label %n1_internal_invalid\n\
      n1_param_resume:\n\
        %n1_param_depth_after = sub i32 %n1_param_depth_before, 1\n  %n1_param_task_after = sub i64 %n1_param_task_before, 1\n\
        store i32 %n1_param_depth_after, ptr %n1_expression_depth_ptr, align 4\n  store i64 %n1_param_task_after, ptr %n1_task_len_ptr, align 8\n\
        %n1_raw_prev = load i32, ptr %n1_next_work_ptr, align 4\n  %n1_raw_full = icmp uge i32 %n1_raw_prev, -2\n\
        br i1 %n1_raw_full, label %n1_internal_invalid, label %n1_raw_allocate\n\
      n1_raw_allocate:\n\
        %n1_raw_work = add i32 %n1_raw_prev, 1\n  store i32 %n1_raw_work, ptr %n1_next_work_ptr, align 4\n\
        %n1_ev357_activation = or i32 %n1_callee_activation, 0\n  %n1_ev357_subject = or i32 %n1_step_binary_work, 0\n  %n1_ev357_child_work = or i32 %n1_raw_work, 0\n");
    out.push_str(&suspend_event_fragment(
        validated,
        sites.step_subtract,
        6,
        357,
    )?);
    out.push_str("  %n1_ev360_activation = or i32 %n1_callee_activation, 0\n");
    out.push_str(&fuel_cut_event_fragment(
        validated,
        sites.step_minus_three,
        0,
        360,
    )?);
    out.push_str("  %n1_ev361_activation = or i32 %n1_callee_activation, 0\n  %n1_ev361_subject = or i32 %n1_raw_work, 0\n  %n1_ev361_parent_work = or i32 %n1_step_binary_work, 0\n");
    out.push_str(&reached_event_fragment(validated, raw_relation, 1, 361)?);
    out.push_str(&fuel_commit_fragment(validated, 360)?);
    out.push_str("  %n1_depth362_current = load i32, ptr %n1_expression_depth_ptr, align 4\n  %n1_ev362_activation = or i32 %n1_callee_activation, 0\n");
    out.push_str(&depth_cut_fragment(
        validated,
        sites.step_minus_three,
        2,
        362,
    )?);
    out.push_str("  %n1_raw_depth = trunc i64 %n1_cut362_after to i32\n  store i32 %n1_raw_depth, ptr %n1_expression_depth_ptr, align 4\n\
        %n1_storage363_current = load i64, ptr %n1_logical_storage_ptr, align 8\n  %n1_raw_values = load i64, ptr %n1_value_len_ptr, align 8\n\
        %n1_raw_cap = load i64, ptr %n1_value_cap_ptr, align 8\n  %n1_raw_grows = icmp eq i64 %n1_raw_values, %n1_raw_cap\n\
        %n1_storage363_growth = select i1 %n1_raw_grows, i64 48, i64 0\n  %n1_ev363_activation = or i32 %n1_callee_activation, 0\n");
    out.push_str(&storage_cut_fragment(
        validated,
        sites.step_minus_three,
        3,
        363,
    )?);
    out.push_str("  store i64 %n1_cut363_after, ptr %n1_logical_storage_ptr, align 8\n\
        %n1_raw_growth_bit = zext i1 %n1_raw_grows to i64\n  %n1_raw_new_cap = add i64 %n1_raw_cap, %n1_raw_growth_bit\n\
        %n1_raw_new_values = add i64 %n1_raw_values, 1\n  store i64 %n1_raw_new_cap, ptr %n1_value_cap_ptr, align 8\n\
        store i64 %n1_raw_new_values, ptr %n1_value_len_ptr, align 8\n\
        %n1_slot364_generation = or i32 0, 1\n  %n1_slot364_activation = or i32 %n1_callee_activation, 0\n");
    out.push_str(&slot_reserve_with_event_fragment(
        validated,
        sites.step_minus_three,
        4,
        sites.step_minus_three,
        0,
        364,
    )?);
    out.push_str(&scalar_fragment(validated, sites.step_minus_three)?);
    out.push_str(&literal_with_event_fragment(
        validated,
        sites.step_minus_three,
        0,
        5,
        365,
    )?);
    out.push_str("  %n1_ev366_activation = or i32 %n1_callee_activation, 0\n  %n1_ev366_subject = or i32 %n1_raw_work, 0\n  %n1_ev366_next_work = or i32 %n1_step_binary_work, 0\n");
    out.push_str(&complete_event_fragment(
        validated,
        sites.step_minus_three,
        raw_relation,
        6,
        366,
    )?);
    out.push_str("  %n1_step_final_depth = load i32, ptr %n1_expression_depth_ptr, align 4\n  %n1_step_final_tasks = load i64, ptr %n1_task_len_ptr, align 8\n\
        %n1_step_final_values = load i64, ptr %n1_value_len_ptr, align 8\n  %n1_step_final_depth_ok = icmp ne i32 %n1_step_final_depth, 0\n\
        %n1_step_final_tasks_ok = icmp ne i64 %n1_step_final_tasks, 0\n  %n1_step_final_values_ok = icmp uge i64 %n1_step_final_values, 2\n\
        %n1_step_final_a = and i1 %n1_step_final_depth_ok, %n1_step_final_tasks_ok\n\
        %n1_step_final_ok = and i1 %n1_step_final_a, %n1_step_final_values_ok\n\
        br i1 %n1_step_final_ok, label %n1_step_binary_pop, label %n1_internal_invalid\n\
      n1_step_binary_pop:\n\
        %n1_step_final_depth_after = sub i32 %n1_step_final_depth, 1\n\
        %n1_step_final_tasks_after = sub i64 %n1_step_final_tasks, 1\n\
        %n1_step_final_values_after = sub i64 %n1_step_final_values, 2\n\
        store i32 %n1_step_final_depth_after, ptr %n1_expression_depth_ptr, align 4\n\
        store i64 %n1_step_final_tasks_after, ptr %n1_task_len_ptr, align 8\n\
        store i64 %n1_step_final_values_after, ptr %n1_value_len_ptr, align 8\n");
    out.push_str(&scalar_fragment(validated, sites.step_subtract)?);
    Ok(out)
}

/// Step's actual wide range-trap edge with both live activation leaves.
pub(super) fn short_step_trap_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
) -> Result<String, &'static str> {
    use super::plan::{EventKind, GenerationRule, SlotRole};
    let sites = super::short::select(validated)?;
    let plan = validated.plan();
    let op = &plan.operations[sites.step_subtract];
    let facts = op.facts.as_ref().ok_or("missing Step Binary")?;
    if facts.slots.len() != 2
        || facts.slots[1].role != SlotRole::TrapOperand
        || facts.slots[1].generation != GenerationRule::FirstForSemanticIdentity
        || facts.template.len() != 21
        || facts.template[7].kind != EventKind::SlotWrite
        || facts.template[8].kind != EventKind::SlotWrite
        || facts.template[9].kind != EventKind::SlotWrite
        || facts.template[10].kind != EventKind::SlotWrite
        || facts.template[11].kind != EventKind::RangeTrap
        || facts.template[12].kind != EventKind::ActivationLeave
        || facts.template[13].kind != EventKind::ActivationLeave
        || facts.template[14].kind != EventKind::Terminal
    {
        return Err("unsupported Step trap");
    }
    let function = u32::try_from(op.function.0).map_err(|_| "function overflow")?;
    let block = u32::try_from(op.block.0).map_err(|_| "block overflow")?;
    let origin = match op.origin_kind {
        crate::mir::OriginKind::FunctionBoundary => 1u32,
        crate::mir::OriginKind::Statement => 2,
        crate::mir::OriginKind::If => 3,
        crate::mir::OriginKind::While => 4,
        _ => return Err("unsupported Step task origin"),
    };
    let mut out = format!("n1_trap{}:\n  %n1_slot370_generation = or i32 0, 1\n  %n1_slot370_activation = or i32 %n1_callee_activation, 0\n", sites.step_subtract);
    out.push_str(&slot_reserve_with_event_fragment(
        validated,
        sites.step_subtract,
        7,
        sites.step_subtract,
        1,
        370,
    )?);
    out.push_str(&trap_operand_with_event_fragment(
        validated,
        sites.step_subtract,
        1,
        8,
        371,
    )?);
    out.push_str(&slot_vacate_with_event_fragment(
        validated,
        sites.step_subtract,
        9,
        sites.step_minus_three,
        0,
        372,
    )?);
    out.push_str(&slot_vacate_with_event_fragment(
        validated,
        sites.step_subtract,
        10,
        sites.step_parameter,
        0,
        373,
    )?);
    out.push_str(&range_trap_event_fragment(
        validated,
        sites.step_subtract,
        1,
        11,
        374,
    )?);
    out.push_str("  %n1_leave375_parent = or i32 %n1_parent_activation, 0\n  %n1_leave375_child = or i32 %n1_callee_activation, 0\n");
    out.push_str(&activation_leave_event_fragment(
        validated,
        sites.step_subtract,
        12,
        375,
    )?);
    out.push_str("  %n1_leave376_parent = or i32 0, 0\n  %n1_leave376_child = or i32 %n1_parent_activation, 0\n");
    out.push_str(&activation_leave_event_fragment(
        validated,
        sites.step_subtract,
        13,
        376,
    )?);
    out.push_str("  %n1_step_trap_frames = load i64, ptr %n1_frame_len_ptr, align 8\n  %n1_step_trap_tasks = load i64, ptr %n1_task_len_ptr, align 8\n\
        %n1_step_trap_values = load i64, ptr %n1_value_len_ptr, align 8\n  %n1_step_trap_call_depth = load i32, ptr %n1_call_depth_ptr, align 4\n\
        %n1_step_trap_expr_depth = load i32, ptr %n1_expression_depth_ptr, align 4\n\
        %n1_step_trap_parent_ok = icmp eq i32 %n1_parent_activation, 1\n  %n1_step_trap_child_ok = icmp eq i32 %n1_callee_activation, 2\n\
        %n1_step_trap_frames_ok = icmp eq i64 %n1_step_trap_frames, 2\n  %n1_step_trap_tasks_ok = icmp eq i64 %n1_step_trap_tasks, 4\n\
        %n1_step_trap_values_ok = icmp eq i64 %n1_step_trap_values, 0\n  %n1_step_trap_call_ok = icmp eq i32 %n1_step_trap_call_depth, 2\n\
        %n1_step_trap_expr_ok = icmp eq i32 %n1_step_trap_expr_depth, 1\n\
        %n1_step_trap_a = and i1 %n1_step_trap_parent_ok, %n1_step_trap_child_ok\n\
        %n1_step_trap_b = and i1 %n1_step_trap_frames_ok, %n1_step_trap_tasks_ok\n\
        %n1_step_trap_c = and i1 %n1_step_trap_values_ok, %n1_step_trap_call_ok\n\
        %n1_step_trap_ab = and i1 %n1_step_trap_a, %n1_step_trap_b\n\
        %n1_step_trap_ce = and i1 %n1_step_trap_c, %n1_step_trap_expr_ok\n\
        %n1_step_trap_ok = and i1 %n1_step_trap_ab, %n1_step_trap_ce\n\
        br i1 %n1_step_trap_ok, label %n1_step_trap_census, label %n1_internal_invalid\n\
      n1_step_trap_census:\n");
    for (name, index, value) in [
        ("function", 8, function),
        ("block", 9, block),
        ("origin", 10, origin),
        ("frames", 28, 2),
        ("values", 29, 0),
    ] {
        out.push_str(&format!("  %n1_step_trap_{name}_ptr = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 0, i32 {index}\n  store i32 {value}, ptr %n1_step_trap_{name}_ptr, align 4\n"));
    }
    out.push_str(&terminal_primary_fragment(validated, 377, 3)?);
    out.push_str("  %n1_ev377_activation = or i32 %n1_callee_activation, 0\n");
    out.push_str(&terminal_event_fragment(
        validated,
        sites.step_subtract,
        14,
        377,
    )?);
    out.push_str(&direct_callee_return_fragment(validated, 378, true)?);
    Ok(out)
}

/// Source-derived in-range Step path; the fixed RHS control instead traps.
pub(super) fn short_step_success_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
) -> Result<String, &'static str> {
    use super::plan::{CutKind, EventKind, GenerationRule};
    let sites = super::short::select(validated)?;
    let plan = validated.plan();
    let binary = plan.operations[sites.step_subtract]
        .facts
        .as_ref()
        .ok_or("missing Step Binary")?;
    let ret = plan.operations[sites.step_return]
        .facts
        .as_ref()
        .ok_or("missing Step Return")?;
    let call = plan.operations[sites.step_call]
        .facts
        .as_ref()
        .ok_or("missing Step Call")?;
    if binary.template.len() != 21
        || binary.slots.len() != 2
        || binary.slots[0].generation != GenerationRule::FirstForSemanticIdentity
        || binary.template[15].kind != EventKind::SlotWrite
        || binary.template[16].kind != EventKind::SlotWrite
        || binary.template[17].cut != Some(CutKind::LogicalStorage)
        || binary.template[20].kind != EventKind::OpComplete
        || ret.template.len() != 11
        || ret.template[4].cut != Some(CutKind::LogicalStorage)
        || ret.template[6].kind != EventKind::SlotTransfer
        || ret.template[9].kind != EventKind::ActivationLeave
        || ret.template[10].kind != EventKind::OpComplete
        || call.slots.len() != 1
        || call.slots[0].generation != GenerationRule::FirstForSemanticIdentity
    {
        return Err("unsupported Step success closure");
    }
    let binary_relation = super::plan::operand_relationship(plan, sites.step_return, 0)
        .map_err(|_| "missing Step Binary relation")?;
    let ret_relation = super::plan::contained_relationship(
        plan,
        sites.step_entry,
        sites.step_entry,
        sites.step_return,
        None,
    )
    .map_err(|_| "missing Step Return relation")?;
    let entry_relation = super::plan::contained_relationship(
        plan,
        sites.step_call,
        sites.step_call,
        sites.step_entry,
        None,
    )
    .map_err(|_| "missing Step entry relation")?;
    let mut out = slot_vacate_with_event_fragment(
        validated,
        sites.step_subtract,
        15,
        sites.step_minus_three,
        0,
        380,
    )?;
    out.push_str(&slot_vacate_with_event_fragment(
        validated,
        sites.step_subtract,
        16,
        sites.step_parameter,
        0,
        381,
    )?);
    out.push_str("  %n1_storage382_current = load i64, ptr %n1_logical_storage_ptr, align 8\n\
        %n1_step_result_values = load i64, ptr %n1_value_len_ptr, align 8\n  %n1_step_result_cap = load i64, ptr %n1_value_cap_ptr, align 8\n\
        %n1_step_result_grows = icmp eq i64 %n1_step_result_values, %n1_step_result_cap\n\
        %n1_storage382_growth = select i1 %n1_step_result_grows, i64 48, i64 0\n  %n1_ev382_activation = or i32 %n1_callee_activation, 0\n");
    out.push_str(&storage_cut_fragment(
        validated,
        sites.step_subtract,
        17,
        382,
    )?);
    out.push_str("  store i64 %n1_cut382_after, ptr %n1_logical_storage_ptr, align 8\n\
        %n1_step_result_growth_bit = zext i1 %n1_step_result_grows to i64\n\
        %n1_step_result_new_cap = add i64 %n1_step_result_cap, %n1_step_result_growth_bit\n\
        %n1_step_result_new_values = add i64 %n1_step_result_values, 1\n\
        store i64 %n1_step_result_new_cap, ptr %n1_value_cap_ptr, align 8\n\
        store i64 %n1_step_result_new_values, ptr %n1_value_len_ptr, align 8\n\
        %n1_slot383_generation = or i32 0, 1\n  %n1_slot383_activation = or i32 %n1_callee_activation, 0\n");
    out.push_str(&slot_reserve_with_event_fragment(
        validated,
        sites.step_subtract,
        18,
        sites.step_subtract,
        0,
        383,
    )?);
    out.push_str(&range_result_with_event_fragment(
        validated,
        sites.step_subtract,
        0,
        19,
        384,
    )?);
    out.push_str("  %n1_ev385_activation = or i32 %n1_callee_activation, 0\n  %n1_ev385_subject = or i32 %n1_step_binary_work, 0\n  %n1_ev385_next_work = or i32 %n1_step_return_work, 0\n");
    out.push_str(&complete_event_fragment(
        validated,
        sites.step_subtract,
        binary_relation,
        20,
        385,
    )?);
    out.push_str("  %n1_step_resume_depth = load i32, ptr %n1_expression_depth_ptr, align 4\n\
        %n1_step_resume_tasks = load i64, ptr %n1_task_len_ptr, align 8\n  %n1_step_resume_values = load i64, ptr %n1_value_len_ptr, align 8\n\
        %n1_step_resume_depth_ok = icmp ne i32 %n1_step_resume_depth, 0\n  %n1_step_resume_tasks_ok = icmp ne i64 %n1_step_resume_tasks, 0\n\
        %n1_step_resume_values_ok = icmp ne i64 %n1_step_resume_values, 0\n\
        %n1_step_resume_pair = and i1 %n1_step_resume_depth_ok, %n1_step_resume_tasks_ok\n\
        %n1_step_resume_ok = and i1 %n1_step_resume_pair, %n1_step_resume_values_ok\n\
        br i1 %n1_step_resume_ok, label %n1_step_resume_pop, label %n1_internal_invalid\n\
      n1_step_resume_pop:\n\
        %n1_step_resume_depth_after = sub i32 %n1_step_resume_depth, 1\n\
        %n1_step_resume_tasks_after = sub i64 %n1_step_resume_tasks, 1\n\
        %n1_step_resume_values_after = sub i64 %n1_step_resume_values, 1\n\
        store i32 %n1_step_resume_depth_after, ptr %n1_expression_depth_ptr, align 4\n\
        store i64 %n1_step_resume_tasks_after, ptr %n1_task_len_ptr, align 8\n\
        store i64 %n1_step_resume_values_after, ptr %n1_value_len_ptr, align 8\n\
        %n1_storage386_current = load i64, ptr %n1_logical_storage_ptr, align 8\n\
        %n1_call_result_cap = load i64, ptr %n1_value_cap_ptr, align 8\n\
        %n1_call_result_grows = icmp eq i64 %n1_step_resume_values_after, %n1_call_result_cap\n\
        %n1_storage386_growth = select i1 %n1_call_result_grows, i64 48, i64 0\n  %n1_ev386_activation = or i32 %n1_callee_activation, 0\n");
    out.push_str(&storage_cut_fragment(validated, sites.step_return, 4, 386)?);
    out.push_str("  store i64 %n1_cut386_after, ptr %n1_logical_storage_ptr, align 8\n\
        %n1_call_result_growth_bit = zext i1 %n1_call_result_grows to i64\n\
        %n1_call_result_new_cap = add i64 %n1_call_result_cap, %n1_call_result_growth_bit\n\
        %n1_call_result_new_values = add i64 %n1_step_resume_values_after, 1\n\
        store i64 %n1_call_result_new_cap, ptr %n1_value_cap_ptr, align 8\n\
        store i64 %n1_call_result_new_values, ptr %n1_value_len_ptr, align 8\n\
        %n1_slot387_generation = or i32 0, 1\n  %n1_slot387_activation = or i32 %n1_parent_activation, 0\n");
    out.push_str(&slot_reserve_with_event_fragment(
        validated,
        sites.step_return,
        5,
        sites.step_call,
        0,
        387,
    )?);
    out.push_str("  %n1_ev388_activation = or i32 %n1_callee_activation, 0\n");
    out.push_str(&slot_transfer_with_event_fragment(
        validated,
        sites.step_return,
        6,
        sites.step_subtract,
        0,
        sites.step_call,
        0,
        388,
    )?);
    out.push_str(&slot_vacate_with_event_fragment(
        validated,
        sites.step_return,
        7,
        sites.step_subtract,
        0,
        389,
    )?);
    out.push_str(&slot_vacate_with_event_fragment(
        validated,
        sites.step_return,
        8,
        sites.step_entry,
        0,
        390,
    )?);
    out.push_str("  %n1_step_leave_frames = load i64, ptr %n1_frame_len_ptr, align 8\n\
        %n1_step_leave_depth = load i32, ptr %n1_call_depth_ptr, align 4\n\
        %n1_step_leave_storage = load i64, ptr %n1_logical_storage_ptr, align 8\n\
        %n1_step_leave_frames_ok = icmp ne i64 %n1_step_leave_frames, 0\n  %n1_step_leave_depth_ok = icmp ne i32 %n1_step_leave_depth, 0\n\
        %n1_step_leave_storage_ok = icmp uge i64 %n1_step_leave_storage, 64\n\
        %n1_step_leave_pair_ok = and i1 %n1_step_leave_frames_ok, %n1_step_leave_depth_ok\n\
        %n1_step_leave_ok = and i1 %n1_step_leave_pair_ok, %n1_step_leave_storage_ok\n\
        br i1 %n1_step_leave_ok, label %n1_step_leave, label %n1_internal_invalid\n\
      n1_step_leave:\n\
        %n1_step_leave_frames_after = sub i64 %n1_step_leave_frames, 1\n\
        %n1_step_leave_depth_after = sub i32 %n1_step_leave_depth, 1\n\
        %n1_step_leave_storage_after = sub i64 %n1_step_leave_storage, 64\n\
        store i64 %n1_step_leave_frames_after, ptr %n1_frame_len_ptr, align 8\n\
        store i32 %n1_step_leave_depth_after, ptr %n1_call_depth_ptr, align 4\n\
        store i64 %n1_step_leave_storage_after, ptr %n1_logical_storage_ptr, align 8\n\
        %n1_leave391_parent = or i32 %n1_parent_activation, 0\n  %n1_leave391_child = or i32 %n1_callee_activation, 0\n");
    out.push_str(&activation_leave_event_fragment(
        validated,
        sites.step_return,
        9,
        391,
    )?);
    out.push_str("  %n1_ev392_activation = or i32 %n1_callee_activation, 0\n  %n1_ev392_subject = or i32 %n1_step_return_work, 0\n  %n1_ev392_next_work = or i32 %n1_callee_work, 0\n");
    out.push_str(&complete_event_fragment(
        validated,
        sites.step_return,
        ret_relation,
        10,
        392,
    )?);
    out.push_str("  %n1_ev393_activation = or i32 %n1_callee_activation, 0\n  %n1_ev393_subject = or i32 %n1_callee_work, 0\n  %n1_ev393_next_work = or i32 %n1_parent_work, 0\n");
    out.push_str(&complete_event_fragment(
        validated,
        sites.step_entry,
        entry_relation,
        8,
        393,
    )?);
    out.push_str(&direct_callee_return_fragment(validated, 394, false)?);
    Ok(out)
}

/// Private Step definition shared by the two named short entries. Its exact
/// source/object/entry binding is a later independent P1 obligation.
pub(super) fn short_step_callee_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
) -> Result<String, &'static str> {
    let sites = super::short::select(validated)?;
    let mut out = short_step_entry_fragment(validated)?;
    out.push_str(&short_step_arithmetic_fragment(validated)?);
    out.push_str(&short_step_success_fragment(validated)?);
    out.push_str(&short_step_trap_fragment(validated)?);
    for (operation, template_index, cut_site) in [
        (sites.step_entry, 0, 320),
        (sites.step_entry, 2, 322),
        (sites.step_entry, 3, 323),
        (sites.step_return, 0, 330),
        (sites.step_return, 4, 386),
        (sites.step_subtract, 0, 340),
        (sites.step_subtract, 2, 342),
        (sites.step_subtract, 3, 343),
        (sites.step_subtract, 4, 344),
        (sites.step_subtract, 17, 382),
        (sites.step_parameter, 0, 350),
        (sites.step_parameter, 2, 352),
        (sites.step_parameter, 3, 353),
        (sites.step_minus_three, 0, 360),
        (sites.step_minus_three, 2, 362),
        (sites.step_minus_three, 3, 363),
    ] {
        out.push_str(&callee_limit_fragment(
            validated,
            operation,
            template_index,
            cut_site,
        )?);
    }
    out.push_str("n1_internal_invalid:\n  %n1_invalid_ptr = getelementptr %N1CallState, ptr %n1_state, i32 0, i32 17\n  store i32 1, ptr %n1_invalid_ptr, align 4\n  ret void\n}\n");
    Ok(out)
}

/// Direct root Return through actual delivery and root leave. Final census,
/// work completion, terminal status and stop paths remain separate duties.
fn root_return_delivery_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    root_return: usize,
    source: usize,
) -> Result<String, &'static str> {
    use super::plan::{CutKind, EventKind, EventOperand};
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(super::plan::Backend::DirectLlvm) {
        return Err("wrong backend association");
    }
    let facts = plan.operations[root_return]
        .facts
        .as_ref()
        .ok_or("missing Return facts")?;
    if facts.slots.len() != 1
        || facts.template.len() < 12
        || facts.template[4].cut != Some(CutKind::LogicalStorage)
        || facts.template[6].kind != EventKind::SlotTransfer
        || facts.template[7].kind != EventKind::SlotWrite
        || facts.template[8].kind != EventKind::ActivationLeave
        || facts.template[9].kind != EventKind::ReturnDeliver
        || facts.template[8].activation != EventOperand::Constant(0)
    {
        return Err("unsupported Return delivery template");
    }
    let mut out = String::from(
        "  %n1_ret_pending_tasks = load i64, ptr %n1_task_len_ptr, align 8\n\
        %n1_ret_pending_values = load i64, ptr %n1_value_len_ptr, align 8\n\
        %n1_ret_tasks_ok = icmp ne i64 %n1_ret_pending_tasks, 0\n\
        %n1_ret_values_ok = icmp ne i64 %n1_ret_pending_values, 0\n\
        %n1_ret_pending_ok = and i1 %n1_ret_tasks_ok, %n1_ret_values_ok\n\
        br i1 %n1_ret_pending_ok, label %n1_ret_pop, label %n1_internal_invalid\n\
      n1_ret_pop:\n\
        %n1_ret_tasks_after_pop = sub i64 %n1_ret_pending_tasks, 1\n\
        %n1_ret_values_after_pop = sub i64 %n1_ret_pending_values, 1\n\
        store i64 %n1_ret_tasks_after_pop, ptr %n1_task_len_ptr, align 8\n\
        store i64 %n1_ret_values_after_pop, ptr %n1_value_len_ptr, align 8\n\
        %n1_storage150_current = load i64, ptr %n1_logical_storage_ptr, align 8\n\
        %n1_ret_value_cap0 = load i64, ptr %n1_value_cap_ptr, align 8\n\
        %n1_ret_value_grows = icmp eq i64 %n1_ret_values_after_pop, %n1_ret_value_cap0\n\
        %n1_storage150_growth = select i1 %n1_ret_value_grows, i64 48, i64 0\n\
        %n1_ev150_activation = or i32 %n1_root_activation, 0\n",
    );
    out.push_str(&storage_cut_fragment(validated, root_return, 4, 150)?);
    out.push_str("  store i64 %n1_cut150_after, ptr %n1_logical_storage_ptr, align 8\n\
                  %n1_ret_value_delta = zext i1 %n1_ret_value_grows to i64\n\
                  %n1_ret_value_cap1 = add i64 %n1_ret_value_cap0, %n1_ret_value_delta\n\
                  %n1_ret_value_len1 = add i64 %n1_ret_values_after_pop, 1\n\
                  store i64 %n1_ret_value_cap1, ptr %n1_value_cap_ptr, align 8\n\
                  store i64 %n1_ret_value_len1, ptr %n1_value_len_ptr, align 8\n\
                  %n1_delivery_generation_ptr = alloca i32, align 4\n\
                  store i32 0, ptr %n1_delivery_generation_ptr, align 4\n\
                  %n1_delivery_generation_before = load i32, ptr %n1_delivery_generation_ptr, align 4\n\
                  %n1_slot151_generation = add i32 %n1_delivery_generation_before, 1\n\
                  store i32 %n1_slot151_generation, ptr %n1_delivery_generation_ptr, align 4\n\
                  %n1_slot151_activation = or i32 %n1_root_activation, 0\n");
    out.push_str(&slot_reserve_with_event_fragment(
        validated,
        root_return,
        5,
        root_return,
        0,
        151,
    )?);
    out.push_str("  %n1_ev152_activation = or i32 %n1_root_activation, 0\n");
    out.push_str(&slot_transfer_with_event_fragment(
        validated,
        root_return,
        6,
        source,
        0,
        root_return,
        0,
        152,
    )?);
    out.push_str(&slot_vacate_with_event_fragment(
        validated,
        root_return,
        7,
        source,
        0,
        153,
    )?);
    out.push_str(
        "  %n1_ret_frame_before = load i64, ptr %n1_frame_len_ptr, align 8\n\
                  %n1_ret_call_before = load i32, ptr %n1_call_depth_ptr, align 4\n\
                  %n1_ret_frame_ok = icmp ne i64 %n1_ret_frame_before, 0\n\
                  %n1_ret_call_ok = icmp ne i32 %n1_ret_call_before, 0\n\
                  %n1_ret_leave_ok = and i1 %n1_ret_frame_ok, %n1_ret_call_ok\n\
                  br i1 %n1_ret_leave_ok, label %n1_ret_leave, label %n1_internal_invalid\n\
                n1_ret_leave:\n\
                  %n1_ret_frame_after = sub i64 %n1_ret_frame_before, 1\n\
                  %n1_ret_call_after = sub i32 %n1_ret_call_before, 1\n\
                  store i64 %n1_ret_frame_after, ptr %n1_frame_len_ptr, align 8\n\
                  store i32 %n1_ret_call_after, ptr %n1_call_depth_ptr, align 4\n\
                  %n1_leave154_parent = or i32 0, 0\n\
                  %n1_leave154_child = or i32 %n1_root_activation, 0\n",
    );
    out.push_str(&activation_leave_event_fragment(
        validated,
        root_return,
        8,
        154,
    )?);
    out.push_str(&return_delivery_event_fragment(
        validated,
        root_return,
        root_return,
        0,
        9,
        155,
    )?);
    Ok(out)
}

pub(super) fn short_return_delivery_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
) -> Result<String, &'static str> {
    let sites = super::short::select(validated)?;
    root_return_delivery_fragment(validated, sites.root_return, sites.and)
}

pub(super) fn wide_return_delivery_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
) -> Result<String, &'static str> {
    let sites = super::wide::select(validated)?;
    root_return_delivery_fragment(validated, sites.root_return, sites.binary)
}

/// Complete the direct normal work chain and seal evidence after final result
/// extraction. This does not supply failure labels or the deliberate RHS.
fn root_normal_terminal_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    root_entry: usize,
    root_return: usize,
) -> Result<String, &'static str> {
    use super::plan::{Backend, EventKind, EventOperand};
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(Backend::DirectLlvm) {
        return Err("wrong backend association");
    }
    let ret = &plan.operations[root_return];
    let ret_facts = ret.facts.as_ref().ok_or("missing Return facts")?;
    let root_facts = plan.operations[root_entry]
        .facts
        .as_ref()
        .ok_or("missing root facts")?;
    if ret_facts.template.len() < 12
        || root_facts.template.len() < 7
        || ret_facts.template[10].kind != EventKind::OpComplete
        || root_facts.template[6].kind != EventKind::OpComplete
        || ret_facts.template[11].kind != EventKind::Terminal
        || ret_facts.template[10].activation != EventOperand::ActivationId
        || root_facts.template[6].activation != EventOperand::ActivationId
        || ret_facts.template[11].activation != EventOperand::ActivationId
    {
        return Err("unsupported normal terminal template");
    }
    let incoming =
        super::plan::contained_relationship(plan, root_entry, root_entry, root_return, None)
            .map_err(|_| "missing Return relation")?;
    let root = super::plan::root_relationship(plan).map_err(|_| "missing root relation")?;
    let function = u32::try_from(ret.function.0).map_err(|_| "terminal function overflow")?;
    let block = u32::try_from(ret.block.0).map_err(|_| "terminal block overflow")?;
    let origin = match ret.origin_kind {
        crate::mir::OriginKind::FunctionBoundary => 1u32,
        crate::mir::OriginKind::Statement => 2,
        crate::mir::OriginKind::If => 3,
        crate::mir::OriginKind::While => 4,
        _ => return Err("unsupported terminal origin"),
    };
    let mut out = String::from(
        "  %n1_final_frames = load i64, ptr %n1_frame_len_ptr, align 8\n\
        %n1_final_tasks = load i64, ptr %n1_task_len_ptr, align 8\n\
        %n1_final_values_before = load i64, ptr %n1_value_len_ptr, align 8\n\
        %n1_final_call_depth = load i32, ptr %n1_call_depth_ptr, align 4\n\
        %n1_final_expr_depth = load i32, ptr %n1_expression_depth_ptr, align 4\n\
        %n1_final_frames_ok = icmp eq i64 %n1_final_frames, 0\n\
        %n1_final_tasks_ok = icmp eq i64 %n1_final_tasks, 0\n\
        %n1_final_values_ok = icmp eq i64 %n1_final_values_before, 1\n\
        %n1_final_call_ok = icmp eq i32 %n1_final_call_depth, 0\n\
        %n1_final_expr_ok = icmp eq i32 %n1_final_expr_depth, 0\n\
        %n1_final_ok1 = and i1 %n1_final_frames_ok, %n1_final_tasks_ok\n\
        %n1_final_ok2 = and i1 %n1_final_values_ok, %n1_final_call_ok\n\
        %n1_final_ok3 = and i1 %n1_final_ok1, %n1_final_ok2\n\
        %n1_final_ok = and i1 %n1_final_ok3, %n1_final_expr_ok\n\
        br i1 %n1_final_ok, label %n1_final_extract, label %n1_internal_invalid\n\
      n1_final_extract:\n\
        %n1_final_values = sub i64 %n1_final_values_before, 1\n\
        store i64 %n1_final_values, ptr %n1_value_len_ptr, align 8\n\
        %n1_ev156_activation = or i32 %n1_root_activation, 0\n\
        %n1_ev156_subject = or i32 %n1_return_work, 0\n\
        %n1_ev156_next_work = or i32 %n1_root_work, 0\n",
    );
    out.push_str(&complete_event_fragment(
        validated,
        root_return,
        incoming,
        10,
        156,
    )?);
    out.push_str(
        "  %n1_ev157_activation = or i32 %n1_root_activation, 0\n\
                  %n1_ev157_subject = or i32 %n1_root_work, 0\n",
    );
    out.push_str(&complete_event_fragment(
        validated, root_entry, root, 6, 157,
    )?);
    out.push_str(
        "  %n1_final_frames32 = trunc i64 %n1_final_frames to i32\n\
                  %n1_final_values32 = trunc i64 %n1_final_values to i32\n",
    );
    for (name, index, value) in [
        ("function", 8, function.to_string()),
        ("block", 9, block.to_string()),
        ("origin", 10, origin.to_string()),
        ("frames", 28, "%n1_final_frames32".to_owned()),
        ("values", 29, "%n1_final_values32".to_owned()),
    ] {
        out.push_str(&format!("  %n1_final_{name}_header = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 0, i32 {index}\n  store i32 {value}, ptr %n1_final_{name}_header, align 4\n"));
    }
    out.push_str(&terminal_primary_fragment(validated, 160, 2)?);
    out.push_str("  %n1_ev158_activation = or i32 %n1_root_activation, 0\n");
    out.push_str(&terminal_event_fragment(validated, root_return, 11, 158)?);
    out.push_str(&evidence_seal_fragment(validated, 159)?);
    Ok(out)
}

pub(super) fn short_normal_terminal_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
) -> Result<String, &'static str> {
    let sites = super::short::select(validated)?;
    root_normal_terminal_fragment(validated, sites.root_entry, sites.root_return)
}

pub(super) fn wide_normal_terminal_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
) -> Result<String, &'static str> {
    let sites = super::wide::select(validated)?;
    root_normal_terminal_fragment(validated, sites.root_entry, sites.root_return)
}

/// The direct normal path is retained privately until every required RHS,
/// failure and callee block has been appended and independently validated.
pub(super) struct ShortAssembly {
    source: String,
}

/// Private partial roots for two separately associated entries sharing one
/// Step callee. The missing true-And continuation prevents product emission.
pub(super) struct ShortPairAssembly {
    normal: String,
    control: String,
    callee: String,
}

/// Necessary framing only: one module ABI prefix, distinct entry symbols and
/// the fixed direct Step definition. This does not validate IR or authorize
/// source publication, code execution, or a product seal.
fn short_pair_framing(normal: &str, control: &str, callee: &str) -> bool {
    let normal_symbol = "define void @b38_n1_llvm_short(";
    let control_symbol = "define void @b38_n1_llvm_short_rhs_control(";
    normal.starts_with(ABI_DECLARATIONS)
        && normal.matches(ABI_DECLARATIONS).count() == 1
        && !control.contains(ABI_DECLARATIONS)
        && !callee.contains(ABI_DECLARATIONS)
        && normal.matches(normal_symbol).count() == 1
        && !normal.contains(control_symbol)
        && control.matches(control_symbol).count() == 1
        && !control.contains(normal_symbol)
        && callee.starts_with("define internal void @n1_f1(")
        && !callee.contains(normal_symbol)
        && !callee.contains(control_symbol)
}

fn short_root_partial<'p, 'a>(
    validated: &super::plan::ValidatedPlan<'p, 'a>,
    product: &super::plan::PlannedProduct<'p, 'a>,
    entry: super::plan::ProductEntry,
) -> Result<String, &'static str> {
    use super::plan::ProductEntry;
    let sites = super::short::select(validated)?;
    let mut out = match entry {
        ProductEntry::Normal => short_entry_prefix(validated, product)?,
        ProductEntry::ShortRhsControl => short_rhs_control_entry_prefix(validated, product)?,
    };
    out.push_str(&short_initial_flow_fragment(validated)?);
    out.push_str(&short_return_start_fragment(validated)?);
    out.push_str(&short_and_start_fragment(validated)?);
    out.push_str(&match entry {
        ProductEntry::Normal => short_literal_and_false_fragment(validated)?,
        ProductEntry::ShortRhsControl => short_rhs_control_literal_fragment(validated, product)?,
    });
    out.push_str(&short_return_delivery_fragment(validated)?);
    out.push_str(&short_normal_terminal_fragment(validated)?);
    for (operation, template_index, cut_site) in [
        (sites.root_entry, 5, 105),
        (sites.root_return, 0, 110),
        (sites.root_return, 2, 112),
        (sites.root_return, 4, 150),
        (sites.and, 0, 120),
        (sites.and, 2, 122),
        (sites.and, 3, 123),
        (sites.and, 7, 140),
        (sites.left_false, 0, 130),
        (sites.left_false, 2, 132),
        (sites.left_false, 3, 133),
    ] {
        out.push_str(&root_limit_fragment(
            validated,
            operation,
            template_index,
            cut_site,
        )?);
    }
    for (template_index, cut_site) in [(0, 100), (2, 102), (3, 103)] {
        out.push_str(&root_pre_frame_limit_fragment(
            validated,
            template_index,
            cut_site,
        )?);
    }
    out.push_str(&match entry {
        ProductEntry::Normal => short_rhs_normal_call_fragment(validated, product)?,
        ProductEntry::ShortRhsControl => short_rhs_control_call_fragment(validated, product)?,
    });
    // The selected Step traps before equality's zero operand. A surprising
    // RUNNING return must stay unsealed rather than fabricate completion.
    out.push_str("  br label %n1_internal_invalid\n");
    for (operation, template_index, cut_site) in [
        (sites.equality, 0, 190),
        (sites.equality, 2, 192),
        (sites.equality, 3, 193),
        (sites.step_call, 0, 200),
        (sites.step_call, 2, 202),
        (sites.step_call, 3, 203),
        (sites.step_argument, 0, 210),
        (sites.step_argument, 2, 212),
        (sites.step_argument, 3, 213),
    ] {
        out.push_str(&root_limit_fragment(
            validated,
            operation,
            template_index,
            cut_site,
        )?);
    }
    out.push_str(&format!("n1_call_stop{}:\n  ret void\n", sites.step_call));
    out.push_str("n1_internal_invalid:\n  ret void\n}\n");
    Ok(out)
}

pub(super) fn assemble_short_pair<'p, 'a>(
    validated: &super::plan::ValidatedPlan<'p, 'a>,
    normal: &super::plan::PlannedProduct<'p, 'a>,
    control: &super::plan::PlannedProduct<'p, 'a>,
) -> Result<ShortPairAssembly, &'static str> {
    let _ = super::short::rhs_control_limits_proposal(validated, control)?;
    let pair = ShortPairAssembly {
        normal: short_root_partial(validated, normal, super::plan::ProductEntry::Normal)?,
        control: short_root_partial(
            validated,
            control,
            super::plan::ProductEntry::ShortRhsControl,
        )?,
        callee: short_step_callee_fragment(validated)?,
    };
    if !short_pair_framing(&pair.normal, &pair.control, &pair.callee) {
        return Err("short pair framing");
    }
    Ok(pair)
}

/// Private wide construction cannot become a product without complete plan
/// and path replay, actual product authentication and required controls.
pub(super) struct WideAssembly {
    root: String,
    callee: String,
}

pub(super) fn assemble_wide_paths<'p, 'a>(
    validated: &super::plan::ValidatedPlan<'p, 'a>,
    product: &super::plan::PlannedProduct<'p, 'a>,
) -> Result<WideAssembly, &'static str> {
    let mut root = wide_entry_prefix(validated, product)?;
    root.push_str(&wide_initial_flow_fragment(validated)?);
    root.push_str(&wide_return_start_fragment(validated)?);
    root.push_str(&wide_binary_call_fragment(validated)?);
    root.push_str(&wide_right_literal_fragment(validated)?);
    root.push_str(&wide_arithmetic_fragment(validated)?);
    root.push_str(&wide_binary_success_fragment(validated)?);
    root.push_str(&wide_return_delivery_fragment(validated)?);
    root.push_str(&wide_normal_terminal_fragment(validated)?);
    root.push_str(&wide_trap_fragment(validated)?);
    let sites = super::wide::select(validated)?;
    for (operation, template_index, cut_site) in [
        (sites.root_entry, 5, 105),
        (sites.root_return, 0, 110),
        (sites.root_return, 2, 112),
        (sites.root_return, 4, 150),
        (sites.binary, 0, 120),
        (sites.binary, 2, 122),
        (sites.binary, 3, 123),
        (sites.binary, 4, 124),
        (sites.binary, 16, 172),
        (sites.call, 0, 300),
        (sites.call, 2, 302),
        (sites.right, 0, 140),
        (sites.right, 2, 142),
        (sites.right, 3, 143),
    ] {
        root.push_str(&root_limit_fragment(
            validated,
            operation,
            template_index,
            cut_site,
        )?);
    }
    for (template_index, cut_site) in [(0, 100), (2, 102), (3, 103)] {
        root.push_str(&root_pre_frame_limit_fragment(
            validated,
            template_index,
            cut_site,
        )?);
    }
    root.push_str(&format!("n1_call_stop{}:\n  ret void\n", sites.call));
    // Admission precedes every branch to this label; preserve RUNNING.
    root.push_str("n1_internal_invalid:\n  ret void\n}\n");
    let mut callee = wide_seed_entry_fragment(validated)?;
    callee.push_str(&wide_seed_literal_fragment(validated)?);
    callee.push_str(&wide_seed_delivery_fragment(validated)?);
    for (operation, template_index, cut_site) in [
        (sites.seed_entry, 0, 320),
        (sites.seed_entry, 2, 322),
        (sites.seed_entry, 3, 323),
        (sites.seed_return, 0, 330),
        (sites.seed_return, 2, 332),
        (sites.seed_return, 4, 350),
        (sites.seed_literal, 0, 340),
        (sites.seed_literal, 2, 342),
        (sites.seed_literal, 3, 343),
    ] {
        callee.push_str(&callee_limit_fragment(
            validated,
            operation,
            template_index,
            cut_site,
        )?);
    }
    callee.push_str("n1_internal_invalid:\n  %n1_invalid_ptr = getelementptr %N1CallState, ptr %n1_state, i32 0, i32 17\n  store i32 1, ptr %n1_invalid_ptr, align 4\n  ret void\n}\n");
    Ok(WideAssembly { root, callee })
}

pub(super) fn assemble_short_normal_path<'p, 'a>(
    validated: &super::plan::ValidatedPlan<'p, 'a>,
    product: &super::plan::PlannedProduct<'p, 'a>,
) -> Result<ShortAssembly, &'static str> {
    let mut source = short_entry_prefix(validated, product)?;
    source.push_str(&short_initial_flow_fragment(validated)?);
    source.push_str(&short_return_start_fragment(validated)?);
    source.push_str(&short_and_start_fragment(validated)?);
    source.push_str(&short_literal_and_false_fragment(validated)?);
    source.push_str(&short_return_delivery_fragment(validated)?);
    source.push_str(&short_normal_terminal_fragment(validated)?);
    let sites = super::short::select(validated)?;
    for (operation, template_index, cut_site) in [
        (sites.root_entry, 5, 105),
        (sites.root_return, 0, 110),
        (sites.root_return, 2, 112),
        (sites.root_return, 4, 150),
        (sites.and, 0, 120),
        (sites.and, 2, 122),
        (sites.and, 3, 123),
        (sites.and, 7, 140),
        (sites.left_false, 0, 130),
        (sites.left_false, 2, 132),
        (sites.left_false, 3, 133),
    ] {
        source.push_str(&root_limit_fragment(
            validated,
            operation,
            template_index,
            cut_site,
        )?);
    }
    for (template_index, cut_site) in [(0, 100), (2, 102), (3, 103)] {
        source.push_str(&root_pre_frame_limit_fragment(
            validated,
            template_index,
            cut_site,
        )?);
    }
    Ok(ShortAssembly { source })
}

/// Emit the short-circuit decision only; the enclosing emitter must realize
/// its independently validated child/skip transitions and join.
pub(super) fn short_circuit_branch(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    ordinal: usize,
) -> Result<String, &'static str> {
    use super::plan::{SlotRole, SlotValueKind};
    use crate::hir::{BinaryOp, ExprKind};
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(super::plan::Backend::DirectLlvm) {
        return Err("wrong backend association");
    }
    let op = plan.operations.get(ordinal).ok_or("missing operation")?;
    op.facts
        .as_ref()
        .ok_or("missing validated operation facts")?;
    if !matches!(
        op.expression.as_ref().map(|e| &e.kind),
        Some(ExprKind::Binary {
            op: BinaryOp::And,
            ..
        })
    ) || op.children.len() != 2
    {
        return Err("not a validated short-circuit operation");
    }
    let left = op.children[0];
    let child = plan
        .operations
        .get(left)
        .ok_or("missing And left operand")?;
    let facts = child.facts.as_ref().ok_or("missing left operand facts")?;
    let mut slots = facts.slots.iter().filter(|slot| {
        slot.operation == left
            && slot.owner_function == child.function
            && usize::try_from(slot.subject).ok() == Some(left)
            && slot.color < 16
            && matches!(slot.role, SlotRole::Expression | SlotRole::ControlValue)
            && slot.value_kind == SlotValueKind::Bool
            && slot.nominal_type == 0xffff_fffe
    });
    let color = slots.next().ok_or("missing And condition slot")?.color;
    if slots.next().is_some() {
        return Err("ambiguous And condition slot");
    }
    Ok(format!("  %n1_and{ordinal}_ptr = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 3, i32 {color}, i32 10\n\
                %n1_and{ordinal}_value = load i64, ptr %n1_and{ordinal}_ptr, align 8\n\
                %n1_and{ordinal}_condition = icmp ne i64 %n1_and{ordinal}_value, 0\n\
                br i1 %n1_and{ordinal}_condition, label %n1_and_rhs{ordinal}, label %n1_and_short{ordinal}\n"))
}

/// Bind the short-edge result to the actual carrier-derived i1 condition.
pub(super) fn short_result_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    ordinal: usize,
) -> Result<String, &'static str> {
    use crate::{
        ast::BinaryOp,
        hir::{ExprKind, ExprType},
    };
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(super::plan::Backend::DirectLlvm) {
        return Err("wrong backend association");
    }
    let expr = plan
        .operations
        .get(ordinal)
        .and_then(|op| op.expression.as_ref())
        .ok_or("missing And")?;
    if expr.ty != ExprType::Bool
        || !matches!(
            &expr.kind,
            ExprKind::Binary {
                op: BinaryOp::And,
                ..
            }
        )
    {
        return Err("not an And expression");
    }
    Ok(format!(
        "  %n1_v{ordinal} = or i1 %n1_and{ordinal}_condition, false\n"
    ))
}

/// Store the selected actual State field; publication/event transitions must
/// be emitted before and after it as specified by the validated template.
pub(super) fn state_field_store(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    ordinal: usize,
    slot_index: usize,
    field: u8,
    value: u32,
) -> Result<String, &'static str> {
    use super::plan::{SlotRole, SlotValueKind};
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(super::plan::Backend::DirectLlvm) {
        return Err("wrong backend association");
    }
    let op = plan.operations.get(ordinal).ok_or("missing operation")?;
    let slot = op
        .facts
        .as_ref()
        .and_then(|f| f.slots.get(slot_index))
        .ok_or("missing slot site")?;
    if slot.value_kind != SlotValueKind::State || slot.color >= 16 || field > 1 {
        return Err("invalid State slot field");
    }
    let allowed = match op.expression.as_ref().map(|e| &e.kind) {
        Some(crate::hir::ExprKind::RecordConstruct { fields, .. }) =>
            slot.role == SlotRole::RecordBuild && u32::try_from(ordinal).ok() == Some(slot.subject) &&
            fields.iter().position(|init| init.field.0 == usize::from(field))
                .and_then(|index| op.children.get(index)).copied() == Some(value as usize),
        _ => plan.functions.iter().find(|f| f.id == op.function)
            .and_then(|f| f.blocks.iter().find(|b| b.id == op.block))
            .and_then(|b| b.statements.get(op.statement))
            .map_or(false, |statement| matches!(statement,
                crate::mir::Statement::CopyFieldAssign { owner, field: target, .. }
                if slot.role == SlotRole::Local && slot.subject as usize == owner.0 && target.0 == usize::from(field) && op.children.as_slice() == [value as usize])),
    };
    if !allowed {
        return Err("State field target mismatch");
    }
    let member = 10 + u32::from(field);
    Ok(format!("  %n1_field_ptr{ordinal}_{field} = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 3, i32 {}, i32 {member}\n  store i64 %n1_v{value}, ptr %n1_field_ptr{ordinal}_{field}, align 8\n", slot.color))
}

/// Load a validated scalar slot into a typed generated SSA value.
pub(super) fn scalar_slot_load(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    ordinal: usize,
    slot_index: usize,
) -> Result<String, &'static str> {
    use super::plan::{SlotRole, SlotValueKind};
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(super::plan::Backend::DirectLlvm) {
        return Err("wrong backend association");
    }
    let op = plan.operations.get(ordinal).ok_or("missing operation")?;
    let slot = op
        .facts
        .as_ref()
        .and_then(|f| f.slots.get(slot_index))
        .ok_or("missing slot site")?;
    let expected_subject = u32::try_from(ordinal).map_err(|_| "operation identity overflow")?;
    let identity = match op.expression.as_ref().map(|e| &e.kind) {
        Some(crate::hir::ExprKind::Local(id)) => {
            slot.role == SlotRole::Local && slot.subject as usize == id.0
        }
        Some(crate::hir::ExprKind::Parameter(id)) => {
            (slot.role == SlotRole::Parameter && slot.subject as usize == id.0)
                || (slot.role == SlotRole::Expression
                    && slot.operation == ordinal
                    && slot.owner_function == op.function
                    && slot.subject == expected_subject)
        }
        Some(crate::hir::ExprKind::Call { .. }) => {
            slot.role == SlotRole::CallResult && slot.subject == expected_subject
        }
        Some(_) => {
            matches!(slot.role, SlotRole::Expression | SlotRole::ControlValue)
                && slot.subject == expected_subject
        }
        None => false,
    };
    if !identity || slot.color >= 16 {
        return Err("invalid scalar slot");
    }
    let load = format!("  %n1_scalar_ptr{ordinal} = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 3, i32 {}, i32 10\n", slot.color);
    match slot.value_kind {
        SlotValueKind::Bool => Ok(format!("{load}  %n1_scalar_bits{ordinal} = load i64, ptr %n1_scalar_ptr{ordinal}, align 8\n  %n1_v{ordinal} = trunc i64 %n1_scalar_bits{ordinal} to i1\n")),
        SlotValueKind::Range => Ok(format!("{load}  %n1_v{ordinal} = load i64, ptr %n1_scalar_ptr{ordinal}, align 8\n")),
        _ => Err("slot is not a scalar"),
    }
}

/// Load a field from the actual plan-selected State slot. The surrounding
/// emitter remains responsible for its validated observation and cuts.
pub(super) fn state_field_load(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    ordinal: usize,
    slot_index: usize,
) -> Result<String, &'static str> {
    use super::plan::SlotValueKind;
    use crate::hir::ExprKind;
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(super::plan::Backend::DirectLlvm) {
        return Err("wrong backend association");
    }
    let op = plan.operations.get(ordinal).ok_or("missing operation")?;
    let slot = op
        .facts
        .as_ref()
        .and_then(|f| f.slots.get(slot_index))
        .ok_or("missing slot site")?;
    let Some(ExprKind::CopyFieldRead {
        owner: crate::hir::Place::Local(owner),
        field,
        ..
    }) = op.expression.as_ref().map(|e| &e.kind)
    else {
        return Err("not an admitted local field read");
    };
    if slot.value_kind != SlotValueKind::State
        || slot.role != super::plan::SlotRole::Local
        || slot.subject as usize != owner.0
        || slot.color >= 16
        || field.0 > 1
    {
        return Err("invalid State field");
    }
    let member = 10 + field.0;
    Ok(format!("  %n1_field_load_ptr{ordinal} = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 3, i32 {}, i32 {member}\n  %n1_v{ordinal} = load i64, ptr %n1_field_load_ptr{ordinal}, align 8\n", slot.color))
}

/// Direct internal call using the real carrier; the caller emits argument and
/// result transfers and both continuation and terminal-unwind paths.
pub(super) fn direct_call_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    ordinal: usize,
) -> Result<String, &'static str> {
    use crate::hir::ExprKind;
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(super::plan::Backend::DirectLlvm) {
        return Err("wrong backend association");
    }
    let op = plan.operations.get(ordinal).ok_or("missing operation")?;
    op.facts
        .as_ref()
        .ok_or("missing validated operation facts")?;
    let Some(ExprKind::Call {
        function,
        arguments,
    }) = op.expression.as_ref().map(|e| &e.kind)
    else {
        return Err("not a call");
    };
    if arguments.len() != op.children.len() || !plan.functions.iter().any(|f| f.id == *function) {
        return Err("unvalidated call closure");
    }
    let fields = [
        ("next_work", "i32", 4),
        ("next_activation", "i32", 4),
        ("call_depth", "i32", 4),
        ("expression_depth", "i32", 4),
        ("logical_storage", "i64", 8),
        ("frame_len", "i64", 8),
        ("frame_cap", "i64", 8),
        ("task_len", "i64", 8),
        ("task_cap", "i64", 8),
        ("value_len", "i64", 8),
        ("value_cap", "i64", 8),
    ];
    let mut out = format!("  %n1_call{ordinal}_work_valid = icmp ne i32 %n1_call{ordinal}_work, 0\n\
        %n1_call{ordinal}_child_valid = icmp ne i32 %n1_call{ordinal}_child_work, 0\n\
        %n1_call{ordinal}_activation_valid = icmp ne i32 %n1_call{ordinal}_activation, 0\n\
        %n1_call{ordinal}_origin_low = icmp uge i32 %n1_call{ordinal}_origin, 1\n\
        %n1_call{ordinal}_origin_high = icmp ule i32 %n1_call{ordinal}_origin, 4\n\
        %n1_call{ordinal}_ids_valid = and i1 %n1_call{ordinal}_work_valid, %n1_call{ordinal}_activation_valid\n\
        %n1_call{ordinal}_origin_valid = and i1 %n1_call{ordinal}_origin_low, %n1_call{ordinal}_origin_high\n\
        %n1_call{ordinal}_input_valid = and i1 %n1_call{ordinal}_ids_valid, %n1_call{ordinal}_origin_valid\n\
        %n1_call{ordinal}_state_valid = and i1 %n1_call{ordinal}_input_valid, %n1_call{ordinal}_child_valid\n\
        br i1 %n1_call{ordinal}_state_valid, label %n1_call{ordinal}_state_ready, label %n1_internal_invalid\n\
      n1_call{ordinal}_state_ready:\n");
    for (index, (name, ty, align)) in fields.iter().enumerate() {
        out.push_str(&format!("  %n1_spill{ordinal}_{name} = load {ty}, ptr %n1_{name}_ptr, align {align}\n  %n1_spill{ordinal}_{name}_ptr = getelementptr %N1CallState, ptr %n1_state, i32 0, i32 {index}\n  store {ty} %n1_spill{ordinal}_{name}, ptr %n1_spill{ordinal}_{name}_ptr, align {align}\n"));
    }
    let caller_function = u32::try_from(op.function.0).map_err(|_| "caller function overflow")?;
    let caller_block = u32::try_from(op.block.0).map_err(|_| "caller block overflow")?;
    for (index, name, value) in [
        (11, "work", format!("%n1_call{ordinal}_work")),
        (12, "activation", format!("%n1_call{ordinal}_activation")),
        (13, "function", caller_function.to_string()),
        (14, "block", caller_block.to_string()),
        (15, "origin", format!("%n1_call{ordinal}_origin")),
        (16, "child_work", format!("%n1_call{ordinal}_child_work")),
    ] {
        out.push_str(&format!("  %n1_call{ordinal}_caller_{name}_ptr = getelementptr %N1CallState, ptr %n1_state, i32 0, i32 {index}\n  store i32 {value}, ptr %n1_call{ordinal}_caller_{name}_ptr, align 4\n"));
    }
    out.push_str(&format!("  %n1_call{ordinal}_invalid_ptr = getelementptr %N1CallState, ptr %n1_state, i32 0, i32 17\n  store i32 0, ptr %n1_call{ordinal}_invalid_ptr, align 4\n"));
    out.push_str(&format!(
        "  call void @n1_f{}(ptr %n1_carrier, ptr %n1_state)\n",
        function.0
    ));
    out.push_str(&format!("  %n1_call{ordinal}_invalid = load i32, ptr %n1_call{ordinal}_invalid_ptr, align 4\n  %n1_call{ordinal}_valid = icmp eq i32 %n1_call{ordinal}_invalid, 0\n  br i1 %n1_call{ordinal}_valid, label %n1_call{ordinal}_reconcile, label %n1_internal_invalid\nn1_call{ordinal}_reconcile:\n"));
    for (name, ty, align) in fields {
        out.push_str(&format!("  %n1_reload{ordinal}_{name} = load {ty}, ptr %n1_spill{ordinal}_{name}_ptr, align {align}\n  store {ty} %n1_reload{ordinal}_{name}, ptr %n1_{name}_ptr, align {align}\n"));
    }
    out.push_str(&format!("  %n1_call_primary_ptr{ordinal} = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 0, i32 4\n  %n1_call_primary{ordinal} = load i32, ptr %n1_call_primary_ptr{ordinal}, align 4\n  %n1_call_ok{ordinal} = icmp eq i32 %n1_call_primary{ordinal}, 1\n  br i1 %n1_call_ok{ordinal}, label %n1_call_continue{ordinal}, label %n1_call_stop{ordinal}\nn1_call_continue{ordinal}:\n"));
    Ok(out)
}

/// Inline caller bookkeeping in the direct generated callee. The caller's
/// task identity is separate from the callee's static entry identity.
pub(super) fn direct_callee_state_prologue_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
) -> Result<String, &'static str> {
    if validated.plan().association.as_ref().map(|a| a.backend)
        != Some(super::plan::Backend::DirectLlvm)
    {
        return Err("wrong backend association");
    }
    let mut out = String::new();
    for (index, (name, ty, align)) in [
        ("next_work", "i32", 4),
        ("next_activation", "i32", 4),
        ("call_depth", "i32", 4),
        ("expression_depth", "i32", 4),
        ("logical_storage", "i64", 8),
        ("frame_len", "i64", 8),
        ("frame_cap", "i64", 8),
        ("task_len", "i64", 8),
        ("task_cap", "i64", 8),
        ("value_len", "i64", 8),
        ("value_cap", "i64", 8),
    ]
    .iter()
    .enumerate()
    {
        out.push_str(&format!("  %n1_{name}_ptr = alloca {ty}, align {align}\n  %n1_callee_{name}_state = getelementptr %N1CallState, ptr %n1_state, i32 0, i32 {index}\n  %n1_callee_{name}_entry = load {ty}, ptr %n1_callee_{name}_state, align {align}\n  store {ty} %n1_callee_{name}_entry, ptr %n1_{name}_ptr, align {align}\n"));
    }
    out.push_str("  %n1_parent_expression_depth = load i32, ptr %n1_expression_depth_ptr, align 4\n  store i32 0, ptr %n1_expression_depth_ptr, align 4\n");
    for (index, field) in ["work", "activation", "function", "block", "origin"]
        .iter()
        .enumerate()
    {
        let position = index + 11;
        out.push_str(&format!("  %n1_callee_parent_{field}_ptr = getelementptr %N1CallState, ptr %n1_state, i32 0, i32 {position}\n  %n1_parent_{field} = load i32, ptr %n1_callee_parent_{field}_ptr, align 4\n"));
    }
    out.push_str("  %n1_callee_work_ptr = getelementptr %N1CallState, ptr %n1_state, i32 0, i32 16\n  %n1_callee_work = load i32, ptr %n1_callee_work_ptr, align 4\n");
    Ok(out)
}

/// Emit stores of current private counters before each callee return edge.
pub(super) fn direct_callee_state_commit_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    site: u32,
) -> Result<String, &'static str> {
    if validated.plan().association.as_ref().map(|a| a.backend)
        != Some(super::plan::Backend::DirectLlvm)
    {
        return Err("wrong backend association");
    }
    let mut out = String::new();
    for (name, ty, align) in [
        ("next_work", "i32", 4),
        ("next_activation", "i32", 4),
        ("call_depth", "i32", 4),
        ("logical_storage", "i64", 8),
        ("frame_len", "i64", 8),
        ("frame_cap", "i64", 8),
        ("task_len", "i64", 8),
        ("task_cap", "i64", 8),
        ("value_len", "i64", 8),
        ("value_cap", "i64", 8),
    ] {
        out.push_str(&format!("  %n1_callee_commit{site}_{name} = load {ty}, ptr %n1_{name}_ptr, align {align}\n  store {ty} %n1_callee_commit{site}_{name}, ptr %n1_callee_{name}_state, align {align}\n"));
    }
    out.push_str(
        "  store i32 %n1_parent_expression_depth, ptr %n1_callee_expression_depth_state, align 4\n",
    );
    Ok(out)
}

/// Commit current callee bookkeeping before the direct return on either a
/// completed result or an already generated terminal path.
pub(super) fn direct_callee_return_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    site: u32,
    terminal: bool,
) -> Result<String, &'static str> {
    let mut out = direct_callee_state_commit_fragment(validated, site)?;
    if terminal {
        out.push_str(&evidence_seal_fragment(validated, site as usize)?);
    } else {
        out.push_str("  ret void\n");
    }
    Ok(out)
}

/// Begin the approved wide_trap direct call using the actual caller work,
/// task-origin and activation. Result publication remains a later fragment.
pub(super) fn wide_direct_call_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
) -> Result<String, &'static str> {
    use super::plan::{CutKind, EventKind};
    let sites = super::wide::select(validated)?;
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(super::plan::Backend::DirectLlvm) {
        return Err("wrong backend association");
    }
    let facts = plan
        .operations
        .get(sites.call)
        .and_then(|op| op.facts.as_ref())
        .ok_or("missing wide call facts")?;
    if facts.template.len() != 5
        || facts.template[0].cut != Some(CutKind::Fuel)
        || facts.template[1].kind != EventKind::OpReached
        || facts.template[2].cut != Some(CutKind::ExpressionDepth)
        || facts.template[3].kind != EventKind::OpSuspend
        || facts.template[3].child != Some(sites.seed_entry)
        || facts.template[4].kind != EventKind::OpComplete
    {
        return Err("unsupported wide call template");
    }
    let incoming = super::plan::operand_relationship(plan, sites.binary, 0)
        .map_err(|_| "missing wide call relation")?;
    let ordinal = sites.call;
    if incoming.operation as usize != ordinal {
        return Err("wide call relation mismatch");
    }
    let mut out = format!("  %n1_ev300_activation = or i32 %n1_call{ordinal}_activation, 0\n");
    out.push_str(&fuel_cut_event_fragment(validated, ordinal, 0, 300)?);
    out.push_str(&format!(
        "  %n1_ev301_activation = or i32 %n1_call{ordinal}_activation, 0\n\
        %n1_ev301_subject = or i32 %n1_call{ordinal}_work, 0\n\
        %n1_ev301_parent_work = or i32 %n1_call{ordinal}_parent_work, 0\n"
    ));
    out.push_str(&reached_event_fragment(validated, incoming, 1, 301)?);
    out.push_str(&fuel_commit_fragment(validated, 300)?);
    out.push_str(&format!(
        "  %n1_depth302_current = load i32, ptr %n1_expression_depth_ptr, align 4\n\
        %n1_ev302_activation = or i32 %n1_call{ordinal}_activation, 0\n"
    ));
    out.push_str(&depth_cut_fragment(validated, ordinal, 2, 302)?);
    out.push_str(&format!(
        "  %n1_wide_call_depth302 = trunc i64 %n1_cut302_after to i32\n\
        store i32 %n1_wide_call_depth302, ptr %n1_expression_depth_ptr, align 4\n\
        %n1_wide_invoke_tasks = load i64, ptr %n1_task_len_ptr, align 8\n\
        %n1_wide_invoke_capacity = load i64, ptr %n1_task_cap_ptr, align 8\n\
        %n1_wide_invoke_space = icmp ult i64 %n1_wide_invoke_tasks, %n1_wide_invoke_capacity\n\
        br i1 %n1_wide_invoke_space, label %n1_wide_invoke_push, label %n1_internal_invalid\n\
      n1_wide_invoke_push:\n\
        %n1_wide_invoke_pushed = add i64 %n1_wide_invoke_tasks, 1\n\
        store i64 %n1_wide_invoke_pushed, ptr %n1_task_len_ptr, align 8\n\
        %n1_wide_child_before = load i32, ptr %n1_next_work_ptr, align 4\n\
        %n1_wide_child_exhausted = icmp uge i32 %n1_wide_child_before, -2\n\
        br i1 %n1_wide_child_exhausted, label %n1_internal_invalid, label %n1_wide_child_allocate\n\
      n1_wide_child_allocate:\n\
        %n1_call{ordinal}_child_work = add i32 %n1_wide_child_before, 1\n\
        store i32 %n1_call{ordinal}_child_work, ptr %n1_next_work_ptr, align 4\n\
        %n1_ev303_activation = or i32 %n1_call{ordinal}_activation, 0\n\
        %n1_ev303_subject = or i32 %n1_call{ordinal}_work, 0\n\
        %n1_ev303_child_work = or i32 %n1_call{ordinal}_child_work, 0\n"
    ));
    out.push_str(&suspend_event_fragment(validated, ordinal, 3, 303)?);
    out.push_str("  store i64 %n1_wide_invoke_tasks, ptr %n1_task_len_ptr, align 8\n");
    out.push_str(&direct_call_fragment(validated, ordinal)?);
    Ok(out)
}

/// Provisional wide_seed entry through its initial Drive task. It has no
/// complete callee body or failure/return edges and cannot be published.
pub(super) fn wide_seed_entry_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
) -> Result<String, &'static str> {
    let sites = super::wide::select(validated)?;
    seed_entry_fragment(validated, sites.seed_entry, sites.call)
}

/// Private seed-entry prefix for the original `trap` closure. The enclosing
/// callee, every limit suffix and complete validated plan remain necessary.
pub(super) fn trap_seed_entry_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
) -> Result<String, &'static str> {
    let shape =
        super::plan::trap_structure(validated.plan()).map_err(|_| "invalid trap structure")?;
    seed_entry_fragment(validated, shape.seed_entry, shape.seed_call)
}

fn seed_entry_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    seed_entry: usize,
    seed_call: usize,
) -> Result<String, &'static str> {
    use super::plan::{CutKind, EventKind, EventOperand, Responsibility};
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(super::plan::Backend::DirectLlvm) {
        return Err("wrong backend association");
    }
    let op = plan
        .operations
        .get(seed_entry)
        .ok_or("missing seed entry")?;
    let facts = op.facts.as_ref().ok_or("missing seed entry facts")?;
    if facts.template.len() != 6
        || facts.template[0].cut != Some(CutKind::Fuel)
        || facts.template[1].kind != EventKind::OpReached
        || facts.template[2].cut != Some(CutKind::CallDepth)
        || facts.template[3].cut != Some(CutKind::LogicalStorage)
        || facts.template[4].kind != EventKind::ActivationEnter
        || facts.template[5].kind != EventKind::OpComplete
        || !facts.slots.is_empty()
        || facts.continuation != Some(seed_call)
        || facts.responsibility != Responsibility::Generated
        || facts.template[..5]
            .iter()
            .any(|step| step.activation != EventOperand::ParentActivationId)
    {
        return Err("unsupported seed entry template");
    }
    let incoming =
        super::plan::contained_relationship(plan, seed_call, seed_call, seed_entry, None)
            .map_err(|_| "missing seed entry relation")?;
    let function = op.function.0;
    let mut out = format!(
        "define internal void @n1_f{function}(ptr %n1_carrier, ptr %n1_state) {{\nentry:\n"
    );
    out.push_str(&direct_callee_state_prologue_fragment(validated)?);
    out.push_str("  %n1_callee_activation_ptr = alloca i32, align 4\n  store i32 0, ptr %n1_callee_activation_ptr, align 4\n  %n1_ev320_activation = or i32 %n1_parent_activation, 0\n");
    out.push_str(&fuel_cut_event_fragment(validated, seed_entry, 0, 320)?);
    out.push_str("  %n1_ev321_activation = or i32 %n1_parent_activation, 0\n  %n1_ev321_subject = or i32 %n1_callee_work, 0\n  %n1_ev321_parent_work = or i32 %n1_parent_work, 0\n");
    out.push_str(&reached_event_fragment(validated, incoming, 1, 321)?);
    out.push_str(&fuel_commit_fragment(validated, 320)?);
    out.push_str("  %n1_depth322_current = load i32, ptr %n1_call_depth_ptr, align 4\n  %n1_ev322_activation = or i32 %n1_parent_activation, 0\n");
    out.push_str(&depth_cut_fragment(validated, seed_entry, 2, 322)?);
    out.push_str("  %n1_seed_call_depth = trunc i64 %n1_cut322_after to i32\n  store i32 %n1_seed_call_depth, ptr %n1_call_depth_ptr, align 4\n\
        %n1_storage323_current = load i64, ptr %n1_logical_storage_ptr, align 8\n\
        %n1_seed_frames = load i64, ptr %n1_frame_len_ptr, align 8\n\
        %n1_seed_frame_capacity = load i64, ptr %n1_frame_cap_ptr, align 8\n\
        %n1_seed_frame_growth = icmp eq i64 %n1_seed_frames, %n1_seed_frame_capacity\n\
        %n1_storage323_growth = select i1 %n1_seed_frame_growth, i64 88, i64 0\n\
        %n1_ev323_activation = or i32 %n1_parent_activation, 0\n");
    out.push_str(&storage_cut_fragment(validated, seed_entry, 3, 323)?);
    out.push_str(
        "  store i64 %n1_cut323_after, ptr %n1_logical_storage_ptr, align 8\n\
        %n1_seed_growth_bit = zext i1 %n1_seed_frame_growth to i64\n\
        %n1_seed_new_capacity = add i64 %n1_seed_frame_capacity, %n1_seed_growth_bit\n\
        store i64 %n1_seed_new_capacity, ptr %n1_frame_cap_ptr, align 8\n\
        %n1_seed_new_frames = add i64 %n1_seed_frames, 1\n\
        store i64 %n1_seed_new_frames, ptr %n1_frame_len_ptr, align 8\n\
        %n1_seed_prior_activation = load i32, ptr %n1_next_activation_ptr, align 4\n\
        %n1_seed_activation_exhausted = icmp uge i32 %n1_seed_prior_activation, -2\n\
        br i1 %n1_seed_activation_exhausted, label %n1_internal_invalid, label %n1_seed_activate\n\
      n1_seed_activate:\n\
        %n1_callee_activation = add i32 %n1_seed_prior_activation, 1\n\
        store i32 %n1_callee_activation, ptr %n1_next_activation_ptr, align 4\n\
        store i32 %n1_callee_activation, ptr %n1_callee_activation_ptr, align 4\n\
        %n1_enter324_parent = or i32 %n1_parent_activation, 0\n\
        %n1_enter324_child = or i32 %n1_callee_activation, 0\n",
    );
    out.push_str(&activation_enter_event_fragment(
        validated, seed_entry, incoming, 4, 324,
    )?);
    out.push_str(
        "  %n1_seed_tasks = load i64, ptr %n1_task_len_ptr, align 8\n\
        %n1_seed_task_capacity = load i64, ptr %n1_task_cap_ptr, align 8\n\
        %n1_seed_task_space = icmp ult i64 %n1_seed_tasks, %n1_seed_task_capacity\n\
        br i1 %n1_seed_task_space, label %n1_seed_drive, label %n1_internal_invalid\n\
      n1_seed_drive:\n\
        %n1_seed_task_pushed = add i64 %n1_seed_tasks, 1\n\
        store i64 %n1_seed_task_pushed, ptr %n1_task_len_ptr, align 8\n\
        store i64 %n1_seed_tasks, ptr %n1_task_len_ptr, align 8\n",
    );
    Ok(out)
}

/// Seed Return and its formed MIN literal, before delivery or stop handling.
/// This remains private until a complete callee CFG is positively validated.
pub(super) fn wide_seed_literal_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
) -> Result<String, &'static str> {
    use super::plan::{CutKind, EventKind, GenerationRule};
    let sites = super::wide::select(validated)?;
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(super::plan::Backend::DirectLlvm) {
        return Err("wrong backend association");
    }
    let ret = plan.operations[sites.seed_return]
        .facts
        .as_ref()
        .ok_or("missing seed Return")?;
    let lit = plan.operations[sites.seed_literal]
        .facts
        .as_ref()
        .ok_or("missing seed literal")?;
    if lit.slots.len() != 1
        || lit.slots[0].generation != GenerationRule::FirstForSemanticIdentity
        || ret.template.len() != 10
        || ret.template[0].cut != Some(CutKind::Fuel)
        || ret.template[1].kind != EventKind::OpReached
        || ret.template[2].cut != Some(CutKind::LogicalStorage)
        || ret.template[3].kind != EventKind::OpSuspend
        || ret.template[3].child != Some(sites.seed_literal)
        || lit.template.len() != 7
        || lit.template[0].cut != Some(CutKind::Fuel)
        || lit.template[1].kind != EventKind::OpReached
        || lit.template[2].cut != Some(CutKind::ExpressionDepth)
        || lit.template[3].cut != Some(CutKind::LogicalStorage)
        || lit.template[6].kind != EventKind::OpComplete
    {
        return Err("unsupported seed literal template");
    }
    let incoming = super::plan::contained_relationship(
        plan,
        sites.seed_entry,
        sites.seed_entry,
        sites.seed_return,
        None,
    )
    .map_err(|_| "missing seed Return relation")?;
    let operand = super::plan::operand_relationship(plan, sites.seed_return, 0)
        .map_err(|_| "missing seed literal relation")?;
    if operand.operation as usize != sites.seed_literal {
        return Err("seed literal relation mismatch");
    }
    let mut out = String::from(
        "  %n1_seed_ret_prev = load i32, ptr %n1_next_work_ptr, align 4\n\
        %n1_seed_ret_overflow = icmp uge i32 %n1_seed_ret_prev, -2\n\
        br i1 %n1_seed_ret_overflow, label %n1_internal_invalid, label %n1_seed_ret_allocate\n\
      n1_seed_ret_allocate:\n\
        %n1_seed_return_work = add i32 %n1_seed_ret_prev, 1\n\
        store i32 %n1_seed_return_work, ptr %n1_next_work_ptr, align 4\n\
        %n1_ev330_activation = or i32 %n1_callee_activation, 0\n",
    );
    out.push_str(&fuel_cut_event_fragment(
        validated,
        sites.seed_return,
        0,
        330,
    )?);
    out.push_str("  %n1_ev331_activation = or i32 %n1_callee_activation, 0\n  %n1_ev331_subject = or i32 %n1_seed_return_work, 0\n  %n1_ev331_parent_work = or i32 %n1_callee_work, 0\n");
    out.push_str(&reached_event_fragment(validated, incoming, 1, 331)?);
    out.push_str(&fuel_commit_fragment(validated, 330)?);
    out.push_str(
        "  %n1_seed_ret_tasks = load i64, ptr %n1_task_len_ptr, align 8\n\
        %n1_seed_ret_capacity = load i64, ptr %n1_task_cap_ptr, align 8\n\
        %n1_seed_ret_space = icmp ult i64 %n1_seed_ret_tasks, %n1_seed_ret_capacity\n\
        br i1 %n1_seed_ret_space, label %n1_seed_ret_push, label %n1_internal_invalid\n\
      n1_seed_ret_push:\n\
        %n1_seed_ret_pushed = add i64 %n1_seed_ret_tasks, 1\n\
        store i64 %n1_seed_ret_pushed, ptr %n1_task_len_ptr, align 8\n\
        %n1_seed_ret_full = icmp eq i64 %n1_seed_ret_pushed, %n1_seed_ret_capacity\n\
        br i1 %n1_seed_ret_full, label %n1_seed_ret_growth, label %n1_internal_invalid\n\
      n1_seed_ret_growth:\n\
        %n1_storage332_current = load i64, ptr %n1_logical_storage_ptr, align 8\n\
        %n1_storage332_growth = or i64 0, 136\n\
        %n1_ev332_activation = or i32 %n1_callee_activation, 0\n",
    );
    out.push_str(&storage_cut_fragment(validated, sites.seed_return, 2, 332)?);
    out.push_str(
        "  store i64 %n1_cut332_after, ptr %n1_logical_storage_ptr, align 8\n\
        %n1_seed_ret_new_capacity = add i64 %n1_seed_ret_capacity, 1\n\
        store i64 %n1_seed_ret_new_capacity, ptr %n1_task_cap_ptr, align 8\n\
        %n1_seed_ret_second_push = add i64 %n1_seed_ret_pushed, 1\n\
        store i64 %n1_seed_ret_second_push, ptr %n1_task_len_ptr, align 8\n\
        store i64 %n1_seed_ret_pushed, ptr %n1_task_len_ptr, align 8\n\
        %n1_seed_lit_prev = load i32, ptr %n1_next_work_ptr, align 4\n\
        %n1_seed_lit_overflow = icmp uge i32 %n1_seed_lit_prev, -2\n\
        br i1 %n1_seed_lit_overflow, label %n1_internal_invalid, label %n1_seed_lit_allocate\n\
      n1_seed_lit_allocate:\n\
        %n1_seed_literal_work = add i32 %n1_seed_lit_prev, 1\n\
        store i32 %n1_seed_literal_work, ptr %n1_next_work_ptr, align 4\n\
        %n1_ev333_activation = or i32 %n1_callee_activation, 0\n\
        %n1_ev333_subject = or i32 %n1_seed_return_work, 0\n\
        %n1_ev333_child_work = or i32 %n1_seed_literal_work, 0\n",
    );
    out.push_str(&suspend_event_fragment(
        validated,
        sites.seed_return,
        3,
        333,
    )?);
    out.push_str("  %n1_ev340_activation = or i32 %n1_callee_activation, 0\n");
    out.push_str(&fuel_cut_event_fragment(
        validated,
        sites.seed_literal,
        0,
        340,
    )?);
    out.push_str("  %n1_ev341_activation = or i32 %n1_callee_activation, 0\n  %n1_ev341_subject = or i32 %n1_seed_literal_work, 0\n  %n1_ev341_parent_work = or i32 %n1_seed_return_work, 0\n");
    out.push_str(&reached_event_fragment(validated, operand, 1, 341)?);
    out.push_str(&fuel_commit_fragment(validated, 340)?);
    out.push_str("  %n1_depth342_current = load i32, ptr %n1_expression_depth_ptr, align 4\n  %n1_ev342_activation = or i32 %n1_callee_activation, 0\n");
    out.push_str(&depth_cut_fragment(validated, sites.seed_literal, 2, 342)?);
    out.push_str("  %n1_seed_literal_depth = trunc i64 %n1_cut342_after to i32\n  store i32 %n1_seed_literal_depth, ptr %n1_expression_depth_ptr, align 4\n\
        %n1_storage343_current = load i64, ptr %n1_logical_storage_ptr, align 8\n\
        %n1_seed_values = load i64, ptr %n1_value_len_ptr, align 8\n\
        %n1_seed_value_capacity = load i64, ptr %n1_value_cap_ptr, align 8\n\
        %n1_seed_value_growth = icmp eq i64 %n1_seed_values, %n1_seed_value_capacity\n\
        %n1_storage343_growth = select i1 %n1_seed_value_growth, i64 48, i64 0\n\
        %n1_ev343_activation = or i32 %n1_callee_activation, 0\n");
    out.push_str(&storage_cut_fragment(
        validated,
        sites.seed_literal,
        3,
        343,
    )?);
    out.push_str("  store i64 %n1_cut343_after, ptr %n1_logical_storage_ptr, align 8\n\
        %n1_seed_value_growth_bit = zext i1 %n1_seed_value_growth to i64\n\
        %n1_seed_value_new_capacity = add i64 %n1_seed_value_capacity, %n1_seed_value_growth_bit\n\
        store i64 %n1_seed_value_new_capacity, ptr %n1_value_cap_ptr, align 8\n\
        %n1_seed_values_pushed = add i64 %n1_seed_values, 1\n\
        store i64 %n1_seed_values_pushed, ptr %n1_value_len_ptr, align 8\n\
        %n1_slot344_generation = or i32 0, 1\n  %n1_slot344_activation = or i32 %n1_callee_activation, 0\n");
    out.push_str(&slot_reserve_with_event_fragment(
        validated,
        sites.seed_literal,
        4,
        sites.seed_literal,
        0,
        344,
    )?);
    out.push_str(&scalar_fragment(validated, sites.seed_literal)?);
    out.push_str(&literal_with_event_fragment(
        validated,
        sites.seed_literal,
        0,
        5,
        345,
    )?);
    out.push_str("  %n1_ev346_activation = or i32 %n1_callee_activation, 0\n  %n1_ev346_subject = or i32 %n1_seed_literal_work, 0\n  %n1_ev346_next_work = or i32 %n1_seed_return_work, 0\n");
    out.push_str(&complete_event_fragment(
        validated,
        sites.seed_literal,
        operand,
        6,
        346,
    )?);
    out.push_str(
        "  %n1_seed_lit_depth_before = load i32, ptr %n1_expression_depth_ptr, align 4\n\
        %n1_seed_lit_depth_ok = icmp ne i32 %n1_seed_lit_depth_before, 0\n\
        br i1 %n1_seed_lit_depth_ok, label %n1_seed_lit_depth_leave, label %n1_internal_invalid\n\
      n1_seed_lit_depth_leave:\n\
        %n1_seed_lit_depth_after = sub i32 %n1_seed_lit_depth_before, 1\n\
        store i32 %n1_seed_lit_depth_after, ptr %n1_expression_depth_ptr, align 4\n",
    );
    Ok(out)
}

/// Resume seed Return using actual retained slots; commit bookkeeping before
/// returning to the generated caller. Stop blocks remain separate.
pub(super) fn wide_seed_delivery_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
) -> Result<String, &'static str> {
    use super::plan::{CutKind, EventKind, GenerationRule};
    let sites = super::wide::select(validated)?;
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(super::plan::Backend::DirectLlvm) {
        return Err("wrong backend association");
    }
    let ret = plan.operations[sites.seed_return]
        .facts
        .as_ref()
        .ok_or("missing seed Return")?;
    let entry = plan.operations[sites.seed_entry]
        .facts
        .as_ref()
        .ok_or("missing seed entry")?;
    let call = plan.operations[sites.call]
        .facts
        .as_ref()
        .ok_or("missing wide call")?;
    if call.slots.len() != 1
        || call.slots[0].generation != GenerationRule::FirstForSemanticIdentity
        || ret.template.len() != 10
        || ret.template[4].cut != Some(CutKind::LogicalStorage)
        || ret.template[5].kind != EventKind::SlotWrite
        || ret.template[6].kind != EventKind::SlotTransfer
        || ret.template[7].kind != EventKind::SlotWrite
        || ret.template[8].kind != EventKind::ActivationLeave
        || ret.template[9].kind != EventKind::OpComplete
        || entry.template.len() != 6
        || entry.template[5].kind != EventKind::OpComplete
    {
        return Err("unsupported seed delivery template");
    }
    let ret_relation = super::plan::contained_relationship(
        plan,
        sites.seed_entry,
        sites.seed_entry,
        sites.seed_return,
        None,
    )
    .map_err(|_| "missing seed Return relation")?;
    let entry_relation =
        super::plan::contained_relationship(plan, sites.call, sites.call, sites.seed_entry, None)
            .map_err(|_| "missing seed entry relation")?;
    let mut out = String::from("  %n1_seed_return_tasks = load i64, ptr %n1_task_len_ptr, align 8\n\
        %n1_seed_return_values = load i64, ptr %n1_value_len_ptr, align 8\n\
        %n1_seed_return_tasks_ok = icmp ne i64 %n1_seed_return_tasks, 0\n\
        %n1_seed_return_values_ok = icmp ne i64 %n1_seed_return_values, 0\n\
        %n1_seed_return_queue_ok = and i1 %n1_seed_return_tasks_ok, %n1_seed_return_values_ok\n\
        br i1 %n1_seed_return_queue_ok, label %n1_seed_return_pop, label %n1_internal_invalid\n\
      n1_seed_return_pop:\n\
        %n1_seed_return_tasks_after = sub i64 %n1_seed_return_tasks, 1\n\
        %n1_seed_return_values_after = sub i64 %n1_seed_return_values, 1\n\
        store i64 %n1_seed_return_tasks_after, ptr %n1_task_len_ptr, align 8\n\
        store i64 %n1_seed_return_values_after, ptr %n1_value_len_ptr, align 8\n\
        %n1_storage350_current = load i64, ptr %n1_logical_storage_ptr, align 8\n\
        %n1_seed_return_value_capacity = load i64, ptr %n1_value_cap_ptr, align 8\n\
        %n1_seed_return_value_growth = icmp eq i64 %n1_seed_return_values_after, %n1_seed_return_value_capacity\n\
        %n1_storage350_growth = select i1 %n1_seed_return_value_growth, i64 48, i64 0\n\
        %n1_ev350_activation = or i32 %n1_callee_activation, 0\n");
    out.push_str(&storage_cut_fragment(validated, sites.seed_return, 4, 350)?);
    out.push_str("  store i64 %n1_cut350_after, ptr %n1_logical_storage_ptr, align 8\n\
        %n1_seed_return_growth_bit = zext i1 %n1_seed_return_value_growth to i64\n\
        %n1_seed_return_new_capacity = add i64 %n1_seed_return_value_capacity, %n1_seed_return_growth_bit\n\
        store i64 %n1_seed_return_new_capacity, ptr %n1_value_cap_ptr, align 8\n\
        %n1_seed_return_republished = add i64 %n1_seed_return_values_after, 1\n\
        store i64 %n1_seed_return_republished, ptr %n1_value_len_ptr, align 8\n\
        %n1_slot351_generation = or i32 0, 1\n  %n1_slot351_activation = or i32 %n1_parent_activation, 0\n");
    out.push_str(&slot_reserve_with_event_fragment(
        validated,
        sites.seed_return,
        5,
        sites.call,
        0,
        351,
    )?);
    out.push_str("  %n1_ev352_activation = or i32 %n1_callee_activation, 0\n");
    out.push_str(&slot_transfer_with_event_fragment(
        validated,
        sites.seed_return,
        6,
        sites.seed_literal,
        0,
        sites.call,
        0,
        352,
    )?);
    out.push_str(&slot_vacate_with_event_fragment(
        validated,
        sites.seed_return,
        7,
        sites.seed_literal,
        0,
        353,
    )?);
    out.push_str("  %n1_seed_return_frames = load i64, ptr %n1_frame_len_ptr, align 8\n\
        %n1_seed_return_call_depth = load i32, ptr %n1_call_depth_ptr, align 4\n\
        %n1_seed_return_frames_ok = icmp ne i64 %n1_seed_return_frames, 0\n\
        %n1_seed_return_call_ok = icmp ne i32 %n1_seed_return_call_depth, 0\n\
        %n1_seed_return_leave_ok = and i1 %n1_seed_return_frames_ok, %n1_seed_return_call_ok\n\
        br i1 %n1_seed_return_leave_ok, label %n1_seed_return_leave, label %n1_internal_invalid\n\
      n1_seed_return_leave:\n\
        %n1_seed_return_frames_after = sub i64 %n1_seed_return_frames, 1\n\
        %n1_seed_return_call_after = sub i32 %n1_seed_return_call_depth, 1\n\
        store i64 %n1_seed_return_frames_after, ptr %n1_frame_len_ptr, align 8\n\
        store i32 %n1_seed_return_call_after, ptr %n1_call_depth_ptr, align 4\n\
        %n1_leave354_parent = or i32 %n1_parent_activation, 0\n  %n1_leave354_child = or i32 %n1_callee_activation, 0\n");
    out.push_str(&activation_leave_event_fragment(
        validated,
        sites.seed_return,
        8,
        354,
    )?);
    out.push_str("  %n1_ev355_activation = or i32 %n1_callee_activation, 0\n  %n1_ev355_subject = or i32 %n1_seed_return_work, 0\n  %n1_ev355_next_work = or i32 %n1_callee_work, 0\n");
    out.push_str(&complete_event_fragment(
        validated,
        sites.seed_return,
        ret_relation,
        9,
        355,
    )?);
    out.push_str("  %n1_ev356_activation = or i32 %n1_callee_activation, 0\n  %n1_ev356_subject = or i32 %n1_callee_work, 0\n  %n1_ev356_next_work = or i32 %n1_parent_work, 0\n");
    out.push_str(&complete_event_fragment(
        validated,
        sites.seed_entry,
        entry_relation,
        5,
        356,
    )?);
    out.push_str(&direct_callee_return_fragment(validated, 357, false)?);
    Ok(out)
}

/// Nested stop: terminal function/block belong to the stopped operation;
/// inherited caller origin and actual live activation remain separate facts.
fn callee_limit_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    operation: usize,
    template_index: usize,
    cut_site: u32,
) -> Result<String, &'static str> {
    use super::plan::{CutKind, EventKind, EventOperand};
    let plan = validated.plan();
    let op = plan
        .operations
        .get(operation)
        .ok_or("missing stopped operation")?;
    let (entry, caller, permitted, suffix_index) = match plan.root.0 {
        4 => {
            let sites = super::short::select(validated)?;
            (
                sites.step_entry,
                sites.step_call,
                operation == sites.step_return
                    || operation == sites.step_subtract
                    || operation == sites.step_parameter
                    || operation == sites.step_minus_three,
                super::short::limit_suffix_index(validated, operation, template_index)?,
            )
        }
        6 => {
            let sites = super::wide::select(validated)?;
            (
                sites.seed_entry,
                sites.call,
                operation == sites.seed_return || operation == sites.seed_literal,
                super::wide::limit_suffix_index(validated, operation, template_index)?,
            )
        }
        _ => return Err("unsupported nested root"),
    };
    let before_entry = operation == entry && matches!(template_index, 0 | 2 | 3);
    if !before_entry && !permitted {
        return Err("unsupported nested stop");
    }
    let suffix = plan
        .limit_suffixes
        .get(suffix_index)
        .ok_or("missing suffix")?;
    let (label, expected_primary) = match suffix.cut {
        CutKind::Fuel => ("fuel", 4),
        CutKind::CallDepth => ("depth", 5),
        CutKind::ExpressionDepth => ("depth", 6),
        CutKind::LogicalStorage => ("storage", 7),
    };
    if suffix.primary != expected_primary {
        return Err("unexpected stop primary");
    }
    let function = u32::try_from(op.function.0).map_err(|_| "function overflow")?;
    let block = u32::try_from(op.block.0).map_err(|_| "block overflow")?;
    let caller = &plan.operations[caller];
    let caller_function =
        u32::try_from(caller.function.0).map_err(|_| "caller function overflow")?;
    let caller_block = u32::try_from(caller.block.0).map_err(|_| "caller block overflow")?;
    let caller_origin = match caller.origin_kind {
        crate::mir::OriginKind::FunctionBoundary => 1u32,
        crate::mir::OriginKind::Statement => 2,
        crate::mir::OriginKind::If => 3,
        crate::mir::OriginKind::While => 4,
        _ => return Err("unsupported caller origin"),
    };
    let origin = if before_entry {
        "%n1_parent_origin".to_owned()
    } else {
        match op.origin_kind {
            crate::mir::OriginKind::FunctionBoundary => 1u32,
            crate::mir::OriginKind::Statement => 2,
            crate::mir::OriginKind::If => 3,
            crate::mir::OriginKind::While => 4,
            _ => return Err("unsupported stopped origin"),
        }
        .to_string()
    };
    let frame_count = if before_entry { 1 } else { 2 };
    let activation_expected = if before_entry { 0 } else { 2 };
    let next_activation_expected = if before_entry { 1 } else { 2 };
    let id = cut_site;
    let mut out = format!("n1_{label}_stop{id}:\n\
        %n1_nested{id}_frames = load i64, ptr %n1_frame_len_ptr, align 8\n\
        %n1_nested{id}_values = load i64, ptr %n1_value_len_ptr, align 8\n\
        %n1_nested{id}_activation = load i32, ptr %n1_callee_activation_ptr, align 4\n\
        %n1_nested{id}_frame_ok = icmp eq i64 %n1_nested{id}_frames, {frame_count}\n\
        %n1_nested{id}_activation_ok = icmp eq i32 %n1_nested{id}_activation, {activation_expected}\n\
        %n1_nested{id}_next_activation = load i32, ptr %n1_next_activation_ptr, align 4\n\
        %n1_nested{id}_next_activation_ok = icmp eq i32 %n1_nested{id}_next_activation, {next_activation_expected}\n\
        %n1_nested{id}_parent_ok = icmp eq i32 %n1_parent_activation, 1\n\
        %n1_nested{id}_work_ok = icmp ne i32 %n1_parent_work, 0\n\
        %n1_nested{id}_child_ok = icmp ne i32 %n1_callee_work, 0\n\
        %n1_nested{id}_work_distinct = icmp ult i32 %n1_parent_work, %n1_callee_work\n\
        %n1_nested{id}_next_work = load i32, ptr %n1_next_work_ptr, align 4\n\
        %n1_nested{id}_work_bound = icmp ule i32 %n1_callee_work, %n1_nested{id}_next_work\n\
        %n1_nested{id}_function_ok = icmp eq i32 %n1_parent_function, {caller_function}\n\
        %n1_nested{id}_block_ok = icmp eq i32 %n1_parent_block, {caller_block}\n\
        %n1_nested{id}_origin_ok = icmp eq i32 %n1_parent_origin, {caller_origin}\n\
        %n1_nested{id}_values_ok = icmp ule i64 %n1_nested{id}_values, 4294967295\n\
        %n1_nested{id}_activation_pair = and i1 %n1_nested{id}_activation_ok, %n1_nested{id}_next_activation_ok\n\
        %n1_nested{id}_a = and i1 %n1_nested{id}_frame_ok, %n1_nested{id}_activation_pair\n\
        %n1_nested{id}_b = and i1 %n1_nested{id}_parent_ok, %n1_nested{id}_work_ok\n\
        %n1_nested{id}_child_pair = and i1 %n1_nested{id}_child_ok, %n1_nested{id}_work_distinct\n\
        %n1_nested{id}_c = and i1 %n1_nested{id}_child_pair, %n1_nested{id}_work_bound\n\
        %n1_nested{id}_d = and i1 %n1_nested{id}_function_ok, %n1_nested{id}_block_ok\n\
        %n1_nested{id}_e = and i1 %n1_nested{id}_origin_ok, %n1_nested{id}_values_ok\n\
        %n1_nested{id}_ab = and i1 %n1_nested{id}_a, %n1_nested{id}_b\n\
        %n1_nested{id}_cd = and i1 %n1_nested{id}_c, %n1_nested{id}_d\n\
        %n1_nested{id}_abcd = and i1 %n1_nested{id}_ab, %n1_nested{id}_cd\n\
        %n1_nested{id}_ok = and i1 %n1_nested{id}_abcd, %n1_nested{id}_e\n\
        br i1 %n1_nested{id}_ok, label %n1_nested{id}_record, label %n1_internal_invalid\n\
      n1_nested{id}_record:\n\
        %n1_nested{id}_values32 = trunc i64 %n1_nested{id}_values to i32\n");
    for (name, index, value) in [
        ("function", 8, function.to_string()),
        ("block", 9, block.to_string()),
        ("origin", 10, origin),
        ("frames", 28, frame_count.to_string()),
        ("values", 29, format!("%n1_nested{id}_values32")),
    ] {
        out.push_str(&format!("  %n1_nested{id}_{name}_ptr = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 0, i32 {index}\n  store i32 {value}, ptr %n1_nested{id}_{name}_ptr, align 4\n"));
    }
    out.push_str(&terminal_primary_fragment(
        validated,
        id as usize,
        suffix.primary,
    )?);
    for (index, step) in suffix.steps.iter().enumerate() {
        let site = cut_site
            .checked_mul(4)
            .and_then(|n| n.checked_add(10_000))
            .and_then(|n| n.checked_add(u32::try_from(index).ok()?))
            .ok_or("site overflow")?;
        match step.kind {
            EventKind::ActivationLeave => {
                let (parent, child) = match (&step.activation, &step.subject) {
                    (EventOperand::ParentActivationId, EventOperand::ActivationId)
                        if !before_entry =>
                    {
                        (
                            "%n1_parent_activation".to_owned(),
                            format!("%n1_nested{id}_activation"),
                        )
                    }
                    (EventOperand::Constant(0), EventOperand::ParentActivationId) => {
                        ("0".to_owned(), "%n1_parent_activation".to_owned())
                    }
                    _ => return Err("unexpected nested leave"),
                };
                out.push_str(&format!("  %n1_leave{site}_parent = or i32 {parent}, 0\n  %n1_leave{site}_child = or i32 {child}, 0\n"));
            }
            EventKind::LimitStop | EventKind::Terminal => {
                let activation = match &step.activation {
                    EventOperand::ParentActivationId if before_entry => {
                        "%n1_parent_activation".to_owned()
                    }
                    EventOperand::ActivationId if !before_entry => {
                        format!("%n1_nested{id}_activation")
                    }
                    _ => return Err("unexpected nested stop activation"),
                };
                out.push_str(&format!(
                    "  %n1_ev{site}_activation = or i32 {activation}, 0\n"
                ));
            }
            _ => return Err("unexpected nested stop step"),
        }
        out.push_str(&limit_suffix_event_fragment(
            validated,
            suffix_index,
            index,
            cut_site,
            site,
        )?);
    }
    out.push_str(&direct_callee_return_fragment(validated, id, true)?);
    Ok(out)
}

/// Pre-frame root stop: static Entry identity, zero live activation/census.
fn root_pre_frame_limit_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    template_index: usize,
    cut_site: u32,
) -> Result<String, &'static str> {
    use super::plan::{CutKind, EventKind, EventOperand};
    if !matches!(template_index, 0 | 2 | 3) {
        return Err("not a pre-frame cut");
    }
    let plan = validated.plan();
    let (root_entry, suffix_index) = match plan.root.0 {
        4 => {
            let sites = super::short::select(validated)?;
            (
                sites.root_entry,
                super::short::limit_suffix_index(validated, sites.root_entry, template_index)?,
            )
        }
        6 => {
            let sites = super::wide::select(validated)?;
            (
                sites.root_entry,
                super::wide::limit_suffix_index(validated, sites.root_entry, template_index)?,
            )
        }
        _ => return Err("unsupported root stop"),
    };
    let op = &plan.operations[root_entry];
    if op.origin_kind != crate::mir::OriginKind::FunctionBoundary {
        return Err("wrong root origin");
    }
    let suffix = plan
        .limit_suffixes
        .get(suffix_index)
        .ok_or("missing suffix")?;
    let (label, primary) = match suffix.cut {
        CutKind::Fuel => ("fuel", 4),
        CutKind::CallDepth => ("depth", 5),
        CutKind::LogicalStorage => ("storage", 7),
        _ => return Err("wrong entry cut"),
    };
    if suffix.primary != primary || suffix.steps.len() != 2 {
        return Err("wrong entry suffix");
    }
    let function = u32::try_from(op.function.0).map_err(|_| "function overflow")?;
    let block = u32::try_from(op.block.0).map_err(|_| "block overflow")?;
    let id = cut_site;
    let mut out = format!(
        "n1_{label}_stop{id}:\n\
        %n1_pre{id}_frames = load i64, ptr %n1_frame_len_ptr, align 8\n\
        %n1_pre{id}_values = load i64, ptr %n1_value_len_ptr, align 8\n\
        %n1_pre{id}_frames_zero = icmp eq i64 %n1_pre{id}_frames, 0\n\
        %n1_pre{id}_values_zero = icmp eq i64 %n1_pre{id}_values, 0\n\
        %n1_pre{id}_empty = and i1 %n1_pre{id}_frames_zero, %n1_pre{id}_values_zero\n\
        br i1 %n1_pre{id}_empty, label %n1_pre{id}_record, label %n1_internal_invalid\n\
      n1_pre{id}_record:\n"
    );
    for (name, index, value) in [
        ("function", 8, function),
        ("block", 9, block),
        ("origin", 10, 1),
        ("frames", 28, 0),
        ("values", 29, 0),
    ] {
        out.push_str(&format!("  %n1_pre{id}_{name}_ptr = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 0, i32 {index}\n  store i32 {value}, ptr %n1_pre{id}_{name}_ptr, align 4\n"));
    }
    out.push_str(&terminal_primary_fragment(validated, id as usize, primary)?);
    for (index, step) in suffix.steps.iter().enumerate() {
        if !matches!(
            (index, step.kind),
            (0, EventKind::LimitStop) | (1, EventKind::Terminal)
        ) || step.activation != EventOperand::Constant(0)
        {
            return Err("wrong pre-frame event");
        }
        let site = cut_site
            .checked_mul(4)
            .and_then(|n| n.checked_add(10_000))
            .and_then(|n| n.checked_add(u32::try_from(index).ok()?))
            .ok_or("site overflow")?;
        out.push_str(&format!("  %n1_ev{site}_activation = or i32 0, 0\n"));
        out.push_str(&limit_suffix_event_fragment(
            validated,
            suffix_index,
            index,
            cut_site,
            site,
        )?);
    }
    out.push_str(&evidence_seal_fragment(validated, id as usize)?);
    Ok(out)
}

/// Emit only a widened subtraction and checked narrowing fragment. All fuel,
/// depth, storage, event, and trap-state transitions remain the caller's
/// independently validated responsibility; this is not an N1 product.
fn checked_sub_fragment(
    operation: u32,
    left: u32,
    right: u32,
    min: i64,
    max: i64,
) -> Result<String, &'static str> {
    if min > max {
        return Err("invalid nominal bounds");
    }
    Ok(format!(
        "  %n1_left{operation} = sext i64 %n1_v{left} to i128\n\
           %n1_right{operation} = sext i64 %n1_v{right} to i128\n\
           %n1_w{operation} = sub i128 %n1_left{operation}, %n1_right{operation}\n\
           %n1_low{operation} = icmp slt i128 %n1_w{operation}, {min}\n\
           %n1_high{operation} = icmp sgt i128 %n1_w{operation}, {max}\n\
           %n1_bad{operation} = or i1 %n1_low{operation}, %n1_high{operation}\n\
           br i1 %n1_bad{operation}, label %n1_trap{operation}, label %n1_ok{operation}\n\
         n1_ok{operation}:\n\
           %n1_v{operation} = trunc i128 %n1_w{operation} to i64\n"
    ))
}

/// The independently validated surrounding operation must still publish all
/// required cuts, child suspensions, and events.
fn numeric_compare_fragment(operation: u32, left: u32, right: u32, comparison: &str) -> String {
    format!("  %n1_cmp_left{operation} = sext i64 %n1_v{left} to i128\n\
               %n1_cmp_right{operation} = sext i64 %n1_v{right} to i128\n\
               %n1_v{operation} = icmp {comparison} i128 %n1_cmp_left{operation}, %n1_cmp_right{operation}\n")
}

/// Emit a direct LLVM branch with caller-validated successor identities.
fn branch_fragment(value: u32, color: u16, on_true: u32, on_false: u32) -> String {
    format!("  %n1_branch{value}_ptr = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 3, i32 {color}, i32 10\n\
               %n1_branch{value}_value = load i64, ptr %n1_branch{value}_ptr, align 8\n\
               %n1_branch{value}_condition = icmp ne i64 %n1_branch{value}_value, 0\n\
               br i1 %n1_branch{value}_condition, label %n1_bb{on_true}, label %n1_bb{on_false}\n")
}

/// Lower the actual validated MIR edge; return/delivery and all accounting
/// transitions are the responsibility of the surrounding structured emitter.
pub(super) fn edge_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    function: crate::hir::FunctionId,
    block: crate::mir::BasicBlockId,
) -> Result<String, &'static str> {
    use super::plan::PlanRole;
    use crate::mir::Terminator;
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(super::plan::Backend::DirectLlvm) {
        return Err("wrong backend association");
    }
    let source = plan
        .functions
        .iter()
        .find(|f| f.id == function)
        .and_then(|f| f.blocks.iter().find(|b| b.id == block))
        .ok_or("missing block")?;
    let (ordinal, op) = plan
        .operations
        .iter()
        .enumerate()
        .find(|(_, op)| {
            op.function == function && op.block == block && op.role == PlanRole::Terminator
        })
        .ok_or("missing terminator")?;
    op.facts
        .as_ref()
        .ok_or("missing validated operation facts")?;
    match &source.terminator {
        Terminator::Goto { target } => Ok(format!("  br label %n1_bb{}\n", target.0)),
        Terminator::Branch {
            condition,
            then_target,
            else_target,
        } => {
            use super::plan::{SlotRole, SlotValueKind};
            let child = plan
                .operations
                .get(ordinal + 1)
                .ok_or("missing condition")?;
            if op.children.as_slice() != [ordinal + 1]
                || child.expression.as_ref() != Some(condition)
                || child.function != function
                || child.block != block
            {
                return Err("condition identity mismatch");
            }
            let facts = child.facts.as_ref().ok_or("missing condition facts")?;
            let mut slots = facts.slots.iter().filter(|slot| {
                slot.operation == ordinal + 1
                    && slot.owner_function == child.function
                    && usize::try_from(slot.subject).ok() == Some(ordinal + 1)
                    && slot.color < 16
                    && matches!(slot.role, SlotRole::Expression | SlotRole::ControlValue)
                    && slot.value_kind == SlotValueKind::Bool
                    && slot.nominal_type == 0xffff_fffe
            });
            let color = slots.next().ok_or("missing branch condition slot")?.color;
            if slots.next().is_some() {
                return Err("ambiguous branch condition slot");
            }
            Ok(branch_fragment(
                u32::try_from(ordinal + 1).map_err(|_| "condition overflow")?,
                color,
                u32::try_from(then_target.0).map_err(|_| "block overflow")?,
                u32::try_from(else_target.0).map_err(|_| "block overflow")?,
            ))
        }
        _ => Err("terminator requires structured lowering"),
    }
}

/// Record and take one actual direct CFG branch using a single load of the
/// validated carrier Bool. Plan edge identities remain independently sealed.
pub(super) fn branch_with_event_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    operation: usize,
    template_index: usize,
    site: u32,
) -> Result<String, &'static str> {
    if validated.plan().association.as_ref().map(|a| a.backend)
        != Some(super::plan::Backend::DirectLlvm)
    {
        return Err("wrong backend association");
    }
    let binding = super::plan::branch_event_binding(validated, operation, template_index)
        .map_err(|_| "invalid branch binding")?;
    let color = binding.condition_color;
    let true_id = binding.if_true.id;
    let false_id = binding.if_false.id;
    let true_target =
        u32::try_from(binding.if_true.target.0).map_err(|_| "branch target overflow")?;
    let false_target =
        u32::try_from(binding.if_false.target.0).map_err(|_| "branch target overflow")?;
    let mut out = format!("  %n1_branch{site}_ptr = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 3, i32 {color}, i32 10\n\
                           %n1_branch{site}_value = load i64, ptr %n1_branch{site}_ptr, align 8\n\
                           %n1_branch{site}_condition = icmp ne i64 %n1_branch{site}_value, 0\n\
                           %n1_ev{site}_subject = select i1 %n1_branch{site}_condition, i32 {true_id}, i32 {false_id}\n\
                           %n1_ev{site}_payload0 = or i64 %n1_branch{site}_value, 0\n\
                           %n1_ev{site}_payload1 = select i1 %n1_branch{site}_condition, i64 {true_target}, i64 {false_target}\n");
    out.push_str(&planned_event_fragment(
        validated,
        operation,
        template_index,
        site,
    )?);
    out.push_str(&format!("  br i1 %n1_branch{site}_condition, label %n1_bb{true_target}, label %n1_bb{false_target}\n"));
    Ok(out)
}

/// Inline a fixed event site, with fields supplied by the already selected
/// operation. The caller is responsible for the validated template and for
/// defining the four dynamic `%n1_ev{site}_...` values. A full log increments
/// the saturating dropped count while execution continues.
fn event_fragment(site: u32, kind: u32, function: u32, block: u32, operation: u32) -> String {
    format!(
        "  %n1_usedp{site} = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 0, i32 21\n\
           %n1_capp{site} = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 0, i32 22\n\
           %n1_used{site} = load i32, ptr %n1_usedp{site}, align 4\n\
           %n1_cap{site} = load i32, ptr %n1_capp{site}, align 4\n\
           %n1_room{site} = icmp ult i32 %n1_used{site}, %n1_cap{site}\n\
           br i1 %n1_room{site}, label %n1_event_write{site}, label %n1_event_drop{site}\n\
         n1_event_write{site}:\n\
           %n1_index64_{site} = zext i32 %n1_used{site} to i64\n\
           %n1_event{site} = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 4, i64 %n1_index64_{site}\n\
           %n1_ef0_{site} = getelementptr %N1EventV1, ptr %n1_event{site}, i32 0, i32 0\n\
           store i64 %n1_index64_{site}, ptr %n1_ef0_{site}, align 8\n\
           %n1_ef1_{site} = getelementptr %N1EventV1, ptr %n1_event{site}, i32 0, i32 1\n\
           store i32 {kind}, ptr %n1_ef1_{site}, align 4\n\
           %n1_ef2_{site} = getelementptr %N1EventV1, ptr %n1_event{site}, i32 0, i32 2\n\
           store i32 {function}, ptr %n1_ef2_{site}, align 4\n\
           %n1_ef3_{site} = getelementptr %N1EventV1, ptr %n1_event{site}, i32 0, i32 3\n\
           store i32 {block}, ptr %n1_ef3_{site}, align 4\n\
           %n1_ef4_{site} = getelementptr %N1EventV1, ptr %n1_event{site}, i32 0, i32 4\n\
           store i32 {operation}, ptr %n1_ef4_{site}, align 4\n\
           %n1_ef5_{site} = getelementptr %N1EventV1, ptr %n1_event{site}, i32 0, i32 5\n\
           store i32 %n1_ev{site}_activation, ptr %n1_ef5_{site}, align 4\n\
           %n1_ef6_{site} = getelementptr %N1EventV1, ptr %n1_event{site}, i32 0, i32 6\n\
           store i32 %n1_ev{site}_subject, ptr %n1_ef6_{site}, align 4\n\
           %n1_ef7_{site} = getelementptr %N1EventV1, ptr %n1_event{site}, i32 0, i32 7\n\
           store i64 %n1_ev{site}_payload0, ptr %n1_ef7_{site}, align 8\n\
           %n1_ef8_{site} = getelementptr %N1EventV1, ptr %n1_event{site}, i32 0, i32 8\n\
           store i64 %n1_ev{site}_payload1, ptr %n1_ef8_{site}, align 8\n\
           %n1_next{site} = add i32 %n1_used{site}, 1\n\
           store i32 %n1_next{site}, ptr %n1_usedp{site}, align 4\n\
           br label %n1_event_cont{site}\n\
         n1_event_drop{site}:\n\
           %n1_flagp{site} = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 0, i32 6\n\
           %n1_flags{site} = load i32, ptr %n1_flagp{site}, align 4\n\
           %n1_newflags{site} = or i32 %n1_flags{site}, 2\n\
           store i32 %n1_newflags{site}, ptr %n1_flagp{site}, align 4\n\
           %n1_dropp{site} = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 0, i32 23\n\
           %n1_dropped{site} = load i32, ptr %n1_dropp{site}, align 4\n\
           %n1_saturated{site} = icmp eq i32 %n1_dropped{site}, -1\n\
           %n1_dropinc{site} = add i32 %n1_dropped{site}, 1\n\
           %n1_dropnext{site} = select i1 %n1_saturated{site}, i32 %n1_dropped{site}, i32 %n1_dropinc{site}\n\
           store i32 %n1_dropnext{site}, ptr %n1_dropp{site}, align 4\n\
           br label %n1_event_cont{site}\n\
         n1_event_cont{site}:\n"
    )
}

/// Select only static event identity from the validated LLVM plan. The
/// enclosing emitter must still realize the step's condition and dynamic
/// operands from actual state before appending it.
pub(super) fn planned_event_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    operation: usize,
    template_index: usize,
    site: u32,
) -> Result<String, &'static str> {
    use super::plan::{Backend, EventKind};
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(Backend::DirectLlvm) {
        return Err("wrong backend association");
    }
    let op = plan.operations.get(operation).ok_or("missing operation")?;
    let step = op
        .facts
        .as_ref()
        .and_then(|f| f.template.get(template_index))
        .ok_or("missing event template")?;
    let kind = match step.kind {
        EventKind::Cut => 1,
        EventKind::OpReached => 2,
        EventKind::OpSuspend => 3,
        EventKind::OpComplete => 4,
        EventKind::ActivationEnter => 5,
        EventKind::ActivationLeave => 6,
        EventKind::SlotWrite => 7,
        EventKind::SlotTransfer => 8,
        EventKind::Branch => 9,
        EventKind::ShortCircuit => 10,
        EventKind::ReturnDeliver => 11,
        EventKind::RangeTrap => 12,
        EventKind::LimitStop => 13,
        EventKind::Terminal => 14,
    };
    Ok(event_fragment(
        site,
        kind,
        u32::try_from(op.function.0).map_err(|_| "function identity overflow")?,
        u32::try_from(op.block.0).map_err(|_| "block identity overflow")?,
        u32::try_from(operation).map_err(|_| "operation identity overflow")?,
    ))
}

/// Lower one FA3 reached-work relation without a runtime plan lookup. The
/// surrounding generated code supplies the actual fresh work ID, activation,
/// and nonroot open parent work ID `%n1_ev{site}_parent_work`; actual selected
/// branch and open-parent correctness remain separate replay obligations.
pub(super) fn reached_event_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    relation: super::plan::ReachRelationship,
    template_index: usize,
    site: u32,
) -> Result<String, &'static str> {
    use super::plan::{Backend, EventKind};
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(Backend::DirectLlvm)
        || !super::plan::relationship_matches(plan, relation)
    {
        return Err("invalid reached relationship");
    }
    let operation = usize::try_from(relation.operation).map_err(|_| "operation overflow")?;
    let step = plan
        .operations
        .get(operation)
        .and_then(|op| op.facts.as_ref())
        .and_then(|facts| facts.template.get(template_index))
        .ok_or("missing reached template")?;
    if step.kind != EventKind::OpReached {
        return Err("not a reached event");
    }
    let packed_ordinal_arity = (u64::from(relation.operand_ordinal) << 32)
        | (u64::from(relation.parent_operand_arity) << 48);
    let packed_operations =
        u64::from(relation.continuation_operation) | (u64::from(relation.producer_operation) << 32);
    let parent = if relation.parent_operation == u32::MAX {
        "0".to_owned()
    } else {
        format!("%n1_ev{site}_parent64")
    };
    let mut out = String::new();
    if relation.parent_operation != u32::MAX {
        out.push_str(&format!(
            "  %n1_ev{site}_parent64 = zext i32 %n1_ev{site}_parent_work to i64\n"
        ));
    }
    out.push_str(&format!(
        "  %n1_ev{site}_payload0 = or i64 {parent}, {packed_ordinal_arity}\n\
                           %n1_ev{site}_payload1 = or i64 0, {packed_operations}\n"
    ));
    out.push_str(&planned_event_fragment(
        validated,
        operation,
        template_index,
        site,
    )?);
    Ok(out)
}

/// Lower one FA3 suspension from the sealed plan's exact child and reason.
/// The generated control flow supplies `%n1_ev{site}_child_work` and the
/// current work subject. Freshness and the later reached record are checked
/// independently by replay, not inferred from the event count.
pub(super) fn suspend_event_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    operation: usize,
    template_index: usize,
    site: u32,
) -> Result<String, &'static str> {
    use super::plan::{Backend, EventKind, SuspensionReason};
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(Backend::DirectLlvm) {
        return Err("wrong backend association");
    }
    let step = plan
        .operations
        .get(operation)
        .and_then(|op| op.facts.as_ref())
        .and_then(|facts| facts.template.get(template_index))
        .ok_or("missing suspend template")?;
    if step.kind != EventKind::OpSuspend {
        return Err("not a suspend event");
    }
    let child =
        u32::try_from(step.child.ok_or("missing suspend child")?).map_err(|_| "child overflow")?;
    let parent = u32::try_from(operation).map_err(|_| "operation overflow")?;
    let (reason, operand) = match step.suspension_reason {
        Some(SuspensionReason::Child) => (1u32, true),
        Some(SuspensionReason::Call) => (2u32, false),
        Some(SuspensionReason::Control) => (3u32, true),
        None => return Err("missing suspension reason"),
    };
    let mut matches = plan.relationships.iter().copied().filter(|row| {
        row.parent_operation == parent
            && row.producer_operation == parent
            && row.operation == child
            && row.selected_target.is_none()
            && (row.operand_ordinal != u16::MAX) == operand
    });
    let relation = matches.next().ok_or("missing suspend relationship")?;
    if matches.next().is_some() || !super::plan::relationship_matches(plan, relation) {
        return Err("ambiguous suspend relationship");
    }
    let child_high = u64::from(child) << 32;
    let payload1 = u64::from(parent) | (u64::from(reason) << 32);
    let mut out = format!(
        "  %n1_ev{site}_child64 = zext i32 %n1_ev{site}_child_work to i64\n\
                           %n1_ev{site}_payload0 = or i64 %n1_ev{site}_child64, {child_high}\n\
                           %n1_ev{site}_payload1 = or i64 0, {payload1}\n"
    );
    out.push_str(&planned_event_fragment(
        validated,
        operation,
        template_index,
        site,
    )?);
    Ok(out)
}

/// Lower an FA3 completion record directly from a sealed plan. Existing
/// parent resumes and fresh successors use the actual generated
/// `%n1_ev{site}_next_work`; no-successor uses the matched sentinels. Replay
/// independently establishes open-parent identity, freshness, and edge.
pub(super) fn complete_event_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    operation: usize,
    incoming: super::plan::ReachRelationship,
    template_index: usize,
    site: u32,
) -> Result<String, &'static str> {
    use super::plan::{Backend, CompletionDisposition, CompletionTarget, EventKind};
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(Backend::DirectLlvm) {
        return Err("wrong backend association");
    }
    let step = plan
        .operations
        .get(operation)
        .and_then(|op| op.facts.as_ref())
        .and_then(|facts| facts.template.get(template_index))
        .ok_or("missing completion template")?;
    if step.kind != EventKind::OpComplete {
        return Err("not a completion event");
    }
    let completion = step.completion.ok_or("missing completion relationship")?;
    if !super::plan::completion_matches(plan, operation, incoming, completion) {
        return Err("invalid completion relationship");
    }
    let disposition = match completion.disposition {
        CompletionDisposition::Value => 1u32,
        CompletionDisposition::Control => 2,
        CompletionDisposition::NoValue => 3,
        CompletionDisposition::Terminal => 4,
    };
    let result = completion.result_slot.map(u32::from).unwrap_or(u32::MAX);
    let (next_operation, has_next) = match completion.target {
        CompletionTarget::ResumeParent { parent_operation } => (parent_operation, true),
        CompletionTarget::Fresh { relationship } => (relationship.operation, true),
        CompletionTarget::NoSuccessor => (u32::MAX, false),
    };
    let payload0 = u64::from(disposition) | (u64::from(result) << 32);
    let next_high = u64::from(next_operation) << 32;
    let mut out = format!("  %n1_ev{site}_payload0 = or i64 0, {payload0}\n");
    if has_next {
        out.push_str(&format!(
            "  %n1_ev{site}_next64 = zext i32 %n1_ev{site}_next_work to i64\n\
                               %n1_ev{site}_payload1 = or i64 %n1_ev{site}_next64, {next_high}\n"
        ));
    } else {
        out.push_str(&format!(
            "  %n1_ev{site}_payload1 = or i64 0, {next_high}\n"
        ));
    }
    out.push_str(&planned_event_fragment(
        validated,
        operation,
        template_index,
        site,
    )?);
    Ok(out)
}

/// Observe a unit fuel CUT before any charge is committed. The selected
/// operation's OP_REACHED is emitted after this CUT, including on a failed
/// charge; the caller then emits `fuel_commit_fragment`.
pub(super) fn fuel_cut_event_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    operation: usize,
    template_index: usize,
    site: u32,
) -> Result<String, &'static str> {
    use super::plan::{Backend, CutKind, EventKind};
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(Backend::DirectLlvm) {
        return Err("wrong backend association");
    }
    let facts = plan
        .operations
        .get(operation)
        .and_then(|op| op.facts.as_ref())
        .ok_or("missing fuel facts")?;
    if facts.fuel_charge != 1 {
        return Err("invalid unit fuel charge");
    }
    let step = facts
        .template
        .get(template_index)
        .ok_or("missing fuel template")?;
    if step.kind != EventKind::Cut || step.cut != Some(CutKind::Fuel) {
        return Err("not a fuel cut");
    }
    let mut out = format!("  %n1_fuel{site}_before_ptr = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 0, i32 12\n\
                           %n1_fuel{site}_before = load i64, ptr %n1_fuel{site}_before_ptr, align 8\n\
                           %n1_fuel{site}_overflow = icmp eq i64 %n1_fuel{site}_before, -1\n\
                           br i1 %n1_fuel{site}_overflow, label %n1_internal_invalid, label %n1_fuel_calc{site}\n\
                         n1_fuel_calc{site}:\n\
                           %n1_fuel{site}_after = add i64 %n1_fuel{site}_before, 1\n\
                           %n1_ev{site}_subject = or i32 0, 1\n\
                           %n1_ev{site}_payload0 = or i64 %n1_fuel{site}_before, 0\n\
                           %n1_ev{site}_payload1 = or i64 %n1_fuel{site}_after, 0\n");
    out.push_str(&planned_event_fragment(
        validated,
        operation,
        template_index,
        site,
    )?);
    Ok(out)
}

/// Commit the actual charge only if it fits, after reached-work publication.
/// The generated failure label owns LIMIT_STOP and exact ancestry cleanup.
pub(super) fn fuel_commit_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    site: u32,
) -> Result<String, &'static str> {
    if validated.plan().association.as_ref().map(|a| a.backend)
        != Some(super::plan::Backend::DirectLlvm)
    {
        return Err("wrong backend association");
    }
    Ok(format!("  %n1_fuel{site}_limit_ptr = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 1, i32 7\n\
                %n1_fuel{site}_limit = load i64, ptr %n1_fuel{site}_limit_ptr, align 8\n\
                %n1_fuel{site}_fits = icmp ule i64 %n1_fuel{site}_after, %n1_fuel{site}_limit\n\
                br i1 %n1_fuel{site}_fits, label %n1_fuel_continue{site}, label %n1_fuel_stop{site}\n\
              n1_fuel_continue{site}:\n\
                store i64 %n1_fuel{site}_after, ptr %n1_fuel{site}_before_ptr, align 8\n"))
}

/// Emit a depth or storage CUT from actual generated i64 current/prospective
/// values. The caller still owns the limit branch and later publication.
pub(super) fn nonfuel_cut_event_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    operation: usize,
    template_index: usize,
    site: u32,
) -> Result<String, &'static str> {
    use super::plan::{Backend, CutKind, EventKind};
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(Backend::DirectLlvm) {
        return Err("wrong backend association");
    }
    let step = plan
        .operations
        .get(operation)
        .and_then(|op| op.facts.as_ref())
        .and_then(|facts| facts.template.get(template_index))
        .ok_or("missing cut template")?;
    let kind = match (step.kind, step.cut) {
        (EventKind::Cut, Some(CutKind::CallDepth)) => 2u32,
        (EventKind::Cut, Some(CutKind::ExpressionDepth)) => 3u32,
        (EventKind::Cut, Some(CutKind::LogicalStorage)) => 4u32,
        _ => return Err("not a non-fuel cut"),
    };
    let mut out = format!(
        "  %n1_ev{site}_subject = or i32 0, {kind}\n\
                           %n1_ev{site}_payload0 = or i64 %n1_cut{site}_before, 0\n\
                           %n1_ev{site}_payload1 = or i64 %n1_cut{site}_after, 0\n"
    );
    out.push_str(&planned_event_fragment(
        validated,
        operation,
        template_index,
        site,
    )?);
    Ok(out)
}

/// Emit one event from the sealed limit suffix using actual failed-cut and
/// activation values supplied by direct generated control flow.
pub(super) fn limit_suffix_event_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    suffix_index: usize,
    step_index: usize,
    cut_site: u32,
    site: u32,
) -> Result<String, &'static str> {
    use super::plan::{Backend, CutKind, EventCondition, EventKind, EventOperand};
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(Backend::DirectLlvm) {
        return Err("wrong backend association");
    }
    let suffix = plan
        .limit_suffixes
        .get(suffix_index)
        .ok_or("missing limit suffix")?;
    let op = plan
        .operations
        .get(suffix.operation)
        .ok_or("missing stopped operation")?;
    let cut = op
        .facts
        .as_ref()
        .and_then(|facts| facts.template.get(suffix.cut_template_index))
        .ok_or("missing failed cut template")?;
    if cut.kind != EventKind::Cut
        || cut.cut != Some(suffix.cut)
        || suffix.steps.is_empty()
        || suffix.steps.len() > 4
    {
        return Err("invalid failed cut association");
    }
    let step = suffix
        .steps
        .get(step_index)
        .ok_or("missing limit suffix step")?;
    if step.condition != EventCondition::OnFailure {
        return Err("invalid limit suffix condition");
    }
    let (tag, mut out) = match step.kind {
        EventKind::LimitStop => {
            let subject = match suffix.cut {
                CutKind::Fuel => 1u32,
                CutKind::CallDepth => 2,
                CutKind::ExpressionDepth => 3,
                CutKind::LogicalStorage => 4,
            };
            if step.cut != Some(suffix.cut)
                || !matches!(&step.subject, EventOperand::Constant(value) if *value == u64::from(subject))
            {
                return Err("invalid limit stop");
            }
            let prefix = if suffix.cut == CutKind::Fuel {
                "fuel"
            } else {
                "cut"
            };
            (
                13u32,
                format!(
                    "  %n1_ev{site}_subject = or i32 0, {subject}\n\
                               %n1_ev{site}_payload0 = or i64 %n1_{prefix}{cut_site}_before, 0\n\
                               %n1_ev{site}_payload1 = or i64 %n1_{prefix}{cut_site}_after, 0\n"
                ),
            )
        }
        EventKind::ActivationLeave => {
            if !matches!(
                &step.subject,
                EventOperand::ActivationId | EventOperand::ParentActivationId
            ) {
                return Err("invalid limit leave");
            }
            let payload0 = super::short::packed_constant(&step.payload0)?;
            let payload1 = super::short::packed_constant(&step.payload1)?;
            (
                6u32,
                format!(
                    "  %n1_ev{site}_activation = or i32 %n1_leave{site}_parent, 0\n\
                              %n1_ev{site}_subject = or i32 %n1_leave{site}_child, 0\n\
                              %n1_ev{site}_payload0 = or i64 0, {payload0}\n\
                              %n1_ev{site}_payload1 = or i64 0, {payload1}\n"
                ),
            )
        }
        EventKind::Terminal => {
            if !matches!(&step.subject, EventOperand::Constant(value) if *value == u64::from(suffix.primary))
            {
                return Err("invalid limit terminal");
            }
            (14u32, format!("  %n1_ev{site}_primary_ptr = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 0, i32 4\n\
                               %n1_ev{site}_fuel_ptr = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 0, i32 12\n\
                               %n1_ev{site}_storage_ptr = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 0, i32 14\n\
                               %n1_ev{site}_subject = load i32, ptr %n1_ev{site}_primary_ptr, align 4\n\
                               %n1_ev{site}_payload0 = load i64, ptr %n1_ev{site}_fuel_ptr, align 8\n\
                               %n1_ev{site}_payload1 = load i64, ptr %n1_ev{site}_storage_ptr, align 8\n"))
        }
        _ => return Err("unsupported limit suffix event"),
    };
    out.push_str(&event_fragment(
        site,
        tag,
        u32::try_from(op.function.0).map_err(|_| "function overflow")?,
        u32::try_from(op.block.0).map_err(|_| "block overflow")?,
        u32::try_from(suffix.operation).map_err(|_| "operation overflow")?,
    ));
    Ok(out)
}

/// Active-root stop block only, including the post-activation entry cut.
/// Pre-entry and callee failures require separate origin/activation custody;
/// retained logical counts are never unwound here.
fn root_limit_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    operation: usize,
    template_index: usize,
    cut_site: u32,
) -> Result<String, &'static str> {
    use super::plan::{CutKind, EventKind, EventOperand, PlanRole};
    let plan = validated.plan();
    let op = plan
        .operations
        .get(operation)
        .ok_or("missing stopped operation")?;
    let entry_after_activation = |entry| {
        op.role == PlanRole::Entry
            && operation == entry
            && template_index == 5
            && op
                .facts
                .as_ref()
                .and_then(|facts| facts.template.get(4))
                .is_some_and(|step| step.kind == EventKind::ActivationEnter)
    };
    let (active_root_site, suffix_index) = match plan.root.0 {
        4 => {
            let sites = super::short::select(validated)?;
            let active = (operation == sites.root_return && op.role == PlanRole::Terminator)
                || ((operation == sites.and
                    || operation == sites.left_false
                    || operation == sites.equality
                    || operation == sites.step_call
                    || operation == sites.step_argument
                    || operation == sites.zero_literal)
                    && op.role == PlanRole::Expression)
                || entry_after_activation(sites.root_entry);
            (
                active,
                super::short::limit_suffix_index(validated, operation, template_index)?,
            )
        }
        6 => {
            let sites = super::wide::select(validated)?;
            let active = (operation == sites.root_return && op.role == PlanRole::Terminator)
                || ((operation == sites.binary
                    || operation == sites.call
                    || operation == sites.right)
                    && op.role == PlanRole::Expression)
                || entry_after_activation(sites.root_entry);
            (
                active,
                super::wide::limit_suffix_index(validated, operation, template_index)?,
            )
        }
        _ => return Err("unsupported root stop"),
    };
    if op.function != plan.root || !active_root_site {
        return Err("root-local stop required");
    }
    let suffix = plan
        .limit_suffixes
        .get(suffix_index)
        .ok_or("missing suffix")?;
    let (label, expected_primary) = match suffix.cut {
        CutKind::Fuel => ("fuel", 4),
        CutKind::CallDepth => ("depth", 5),
        CutKind::ExpressionDepth => ("depth", 6),
        CutKind::LogicalStorage => ("storage", 7),
    };
    if suffix.primary != expected_primary {
        return Err("unexpected stop primary");
    }
    let function = u32::try_from(op.function.0).map_err(|_| "function overflow")?;
    let block = u32::try_from(op.block.0).map_err(|_| "block overflow")?;
    let origin = match op.origin_kind {
        crate::mir::OriginKind::FunctionBoundary => 1u32,
        crate::mir::OriginKind::Statement => 2,
        crate::mir::OriginKind::If => 3,
        crate::mir::OriginKind::While => 4,
        _ => return Err("unsupported stopped origin"),
    };
    let id = cut_site;
    let mut out = format!(
        "n1_{label}_stop{id}:\n\
        %n1_stop{id}_frames = load i64, ptr %n1_frame_len_ptr, align 8\n\
        %n1_stop{id}_values = load i64, ptr %n1_value_len_ptr, align 8\n\
        %n1_stop{id}_frames_fit = icmp ule i64 %n1_stop{id}_frames, 4294967295\n\
        %n1_stop{id}_values_fit = icmp ule i64 %n1_stop{id}_values, 4294967295\n\
        %n1_stop{id}_activation_valid = icmp eq i32 %n1_root_activation, 1\n\
        %n1_stop{id}_frame_live = icmp eq i64 %n1_stop{id}_frames, 1\n\
        %n1_stop{id}_counts_fit = and i1 %n1_stop{id}_frames_fit, %n1_stop{id}_values_fit\n\
        %n1_stop{id}_owner_valid = and i1 %n1_stop{id}_activation_valid, %n1_stop{id}_frame_live\n\
        %n1_stop{id}_valid = and i1 %n1_stop{id}_counts_fit, %n1_stop{id}_owner_valid\n\
        br i1 %n1_stop{id}_valid, label %n1_stop{id}_record, label %n1_internal_invalid\n\
      n1_stop{id}_record:\n\
        %n1_stop{id}_frames32 = trunc i64 %n1_stop{id}_frames to i32\n\
        %n1_stop{id}_values32 = trunc i64 %n1_stop{id}_values to i32\n"
    );
    for (name, index, value) in [
        ("function", 8, function.to_string()),
        ("block", 9, block.to_string()),
        ("origin", 10, origin.to_string()),
        ("frames", 28, format!("%n1_stop{id}_frames32")),
        ("values", 29, format!("%n1_stop{id}_values32")),
    ] {
        out.push_str(&format!("  %n1_stop{id}_{name}_ptr = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 0, i32 {index}\n  store i32 {value}, ptr %n1_stop{id}_{name}_ptr, align 4\n"));
    }
    out.push_str(&terminal_primary_fragment(
        validated,
        id as usize,
        suffix.primary,
    )?);
    for (index, step) in suffix.steps.iter().enumerate() {
        let site = cut_site
            .checked_mul(4)
            .and_then(|n| n.checked_add(10_000))
            .and_then(|n| n.checked_add(u32::try_from(index).ok()?))
            .ok_or("site overflow")?;
        match step.kind {
            EventKind::ActivationLeave => {
                if step.activation != EventOperand::Constant(0)
                    || step.subject != EventOperand::ActivationId
                {
                    return Err("unexpected root leave");
                }
                out.push_str(&format!("  %n1_leave{site}_parent = or i32 0, 0\n  %n1_leave{site}_child = or i32 %n1_root_activation, 0\n"));
            }
            EventKind::LimitStop | EventKind::Terminal => {
                if step.activation != EventOperand::ActivationId {
                    return Err("unexpected stop activation");
                }
                out.push_str(&format!(
                    "  %n1_ev{site}_activation = or i32 %n1_root_activation, 0\n"
                ));
            }
            _ => return Err("unexpected stop step"),
        }
        out.push_str(&limit_suffix_event_fragment(
            validated,
            suffix_index,
            index,
            cut_site,
            site,
        )?);
    }
    out.push_str(&evidence_seal_fragment(validated, id as usize)?);
    Ok(out)
}

/// Emit an actual depth CUT and its failure edge. The caller supplies the
/// current i32 depth. The success edge immediately commits the appropriate
/// FA4 maximum; the caller separately updates the dynamic depth lifetime.
pub(super) fn depth_cut_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    operation: usize,
    template_index: usize,
    site: u32,
) -> Result<String, &'static str> {
    use super::plan::{Backend, CutKind, EventKind};
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(Backend::DirectLlvm) {
        return Err("wrong backend association");
    }
    let step = plan
        .operations
        .get(operation)
        .and_then(|op| op.facts.as_ref())
        .and_then(|facts| facts.template.get(template_index))
        .ok_or("missing depth template")?;
    let update = validated
        .depth_update_site(operation, template_index)
        .map_err(|_| "invalid FA4 update site")?;
    let (input_index, maximum_index) =
        match (step.kind, step.cut, update.kind, update.header_offset) {
            (EventKind::Cut, Some(CutKind::CallDepth), CutKind::CallDepth, 84) => (9u32, 16u32),
            (EventKind::Cut, Some(CutKind::ExpressionDepth), CutKind::ExpressionDepth, 92) => {
                (10u32, 18u32)
            }
            _ => return Err("not a depth cut"),
        };
    let mut out = format!(
        "  %n1_cut{site}_before = zext i32 %n1_depth{site}_current to i64\n\
                           %n1_cut{site}_after = add i64 %n1_cut{site}_before, 1\n"
    );
    out.push_str(&nonfuel_cut_event_fragment(
        validated,
        operation,
        template_index,
        site,
    )?);
    out.push_str(&format!("  %n1_depth{site}_limit_ptr = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 1, i32 {input_index}\n\
                           %n1_depth{site}_limit = load i32, ptr %n1_depth{site}_limit_ptr, align 4\n\
                           %n1_depth{site}_limit64 = zext i32 %n1_depth{site}_limit to i64\n\
                           %n1_depth{site}_fits = icmp ule i64 %n1_cut{site}_after, %n1_depth{site}_limit64\n\
                           br i1 %n1_depth{site}_fits, label %n1_depth_continue{site}, label %n1_depth_stop{site}\n\
                         n1_depth_continue{site}:\n\
                           %n1_depth{site}_success = trunc i64 %n1_cut{site}_after to i32\n\
                           %n1_depth{site}_max_ptr = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 0, i32 {maximum_index}\n\
                           %n1_depth{site}_previous = load i32, ptr %n1_depth{site}_max_ptr, align 4\n\
                           %n1_depth{site}_grows = icmp ult i32 %n1_depth{site}_previous, %n1_depth{site}_success\n\
                           %n1_depth{site}_maximum = select i1 %n1_depth{site}_grows, i32 %n1_depth{site}_success, i32 %n1_depth{site}_previous\n\
                           store i32 %n1_depth{site}_maximum, ptr %n1_depth{site}_max_ptr, align 4\n"));
    Ok(out)
}

/// Emit a checked storage attempt from actual i64 logical storage and growth
/// computed by generated reserve-site code. Capacity/length publication is
/// permitted only in the returned success block.
pub(super) fn storage_cut_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    operation: usize,
    template_index: usize,
    site: u32,
) -> Result<String, &'static str> {
    use super::plan::{Backend, CutKind, EventKind};
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(Backend::DirectLlvm) {
        return Err("wrong backend association");
    }
    let step = plan
        .operations
        .get(operation)
        .and_then(|op| op.facts.as_ref())
        .and_then(|facts| facts.template.get(template_index))
        .ok_or("missing storage template")?;
    if step.kind != EventKind::Cut || step.cut != Some(CutKind::LogicalStorage) {
        return Err("not a storage cut");
    }
    let mut out = format!("  %n1_cut{site}_before = or i64 %n1_storage{site}_current, 0\n\
                           %n1_cut{site}_after = add i64 %n1_storage{site}_current, %n1_storage{site}_growth\n\
                           %n1_storage{site}_overflow = icmp ult i64 %n1_cut{site}_after, %n1_cut{site}_before\n\
                           br i1 %n1_storage{site}_overflow, label %n1_internal_invalid, label %n1_storage_calc{site}\n\
                         n1_storage_calc{site}:\n");
    out.push_str(&nonfuel_cut_event_fragment(
        validated,
        operation,
        template_index,
        site,
    )?);
    // The attempted high-water is observed even when the capacity change is
    // rejected. Only the continuation may commit the capacity itself.
    out.push_str(&format!("  %n1_storage{site}_high_ptr = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 0, i32 14\n\
                           %n1_storage{site}_high = load i64, ptr %n1_storage{site}_high_ptr, align 8\n\
                           %n1_storage{site}_new_high = icmp ult i64 %n1_storage{site}_high, %n1_cut{site}_after\n\
                           %n1_storage{site}_high_value = select i1 %n1_storage{site}_new_high, i64 %n1_cut{site}_after, i64 %n1_storage{site}_high\n\
                           store i64 %n1_storage{site}_high_value, ptr %n1_storage{site}_high_ptr, align 8\n\
                           %n1_storage{site}_limit_ptr = getelementptr %N1CarrierV1, ptr %n1_carrier, i32 0, i32 1, i32 8\n\
                           %n1_storage{site}_limit = load i64, ptr %n1_storage{site}_limit_ptr, align 8\n\
                           %n1_storage{site}_fits = icmp ule i64 %n1_cut{site}_after, %n1_storage{site}_limit\n\
                           br i1 %n1_storage{site}_fits, label %n1_storage_continue{site}, label %n1_storage_stop{site}\n\
                         n1_storage_continue{site}:\n"));
    Ok(out)
}

#[cfg(test)]
mod short_pair_framing_controls {
    // These controls check framing only; they do not assemble or execute IR.
    #[test]
    fn vacancy_zeroes_both_carrier_payloads_before_the_vacancy_event() {
        let source = include_str!("llvm.rs");
        let body = source
            .split("pub(super) fn slot_vacate_fragment(")
            .nth(1)
            .unwrap()
            .split("pub(super) fn slot_vacate_with_event_fragment(")
            .next()
            .unwrap();
        let low = body
            .find("store i64 0, ptr %n1_vacate{site}_payload0")
            .unwrap();
        let high = body
            .find("store i64 0, ptr %n1_vacate{site}_payload1")
            .unwrap();
        let state = body
            .find("store i16 5, ptr %n1_vacate{site}_state")
            .unwrap();
        assert!(low < state && high < state);
        let wrapper = source
            .split("pub(super) fn slot_vacate_with_event_fragment(")
            .nth(1)
            .unwrap()
            .split("/// Store the already checked, narrowed range result")
            .next()
            .unwrap();
        assert!(
            wrapper.find("slot_vacate_fragment(").unwrap()
                < wrapper.find("planned_event_fragment(").unwrap()
        );
        assert!(!body.contains("events_capacity"));
    }
    #[test]
    fn seed_entry_prefix_keeps_cut_and_activation_order() {
        let source = include_str!("llvm.rs");
        let body = source
            .split("fn seed_entry_fragment(")
            .nth(1)
            .unwrap()
            .split("pub(super) fn wide_seed_literal_fragment(")
            .next()
            .unwrap();
        let names = [
            "fuel_cut_event_fragment",
            "reached_event_fragment",
            "fuel_commit_fragment",
            "depth_cut_fragment",
            "storage_cut_fragment",
            "activation_enter_event_fragment",
        ];
        let offsets: Vec<_> = names.iter().map(|name| body.find(name).unwrap()).collect();
        assert!(offsets.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(!body.contains("complete_event_fragment"));
        assert!(body.contains("facts.continuation != Some(seed_call)"));
        assert!(body.contains("facts.responsibility != Responsibility::Generated"));
    }
    #[test]
    fn rejects_duplicate_preamble_and_entry_substitution() {
        let normal = format!(
            "{}\ndefine void @b38_n1_llvm_short(ptr %x) {{}}",
            super::ABI_DECLARATIONS
        );
        let control = "\ndefine void @b38_n1_llvm_short_rhs_control(ptr %x) {}";
        let callee = "define internal void @n1_f1(ptr %x, ptr %y) {}";
        assert!(super::short_pair_framing(&normal, control, callee));
        assert!(!super::short_pair_framing(
            &format!("{normal}{}", super::ABI_DECLARATIONS),
            control,
            callee
        ));
        assert!(!super::short_pair_framing(
            &normal,
            &format!("{}{control}", super::ABI_DECLARATIONS),
            callee
        ));
        assert!(!super::short_pair_framing(&normal, &normal, callee));
        assert!(!super::short_pair_framing(
            &normal,
            control,
            "define internal void @n1_f2() {}"
        ));
    }
}
