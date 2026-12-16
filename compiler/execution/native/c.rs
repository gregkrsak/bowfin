//! C/GCC backend: fixed target-side carrier declarations.
//!
//! This is only the ABI declaration prefix. Emission of semantic operations,
//! event transitions, and entry points must use a validated NativePlanV1;
//! until those are implemented this module emits no executable product.

/// Carrier layout declarations consumed by the GNU C17 emitter.
pub(super) const ABI_DECLARATIONS: &str = r#"
#include <stdint.h>
#include <stddef.h>
#include <limits.h>
_Static_assert(CHAR_BIT == 8, "N1 requires octets");
_Static_assert(sizeof(__int128) == 16, "N1 requires i128");
_Static_assert(__BYTE_ORDER__ == __ORDER_LITTLE_ENDIAN__, "N1 requires little-endian");

typedef struct {
    _Alignas(8) uint8_t magic[8];
    uint32_t version, bytes, total, primary, evidence, flags;
    uint32_t root, terminal_function, terminal_block, terminal_origin;
    uint64_t fuel_limit, fuel_used, storage_limit, storage_high;
    uint32_t call_limit, call_max, expr_limit, expr_max;
    uint32_t slots_used, slots_capacity, events_used, events_capacity;
    uint32_t dropped_events, rejection_reason;
    uint64_t trap_low, trap_high, nonce;
    uint32_t final_frames, final_values;
    uint64_t schedule;
} N1HeaderV1;

typedef struct {
    _Alignas(8) uint8_t magic[8];
    uint32_t version, bytes, root, slot_budget, event_budget, reserved;
    uint64_t fuel, storage;
    uint32_t call_depth, expression_depth;
    uint64_t nonce;
} N1InputV1;

typedef struct {
    _Alignas(8) uint8_t fixture[32];
    uint8_t plan[32], product[32], contract[32];
} N1AssociationV1;

typedef struct {
    _Alignas(8) uint32_t owner;
    uint32_t subject;
    uint16_t role, state, kind, mask;
    uint32_t nominal, activation, generation, reserved;
    uint64_t payload0, payload1;
} N1SlotV1;

typedef struct {
    _Alignas(8) uint64_t sequence;
    uint32_t kind, function, block, operation, activation, subject;
    uint64_t payload0, payload1;
} N1EventV1;

typedef struct {
    _Alignas(8) N1HeaderV1 header;
    N1InputV1 input;
    N1AssociationV1 association;
    N1SlotV1 slots[16];
    N1EventV1 events[16384];
} N1CarrierV1;

/* Private generated-call state. It is not part of the carrier ABI and holds
   no Bowfin value, plan cursor, dispatch selector, or authoritative evidence. */
typedef struct {
    uint32_t next_work, next_activation, call_depth, expression_depth;
    uint32_t caller_work, callee_work, caller_activation, caller_function, caller_block, caller_origin, invalid;
    uint64_t logical_storage, frame_len, frame_cap, task_len, task_cap, value_len, value_cap;
} N1CallState;

#define N1_OFFSET(T, F, O) _Static_assert(offsetof(T, F) == (O), "N1 offset: " #T "." #F)
#define N1_SIZE(T, S) _Static_assert(sizeof(T) == (S) && _Alignof(T) == 8, "N1 size/alignment: " #T)
N1_SIZE(N1HeaderV1, 160); N1_SIZE(N1InputV1, 64);
N1_SIZE(N1AssociationV1, 128); N1_SIZE(N1SlotV1, 48);
N1_SIZE(N1EventV1, 48); N1_SIZE(N1CarrierV1, 787552);
N1_OFFSET(N1HeaderV1, magic, 0); N1_OFFSET(N1HeaderV1, version, 8);
N1_OFFSET(N1HeaderV1, bytes, 12); N1_OFFSET(N1HeaderV1, total, 16);
N1_OFFSET(N1HeaderV1, primary, 20); N1_OFFSET(N1HeaderV1, evidence, 24);
N1_OFFSET(N1HeaderV1, flags, 28); N1_OFFSET(N1HeaderV1, root, 32);
N1_OFFSET(N1HeaderV1, terminal_function, 36); N1_OFFSET(N1HeaderV1, terminal_block, 40);
N1_OFFSET(N1HeaderV1, terminal_origin, 44); N1_OFFSET(N1HeaderV1, fuel_limit, 48);
N1_OFFSET(N1HeaderV1, fuel_used, 56); N1_OFFSET(N1HeaderV1, storage_limit, 64);
N1_OFFSET(N1HeaderV1, storage_high, 72); N1_OFFSET(N1HeaderV1, call_limit, 80);
N1_OFFSET(N1HeaderV1, call_max, 84); N1_OFFSET(N1HeaderV1, expr_limit, 88);
N1_OFFSET(N1HeaderV1, expr_max, 92); N1_OFFSET(N1HeaderV1, slots_used, 96);
N1_OFFSET(N1HeaderV1, slots_capacity, 100); N1_OFFSET(N1HeaderV1, events_used, 104);
N1_OFFSET(N1HeaderV1, events_capacity, 108); N1_OFFSET(N1HeaderV1, dropped_events, 112);
N1_OFFSET(N1HeaderV1, rejection_reason, 116); N1_OFFSET(N1HeaderV1, trap_low, 120);
N1_OFFSET(N1HeaderV1, trap_high, 128); N1_OFFSET(N1HeaderV1, nonce, 136);
N1_OFFSET(N1HeaderV1, final_frames, 144); N1_OFFSET(N1HeaderV1, final_values, 148);
N1_OFFSET(N1HeaderV1, schedule, 152);
N1_OFFSET(N1InputV1, magic, 0); N1_OFFSET(N1InputV1, version, 8);
N1_OFFSET(N1InputV1, bytes, 12); N1_OFFSET(N1InputV1, root, 16);
N1_OFFSET(N1InputV1, slot_budget, 20); N1_OFFSET(N1InputV1, event_budget, 24);
N1_OFFSET(N1InputV1, reserved, 28); N1_OFFSET(N1InputV1, fuel, 32);
N1_OFFSET(N1InputV1, storage, 40); N1_OFFSET(N1InputV1, call_depth, 48);
N1_OFFSET(N1InputV1, expression_depth, 52); N1_OFFSET(N1InputV1, nonce, 56);
N1_OFFSET(N1AssociationV1, fixture, 0); N1_OFFSET(N1AssociationV1, plan, 32);
N1_OFFSET(N1AssociationV1, product, 64); N1_OFFSET(N1AssociationV1, contract, 96);
N1_OFFSET(N1SlotV1, owner, 0); N1_OFFSET(N1SlotV1, subject, 4);
N1_OFFSET(N1SlotV1, role, 8); N1_OFFSET(N1SlotV1, state, 10);
N1_OFFSET(N1SlotV1, kind, 12); N1_OFFSET(N1SlotV1, mask, 14);
N1_OFFSET(N1SlotV1, nominal, 16); N1_OFFSET(N1SlotV1, activation, 20);
N1_OFFSET(N1SlotV1, generation, 24); N1_OFFSET(N1SlotV1, reserved, 28);
N1_OFFSET(N1SlotV1, payload0, 32); N1_OFFSET(N1SlotV1, payload1, 40);
N1_OFFSET(N1EventV1, sequence, 0); N1_OFFSET(N1EventV1, kind, 8);
N1_OFFSET(N1EventV1, function, 12); N1_OFFSET(N1EventV1, block, 16);
N1_OFFSET(N1EventV1, operation, 20); N1_OFFSET(N1EventV1, activation, 24);
N1_OFFSET(N1EventV1, subject, 28); N1_OFFSET(N1EventV1, payload0, 32);
N1_OFFSET(N1EventV1, payload1, 40);
N1_OFFSET(N1CarrierV1, header, 0); N1_OFFSET(N1CarrierV1, input, 160);
N1_OFFSET(N1CarrierV1, association, 224); N1_OFFSET(N1CarrierV1, slots, 352);
N1_OFFSET(N1CarrierV1, events, 1120);
#undef N1_OFFSET
#undef N1_SIZE
"#;

/// Format a signed i64 as a C expression without ever lexing its magnitude as
/// an out-of-range signed integer literal. This helper does not emit a program.
fn literal(value: i64) -> String {
    if value == i64::MIN {
        "(-INT64_C(9223372036854775807) - INT64_C(1))".to_owned()
    } else if value < 0 {
        format!("(-INT64_C({}))", -value)
    } else {
        format!("INT64_C({value})")
    }
}

/// Generate the mandatory zero-nonce no-work admission branch. The caller must
/// emit this before any other carrier write and must separately implement all
/// remaining admission checks before entering semantic code.
pub(super) fn zero_nonce_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
) -> Result<String, &'static str> {
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(super::plan::Backend::RestrictedC) {
        return Err("wrong backend association");
    }
    Ok(r#"if (n1_carrier->input.nonce == UINT64_C(0)) {
    n1_carrier->header.magic[0] = 'B'; n1_carrier->header.magic[1] = 'W';
    n1_carrier->header.magic[2] = 'N'; n1_carrier->header.magic[3] = '1';
    n1_carrier->header.magic[4] = 'H'; n1_carrier->header.magic[5] = 'D';
    n1_carrier->header.magic[6] = 'R'; n1_carrier->header.magic[7] = '1';
    n1_carrier->header.version = UINT32_C(1);
    n1_carrier->header.bytes = UINT32_C(160);
    n1_carrier->header.total = UINT32_C(787552);
    n1_carrier->header.root = UINT32_MAX;
    n1_carrier->header.terminal_function = UINT32_MAX;
    n1_carrier->header.terminal_block = UINT32_MAX;
    n1_carrier->header.flags = UINT32_C(1);
    n1_carrier->header.rejection_reason = UINT32_C(1);
    n1_carrier->header.evidence = UINT32_C(5);
    return;
}
"#
    .to_owned())
}

/// Generated input admission before any semantic carrier write. Association
/// digests and plan/product binding are separate checks and must also succeed
/// before RUNNING. All rejected branches write only the bounded header.
pub(super) fn input_admission_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
) -> Result<String, &'static str> {
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(super::plan::Backend::RestrictedC) {
        return Err("wrong backend association");
    }
    let root = u32::try_from(plan.root.0).map_err(|_| "root identity overflow")?;
    Ok(format!(
        r#"uint32_t n1_admission_reason = UINT32_C(0);
if (n1_carrier->input.nonce == UINT64_C(0)) n1_admission_reason = UINT32_C(1);
else if (n1_carrier->input.magic[0] != 'B' || n1_carrier->input.magic[1] != 'W' ||
         n1_carrier->input.magic[2] != 'N' || n1_carrier->input.magic[3] != '1' ||
         n1_carrier->input.magic[4] != 'I' || n1_carrier->input.magic[5] != 'N' ||
         n1_carrier->input.magic[6] != 'P' || n1_carrier->input.magic[7] != '1') n1_admission_reason = UINT32_C(2);
else if (n1_carrier->input.version != UINT32_C(1) || n1_carrier->input.bytes != UINT32_C(64)) n1_admission_reason = UINT32_C(3);
else if (n1_carrier->input.reserved != UINT32_C(0)) n1_admission_reason = UINT32_C(4);
else if (n1_carrier->input.root != UINT32_C({root}) || n1_carrier->input.slot_budget != UINT32_C(16) ||
         n1_carrier->input.event_budget == UINT32_C(0) || n1_carrier->input.event_budget > UINT32_C(16384) ||
         n1_carrier->input.fuel == UINT64_C(0) || n1_carrier->input.storage == UINT64_C(0) ||
         n1_carrier->input.call_depth == UINT32_C(0) || n1_carrier->input.expression_depth == UINT32_C(0)) n1_admission_reason = UINT32_C(5);
if (n1_admission_reason != UINT32_C(0)) {{
    n1_carrier->header.magic[0] = 'B'; n1_carrier->header.magic[1] = 'W';
    n1_carrier->header.magic[2] = 'N'; n1_carrier->header.magic[3] = '1';
    n1_carrier->header.magic[4] = 'H'; n1_carrier->header.magic[5] = 'D';
    n1_carrier->header.magic[6] = 'R'; n1_carrier->header.magic[7] = '1';
    n1_carrier->header.version = UINT32_C(1); n1_carrier->header.bytes = UINT32_C(160);
    n1_carrier->header.total = UINT32_C(787552); n1_carrier->header.root = UINT32_MAX;
    n1_carrier->header.terminal_function = UINT32_MAX; n1_carrier->header.terminal_block = UINT32_MAX;
    n1_carrier->header.flags = UINT32_C(1); n1_carrier->header.rejection_reason = n1_admission_reason;
    n1_carrier->header.evidence = UINT32_C(5); return;
}}
"#
    ))
}

/// Emit fixed byte comparisons against the descriptor of this exact sealed
/// plan. A PlannedProduct only supplies the pre-emission association; the
/// coordinator must independently authenticate the completed source/object/
/// executable record before entry. No runtime digest or plan dispatch occurs.
pub(super) fn association_admission_fragment<'p, 'a>(
    validated: &super::plan::ValidatedPlan<'p, 'a>,
    product: &super::plan::PlannedProduct<'p, 'a>,
) -> Result<String, &'static str> {
    use std::fmt::Write;
    if validated.plan().association.as_ref().map(|a| a.backend)
        != Some(super::plan::Backend::RestrictedC)
    {
        return Err("wrong backend association");
    }
    let (_, association) = product
        .for_plan(validated)
        .map_err(|_| "plan/product mismatch")?;
    let mut out = String::from("if (\n");
    let mut count = 0usize;
    for (name, bytes) in [
        ("fixture", association.fixture),
        ("plan", association.plan),
        ("product", association.product),
        ("contract", association.contract),
    ] {
        for (index, value) in bytes.iter().enumerate() {
            if count != 0 {
                out.push_str(" ||\n");
            }
            write!(
                out,
                "  n1_carrier->association.{name}[{index}] != UINT8_C({value})"
            )
            .map_err(|_| "association formatting")?;
            count += 1;
        }
    }
    out.push_str(r#") {
    n1_carrier->header.magic[0] = 'B'; n1_carrier->header.magic[1] = 'W';
    n1_carrier->header.magic[2] = 'N'; n1_carrier->header.magic[3] = '1';
    n1_carrier->header.magic[4] = 'H'; n1_carrier->header.magic[5] = 'D';
    n1_carrier->header.magic[6] = 'R'; n1_carrier->header.magic[7] = '1';
    n1_carrier->header.version = UINT32_C(1); n1_carrier->header.bytes = UINT32_C(160);
    n1_carrier->header.total = UINT32_C(787552); n1_carrier->header.root = UINT32_MAX;
    n1_carrier->header.terminal_function = UINT32_MAX; n1_carrier->header.terminal_block = UINT32_MAX;
    n1_carrier->header.flags = UINT32_C(1); n1_carrier->header.rejection_reason = UINT32_C(6);
    n1_carrier->header.evidence = UINT32_C(5); return;
}
"#);
    Ok(out)
}

/// Publish the initial header only after all generated admission and
/// association checks have succeeded. The coordinator has zeroed the header,
/// slots and events; this fragment does not perform those checks or clear data.
/// `RUNNING` is written last, after the accepted invocation nonce is retained.
pub(super) fn running_header_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
) -> Result<String, &'static str> {
    if validated.plan().association.as_ref().map(|a| a.backend)
        != Some(super::plan::Backend::RestrictedC)
    {
        return Err("wrong backend association");
    }
    Ok(
        r#"n1_carrier->header.magic[0] = 'B'; n1_carrier->header.magic[1] = 'W';
n1_carrier->header.magic[2] = 'N'; n1_carrier->header.magic[3] = '1';
n1_carrier->header.magic[4] = 'H'; n1_carrier->header.magic[5] = 'D';
n1_carrier->header.magic[6] = 'R'; n1_carrier->header.magic[7] = '1';
n1_carrier->header.version = UINT32_C(1);
n1_carrier->header.bytes = UINT32_C(160);
n1_carrier->header.total = UINT32_C(787552);
n1_carrier->header.root = n1_carrier->input.root;
n1_carrier->header.terminal_function = UINT32_MAX;
n1_carrier->header.terminal_block = UINT32_MAX;
n1_carrier->header.fuel_limit = n1_carrier->input.fuel;
n1_carrier->header.storage_limit = n1_carrier->input.storage;
n1_carrier->header.call_limit = n1_carrier->input.call_depth;
n1_carrier->header.expr_limit = n1_carrier->input.expression_depth;
n1_carrier->header.slots_capacity = UINT32_C(16);
n1_carrier->header.events_capacity = n1_carrier->input.event_budget;
n1_carrier->header.schedule = UINT64_C(1);
n1_carrier->header.nonce = n1_carrier->input.nonce;
n1_carrier->header.primary = UINT32_C(1);
"#
        .to_owned(),
    )
}

/// The terminal primary is chosen at a statically selected generated edge.
/// Location, census, trap details and TERMINAL event remain separate planned
/// writes; this fragment cannot by itself establish a complete outcome.
pub(super) fn terminal_primary_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    primary: u32,
) -> Result<String, &'static str> {
    if validated.plan().association.as_ref().map(|a| a.backend)
        != Some(super::plan::Backend::RestrictedC)
        || !(2..=7).contains(&primary)
    {
        return Err("invalid terminal primary");
    }
    Ok(format!(
        "n1_carrier->header.primary = UINT32_C({primary});\n"
    ))
}

/// Last generated carrier mutation after all semantic and event writes.
pub(super) fn evidence_seal_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
) -> Result<String, &'static str> {
    if validated.plan().association.as_ref().map(|a| a.backend)
        != Some(super::plan::Backend::RestrictedC)
    {
        return Err("wrong backend association");
    }
    Ok("n1_carrier->header.evidence = n1_carrier->header.dropped_events != UINT32_C(0) ? UINT32_C(4) : UINT32_C(1);\nreturn;\n".to_owned())
}
/// Lower the directly representable scalar computation of one approved plan
/// expression. Its caller still owns the separately validated surrounding
/// event, cut, slot and control-flow transitions. This is not a complete
/// emitter and cannot be used as an executable product by itself.
pub(super) fn scalar_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    ordinal: usize,
) -> Result<String, &'static str> {
    use crate::hir::{BinaryOp, ExprKind, ExprType};
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(super::plan::Backend::RestrictedC) {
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
            "uint8_t n1_v{id} = UINT8_C({});\n",
            u8::from(*value)
        )),
        ExprKind::IntegerLiteral(value) | ExprKind::FormedRangeLiteral(value)
            if operation.children.is_empty() =>
        {
            Ok(format!("int64_t n1_v{id} = {};\n", literal(*value)))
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
                    Ok(numeric_compare_fragment(id, left, right, "<="))
                }
                BinaryOp::Equal if numeric(left_expr.ty) && numeric(right_expr.ty) => {
                    Ok(numeric_compare_fragment(id, left, right, "=="))
                }
                BinaryOp::Equal
                    if left_expr.ty == ExprType::Bool && right_expr.ty == ExprType::Bool =>
                {
                    Ok(format!(
                        "uint8_t n1_v{id} = (uint8_t)(n1_v{left} == n1_v{right});\n"
                    ))
                }
                _ => Err("scalar control flow requires structured lowering"),
            }
        }
        _ => Err("expression requires structured lowering"),
    }
}

/// Publish an already evaluated literal into its already reserved plan slot.
/// The caller owns the preceding logical publication cut and the matching
/// SLOT_WRITE event. Raw literals retain FA2-R1's i64 bits and never widen
/// the source slot. This fragment is not a complete emitted function.
pub(super) fn literal_publication_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    ordinal: usize,
    slot_index: usize,
) -> Result<String, &'static str> {
    use super::plan::{SlotRole, SlotValueKind};
    use crate::hir::{ExprKind, ExprType};
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(super::plan::Backend::RestrictedC) {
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
    match (&expr.kind, expr.ty) {
        (ExprKind::IntegerLiteral(_), ExprType::IntegerLiteral)
            if slot.role == SlotRole::Expression
                && slot.value_kind == SlotValueKind::Range
                && slot.nominal_type == 0xffff_fffd =>
        {
            ()
        }
        (ExprKind::FormedRangeLiteral(_), ExprType::Range(range))
            if matches!(slot.role, SlotRole::Expression | SlotRole::CallArgument)
                && slot.value_kind == SlotValueKind::Range
                && range.0 < 3
                && u32::try_from(range.0).ok() == Some(slot.nominal_type) =>
        {
            ()
        }
        (ExprKind::BoolLiteral(_), ExprType::Bool)
            if matches!(slot.role, SlotRole::Expression | SlotRole::ControlValue)
                && slot.value_kind == SlotValueKind::Bool
                && slot.nominal_type == 0xffff_fffe =>
        {
            ()
        }
        _ => return Err("literal kind or nominal mismatch"),
    }
    Ok(format!(
        "n1_carrier->slots[{}].payload0 = (uint64_t)n1_v{ordinal};\n\
                n1_carrier->slots[{}].payload1 = UINT64_C(0);\n\
                n1_carrier->slots[{}].mask = UINT16_C(0);\n\
                n1_carrier->slots[{}].state = UINT16_C(3);\n",
        slot.color, slot.color, slot.color, slot.color
    ))
}

