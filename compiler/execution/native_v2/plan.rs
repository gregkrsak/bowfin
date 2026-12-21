//! Concrete A-Normal Form (`NativePlanV2`) lowering from admitted approved MIR.
//!
//! `NativePlanV2` makes written evaluation order, short-circuit control flow,
//! logical-fuel debits, call/expression depth checks, 128-bit range checks, and
//! static `rodata` stop/call-site tables completely explicit so Direct LLVM and
//! Restricted C17 emitters perform zero semantic inference.
//!
//! Per TC-001 (`scripts/verify-rustc-164250.py`), all `NativePlanV2` structs
//! and enums are concrete types with zero generic bounds.

use std::collections::BTreeSet;

use crate::execution::ExecutionError;
use crate::hir::{
    self, BinaryOp, BorrowKind, ExprKind, ExprType, FieldId, FunctionId, LocalId, ParameterId,
    ParameterType, Place, RangeTypeId, RecordId, ReferentType, TypedExpr, UnaryOp, ValueType,
};
use crate::lexer::Span;
use crate::mir::{BasicBlockId, Statement, Terminator};

use super::abi::{
    args_type_symbol, function_symbol, ret_type_symbol, BowfinCallSiteV2, BowfinStopSiteV2,
    BOWFIN_ABI_V2_VERSION, LLVM_DATALAYOUT_X86_64_LINUX_GNU, TARGET_TRIPLE_X86_64_LINUX_GNU,
};
use super::admit::AdmittedProgramV2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(in crate::execution) struct PlanBlockId(pub(in crate::execution) u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(in crate::execution) struct TempId(pub(in crate::execution) u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(in crate::execution) struct ShortCircuitSlotId(pub(in crate::execution) u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(in crate::execution) struct StopSiteId(pub(in crate::execution) u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(in crate::execution) struct CallSiteId(pub(in crate::execution) u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution) enum PlanTypeV2 {
    Bool,
    IntLiteral,
    Range(RangeTypeId),
    Record(RecordId),
    SharedRef(ReferentType),
    MutableRef(ReferentType),
}

impl PlanTypeV2 {
    pub(in crate::execution) fn from_value_type(ty: ValueType) -> Result<Self, &'static str> {
        match ty {
            ValueType::Bool => Ok(Self::Bool),
            ValueType::Range(id) => Ok(Self::Range(id)),
            ValueType::Record(id) => Ok(Self::Record(id)),
            ValueType::SharedRef(r) => {
                if matches!(r, ReferentType::Resource(_)) {
                    return Err("Stage N2A excludes Resource referents");
                }
                Ok(Self::SharedRef(r))
            }
            ValueType::MutableRef(r) => {
                if matches!(r, ReferentType::Resource(_)) {
                    return Err("Stage N2A excludes Resource referents");
                }
                Ok(Self::MutableRef(r))
            }
            ValueType::Result(_) | ValueType::Resource(_) => {
                Err("Stage N2A excludes Result and Resource value types")
            }
        }
    }

    pub(in crate::execution) fn from_expr_type(ty: ExprType) -> Result<Self, &'static str> {
        match ty {
            ExprType::Bool => Ok(Self::Bool),
            ExprType::IntegerLiteral => Ok(Self::IntLiteral),
            ExprType::Range(id) => Ok(Self::Range(id)),
            ExprType::Record(id) => Ok(Self::Record(id)),
            ExprType::SharedRef(r) => {
                if matches!(r, ReferentType::Resource(_)) {
                    return Err("Stage N2A excludes Resource referents");
                }
                Ok(Self::SharedRef(r))
            }
            ExprType::MutableRef(r) => {
                if matches!(r, ReferentType::Resource(_)) {
                    return Err("Stage N2A excludes Resource referents");
                }
                Ok(Self::MutableRef(r))
            }
            ExprType::Result(_) | ExprType::Resource(_) => {
                Err("Stage N2A excludes Result and Resource expression types")
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution) enum NumericCmpOp {
    LessEqual,
    Equal,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::execution) struct PlanRangeDeclV2 {
    pub(in crate::execution) id: RangeTypeId,
    pub(in crate::execution) name: String,
    pub(in crate::execution) min: i64,
    pub(in crate::execution) max: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::execution) struct PlanFieldDeclV2 {
    pub(in crate::execution) id: FieldId,
    pub(in crate::execution) decl_index: u32,
    pub(in crate::execution) name: String,
    pub(in crate::execution) range: RangeTypeId,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::execution) struct PlanRecordDeclV2 {
    pub(in crate::execution) id: RecordId,
    pub(in crate::execution) name: String,
    pub(in crate::execution) fields: Vec<PlanFieldDeclV2>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::execution) struct PlanParamV2 {
    pub(in crate::execution) id: ParameterId,
    pub(in crate::execution) index: u32,
    pub(in crate::execution) name: String,
    pub(in crate::execution) ty: PlanTypeV2,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::execution) struct PlanLocalV2 {
    pub(in crate::execution) id: LocalId,
    pub(in crate::execution) name: String,
    pub(in crate::execution) mutable: bool,
    pub(in crate::execution) ty: PlanTypeV2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution) struct PlanTempDeclV2 {
    pub(in crate::execution) id: TempId,
    pub(in crate::execution) ty: PlanTypeV2,
    pub(in crate::execution) span: Span,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution) struct ShortCircuitSlotDeclV2 {
    pub(in crate::execution) id: ShortCircuitSlotId,
    pub(in crate::execution) span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::execution) enum PlanOpV2 {
    ChargeFuel {
        units: u32,
        site: StopSiteId,
    },
    CheckExprDepth {
        depth: u32,
        site: StopSiteId,
    },
    CheckCallDepth {
        site: StopSiteId,
    },
    ConstBool {
        dst: TempId,
        value: bool,
    },
    ConstInt {
        dst: TempId,
        value: i64,
    },
    CheckedRangeConst {
        dst: TempId,
        range: RangeTypeId,
        value: i64,
        site: StopSiteId,
    },
    ReadPlace {
        dst: TempId,
        place: Place,
    },
    BorrowPlace {
        dst: TempId,
        kind: BorrowKind,
        referent: ReferentType,
        place: Place,
    },
    DerefRead {
        dst: TempId,
        reference: Place,
        referent: ReferentType,
    },
    ReadField {
        dst: TempId,
        owner: Place,
        record: RecordId,
        field: FieldId,
    },
    ReadRefField {
        dst: TempId,
        reference: Place,
        record: RecordId,
        field: FieldId,
    },
    UnaryNot {
        dst: TempId,
        operand: TempId,
    },
    // Checked 128-bit addition trapping when the sum exits the nominal range.
    CheckedAdd {
        dst: TempId,
        left: TempId,
        right: TempId,
        range: RangeTypeId,
        site: StopSiteId,
    },
    CheckedSub {
        dst: TempId,
        left: TempId,
        right: TempId,
        range: RangeTypeId,
        site: StopSiteId,
    },
    CompareNumeric {
        dst: TempId,
        op: NumericCmpOp,
        left: TempId,
        right: TempId,
    },
    CompareBoolEq {
        dst: TempId,
        left: TempId,
        right: TempId,
    },
    /// Assemble a record value in canonical field declaration order from
    /// temporaries already evaluated in written source initializer order.
    ConstructRecord {
        dst: TempId,
        record: RecordId,
        fields_in_decl_order: Vec<(FieldId, TempId)>,
    },
    CallValue {
        dst: TempId,
        callee: FunctionId,
        args: Vec<TempId>,
        call_site: CallSiteId,
    },
    CallVoid {
        callee: FunctionId,
        args: Vec<TempId>,
        call_site: CallSiteId,
    },
    WriteLocal {
        local: LocalId,
        src: TempId,
        is_init: bool,
    },
    WriteField {
        owner: LocalId,
        record: RecordId,
        field: FieldId,
        src: TempId,
    },
    WriteRefField {
        reference: Place,
        record: RecordId,
        field: FieldId,
        src: TempId,
    },
    DerefWrite {
        reference: Place,
        referent: ReferentType,
        src: TempId,
    },
    WriteShortCircuitSlot {
        slot: ShortCircuitSlotId,
        src: TempId,
    },
    ReadShortCircuitSlot {
        dst: TempId,
        slot: ShortCircuitSlotId,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution) enum PlanTerminatorV2 {
    Goto {
        target: PlanBlockId,
    },
    Branch {
        cond: TempId,
        then_target: PlanBlockId,
        else_target: PlanBlockId,
    },
    ReturnValue {
        value: TempId,
    },
    ReturnVoid,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::execution) struct PlanBlockV2 {
    pub(in crate::execution) id: PlanBlockId,
    pub(in crate::execution) mir_block: BasicBlockId,
    pub(in crate::execution) is_mir_entry: bool,
    pub(in crate::execution) ops: Vec<PlanOpV2>,
    pub(in crate::execution) terminator: PlanTerminatorV2,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::execution) struct PlanFunctionV2 {
    pub(in crate::execution) id: FunctionId,
    pub(in crate::execution) name: String,
    pub(in crate::execution) symbol: String,
    pub(in crate::execution) args_symbol: String,
    pub(in crate::execution) ret_symbol: String,
    pub(in crate::execution) span: Span,
    pub(in crate::execution) parameters: Vec<PlanParamV2>,
    pub(in crate::execution) locals: Vec<PlanLocalV2>,
    pub(in crate::execution) return_type: Option<PlanTypeV2>,
    pub(in crate::execution) temps: Vec<PlanTempDeclV2>,
    pub(in crate::execution) short_circuit_slots: Vec<ShortCircuitSlotDeclV2>,
    pub(in crate::execution) entry_block: PlanBlockId,
    pub(in crate::execution) mir_block_entries: Vec<PlanBlockId>,
    pub(in crate::execution) blocks: Vec<PlanBlockV2>,
}

/// Root invocation preflight matching `Machine::start(entry)` -> `enter(entry, 0)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution) struct RootEntryPlanV2 {
    pub(in crate::execution) entry: FunctionId,
    pub(in crate::execution) fuel_site: StopSiteId,
    pub(in crate::execution) call_depth_site: StopSiteId,
    pub(in crate::execution) call_site: CallSiteId,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::execution) struct NativePlanV2 {
    pub(in crate::execution) abi_version: u32,
    pub(in crate::execution) target_triple: String,
    pub(in crate::execution) llvm_datalayout: String,
    pub(in crate::execution) root: RootEntryPlanV2,
    pub(in crate::execution) ranges: Vec<PlanRangeDeclV2>,
    pub(in crate::execution) records: Vec<PlanRecordDeclV2>,
    pub(in crate::execution) stop_sites: Vec<BowfinStopSiteV2>,
    pub(in crate::execution) call_sites: Vec<BowfinCallSiteV2>,
    pub(in crate::execution) functions: Vec<PlanFunctionV2>,
}

struct ModuleTables {
    range_ids: BTreeSet<usize>,
    record_ids: BTreeSet<usize>,
    stop_sites: Vec<BowfinStopSiteV2>,
    call_sites: Vec<BowfinCallSiteV2>,
}

impl ModuleTables {
    fn new() -> Self {
        Self {
            range_ids: BTreeSet::new(),
            record_ids: BTreeSet::new(),
            stop_sites: Vec::new(),
            call_sites: Vec::new(),
        }
    }

    fn note_type(&mut self, program: &hir::Program, ty: PlanTypeV2) -> Result<(), ExecutionError> {
        match ty {
            PlanTypeV2::Bool | PlanTypeV2::IntLiteral => {}
            PlanTypeV2::Range(rid) => {
                self.range_ids.insert(rid.0);
            }
            PlanTypeV2::Record(rec_id) => {
                self.note_record(program, rec_id)?;
            }
            PlanTypeV2::SharedRef(r) | PlanTypeV2::MutableRef(r) => match r {
                ReferentType::Bool => {}
                ReferentType::Range(rid) => {
                    self.range_ids.insert(rid.0);
                }
                ReferentType::Record(rec_id) => {
                    self.note_record(program, rec_id)?;
                }
                ReferentType::Resource(_) => {
                    return Err(ExecutionError::integrity(
                        "Stage N2A plan encountered Resource referent",
                    ));
                }
            },
        }
        Ok(())
    }

    fn note_record(
        &mut self,
        program: &hir::Program,
        rec_id: RecordId,
    ) -> Result<(), ExecutionError> {
        self.record_ids.insert(rec_id.0);
        let rec = program
            .records()
            .get(rec_id.0)
            .filter(|r| r.id == rec_id)
            .ok_or_else(|| ExecutionError::integrity("Stage N2A unknown RecordId"))?;
        for &fid in &rec.fields {
            let field = program
                .fields()
                .get(fid.0)
                .filter(|f| f.id == fid && f.record == rec_id)
                .ok_or_else(|| ExecutionError::integrity("Stage N2A unknown FieldId"))?;
            let ValueType::Range(rid) = field.ty else {
                return Err(ExecutionError::integrity(
                    "Stage N2A non-range record field in plan",
                ));
            };
            self.range_ids.insert(rid.0);
        }
        Ok(())
    }

    fn intern_stop_site(&mut self, row: BowfinStopSiteV2) -> Result<StopSiteId, ExecutionError> {
        if let Some(pos) = self.stop_sites.iter().position(|existing| *existing == row) {
            let id = u32::try_from(pos)
                .map_err(|_| ExecutionError::integrity("Stage N2A stop_sites overflow"))?;
            return Ok(StopSiteId(id));
        }
        let id = u32::try_from(self.stop_sites.len())
            .map_err(|_| ExecutionError::integrity("Stage N2A stop_sites overflow"))?;
        self.stop_sites.push(row);
        Ok(StopSiteId(id))
    }

    fn intern_call_site(&mut self, row: BowfinCallSiteV2) -> Result<CallSiteId, ExecutionError> {
        if let Some(pos) = self.call_sites.iter().position(|existing| *existing == row) {
            let id = u32::try_from(pos)
                .map_err(|_| ExecutionError::integrity("Stage N2A call_sites overflow"))?;
            return Ok(CallSiteId(id));
        }
        let id = u32::try_from(self.call_sites.len())
            .map_err(|_| ExecutionError::integrity("Stage N2A call_sites overflow"))?;
        self.call_sites.push(row);
        Ok(CallSiteId(id))
    }
}

struct BlockBuilder {
    id: PlanBlockId,
    mir_block: BasicBlockId,
    is_mir_entry: bool,
    ops: Vec<PlanOpV2>,
    terminator: Option<PlanTerminatorV2>,
}

struct FunctionBuilder<'a, 'm> {
    program: &'a hir::Program,
    tables: &'m mut ModuleTables,
    temps: Vec<PlanTempDeclV2>,
    short_circuit_slots: Vec<ShortCircuitSlotDeclV2>,
    blocks: Vec<BlockBuilder>,
}

impl<'a, 'm> FunctionBuilder<'a, 'm> {
    fn reserve_block(
        &mut self,
        mir_block: BasicBlockId,
        is_mir_entry: bool,
    ) -> Result<PlanBlockId, ExecutionError> {
        let raw = u32::try_from(self.blocks.len())
            .map_err(|_| ExecutionError::integrity("Stage N2A plan block overflow"))?;
        let id = PlanBlockId(raw);
        self.blocks.push(BlockBuilder {
            id,
            mir_block,
            is_mir_entry,
            ops: Vec::new(),
            terminator: None,
        });
        Ok(id)
    }

    fn alloc_temp(&mut self, ty: PlanTypeV2, span: Span) -> Result<TempId, ExecutionError> {
        self.tables.note_type(self.program, ty)?;
        let raw = u32::try_from(self.temps.len())
            .map_err(|_| ExecutionError::integrity("Stage N2A plan temp overflow"))?;
        let id = TempId(raw);
        self.temps.push(PlanTempDeclV2 { id, ty, span });
        Ok(id)
    }

    fn alloc_sc_slot(&mut self, span: Span) -> Result<ShortCircuitSlotId, ExecutionError> {
        let raw = u32::try_from(self.short_circuit_slots.len())
            .map_err(|_| ExecutionError::integrity("Stage N2A short-circuit slot overflow"))?;
        let id = ShortCircuitSlotId(raw);
        self.short_circuit_slots
            .push(ShortCircuitSlotDeclV2 { id, span });
        Ok(id)
    }

    fn push_op(&mut self, block: PlanBlockId, op: PlanOpV2) {
        self.blocks[block.0 as usize].ops.push(op);
    }

    fn finish_block(
        &mut self,
        block: PlanBlockId,
        terminator: PlanTerminatorV2,
    ) -> Result<(), ExecutionError> {
        let slot = &mut self.blocks[block.0 as usize].terminator;
        if slot.is_some() {
            return Err(ExecutionError::integrity(
                "Stage N2A plan block terminated twice",
            ));
        }
        *slot = Some(terminator);
        Ok(())
    }

    fn op_stop_site(&mut self, op_span: Span) -> Result<StopSiteId, ExecutionError> {
        let row = BowfinStopSiteV2::operation_only(op_span).map_err(ExecutionError::integrity)?;
        self.tables.intern_stop_site(row)
    }

    fn expr_stop_site(
        &mut self,
        op_span: Span,
        expr_span: Span,
        range: Option<RangeTypeId>,
    ) -> Result<StopSiteId, ExecutionError> {
        let row = BowfinStopSiteV2::expression(op_span, expr_span, range)
            .map_err(ExecutionError::integrity)?;
        self.tables.intern_stop_site(row)
    }

    fn place_referent(
        &self,
        fn_id: FunctionId,
        place: Place,
    ) -> Result<ReferentType, ExecutionError> {
        let vt = match place {
            Place::Local(lid) => {
                self.program
                    .locals()
                    .get(lid.0)
                    .filter(|l| l.id == lid && l.function == fn_id)
                    .ok_or_else(|| ExecutionError::integrity("Stage N2A invalid local place"))?
                    .ty
            }
            Place::Parameter(pid) => {
                let param = self
                    .program
                    .parameters()
                    .get(pid.0)
                    .filter(|p| p.id == pid && p.function == fn_id)
                    .ok_or_else(|| {
                        ExecutionError::integrity("Stage N2A invalid parameter place")
                    })?;
                match param.ty {
                    ParameterType::Value(vt) => vt,
                    ParameterType::MutableRecord(_) | ParameterType::Range(_) => {
                        return Err(ExecutionError::integrity(
                            "Stage N2A verified parameter in ordinary MIR",
                        ));
                    }
                }
            }
        };
        match vt {
            ValueType::SharedRef(r) | ValueType::MutableRef(r) => Ok(r),
            _ => Err(ExecutionError::integrity(
                "Stage N2A expected reference place",
            )),
        }
    }

    fn lower_expr(
        &mut self,
        fn_id: FunctionId,
        mir_block: BasicBlockId,
        cur_block: &mut PlanBlockId,
        expr: &TypedExpr,
        depth: u32,
        op_span: Span,
    ) -> Result<TempId, ExecutionError> {
        let expr_ty = PlanTypeV2::from_expr_type(expr.ty).map_err(ExecutionError::integrity)?;
        let site = self.expr_stop_site(op_span, expr.span, None)?;
        self.push_op(*cur_block, PlanOpV2::ChargeFuel { units: 1, site });
        self.push_op(*cur_block, PlanOpV2::CheckExprDepth { depth, site });

        let next_depth = depth
            .checked_add(1)
            .ok_or_else(|| ExecutionError::integrity("Stage N2A expression depth overflow"))?;

        match &expr.kind {
            ExprKind::BoolLiteral(v) => {
                let dst = self.alloc_temp(PlanTypeV2::Bool, expr.span)?;
                self.push_op(*cur_block, PlanOpV2::ConstBool { dst, value: *v });
                Ok(dst)
            }
            ExprKind::IntegerLiteral(v) => {
                let dst = self.alloc_temp(PlanTypeV2::IntLiteral, expr.span)?;
                self.push_op(*cur_block, PlanOpV2::ConstInt { dst, value: *v });
                Ok(dst)
            }
            ExprKind::FormedRangeLiteral(v) => {
                let ExprType::Range(range) = expr.ty else {
                    return Err(ExecutionError::integrity(
                        "Stage N2A FormedRangeLiteral lacks Range type",
                    ));
                };
                let trap_site = self.expr_stop_site(op_span, expr.span, Some(range))?;
                let dst = self.alloc_temp(PlanTypeV2::Range(range), expr.span)?;
                self.push_op(
                    *cur_block,
                    PlanOpV2::CheckedRangeConst {
                        dst,
                        range,
                        value: *v,
                        site: trap_site,
                    },
                );
                Ok(dst)
            }
            ExprKind::Parameter(pid) => {
                let dst = self.alloc_temp(expr_ty, expr.span)?;
                self.push_op(
                    *cur_block,
                    PlanOpV2::ReadPlace {
                        dst,
                        place: Place::Parameter(*pid),
                    },
                );
                Ok(dst)
            }
            ExprKind::Local(lid) => {
                let dst = self.alloc_temp(expr_ty, expr.span)?;
                self.push_op(
                    *cur_block,
                    PlanOpV2::ReadPlace {
                        dst,
                        place: Place::Local(*lid),
                    },
                );
                Ok(dst)
            }
            ExprKind::Borrow { kind, place } => {
                let referent = match expr.ty {
                    ExprType::SharedRef(r) | ExprType::MutableRef(r) => r,
                    _ => {
                        return Err(ExecutionError::integrity(
                            "Stage N2A Borrow lacks reference type",
                        ));
                    }
                };
                let dst = self.alloc_temp(expr_ty, expr.span)?;
                self.push_op(
                    *cur_block,
                    PlanOpV2::BorrowPlace {
                        dst,
                        kind: *kind,
                        referent,
                        place: *place,
                    },
                );
                Ok(dst)
            }
            ExprKind::Deref { reference } => {
                let referent = self.place_referent(fn_id, *reference)?;
                let dst = self.alloc_temp(expr_ty, expr.span)?;
                self.push_op(
                    *cur_block,
                    PlanOpV2::DerefRead {
                        dst,
                        reference: *reference,
                        referent,
                    },
                );
                Ok(dst)
            }
            ExprKind::CopyFieldRead {
                owner,
                record,
                field,
            } => {
                self.tables.note_record(self.program, *record)?;
                let dst = self.alloc_temp(expr_ty, expr.span)?;
                self.push_op(
                    *cur_block,
                    PlanOpV2::ReadField {
                        dst,
                        owner: *owner,
                        record: *record,
                        field: *field,
                    },
                );
                Ok(dst)
            }
            ExprKind::CopyReferenceFieldRead {
                reference,
                record,
                field,
            } => {
                self.tables.note_record(self.program, *record)?;
                let dst = self.alloc_temp(expr_ty, expr.span)?;
                self.push_op(
                    *cur_block,
                    PlanOpV2::ReadRefField {
                        dst,
                        reference: *reference,
                        record: *record,
                        field: *field,
                    },
                );
                Ok(dst)
            }
            ExprKind::RecordConstruct { record, fields } => {
                self.tables.note_record(self.program, *record)?;
                let mut evaluated_written = Vec::with_capacity(fields.len());
                for init in fields {
                    let temp = self.lower_expr(
                        fn_id,
                        mir_block,
                        cur_block,
                        &init.value,
                        next_depth,
                        op_span,
                    )?;
                    evaluated_written.push((init.field, temp));
                }
                let rec_decl = self.program.record(*record);
                let mut fields_in_decl_order = Vec::with_capacity(rec_decl.fields.len());
                for &decl_field in &rec_decl.fields {
                    let &(_, temp) = evaluated_written
                        .iter()
                        .find(|&&(fid, _)| fid == decl_field)
                        .ok_or_else(|| {
                            ExecutionError::integrity("Stage N2A missing record field initializer")
                        })?;
                    fields_in_decl_order.push((decl_field, temp));
                }
                let dst = self.alloc_temp(PlanTypeV2::Record(*record), expr.span)?;
                self.push_op(
                    *cur_block,
                    PlanOpV2::ConstructRecord {
                        dst,
                        record: *record,
                        fields_in_decl_order,
                    },
                );
                Ok(dst)
            }
            ExprKind::Call {
                function: callee,
                arguments,
            } => {
                let mut arg_temps = Vec::with_capacity(arguments.len());
                for arg in arguments {
                    let temp =
                        self.lower_expr(fn_id, mir_block, cur_block, arg, next_depth, op_span)?;
                    arg_temps.push(temp);
                }
                // `Action::Invoke` preflight uses the caller's enclosing op_span
                // and `Some(expr.span)` before entering the callee frame.
                self.push_op(*cur_block, PlanOpV2::ChargeFuel { units: 1, site });
                self.push_op(*cur_block, PlanOpV2::CheckCallDepth { site });
                let call_row =
                    BowfinCallSiteV2::new(*callee, expr.span).map_err(ExecutionError::integrity)?;
                let call_site = self.tables.intern_call_site(call_row)?;
                let dst = self.alloc_temp(expr_ty, expr.span)?;
                self.push_op(
                    *cur_block,
                    PlanOpV2::CallValue {
                        dst,
                        callee: *callee,
                        args: arg_temps,
                        call_site,
                    },
                );
                Ok(dst)
            }
            ExprKind::Unary {
                op: UnaryOp::Not,
                operand,
            } => {
                let op_temp =
                    self.lower_expr(fn_id, mir_block, cur_block, operand, next_depth, op_span)?;
                let dst = self.alloc_temp(PlanTypeV2::Bool, expr.span)?;
                self.push_op(
                    *cur_block,
                    PlanOpV2::UnaryNot {
                        dst,
                        operand: op_temp,
                    },
                );
                Ok(dst)
            }
            ExprKind::Binary {
                op: op @ (BinaryOp::And | BinaryOp::Or),
                left,
                right,
            } => {
                let left_t =
                    self.lower_expr(fn_id, mir_block, cur_block, left, next_depth, op_span)?;
                let slot = self.alloc_sc_slot(expr.span)?;
                let short_block = self.reserve_block(mir_block, false)?;
                let rhs_block = self.reserve_block(mir_block, false)?;
                let join_block = self.reserve_block(mir_block, false)?;

                let (then_target, else_target, short_val) = if *op == BinaryOp::And {
                    (rhs_block, short_block, false)
                } else {
                    (short_block, rhs_block, true)
                };
                self.finish_block(
                    *cur_block,
                    PlanTerminatorV2::Branch {
                        cond: left_t,
                        then_target,
                        else_target,
                    },
                )?;

                // Short-circuited arm: zero fuel or depth charges, matching `Action::ShortCircuit`.
                let short_const = self.alloc_temp(PlanTypeV2::Bool, expr.span)?;
                self.push_op(
                    short_block,
                    PlanOpV2::ConstBool {
                        dst: short_const,
                        value: short_val,
                    },
                );
                self.push_op(
                    short_block,
                    PlanOpV2::WriteShortCircuitSlot {
                        slot,
                        src: short_const,
                    },
                );
                self.finish_block(short_block, PlanTerminatorV2::Goto { target: join_block })?;

                // Evaluated RHS arm.
                let mut rhs_cur = rhs_block;
                let right_t =
                    self.lower_expr(fn_id, mir_block, &mut rhs_cur, right, next_depth, op_span)?;
                self.push_op(
                    rhs_cur,
                    PlanOpV2::WriteShortCircuitSlot { slot, src: right_t },
                );
                self.finish_block(rhs_cur, PlanTerminatorV2::Goto { target: join_block })?;

                *cur_block = join_block;
                let dst = self.alloc_temp(PlanTypeV2::Bool, expr.span)?;
                self.push_op(*cur_block, PlanOpV2::ReadShortCircuitSlot { dst, slot });
                Ok(dst)
            }
            ExprKind::Binary {
                op: BinaryOp::Add,
                left,
                right,
            } => {
                // Evaluate left and right operands in source order before checking
                // the 128-bit sum against the destination nominal range bounds.
                let left_t =
                    self.lower_expr(fn_id, mir_block, cur_block, left, next_depth, op_span)?;
                let right_t =
                    self.lower_expr(fn_id, mir_block, cur_block, right, next_depth, op_span)?;
                let ExprType::Range(range) = expr.ty else {
                    return Err(ExecutionError::integrity(
                        "Stage N2A Add lacks Range result type",
                    ));
                };
                let trap_site = self.expr_stop_site(op_span, expr.span, Some(range))?;
                let dst = self.alloc_temp(PlanTypeV2::Range(range), expr.span)?;
                self.push_op(
                    *cur_block,
                    PlanOpV2::CheckedAdd {
                        dst,
                        left: left_t,
                        right: right_t,
                        range,
                        site: trap_site,
                    },
                );
                Ok(dst)
            }
            ExprKind::Binary {
                op: BinaryOp::Subtract,
                left,
                right,
            } => {
                let left_t =
                    self.lower_expr(fn_id, mir_block, cur_block, left, next_depth, op_span)?;
                let right_t =
                    self.lower_expr(fn_id, mir_block, cur_block, right, next_depth, op_span)?;
                let ExprType::Range(range) = expr.ty else {
                    return Err(ExecutionError::integrity(
                        "Stage N2A Subtract lacks Range result type",
                    ));
                };
                let trap_site = self.expr_stop_site(op_span, expr.span, Some(range))?;
                let dst = self.alloc_temp(PlanTypeV2::Range(range), expr.span)?;
                self.push_op(
                    *cur_block,
                    PlanOpV2::CheckedSub {
                        dst,
                        left: left_t,
                        right: right_t,
                        range,
                        site: trap_site,
                    },
                );
                Ok(dst)
            }
            ExprKind::Binary {
                op: op @ (BinaryOp::LessEqual | BinaryOp::Equal),
                left,
                right,
            } => {
                let left_t =
                    self.lower_expr(fn_id, mir_block, cur_block, left, next_depth, op_span)?;
                let right_t =
                    self.lower_expr(fn_id, mir_block, cur_block, right, next_depth, op_span)?;
                let dst = self.alloc_temp(PlanTypeV2::Bool, expr.span)?;
                if *op == BinaryOp::Equal && left.ty == ExprType::Bool {
                    self.push_op(
                        *cur_block,
                        PlanOpV2::CompareBoolEq {
                            dst,
                            left: left_t,
                            right: right_t,
                        },
                    );
                } else {
                    let cmp_op = if *op == BinaryOp::LessEqual {
                        NumericCmpOp::LessEqual
                    } else {
                        NumericCmpOp::Equal
                    };
                    self.push_op(
                        *cur_block,
                        PlanOpV2::CompareNumeric {
                            dst,
                            op: cmp_op,
                            left: left_t,
                            right: right_t,
                        },
                    );
                }
                Ok(dst)
            }
            ExprKind::IfValue { .. }
            | ExprKind::ResultConstruct { .. }
            | ExprKind::TrustedCall { .. }
            | ExprKind::FieldAccess(_)
            | ExprKind::OldField(_) => Err(ExecutionError::integrity(
                "Stage N2A inadmissible expression reached plan::lower_plan",
            )),
        }
    }
}

pub(in crate::execution) fn lower_plan(
    admitted: &AdmittedProgramV2<'_>,
) -> Result<NativePlanV2, ExecutionError> {
    let executable = admitted.executable();
    let program = &executable.program;
    let contract = admitted.contract();
    let entry = admitted.entry();

    let mut tables = ModuleTables::new();

    let entry_fn_span = program.function(entry).span();
    let root_stop_row =
        BowfinStopSiteV2::operation_only(entry_fn_span).map_err(ExecutionError::integrity)?;
    let root_fuel_site = tables.intern_stop_site(root_stop_row)?;
    let root_call_row =
        BowfinCallSiteV2::new(entry, entry_fn_span).map_err(ExecutionError::integrity)?;
    let root_call_site = tables.intern_call_site(root_call_row)?;

    let root = RootEntryPlanV2 {
        entry,
        fuel_site: root_fuel_site,
        call_depth_site: root_fuel_site,
        call_site: root_call_site,
    };

    let mut functions = Vec::with_capacity(contract.functions().len());
    for &fn_id in contract.functions() {
        functions.push(lower_function(executable, fn_id, &mut tables)?);
    }

    let mut ranges = Vec::with_capacity(tables.range_ids.len());
    for raw_id in &tables.range_ids {
        let range = program
            .ranges()
            .get(*raw_id)
            .filter(|r| r.id == RangeTypeId(*raw_id))
            .ok_or_else(|| ExecutionError::integrity("Stage N2A missing RangeType"))?;
        ranges.push(PlanRangeDeclV2 {
            id: range.id,
            name: range.name.clone(),
            min: range.min,
            max: range.max,
        });
    }

    let mut records = Vec::with_capacity(tables.record_ids.len());
    for raw_id in &tables.record_ids {
        let rec = program
            .records()
            .get(*raw_id)
            .filter(|r| r.id == RecordId(*raw_id))
            .ok_or_else(|| ExecutionError::integrity("Stage N2A missing Record"))?;
        let mut fields = Vec::with_capacity(rec.fields.len());
        for (idx, &fid) in rec.fields.iter().enumerate() {
            let field = program
                .fields()
                .get(fid.0)
                .filter(|f| f.id == fid && f.record == rec.id)
                .ok_or_else(|| ExecutionError::integrity("Stage N2A missing Field"))?;
            let ValueType::Range(range) = field.ty else {
                return Err(ExecutionError::integrity(
                    "Stage N2A non-range field in record table",
                ));
            };
            let decl_index = u32::try_from(idx)
                .map_err(|_| ExecutionError::integrity("Stage N2A field index overflow"))?;
            fields.push(PlanFieldDeclV2 {
                id: field.id,
                decl_index,
                name: field.name.clone(),
                range,
            });
        }
        records.push(PlanRecordDeclV2 {
            id: rec.id,
            name: rec.name.clone(),
            fields,
        });
    }

    Ok(NativePlanV2 {
        abi_version: BOWFIN_ABI_V2_VERSION,
        target_triple: TARGET_TRIPLE_X86_64_LINUX_GNU.to_owned(),
        llvm_datalayout: LLVM_DATALAYOUT_X86_64_LINUX_GNU.to_owned(),
        root,
        ranges,
        records,
        stop_sites: tables.stop_sites,
        call_sites: tables.call_sites,
        functions,
    })
}

fn lower_function(
    executable: &crate::execution::CheckedExecutable,
    fn_id: FunctionId,
    tables: &mut ModuleTables,
) -> Result<PlanFunctionV2, ExecutionError> {
    let program = &executable.program;
    let ordinary = program
        .function(fn_id)
        .as_ordinary()
        .ok_or_else(|| ExecutionError::integrity("Stage N2A expected ordinary function"))?;
    let mir_fn = executable.function(fn_id)?;

    let mut parameters = Vec::with_capacity(ordinary.parameters.len());
    for (idx, &pid) in ordinary.parameters.iter().enumerate() {
        let param = program.parameter(pid);
        let ParameterType::Value(vt) = param.ty else {
            return Err(ExecutionError::integrity(
                "Stage N2A verified parameter in lower_function",
            ));
        };
        let ty = PlanTypeV2::from_value_type(vt).map_err(ExecutionError::integrity)?;
        tables.note_type(program, ty)?;
        let index = u32::try_from(idx)
            .map_err(|_| ExecutionError::integrity("Stage N2A parameter index overflow"))?;
        parameters.push(PlanParamV2 {
            id: pid,
            index,
            name: param.name.clone(),
            ty,
        });
    }

    let mut locals = Vec::new();
    for local in program.locals().iter().filter(|l| l.function == fn_id) {
        let ty = PlanTypeV2::from_value_type(local.ty).map_err(ExecutionError::integrity)?;
        tables.note_type(program, ty)?;
        locals.push(PlanLocalV2 {
            id: local.id,
            name: local.name.clone(),
            mutable: local.mutable,
            ty,
        });
    }

    let return_type = match ordinary.return_type {
        Some(vt) => {
            let ty = PlanTypeV2::from_value_type(vt).map_err(ExecutionError::integrity)?;
            tables.note_type(program, ty)?;
            Some(ty)
        }
        None => None,
    };

    let mut builder = FunctionBuilder {
        program,
        tables,
        temps: Vec::new(),
        short_circuit_slots: Vec::new(),
        blocks: Vec::new(),
    };

    let mir_block_count = mir_fn.blocks().len();
    let mut mir_block_entries = Vec::with_capacity(mir_block_count);
    for (bb_id, _) in mir_fn.blocks() {
        mir_block_entries.push(builder.reserve_block(bb_id, true)?);
    }
    let entry_block = mir_block_entries[mir_fn.entry().0];

    for (bb_id, mir_block) in mir_fn.blocks() {
        let mut cur_block = mir_block_entries[bb_id.0];

        for stmt in mir_block.statements() {
            match stmt {
                Statement::Let {
                    local,
                    initializer,
                    span,
                } => {
                    let site = builder.op_stop_site(*span)?;
                    builder.push_op(cur_block, PlanOpV2::ChargeFuel { units: 1, site });
                    let src =
                        builder.lower_expr(fn_id, bb_id, &mut cur_block, initializer, 1, *span)?;
                    builder.push_op(
                        cur_block,
                        PlanOpV2::WriteLocal {
                            local: *local,
                            src,
                            is_init: true,
                        },
                    );
                }
                Statement::Assign { local, value, span } => {
                    let site = builder.op_stop_site(*span)?;
                    builder.push_op(cur_block, PlanOpV2::ChargeFuel { units: 1, site });
                    let src = builder.lower_expr(fn_id, bb_id, &mut cur_block, value, 1, *span)?;
                    builder.push_op(
                        cur_block,
                        PlanOpV2::WriteLocal {
                            local: *local,
                            src,
                            is_init: false,
                        },
                    );
                }
                Statement::CopyFieldAssign {
                    owner,
                    record,
                    field,
                    value,
                    span,
                    ..
                } => {
                    builder.tables.note_record(program, *record)?;
                    let site = builder.op_stop_site(*span)?;
                    builder.push_op(cur_block, PlanOpV2::ChargeFuel { units: 1, site });
                    let src = builder.lower_expr(fn_id, bb_id, &mut cur_block, value, 1, *span)?;
                    builder.push_op(
                        cur_block,
                        PlanOpV2::WriteField {
                            owner: *owner,
                            record: *record,
                            field: *field,
                            src,
                        },
                    );
                }
                Statement::CopyReferenceFieldAssign {
                    reference,
                    record,
                    field,
                    value,
                    span,
                    ..
                } => {
                    builder.tables.note_record(program, *record)?;
                    let site = builder.op_stop_site(*span)?;
                    builder.push_op(cur_block, PlanOpV2::ChargeFuel { units: 1, site });
                    let src = builder.lower_expr(fn_id, bb_id, &mut cur_block, value, 1, *span)?;
                    builder.push_op(
                        cur_block,
                        PlanOpV2::WriteRefField {
                            reference: *reference,
                            record: *record,
                            field: *field,
                            src,
                        },
                    );
                }
                Statement::DerefAssign {
                    reference,
                    value,
                    span,
                } => {
                    let referent = builder.place_referent(fn_id, *reference)?;
                    let site = builder.op_stop_site(*span)?;
                    builder.push_op(cur_block, PlanOpV2::ChargeFuel { units: 1, site });
                    let src = builder.lower_expr(fn_id, bb_id, &mut cur_block, value, 1, *span)?;
                    builder.push_op(
                        cur_block,
                        PlanOpV2::DerefWrite {
                            reference: *reference,
                            referent,
                            src,
                        },
                    );
                }
                Statement::CallNoValue {
                    function: callee,
                    arguments,
                    span,
                } => {
                    let site = builder.op_stop_site(*span)?;
                    builder.push_op(cur_block, PlanOpV2::ChargeFuel { units: 1, site });
                    let mut arg_temps = Vec::with_capacity(arguments.len());
                    for arg in arguments {
                        let temp =
                            builder.lower_expr(fn_id, bb_id, &mut cur_block, arg, 1, *span)?;
                        arg_temps.push(temp);
                    }
                    // `Statement::CallNoValue` pushes `Action::Invoke` with `expression: None`.
                    builder.push_op(cur_block, PlanOpV2::ChargeFuel { units: 1, site });
                    builder.push_op(cur_block, PlanOpV2::CheckCallDepth { site });
                    let call_row =
                        BowfinCallSiteV2::new(*callee, *span).map_err(ExecutionError::integrity)?;
                    let call_site = builder.tables.intern_call_site(call_row)?;
                    builder.push_op(
                        cur_block,
                        PlanOpV2::CallVoid {
                            callee: *callee,
                            args: arg_temps,
                            call_site,
                        },
                    );
                }
                Statement::BindResult { .. } | Statement::ReplaceOwned { .. } => {
                    return Err(ExecutionError::integrity(
                        "Stage N2A inadmissible statement reached plan::lower_plan",
                    ));
                }
            }
        }

        let term_span = executable.origin(fn_id, bb_id)?.span;
        let term_site = builder.op_stop_site(term_span)?;
        builder.push_op(
            cur_block,
            PlanOpV2::ChargeFuel {
                units: 1,
                site: term_site,
            },
        );

        match mir_block.terminator() {
            Terminator::Goto { target } => {
                let plan_target = mir_block_entries[target.0];
                builder.finish_block(
                    cur_block,
                    PlanTerminatorV2::Goto {
                        target: plan_target,
                    },
                )?;
            }
            Terminator::Branch {
                condition,
                then_target,
                else_target,
            } => {
                let cond =
                    builder.lower_expr(fn_id, bb_id, &mut cur_block, condition, 1, term_span)?;
                builder.finish_block(
                    cur_block,
                    PlanTerminatorV2::Branch {
                        cond,
                        then_target: mir_block_entries[then_target.0],
                        else_target: mir_block_entries[else_target.0],
                    },
                )?;
            }
            Terminator::Return { value } => {
                let val = builder.lower_expr(fn_id, bb_id, &mut cur_block, value, 1, term_span)?;
                builder.finish_block(cur_block, PlanTerminatorV2::ReturnValue { value: val })?;
            }
            Terminator::ReturnNoValue => {
                builder.finish_block(cur_block, PlanTerminatorV2::ReturnVoid)?;
            }
            Terminator::Match { .. }
            | Terminator::Propagate { .. }
            | Terminator::ForwardError { .. } => {
                return Err(ExecutionError::integrity(
                    "Stage N2A inadmissible terminator reached plan::lower_plan",
                ));
            }
        }
    }

    let mut blocks = Vec::with_capacity(builder.blocks.len());
    for b in builder.blocks {
        let terminator = b
            .terminator
            .ok_or_else(|| ExecutionError::integrity("Stage N2A unfinished plan block"))?;
        blocks.push(PlanBlockV2 {
            id: b.id,
            mir_block: b.mir_block,
            is_mir_entry: b.is_mir_entry,
            ops: b.ops,
            terminator,
        });
    }

    Ok(PlanFunctionV2 {
        id: fn_id,
        name: ordinary.name.clone(),
        symbol: function_symbol(fn_id),
        args_symbol: args_type_symbol(fn_id),
        ret_symbol: ret_type_symbol(fn_id),
        span: ordinary.span,
        parameters,
        locals,
        return_type,
        temps: builder.temps,
        short_circuit_slots: builder.short_circuit_slots,
        entry_block,
        mir_block_entries,
        blocks,
    })
}