/// Reserve the actual authoritative row selected by a sealed liveness site.
/// The generated caller supplies this occurrence's actual activation and
/// semantic generation as u32 values; the planned cut must already have
/// succeeded and the matching reserve event is emitted separately. No runtime
/// allocator, plan cursor, or reconstruction from an expected state is used.
pub(super) fn slot_reserve_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    ordinal: usize,
    slot_index: usize,
    site: u32,
) -> Result<String, &'static str> {
    use super::plan::{Backend, SlotRole, SlotValueKind};
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(Backend::RestrictedC) {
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
    let color = slot.color;
    let subject = slot.subject;
    let nominal = slot.nominal_type;
    let prefix = u32::from(color) + 1;
    Ok(format!("_Static_assert(_Generic(n1_slot{site}_activation, uint32_t: 1, default: 0), \"N1 slot activation width\");\n\
                _Static_assert(_Generic(n1_slot{site}_generation, uint32_t: 1, default: 0), \"N1 slot generation width\");\n\
                n1_carrier->slots[{color}].owner = UINT32_C({owner});\n\
                n1_carrier->slots[{color}].subject = UINT32_C({subject});\n\
                n1_carrier->slots[{color}].role = UINT16_C({role});\n\
                n1_carrier->slots[{color}].state = UINT16_C(1);\n\
                n1_carrier->slots[{color}].kind = UINT16_C({kind});\n\
                n1_carrier->slots[{color}].mask = UINT16_C(0);\n\
                n1_carrier->slots[{color}].nominal = UINT32_C({nominal});\n\
                n1_carrier->slots[{color}].activation = n1_slot{site}_activation;\n\
                n1_carrier->slots[{color}].generation = n1_slot{site}_generation;\n\
                n1_carrier->slots[{color}].reserved = UINT32_C(0);\n\
                n1_carrier->slots[{color}].payload0 = UINT64_C(0);\n\
                n1_carrier->slots[{color}].payload1 = UINT64_C(0);\n\
                if (n1_carrier->header.slots_used < UINT32_C({prefix})) n1_carrier->header.slots_used = UINT32_C({prefix});\n"))
}

/// Reserve then report the actual row's metadata. The successful storage cut
/// must precede this fragment; evidence exhaustion does not undo the reserve.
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
    let color = slot.color;
    let subject = u32::from(color) | (1 << 16);
    out.push_str(&format!("uint32_t n1_ev{site}_activation = n1_carrier->slots[{color}].activation;\n\
                           uint32_t n1_ev{site}_subject = UINT32_C({subject});\n\
                           uint64_t n1_ev{site}_payload0 = (uint64_t)n1_carrier->slots[{color}].generation | ((uint64_t)n1_carrier->slots[{color}].role << 32) | ((uint64_t)n1_carrier->slots[{color}].state << 48);\n\
                           uint64_t n1_ev{site}_payload1 = (uint64_t)n1_carrier->slots[{color}].subject | ((uint64_t)n1_carrier->slots[{color}].nominal << 32);\n"));
    out.push_str(&planned_event_fragment(
        validated,
        event_operation,
        template_index,
        site,
    )?);
    Ok(out)
}

/// Observe a committed single-slot PARTIAL/AVAILABLE row. In-place mutation
/// requires the separately paired source-to-destination operation and vacancy.
pub(super) fn slot_value_event_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    operation: usize,
    template_index: usize,
    site: u32,
) -> Result<String, &'static str> {
    use super::plan::{Backend, EventKind, SlotAction};
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(Backend::RestrictedC) {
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
    let mut out = format!(
        "uint32_t n1_ev{site}_activation = n1_carrier->slots[{color}].activation;\n\
                           uint32_t n1_ev{site}_subject = UINT32_C({subject});\n\
                           uint64_t n1_ev{site}_payload0 = n1_carrier->slots[{color}].payload0;\n\
                           uint64_t n1_ev{site}_payload1 = n1_carrier->slots[{color}].payload1;\n"
    );
    out.push_str(&planned_event_fragment(
        validated,
        operation,
        template_index,
        site,
    )?);
    Ok(out)
}

/// Exact nominal trap assignment selection. These identities are selected at
/// generation time; the paired emitter must still check the live carrier rows
/// and the reservations' actual generation variables on the executing path.
pub(super) struct AssignmentPair {
    pub(super) operation: usize,
    pub(super) source_operation: usize,
    pub(super) destination_operation: usize,
    pub(super) source: u16,
    pub(super) destination: u16,
    pub(super) owner: u32,
    pub(super) source_subject: u32,
    pub(super) destination_subject: u32,
    pub(super) field: u16,
    pub(super) write_index: usize,
    pub(super) vacancy_index: usize,
}

pub(super) fn assignment_pair_selection(
    validated: &super::plan::ValidatedPlan<'_, '_>,
) -> Result<AssignmentPair, &'static str> {
    use super::plan::{ActivationSource, GenerationRule, SlotRole, SlotValueKind};
    use crate::mir::Statement;
    let plan = validated.plan();
    super::validate::trap_assignment(plan).map_err(|_| "invalid assignment template")?;
    let shape = super::plan::trap_structure(plan).map_err(|_| "invalid trap structure")?;
    let op = plan
        .operations
        .get(shape.assignment)
        .ok_or("missing assignment")?;
    let source_op = plan
        .operations
        .get(shape.assigned_value)
        .ok_or("missing RHS operation")?;
    let destination_op = plan
        .operations
        .get(shape.initial_let)
        .ok_or("missing local operation")?;
    if source_op.function != op.function || destination_op.function != op.function {
        return Err("wrong assignment owner");
    }
    let block = plan
        .executable
        .function(op.function)
        .map_err(|_| "missing assignment function")?
        .block(op.block);
    let Statement::CopyFieldAssign {
        owner,
        record,
        field,
        ..
    } = block
        .statements()
        .get(op.statement)
        .ok_or("missing assignment statement")?
    else {
        return Err("not a field assignment");
    };
    let owner_subject = u32::try_from(owner.0).map_err(|_| "local subject overflow")?;
    let source_subject = u32::try_from(shape.assigned_value).map_err(|_| "RHS subject overflow")?;
    if record.0 != 0 || field.0 != 0 {
        return Err("wrong assignment field");
    }
    let source_facts = source_op.facts.as_ref().ok_or("missing RHS facts")?;
    let destination_facts = destination_op.facts.as_ref().ok_or("missing local facts")?;
    let [source] = source_facts.slots.as_slice() else {
        return Err("wrong RHS slots");
    };
    let [destination] = destination_facts.slots.as_slice() else {
        return Err("wrong owner slots");
    };
    if source.operation != shape.assigned_value
        || source.owner_function != op.function
        || source.subject != source_subject
        || source.role != SlotRole::Expression
        || source.value_kind != SlotValueKind::Range
        || source.nominal_type != 0
        || source.activation != ActivationSource::Current
        || source.generation != GenerationRule::FirstForSemanticIdentity
        || destination.operation != shape.initial_let
        || destination.owner_function != op.function
        || destination.subject != owner_subject
        || destination.role != SlotRole::Local
        || destination.value_kind != SlotValueKind::State
        || destination.nominal_type != 0x8000_0000
        || destination.activation != ActivationSource::Current
        || destination.generation != GenerationRule::FirstForSemanticIdentity
        || source.color >= 16
        || destination.color >= 16
        || source.color == destination.color
    {
        return Err("invalid assignment slots");
    }
    let facts = op.facts.as_ref().ok_or("missing assignment facts")?;
    let write = facts.template.get(4).ok_or("missing assignment write")?;
    let vacancy = facts.template.get(5).ok_or("missing RHS vacancy")?;
    if write.source_slot != Some(source.color)
        || write.destination_slot != Some(destination.color)
        || vacancy.source_slot != Some(source.color)
        || vacancy.destination_slot.is_some()
    {
        return Err("redirected assignment pair");
    }
    Ok(AssignmentPair {
        operation: shape.assignment,
        source_operation: shape.assigned_value,
        destination_operation: shape.initial_let,
        source: source.color,
        destination: destination.color,
        owner: u32::try_from(op.function.0).map_err(|_| "function owner overflow")?,
        source_subject,
        destination_subject: owner_subject,
        field: 0,
        write_index: 4,
        vacancy_index: 5,
    })
}

/// Direct nominal assignment. Intentionally unwired: an owning assembler must
/// bind both reservation-site generation variables to this exact control-flow
/// path before this fragment can contribute to a callable product.
fn assignment_pair_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    source_site: u32,
    destination_site: u32,
    write_site: u32,
    vacancy_site: u32,
) -> Result<String, &'static str> {
    use super::plan::Backend;
    if validated.plan().association.as_ref().map(|a| a.backend) != Some(Backend::RestrictedC)
        || source_site == destination_site
        || write_site == vacancy_site
    {
        return Err("invalid assignment sites");
    }
    let p = assignment_pair_selection(validated)?;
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
    let owner = p.owner;
    let source_subject = p.source_subject;
    let destination_subject = p.destination_subject;
    let mut out = format!("if (n1_root_activation == UINT32_C(0) || n1_root_activation == UINT32_MAX || n1_carrier->slots[{source}].state != UINT16_C(3) || n1_carrier->slots[{source}].role != UINT16_C(3) || n1_carrier->slots[{source}].kind != UINT16_C(2) || n1_carrier->slots[{source}].mask != UINT16_C(0) || n1_carrier->slots[{source}].nominal != UINT32_C(0) || n1_carrier->slots[{source}].owner != UINT32_C({owner}) || n1_carrier->slots[{source}].subject != UINT32_C({source_subject}) || n1_carrier->slots[{source}].activation != n1_root_activation || n1_slot{source_site}_generation == UINT32_C(0) || n1_carrier->slots[{source}].generation != n1_slot{source_site}_generation || n1_carrier->slots[{source}].payload1 != UINT64_C(0) || n1_carrier->slots[{source}].reserved != UINT32_C(0) || n1_carrier->slots[{destination}].state != UINT16_C(3) || n1_carrier->slots[{destination}].role != UINT16_C(2) || n1_carrier->slots[{destination}].kind != UINT16_C(3) || n1_carrier->slots[{destination}].mask != UINT16_C(3) || n1_carrier->slots[{destination}].nominal != UINT32_C(2147483648) || n1_carrier->slots[{destination}].owner != UINT32_C({owner}) || n1_carrier->slots[{destination}].subject != UINT32_C({destination_subject}) || n1_carrier->slots[{destination}].activation != n1_root_activation || n1_slot{destination_site}_generation == UINT32_C(0) || n1_carrier->slots[{destination}].generation != n1_slot{destination_site}_generation || n1_carrier->slots[{destination}].reserved != UINT32_C(0)) goto n1_internal_invalid;\n");
    out.push_str(&format!("uint64_t n1_assign{write_site}_bits = n1_carrier->slots[{source}].payload0;\n\
        int64_t n1_assign{write_site}_value = n1_assign{write_site}_bits <= (uint64_t)INT64_MAX ? (int64_t)n1_assign{write_site}_bits : -INT64_C(1) - (int64_t)(UINT64_MAX - n1_assign{write_site}_bits);\n\
        if (n1_assign{write_site}_value < {min} || n1_assign{write_site}_value > {max}) goto n1_internal_invalid;\n\
        n1_carrier->slots[{destination}].payload{field} = n1_carrier->slots[{source}].payload0;\n\
        uint32_t n1_ev{write_site}_activation = n1_carrier->slots[{destination}].activation;\n\
        uint32_t n1_ev{write_site}_subject = UINT32_C({subject});\n\
        uint64_t n1_ev{write_site}_payload0 = n1_carrier->slots[{destination}].payload0;\n\
        uint64_t n1_ev{write_site}_payload1 = n1_carrier->slots[{destination}].payload1;\n",
        field=p.field, subject=u32::from(destination) | (3u32 << 16), min=literal(range.min), max=literal(range.max)));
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

/// Compile-time selection only. This does not dispatch native work or validate
/// the complete plan. The caller must already hold the independently validated
/// plan and must emit direct operations against the selected carrier rows.
pub(super) struct Fa6FieldPair {
    pub(super) builder: u16,
    pub(super) child: u16,
    pub(super) child_operation: usize,
    pub(super) owner: u32,
    pub(super) nominal: u32,
    pub(super) field: u16,
    pub(super) before: u16,
    pub(super) after: u16,
    pub(super) partial_index: usize,
    pub(super) vacancy_index: usize,
}

pub(super) fn fa6_field_pair_selection(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    ordinal: usize,
) -> Result<Fa6FieldPair, &'static str> {
    use super::plan::{
        ActivationSource, EventCondition, EventKind, EventOperand, ExitTarget, GenerationRule,
        Responsibility, SlotAction, SlotRole, SlotValueKind,
    };
    use crate::hir::{ExprKind, ExprType};
    let plan = validated.plan();
    if ordinal > 1 {
        return Err("unsupported constructor ordinal");
    }
    let shape = super::plan::trap_structure(plan).map_err(|_| "invalid trap structure")?;
    let op = plan
        .operations
        .get(shape.seed_record)
        .ok_or("missing constructor")?;
    let expression = op
        .expression
        .as_ref()
        .ok_or("missing constructor expression")?;
    let ExprKind::RecordConstruct { record, fields } = &expression.kind else {
        return Err("not a record constructor");
    };
    if record.0 != 0
        || expression.ty != ExprType::Record(*record)
        || fields.len() != 2
        || op.children.len() != 2
        || fields[0].field.0 != 1
        || fields[1].field.0 != 0
    {
        return Err("unsupported constructor fields");
    }
    let child_operation = op.children[ordinal];
    let child_op = plan
        .operations
        .get(child_operation)
        .ok_or("missing field operation")?;
    if child_op.expression.as_ref() != Some(&fields[ordinal].value)
        || child_op.function != op.function
    {
        return Err("field operation mismatch");
    }
    let relationship = super::plan::operand_relationship(plan, shape.seed_record, ordinal)
        .map_err(|_| "missing field relationship")?;
    if !super::plan::relationship_matches(plan, relationship)
        || usize::try_from(relationship.operation).ok() != Some(child_operation)
        || relationship.operand_ordinal != u16::try_from(ordinal).map_err(|_| "ordinal overflow")?
        || relationship.parent_operand_arity != 2
    {
        return Err("field relationship mismatch");
    }
    let ExprType::Range(range) = fields[ordinal].value.ty else {
        return Err("field is not a range");
    };
    let expected_nominal = if ordinal == 0 { 1u32 } else { 0u32 };
    if u32::try_from(range.0).ok() != Some(expected_nominal) {
        return Err("field range mismatch");
    }
    let facts = op.facts.as_ref().ok_or("missing constructor facts")?;
    let child_facts = child_op.facts.as_ref().ok_or("missing child facts")?;
    if facts.responsibility != Responsibility::Generated
        || facts.slots.len() != 1
        || child_facts.responsibility != Responsibility::Generated
        || child_facts.slots.len() != 1
        || facts.template.len() != 16
    {
        return Err("incomplete constructor plan");
    }
    let builder = &facts.slots[0];
    let child = &child_facts.slots[0];
    let operation =
        u32::try_from(shape.seed_record).map_err(|_| "constructor identity overflow")?;
    let child_id = u32::try_from(child_operation).map_err(|_| "child identity overflow")?;
    if builder.operation != shape.seed_record
        || builder.owner_function != op.function
        || builder.subject != operation
        || builder.role != SlotRole::RecordBuild
        || builder.value_kind != SlotValueKind::State
        || builder.nominal_type != 0x8000_0000
        || builder.activation != ActivationSource::Current
        || builder.generation != GenerationRule::FirstForSemanticIdentity
        || child.operation != child_operation
        || child.owner_function != op.function
        || child.subject != child_id
        || child.role != SlotRole::Expression
        || child.value_kind != SlotValueKind::Range
        || child.nominal_type != expected_nominal
        || child.activation != ActivationSource::Current
        || child.generation != GenerationRule::FirstForSemanticIdentity
        || child.color >= 16
        || builder.color >= 16
        || builder.color == child.color
    {
        return Err("field slot mismatch");
    }
    let (field, before, after, partial_index) = if ordinal == 0 {
        (1u16, 0u16, 2u16, 9usize)
    } else {
        (0u16, 2u16, 3u16, 11usize)
    };
    let vacancy_index = partial_index + 1;
    let partial = &facts.template[partial_index];
    let vacancy = &facts.template[vacancy_index];
    if partial.kind != EventKind::SlotWrite
        || partial.condition != EventCondition::OnSuccess
        || partial.slot_action != Some(SlotAction::Partial)
        || partial.source_slot != Some(child.color)
        || partial.destination_slot != Some(builder.color)
        || partial.transfer.is_some()
        || partial.cut.is_some()
        || partial.child.is_some()
        || partial.suspension_reason.is_some()
        || partial.completion.is_some()
        || partial.growth_component.is_some()
        || partial.success_target != ExitTarget::Continue(vacancy_index)
        || partial.failure_target != ExitTarget::Continue(vacancy_index)
        || partial.mask_before != before
        || partial.mask_after != after
        || partial.detail != u32::from(field)
        || partial.subject != EventOperand::Constant(u64::from(builder.color) | (2u64 << 16))
        || partial.activation != EventOperand::ActivationId
        || partial.payload0
            != (if ordinal == 0 {
                EventOperand::Constant(0)
            } else {
                EventOperand::ValueBits {
                    slot: child.color,
                    half: 0,
                }
            })
        || partial.payload1
            != (if ordinal == 0 {
                EventOperand::ValueBits {
                    slot: child.color,
                    half: 0,
                }
            } else {
                EventOperand::ValueBits {
                    slot: builder.color,
                    half: 1,
                }
            })
        || vacancy.kind != EventKind::SlotWrite
        || vacancy.condition != EventCondition::OnSuccess
        || vacancy.slot_action != Some(SlotAction::Vacate)
        || vacancy.source_slot != Some(child.color)
        || vacancy.destination_slot.is_some()
        || vacancy.transfer.is_some()
        || vacancy.cut.is_some()
        || vacancy.child.is_some()
        || vacancy.suspension_reason.is_some()
        || vacancy.completion.is_some()
        || vacancy.growth_component.is_some()
        || vacancy.success_target != ExitTarget::Continue(vacancy_index + 1)
        || vacancy.failure_target != ExitTarget::Continue(vacancy_index + 1)
        || vacancy.mask_before != 0
        || vacancy.mask_after != 0
        || vacancy.detail != 0
        || vacancy.activation != EventOperand::ActivationId
        || vacancy.subject != EventOperand::Constant(u64::from(child.color) | (4u64 << 16))
        || vacancy.payload0 != EventOperand::Constant(0)
        || vacancy.payload1 != EventOperand::Constant(0)
    {
        return Err("invalid constructor pair template");
    }
    Ok(Fa6FieldPair {
        builder: builder.color,
        child: child.color,
        child_operation,
        owner: u32::try_from(op.function.0).map_err(|_| "owner overflow")?,
        nominal: expected_nominal,
        field,
        before,
        after,
        partial_index,
        vacancy_index,
    })
}

/// Generate one FA6 Copy/PARTIAL/VACATE pair directly against carrier state.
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
    if validated.plan().association.as_ref().map(|a| a.backend) != Some(Backend::RestrictedC)
        || partial_site == vacancy_site
    {
        return Err("invalid FA6 backend or event sites");
    }
    let shape =
        super::plan::trap_structure(validated.plan()).map_err(|_| "invalid trap structure")?;
    let p = fa6_field_pair_selection(validated, ordinal)?;
    let builder = p.builder;
    let child = p.child;
    let owner = p.owner;
    let nominal = p.nominal;
    let builder_subject =
        u32::try_from(shape.seed_record).map_err(|_| "constructor identity overflow")?;
    let child_subject = u32::try_from(p.child_operation).map_err(|_| "child identity overflow")?;
    let state = if p.before == 0 { 1 } else { 2 };
    let mut out = format!("if (n1_carrier->slots[{child}].state != UINT16_C(3) || n1_carrier->slots[{child}].role != UINT16_C(3) || n1_carrier->slots[{child}].kind != UINT16_C(2) || n1_carrier->slots[{child}].mask != UINT16_C(0) || n1_carrier->slots[{child}].nominal != UINT32_C({nominal}) || n1_carrier->slots[{child}].owner != UINT32_C({owner}) || n1_carrier->slots[{child}].subject != UINT32_C({child_subject}) || n1_carrier->slots[{child}].activation != n1_callee_activation || n1_slot{child_site}_generation == UINT32_C(0) || n1_carrier->slots[{child}].generation != n1_slot{child_site}_generation || n1_carrier->slots[{child}].payload1 != UINT64_C(0) || n1_carrier->slots[{child}].reserved != UINT32_C(0) || n1_carrier->slots[{builder}].reserved != UINT32_C(0) || n1_carrier->slots[{builder}].state != UINT16_C({state}) || n1_carrier->slots[{builder}].role != UINT16_C(4) || n1_carrier->slots[{builder}].kind != UINT16_C(3) || n1_carrier->slots[{builder}].nominal != UINT32_C(2147483648) || n1_carrier->slots[{builder}].owner != UINT32_C({owner}) || n1_carrier->slots[{builder}].subject != UINT32_C({builder_subject}) || n1_carrier->slots[{builder}].activation != n1_callee_activation || n1_slot{builder_site}_generation == UINT32_C(0) || n1_carrier->slots[{builder}].generation != n1_slot{builder_site}_generation || n1_carrier->slots[{builder}].mask != UINT16_C({before}) || n1_carrier->slots[{builder}].payload0 != UINT64_C(0){prior}) goto n1_internal_invalid;\n",
        before=p.before, prior=if ordinal==0 { format!(" || n1_carrier->slots[{builder}].payload1 != UINT64_C(0)") } else { String::new() });
    out.push_str(&format!(
        "n1_carrier->slots[{builder}].payload{field} = n1_carrier->slots[{child}].payload0;\n\
        n1_carrier->slots[{builder}].mask = UINT16_C({after});\n\
        n1_carrier->slots[{builder}].state = UINT16_C(2);\n\
        uint32_t n1_ev{partial_site}_activation = n1_carrier->slots[{builder}].activation;\n\
        uint32_t n1_ev{partial_site}_subject = UINT32_C({subject});\n\
        uint64_t n1_ev{partial_site}_payload0 = n1_carrier->slots[{builder}].payload0;\n\
        uint64_t n1_ev{partial_site}_payload1 = n1_carrier->slots[{builder}].payload1;\n",
        field = p.field,
        after = p.after,
        subject = u32::from(builder) | (2u32 << 16)
    ));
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

/// Publish the generated literal into its actual reserved slot and emit the
/// corresponding AVAILABLE observation only after that write.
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

/// Publish an in-range arithmetic result, then observe its actual slot value.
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

/// Commit the actual Bool result and then emit its AVAILABLE row event.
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

/// Retain the actual full-width trap operand and then observe its actual row.
/// The RANGE_TRAP record and terminal chain are distinct later events.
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

/// Report the actual retained wide trap slot; no peer or predicted result may
/// supply its bits. The caller must have committed that slot and header first.
pub(super) fn range_trap_event_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    ordinal: usize,
    slot_index: usize,
    template_index: usize,
    site: u32,
) -> Result<String, &'static str> {
    use super::plan::{Backend, EventKind, EventOperand, SlotRole, SlotValueKind};
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(Backend::RestrictedC) {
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
    let mut out = format!(
        "uint32_t n1_ev{site}_activation = n1_carrier->slots[{color}].activation;\n\
                           uint32_t n1_ev{site}_subject = UINT32_C({color});\n\
                           uint64_t n1_ev{site}_payload0 = n1_carrier->slots[{color}].payload0;\n\
                           uint64_t n1_ev{site}_payload1 = n1_carrier->slots[{color}].payload1;\n"
    );
    out.push_str(&planned_event_fragment(
        validated,
        ordinal,
        template_index,
        site,
    )?);
    Ok(out)
}

/// Observe the actual terminal primary, consumed fuel, and storage high-water
/// after generated terminal state has been committed. Evidence sealing follows
/// this append and is deliberately separate from semantic execution.
pub(super) fn terminal_event_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    ordinal: usize,
    template_index: usize,
    site: u32,
) -> Result<String, &'static str> {
    use super::plan::{Backend, EventKind};
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(Backend::RestrictedC) {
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
    let mut out = format!(
        "uint32_t n1_ev{site}_subject = n1_carrier->header.primary;\n\
                           uint64_t n1_ev{site}_payload0 = n1_carrier->header.fuel_used;\n\
                           uint64_t n1_ev{site}_payload1 = n1_carrier->header.storage_high;\n"
    );
    out.push_str(&planned_event_fragment(
        validated,
        ordinal,
        template_index,
        site,
    )?);
    Ok(out)
}

/// Observe an actual short-circuit decision. The skipped operation is the
/// And's direct RHS, and the result comes from the previously read carrier
/// Bool, never from an expected trace. Emit only on the false branch.
pub(super) fn short_circuit_event_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    ordinal: usize,
    template_index: usize,
    site: u32,
) -> Result<String, &'static str> {
    use super::plan::{Backend, EventKind, EventOperand};
    use crate::{ast::BinaryOp, hir::ExprKind};
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(Backend::RestrictedC) {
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
    let mut out = format!("_Static_assert(_Generic(n1_and{ordinal}_condition, uint8_t: 1, default: 0), \"N1 And condition width\");\n\
                           uint32_t n1_ev{site}_subject = UINT32_C({skipped});\n\
                           uint64_t n1_ev{site}_payload0 = (uint64_t)n1_and{ordinal}_condition;\n\
                           uint64_t n1_ev{site}_payload1 = UINT64_C({continuation});\n");
    out.push_str(&planned_event_fragment(
        validated,
        ordinal,
        template_index,
        site,
    )?);
    Ok(out)
}

/// Emit the actual activation-parent relationship and the sealed callee,
/// call-site, continuation, argument-count, and result-slot constants.
pub(super) fn activation_enter_event_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    operation: usize,
    incoming: super::plan::ReachRelationship,
    template_index: usize,
    site: u32,
) -> Result<String, &'static str> {
    if validated.plan().association.as_ref().map(|a| a.backend)
        != Some(super::plan::Backend::RestrictedC)
    {
        return Err("wrong backend association");
    }
    let (payload0, payload1) =
        super::short::activation_enter_constants(validated, operation, incoming, template_index)?;
    let mut out = format!("_Static_assert(_Generic(n1_enter{site}_parent, uint32_t: 1, default: 0), \"N1 parent activation width\");\n\
                           _Static_assert(_Generic(n1_enter{site}_child, uint32_t: 1, default: 0), \"N1 child activation width\");\n\
                           uint32_t n1_ev{site}_activation = n1_enter{site}_parent;\n\
                           uint32_t n1_ev{site}_subject = n1_enter{site}_child;\n\
                           uint64_t n1_ev{site}_payload0 = UINT64_C({payload0});\n\
                           uint64_t n1_ev{site}_payload1 = UINT64_C({payload1});\n");
    out.push_str(&planned_event_fragment(
        validated,
        operation,
        template_index,
        site,
    )?);
    Ok(out)
}

/// Emit one disposition-specific leave from the actual generated activation
/// pair. The sealed template supplies the exact operation/result payloads;
/// replay must independently prove the active ancestry and leave order.
pub(super) fn activation_leave_event_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    operation: usize,
    template_index: usize,
    site: u32,
) -> Result<String, &'static str> {
    use super::plan::{Backend, EventKind, EventOperand};
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(Backend::RestrictedC) {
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
    let mut out = format!("_Static_assert(_Generic(n1_leave{site}_parent, uint32_t: 1, default: 0), \"N1 leave parent width\");\n\
                           _Static_assert(_Generic(n1_leave{site}_child, uint32_t: 1, default: 0), \"N1 leave child width\");\n\
                           uint32_t n1_ev{site}_activation = n1_leave{site}_parent;\n\
                           uint32_t n1_ev{site}_subject = n1_leave{site}_child;\n\
                           uint64_t n1_ev{site}_payload0 = UINT64_C({payload0});\n\
                           uint64_t n1_ev{site}_payload1 = UINT64_C({payload1});\n");
    out.push_str(&planned_event_fragment(
        validated,
        operation,
        template_index,
        site,
    )?);
    Ok(out)
}

/// Observe the actual root-delivery or nested call-result row after successful
/// transfer and activation leave; no result is reconstructed from a ledger.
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
    if plan.association.as_ref().map(|a| a.backend) != Some(Backend::RestrictedC) {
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
    let mut out = format!(
        "uint32_t n1_ev{site}_activation = n1_carrier->slots[{color}].activation;\n\
                           uint32_t n1_ev{site}_subject = UINT32_C({color});\n\
                           uint64_t n1_ev{site}_payload0 = n1_carrier->slots[{color}].payload0;\n\
                           uint64_t n1_ev{site}_payload1 = n1_carrier->slots[{color}].payload1;\n"
    );
    out.push_str(&planned_event_fragment(
        validated,
        operation,
        template_index,
        site,
    )?);
    Ok(out)
}

/// Copy the actual source value into the already-reserved destination row.
/// Destination owner, subject, role, activation, generation, kind, nominal,
/// and reserved fields are never overwritten by this transfer. A Move marks
/// the source generation terminal; it does not synthesize a later vacancy.
pub(super) fn slot_transfer_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    operation: usize,
    template_index: usize,
    source_operation: usize,
    source_index: usize,
    destination_operation: usize,
    destination_index: usize,
) -> Result<String, &'static str> {
    use super::plan::{Backend, EventKind, Transfer};
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(Backend::RestrictedC) {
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
    let from = source.color;
    let to = destination.color;
    let mut out = format!(
        "n1_carrier->slots[{to}].payload0 = n1_carrier->slots[{from}].payload0;\n\
                           n1_carrier->slots[{to}].payload1 = n1_carrier->slots[{from}].payload1;\n\
                           n1_carrier->slots[{to}].mask = n1_carrier->slots[{from}].mask;\n\
                           n1_carrier->slots[{to}].state = UINT16_C(3);\n"
    );
    if moved {
        out.push_str(&format!("n1_carrier->slots[{from}].state = UINT16_C(4);\n"));
    }
    Ok(out)
}

/// Perform the selected transfer and observe the committed rows. Generation
/// and destination activation are read from the actual carrier, not supplied
/// by an expectation or reconstructed from the emitted plan.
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
    out.push_str(&format!("uint32_t n1_ev{site}_subject = UINT32_C({subject});\n\
                           uint64_t n1_ev{site}_payload0 = (uint64_t)n1_carrier->slots[{source}].generation | ((uint64_t)n1_carrier->slots[{destination}].generation << 32);\n\
                           uint64_t n1_ev{site}_payload1 = (uint64_t)n1_carrier->slots[{destination}].activation | (UINT64_C({kind}) << 32);\n"));
    out.push_str(&planned_event_fragment(
        validated,
        operation,
        template_index,
        site,
    )?);
    Ok(out)
}

/// Mark a plan-selected available row vacant. This does not apply to a moved
/// source; the separate event emitted by the caller has both payloads zero.
pub(super) fn slot_vacate_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    operation: usize,
    template_index: usize,
    source_operation: usize,
    source_index: usize,
) -> Result<String, &'static str> {
    use super::plan::{Backend, EventKind, SlotAction};
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(Backend::RestrictedC) {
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
    Ok(format!(
        "n1_carrier->slots[{color}].payload0 = UINT64_C(0);\n\
                n1_carrier->slots[{color}].payload1 = UINT64_C(0);\n\
                n1_carrier->slots[{color}].state = UINT16_C(5);\n",
        color = source.color
    ))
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
    )?;
    let plan = validated.plan();
    let source = plan
        .operations
        .get(source_operation)
        .and_then(|op| op.facts.as_ref())
        .and_then(|facts| facts.slots.get(source_index))
        .ok_or("missing vacancy slot")?;
    let color = source.color;
    let subject = u32::from(color) | (4 << 16);
    out.push_str(&format!(
        "uint32_t n1_ev{site}_activation = n1_carrier->slots[{color}].activation;\n\
                           uint32_t n1_ev{site}_subject = UINT32_C({subject});\n\
                           uint64_t n1_ev{site}_payload0 = UINT64_C(0);\n\
                           uint64_t n1_ev{site}_payload1 = UINT64_C(0);\n"
    ));
    out.push_str(&planned_event_fragment(
        validated,
        operation,
        template_index,
        site,
    )?);
    Ok(out)
}

/// Publish a range-checked arithmetic result; widened intermediates never
/// become ordinary WIDE_SIGNED slots. The caller must emit the checked branch,
/// publication cut, destination reservation and slot-write observation.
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
    if plan.association.as_ref().map(|a| a.backend) != Some(super::plan::Backend::RestrictedC) {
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
    Ok(format!(
        "n1_carrier->slots[{}].payload0 = (uint64_t)n1_v{ordinal};\n\
                n1_carrier->slots[{}].payload1 = UINT64_C(0);\n\
                n1_carrier->slots[{}].mask = UINT16_C(0);\n\
                n1_carrier->slots[{}].state = UINT16_C(3);\n",
        slot.color, slot.color, slot.color, slot.color
    ))
}

/// Commit an actual generated Boolean result into its canonical reserved
/// expression/control row. The Bool value is not recovered from a ledger.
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
    if plan.association.as_ref().map(|a| a.backend) != Some(Backend::RestrictedC) {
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
    Ok(format!(
        "_Static_assert(_Generic(n1_v{ordinal}, uint8_t: 1, default: 0), \"N1 Bool width\");\n\
                n1_carrier->slots[{color}].payload0 = (uint64_t)n1_v{ordinal};\n\
                n1_carrier->slots[{color}].payload1 = UINT64_C(0);\n\
                n1_carrier->slots[{color}].mask = UINT16_C(0);\n\
                n1_carrier->slots[{color}].state = UINT16_C(3);\n"
    ))
}

/// Retain the actual widened subtraction on its failing range-check path.
/// The enclosing generated flow owns the slot reservation, event records,
/// terminal origin, and terminal publication; this is not a complete trap.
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
    if plan.association.as_ref().map(|a| a.backend) != Some(super::plan::Backend::RestrictedC) {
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
    Ok(format!("uint64_t n1_trap_lo{ordinal} = (uint64_t)(unsigned __int128)n1_w{ordinal};\n\
                uint64_t n1_trap_hi{ordinal} = (uint64_t)((unsigned __int128)n1_w{ordinal} >> 64);\n\
                n1_carrier->slots[{}].payload0 = n1_trap_lo{ordinal};\n\
                n1_carrier->slots[{}].payload1 = n1_trap_hi{ordinal};\n\
                n1_carrier->slots[{}].mask = UINT16_C(0);\n\
                n1_carrier->slots[{}].state = UINT16_C(3);\n\
                n1_carrier->header.trap_low = n1_trap_lo{ordinal};\n\
                n1_carrier->header.trap_high = n1_trap_hi{ordinal};\n",
        slot.color, slot.color, slot.color, slot.color))
}

/// Bind the straight-line `wide_trap` computations to approved operation
/// identities. These pieces deliberately do not form an entry: each requires
/// its exact plan-derived transitions and cuts to be emitted around it.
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

/// Bind both short-circuit edges to original-plan operations. The RHS and
/// callee pieces exist for the required deliberate-RHS control, but a normal
/// false left operand must branch around them without producing their events.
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

/// Begin the fixed `short` C root after exact closure selection. This prefix
/// is intentionally incomplete and cannot be an emitted product: the caller
/// must still append the validated direct CFG, every cut/slot/event path,
/// stop suffix, internal callee definition and final closing brace.
fn root_entry_prefix<'p, 'a>(
    validated: &super::plan::ValidatedPlan<'p, 'a>,
    product: &super::plan::PlannedProduct<'p, 'a>,
    symbol: &str,
    callee: usize,
    second_callee: Option<usize>,
) -> Result<String, &'static str> {
    let mut out = String::from(ABI_DECLARATIONS);
    out.push_str(&format!(
        "\nstatic void n1_f{callee}(N1CarrierV1 *n1_carrier, N1CallState *n1_state);\n"
    ));
    if let Some(second) = second_callee {
        if second == callee {
            return Err("duplicate direct callee");
        }
        out.push_str(&format!(
            "static void n1_f{second}(N1CarrierV1 *n1_carrier, N1CallState *n1_state);\n"
        ));
    }
    out.push_str(&format!("void {symbol}(N1CarrierV1 *n1_carrier) {{\n"));
    out.push_str(&input_admission_fragment(validated)?);
    out.push_str(&association_admission_fragment(validated, product)?);
    out.push_str(&running_header_fragment(validated)?);
    Ok(out)
}

pub(super) fn short_entry_prefix<'p, 'a>(
    validated: &super::plan::ValidatedPlan<'p, 'a>,
    product: &super::plan::PlannedProduct<'p, 'a>,
) -> Result<String, &'static str> {
    let sites = super::short::select(validated)?;
    product
        .require_entry(validated, super::plan::ProductEntry::Normal)
        .map_err(|_| "wrong product entry")?;
    root_entry_prefix(
        validated,
        product,
        "b38_n1_c_short",
        validated.plan().operations[sites.step_entry].function.0,
        None,
    )
}

pub(super) fn wide_entry_prefix<'p, 'a>(
    validated: &super::plan::ValidatedPlan<'p, 'a>,
    product: &super::plan::PlannedProduct<'p, 'a>,
) -> Result<String, &'static str> {
    let sites = super::wide::select(validated)?;
    product
        .require_entry(validated, super::plan::ProductEntry::Normal)
        .map_err(|_| "wrong product entry")?;
    root_entry_prefix(
        validated,
        product,
        "b38_n1_c_wide_trap",
        validated.plan().operations[sites.seed_entry].function.0,
        None,
    )
}

/// Source-only prefixes for the three-function closures. Neither inventory
/// supplies an independently validated operation/event plan or an entry
/// authority; the private seal and product checks still precede emission.
pub(super) fn trap_entry_prefix<'p, 'a>(
    validated: &super::plan::ValidatedPlan<'p, 'a>,
    product: &super::plan::PlannedProduct<'p, 'a>,
) -> Result<String, &'static str> {
    product
        .require_entry(validated, super::plan::ProductEntry::Normal)
        .map_err(|_| "wrong product entry")?;
    let sites =
        super::plan::trap_structure(validated.plan()).map_err(|_| "invalid trap structure")?;
    let plan = validated.plan();
    root_entry_prefix(
        validated,
        product,
        "b38_n1_c_trap",
        plan.operations[sites.seed_entry].function.0,
        Some(plan.operations[sites.step_entry].function.0),
    )
}

pub(super) fn compute_entry_prefix<'p, 'a>(
    validated: &super::plan::ValidatedPlan<'p, 'a>,
    product: &super::plan::PlannedProduct<'p, 'a>,
) -> Result<String, &'static str> {
    product
        .require_entry(validated, super::plan::ProductEntry::Normal)
        .map_err(|_| "wrong product entry")?;
    let sites = super::compute_plan::structure(validated.plan())
        .map_err(|_| "invalid compute structure")?;
    let plan = validated.plan();
    root_entry_prefix(
        validated,
        product,
        "b38_n1_c_compute",
        plan.operations[sites.seed_entry].function.0,
        Some(plan.operations[sites.step_entry].function.0),
    )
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

/// Separate fault-control entry in the same short route object. Its explicit
/// control descriptor is distinct from the normal entry; P1 must bind both
/// entries to their actual common source/object and exact linked executable.
pub(super) fn short_rhs_control_entry_prefix<'p, 'a>(
    validated: &super::plan::ValidatedPlan<'p, 'a>,
    product: &super::plan::PlannedProduct<'p, 'a>,
) -> Result<String, &'static str> {
    let _ = super::short::select(validated)?;
    product
        .require_entry(validated, super::plan::ProductEntry::ShortRhsControl)
        .map_err(|_| "wrong control entry")?;
    let mut out = String::from("\nvoid b38_n1_c_short_rhs_control(N1CarrierV1 *n1_carrier) {\n");
    out.push_str(&input_admission_fragment(validated)?);
    out.push_str(&association_admission_fragment(validated, product)?);
    out.push_str(&running_header_fragment(validated)?);
    Ok(out)
}

/// Compose the initial direct root-entry path through the first Drive push.
/// Values and growth below come from generated counters, not the expected
/// ledger. The returned fragment is not a complete function: the caller must
/// append the real body, every stop label/suffix, callee and terminal paths.
fn root_initial_flow_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    root_entry: usize,
) -> Result<String, &'static str> {
    use super::plan::{CutKind, EventKind, EventOperand};
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(super::plan::Backend::RestrictedC) {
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
    let mut out = String::from("uint32_t n1_next_work = UINT32_C(0);\n\
        if (n1_next_work >= UINT32_MAX - UINT32_C(1)) goto n1_internal_invalid;\nuint32_t n1_root_work = ++n1_next_work;\n\
        uint32_t n1_next_activation = UINT32_C(0);\n\
        uint32_t n1_root_activation = UINT32_C(0);\n\
        uint32_t n1_call_depth = UINT32_C(0), n1_expression_depth = UINT32_C(0);\n\
        uint64_t n1_logical_storage = UINT64_C(0);\n\
        uint64_t n1_frame_len = UINT64_C(0), n1_frame_cap = UINT64_C(0);\n\
        uint64_t n1_task_len = UINT64_C(0), n1_task_cap = UINT64_C(0);\n\
        uint64_t n1_value_len = UINT64_C(0), n1_value_cap = UINT64_C(0);\n\
        N1CallState n1_call_state;\nN1CallState *const n1_state = &n1_call_state;\n\
        uint32_t n1_ev100_activation = UINT32_C(0);\n");
    out.push_str(&fuel_cut_event_fragment(validated, root_entry, 0, 100)?);
    out.push_str(
        "uint32_t n1_ev101_activation = UINT32_C(0);\nuint32_t n1_ev101_subject = n1_root_work;\n",
    );
    out.push_str(&reached_event_fragment(validated, root_relation, 1, 101)?);
    out.push_str(&fuel_commit_fragment(validated, 100)?);
    out.push_str("uint32_t n1_depth102_current = n1_call_depth;\nuint32_t n1_ev102_activation = UINT32_C(0);\n");
    out.push_str(&depth_cut_fragment(validated, root_entry, 2, 102)?);
    out.push_str("n1_call_depth = (uint32_t)n1_cut102_after;\n\
                  uint64_t n1_storage103_current = n1_logical_storage;\n\
                  uint64_t n1_storage103_growth = n1_frame_len == n1_frame_cap ? UINT64_C(88) : UINT64_C(0);\n\
                  uint32_t n1_ev103_activation = UINT32_C(0);\n");
    out.push_str(&storage_cut_fragment(validated, root_entry, 3, 103)?);
    out.push_str("n1_logical_storage = n1_cut103_after;\nif (n1_storage103_growth != UINT64_C(0)) ++n1_frame_cap;\n\
                  ++n1_frame_len;\nif (n1_next_activation >= UINT32_MAX - UINT32_C(1)) goto n1_internal_invalid;\nn1_root_activation = ++n1_next_activation;\n\
                  uint32_t n1_enter104_parent = UINT32_C(0);\nuint32_t n1_enter104_child = n1_root_activation;\n");
    out.push_str(&activation_enter_event_fragment(
        validated,
        root_entry,
        root_relation,
        4,
        104,
    )?);
    out.push_str(
        "if (n1_task_len != n1_task_cap) goto n1_internal_invalid;\n\
                  uint64_t n1_storage105_current = n1_logical_storage;\n\
                  uint64_t n1_storage105_growth = UINT64_C(136);\n\
                  uint32_t n1_ev105_activation = n1_root_activation;\n",
    );
    out.push_str(&storage_cut_fragment(validated, root_entry, 5, 105)?);
    out.push_str(
        "n1_logical_storage = n1_cut105_after;\n++n1_task_cap;\n++n1_task_len;\n--n1_task_len;\n",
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

/// Compose the root Return's selected-work, two task pushes, and suspension
/// of its actual And operand. This continues the initial-flow locals and is
/// not a complete function; failure suffixes and operand flow remain required.
fn root_return_start_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    root_entry: usize,
    root_return: usize,
    child: usize,
) -> Result<String, &'static str> {
    use super::plan::{CutKind, EventKind, EventOperand};
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(super::plan::Backend::RestrictedC) {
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
    let mut out = String::from("if (n1_next_work >= UINT32_MAX - UINT32_C(1)) goto n1_internal_invalid;\nuint32_t n1_return_work = ++n1_next_work;\n\
        uint32_t n1_ev110_activation = n1_root_activation;\n");
    out.push_str(&fuel_cut_event_fragment(validated, root_return, 0, 110)?);
    out.push_str(
        "uint32_t n1_ev111_activation = n1_root_activation;\n\
                  uint32_t n1_ev111_subject = n1_return_work;\n\
                  uint32_t n1_ev111_parent_work = n1_root_work;\n",
    );
    out.push_str(&reached_event_fragment(validated, incoming, 1, 111)?);
    out.push_str(&fuel_commit_fragment(validated, 110)?);
    out.push_str(
        "if (n1_task_len >= n1_task_cap) goto n1_internal_invalid;\n\
                  ++n1_task_len;\n\
                  if (n1_task_len != n1_task_cap) goto n1_internal_invalid;\n\
                  uint64_t n1_storage112_current = n1_logical_storage;\n\
                  uint64_t n1_storage112_growth = UINT64_C(136);\n\
                  uint32_t n1_ev112_activation = n1_root_activation;\n",
    );
    out.push_str(&storage_cut_fragment(validated, root_return, 2, 112)?);
    out.push_str("n1_logical_storage = n1_cut112_after;\n++n1_task_cap;\n++n1_task_len;\n--n1_task_len;\n\
                  if (n1_next_work >= UINT32_MAX - UINT32_C(1)) goto n1_internal_invalid;\nuint32_t n1_and_work = ++n1_next_work;\n\
                  uint32_t n1_ev113_activation = n1_root_activation;\n\
                  uint32_t n1_ev113_subject = n1_return_work;\n\
                  uint32_t n1_ev113_child_work = n1_and_work;\n");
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

/// Start the wide Binary and suspend it for its actual left Call. This
/// executes the two planned Task-growth cuts in their written order.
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
    let mut out = String::from("uint32_t n1_ev120_activation = n1_root_activation;\n");
    out.push_str(&fuel_cut_event_fragment(validated, sites.binary, 0, 120)?);
    out.push_str("uint32_t n1_ev121_activation = n1_root_activation;\nuint32_t n1_ev121_subject = n1_binary_work;\nuint32_t n1_ev121_parent_work = n1_return_work;\n");
    out.push_str(&reached_event_fragment(validated, incoming, 1, 121)?);
    out.push_str(&fuel_commit_fragment(validated, 120)?);
    out.push_str("uint32_t n1_depth122_current = n1_expression_depth;\nuint32_t n1_ev122_activation = n1_root_activation;\n");
    out.push_str(&depth_cut_fragment(validated, sites.binary, 2, 122)?);
    out.push_str(
        "n1_expression_depth = (uint32_t)n1_cut122_after;\n\
        if (n1_task_len >= n1_task_cap) goto n1_internal_invalid;\n++n1_task_len;\n",
    );
    for (template_index, site) in [(3, 123), (4, 124)] {
        out.push_str(&format!(
            "if (n1_task_len != n1_task_cap) goto n1_internal_invalid;\n\
            uint64_t n1_storage{site}_current = n1_logical_storage;\n\
            uint64_t n1_storage{site}_growth = UINT64_C(136);\n\
            uint32_t n1_ev{site}_activation = n1_root_activation;\n"
        ));
        out.push_str(&storage_cut_fragment(
            validated,
            sites.binary,
            template_index,
            site,
        )?);
        out.push_str(&format!(
            "n1_logical_storage = n1_cut{site}_after;\n++n1_task_cap;\n++n1_task_len;\n"
        ));
    }
    out.push_str(&format!("--n1_task_len;\nif (n1_next_work >= UINT32_MAX - UINT32_C(1)) goto n1_internal_invalid;\n\
        uint32_t n1_call{ordinal}_work = ++n1_next_work;\n\
        uint32_t n1_call{ordinal}_parent_work = n1_binary_work;\n\
        uint32_t n1_call{ordinal}_activation = n1_root_activation;\n\
        uint32_t n1_call{ordinal}_origin = UINT32_C({origin});\n\
        uint32_t n1_ev125_activation = n1_root_activation;\nuint32_t n1_ev125_subject = n1_binary_work;\n\
        uint32_t n1_ev125_child_work = n1_call{ordinal}_work;\n"));
    out.push_str(&suspend_event_fragment(validated, sites.binary, 5, 125)?);
    out.push_str(&wide_direct_call_fragment(validated)?);
    Ok(out)
}

/// Resume the wide Binary after its real callee, then evaluate its raw right
/// operand. The 951 cut branches away before slot publication/completion.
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
    let mut out = format!("uint32_t n1_ev130_activation = n1_root_activation;\nuint32_t n1_ev130_subject = n1_call{ordinal}_work;\nuint32_t n1_ev130_next_work = n1_binary_work;\n");
    out.push_str(&complete_event_fragment(
        validated,
        sites.call,
        call_relation,
        4,
        130,
    )?);
    out.push_str(&scalar_slot_load(validated, sites.call, 0)?);
    out.push_str("if (n1_expression_depth == UINT32_C(0) || n1_task_len == UINT64_C(0)) goto n1_internal_invalid;\n\
        --n1_expression_depth;\n--n1_task_len;\n\
        if (n1_next_work >= UINT32_MAX - UINT32_C(1)) goto n1_internal_invalid;\nuint32_t n1_wide_right_work = ++n1_next_work;\n\
        uint32_t n1_ev131_activation = n1_root_activation;\nuint32_t n1_ev131_subject = n1_binary_work;\n\
        uint32_t n1_ev131_child_work = n1_wide_right_work;\n");
    out.push_str(&suspend_event_fragment(validated, sites.binary, 6, 131)?);
    out.push_str("uint32_t n1_ev140_activation = n1_root_activation;\n");
    out.push_str(&fuel_cut_event_fragment(validated, sites.right, 0, 140)?);
    out.push_str("uint32_t n1_ev141_activation = n1_root_activation;\nuint32_t n1_ev141_subject = n1_wide_right_work;\nuint32_t n1_ev141_parent_work = n1_binary_work;\n");
    out.push_str(&reached_event_fragment(validated, right_relation, 1, 141)?);
    out.push_str(&fuel_commit_fragment(validated, 140)?);
    out.push_str("uint32_t n1_depth142_current = n1_expression_depth;\nuint32_t n1_ev142_activation = n1_root_activation;\n");
    out.push_str(&depth_cut_fragment(validated, sites.right, 2, 142)?);
    out.push_str("n1_expression_depth = (uint32_t)n1_cut142_after;\nuint64_t n1_storage143_current = n1_logical_storage;\n\
        uint64_t n1_storage143_growth = n1_value_len == n1_value_cap ? UINT64_C(48) : UINT64_C(0);\n\
        uint32_t n1_ev143_activation = n1_root_activation;\n");
    out.push_str(&storage_cut_fragment(validated, sites.right, 3, 143)?);
    out.push_str("n1_logical_storage = n1_cut143_after;\nif (n1_storage143_growth != UINT64_C(0)) ++n1_value_cap;\n++n1_value_len;\n\
        uint32_t n1_wide_right_generation = UINT32_C(0);\nuint32_t n1_slot144_generation = ++n1_wide_right_generation;\n\
        uint32_t n1_slot144_activation = n1_root_activation;\n");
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
    out.push_str("uint32_t n1_ev146_activation = n1_root_activation;\nuint32_t n1_ev146_subject = n1_wide_right_work;\nuint32_t n1_ev146_next_work = n1_binary_work;\n");
    out.push_str(&complete_event_fragment(
        validated,
        sites.right,
        right_relation,
        6,
        146,
    )?);
    out.push_str("if (n1_expression_depth == UINT32_C(0)) goto n1_internal_invalid;\n--n1_expression_depth;\n");
    Ok(out)
}

/// Resume Binary with its two actually published operands. Both signed i64
/// inputs are widened by scalar_fragment before subtraction/range checking.
pub(super) fn wide_arithmetic_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
) -> Result<String, &'static str> {
    let sites = super::wide::select(validated)?;
    let mut out = String::from(
        "if (n1_task_len == UINT64_C(0) || n1_value_len < UINT64_C(2)) goto n1_internal_invalid;\n\
        --n1_task_len;\nn1_value_len -= UINT64_C(2);\n",
    );
    out.push_str(&scalar_fragment(validated, sites.binary)?);
    Ok(out)
}

/// Publish only the dynamically in-range result and resume its parent.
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
    out.push_str("uint64_t n1_storage172_current = n1_logical_storage;\n\
        uint64_t n1_storage172_growth = n1_value_len == n1_value_cap ? UINT64_C(48) : UINT64_C(0);\n\
        uint32_t n1_ev172_activation = n1_root_activation;\n");
    out.push_str(&storage_cut_fragment(validated, sites.binary, 16, 172)?);
    out.push_str("n1_logical_storage = n1_cut172_after;\nif (n1_storage172_growth != UINT64_C(0)) ++n1_value_cap;\n++n1_value_len;\n\
        uint32_t n1_wide_result_generation = UINT32_C(0);\nuint32_t n1_slot173_generation = ++n1_wide_result_generation;\n\
        uint32_t n1_slot173_activation = n1_root_activation;\n");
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
    out.push_str("uint32_t n1_ev175_activation = n1_root_activation;\nuint32_t n1_ev175_subject = n1_binary_work;\nuint32_t n1_ev175_next_work = n1_return_work;\n");
    out.push_str(&complete_event_fragment(
        validated,
        sites.binary,
        relation,
        19,
        175,
    )?);
    out.push_str("if (n1_expression_depth == UINT32_C(0)) goto n1_internal_invalid;\n--n1_expression_depth;\n");
    Ok(out)
}

/// Seal only the actual out-of-range edge. The normal result path and every
/// semantic-limit edge remain independently required for a complete root.
pub(super) fn wide_trap_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
) -> Result<String, &'static str> {
    use super::plan::{EventKind, GenerationRule, SlotRole};
    let sites = super::wide::select(validated)?;
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(super::plan::Backend::RestrictedC) {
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
    let mut out = format!("n1_trap{}: {{\n\
        uint32_t n1_trap_generation = UINT32_C(0);\nuint32_t n1_slot160_generation = ++n1_trap_generation;\n\
        uint32_t n1_slot160_activation = n1_root_activation;\n", sites.binary);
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
    out.push_str("uint32_t n1_leave165_parent = UINT32_C(0);\nuint32_t n1_leave165_child = n1_root_activation;\n");
    out.push_str(&activation_leave_event_fragment(
        validated,
        sites.binary,
        12,
        165,
    )?);
    out.push_str(&format!("if (n1_root_activation != UINT32_C(1) || n1_frame_len != UINT64_C(1) || n1_task_len != UINT64_C(1) || n1_value_len != UINT64_C(0) || n1_call_depth != UINT32_C(1) || n1_expression_depth != UINT32_C(1)) goto n1_internal_invalid;\n\
        n1_carrier->header.terminal_function = UINT32_C({function});\n\
        n1_carrier->header.terminal_block = UINT32_C({block});\n\
        n1_carrier->header.terminal_origin = UINT32_C({origin});\n\
        n1_carrier->header.final_frames = (uint32_t)n1_frame_len;\n\
        n1_carrier->header.final_values = (uint32_t)n1_value_len;\n"));
    out.push_str(&terminal_primary_fragment(validated, 3)?);
    out.push_str("uint32_t n1_ev166_activation = n1_root_activation;\n");
    out.push_str(&terminal_event_fragment(validated, sites.binary, 13, 166)?);
    out.push_str(&evidence_seal_fragment(validated)?);
    out.push_str("}\n");
    Ok(out)
}

/// Enter the And operation and schedule its written-order left operand.
/// This follows the direct Return fragment; no RHS is entered here.
pub(super) fn short_and_start_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
) -> Result<String, &'static str> {
    use super::plan::{CutKind, EventKind, EventOperand};
    let sites = super::short::select(validated)?;
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(super::plan::Backend::RestrictedC) {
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
    let mut out = String::from("uint32_t n1_ev120_activation = n1_root_activation;\n");
    out.push_str(&fuel_cut_event_fragment(validated, sites.and, 0, 120)?);
    out.push_str("uint32_t n1_ev121_activation = n1_root_activation;\nuint32_t n1_ev121_subject = n1_and_work;\n\
                  uint32_t n1_ev121_parent_work = n1_return_work;\n");
    out.push_str(&reached_event_fragment(validated, incoming, 1, 121)?);
    out.push_str(&fuel_commit_fragment(validated, 120)?);
    out.push_str("uint32_t n1_depth122_current = n1_expression_depth;\nuint32_t n1_ev122_activation = n1_root_activation;\n");
    out.push_str(&depth_cut_fragment(validated, sites.and, 2, 122)?);
    out.push_str(
        "n1_expression_depth = (uint32_t)n1_cut122_after;\n\
                  if (n1_task_len >= n1_task_cap) goto n1_internal_invalid;\n++n1_task_len;\n\
                  if (n1_task_len != n1_task_cap) goto n1_internal_invalid;\n\
                  uint64_t n1_storage123_current = n1_logical_storage;\n\
                  uint64_t n1_storage123_growth = UINT64_C(136);\n\
                  uint32_t n1_ev123_activation = n1_root_activation;\n",
    );
    out.push_str(&storage_cut_fragment(validated, sites.and, 3, 123)?);
    out.push_str("n1_logical_storage = n1_cut123_after;\n++n1_task_cap;\n++n1_task_len;\n--n1_task_len;\n\
                  if (n1_next_work >= UINT32_MAX - UINT32_C(1)) goto n1_internal_invalid;\nuint32_t n1_lhs_work = ++n1_next_work;\nuint32_t n1_ev124_activation = n1_root_activation;\n\
                  uint32_t n1_ev124_subject = n1_and_work;\nuint32_t n1_ev124_child_work = n1_lhs_work;\n");
    out.push_str(&suspend_event_fragment(validated, sites.and, 4, 124)?);
    Ok(out)
}

/// Publish the actual left Bool, take the direct And branch, and emit the
/// false-edge result. The RHS label and enclosing completion remain caller
/// duties. This fragment never executes the skipped RHS in the false edge.
fn short_literal_and_false_for_branch(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    branch: &str,
) -> Result<String, &'static str> {
    use super::plan::{CutKind, EventKind, EventOperand};
    let sites = super::short::select(validated)?;
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(super::plan::Backend::RestrictedC) {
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
    let mut out = String::from("uint32_t n1_ev130_activation = n1_root_activation;\n");
    out.push_str(&fuel_cut_event_fragment(
        validated,
        sites.left_false,
        0,
        130,
    )?);
    out.push_str("uint32_t n1_ev131_activation = n1_root_activation;\nuint32_t n1_ev131_subject = n1_lhs_work;\n\
                  uint32_t n1_ev131_parent_work = n1_and_work;\n");
    out.push_str(&reached_event_fragment(validated, lhs_relation, 1, 131)?);
    out.push_str(&fuel_commit_fragment(validated, 130)?);
    out.push_str("uint32_t n1_depth132_current = n1_expression_depth;\nuint32_t n1_ev132_activation = n1_root_activation;\n");
    out.push_str(&depth_cut_fragment(validated, sites.left_false, 2, 132)?);
    out.push_str("n1_expression_depth = (uint32_t)n1_cut132_after;\n\
                  uint64_t n1_storage133_current = n1_logical_storage;\n\
                  uint64_t n1_storage133_growth = n1_value_len == n1_value_cap ? UINT64_C(48) : UINT64_C(0);\n\
                  uint32_t n1_ev133_activation = n1_root_activation;\n");
    out.push_str(&storage_cut_fragment(validated, sites.left_false, 3, 133)?);
    out.push_str("n1_logical_storage = n1_cut133_after;\nif (n1_storage133_growth != UINT64_C(0)) ++n1_value_cap;\n++n1_value_len;\n\
                  uint32_t n1_lhs_generation = UINT32_C(0);\nuint32_t n1_slot134_generation = ++n1_lhs_generation;\n\
                  uint32_t n1_slot134_activation = n1_root_activation;\n");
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
    out.push_str("uint32_t n1_ev136_activation = n1_root_activation;\nuint32_t n1_ev136_subject = n1_lhs_work;\n\
                  uint32_t n1_ev136_next_work = n1_and_work;\n");
    out.push_str(&complete_event_fragment(
        validated,
        sites.left_false,
        lhs_relation,
        6,
        136,
    )?);
    out.push_str("if (n1_expression_depth == UINT32_C(0) || n1_task_len == UINT64_C(0) || n1_value_len == UINT64_C(0)) goto n1_internal_invalid;\n\
                  --n1_expression_depth;\n--n1_task_len;\n--n1_value_len;\n");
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
    out.push_str("uint32_t n1_ev138_activation = n1_root_activation;\n");
    out.push_str(&short_circuit_event_fragment(validated, sites.and, 6, 138)?);
    out.push_str(&short_result_fragment(validated, sites.and)?);
    out.push_str("uint64_t n1_storage140_current = n1_logical_storage;\n\
                  uint64_t n1_storage140_growth = n1_value_len == n1_value_cap ? UINT64_C(48) : UINT64_C(0);\n\
                  uint32_t n1_ev140_activation = n1_root_activation;\n");
    out.push_str(&storage_cut_fragment(validated, sites.and, 7, 140)?);
    out.push_str("n1_logical_storage = n1_cut140_after;\nif (n1_storage140_growth != UINT64_C(0)) ++n1_value_cap;\n++n1_value_len;\n\
                  uint32_t n1_and_generation = UINT32_C(0);\nuint32_t n1_slot141_generation = ++n1_and_generation;\n\
                  uint32_t n1_slot141_activation = n1_root_activation;\n");
    out.push_str(&slot_reserve_with_event_fragment(
        validated, sites.and, 8, sites.and, 0, 141,
    )?);
    out.push_str(&bool_result_with_event_fragment(
        validated, sites.and, 0, 9, 142,
    )?);
    out.push_str("uint32_t n1_ev143_activation = n1_root_activation;\nuint32_t n1_ev143_subject = n1_and_work;\n\
                  uint32_t n1_ev143_next_work = n1_return_work;\n");
    out.push_str(&complete_event_fragment(
        validated,
        sites.and,
        and_relation,
        10,
        143,
    )?);
    out.push_str("if (n1_expression_depth == UINT32_C(0)) goto n1_internal_invalid;\n--n1_expression_depth;\n");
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
        "if (n1_and{}_condition) goto n1_and_rhs{}; else goto n1_and_short{};",
        sites.and, sites.and, sites.and
    );
    let defect = format!(
        "if (!n1_and{}_condition) goto n1_and_rhs{}; else goto n1_and_short{};",
        sites.and, sites.and, sites.and
    );
    if branch.matches(&original).count() != 1 {
        return Err("unexpected short branch shape");
    }
    let faulty = branch.replacen(&original, &defect, 1);
    short_literal_and_false_for_branch(validated, &faulty)
}

/// Generate actual And->RHS evaluation through its direct Step call. For the
/// normal entry this is the true branch; the separately bound fault entry
/// reaches it after false, which local replay must reject as a control fault.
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
    if plan.association.as_ref().map(|a| a.backend) != Some(super::plan::Backend::RestrictedC) {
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
    let mut out = format!("n1_and_rhs{and}: {{\n");
    out.push_str(&slot_vacate_with_event_fragment(
        validated,
        sites.and,
        5,
        sites.left_false,
        0,
        178,
    )?);
    out.push_str("if (n1_task_len >= n1_task_cap) goto n1_internal_invalid;\n++n1_task_len;\n--n1_task_len;\n\
        if (n1_next_work >= UINT32_MAX - UINT32_C(1)) goto n1_internal_invalid;\nuint32_t n1_rhs_work = ++n1_next_work;\n\
        uint32_t n1_ev180_activation = n1_root_activation;\nuint32_t n1_ev180_subject = n1_and_work;\n");
    out.push_str(&format!(
        "uint64_t n1_ev180_payload0 = (uint64_t)n1_rhs_work | (UINT64_C({rhs}) << 32);\n\
        uint64_t n1_ev180_payload1 = UINT64_C({and}) | (UINT64_C(3) << 32);\n"
    ));
    out.push_str(&event_fragment(180, 3, function, block, and));
    out.push_str("uint32_t n1_ev190_activation = n1_root_activation;\n");
    out.push_str(&fuel_cut_event_fragment(validated, sites.equality, 0, 190)?);
    out.push_str("uint32_t n1_ev191_activation = n1_root_activation;\nuint32_t n1_ev191_subject = n1_rhs_work;\nuint32_t n1_ev191_parent_work = n1_and_work;\n");
    out.push_str(&reached_event_fragment(validated, eq_relation, 1, 191)?);
    out.push_str(&fuel_commit_fragment(validated, 190)?);
    out.push_str("uint32_t n1_depth192_current = n1_expression_depth;\nuint32_t n1_ev192_activation = n1_root_activation;\n");
    out.push_str(&depth_cut_fragment(validated, sites.equality, 2, 192)?);
    out.push_str("n1_expression_depth = (uint32_t)n1_cut192_after;\n\
        if (n1_task_len >= n1_task_cap) goto n1_internal_invalid;\n++n1_task_len;\n\
        if (n1_task_len >= n1_task_cap) goto n1_internal_invalid;\n++n1_task_len;\n\
        if (n1_task_len != n1_task_cap) goto n1_internal_invalid;\n\
        uint64_t n1_storage193_current = n1_logical_storage;\nuint64_t n1_storage193_growth = UINT64_C(136);\n\
        uint32_t n1_ev193_activation = n1_root_activation;\n");
    out.push_str(&storage_cut_fragment(validated, sites.equality, 3, 193)?);
    out.push_str(&format!("n1_logical_storage = n1_cut193_after;\n++n1_task_cap;\n++n1_task_len;\n--n1_task_len;\n\
        if (n1_next_work >= UINT32_MAX - UINT32_C(1)) goto n1_internal_invalid;\nuint32_t n1_call{ordinal}_work = ++n1_next_work;\n\
        uint32_t n1_call{ordinal}_parent_work = n1_rhs_work;\nuint32_t n1_call{ordinal}_activation = n1_root_activation;\n\
        uint32_t n1_call{ordinal}_origin = UINT32_C({origin});\n\
        uint32_t n1_ev194_activation = n1_root_activation;\nuint32_t n1_ev194_subject = n1_rhs_work;\n\
        uint32_t n1_ev194_child_work = n1_call{ordinal}_work;\n"));
    out.push_str(&suspend_event_fragment(validated, sites.equality, 5, 194)?);
    out.push_str("uint32_t n1_ev200_activation = n1_root_activation;\n");
    out.push_str(&fuel_cut_event_fragment(
        validated,
        sites.step_call,
        0,
        200,
    )?);
    out.push_str(&format!("uint32_t n1_ev201_activation = n1_root_activation;\nuint32_t n1_ev201_subject = n1_call{ordinal}_work;\nuint32_t n1_ev201_parent_work = n1_rhs_work;\n"));
    out.push_str(&reached_event_fragment(validated, call_relation, 1, 201)?);
    out.push_str(&fuel_commit_fragment(validated, 200)?);
    out.push_str("uint32_t n1_depth202_current = n1_expression_depth;\nuint32_t n1_ev202_activation = n1_root_activation;\n");
    out.push_str(&depth_cut_fragment(validated, sites.step_call, 2, 202)?);
    out.push_str("n1_expression_depth = (uint32_t)n1_cut202_after;\n\
        if (n1_task_len >= n1_task_cap) goto n1_internal_invalid;\n++n1_task_len;\n\
        if (n1_task_len != n1_task_cap) goto n1_internal_invalid;\n\
        uint64_t n1_storage203_current = n1_logical_storage;\nuint64_t n1_storage203_growth = UINT64_C(136);\n\
        uint32_t n1_ev203_activation = n1_root_activation;\n");
    out.push_str(&storage_cut_fragment(validated, sites.step_call, 3, 203)?);
    out.push_str(&format!("n1_logical_storage = n1_cut203_after;\n++n1_task_cap;\n++n1_task_len;\n--n1_task_len;\n\
        if (n1_next_work >= UINT32_MAX - UINT32_C(1)) goto n1_internal_invalid;\nuint32_t n1_arg_work = ++n1_next_work;\n\
        uint32_t n1_ev204_activation = n1_root_activation;\nuint32_t n1_ev204_subject = n1_call{ordinal}_work;\n\
        uint32_t n1_ev204_child_work = n1_arg_work;\n"));
    out.push_str(&suspend_event_fragment(validated, sites.step_call, 4, 204)?);
    out.push_str("uint32_t n1_ev210_activation = n1_root_activation;\n");
    out.push_str(&fuel_cut_event_fragment(
        validated,
        sites.step_argument,
        0,
        210,
    )?);
    out.push_str(&format!("uint32_t n1_ev211_activation = n1_root_activation;\nuint32_t n1_ev211_subject = n1_arg_work;\nuint32_t n1_ev211_parent_work = n1_call{ordinal}_work;\n"));
    out.push_str(&reached_event_fragment(validated, arg_relation, 1, 211)?);
    out.push_str(&fuel_commit_fragment(validated, 210)?);
    out.push_str("uint32_t n1_depth212_current = n1_expression_depth;\nuint32_t n1_ev212_activation = n1_root_activation;\n");
    out.push_str(&depth_cut_fragment(validated, sites.step_argument, 2, 212)?);
    out.push_str("n1_expression_depth = (uint32_t)n1_cut212_after;\nuint64_t n1_storage213_current = n1_logical_storage;\n\
        uint64_t n1_storage213_growth = n1_value_len == n1_value_cap ? UINT64_C(48) : UINT64_C(0);\n\
        uint32_t n1_ev213_activation = n1_root_activation;\n");
    out.push_str(&storage_cut_fragment(
        validated,
        sites.step_argument,
        3,
        213,
    )?);
    out.push_str("n1_logical_storage = n1_cut213_after;\nif (n1_storage213_growth != UINT64_C(0)) ++n1_value_cap;\n++n1_value_len;\n\
        uint32_t n1_arg_generation = UINT32_C(0);\nuint32_t n1_slot214_generation = ++n1_arg_generation;\n\
        uint32_t n1_slot214_activation = n1_root_activation;\n");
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
    out.push_str(&format!("uint32_t n1_ev216_activation = n1_root_activation;\nuint32_t n1_ev216_subject = n1_arg_work;\nuint32_t n1_ev216_next_work = n1_call{ordinal}_work;\n"));
    out.push_str(&complete_event_fragment(
        validated,
        sites.step_argument,
        arg_relation,
        6,
        216,
    )?);
    out.push_str(&format!("if (n1_expression_depth == UINT32_C(0) || n1_task_len == UINT64_C(0)) goto n1_internal_invalid;\n\
        --n1_expression_depth;\n--n1_task_len;\nif (n1_next_work >= UINT32_MAX - UINT32_C(1)) goto n1_internal_invalid;\n\
        uint32_t n1_call{ordinal}_child_work = ++n1_next_work;\n\
        uint32_t n1_ev218_activation = n1_root_activation;\nuint32_t n1_ev218_subject = n1_call{ordinal}_work;\n\
        uint32_t n1_ev218_child_work = n1_call{ordinal}_child_work;\n"));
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

/// Direct Step entry for the admitted short RHS, including the combined
/// frame/parameter reserve and actual argument-to-parameter Copy.
pub(super) fn short_step_entry_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
) -> Result<String, &'static str> {
    use super::plan::{CutKind, EventKind, EventOperand, GenerationRule};
    let sites = super::short::select(validated)?;
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(super::plan::Backend::RestrictedC) {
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
    let mut out =
        format!("static void n1_f{function}(N1CarrierV1 *n1_carrier, N1CallState *n1_state) {{\n");
    out.push_str(&direct_callee_state_prologue_fragment(validated)?);
    out.push_str("uint32_t n1_callee_activation = UINT32_C(0);\nuint32_t n1_ev320_activation = n1_parent_activation;\n");
    out.push_str(&fuel_cut_event_fragment(
        validated,
        sites.step_entry,
        0,
        320,
    )?);
    out.push_str("uint32_t n1_ev321_activation = n1_parent_activation;\nuint32_t n1_ev321_subject = n1_callee_work;\nuint32_t n1_ev321_parent_work = n1_parent_work;\n");
    out.push_str(&reached_event_fragment(validated, incoming, 1, 321)?);
    out.push_str(&fuel_commit_fragment(validated, 320)?);
    out.push_str("uint32_t n1_depth322_current = n1_call_depth;\nuint32_t n1_ev322_activation = n1_parent_activation;\n");
    out.push_str(&depth_cut_fragment(validated, sites.step_entry, 2, 322)?);
    out.push_str("n1_call_depth = (uint32_t)n1_cut322_after;\n\
        if (n1_value_len == UINT64_C(0)) goto n1_internal_invalid;\n\
        uint64_t n1_storage323_current = n1_logical_storage;\n\
        uint64_t n1_storage323_growth = (n1_frame_len == n1_frame_cap ? UINT64_C(88) : UINT64_C(0)) + UINT64_C(64);\n\
        uint32_t n1_ev323_activation = n1_parent_activation;\n");
    out.push_str(&storage_cut_fragment(validated, sites.step_entry, 3, 323)?);
    out.push_str("n1_logical_storage = n1_cut323_after;\n\
        if (n1_frame_len == n1_frame_cap) ++n1_frame_cap;\n++n1_frame_len;\n\
        if (n1_next_activation >= UINT32_MAX - UINT32_C(1)) goto n1_internal_invalid;\n\
        n1_callee_activation = ++n1_next_activation;\n\
        uint32_t n1_enter324_parent = n1_parent_activation;\nuint32_t n1_enter324_child = n1_callee_activation;\n");
    out.push_str(&activation_enter_event_fragment(
        validated,
        sites.step_entry,
        incoming,
        4,
        324,
    )?);
    out.push_str("uint32_t n1_param_generation = UINT32_C(0);\nuint32_t n1_slot325_generation = ++n1_param_generation;\n\
        uint32_t n1_slot325_activation = n1_callee_activation;\n");
    out.push_str(&slot_reserve_with_event_fragment(
        validated,
        sites.step_entry,
        5,
        sites.step_entry,
        0,
        325,
    )?);
    out.push_str("uint32_t n1_ev326_activation = n1_callee_activation;\n");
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
    out.push_str("--n1_value_len;\nif (n1_task_len >= n1_task_cap) goto n1_internal_invalid;\n++n1_task_len;\n--n1_task_len;\n");
    Ok(out)
}

/// Step's Return, Binary and two actual scalar operands through the widened
/// subtraction. The caller emits the separate normal/trap and stop blocks.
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
    let mut out = String::from("if (n1_next_work >= UINT32_MAX - UINT32_C(1)) goto n1_internal_invalid;\nuint32_t n1_step_return_work = ++n1_next_work;\n\
        uint32_t n1_ev330_activation = n1_callee_activation;\n");
    out.push_str(&fuel_cut_event_fragment(
        validated,
        sites.step_return,
        0,
        330,
    )?);
    out.push_str("uint32_t n1_ev331_activation = n1_callee_activation;\nuint32_t n1_ev331_subject = n1_step_return_work;\nuint32_t n1_ev331_parent_work = n1_callee_work;\n");
    out.push_str(&reached_event_fragment(validated, ret_relation, 1, 331)?);
    out.push_str(&fuel_commit_fragment(validated, 330)?);
    out.push_str("if (n1_task_len >= n1_task_cap) goto n1_internal_invalid;\n++n1_task_len;\n\
        if (n1_task_len >= n1_task_cap) goto n1_internal_invalid;\n++n1_task_len;\n--n1_task_len;\n\
        if (n1_next_work >= UINT32_MAX - UINT32_C(1)) goto n1_internal_invalid;\nuint32_t n1_step_binary_work = ++n1_next_work;\n\
        uint32_t n1_ev333_activation = n1_callee_activation;\nuint32_t n1_ev333_subject = n1_step_return_work;\nuint32_t n1_ev333_child_work = n1_step_binary_work;\n");
    out.push_str(&suspend_event_fragment(
        validated,
        sites.step_return,
        3,
        333,
    )?);
    out.push_str("uint32_t n1_ev340_activation = n1_callee_activation;\n");
    out.push_str(&fuel_cut_event_fragment(
        validated,
        sites.step_subtract,
        0,
        340,
    )?);
    out.push_str("uint32_t n1_ev341_activation = n1_callee_activation;\nuint32_t n1_ev341_subject = n1_step_binary_work;\nuint32_t n1_ev341_parent_work = n1_step_return_work;\n");
    out.push_str(&reached_event_fragment(validated, binary_relation, 1, 341)?);
    out.push_str(&fuel_commit_fragment(validated, 340)?);
    out.push_str("uint32_t n1_depth342_current = n1_expression_depth;\nuint32_t n1_ev342_activation = n1_callee_activation;\n");
    out.push_str(&depth_cut_fragment(validated, sites.step_subtract, 2, 342)?);
    out.push_str("n1_expression_depth = (uint32_t)n1_cut342_after;\nif (n1_task_len >= n1_task_cap) goto n1_internal_invalid;\n++n1_task_len;\n");
    for (index, site) in [(3, 343), (4, 344)] {
        out.push_str(&format!("if (n1_task_len != n1_task_cap) goto n1_internal_invalid;\n\
            uint64_t n1_storage{site}_current = n1_logical_storage;\nuint64_t n1_storage{site}_growth = UINT64_C(136);\n\
            uint32_t n1_ev{site}_activation = n1_callee_activation;\n"));
        out.push_str(&storage_cut_fragment(
            validated,
            sites.step_subtract,
            index,
            site,
        )?);
        out.push_str(&format!(
            "n1_logical_storage = n1_cut{site}_after;\n++n1_task_cap;\n++n1_task_len;\n"
        ));
    }
    out.push_str("--n1_task_len;\nif (n1_next_work >= UINT32_MAX - UINT32_C(1)) goto n1_internal_invalid;\nuint32_t n1_param_work = ++n1_next_work;\n\
        uint32_t n1_ev345_activation = n1_callee_activation;\nuint32_t n1_ev345_subject = n1_step_binary_work;\nuint32_t n1_ev345_child_work = n1_param_work;\n");
    out.push_str(&suspend_event_fragment(
        validated,
        sites.step_subtract,
        5,
        345,
    )?);
    out.push_str("uint32_t n1_ev350_activation = n1_callee_activation;\n");
    out.push_str(&fuel_cut_event_fragment(
        validated,
        sites.step_parameter,
        0,
        350,
    )?);
    out.push_str("uint32_t n1_ev351_activation = n1_callee_activation;\nuint32_t n1_ev351_subject = n1_param_work;\nuint32_t n1_ev351_parent_work = n1_step_binary_work;\n");
    out.push_str(&reached_event_fragment(validated, param_relation, 1, 351)?);
    out.push_str(&fuel_commit_fragment(validated, 350)?);
    out.push_str("uint32_t n1_depth352_current = n1_expression_depth;\nuint32_t n1_ev352_activation = n1_callee_activation;\n");
    out.push_str(&depth_cut_fragment(
        validated,
        sites.step_parameter,
        2,
        352,
    )?);
    out.push_str("n1_expression_depth = (uint32_t)n1_cut352_after;\nuint64_t n1_storage353_current = n1_logical_storage;\n\
        uint64_t n1_storage353_growth = n1_value_len == n1_value_cap ? UINT64_C(48) : UINT64_C(0);\nuint32_t n1_ev353_activation = n1_callee_activation;\n");
    out.push_str(&storage_cut_fragment(
        validated,
        sites.step_parameter,
        3,
        353,
    )?);
    out.push_str("n1_logical_storage = n1_cut353_after;\nif (n1_storage353_growth != UINT64_C(0)) ++n1_value_cap;\n++n1_value_len;\n\
        uint32_t n1_read_generation = UINT32_C(0);\nuint32_t n1_slot354_generation = ++n1_read_generation;\nuint32_t n1_slot354_activation = n1_callee_activation;\n");
    out.push_str(&slot_reserve_with_event_fragment(
        validated,
        sites.step_parameter,
        4,
        sites.step_parameter,
        0,
        354,
    )?);
    out.push_str("uint32_t n1_ev355_activation = n1_callee_activation;\n");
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
    out.push_str("uint32_t n1_ev356_activation = n1_callee_activation;\nuint32_t n1_ev356_subject = n1_param_work;\nuint32_t n1_ev356_next_work = n1_step_binary_work;\n");
    out.push_str(&complete_event_fragment(
        validated,
        sites.step_parameter,
        param_relation,
        6,
        356,
    )?);
    out.push_str("if (n1_expression_depth == UINT32_C(0) || n1_task_len == UINT64_C(0)) goto n1_internal_invalid;\n--n1_expression_depth;\n--n1_task_len;\n\
        if (n1_next_work >= UINT32_MAX - UINT32_C(1)) goto n1_internal_invalid;\nuint32_t n1_raw_work = ++n1_next_work;\n\
        uint32_t n1_ev357_activation = n1_callee_activation;\nuint32_t n1_ev357_subject = n1_step_binary_work;\nuint32_t n1_ev357_child_work = n1_raw_work;\n");
    out.push_str(&suspend_event_fragment(
        validated,
        sites.step_subtract,
        6,
        357,
    )?);
    out.push_str("uint32_t n1_ev360_activation = n1_callee_activation;\n");
    out.push_str(&fuel_cut_event_fragment(
        validated,
        sites.step_minus_three,
        0,
        360,
    )?);
    out.push_str("uint32_t n1_ev361_activation = n1_callee_activation;\nuint32_t n1_ev361_subject = n1_raw_work;\nuint32_t n1_ev361_parent_work = n1_step_binary_work;\n");
    out.push_str(&reached_event_fragment(validated, raw_relation, 1, 361)?);
    out.push_str(&fuel_commit_fragment(validated, 360)?);
    out.push_str("uint32_t n1_depth362_current = n1_expression_depth;\nuint32_t n1_ev362_activation = n1_callee_activation;\n");
    out.push_str(&depth_cut_fragment(
        validated,
        sites.step_minus_three,
        2,
        362,
    )?);
    out.push_str("n1_expression_depth = (uint32_t)n1_cut362_after;\nuint64_t n1_storage363_current = n1_logical_storage;\n\
        uint64_t n1_storage363_growth = n1_value_len == n1_value_cap ? UINT64_C(48) : UINT64_C(0);\nuint32_t n1_ev363_activation = n1_callee_activation;\n");
    out.push_str(&storage_cut_fragment(
        validated,
        sites.step_minus_three,
        3,
        363,
    )?);
    out.push_str("n1_logical_storage = n1_cut363_after;\nif (n1_storage363_growth != UINT64_C(0)) ++n1_value_cap;\n++n1_value_len;\n\
        uint32_t n1_raw_generation = UINT32_C(0);\nuint32_t n1_slot364_generation = ++n1_raw_generation;\nuint32_t n1_slot364_activation = n1_callee_activation;\n");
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
    out.push_str("uint32_t n1_ev366_activation = n1_callee_activation;\nuint32_t n1_ev366_subject = n1_raw_work;\nuint32_t n1_ev366_next_work = n1_step_binary_work;\n");
    out.push_str(&complete_event_fragment(
        validated,
        sites.step_minus_three,
        raw_relation,
        6,
        366,
    )?);
    out.push_str("if (n1_expression_depth == UINT32_C(0) || n1_task_len == UINT64_C(0) || n1_value_len < UINT64_C(2)) goto n1_internal_invalid;\n\
        --n1_expression_depth;\n--n1_task_len;\nn1_value_len -= UINT64_C(2);\n");
    out.push_str(&scalar_fragment(validated, sites.step_subtract)?);
    Ok(out)
}

/// Actual Step range-trap path: retain the wide operand, vacate the two
/// consumed expression slots, leave both live activations and seal last.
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
    let mut out = format!("n1_trap{}: {{\nuint32_t n1_step_trap_generation = UINT32_C(0);\n\
        uint32_t n1_slot370_generation = ++n1_step_trap_generation;\nuint32_t n1_slot370_activation = n1_callee_activation;\n", sites.step_subtract);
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
    out.push_str("uint32_t n1_leave375_parent = n1_parent_activation;\nuint32_t n1_leave375_child = n1_callee_activation;\n");
    out.push_str(&activation_leave_event_fragment(
        validated,
        sites.step_subtract,
        12,
        375,
    )?);
    out.push_str("uint32_t n1_leave376_parent = UINT32_C(0);\nuint32_t n1_leave376_child = n1_parent_activation;\n");
    out.push_str(&activation_leave_event_fragment(
        validated,
        sites.step_subtract,
        13,
        376,
    )?);
    out.push_str(&format!("if (n1_parent_activation != UINT32_C(1) || n1_callee_activation != UINT32_C(2) || n1_frame_len != UINT64_C(2) || n1_task_len != UINT64_C(4) || n1_value_len != UINT64_C(0) || n1_call_depth != UINT32_C(2) || n1_expression_depth != UINT32_C(1)) goto n1_internal_invalid;\n\
        n1_carrier->header.terminal_function = UINT32_C({function});\n\
        n1_carrier->header.terminal_block = UINT32_C({block});\n\
        n1_carrier->header.terminal_origin = UINT32_C({origin});\n\
        n1_carrier->header.final_frames = (uint32_t)n1_frame_len;\n\
        n1_carrier->header.final_values = (uint32_t)n1_value_len;\n"));
    out.push_str(&terminal_primary_fragment(validated, 3)?);
    out.push_str("uint32_t n1_ev377_activation = n1_callee_activation;\n");
    out.push_str(&terminal_event_fragment(
        validated,
        sites.step_subtract,
        14,
        377,
    )?);
    out.push_str(&direct_callee_return_fragment(validated, true)?);
    out.push_str("}\n");
    Ok(out)
}

/// Step's in-range Binary result and actual Return Copy to the caller. This
/// is separate from its independently emitted trap edge.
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
    out.push_str("uint64_t n1_storage382_current = n1_logical_storage;\nuint64_t n1_storage382_growth = n1_value_len == n1_value_cap ? UINT64_C(48) : UINT64_C(0);\nuint32_t n1_ev382_activation = n1_callee_activation;\n");
    out.push_str(&storage_cut_fragment(
        validated,
        sites.step_subtract,
        17,
        382,
    )?);
    out.push_str("n1_logical_storage = n1_cut382_after;\nif (n1_storage382_growth != UINT64_C(0)) ++n1_value_cap;\n++n1_value_len;\n\
        uint32_t n1_step_result_generation = UINT32_C(0);\nuint32_t n1_slot383_generation = ++n1_step_result_generation;\nuint32_t n1_slot383_activation = n1_callee_activation;\n");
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
    out.push_str("uint32_t n1_ev385_activation = n1_callee_activation;\nuint32_t n1_ev385_subject = n1_step_binary_work;\nuint32_t n1_ev385_next_work = n1_step_return_work;\n");
    out.push_str(&complete_event_fragment(
        validated,
        sites.step_subtract,
        binary_relation,
        20,
        385,
    )?);
    out.push_str("if (n1_expression_depth == UINT32_C(0) || n1_task_len == UINT64_C(0) || n1_value_len == UINT64_C(0)) goto n1_internal_invalid;\n\
        --n1_expression_depth;\n--n1_task_len;\n--n1_value_len;\n\
        uint64_t n1_storage386_current = n1_logical_storage;\nuint64_t n1_storage386_growth = n1_value_len == n1_value_cap ? UINT64_C(48) : UINT64_C(0);\nuint32_t n1_ev386_activation = n1_callee_activation;\n");
    out.push_str(&storage_cut_fragment(validated, sites.step_return, 4, 386)?);
    out.push_str("n1_logical_storage = n1_cut386_after;\nif (n1_storage386_growth != UINT64_C(0)) ++n1_value_cap;\n++n1_value_len;\n\
        uint32_t n1_call_result_generation = UINT32_C(0);\nuint32_t n1_slot387_generation = ++n1_call_result_generation;\nuint32_t n1_slot387_activation = n1_parent_activation;\n");
    out.push_str(&slot_reserve_with_event_fragment(
        validated,
        sites.step_return,
        5,
        sites.step_call,
        0,
        387,
    )?);
    out.push_str("uint32_t n1_ev388_activation = n1_callee_activation;\n");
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
    out.push_str("if (n1_frame_len == UINT64_C(0) || n1_call_depth == UINT32_C(0) || n1_logical_storage < UINT64_C(64)) goto n1_internal_invalid;\n--n1_frame_len;\n--n1_call_depth;\nn1_logical_storage -= UINT64_C(64);\n\
        uint32_t n1_leave391_parent = n1_parent_activation;\nuint32_t n1_leave391_child = n1_callee_activation;\n");
    out.push_str(&activation_leave_event_fragment(
        validated,
        sites.step_return,
        9,
        391,
    )?);
    out.push_str("uint32_t n1_ev392_activation = n1_callee_activation;\nuint32_t n1_ev392_subject = n1_step_return_work;\nuint32_t n1_ev392_next_work = n1_callee_work;\n");
    out.push_str(&complete_event_fragment(
        validated,
        sites.step_return,
        ret_relation,
        10,
        392,
    )?);
    out.push_str("uint32_t n1_ev393_activation = n1_callee_activation;\nuint32_t n1_ev393_subject = n1_callee_work;\nuint32_t n1_ev393_next_work = n1_parent_work;\n");
    out.push_str(&complete_event_fragment(
        validated,
        sites.step_entry,
        entry_relation,
        8,
        393,
    )?);
    out.push_str(&direct_callee_return_fragment(validated, false)?);
    Ok(out)
}

/// Assemble the private Step definition for the short route object. The
/// enclosing pair of root entries and their independently authenticated
/// product records must still be completed before any source is emitted.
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
    out.push_str("n1_internal_invalid: n1_state->invalid = UINT32_C(1); return;\n}\n");
    Ok(out)
}

/// Resume root Return after a successful And value: take its pending task and
/// value, perform the mandatory delivery cut, Copy into the actual delivery
/// row, retire the copied source, and leave the root activation. The caller
/// must still complete the work chain and publish the final census/terminal.
fn root_return_delivery_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    root_return: usize,
    source: usize,
) -> Result<String, &'static str> {
    use super::plan::{CutKind, EventKind, EventOperand};
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(super::plan::Backend::RestrictedC) {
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
    let mut out = String::from("if (n1_task_len == UINT64_C(0) || n1_value_len == UINT64_C(0)) goto n1_internal_invalid;\n\
        --n1_task_len;\n--n1_value_len;\n\
        uint64_t n1_storage150_current = n1_logical_storage;\n\
        uint64_t n1_storage150_growth = n1_value_len == n1_value_cap ? UINT64_C(48) : UINT64_C(0);\n\
        uint32_t n1_ev150_activation = n1_root_activation;\n");
    out.push_str(&storage_cut_fragment(validated, root_return, 4, 150)?);
    out.push_str("n1_logical_storage = n1_cut150_after;\nif (n1_storage150_growth != UINT64_C(0)) ++n1_value_cap;\n++n1_value_len;\n\
                  uint32_t n1_delivery_generation = UINT32_C(0);\nuint32_t n1_slot151_generation = ++n1_delivery_generation;\n\
                  uint32_t n1_slot151_activation = n1_root_activation;\n");
    out.push_str(&slot_reserve_with_event_fragment(
        validated,
        root_return,
        5,
        root_return,
        0,
        151,
    )?);
    out.push_str("uint32_t n1_ev152_activation = n1_root_activation;\n");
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
    out.push_str("if (n1_frame_len == UINT64_C(0) || n1_call_depth == UINT32_C(0)) goto n1_internal_invalid;\n\
                  --n1_frame_len;\n--n1_call_depth;\n\
                  uint32_t n1_leave154_parent = UINT32_C(0);\nuint32_t n1_leave154_child = n1_root_activation;\n");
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

/// Complete the actual normal Return/entry work chain and seal its terminal
/// evidence after the sole root result leaves the logical values queue.
fn root_normal_terminal_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    root_entry: usize,
    root_return: usize,
) -> Result<String, &'static str> {
    use super::plan::{Backend, EventKind, EventOperand};
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(Backend::RestrictedC) {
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
    let mut out = String::from("if (n1_frame_len != UINT64_C(0) || n1_task_len != UINT64_C(0) || n1_value_len != UINT64_C(1) || n1_call_depth != UINT32_C(0) || n1_expression_depth != UINT32_C(0)) goto n1_internal_invalid;\n\
        --n1_value_len;\nuint32_t n1_ev156_activation = n1_root_activation;\n\
        uint32_t n1_ev156_subject = n1_return_work;\nuint32_t n1_ev156_next_work = n1_root_work;\n");
    out.push_str(&complete_event_fragment(
        validated,
        root_return,
        incoming,
        10,
        156,
    )?);
    out.push_str("uint32_t n1_ev157_activation = n1_root_activation;\nuint32_t n1_ev157_subject = n1_root_work;\n");
    out.push_str(&complete_event_fragment(
        validated, root_entry, root, 6, 157,
    )?);
    out.push_str(&format!(
        "n1_carrier->header.terminal_function = UINT32_C({function});\n\
                           n1_carrier->header.terminal_block = UINT32_C({block});\n\
                           n1_carrier->header.terminal_origin = UINT32_C({origin});\n\
                           n1_carrier->header.final_frames = (uint32_t)n1_frame_len;\n\
                           n1_carrier->header.final_values = (uint32_t)n1_value_len;\n"
    ));
    out.push_str(&terminal_primary_fragment(validated, 2)?);
    out.push_str("uint32_t n1_ev158_activation = n1_root_activation;\n");
    out.push_str(&terminal_event_fragment(validated, root_return, 11, 158)?);
    out.push_str(&evidence_seal_fragment(validated)?);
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

/// Incomplete direct-source assembly. Its bytes are private and cannot be
/// published as a product until the RHS/callee, entry and callee limit
/// suffixes, internal failure edge, and closing definition are appended and
/// the complete paths and retained custody independently validated.
pub(super) struct ShortAssembly {
    source: String,
}

/// Private source pieces for one short object containing two separately
/// associated entries and one direct callee. P1 and complete independent
/// validation remain mandatory before either can become an emitted product.
pub(super) struct ShortPairAssembly {
    normal: String,
    control: String,
    callee: String,
}

/// Necessary framing only: the normal entry owns the single ABI preamble,
/// the control has its distinct symbol, and the shared Step is defined once.
/// This cannot authorize source publication or substitute for CFG inspection.
fn short_pair_framing(normal: &str, control: &str, callee: &str) -> bool {
    let normal_symbol = "void b38_n1_c_short(";
    let control_symbol = "void b38_n1_c_short_rhs_control(";
    normal.starts_with(ABI_DECLARATIONS)
        && normal.matches(ABI_DECLARATIONS).count() == 1
        && !control.contains(ABI_DECLARATIONS)
        && !callee.contains(ABI_DECLARATIONS)
        && normal.matches(normal_symbol).count() == 1
        && !normal.contains(control_symbol)
        && control.matches(control_symbol).count() == 1
        && !control.contains(normal_symbol)
        && callee.starts_with("static void n1_f1(")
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
    // Both specified RHS paths use literal 999; Step traps before equality's
    // zero operand. Never invent a successful And or equality observation if
    // the direct callee unexpectedly returns with a RUNNING carrier.
    out.push_str("goto n1_internal_invalid;\n");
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
    out.push_str("}\n"); // lexical scope of the RHS temporaries
    out.push_str(&format!("n1_call_stop{}: return;\n", sites.step_call));
    out.push_str("n1_internal_invalid: return;\n}\n");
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

/// Private wide source construction only. These bytes cannot be obtained as
/// a product until complete independent plan/path replay, actual product
/// authentication, source checks and all required controls have passed.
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
    // The callee owns and seals a genuine terminal path, including both
    // activation leaves. The caller must not add or reconstruct any events.
    root.push_str(&format!("n1_call_stop{}: return;\n", sites.call));
    // Every generated guard reaching this edge is after RUNNING. Preserve
    // the exact partial carrier and let the coordinator classify it.
    root.push_str("n1_internal_invalid: return;\n}\n");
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
    // The private bit prevents a caller from treating an unsealed callee
    // return as a successful call; it is not semantic state or carrier ABI.
    callee.push_str("n1_internal_invalid: n1_state->invalid = UINT32_C(1); return;\n}\n");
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

/// Emit the decision for an approved `And` without evaluating its right
/// operand. The enclosing emitter must generate the right/short blocks and
/// their distinct observations before joining them.
pub(super) fn short_circuit_branch(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    ordinal: usize,
) -> Result<String, &'static str> {
    use super::plan::{SlotRole, SlotValueKind};
    use crate::hir::{BinaryOp, ExprKind};
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(super::plan::Backend::RestrictedC) {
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
    Ok(format!("uint8_t n1_and{ordinal}_condition = (uint8_t)(n1_carrier->slots[{color}].payload0 != UINT64_C(0));\n\
                if (n1_and{ordinal}_condition) goto n1_and_rhs{ordinal}; else goto n1_and_short{ordinal};\n"))
}

/// Bind the direct short-edge result to the Bool actually loaded for And.
/// Emit only in the short branch after the predicate has selected that edge.
pub(super) fn short_result_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    ordinal: usize,
) -> Result<String, &'static str> {
    use crate::{
        ast::BinaryOp,
        hir::{ExprKind, ExprType},
    };
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(super::plan::Backend::RestrictedC) {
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
        "uint8_t n1_v{ordinal} = n1_and{ordinal}_condition;\n"
    ))
}

/// Store one field into the plan-selected actual State slot. Publication cuts,
/// mask changes, and the corresponding observation must surround this store.
pub(super) fn state_field_store(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    ordinal: usize,
    slot_index: usize,
    field: u8,
    value: u32,
) -> Result<String, &'static str> {
    use super::plan::{SlotRole, SlotValueKind};
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(super::plan::Backend::RestrictedC) {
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
    Ok(format!(
        "n1_carrier->slots[{}].payload{field} = (uint64_t)n1_v{value};\n",
        slot.color
    ))
}

/// Read a validated scalar slot without relying on an implementation-defined
/// unsigned-to-signed conversion for high-bit-set i64 values.
pub(super) fn scalar_slot_load(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    ordinal: usize,
    slot_index: usize,
) -> Result<String, &'static str> {
    use super::plan::{SlotRole, SlotValueKind};
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(super::plan::Backend::RestrictedC) {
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
    match slot.value_kind {
        SlotValueKind::Bool => Ok(format!("uint8_t n1_v{ordinal} = (uint8_t)n1_carrier->slots[{}].payload0;\n", slot.color)),
        SlotValueKind::Range => Ok(format!("uint64_t n1_bits{ordinal} = n1_carrier->slots[{}].payload0;\nint64_t n1_v{ordinal} = n1_bits{ordinal} <= (uint64_t)INT64_MAX ? (int64_t)n1_bits{ordinal} : -INT64_C(1) - (int64_t)(UINT64_MAX - n1_bits{ordinal});\n", slot.color)),
        _ => Err("slot is not a scalar"),
    }
}

/// Read a declaration-order State field from its actual validated carrier
/// slot. A field-read event and source identity checks remain caller duties.
pub(super) fn state_field_load(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    ordinal: usize,
    slot_index: usize,
) -> Result<String, &'static str> {
    use super::plan::SlotValueKind;
    use crate::hir::ExprKind;
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(super::plan::Backend::RestrictedC) {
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
    Ok(format!("uint64_t n1_bits{ordinal} = n1_carrier->slots[{}].payload{};\nint64_t n1_v{ordinal} = n1_bits{ordinal} <= (uint64_t)INT64_MAX ? (int64_t)n1_bits{ordinal} : -INT64_C(1) - (int64_t)(UINT64_MAX - n1_bits{ordinal});\n", slot.color, field.0))
}

/// Emit a direct internal call. The caller must reserve and transfer the
/// validated argument/result slots first, and generate the stop-unwind label;
/// no dispatcher or callback is involved. The private convention keeps
/// RUNNING in the header until a real trap or limit starts unwinding.
pub(super) fn direct_call_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    ordinal: usize,
) -> Result<String, &'static str> {
    use crate::hir::ExprKind;
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(super::plan::Backend::RestrictedC) {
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
    let mut out = format!("if (n1_call{ordinal}_work == UINT32_C(0) || n1_call{ordinal}_child_work == UINT32_C(0) || n1_call{ordinal}_activation == UINT32_C(0) || n1_call{ordinal}_origin < UINT32_C(1) || n1_call{ordinal}_origin > UINT32_C(4)) goto n1_internal_invalid;\n");
    for field in [
        "next_work",
        "next_activation",
        "call_depth",
        "expression_depth",
        "logical_storage",
        "frame_len",
        "frame_cap",
        "task_len",
        "task_cap",
        "value_len",
        "value_cap",
    ] {
        out.push_str(&format!("n1_state->{field} = n1_{field};\n"));
    }
    let caller_function = u32::try_from(op.function.0).map_err(|_| "caller function overflow")?;
    let caller_block = u32::try_from(op.block.0).map_err(|_| "caller block overflow")?;
    out.push_str(&format!(
        "n1_state->caller_work = n1_call{ordinal}_work;\n\
        n1_state->callee_work = n1_call{ordinal}_child_work;\n\
        n1_state->caller_activation = n1_call{ordinal}_activation;\n\
        n1_state->caller_function = UINT32_C({caller_function});\n\
        n1_state->caller_block = UINT32_C({caller_block});\n\
        n1_state->caller_origin = n1_call{ordinal}_origin;\n"
    ));
    out.push_str("n1_state->invalid = UINT32_C(0);\n");
    out.push_str(&format!("n1_f{}(n1_carrier, n1_state);\n", function.0));
    out.push_str("if (n1_state->invalid != UINT32_C(0)) goto n1_internal_invalid;\n");
    // Reconcile actual private counters before following either continuation
    // or terminal edge; the callee never supplies a semantic value this way.
    for field in [
        "next_work",
        "next_activation",
        "call_depth",
        "expression_depth",
        "logical_storage",
        "frame_len",
        "frame_cap",
        "task_len",
        "task_cap",
        "value_len",
        "value_cap",
    ] {
        out.push_str(&format!("n1_{field} = n1_state->{field};\n"));
    }
    out.push_str(&format!(
        "if (n1_carrier->header.primary != UINT32_C(1)) goto n1_call_stop{ordinal};\n"
    ));
    Ok(out)
}

/// Inline the actual caller's private counters and task identity in a direct
/// generated callee. The enclosing callee must independently prove its
/// planned call association and commit these counters on every return edge.
pub(super) fn direct_callee_state_prologue_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
) -> Result<String, &'static str> {
    if validated.plan().association.as_ref().map(|a| a.backend)
        != Some(super::plan::Backend::RestrictedC)
    {
        return Err("wrong backend association");
    }
    let mut out = String::new();
    for (ty, field) in [
        ("uint32_t", "next_work"),
        ("uint32_t", "next_activation"),
        ("uint32_t", "call_depth"),
        ("uint32_t", "expression_depth"),
        ("uint64_t", "logical_storage"),
        ("uint64_t", "frame_len"),
        ("uint64_t", "frame_cap"),
        ("uint64_t", "task_len"),
        ("uint64_t", "task_cap"),
        ("uint64_t", "value_len"),
        ("uint64_t", "value_cap"),
    ] {
        out.push_str(&format!("{ty} n1_{field} = n1_state->{field};\n"));
    }
    // Each entered function schedules its own root expression at depth 1;
    // the caller's suspended expression depth resumes only after return.
    out.push_str("uint32_t n1_parent_expression_depth = n1_expression_depth;\nn1_expression_depth = UINT32_C(0);\n");
    for field in ["work", "activation", "function", "block", "origin"] {
        out.push_str(&format!(
            "uint32_t n1_parent_{field} = n1_state->caller_{field};\n"
        ));
    }
    out.push_str("uint32_t n1_callee_work = n1_state->callee_work;\n");
    Ok(out)
}

/// Inline the callee's actual private counters before either direct return or
/// terminal unwinding. Authoritative semantic state remains in the carrier.
pub(super) fn direct_callee_state_commit_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
) -> Result<String, &'static str> {
    if validated.plan().association.as_ref().map(|a| a.backend)
        != Some(super::plan::Backend::RestrictedC)
    {
        return Err("wrong backend association");
    }
    let mut out = String::new();
    for field in [
        "next_work",
        "next_activation",
        "call_depth",
        "logical_storage",
        "frame_len",
        "frame_cap",
        "task_len",
        "task_cap",
        "value_len",
        "value_cap",
    ] {
        out.push_str(&format!("n1_state->{field} = n1_{field};\n"));
    }
    out.push_str("n1_state->expression_depth = n1_parent_expression_depth;\n");
    Ok(out)
}

/// Inline a callee return with a mandatory bookkeeping handoff. The caller
/// supplies all approved return, leave, delivery, or terminal events first.
pub(super) fn direct_callee_return_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    terminal: bool,
) -> Result<String, &'static str> {
    let mut out = direct_callee_state_commit_fragment(validated)?;
    if terminal {
        out.push_str(&evidence_seal_fragment(validated)?);
    } else {
        out.push_str("return;\n");
    }
    Ok(out)
}

/// Begin wide_trap's approved direct call from actual caller work/state.
/// The caller owns its current task-origin binding and the eventual
/// post-call result/completion; the generated callee remains separate.
pub(super) fn wide_direct_call_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
) -> Result<String, &'static str> {
    use super::plan::{CutKind, EventKind};
    let sites = super::wide::select(validated)?;
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(super::plan::Backend::RestrictedC) {
        return Err("wrong backend association");
    }
    let op = plan.operations.get(sites.call).ok_or("missing wide call")?;
    let facts = op.facts.as_ref().ok_or("missing wide call facts")?;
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
    let mut out = format!("uint32_t n1_ev300_activation = n1_call{ordinal}_activation;\n");
    out.push_str(&fuel_cut_event_fragment(validated, ordinal, 0, 300)?);
    out.push_str(&format!(
        "uint32_t n1_ev301_activation = n1_call{ordinal}_activation;\n\
        uint32_t n1_ev301_subject = n1_call{ordinal}_work;\n\
        uint32_t n1_ev301_parent_work = n1_call{ordinal}_parent_work;\n"
    ));
    out.push_str(&reached_event_fragment(validated, incoming, 1, 301)?);
    out.push_str(&fuel_commit_fragment(validated, 300)?);
    out.push_str(&format!("uint32_t n1_depth302_current = n1_expression_depth;\nuint32_t n1_ev302_activation = n1_call{ordinal}_activation;\n"));
    out.push_str(&depth_cut_fragment(validated, ordinal, 2, 302)?);
    out.push_str(&format!(
        "n1_expression_depth = (uint32_t)n1_cut302_after;\n\
        if (n1_task_len >= n1_task_cap) goto n1_internal_invalid;\n\
        ++n1_task_len;\n\
        if (n1_next_work >= UINT32_MAX - UINT32_C(1)) goto n1_internal_invalid;\n\
        uint32_t n1_call{ordinal}_child_work = ++n1_next_work;\n\
        uint32_t n1_ev303_activation = n1_call{ordinal}_activation;\n\
        uint32_t n1_ev303_subject = n1_call{ordinal}_work;\n\
        uint32_t n1_ev303_child_work = n1_call{ordinal}_child_work;\n"
    ));
    out.push_str(&suspend_event_fragment(validated, ordinal, 3, 303)?);
    out.push_str("if (n1_task_len == UINT64_C(0)) goto n1_internal_invalid;\n--n1_task_len;\n");
    out.push_str(&direct_call_fragment(validated, ordinal)?);
    Ok(out)
}

/// Provisional wide_seed direct callee entry through the initial Drive task.
/// No result, stop suffix, terminal, closing brace, or complete product is
/// supplied here; caller/callee task and plan evidence must be checked first.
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
    if plan.association.as_ref().map(|a| a.backend) != Some(super::plan::Backend::RestrictedC) {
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
    let mut out =
        format!("static void n1_f{function}(N1CarrierV1 *n1_carrier, N1CallState *n1_state) {{\n");
    out.push_str(&direct_callee_state_prologue_fragment(validated)?);
    out.push_str("uint32_t n1_callee_activation = UINT32_C(0);\nuint32_t n1_ev320_activation = n1_parent_activation;\n");
    out.push_str(&fuel_cut_event_fragment(validated, seed_entry, 0, 320)?);
    out.push_str("uint32_t n1_ev321_activation = n1_parent_activation;\nuint32_t n1_ev321_subject = n1_callee_work;\nuint32_t n1_ev321_parent_work = n1_parent_work;\n");
    out.push_str(&reached_event_fragment(validated, incoming, 1, 321)?);
    out.push_str(&fuel_commit_fragment(validated, 320)?);
    out.push_str("uint32_t n1_depth322_current = n1_call_depth;\nuint32_t n1_ev322_activation = n1_parent_activation;\n");
    out.push_str(&depth_cut_fragment(validated, seed_entry, 2, 322)?);
    out.push_str("n1_call_depth = (uint32_t)n1_cut322_after;\n\
        uint64_t n1_storage323_current = n1_logical_storage;\n\
        uint64_t n1_storage323_growth = n1_frame_len == n1_frame_cap ? UINT64_C(88) : UINT64_C(0);\n\
        uint32_t n1_ev323_activation = n1_parent_activation;\n");
    out.push_str(&storage_cut_fragment(validated, seed_entry, 3, 323)?);
    out.push_str("n1_logical_storage = n1_cut323_after;\n\
        if (n1_storage323_growth != UINT64_C(0)) ++n1_frame_cap;\n++n1_frame_len;\n\
        if (n1_next_activation >= UINT32_MAX - UINT32_C(1)) goto n1_internal_invalid;\n\
        n1_callee_activation = ++n1_next_activation;\n\
        uint32_t n1_enter324_parent = n1_parent_activation;\nuint32_t n1_enter324_child = n1_callee_activation;\n");
    out.push_str(&activation_enter_event_fragment(
        validated, seed_entry, incoming, 4, 324,
    )?);
    out.push_str("if (n1_task_len >= n1_task_cap) goto n1_internal_invalid;\n++n1_task_len;\n--n1_task_len;\n");
    Ok(out)
}

/// Begin seed Return and evaluate its formed MIN literal. This is still an
/// unsealed fragment: delivery to the caller and every stop edge follow it.
pub(super) fn wide_seed_literal_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
) -> Result<String, &'static str> {
    use super::plan::{CutKind, EventKind, GenerationRule};
    let sites = super::wide::select(validated)?;
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(super::plan::Backend::RestrictedC) {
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
    let mut out = String::from("if (n1_next_work >= UINT32_MAX - UINT32_C(1)) goto n1_internal_invalid;\nuint32_t n1_seed_return_work = ++n1_next_work;\nuint32_t n1_ev330_activation = n1_callee_activation;\n");
    out.push_str(&fuel_cut_event_fragment(
        validated,
        sites.seed_return,
        0,
        330,
    )?);
    out.push_str("uint32_t n1_ev331_activation = n1_callee_activation;\nuint32_t n1_ev331_subject = n1_seed_return_work;\nuint32_t n1_ev331_parent_work = n1_callee_work;\n");
    out.push_str(&reached_event_fragment(validated, incoming, 1, 331)?);
    out.push_str(&fuel_commit_fragment(validated, 330)?);
    out.push_str("if (n1_task_len >= n1_task_cap) goto n1_internal_invalid;\n++n1_task_len;\n\
        if (n1_task_len != n1_task_cap) goto n1_internal_invalid;\n\
        uint64_t n1_storage332_current = n1_logical_storage;\nuint64_t n1_storage332_growth = UINT64_C(136);\n\
        uint32_t n1_ev332_activation = n1_callee_activation;\n");
    out.push_str(&storage_cut_fragment(validated, sites.seed_return, 2, 332)?);
    out.push_str("n1_logical_storage = n1_cut332_after;\n++n1_task_cap;\n++n1_task_len;\n--n1_task_len;\n\
        if (n1_next_work >= UINT32_MAX - UINT32_C(1)) goto n1_internal_invalid;\nuint32_t n1_seed_literal_work = ++n1_next_work;\n\
        uint32_t n1_ev333_activation = n1_callee_activation;\nuint32_t n1_ev333_subject = n1_seed_return_work;\n\
        uint32_t n1_ev333_child_work = n1_seed_literal_work;\n");
    out.push_str(&suspend_event_fragment(
        validated,
        sites.seed_return,
        3,
        333,
    )?);
    out.push_str("uint32_t n1_ev340_activation = n1_callee_activation;\n");
    out.push_str(&fuel_cut_event_fragment(
        validated,
        sites.seed_literal,
        0,
        340,
    )?);
    out.push_str("uint32_t n1_ev341_activation = n1_callee_activation;\nuint32_t n1_ev341_subject = n1_seed_literal_work;\nuint32_t n1_ev341_parent_work = n1_seed_return_work;\n");
    out.push_str(&reached_event_fragment(validated, operand, 1, 341)?);
    out.push_str(&fuel_commit_fragment(validated, 340)?);
    out.push_str("uint32_t n1_depth342_current = n1_expression_depth;\nuint32_t n1_ev342_activation = n1_callee_activation;\n");
    out.push_str(&depth_cut_fragment(validated, sites.seed_literal, 2, 342)?);
    out.push_str("n1_expression_depth = (uint32_t)n1_cut342_after;\nuint64_t n1_storage343_current = n1_logical_storage;\n\
        uint64_t n1_storage343_growth = n1_value_len == n1_value_cap ? UINT64_C(48) : UINT64_C(0);\n\
        uint32_t n1_ev343_activation = n1_callee_activation;\n");
    out.push_str(&storage_cut_fragment(
        validated,
        sites.seed_literal,
        3,
        343,
    )?);
    out.push_str("n1_logical_storage = n1_cut343_after;\nif (n1_storage343_growth != UINT64_C(0)) ++n1_value_cap;\n++n1_value_len;\n\
        uint32_t n1_seed_literal_generation = UINT32_C(0);\nuint32_t n1_slot344_generation = ++n1_seed_literal_generation;\n\
        uint32_t n1_slot344_activation = n1_callee_activation;\n");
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
    out.push_str("uint32_t n1_ev346_activation = n1_callee_activation;\nuint32_t n1_ev346_subject = n1_seed_literal_work;\nuint32_t n1_ev346_next_work = n1_seed_return_work;\n");
    out.push_str(&complete_event_fragment(
        validated,
        sites.seed_literal,
        operand,
        6,
        346,
    )?);
    out.push_str("if (n1_expression_depth == UINT32_C(0)) goto n1_internal_invalid;\n--n1_expression_depth;\n");
    Ok(out)
}

/// Resume the seed Return, transfer its actual value to the caller's planned
/// destination, leave the activation, and hand current counters back.
pub(super) fn wide_seed_delivery_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
) -> Result<String, &'static str> {
    use super::plan::{CutKind, EventKind, GenerationRule};
    let sites = super::wide::select(validated)?;
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(super::plan::Backend::RestrictedC) {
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
    let mut out = String::from("if (n1_task_len == UINT64_C(0) || n1_value_len == UINT64_C(0)) goto n1_internal_invalid;\n\
        --n1_task_len;\n--n1_value_len;\n\
        uint64_t n1_storage350_current = n1_logical_storage;\n\
        uint64_t n1_storage350_growth = n1_value_len == n1_value_cap ? UINT64_C(48) : UINT64_C(0);\n\
        uint32_t n1_ev350_activation = n1_callee_activation;\n");
    out.push_str(&storage_cut_fragment(validated, sites.seed_return, 4, 350)?);
    out.push_str("n1_logical_storage = n1_cut350_after;\nif (n1_storage350_growth != UINT64_C(0)) ++n1_value_cap;\n++n1_value_len;\n\
        uint32_t n1_seed_result_generation = UINT32_C(0);\nuint32_t n1_slot351_generation = ++n1_seed_result_generation;\n\
        uint32_t n1_slot351_activation = n1_parent_activation;\n");
    out.push_str(&slot_reserve_with_event_fragment(
        validated,
        sites.seed_return,
        5,
        sites.call,
        0,
        351,
    )?);
    out.push_str("uint32_t n1_ev352_activation = n1_callee_activation;\n");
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
    out.push_str("if (n1_frame_len == UINT64_C(0) || n1_call_depth == UINT32_C(0)) goto n1_internal_invalid;\n\
        --n1_frame_len;\n--n1_call_depth;\n\
        uint32_t n1_leave354_parent = n1_parent_activation;\nuint32_t n1_leave354_child = n1_callee_activation;\n");
    out.push_str(&activation_leave_event_fragment(
        validated,
        sites.seed_return,
        8,
        354,
    )?);
    out.push_str("uint32_t n1_ev355_activation = n1_callee_activation;\nuint32_t n1_ev355_subject = n1_seed_return_work;\nuint32_t n1_ev355_next_work = n1_callee_work;\n");
    out.push_str(&complete_event_fragment(
        validated,
        sites.seed_return,
        ret_relation,
        9,
        355,
    )?);
    out.push_str("uint32_t n1_ev356_activation = n1_callee_activation;\nuint32_t n1_ev356_subject = n1_callee_work;\nuint32_t n1_ev356_next_work = n1_parent_work;\n");
    out.push_str(&complete_event_fragment(
        validated,
        sites.seed_entry,
        entry_relation,
        5,
        356,
    )?);
    out.push_str(&direct_callee_return_fragment(validated, false)?);
    Ok(out)
}

/// Emit a first-failed nested cut using the stopped operation's event/header
/// identity, while keeping inherited task origin and live-frame ancestry
/// distinct from the callee Entry's static identity.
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
        "n1_parent_origin".to_owned()
    } else {
        let tag = match op.origin_kind {
            crate::mir::OriginKind::FunctionBoundary => 1u32,
            crate::mir::OriginKind::Statement => 2,
            crate::mir::OriginKind::If => 3,
            crate::mir::OriginKind::While => 4,
            _ => return Err("unsupported stopped origin"),
        };
        format!("UINT32_C({tag})")
    };
    let activation_test = if before_entry {
        "n1_callee_activation != UINT32_C(0) || n1_next_activation != UINT32_C(1) || n1_frame_len != UINT64_C(1)"
    } else {
        "n1_callee_activation != UINT32_C(2) || n1_next_activation != UINT32_C(2) || n1_frame_len != UINT64_C(2)"
    };
    let mut out = format!("n1_{label}_stop{cut_site}: {{\n\
        if (n1_parent_activation != UINT32_C(1) || n1_parent_work == UINT32_C(0) || n1_callee_work <= n1_parent_work || n1_callee_work > n1_next_work || n1_parent_function != UINT32_C({caller_function}) || n1_parent_block != UINT32_C({caller_block}) || n1_parent_origin != UINT32_C({caller_origin}) || {activation_test} || n1_value_len > UINT32_MAX) goto n1_internal_invalid;\n\
        n1_carrier->header.terminal_function = UINT32_C({function});\n\
        n1_carrier->header.terminal_block = UINT32_C({block});\n\
        n1_carrier->header.terminal_origin = {origin};\n\
        n1_carrier->header.final_frames = (uint32_t)n1_frame_len;\n\
        n1_carrier->header.final_values = (uint32_t)n1_value_len;\n");
    out.push_str(&terminal_primary_fragment(validated, suffix.primary)?);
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
                        ("n1_parent_activation", "n1_callee_activation")
                    }
                    (EventOperand::Constant(0), EventOperand::ParentActivationId) => {
                        ("UINT32_C(0)", "n1_parent_activation")
                    }
                    _ => return Err("unexpected nested leave"),
                };
                out.push_str(&format!("uint32_t n1_leave{site}_parent = {parent};\nuint32_t n1_leave{site}_child = {child};\n"));
            }
            EventKind::LimitStop | EventKind::Terminal => {
                let activation = match &step.activation {
                    EventOperand::ParentActivationId if before_entry => "n1_parent_activation",
                    EventOperand::ActivationId if !before_entry => "n1_callee_activation",
                    _ => return Err("unexpected nested stop activation"),
                };
                out.push_str(&format!(
                    "uint32_t n1_ev{site}_activation = {activation};\n"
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
    out.push_str(&direct_callee_return_fragment(validated, true)?);
    out.push_str("}\n");
    Ok(out)
}

/// A root Entry can fail before its frame exists. The terminal event/header
/// still identify that stopped Entry; the actual activation and census are
/// zero, and its task origin is the root function boundary.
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
    let mut out = format!("n1_{label}_stop{cut_site}: {{\n\
        if (n1_root_activation != UINT32_C(0) || n1_frame_len != UINT64_C(0) || n1_value_len != UINT64_C(0)) goto n1_internal_invalid;\n\
        n1_carrier->header.terminal_function = UINT32_C({function});\n\
        n1_carrier->header.terminal_block = UINT32_C({block});\n\
        n1_carrier->header.terminal_origin = UINT32_C(1);\n\
        n1_carrier->header.final_frames = UINT32_C(0);\n\
        n1_carrier->header.final_values = UINT32_C(0);\n");
    out.push_str(&terminal_primary_fragment(validated, primary)?);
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
        out.push_str(&format!("uint32_t n1_ev{site}_activation = UINT32_C(0);\n"));
        out.push_str(&limit_suffix_event_fragment(
            validated,
            suffix_index,
            index,
            cut_site,
            site,
        )?);
    }
    out.push_str(&evidence_seal_fragment(validated)?);
    out.push_str("}\n");
    Ok(out)
}

/// Emit only the arithmetic/check fragment. The caller must emit the validated
/// operation's fuel, depth, storage, events, and trap-state publications at
/// their independently validated sites; this fragment cannot be used alone as
/// an N1 product or its admission path.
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
        "__int128 n1_w{operation} = (__int128)n1_v{left} - (__int128)n1_v{right};\n\
         if (n1_w{operation} < (__int128)({min}) || n1_w{operation} > (__int128)({max})) goto n1_trap{operation};\n\
         int64_t n1_v{operation} = (int64_t)n1_w{operation};\n",
        min = literal(min), max = literal(max),
    ))
}

/// A fragment only: its caller emits the independently validated operation's
/// child suspensions, cuts, and completion around this comparison.
fn numeric_compare_fragment(operation: u32, left: u32, right: u32, comparison: &str) -> String {
    format!("__int128 n1_cmp_left{operation} = (__int128)n1_v{left};\n\
             __int128 n1_cmp_right{operation} = (__int128)n1_v{right};\n\
             uint8_t n1_v{operation} = (uint8_t)(n1_cmp_left{operation} {comparison} n1_cmp_right{operation});\n")
}

/// Generate an actual conditional edge, including the short-circuit edge when
/// the validated operation supplies it. This function does not select edges.
fn branch_fragment(color: u16, on_true: u32, on_false: u32) -> String {
    format!("if (n1_carrier->slots[{color}].payload0 != UINT64_C(0)) goto n1_bb{on_true}; else goto n1_bb{on_false};\n")
}

/// Lower a validated MIR control edge after the caller has emitted that
/// terminator's cuts and observations. Return requires separate delivery and
/// terminal sealing and therefore is not represented by this fragment.
pub(super) fn edge_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    function: crate::hir::FunctionId,
    block: crate::mir::BasicBlockId,
) -> Result<String, &'static str> {
    use super::plan::PlanRole;
    use crate::mir::Terminator;
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(super::plan::Backend::RestrictedC) {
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
        Terminator::Goto { target } => Ok(format!("goto n1_bb{};\n", target.0)),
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
                color,
                u32::try_from(then_target.0).map_err(|_| "block overflow")?,
                u32::try_from(else_target.0).map_err(|_| "block overflow")?,
            ))
        }
        _ => Err("terminator requires structured lowering"),
    }
}

/// Emit an observed conditional CFG edge from the actual Bool row, then take
/// that same edge directly. Edge IDs/targets come from the sealed original
/// MIR plan; replay independently validates the Bool and selected edge.
pub(super) fn branch_with_event_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    operation: usize,
    template_index: usize,
    site: u32,
) -> Result<String, &'static str> {
    if validated.plan().association.as_ref().map(|a| a.backend)
        != Some(super::plan::Backend::RestrictedC)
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
    let mut out = format!("uint8_t n1_branch{site}_condition = (uint8_t)(n1_carrier->slots[{color}].payload0 != UINT64_C(0));\n\
                           uint32_t n1_ev{site}_subject = n1_branch{site}_condition ? UINT32_C({true_id}) : UINT32_C({false_id});\n\
                           uint64_t n1_ev{site}_payload0 = n1_carrier->slots[{color}].payload0;\n\
                           uint64_t n1_ev{site}_payload1 = n1_branch{site}_condition ? UINT64_C({true_target}) : UINT64_C({false_target});\n");
    out.push_str(&planned_event_fragment(
        validated,
        operation,
        template_index,
        site,
    )?);
    out.push_str(&format!(
        "if (n1_branch{site}_condition) goto n1_bb{true_target}; else goto n1_bb{false_target};\n"
    ));
    Ok(out)
}

/// Inline bounded event storage at one statically selected site. The caller
/// must declare the site-specific dynamic activation, subject and payload
/// values and must obtain event identity and ordering from a validated plan.
/// This fragment neither chooses an event nor alters semantic execution when
/// observation space is exhausted.
fn event_fragment(site: u32, kind: u32, function: u32, block: u32, operation: u32) -> String {
    format!(
        "{{\n\
           _Static_assert(_Generic(n1_ev{site}_activation, uint32_t: 1, default: 0), \"N1 activation width\");\n\
           _Static_assert(_Generic(n1_ev{site}_subject, uint32_t: 1, default: 0), \"N1 subject width\");\n\
           _Static_assert(_Generic(n1_ev{site}_payload0, uint64_t: 1, default: 0), \"N1 payload0 width\");\n\
           _Static_assert(_Generic(n1_ev{site}_payload1, uint64_t: 1, default: 0), \"N1 payload1 width\");\n\
           uint32_t n1_index = n1_carrier->header.events_used;\n\
           if (n1_index < n1_carrier->header.events_capacity) {{\n\
             N1EventV1 *n1_event = &n1_carrier->events[n1_index];\n\
             n1_event->sequence = (uint64_t)n1_index;\n\
             n1_event->kind = UINT32_C({kind});\n\
             n1_event->function = UINT32_C({function});\n\
             n1_event->block = UINT32_C({block});\n\
             n1_event->operation = UINT32_C({operation});\n\
             n1_event->activation = n1_ev{site}_activation;\n\
             n1_event->subject = n1_ev{site}_subject;\n\
             n1_event->payload0 = n1_ev{site}_payload0;\n\
             n1_event->payload1 = n1_ev{site}_payload1;\n\
             n1_carrier->header.events_used = n1_index + UINT32_C(1);\n\
           }} else {{\n\
             n1_carrier->header.flags |= UINT32_C(2);\n\
             if (n1_carrier->header.dropped_events != UINT32_MAX)\n\
               ++n1_carrier->header.dropped_events;\n\
           }}\n\
         }}\n"
    )
}

/// Select an event's static identity from the independently validated plan.
/// The enclosing lowering must implement the step's condition and assign
/// the named dynamic operands from the actual retained state before this
/// inline append. This routine does not provide those missing transitions.
pub(super) fn planned_event_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    operation: usize,
    template_index: usize,
    site: u32,
) -> Result<String, &'static str> {
    use super::plan::{Backend, EventKind};
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(Backend::RestrictedC) {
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

/// Lower the FA3 reached-work payload for one statically selected relation.
/// The containing generated control flow supplies the actual fresh work ID,
/// activation, and, for a nonroot, the actual open parent work ID as
/// `n1_ev{site}_parent_work`. A branch relation must be emitted only on its
/// actual selected edge. This does not authorize an incomplete plan or prove
/// that the parent work is open; both are separate validator obligations.
pub(super) fn reached_event_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    relation: super::plan::ReachRelationship,
    template_index: usize,
    site: u32,
) -> Result<String, &'static str> {
    use super::plan::{Backend, EventKind};
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(Backend::RestrictedC)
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
    let parent = if relation.parent_operation == u32::MAX {
        "UINT64_C(0)".to_owned()
    } else {
        format!("(uint64_t)n1_ev{site}_parent_work")
    };
    let packed_ordinal_arity = (u64::from(relation.operand_ordinal) << 32)
        | (u64::from(relation.parent_operand_arity) << 48);
    let packed_operations =
        u64::from(relation.continuation_operation) | (u64::from(relation.producer_operation) << 32);
    let mut out = format!(
        "uint64_t n1_ev{site}_payload0 = {parent} | UINT64_C({packed_ordinal_arity});\n\
                           uint64_t n1_ev{site}_payload1 = UINT64_C({packed_operations});\n"
    );
    if relation.parent_operation != u32::MAX {
        out.insert_str(0, &format!("_Static_assert(_Generic(n1_ev{site}_parent_work, uint32_t: 1, default: 0), \"N1 parent work width\");\n"));
    }
    out.push_str(&planned_event_fragment(
        validated,
        operation,
        template_index,
        site,
    )?);
    Ok(out)
}

/// Lower one plan-selected FA3 suspension. The enclosing generated code
/// allocates `n1_ev{site}_child_work` from its monotonic work counter and
/// supplies the current work as the event subject. The validated plan fixes
/// the exact child and reason; the event replay separately proves freshness
/// and binds this child to its subsequent reached record.
pub(super) fn suspend_event_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    operation: usize,
    template_index: usize,
    site: u32,
) -> Result<String, &'static str> {
    use super::plan::{Backend, EventKind, SuspensionReason};
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(Backend::RestrictedC) {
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
    let payload1 = u64::from(parent) | (u64::from(reason) << 32);
    let mut out = format!("_Static_assert(_Generic(n1_ev{site}_child_work, uint32_t: 1, default: 0), \"N1 child work width\");\n\
                           uint64_t n1_ev{site}_payload0 = (uint64_t)n1_ev{site}_child_work | (UINT64_C({child}) << 32);\n\
                           uint64_t n1_ev{site}_payload1 = UINT64_C({payload1});\n");
    out.push_str(&planned_event_fragment(
        validated,
        operation,
        template_index,
        site,
    )?);
    Ok(out)
}

/// Lower one FA3 normal-completion record. The caller supplies the actual
/// nonzero `n1_ev{site}_next_work` for a parent resume or a fresh successor;
/// for no successor this fragment encodes NO_WORK/NONE32 directly. The
/// generated branch and replay must still prove which dynamic case happened.
pub(super) fn complete_event_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    operation: usize,
    incoming: super::plan::ReachRelationship,
    template_index: usize,
    site: u32,
) -> Result<String, &'static str> {
    use super::plan::{Backend, CompletionDisposition, CompletionTarget, EventKind};
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(Backend::RestrictedC) {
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
    let mut out = format!("uint64_t n1_ev{site}_payload0 = UINT64_C({payload0});\n");
    if has_next {
        out.push_str(&format!("_Static_assert(_Generic(n1_ev{site}_next_work, uint32_t: 1, default: 0), \"N1 next work width\");\n\
                               uint64_t n1_ev{site}_payload1 = (uint64_t)n1_ev{site}_next_work | UINT64_C({next_high});\n"));
    } else {
        out.push_str(&format!(
            "uint64_t n1_ev{site}_payload1 = UINT64_C({next_high});\n"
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

/// Observe the actual prospective unit fuel charge, without committing it.
/// FA3 permits the selected work's OP_REACHED record after this CUT even when
/// the charge fails, so the caller must emit that record before committing or
/// taking the corresponding limit edge. The caller owns activation metadata.
pub(super) fn fuel_cut_event_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    operation: usize,
    template_index: usize,
    site: u32,
) -> Result<String, &'static str> {
    use super::plan::{Backend, CutKind, EventKind};
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(Backend::RestrictedC) {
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
    let mut out = format!(
        "uint64_t n1_fuel{site}_before = n1_carrier->header.fuel_used;\n\
                           if (n1_fuel{site}_before == UINT64_MAX) goto n1_internal_invalid;\n\
                           uint64_t n1_fuel{site}_after = n1_fuel{site}_before + UINT64_C(1);\n\
                           uint32_t n1_ev{site}_subject = UINT32_C(1);\n\
                           uint64_t n1_ev{site}_payload0 = n1_fuel{site}_before;\n\
                           uint64_t n1_ev{site}_payload1 = n1_fuel{site}_after;\n"
    );
    out.push_str(&planned_event_fragment(
        validated,
        operation,
        template_index,
        site,
    )?);
    Ok(out)
}

/// After the matching reached record, commit the actual charge only when it
/// fits. The statically generated failure label must publish the required
/// LIMIT_STOP and exact terminal ancestry, not continue semantic work.
pub(super) fn fuel_commit_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    site: u32,
) -> Result<String, &'static str> {
    if validated.plan().association.as_ref().map(|a| a.backend)
        != Some(super::plan::Backend::RestrictedC)
    {
        return Err("wrong backend association");
    }
    Ok(format!(
        "if (n1_fuel{site}_after > n1_carrier->input.fuel) goto n1_fuel_stop{site};\n\
                n1_carrier->header.fuel_used = n1_fuel{site}_after;\n"
    ))
}

/// Emit a non-fuel CUT using the actual current/prospective values computed
/// by direct generated depth or storage code. The caller must branch on that
/// cut before changing any depth, vector capacity, or semantic publication.
pub(super) fn nonfuel_cut_event_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    operation: usize,
    template_index: usize,
    site: u32,
) -> Result<String, &'static str> {
    use super::plan::{Backend, CutKind, EventKind};
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(Backend::RestrictedC) {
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
    let mut out = format!("_Static_assert(_Generic(n1_cut{site}_before, uint64_t: 1, default: 0), \"N1 cut width\");\n\
                           _Static_assert(_Generic(n1_cut{site}_after, uint64_t: 1, default: 0), \"N1 cut width\");\n\
                           uint32_t n1_ev{site}_subject = UINT32_C({kind});\n\
                           uint64_t n1_ev{site}_payload0 = n1_cut{site}_before;\n\
                           uint64_t n1_ev{site}_payload1 = n1_cut{site}_after;\n");
    out.push_str(&planned_event_fragment(
        validated,
        operation,
        template_index,
        site,
    )?);
    Ok(out)
}

/// Inline one event of a sealed first-failed-cut suffix. `cut_site` names the
/// actual generated meter values; `site` uniquely names this observation.
/// Primary/terminal fields, physical custody and exact open ancestry remain
/// caller and independent replay obligations.
pub(super) fn limit_suffix_event_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    suffix_index: usize,
    step_index: usize,
    cut_site: u32,
    site: u32,
) -> Result<String, &'static str> {
    use super::plan::{Backend, CutKind, EventCondition, EventKind, EventOperand};
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(Backend::RestrictedC) {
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
                    "uint32_t n1_ev{site}_subject = UINT32_C({subject});\n\
                             uint64_t n1_ev{site}_payload0 = n1_{prefix}{cut_site}_before;\n\
                             uint64_t n1_ev{site}_payload1 = n1_{prefix}{cut_site}_after;\n"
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
            (6u32, format!("_Static_assert(_Generic(n1_leave{site}_parent, uint32_t: 1, default: 0), \"N1 leave parent width\");\n\
                            _Static_assert(_Generic(n1_leave{site}_child, uint32_t: 1, default: 0), \"N1 leave child width\");\n\
                            uint32_t n1_ev{site}_activation = n1_leave{site}_parent;\n\
                            uint32_t n1_ev{site}_subject = n1_leave{site}_child;\n\
                            uint64_t n1_ev{site}_payload0 = UINT64_C({payload0});\n\
                            uint64_t n1_ev{site}_payload1 = UINT64_C({payload1});\n"))
        }
        EventKind::Terminal => {
            if !matches!(&step.subject, EventOperand::Constant(value) if *value == u64::from(suffix.primary))
            {
                return Err("invalid limit terminal");
            }
            (
                14u32,
                format!(
                    "uint32_t n1_ev{site}_subject = n1_carrier->header.primary;\n\
                             uint64_t n1_ev{site}_payload0 = n1_carrier->header.fuel_used;\n\
                             uint64_t n1_ev{site}_payload1 = n1_carrier->header.storage_high;\n"
                ),
            )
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

/// Build a root-local failed-cut block from its already sealed suffix. This
/// fragment handles active root work, including only the post-activation
/// root-entry cut. Pre-entry and callee cuts require separate custody.
/// The retained frame/value counts are observations, not unwind instructions.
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
    let mut out = format!("n1_{label}_stop{cut_site}: {{\n\
        if (n1_root_activation != UINT32_C(1) || n1_frame_len != UINT64_C(1) || n1_value_len > UINT32_MAX) goto n1_internal_invalid;\n\
        n1_carrier->header.terminal_function = UINT32_C({function});\n\
        n1_carrier->header.terminal_block = UINT32_C({block});\n\
        n1_carrier->header.terminal_origin = UINT32_C({origin});\n\
        n1_carrier->header.final_frames = (uint32_t)n1_frame_len;\n\
        n1_carrier->header.final_values = (uint32_t)n1_value_len;\n");
    out.push_str(&terminal_primary_fragment(validated, suffix.primary)?);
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
                out.push_str(&format!("uint32_t n1_leave{site}_parent = UINT32_C(0);\nuint32_t n1_leave{site}_child = n1_root_activation;\n"));
            }
            EventKind::LimitStop | EventKind::Terminal => {
                if step.activation != EventOperand::ActivationId {
                    return Err("unexpected stop activation");
                }
                out.push_str(&format!(
                    "uint32_t n1_ev{site}_activation = n1_root_activation;\n"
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
    out.push_str(&evidence_seal_fragment(validated)?);
    out.push_str("}\n");
    Ok(out)
}

/// Emit a call/expression depth attempt from the actual generated depth. A
/// failed edge reaches `n1_depth_stop{site}` before any child or publication.
/// The success edge immediately commits the FA4 successful-cut maximum;
/// the caller separately owns the dynamic depth lifetime. No failed edge
/// changes either maximum.
pub(super) fn depth_cut_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    operation: usize,
    template_index: usize,
    site: u32,
) -> Result<String, &'static str> {
    use super::plan::{Backend, CutKind, EventKind};
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(Backend::RestrictedC) {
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
    let (limit, maximum) = match (step.kind, step.cut, update.kind, update.header_offset) {
        (EventKind::Cut, Some(CutKind::CallDepth), CutKind::CallDepth, 84) => {
            ("call_depth", "call_max")
        }
        (EventKind::Cut, Some(CutKind::ExpressionDepth), CutKind::ExpressionDepth, 92) => {
            ("expression_depth", "expr_max")
        }
        _ => return Err("not a depth cut"),
    };
    let mut out = format!("_Static_assert(_Generic(n1_depth{site}_current, uint32_t: 1, default: 0), \"N1 depth width\");\n\
                           uint64_t n1_cut{site}_before = (uint64_t)n1_depth{site}_current;\n\
                           uint64_t n1_cut{site}_after = n1_cut{site}_before + UINT64_C(1);\n");
    out.push_str(&nonfuel_cut_event_fragment(
        validated,
        operation,
        template_index,
        site,
    )?);
    // A successful comparison proves the prospective value fits u32 because
    // the input limit is u32. Fold before any later semantic boundary.
    out.push_str(&format!("if (n1_cut{site}_after > (uint64_t)n1_carrier->input.{limit}) goto n1_depth_stop{site};\n\
                           if ((uint64_t)n1_carrier->header.{maximum} < n1_cut{site}_after) n1_carrier->header.{maximum} = (uint32_t)n1_cut{site}_after;\n"));
    Ok(out)
}

/// Emit a logical-storage attempt using actual generated storage and growth.
/// Growth is computed at the selected reserve site from the real vector
/// lengths/capacities and schedule; no expected ledger number is an input.
/// The caller applies capacity/length publication only on the success edge.
pub(super) fn storage_cut_fragment(
    validated: &super::plan::ValidatedPlan<'_, '_>,
    operation: usize,
    template_index: usize,
    site: u32,
) -> Result<String, &'static str> {
    use super::plan::{Backend, CutKind, EventKind};
    let plan = validated.plan();
    if plan.association.as_ref().map(|a| a.backend) != Some(Backend::RestrictedC) {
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
    let mut out = format!("_Static_assert(_Generic(n1_storage{site}_current, uint64_t: 1, default: 0), \"N1 storage width\");\n\
                           _Static_assert(_Generic(n1_storage{site}_growth, uint64_t: 1, default: 0), \"N1 storage growth width\");\n\
                           if (n1_storage{site}_growth > UINT64_MAX - n1_storage{site}_current) goto n1_internal_invalid;\n\
                           uint64_t n1_cut{site}_before = n1_storage{site}_current;\n\
                           uint64_t n1_cut{site}_after = n1_storage{site}_current + n1_storage{site}_growth;\n");
    out.push_str(&nonfuel_cut_event_fragment(
        validated,
        operation,
        template_index,
        site,
    )?);
    // The predecessor observes the attempted high-water before rejecting the
    // reserve. A failed cut must retain that observation without committing
    // the requested capacity or semantic publication.
    out.push_str(&format!("if (n1_carrier->header.storage_high < n1_cut{site}_after) n1_carrier->header.storage_high = n1_cut{site}_after;\n\
                           if (n1_cut{site}_after > n1_carrier->input.storage) goto n1_storage_stop{site};\n"));
    Ok(out)
}

#[cfg(test)]
mod sentinel_source_controls {
    // Static source guard controls: no generated code is executed here.
    #[test]
    fn vacancy_zeroes_both_carrier_payloads_before_the_vacancy_event() {
        let source = include_str!("c.rs");
        let body = source
            .split("pub(super) fn slot_vacate_fragment(")
            .nth(1)
            .unwrap()
            .split("pub(super) fn slot_vacate_with_event_fragment(")
            .next()
            .unwrap();
        let low = body.find("payload0 = UINT64_C(0)").unwrap();
        let high = body.find("payload1 = UINT64_C(0)").unwrap();
        let state = body.find("state = UINT16_C(5)").unwrap();
        assert!(low < state && high < state);
        let wrapper = source
            .split("pub(super) fn slot_vacate_with_event_fragment(")
            .nth(1)
            .unwrap()
            .split("/// Publish a range-checked arithmetic result")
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
        let source = include_str!("c.rs");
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
    fn short_pair_framing_rejects_duplicate_preamble_and_entry_substitution() {
        let normal = format!(
            "{}\nvoid b38_n1_c_short(N1CarrierV1 *x) {{}}",
            super::ABI_DECLARATIONS
        );
        let control = "\nvoid b38_n1_c_short_rhs_control(N1CarrierV1 *x) {}";
        let callee = "static void n1_f1(N1CarrierV1 *x, N1CallState *y) {}";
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
            "static void n1_f2(void) {}"
        ));
    }
    #[test]
    fn every_direct_work_and_activation_increment_has_the_reserved_id_guard() {
        let source = include_str!("c.rs");
        for (increment, guard) in [
            (
                "++n1_next_work",
                "if (n1_next_work >= UINT32_MAX - UINT32_C(1)) goto n1_internal_invalid;",
            ),
            (
                "++n1_next_activation",
                "if (n1_next_activation >= UINT32_MAX - UINT32_C(1)) goto n1_internal_invalid;",
            ),
        ] {
            // Exclude this test's own quoted search literal by inspecting only
            // the emitter definitions preceding the test module.
            let emitter = source
                .split("#[cfg(test)]\nmod sentinel_source_controls")
                .next()
                .unwrap();
            let sites: Vec<_> = emitter.match_indices(increment).collect();
            assert!(!sites.is_empty());
            for (index, _) in sites {
                let before = &emitter[index.saturating_sub(240)..index];
                assert!(
                    before.contains(guard),
                    "unguarded allocation at source byte {index}"
                );
            }
        }
    }
    #[test]
    fn last_usable_id_and_reserved_sentinel_are_distinct() {
        let full = |prior: u32| prior >= u32::MAX - 1;
        assert!(!full(0));
        assert!(!full(u32::MAX - 2));
        assert_eq!((u32::MAX - 2).checked_add(1), Some(u32::MAX - 1));
        assert!(full(u32::MAX - 1));
        assert!(full(u32::MAX));
    }
}
