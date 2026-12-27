// Concrete A-Normal Form (NativePlanV2) lowering from admitted approved MIR.
//
// NativePlanV2 makes written evaluation order, short-circuit control flow,
// tagged two-payload Result construction and dispatch, or return error
// propagation, whole-record ReplaceOwned replacement, Stage N2B-2a linear
// Sensor Resource moves, lexical and parameter cleanup::Flow release schedules,
// temporary region accounting, sensor-demo TrustedCall operations, logical-fuel
// debits, call and expression depth checks, 128-bit range checks, and static
// rodata metadata tables completely explicit so Direct LLVM and Restricted C17
// emitters perform zero semantic inference.
//
// Per TC-001 (scripts/verify-rustc-164250.py), all NativePlanV2 structs and
// enums are concrete types with zero generic bounds.

use std::collections::BTreeSet;

use crate::execution::{CheckedExecutable, ExecutionError};
use crate::hir::{
    self, BinaryOp, BorrowKind, ExprKind, ExprType, FieldId, FunctionId, LocalId, ParameterId,
    ParameterType, Place, RangeTypeId, RecordId, ReferentType, ResourceTypeId, ResultTag,
    ResultTypeId, TypedExpr, UnaryOp, ValueType,
};
use crate::lexer::Span;
use crate::mir::temporaries::{Destination as TempDestination, Flow as TempFlow, Point, SiteId};
use crate::mir::{BasicBlockId, MirFunction, Statement, Terminator};
use crate::trusted::Binding;

use super::abi::{
    args_type_symbol, compute_result_abi_layout, encode_grants_mask, encode_sensor_scenario,
    encode_trusted_binding, function_symbol, result_type_symbol, ret_type_symbol, BowfinCallSiteV2,
    BowfinStopSiteV2, BowfinTrustedInvocationMetaV2, NativeTarget, BOWFIN_ABI_V2_VERSION,
    MAX_ROOT_RET_BYTES, NO_SITE_ID,
};
use super::admit::{compute_owned_value_abi_layout, AdmittedProgramV2};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(in crate::execution) struct PlanBlockId(pub(in crate::execution) u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(in crate::execution) struct TempId(pub(in crate::execution) u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(in crate::execution) struct ShortCircuitSlotId(pub(in crate::execution) u32);

// Function-local stack slot holding an evaluated Result scrutinee across a
// Match or Propagate BranchResult edge into BindResult or ForwardError.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(in crate::execution) struct ResultScrutineeSlotId(pub(in crate::execution) u32);

// Function-local 32-bit counter tracking dynamically registered Result or
// Resource temporaries inside one MIR temporary RegionId so retirement charges
// match Machine::temporary_retire across short-circuit branches.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(in crate::execution) struct TempRegionCounterId(pub(in crate::execution) u32);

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
    Result(ResultTypeId),
    Resource(ResourceTypeId),
    SharedRef(ReferentType),
    MutableRef(ReferentType),
}

impl PlanTypeV2 {
    pub(in crate::execution) fn from_value_type(ty: ValueType) -> Result<Self, &'static str> {
        match ty {
            ValueType::Bool => Ok(Self::Bool),
            ValueType::Range(id) => Ok(Self::Range(id)),
            ValueType::Record(id) => Ok(Self::Record(id)),
            ValueType::Result(id) => Ok(Self::Result(id)),
            ValueType::Resource(id) => Ok(Self::Resource(id)),
            ValueType::SharedRef(r) => Ok(Self::SharedRef(r)),
            ValueType::MutableRef(r) => {
                if matches!(r, ReferentType::Resource(_)) {
                    return Err("Stage N2B-2a forbids mutable Resource references");
                }
                Ok(Self::MutableRef(r))
            }
        }
    }

    pub(in crate::execution) fn from_expr_type(ty: ExprType) -> Result<Self, &'static str> {
        match ty {
            ExprType::Bool => Ok(Self::Bool),
            ExprType::IntegerLiteral => Ok(Self::IntLiteral),
            ExprType::Range(id) => Ok(Self::Range(id)),
            ExprType::Record(id) => Ok(Self::Record(id)),
            ExprType::Result(id) => Ok(Self::Result(id)),
            ExprType::Resource(id) => Ok(Self::Resource(id)),
            ExprType::SharedRef(r) => Ok(Self::SharedRef(r)),
            ExprType::MutableRef(r) => {
                if matches!(r, ReferentType::Resource(_)) {
                    return Err("Stage N2B-2a forbids mutable Resource references");
                }
                Ok(Self::MutableRef(r))
            }
        }
    }
}

// Check whether ty participates in Stage N2B-2a linear resource custody and
// lexical/parameter cleanup::Flow (either a direct Sensor handle or a Result
// wrapping a Sensor handle).
pub(in crate::execution) fn plan_type_is_resource_bearing(
    executable: &CheckedExecutable,
    ty: PlanTypeV2,
) -> bool {
    match ty {
        PlanTypeV2::Resource(_) => true,
        PlanTypeV2::Result(res_id) => executable
            .result_plans
            .get(res_id.0)
            .is_some_and(hir::results::VariantPlan::bearing),
        _ => false,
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

// Canonical two-payload tagged Result struct descriptor emitted in strict
// topological ResultTypeId order so nested payload types are always declared
// before outer Result containers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::execution) struct PlanResultDeclV2 {
    pub(in crate::execution) id: ResultTypeId,
    pub(in crate::execution) symbol: String,
    pub(in crate::execution) ok_ty: PlanTypeV2,
    pub(in crate::execution) err_ty: PlanTypeV2,
    pub(in crate::execution) byte_size: u32,
    pub(in crate::execution) align: u32,
    pub(in crate::execution) ok_offset: u32,
    pub(in crate::execution) err_offset: u32,
}

// Static trusted profile and invocation table metadata emitted into
// BowfinModuleMetaV2 when executable carries an approved sensor-demo profile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::execution) struct PlanTrustedProfileV2 {
    pub(in crate::execution) sensor_type: ResourceTypeId,
    pub(in crate::execution) default_scenario: u32,
    pub(in crate::execution) default_grants_mask: u32,
    pub(in crate::execution) default_sensor_limit: u32,
    pub(in crate::execution) program_trusted_invocation_count: u32,
    pub(in crate::execution) invocations: Vec<BowfinTrustedInvocationMetaV2>,
}

// Lexical cleanup scope descriptor recording the resource-bearing LocalIds in
// reverse initialization (LIFO cleanup) order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::execution) struct PlanCleanupScopeDeclV2 {
    pub(in crate::execution) scope_id: u32,
    pub(in crate::execution) owners_lifo: Vec<LocalId>,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution) struct ResultScrutineeSlotDeclV2 {
    pub(in crate::execution) id: ResultScrutineeSlotId,
    pub(in crate::execution) result: ResultTypeId,
    pub(in crate::execution) span: Span,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution) struct TempRegionCounterDeclV2 {
    pub(in crate::execution) id: TempRegionCounterId,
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
    // Move ownership out of a resource-bearing local or parameter slot,
    // zeroing Sensor handle slots (0) or marking resource-bearing Result slots
    // transferred (1) so lexical and parameter cleanup sees Slot::Transferred.
    MovePlace {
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
    ConstructRecord {
        dst: TempId,
        record: RecordId,
        fields_in_decl_order: Vec<(FieldId, TempId)>,
    },
    ConstructResult {
        dst: TempId,
        result: ResultTypeId,
        tag: ResultTag,
        payload: TempId,
    },
    CallValue {
        dst: TempId,
        callee: FunctionId,
        args: Vec<TempId>,
        call_site: CallSiteId,
        invoke_site: StopSiteId,
    },
    CallVoid {
        callee: FunctionId,
        args: Vec<TempId>,
        call_site: CallSiteId,
        invoke_site: StopSiteId,
    },
    // Approved sensor-demo SensorOpenV1 acquisition call.
    TrustedOpen {
        dst: TempId,
        ordinal: u32,
        result: ResultTypeId,
        call_site: StopSiteId,
    },
    // Approved sensor-demo SensorReadV1 shared-reference observation call.
    TrustedRead {
        dst: TempId,
        ordinal: u32,
        result: ResultTypeId,
        sensor_ref: TempId,
        call_site: StopSiteId,
    },
    // Approved sensor-demo SensorFinishV1 consuming completion call.
    TrustedFinish {
        dst: TempId,
        ordinal: u32,
        result: ResultTypeId,
        sensor: TempId,
        call_site: StopSiteId,
        cleanup_site: StopSiteId,
        deliver_site: StopSiteId,
    },
    WriteLocal {
        local: LocalId,
        src: TempId,
        is_init: bool,
    },
    ReplaceOwnedRecord {
        local: LocalId,
        record: RecordId,
        src: TempId,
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
    WriteResultScrutineeSlot {
        slot: ResultScrutineeSlotId,
        result: ResultTypeId,
        src: TempId,
    },
    BindResultPayload {
        local: LocalId,
        slot: ResultScrutineeSlotId,
        result: ResultTypeId,
        tag: ResultTag,
    },
    ForwardResultError {
        dst: TempId,
        slot: ResultScrutineeSlotId,
        inner: ResultTypeId,
        outer: ResultTypeId,
    },
    // Clear per-local initialization flags upon entering a resource-owning
    // lexical scope activation (including re-entrant loop-body scopes).
    EnterCleanupScope {
        scope_id: u32,
    },
    // Mark a resource-bearing local initialized in its lexical cleanup scope
    // after Machine::cleanup_initialized charges its 1-unit registration debit.
    MarkCleanupOwnerInit {
        local: LocalId,
    },
    // Run Machine::cleanup_owner on a lexical local if it was initialized in
    // the exiting scope activation.
    CleanupLocalOwner {
        local: LocalId,
        site: StopSiteId,
    },
    // Run Machine::cleanup_owner on a resource-bearing function parameter in
    // exact cleanup::Flow::parameters order during return completion.
    CleanupParamOwner {
        param: ParameterId,
        site: StopSiteId,
    },
    ResetTempRegionCounter {
        counter: TempRegionCounterId,
    },
    IncrementTempRegionCounter {
        counter: TempRegionCounterId,
    },
    RetireTempRegionOwners {
        counter: TempRegionCounterId,
        site: StopSiteId,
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
    BranchResult {
        slot: ResultScrutineeSlotId,
        result: ResultTypeId,
        ok_target: PlanBlockId,
        error_target: PlanBlockId,
    },
    ReturnValue {
        value: TempId,
        site: StopSiteId,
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
    pub(in crate::execution) has_resource_custody_frame: bool,
    pub(in crate::execution) cleanup_scopes: Vec<PlanCleanupScopeDeclV2>,
    pub(in crate::execution) cleanup_params_lifo: Vec<ParameterId>,
    pub(in crate::execution) temps: Vec<PlanTempDeclV2>,
    pub(in crate::execution) short_circuit_slots: Vec<ShortCircuitSlotDeclV2>,
    pub(in crate::execution) result_scrutinee_slots: Vec<ResultScrutineeSlotDeclV2>,
    pub(in crate::execution) temp_region_counters: Vec<TempRegionCounterDeclV2>,
    pub(in crate::execution) entry_block: PlanBlockId,
    pub(in crate::execution) mir_block_entries: Vec<PlanBlockId>,
    pub(in crate::execution) blocks: Vec<PlanBlockV2>,
}

// Root invocation preflight matching Machine::start(entry) -> enter(entry, 0).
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
    pub(in crate::execution) trusted_profile: Option<PlanTrustedProfileV2>,
    pub(in crate::execution) ranges: Vec<PlanRangeDeclV2>,
    pub(in crate::execution) records: Vec<PlanRecordDeclV2>,
    pub(in crate::execution) results: Vec<PlanResultDeclV2>,
    pub(in crate::execution) stop_sites: Vec<BowfinStopSiteV2>,
    pub(in crate::execution) call_sites: Vec<BowfinCallSiteV2>,
    pub(in crate::execution) functions: Vec<PlanFunctionV2>,
}

struct ModuleTables {
    range_ids: BTreeSet<usize>,
    record_ids: BTreeSet<usize>,
    result_ids: BTreeSet<usize>,
    stop_sites: Vec<BowfinStopSiteV2>,
    call_sites: Vec<BowfinCallSiteV2>,
}

impl ModuleTables {
    fn new() -> Self {
        Self {
            range_ids: BTreeSet::new(),
            record_ids: BTreeSet::new(),
            result_ids: BTreeSet::new(),
            stop_sites: Vec::new(),
            call_sites: Vec::new(),
        }
    }

    fn note_type(
        &mut self,
        executable: &CheckedExecutable,
        ty: PlanTypeV2,
    ) -> Result<(), ExecutionError> {
        let program = &executable.program;
        match ty {
            PlanTypeV2::Bool | PlanTypeV2::IntLiteral => {}
            PlanTypeV2::Range(rid) => {
                self.range_ids.insert(rid.0);
            }
            PlanTypeV2::Record(rec_id) => {
                self.note_record(program, rec_id)?;
            }
            PlanTypeV2::Result(res_id) => {
                self.note_result(executable, res_id, 0)?;
            }
            PlanTypeV2::Resource(res_ty) => {
                let valid = executable
                    .trusted
                    .as_ref()
                    .is_some_and(|approved| approved.catalog.sensor == res_ty);
                if !valid {
                    return Err(ExecutionError::integrity(
                        "Stage N2B-2a plan encountered unapproved ResourceTypeId",
                    ));
                }
            }
            PlanTypeV2::SharedRef(r) => match r {
                ReferentType::Bool => {}
                ReferentType::Range(rid) => {
                    self.range_ids.insert(rid.0);
                }
                ReferentType::Record(rec_id) => {
                    self.note_record(program, rec_id)?;
                }
                ReferentType::Resource(res_ty) => {
                    let valid = executable
                        .trusted
                        .as_ref()
                        .is_some_and(|approved| approved.catalog.sensor == res_ty);
                    if !valid {
                        return Err(ExecutionError::integrity(
                            "Stage N2B-2a plan encountered unapproved &Resource referent",
                        ));
                    }
                }
            },
            PlanTypeV2::MutableRef(r) => match r {
                ReferentType::Bool => {}
                ReferentType::Range(rid) => {
                    self.range_ids.insert(rid.0);
                }
                ReferentType::Record(rec_id) => {
                    self.note_record(program, rec_id)?;
                }
                ReferentType::Resource(_) => {
                    return Err(ExecutionError::integrity(
                        "Stage N2B-2a forbids mutable Resource references",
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
            .ok_or_else(|| ExecutionError::integrity("Stage N2B-2a unknown RecordId"))?;
        let byte_size = rec
            .fields
            .len()
            .checked_mul(8)
            .and_then(|n| u32::try_from(n).ok())
            .ok_or_else(|| ExecutionError::integrity("Stage N2B-2a record byte size overflow"))?;
        if byte_size == 0 || byte_size > MAX_ROOT_RET_BYTES {
            return Err(ExecutionError::integrity(
                "Stage N2B-2a record exceeds 4096-byte native ABI ceiling",
            ));
        }
        for &fid in &rec.fields {
            let field = program
                .fields()
                .get(fid.0)
                .filter(|f| f.id == fid && f.record == rec_id)
                .ok_or_else(|| ExecutionError::integrity("Stage N2B-2a unknown FieldId"))?;
            let ValueType::Range(rid) = field.ty else {
                return Err(ExecutionError::integrity(
                    "Stage N2B-2a non-range record field in plan",
                ));
            };
            self.range_ids.insert(rid.0);
        }
        Ok(())
    }

    fn note_result(
        &mut self,
        executable: &CheckedExecutable,
        res_id: ResultTypeId,
        depth: usize,
    ) -> Result<(), ExecutionError> {
        if depth >= hir::results::MAX_RESULT_DEPTH {
            return Err(ExecutionError::integrity(
                "Stage N2B-2a Result nesting exceeds MAX_RESULT_DEPTH",
            ));
        }
        let program = &executable.program;
        let res_decl = program
            .result_type(res_id)
            .ok_or_else(|| ExecutionError::integrity("Stage N2B-2a unknown ResultTypeId"))?;
        for payload in [res_decl.success, res_decl.failure] {
            if let ValueType::Result(child) = payload {
                if child.0 >= res_id.0 {
                    return Err(ExecutionError::integrity(
                        "Stage N2B-2a non-topological ResultTypeId cycle",
                    ));
                }
                self.note_result(executable, child, depth + 1)?;
            } else {
                let pty =
                    PlanTypeV2::from_value_type(payload).map_err(ExecutionError::integrity)?;
                self.note_type(executable, pty)?;
            }
        }
        self.result_ids.insert(res_id.0);
        Ok(())
    }

    fn intern_stop_site(&mut self, row: BowfinStopSiteV2) -> Result<StopSiteId, ExecutionError> {
        if let Some(pos) = self.stop_sites.iter().position(|existing| *existing == row) {
            let id = u32::try_from(pos)
                .map_err(|_| ExecutionError::integrity("Stage N2B-2a stop_sites overflow"))?;
            return Ok(StopSiteId(id));
        }
        let id = u32::try_from(self.stop_sites.len())
            .map_err(|_| ExecutionError::integrity("Stage N2B-2a stop_sites overflow"))?;
        self.stop_sites.push(row);
        Ok(StopSiteId(id))
    }

    fn intern_call_site(&mut self, row: BowfinCallSiteV2) -> Result<CallSiteId, ExecutionError> {
        if let Some(pos) = self.call_sites.iter().position(|existing| *existing == row) {
            let id = u32::try_from(pos)
                .map_err(|_| ExecutionError::integrity("Stage N2B-2a call_sites overflow"))?;
            return Ok(CallSiteId(id));
        }
        let id = u32::try_from(self.call_sites.len())
            .map_err(|_| ExecutionError::integrity("Stage N2B-2a call_sites overflow"))?;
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
    executable: &'a CheckedExecutable,
    program: &'a hir::Program,
    tables: &'m mut ModuleTables,
    cleanup_scopes: Vec<PlanCleanupScopeDeclV2>,
    cleanup_params_lifo: Vec<ParameterId>,
    temps: Vec<PlanTempDeclV2>,
    short_circuit_slots: Vec<ShortCircuitSlotDeclV2>,
    result_scrutinee_slots: Vec<ResultScrutineeSlotDeclV2>,
    temp_region_counters: Vec<TempRegionCounterDeclV2>,
    blocks: Vec<BlockBuilder>,
}

impl<'a, 'm> FunctionBuilder<'a, 'm> {
    fn reserve_block(
        &mut self,
        mir_block: BasicBlockId,
        is_mir_entry: bool,
    ) -> Result<PlanBlockId, ExecutionError> {
        let raw = u32::try_from(self.blocks.len())
            .map_err(|_| ExecutionError::integrity("Stage N2B-2a plan block overflow"))?;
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
        self.tables.note_type(self.executable, ty)?;
        let raw = u32::try_from(self.temps.len())
            .map_err(|_| ExecutionError::integrity("Stage N2B-2a plan temp overflow"))?;
        let id = TempId(raw);
        self.temps.push(PlanTempDeclV2 { id, ty, span });
        Ok(id)
    }

    fn alloc_sc_slot(&mut self, span: Span) -> Result<ShortCircuitSlotId, ExecutionError> {
        let raw = u32::try_from(self.short_circuit_slots.len())
            .map_err(|_| ExecutionError::integrity("Stage N2B-2a short-circuit slot overflow"))?;
        let id = ShortCircuitSlotId(raw);
        self.short_circuit_slots
            .push(ShortCircuitSlotDeclV2 { id, span });
        Ok(id)
    }

    fn alloc_result_scrutinee_slot(
        &mut self,
        result: ResultTypeId,
        span: Span,
    ) -> Result<ResultScrutineeSlotId, ExecutionError> {
        self.tables
            .note_type(self.executable, PlanTypeV2::Result(result))?;
        let raw = u32::try_from(self.result_scrutinee_slots.len()).map_err(|_| {
            ExecutionError::integrity("Stage N2B-2a Result scrutinee slot overflow")
        })?;
        let id = ResultScrutineeSlotId(raw);
        self.result_scrutinee_slots
            .push(ResultScrutineeSlotDeclV2 { id, result, span });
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
                "Stage N2B-2a plan block terminated twice",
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
                    .ok_or_else(|| ExecutionError::integrity("Stage N2B-2a invalid local place"))?
                    .ty
            }
            Place::Parameter(pid) => {
                let param = self
                    .program
                    .parameters()
                    .get(pid.0)
                    .filter(|p| p.id == pid && p.function == fn_id)
                    .ok_or_else(|| {
                        ExecutionError::integrity("Stage N2B-2a invalid parameter place")
                    })?;
                match param.ty {
                    ParameterType::Value(vt) => vt,
                    ParameterType::MutableRecord(_) | ParameterType::Range(_) => {
                        return Err(ExecutionError::integrity(
                            "Stage N2B-2a verified parameter in ordinary MIR",
                        ));
                    }
                }
            }
        };
        match vt {
            ValueType::SharedRef(r) | ValueType::MutableRef(r) => Ok(r),
            _ => Err(ExecutionError::integrity(
                "Stage N2B-2a expected reference place",
            )),
        }
    }

    // Emit the 1-unit fuel charges and per-owner LIFO cleanup operations for
    // lexical scope exits on a MIR block transition, matching
    // Machine::cleanup_exit when cleanup::Flow is present on mir_fn.
    fn emit_cleanup_exit(
        &mut self,
        mir_fn: &MirFunction,
        bb_id: BasicBlockId,
        cur_block: PlanBlockId,
    ) -> Result<Option<StopSiteId>, ExecutionError> {
        let Some(flow) = &mir_fn.cleanup else {
            return Ok(None);
        };
        let block_flow = flow
            .blocks
            .get(bb_id.0)
            .ok_or_else(|| ExecutionError::integrity("Stage N2B-2a missing cleanup block row"))?;
        if block_flow.exit.is_empty() {
            return Ok(None);
        }
        let exit_span = block_flow
            .exit_origin
            .ok_or_else(|| ExecutionError::integrity("Stage N2B-2a missing cleanup exit_origin"))?
            .span;
        let site = self.op_stop_site(exit_span)?;
        for scope_id in &block_flow.exit {
            self.push_op(cur_block, PlanOpV2::ChargeFuel { units: 1, site });
            let owners_lifo = self
                .cleanup_scopes
                .get(scope_id.0)
                .ok_or_else(|| ExecutionError::integrity("Stage N2B-2a cleanup ScopeId OOB"))?
                .owners_lifo
                .clone();
            for local in owners_lifo {
                self.push_op(cur_block, PlanOpV2::CleanupLocalOwner { local, site });
            }
        }
        Ok(Some(site))
    }

    // Emit lexical scope exit cleanup followed by parameter cleanup in exact
    // cleanup::Flow::parameters order on a returning terminator, returning the
    // active post-exit StopSiteId matching Machine::cleanup_return_protected.
    fn emit_return_cleanup(
        &mut self,
        mir_fn: &MirFunction,
        bb_id: BasicBlockId,
        default_term_site: StopSiteId,
        cur_block: PlanBlockId,
    ) -> Result<StopSiteId, ExecutionError> {
        let active_site = self
            .emit_cleanup_exit(mir_fn, bb_id, cur_block)?
            .unwrap_or(default_term_site);
        let params = self.cleanup_params_lifo.clone();
        for param in params {
            self.push_op(
                cur_block,
                PlanOpV2::CleanupParamOwner {
                    param,
                    site: active_site,
                },
            );
        }
        Ok(active_site)
    }

    // Emit Machine::cleanup_initialized (1-unit fuel charge + initialization
    // flag update) when (bb_id, stmt_idx) initializes a resource-bearing owner.
    fn emit_cleanup_owner_init_if_any(
        &mut self,
        mir_fn: &MirFunction,
        bb_id: BasicBlockId,
        stmt_idx: usize,
        expected_local: LocalId,
        cur_block: PlanBlockId,
    ) -> Result<(), ExecutionError> {
        let Some(flow) = &mir_fn.cleanup else {
            return Ok(());
        };
        let block_flow = flow
            .blocks
            .get(bb_id.0)
            .ok_or_else(|| ExecutionError::integrity("Stage N2B-2a missing cleanup block row"))?;
        let Some(init) = block_flow
            .initialize
            .iter()
            .find(|i| i.statement == stmt_idx)
        else {
            return Ok(());
        };
        if init.local != expected_local {
            return Err(ExecutionError::integrity(
                "Stage N2B-2a cleanup Initialization local mismatch",
            ));
        }
        let init_site = self.op_stop_site(init.origin.span)?;
        self.push_op(
            cur_block,
            PlanOpV2::ChargeFuel {
                units: 1,
                site: init_site,
            },
        );
        self.push_op(
            cur_block,
            PlanOpV2::MarkCleanupOwnerInit {
                local: expected_local,
            },
        );
        Ok(())
    }

    // Emit the post-evaluation Action::FinishTemporary sequence matching
    // Machine::temporary_finish -> Machine::temporary_retire -> temporary_end.
    fn emit_finish_temporary(
        &mut self,
        temp_flow: &TempFlow,
        point: &Point,
        push_op_span: Span,
        root_is_registered_temp: bool,
        cur_block: PlanBlockId,
    ) -> Result<(), ExecutionError> {
        if !point.complete {
            return Ok(());
        }
        let reg = temp_flow
            .regions
            .get(point.region.0)
            .ok_or_else(|| ExecutionError::integrity("Stage N2B-2a temporary region OOB"))?;
        let counter = TempRegionCounterId(
            u32::try_from(reg.id.0)
                .map_err(|_| ExecutionError::integrity("Stage N2B-2a region counter overflow"))?,
        );
        let push_site = self.op_stop_site(push_op_span)?;
        let retire_site = self.op_stop_site(reg.retirement.span)?;

        // 1. Machine::temporary_finish entry charge at push_op_span.
        self.push_op(
            cur_block,
            PlanOpV2::ChargeFuel {
                units: 1,
                site: push_site,
            },
        );
        // 2. Machine::pop_to -> temporary_take charge when the region produces a
        //    value and the root expression registered a Result or Resource temporary.
        if !matches!(reg.destination, TempDestination::NoValue(_)) && root_is_registered_temp {
            self.push_op(
                cur_block,
                PlanOpV2::ChargeFuel {
                    units: 1,
                    site: push_site,
                },
            );
        }
        // 3. Machine::temporary_retire entry charge (runs before updating origin).
        self.push_op(
            cur_block,
            PlanOpV2::ChargeFuel {
                units: 1,
                site: push_site,
            },
        );
        // 4. Dynamic loop retiring each registered temporary in this region.
        self.push_op(
            cur_block,
            PlanOpV2::RetireTempRegionOwners {
                counter,
                site: retire_site,
            },
        );
        // 5. Machine::temporary_retire exit charge at reg.retirement.span.
        self.push_op(
            cur_block,
            PlanOpV2::ChargeFuel {
                units: 1,
                site: retire_site,
            },
        );
        Ok(())
    }

    // Lower a single-root expression that may be governed by a MIR temporary
    // Point (SiteEval + optional FinishTemporary) or ordinary non-temporary Eval.
    #[allow(clippy::too_many_arguments)]
    fn lower_point_expr(
        &mut self,
        fn_id: FunctionId,
        mir_block: BasicBlockId,
        cur_block: &mut PlanBlockId,
        expr: &TypedExpr,
        base_op_span: Span,
        temp_flow: Option<&TempFlow>,
        point: Option<&Point>,
        override_push_span: Option<Span>,
    ) -> Result<TempId, ExecutionError> {
        if let (Some(tf), Some(p)) = (temp_flow, point) {
            let reg = tf
                .regions
                .get(p.region.0)
                .ok_or_else(|| ExecutionError::integrity("Stage N2B-2a temporary region OOB"))?;
            let counter =
                TempRegionCounterId(u32::try_from(reg.id.0).map_err(|_| {
                    ExecutionError::integrity("Stage N2B-2a region counter overflow")
                })?);
            if p.begin {
                // Machine::temporary_begin charges at the caller's current origin
                // before switching self.origin to reg.origin.
                let begin_site = self.op_stop_site(base_op_span)?;
                self.push_op(
                    *cur_block,
                    PlanOpV2::ChargeFuel {
                        units: 1,
                        site: begin_site,
                    },
                );
                self.push_op(*cur_block, PlanOpV2::ResetTempRegionCounter { counter });
            }
            let push_op_span = override_push_span.unwrap_or(if p.begin {
                reg.origin.span
            } else {
                base_op_span
            });
            let site_id = p.site.ok_or_else(|| {
                ExecutionError::integrity("Stage N2B-2a missing temporary root SiteId")
            })?;
            let val = self.lower_expr_at_site(
                fn_id,
                mir_block,
                cur_block,
                expr,
                1,
                push_op_span,
                tf,
                site_id,
            )?;
            let site_meta = tf
                .sites
                .get(site_id.0)
                .ok_or_else(|| ExecutionError::integrity("Stage N2B-2a temporary site OOB"))?;
            let root_is_registered_temp =
                site_meta.result_plan.is_some() || site_meta.plan.is_some();
            self.emit_finish_temporary(tf, p, push_op_span, root_is_registered_temp, *cur_block)?;
            Ok(val)
        } else {
            let op_span = override_push_span.unwrap_or(base_op_span);
            self.lower_expr_plain(fn_id, mir_block, cur_block, expr, 1, op_span)
        }
    }

    // Lower an expression under Action::Eval (no temporary custody site).
    fn lower_expr_plain(
        &mut self,
        fn_id: FunctionId,
        mir_block: BasicBlockId,
        cur_block: &mut PlanBlockId,
        expr: &TypedExpr,
        depth: u32,
        op_span: Span,
    ) -> Result<TempId, ExecutionError> {
        self.lower_expr_core(
            fn_id, mir_block, cur_block, expr, depth, op_span, None, None,
        )
    }

    // Lower an expression under Action::SiteEval (shifting active op_span to the
    // site origin and appending Action::RegisterTemporary when result_plan or
    // plan is set).
    #[allow(clippy::too_many_arguments)]
    fn lower_expr_at_site(
        &mut self,
        fn_id: FunctionId,
        mir_block: BasicBlockId,
        cur_block: &mut PlanBlockId,
        expr: &TypedExpr,
        depth: u32,
        parent_op_span: Span,
        temp_flow: &TempFlow,
        site_id: SiteId,
    ) -> Result<TempId, ExecutionError> {
        let site_meta = temp_flow
            .sites
            .get(site_id.0)
            .ok_or_else(|| ExecutionError::integrity("Stage N2B-2a temporary site OOB"))?;
        let active_op_span = site_meta.origin.span;
        let dst = self.lower_expr_core(
            fn_id,
            mir_block,
            cur_block,
            expr,
            depth,
            active_op_span,
            Some(temp_flow),
            Some(site_id),
        )?;
        if site_meta.result_plan.is_some() || site_meta.plan.is_some() {
            // Action::RegisterTemporary was pushed before Action::SiteEval, so it
            // charges at (parent_op_span, Some(expr.span)) and increments the
            // owning temporary region counter.
            let reg_site = self.expr_stop_site(parent_op_span, expr.span, None)?;
            let counter =
                TempRegionCounterId(u32::try_from(site_meta.region.0).map_err(|_| {
                    ExecutionError::integrity("Stage N2B-2a region counter overflow")
                })?);
            self.push_op(
                *cur_block,
                PlanOpV2::ChargeFuel {
                    units: 1,
                    site: reg_site,
                },
            );
            self.push_op(*cur_block, PlanOpV2::IncrementTempRegionCounter { counter });
        }
        Ok(dst)
    }

    #[allow(clippy::too_many_arguments)]
    fn lower_child_expr(
        &mut self,
        fn_id: FunctionId,
        mir_block: BasicBlockId,
        cur_block: &mut PlanBlockId,
        child_expr: &TypedExpr,
        depth: u32,
        active_op_span: Span,
        temp_flow: Option<&TempFlow>,
        parent_site: Option<SiteId>,
        child_idx: usize,
    ) -> Result<TempId, ExecutionError> {
        if let (Some(tf), Some(ps)) = (temp_flow, parent_site) {
            let child_site = tf
                .sites
                .get(ps.0)
                .and_then(|s| s.children.get(child_idx))
                .copied()
                .ok_or_else(|| ExecutionError::integrity("Stage N2B-2a missing child SiteId"))?;
            self.lower_expr_at_site(
                fn_id,
                mir_block,
                cur_block,
                child_expr,
                depth,
                active_op_span,
                tf,
                child_site,
            )
        } else {
            self.lower_expr_plain(
                fn_id,
                mir_block,
                cur_block,
                child_expr,
                depth,
                active_op_span,
            )
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn lower_expr_core(
        &mut self,
        fn_id: FunctionId,
        mir_block: BasicBlockId,
        cur_block: &mut PlanBlockId,
        expr: &TypedExpr,
        depth: u32,
        op_span: Span,
        temp_flow: Option<&TempFlow>,
        site_id: Option<SiteId>,
    ) -> Result<TempId, ExecutionError> {
        let expr_ty = PlanTypeV2::from_expr_type(expr.ty).map_err(ExecutionError::integrity)?;
        let site = self.expr_stop_site(op_span, expr.span, None)?;
        self.push_op(*cur_block, PlanOpV2::ChargeFuel { units: 1, site });
        self.push_op(*cur_block, PlanOpV2::CheckExprDepth { depth, site });

        let next_depth = depth
            .checked_add(1)
            .ok_or_else(|| ExecutionError::integrity("Stage N2B-2a expression depth overflow"))?;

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
                        "Stage N2B-2a FormedRangeLiteral lacks Range type",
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
                let op = if plan_type_is_resource_bearing(self.executable, expr_ty) {
                    PlanOpV2::MovePlace {
                        dst,
                        place: Place::Parameter(*pid),
                    }
                } else {
                    PlanOpV2::ReadPlace {
                        dst,
                        place: Place::Parameter(*pid),
                    }
                };
                self.push_op(*cur_block, op);
                Ok(dst)
            }
            ExprKind::Local(lid) => {
                let dst = self.alloc_temp(expr_ty, expr.span)?;
                let op = if plan_type_is_resource_bearing(self.executable, expr_ty) {
                    PlanOpV2::MovePlace {
                        dst,
                        place: Place::Local(*lid),
                    }
                } else {
                    PlanOpV2::ReadPlace {
                        dst,
                        place: Place::Local(*lid),
                    }
                };
                self.push_op(*cur_block, op);
                Ok(dst)
            }
            ExprKind::Borrow { kind, place } => {
                let referent = match expr.ty {
                    ExprType::SharedRef(r) | ExprType::MutableRef(r) => r,
                    _ => {
                        return Err(ExecutionError::integrity(
                            "Stage N2B-2a Borrow lacks reference type",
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
                if let (Some(tf), Some(ps)) = (temp_flow, site_id) {
                    if self.program.result_types().is_empty() {
                        return Err(ExecutionError::integrity(
                            "Stage N2B-2a unexpected temporary site without Result types",
                        ));
                    }
                    let parent_meta = tf
                        .sites
                        .get(ps.0)
                        .ok_or_else(|| ExecutionError::integrity("Stage N2B-2a parent site OOB"))?;
                    for (f_idx, init) in fields.iter().enumerate() {
                        let step_site = if f_idx == 0 {
                            self.expr_stop_site(op_span, expr.span, None)?
                        } else {
                            self.op_stop_site(fields[f_idx - 1].span)?
                        };
                        let child_site = *parent_meta.children.get(f_idx).ok_or_else(|| {
                            ExecutionError::integrity(
                                "Stage N2B-2a missing RecordConstruct child SiteId",
                            )
                        })?;
                        let child_meta = tf.sites.get(child_site.0).ok_or_else(|| {
                            ExecutionError::integrity("Stage N2B-2a child site OOB")
                        })?;
                        let child_counter = TempRegionCounterId(
                            u32::try_from(child_meta.region.0).map_err(|_| {
                                ExecutionError::integrity("Stage N2B-2a child counter overflow")
                            })?,
                        );
                        // 1. Action::ResultRecordNext charge.
                        self.push_op(
                            *cur_block,
                            PlanOpV2::ChargeFuel {
                                units: 1,
                                site: step_site,
                            },
                        );
                        // 2. Machine::temporary_begin charge (before switching origin to init.span).
                        self.push_op(
                            *cur_block,
                            PlanOpV2::ChargeFuel {
                                units: 1,
                                site: step_site,
                            },
                        );
                        self.push_op(
                            *cur_block,
                            PlanOpV2::ResetTempRegionCounter {
                                counter: child_counter,
                            },
                        );
                        // 3. Evaluate field initializer inside its child temporary region.
                        let temp = self.lower_expr_at_site(
                            fn_id,
                            mir_block,
                            cur_block,
                            &init.value,
                            next_depth,
                            init.span,
                            tf,
                            child_site,
                        )?;
                        // 4. Action::ResultRecordField -> Machine::temporary_retire.
                        let field_retire_site = self.op_stop_site(init.span)?;
                        self.push_op(
                            *cur_block,
                            PlanOpV2::ChargeFuel {
                                units: 1,
                                site: step_site,
                            },
                        );
                        self.push_op(
                            *cur_block,
                            PlanOpV2::RetireTempRegionOwners {
                                counter: child_counter,
                                site: field_retire_site,
                            },
                        );
                        self.push_op(
                            *cur_block,
                            PlanOpV2::ChargeFuel {
                                units: 1,
                                site: field_retire_site,
                            },
                        );
                        evaluated_written.push((init.field, temp));
                    }
                    let final_step_site = match fields.last() {
                        Some(last) => self.op_stop_site(last.span)?,
                        None => self.expr_stop_site(op_span, expr.span, None)?,
                    };
                    self.push_op(
                        *cur_block,
                        PlanOpV2::ChargeFuel {
                            units: 1,
                            site: final_step_site,
                        },
                    );
                } else {
                    for init in fields {
                        let temp = self.lower_expr_plain(
                            fn_id,
                            mir_block,
                            cur_block,
                            &init.value,
                            next_depth,
                            op_span,
                        )?;
                        evaluated_written.push((init.field, temp));
                    }
                }
                let rec_decl = self.program.record(*record);
                let mut fields_in_decl_order = Vec::with_capacity(rec_decl.fields.len());
                for &decl_field in &rec_decl.fields {
                    let &(_, temp) = evaluated_written
                        .iter()
                        .find(|&&(fid, _)| fid == decl_field)
                        .ok_or_else(|| {
                            ExecutionError::integrity(
                                "Stage N2B-2a missing record field initializer",
                            )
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
            ExprKind::ResultConstruct {
                result,
                tag,
                payload,
                ..
            } => {
                if temp_flow.is_none() || site_id.is_none() {
                    return Err(ExecutionError::integrity(
                        "Stage N2B-2a ResultConstruct requires approved temporary site",
                    ));
                }
                let payload_t = self.lower_child_expr(
                    fn_id, mir_block, cur_block, payload, next_depth, op_span, temp_flow, site_id,
                    0,
                )?;
                // Action::ResultComplete charges 1 fuel unit before detaching
                // payload, plus 1 fuel unit in pop_to -> temporary_take when the
                // payload itself is a nested Result or linear Resource temporary.
                self.push_op(*cur_block, PlanOpV2::ChargeFuel { units: 1, site });
                if matches!(payload.ty, ExprType::Result(_) | ExprType::Resource(_)) {
                    self.push_op(*cur_block, PlanOpV2::ChargeFuel { units: 1, site });
                }
                let dst = self.alloc_temp(PlanTypeV2::Result(*result), expr.span)?;
                self.push_op(
                    *cur_block,
                    PlanOpV2::ConstructResult {
                        dst,
                        result: *result,
                        tag: *tag,
                        payload: payload_t,
                    },
                );
                Ok(dst)
            }
            ExprKind::TrustedCall {
                operation,
                arguments,
            } => {
                let Some(active_site) = site_id else {
                    return Err(ExecutionError::integrity(
                        "Stage N2B-2a TrustedCall requires explicit temporary SiteId",
                    ));
                };
                let approved = self.executable.trusted.as_ref().ok_or_else(|| {
                    ExecutionError::integrity(
                        "Stage N2B-2a TrustedCall requires approved trusted profile",
                    )
                })?;
                // Machine::expression charges whole-program approved.invocations.len()
                // scan steps before evaluating TrustedCall arguments.
                for _ in 0..approved.invocations.len() {
                    self.push_op(*cur_block, PlanOpV2::ChargeFuel { units: 1, site });
                }

                let inv = approved
                    .invocations
                    .iter()
                    .find(|p| {
                        p.function == fn_id
                            && p.site == active_site
                            && p.operation == *operation
                            && p.source == expr.span
                    })
                    .ok_or_else(|| {
                        ExecutionError::integrity(
                            "Stage N2B-2a TrustedCall missing matching approved Invocation",
                        )
                    })?;
                let op_desc = approved.catalog.operation(*operation).ok_or_else(|| {
                    ExecutionError::integrity(
                        "Stage N2B-2a TrustedCall references unknown TrustedOperationId",
                    )
                })?;
                let ordinal = u32::try_from(inv.ordinal).map_err(|_| {
                    ExecutionError::integrity("Stage N2B-2a trusted ordinal overflow")
                })?;
                let result = inv.result;
                if expr_ty != PlanTypeV2::Result(result) {
                    return Err(ExecutionError::integrity(
                        "Stage N2B-2a TrustedCall result type mismatch",
                    ));
                }

                let mut arg_temps = Vec::with_capacity(arguments.len());
                for (a_idx, arg) in arguments.iter().enumerate() {
                    let temp = self.lower_child_expr(
                        fn_id, mir_block, cur_block, arg, next_depth, op_span, temp_flow, site_id,
                        a_idx,
                    )?;
                    arg_temps.push(temp);
                }

                let dst = self.alloc_temp(PlanTypeV2::Result(result), expr.span)?;
                match op_desc.binding {
                    Binding::SensorOpenV1 => {
                        if !arg_temps.is_empty() {
                            return Err(ExecutionError::integrity(
                                "Stage N2B-2a SensorOpenV1 expects zero arguments",
                            ));
                        }
                        self.push_op(
                            *cur_block,
                            PlanOpV2::TrustedOpen {
                                dst,
                                ordinal,
                                result,
                                call_site: site,
                            },
                        );
                    }
                    Binding::SensorReadV1 => {
                        if arg_temps.len() != 1 {
                            return Err(ExecutionError::integrity(
                                "Stage N2B-2a SensorReadV1 expects one &Sensor argument",
                            ));
                        }
                        self.push_op(
                            *cur_block,
                            PlanOpV2::TrustedRead {
                                dst,
                                ordinal,
                                result,
                                sensor_ref: arg_temps[0],
                                call_site: site,
                            },
                        );
                    }
                    Binding::SensorFinishV1 => {
                        if arg_temps.len() != 1 {
                            return Err(ExecutionError::integrity(
                                "Stage N2B-2a SensorFinishV1 expects one Sensor argument",
                            ));
                        }
                        let comp = inv.completion.as_ref().ok_or_else(|| {
                            ExecutionError::integrity(
                                "Stage N2B-2a SensorFinishV1 lacks CompletionPlan",
                            )
                        })?;
                        let cleanup_site =
                            self.expr_stop_site(comp.cleanup.span, inv.source, None)?;
                        let deliver_site =
                            self.expr_stop_site(comp.delivery.span, inv.source, None)?;
                        self.push_op(
                            *cur_block,
                            PlanOpV2::TrustedFinish {
                                dst,
                                ordinal,
                                result,
                                sensor: arg_temps[0],
                                call_site: site,
                                cleanup_site,
                                deliver_site,
                            },
                        );
                    }
                    Binding::SensorReleaseV1 => {
                        return Err(ExecutionError::integrity(
                            "Stage N2B-2a cleanup-only SensorReleaseV1 cannot appear as TrustedCall",
                        ));
                    }
                }
                Ok(dst)
            }
            ExprKind::Call {
                function: callee,
                arguments,
            } => {
                let mut arg_temps = Vec::with_capacity(arguments.len());
                for (a_idx, arg) in arguments.iter().enumerate() {
                    let temp = self.lower_child_expr(
                        fn_id, mir_block, cur_block, arg, next_depth, op_span, temp_flow, site_id,
                        a_idx,
                    )?;
                    arg_temps.push(temp);
                }
                // Action::Invoke preflight uses the caller's active op_span and
                // Some(expr.span) before entering the callee frame.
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
                        invoke_site: site,
                    },
                );
                Ok(dst)
            }
            ExprKind::Unary {
                op: UnaryOp::Not,
                operand,
            } => {
                let op_temp = self.lower_child_expr(
                    fn_id, mir_block, cur_block, operand, next_depth, op_span, temp_flow, site_id,
                    0,
                )?;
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
                let left_t = self.lower_child_expr(
                    fn_id, mir_block, cur_block, left, next_depth, op_span, temp_flow, site_id, 0,
                )?;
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

                // Short-circuited arm: zero fuel or depth charges, matching
                // Action::ShortCircuit and Action::SiteShortCircuit.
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
                let right_t = self.lower_child_expr(
                    fn_id,
                    mir_block,
                    &mut rhs_cur,
                    right,
                    next_depth,
                    op_span,
                    temp_flow,
                    site_id,
                    1,
                )?;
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
                let left_t = self.lower_child_expr(
                    fn_id, mir_block, cur_block, left, next_depth, op_span, temp_flow, site_id, 0,
                )?;
                let right_t = self.lower_child_expr(
                    fn_id, mir_block, cur_block, right, next_depth, op_span, temp_flow, site_id, 1,
                )?;
                let ExprType::Range(range) = expr.ty else {
                    return Err(ExecutionError::integrity(
                        "Stage N2B-2a Add lacks Range result type",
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
                let left_t = self.lower_child_expr(
                    fn_id, mir_block, cur_block, left, next_depth, op_span, temp_flow, site_id, 0,
                )?;
                let right_t = self.lower_child_expr(
                    fn_id, mir_block, cur_block, right, next_depth, op_span, temp_flow, site_id, 1,
                )?;
                let ExprType::Range(range) = expr.ty else {
                    return Err(ExecutionError::integrity(
                        "Stage N2B-2a Subtract lacks Range result type",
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
                let left_t = self.lower_child_expr(
                    fn_id, mir_block, cur_block, left, next_depth, op_span, temp_flow, site_id, 0,
                )?;
                let right_t = self.lower_child_expr(
                    fn_id, mir_block, cur_block, right, next_depth, op_span, temp_flow, site_id, 1,
                )?;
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
            ExprKind::IfValue { .. } | ExprKind::FieldAccess(_) | ExprKind::OldField(_) => {
                Err(ExecutionError::integrity(
                    "Stage N2B-2a inadmissible expression reached plan::lower_plan",
                ))
            }
        }
    }
}

// Lower an admitted program to NativePlanV2 using the default Target #1
// x86_64-unknown-linux-gnu descriptor so existing Linux builds stay byte-identical.
#[cfg_attr(not(test), allow(dead_code))]
pub(in crate::execution) fn lower_plan(
    admitted: &AdmittedProgramV2<'_>,
) -> Result<NativePlanV2, ExecutionError> {
    lower_plan_for_target(admitted, NativeTarget::X86_64UnknownLinuxGnu)
}

// Lower an admitted program to NativePlanV2 stamped with the canonical target
// triple and verified LLVM 18.1.7 datalayout owned by target.
pub(in crate::execution) fn lower_plan_for_target(
    admitted: &AdmittedProgramV2<'_>,
    target: NativeTarget,
) -> Result<NativePlanV2, ExecutionError> {
    let executable = admitted.executable();
    let program = &executable.program;
    let contract = admitted.contract();
    let entry = admitted.entry();

    // Fail closed at plan time if the root entry return value is a live
    // Resource or exceeds the 4096-byte fixed stack return buffer.
    if let Some(root_ret_ty) = program
        .function(entry)
        .as_ordinary()
        .and_then(|f| f.return_type)
    {
        if matches!(root_ret_ty, ValueType::Resource(_)) {
            return Err(ExecutionError::integrity(
                "Stage N2B-2a root entry cannot return a live Resource",
            ));
        }
        let Some((ret_bytes, _)) = compute_owned_value_abi_layout(executable, root_ret_ty, 0)
        else {
            return Err(ExecutionError::integrity(
                "Stage N2B-2a root return type exceeds 4096-byte native ABI ceiling",
            ));
        };
        if ret_bytes == 0 || ret_bytes > MAX_ROOT_RET_BYTES {
            return Err(ExecutionError::integrity(
                "Stage N2B-2a root return byte width outside 1..=4096 bounds",
            ));
        }
    }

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

    let closure = contract.functions();
    let mut functions = Vec::with_capacity(closure.len());
    for &fn_id in closure {
        functions.push(lower_function(executable, fn_id, &mut tables)?);
    }

    let trusted_profile = if let Some(approved) = &executable.trusted {
        let default_scenario = encode_sensor_scenario(approved.catalog.selection.scenario());
        let default_grants_mask = encode_grants_mask(approved.catalog.selection.grants());
        let default_sensor_limit = u32::try_from(approved.catalog.selection.sensor_limit())
            .map_err(|_| ExecutionError::integrity("Stage N2B-2a sensor_limit overflow"))?;
        let program_trusted_invocation_count =
            u32::try_from(approved.invocations.len()).map_err(|_| {
                ExecutionError::integrity("Stage N2B-2a trusted invocation count overflow")
            })?;

        let mut invocations = Vec::with_capacity(approved.invocations.len());
        for inv in &approved.invocations {
            let ordinal = u32::try_from(inv.ordinal).map_err(|_| {
                ExecutionError::integrity("Stage N2B-2a invocation ordinal overflow")
            })?;
            let function_id = u32::try_from(inv.function.0).map_err(|_| {
                ExecutionError::integrity("Stage N2B-2a invocation function_id overflow")
            })?;
            let op_desc = approved.catalog.operation(inv.operation).ok_or_else(|| {
                ExecutionError::integrity("Stage N2B-2a missing invocation catalog operation")
            })?;
            let op_binding = encode_trusted_binding(op_desc.binding);
            let result_id = u32::try_from(inv.result.0).map_err(|_| {
                ExecutionError::integrity("Stage N2B-2a invocation result_id overflow")
            })?;

            let (call_stop_site_id, cleanup_stop_site_id, deliver_stop_site_id) =
                if closure.contains(&inv.function) {
                    tables.note_result(executable, inv.result, 0)?;
                    let mir_fn = executable.function(inv.function)?;
                    let tf = mir_fn.temporaries.as_ref().ok_or_else(|| {
                        ExecutionError::integrity(
                            "Stage N2B-2a closure function with TrustedCall lacks temporaries",
                        )
                    })?;
                    let site_meta = tf.sites.get(inv.site.0).ok_or_else(|| {
                        ExecutionError::integrity("Stage N2B-2a invocation SiteId OOB")
                    })?;
                    let call_row =
                        BowfinStopSiteV2::expression(site_meta.origin.span, inv.source, None)
                            .map_err(ExecutionError::integrity)?;
                    let call_id = tables.intern_stop_site(call_row)?.0;
                    if let Some(comp) = &inv.completion {
                        let clean_row =
                            BowfinStopSiteV2::expression(comp.cleanup.span, inv.source, None)
                                .map_err(ExecutionError::integrity)?;
                        let deliv_row =
                            BowfinStopSiteV2::expression(comp.delivery.span, inv.source, None)
                                .map_err(ExecutionError::integrity)?;
                        (
                            call_id,
                            tables.intern_stop_site(clean_row)?.0,
                            tables.intern_stop_site(deliv_row)?.0,
                        )
                    } else {
                        (call_id, NO_SITE_ID, NO_SITE_ID)
                    }
                } else {
                    // Invocations in functions unreachable from the admitted
                    // Contract closure retain their direct ordinal slot with
                    // NO_SITE_ID sentinels so plan.stop_sites contains zero
                    // unreferenced rows.
                    (NO_SITE_ID, NO_SITE_ID, NO_SITE_ID)
                };

            invocations.push(BowfinTrustedInvocationMetaV2 {
                ordinal,
                function_id,
                op_binding,
                result_id,
                call_stop_site_id,
                cleanup_stop_site_id,
                deliver_stop_site_id,
                reserved_pad: 0,
            });
        }

        Some(PlanTrustedProfileV2 {
            sensor_type: approved.catalog.sensor,
            default_scenario,
            default_grants_mask,
            default_sensor_limit,
            program_trusted_invocation_count,
            invocations,
        })
    } else {
        None
    };

    let mut ranges = Vec::with_capacity(tables.range_ids.len());
    for raw_id in &tables.range_ids {
        let range = program
            .ranges()
            .get(*raw_id)
            .filter(|r| r.id == RangeTypeId(*raw_id))
            .ok_or_else(|| ExecutionError::integrity("Stage N2B-2a missing RangeType"))?;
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
            .ok_or_else(|| ExecutionError::integrity("Stage N2B-2a missing Record"))?;
        let mut fields = Vec::with_capacity(rec.fields.len());
        for (idx, &fid) in rec.fields.iter().enumerate() {
            let field = program
                .fields()
                .get(fid.0)
                .filter(|f| f.id == fid && f.record == rec.id)
                .ok_or_else(|| ExecutionError::integrity("Stage N2B-2a missing Field"))?;
            let ValueType::Range(range) = field.ty else {
                return Err(ExecutionError::integrity(
                    "Stage N2B-2a non-range field in record table",
                ));
            };
            let decl_index = u32::try_from(idx)
                .map_err(|_| ExecutionError::integrity("Stage N2B-2a field index overflow"))?;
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

    // Build PlanResultDeclV2 rows in ascending topological ResultTypeId order.
    let mut results = Vec::with_capacity(tables.result_ids.len());
    for raw_id in &tables.result_ids {
        let res_id = ResultTypeId(*raw_id);
        let res_decl = program
            .result_type(res_id)
            .ok_or_else(|| ExecutionError::integrity("Stage N2B-2a missing ResultType"))?;
        let ok_ty =
            PlanTypeV2::from_value_type(res_decl.success).map_err(ExecutionError::integrity)?;
        let err_ty =
            PlanTypeV2::from_value_type(res_decl.failure).map_err(ExecutionError::integrity)?;
        let (ok_size, ok_align) = compute_owned_value_abi_layout(executable, res_decl.success, 0)
            .ok_or_else(|| {
            ExecutionError::integrity("Stage N2B-2a invalid Result success layout")
        })?;
        let (err_size, err_align) = compute_owned_value_abi_layout(executable, res_decl.failure, 0)
            .ok_or_else(|| {
                ExecutionError::integrity("Stage N2B-2a invalid Result failure layout")
            })?;
        let (byte_size, align, ok_offset, err_offset) =
            compute_result_abi_layout(ok_size, ok_align, err_size, err_align).ok_or_else(|| {
                ExecutionError::integrity(
                    "Stage N2B-2a Result layout exceeds 4096-byte native ABI ceiling",
                )
            })?;
        results.push(PlanResultDeclV2 {
            id: res_id,
            symbol: result_type_symbol(res_id),
            ok_ty,
            err_ty,
            byte_size,
            align,
            ok_offset,
            err_offset,
        });
    }

    Ok(NativePlanV2 {
        abi_version: BOWFIN_ABI_V2_VERSION,
        target_triple: target.triple().to_owned(),
        llvm_datalayout: target.llvm_datalayout().to_owned(),
        root,
        trusted_profile,
        ranges,
        records,
        results,
        stop_sites: tables.stop_sites,
        call_sites: tables.call_sites,
        functions,
    })
}

fn find_temp_point(
    temp_flow: Option<&TempFlow>,
    block: BasicBlockId,
    stmt: usize,
) -> Option<&Point> {
    temp_flow.and_then(|tf| {
        tf.points
            .iter()
            .find(|p| p.block == block && p.statement == stmt)
    })
}

fn lower_function(
    executable: &CheckedExecutable,
    fn_id: FunctionId,
    tables: &mut ModuleTables,
) -> Result<PlanFunctionV2, ExecutionError> {
    let program = &executable.program;
    let ordinary = program
        .function(fn_id)
        .as_ordinary()
        .ok_or_else(|| ExecutionError::integrity("Stage N2B-2a expected ordinary function"))?;
    let mir_fn = executable.function(fn_id)?;

    let mut parameters = Vec::with_capacity(ordinary.parameters.len());
    for (idx, &pid) in ordinary.parameters.iter().enumerate() {
        let param = program.parameter(pid);
        let ParameterType::Value(vt) = param.ty else {
            return Err(ExecutionError::integrity(
                "Stage N2B-2a verified parameter in lower_function",
            ));
        };
        let ty = PlanTypeV2::from_value_type(vt).map_err(ExecutionError::integrity)?;
        tables.note_type(executable, ty)?;
        let index = u32::try_from(idx)
            .map_err(|_| ExecutionError::integrity("Stage N2B-2a parameter index overflow"))?;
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
        tables.note_type(executable, ty)?;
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
            tables.note_type(executable, ty)?;
            Some(ty)
        }
        None => None,
    };

    let mut cleanup_scopes = Vec::new();
    let mut cleanup_params_lifo = Vec::new();
    let mut has_resource_custody_frame = false;
    if let Some(flow) = &mir_fn.cleanup {
        cleanup_scopes.reserve(flow.scopes.len());
        for (s_idx, scope) in flow.scopes.iter().enumerate() {
            let scope_id = u32::try_from(s_idx)
                .map_err(|_| ExecutionError::integrity("Stage N2B-2a cleanup ScopeId overflow"))?;
            let mut owners_lifo = Vec::new();
            for &owner_lid in scope.owners.iter().rev() {
                let Some(loc_decl) = locals.iter().find(|l| l.id == owner_lid) else {
                    return Err(ExecutionError::integrity(
                        "Stage N2B-2a cleanup scope owner missing from function locals",
                    ));
                };
                if plan_type_is_resource_bearing(executable, loc_decl.ty) {
                    owners_lifo.push(owner_lid);
                }
            }
            if !owners_lifo.is_empty() {
                has_resource_custody_frame = true;
            }
            cleanup_scopes.push(PlanCleanupScopeDeclV2 {
                scope_id,
                owners_lifo,
            });
        }
        cleanup_params_lifo.clone_from(&flow.parameters);
        if !cleanup_params_lifo.is_empty() || flow.protected_return {
            has_resource_custody_frame = true;
        }
        if has_resource_custody_frame && executable.trusted.is_none() {
            return Err(ExecutionError::integrity(
                "Stage N2B-2a resource custody frame without approved trusted profile",
            ));
        }
    }

    let mut temp_region_counters = Vec::new();
    if let Some(tf) = &mir_fn.temporaries {
        temp_region_counters.reserve(tf.regions.len());
        for (r_idx, reg) in tf.regions.iter().enumerate() {
            let id =
                TempRegionCounterId(u32::try_from(r_idx).map_err(|_| {
                    ExecutionError::integrity("Stage N2B-2a region counter overflow")
                })?);
            temp_region_counters.push(TempRegionCounterDeclV2 {
                id,
                span: reg.origin.span,
            });
        }
    }

    let mut builder = FunctionBuilder {
        executable,
        program,
        tables,
        cleanup_scopes: cleanup_scopes.clone(),
        cleanup_params_lifo: cleanup_params_lifo.clone(),
        temps: Vec::new(),
        short_circuit_slots: Vec::new(),
        result_scrutinee_slots: Vec::new(),
        temp_region_counters,
        blocks: Vec::new(),
    };

    let mir_block_count = mir_fn.blocks().len();
    let mut mir_block_entries = Vec::with_capacity(mir_block_count);
    for (bb_id, _) in mir_fn.blocks() {
        mir_block_entries.push(builder.reserve_block(bb_id, true)?);
    }
    let entry_block = mir_block_entries[mir_fn.entry().0];

    let mut dispatch_slots: Vec<Option<ResultScrutineeSlotId>> = vec![None; mir_block_count];
    let mut incoming_scrutinee_slots: Vec<Option<ResultScrutineeSlotId>> =
        vec![None; mir_block_count];
    for (bb_id, mir_block) in mir_fn.blocks() {
        let term_span = executable.origin(fn_id, bb_id)?.span;
        match mir_block.terminator() {
            Terminator::Match {
                result,
                ok_target,
                error_target,
                ..
            } => {
                let slot = builder.alloc_result_scrutinee_slot(*result, term_span)?;
                dispatch_slots[bb_id.0] = Some(slot);
                for &target in &[ok_target, error_target] {
                    if target.0 >= mir_block_count
                        || incoming_scrutinee_slots[target.0].replace(slot).is_some()
                    {
                        return Err(ExecutionError::integrity(
                            "Stage N2B-2a invalid or shared Match target block",
                        ));
                    }
                }
            }
            Terminator::Propagate {
                operation,
                span,
                ok_target,
                error_target,
                ..
            } => {
                let slot = builder.alloc_result_scrutinee_slot(operation.inner, *span)?;
                dispatch_slots[bb_id.0] = Some(slot);
                for &target in &[ok_target, error_target] {
                    if target.0 >= mir_block_count
                        || incoming_scrutinee_slots[target.0].replace(slot).is_some()
                    {
                        return Err(ExecutionError::integrity(
                            "Stage N2B-2a invalid or shared Propagate target block",
                        ));
                    }
                }
            }
            _ => {}
        }
    }

    let temp_flow = mir_fn.temporaries.as_ref();

    for (bb_id, mir_block) in mir_fn.blocks() {
        let mut cur_block = mir_block_entries[bb_id.0];

        // Machine::drive calls cleanup_enter_block before executing statement 0
        // or the block terminator.
        if let Some(cleanup_flow) = &mir_fn.cleanup {
            let block_cleanup = cleanup_flow.blocks.get(bb_id.0).ok_or_else(|| {
                ExecutionError::integrity("Stage N2B-2a missing cleanup block entry")
            })?;
            if let Some((scope, enter_origin)) = block_cleanup.enter {
                let enter_site = builder.op_stop_site(enter_origin.span)?;
                builder.push_op(
                    cur_block,
                    PlanOpV2::ChargeFuel {
                        units: 1,
                        site: enter_site,
                    },
                );
                let has_owners = builder
                    .cleanup_scopes
                    .get(scope.0)
                    .is_some_and(|s| !s.owners_lifo.is_empty());
                if has_owners {
                    let scope_id = u32::try_from(scope.0).map_err(|_| {
                        ExecutionError::integrity("Stage N2B-2a cleanup ScopeId overflow")
                    })?;
                    builder.push_op(cur_block, PlanOpV2::EnterCleanupScope { scope_id });
                }
            }
        }

        let stmts = mir_block.statements();
        for (stmt_idx, stmt) in stmts.iter().enumerate() {
            let point = find_temp_point(temp_flow, bb_id, stmt_idx);
            match stmt {
                Statement::Let {
                    local,
                    initializer,
                    span,
                } => {
                    let site = builder.op_stop_site(*span)?;
                    builder.push_op(cur_block, PlanOpV2::ChargeFuel { units: 1, site });
                    let src = builder.lower_point_expr(
                        fn_id,
                        bb_id,
                        &mut cur_block,
                        initializer,
                        *span,
                        temp_flow,
                        point,
                        None,
                    )?;
                    builder.push_op(
                        cur_block,
                        PlanOpV2::WriteLocal {
                            local: *local,
                            src,
                            is_init: true,
                        },
                    );
                    builder.emit_cleanup_owner_init_if_any(
                        mir_fn, bb_id, stmt_idx, *local, cur_block,
                    )?;
                }
                Statement::Assign { local, value, span } => {
                    let site = builder.op_stop_site(*span)?;
                    builder.push_op(cur_block, PlanOpV2::ChargeFuel { units: 1, site });
                    let src = builder.lower_point_expr(
                        fn_id,
                        bb_id,
                        &mut cur_block,
                        value,
                        *span,
                        temp_flow,
                        point,
                        None,
                    )?;
                    builder.push_op(
                        cur_block,
                        PlanOpV2::WriteLocal {
                            local: *local,
                            src,
                            is_init: false,
                        },
                    );
                }
                Statement::ReplaceOwned {
                    local,
                    record,
                    value,
                    origin,
                    span,
                    ..
                } => {
                    builder.tables.note_record(program, *record)?;
                    let stmt_site = builder.op_stop_site(*span)?;
                    let repl_site = builder.op_stop_site(origin.span)?;
                    builder.push_op(
                        cur_block,
                        PlanOpV2::ChargeFuel {
                            units: 1,
                            site: stmt_site,
                        },
                    );
                    let src = if let (Some(tf), Some(p)) = (temp_flow, point) {
                        let reg = tf.regions.get(p.region.0).ok_or_else(|| {
                            ExecutionError::integrity("Stage N2B-2a ReplaceOwned region OOB")
                        })?;
                        let counter =
                            TempRegionCounterId(u32::try_from(reg.id.0).map_err(|_| {
                                ExecutionError::integrity("Stage N2B-2a counter overflow")
                            })?);
                        if p.begin {
                            builder.push_op(
                                cur_block,
                                PlanOpV2::ChargeFuel {
                                    units: 1,
                                    site: stmt_site,
                                },
                            );
                            builder
                                .push_op(cur_block, PlanOpV2::ResetTempRegionCounter { counter });
                        }
                        builder.push_op(
                            cur_block,
                            PlanOpV2::ChargeFuel {
                                units: 1,
                                site: repl_site,
                            },
                        );
                        let site_id = p.site.ok_or_else(|| {
                            ExecutionError::integrity("Stage N2B-2a ReplaceOwned missing SiteId")
                        })?;
                        let v = builder.lower_expr_at_site(
                            fn_id,
                            bb_id,
                            &mut cur_block,
                            value,
                            1,
                            origin.span,
                            tf,
                            site_id,
                        )?;
                        let site_meta = tf
                            .sites
                            .get(site_id.0)
                            .ok_or_else(|| ExecutionError::integrity("Stage N2B-2a site OOB"))?;
                        let root_is_reg =
                            site_meta.result_plan.is_some() || site_meta.plan.is_some();
                        builder.emit_finish_temporary(
                            tf,
                            p,
                            origin.span,
                            root_is_reg,
                            cur_block,
                        )?;
                        v
                    } else {
                        builder.push_op(
                            cur_block,
                            PlanOpV2::ChargeFuel {
                                units: 1,
                                site: repl_site,
                            },
                        );
                        builder.lower_expr_plain(
                            fn_id,
                            bb_id,
                            &mut cur_block,
                            value,
                            1,
                            origin.span,
                        )?
                    };
                    for _ in 0..5 {
                        builder.push_op(
                            cur_block,
                            PlanOpV2::ChargeFuel {
                                units: 1,
                                site: repl_site,
                            },
                        );
                    }
                    builder.push_op(
                        cur_block,
                        PlanOpV2::ReplaceOwnedRecord {
                            local: *local,
                            record: *record,
                            src,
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
                    let src = builder.lower_point_expr(
                        fn_id,
                        bb_id,
                        &mut cur_block,
                        value,
                        *span,
                        temp_flow,
                        point,
                        None,
                    )?;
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
                    let src = builder.lower_point_expr(
                        fn_id,
                        bb_id,
                        &mut cur_block,
                        value,
                        *span,
                        temp_flow,
                        point,
                        None,
                    )?;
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
                    let src = builder.lower_point_expr(
                        fn_id,
                        bb_id,
                        &mut cur_block,
                        value,
                        *span,
                        temp_flow,
                        point,
                        None,
                    )?;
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
                    if let (Some(tf), Some(p)) = (temp_flow, point) {
                        let reg = tf.regions.get(p.region.0).ok_or_else(|| {
                            ExecutionError::integrity("Stage N2B-2a CallNoValue region OOB")
                        })?;
                        let counter =
                            TempRegionCounterId(u32::try_from(reg.id.0).map_err(|_| {
                                ExecutionError::integrity("Stage N2B-2a counter overflow")
                            })?);
                        if p.begin {
                            builder.push_op(cur_block, PlanOpV2::ChargeFuel { units: 1, site });
                            builder
                                .push_op(cur_block, PlanOpV2::ResetTempRegionCounter { counter });
                        }
                        let invoke_op_span = if p.begin { reg.origin.span } else { *span };
                        let invoke_site = builder.op_stop_site(invoke_op_span)?;
                        if reg.roots.len() != arguments.len() {
                            return Err(ExecutionError::integrity(
                                "Stage N2B-2a CallNoValue temporary root arity mismatch",
                            ));
                        }
                        for (pos, arg) in arguments.iter().enumerate() {
                            let root_site = reg.roots[pos];
                            let temp = builder.lower_expr_at_site(
                                fn_id,
                                bb_id,
                                &mut cur_block,
                                arg,
                                1,
                                invoke_op_span,
                                tf,
                                root_site,
                            )?;
                            arg_temps.push(temp);
                        }
                        builder.push_op(
                            cur_block,
                            PlanOpV2::ChargeFuel {
                                units: 1,
                                site: invoke_site,
                            },
                        );
                        builder.push_op(cur_block, PlanOpV2::CheckCallDepth { site: invoke_site });
                        let call_row = BowfinCallSiteV2::new(*callee, *span)
                            .map_err(ExecutionError::integrity)?;
                        let call_site = builder.tables.intern_call_site(call_row)?;
                        builder.push_op(
                            cur_block,
                            PlanOpV2::CallVoid {
                                callee: *callee,
                                args: arg_temps,
                                call_site,
                                invoke_site,
                            },
                        );
                        builder.emit_finish_temporary(tf, p, invoke_op_span, false, cur_block)?;
                    } else {
                        for arg in arguments {
                            let temp = builder.lower_expr_plain(
                                fn_id,
                                bb_id,
                                &mut cur_block,
                                arg,
                                1,
                                *span,
                            )?;
                            arg_temps.push(temp);
                        }
                        builder.push_op(cur_block, PlanOpV2::ChargeFuel { units: 1, site });
                        builder.push_op(cur_block, PlanOpV2::CheckCallDepth { site });
                        let call_row = BowfinCallSiteV2::new(*callee, *span)
                            .map_err(ExecutionError::integrity)?;
                        let call_site = builder.tables.intern_call_site(call_row)?;
                        builder.push_op(
                            cur_block,
                            PlanOpV2::CallVoid {
                                callee: *callee,
                                args: arg_temps,
                                call_site,
                                invoke_site: site,
                            },
                        );
                    }
                }
                Statement::BindResult {
                    result,
                    tag,
                    local,
                    pattern_origin,
                    ..
                } => {
                    let slot = incoming_scrutinee_slots[bb_id.0].ok_or_else(|| {
                        ExecutionError::integrity(
                            "Stage N2B-2a BindResult lacks incoming ResultScrutineeSlotId",
                        )
                    })?;
                    let pat_site = builder.op_stop_site(*pattern_origin)?;
                    // 1. Statement drive() charge + 2. Active payload transfer charge.
                    builder.push_op(
                        cur_block,
                        PlanOpV2::ChargeFuel {
                            units: 1,
                            site: pat_site,
                        },
                    );
                    builder.push_op(
                        cur_block,
                        PlanOpV2::ChargeFuel {
                            units: 1,
                            site: pat_site,
                        },
                    );
                    builder.push_op(
                        cur_block,
                        PlanOpV2::BindResultPayload {
                            local: *local,
                            slot,
                            result: *result,
                            tag: *tag,
                        },
                    );
                    // 3. Optional cleanup_initialized charge + owner-init flag
                    //    (4th total unit on resource-bearing BindResult).
                    builder.emit_cleanup_owner_init_if_any(
                        mir_fn, bb_id, stmt_idx, *local, cur_block,
                    )?;
                    // 4. Arm-entry charge after binding initialization completes.
                    builder.push_op(
                        cur_block,
                        PlanOpV2::ChargeFuel {
                            units: 1,
                            site: pat_site,
                        },
                    );
                }
            }
        }

        let term_span = executable.origin(fn_id, bb_id)?.span;
        let term_site = builder.op_stop_site(term_span)?;
        let term_point = find_temp_point(temp_flow, bb_id, stmts.len());
        builder.push_op(
            cur_block,
            PlanOpV2::ChargeFuel {
                units: 1,
                site: term_site,
            },
        );

        match mir_block.terminator() {
            Terminator::Goto { target } => {
                builder.emit_cleanup_exit(mir_fn, bb_id, cur_block)?;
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
                let cond = builder.lower_point_expr(
                    fn_id,
                    bb_id,
                    &mut cur_block,
                    condition,
                    term_span,
                    temp_flow,
                    term_point,
                    None,
                )?;
                builder.emit_cleanup_exit(mir_fn, bb_id, cur_block)?;
                builder.finish_block(
                    cur_block,
                    PlanTerminatorV2::Branch {
                        cond,
                        then_target: mir_block_entries[then_target.0],
                        else_target: mir_block_entries[else_target.0],
                    },
                )?;
            }
            Terminator::Match {
                result,
                scrutinee,
                ok_target,
                error_target,
            } => {
                let slot = dispatch_slots[bb_id.0].ok_or_else(|| {
                    ExecutionError::integrity("Stage N2B-2a missing Match scrutinee slot")
                })?;
                let scrut_val = builder.lower_point_expr(
                    fn_id,
                    bb_id,
                    &mut cur_block,
                    scrutinee,
                    term_span,
                    temp_flow,
                    term_point,
                    None,
                )?;
                builder.push_op(
                    cur_block,
                    PlanOpV2::ChargeFuel {
                        units: 1,
                        site: term_site,
                    },
                );
                builder.push_op(
                    cur_block,
                    PlanOpV2::WriteResultScrutineeSlot {
                        slot,
                        result: *result,
                        src: scrut_val,
                    },
                );
                builder.emit_cleanup_exit(mir_fn, bb_id, cur_block)?;
                builder.finish_block(
                    cur_block,
                    PlanTerminatorV2::BranchResult {
                        slot,
                        result: *result,
                        ok_target: mir_block_entries[ok_target.0],
                        error_target: mir_block_entries[error_target.0],
                    },
                )?;
            }
            Terminator::Propagate {
                operation,
                initializer,
                ok_target,
                error_target,
                ..
            } => {
                let slot = dispatch_slots[bb_id.0].ok_or_else(|| {
                    ExecutionError::integrity("Stage N2B-2a missing Propagate scrutinee slot")
                })?;
                let init_val = builder.lower_point_expr(
                    fn_id,
                    bb_id,
                    &mut cur_block,
                    initializer,
                    term_span,
                    temp_flow,
                    term_point,
                    None,
                )?;
                builder.push_op(
                    cur_block,
                    PlanOpV2::ChargeFuel {
                        units: 1,
                        site: term_site,
                    },
                );
                builder.push_op(
                    cur_block,
                    PlanOpV2::WriteResultScrutineeSlot {
                        slot,
                        result: operation.inner,
                        src: init_val,
                    },
                );
                builder.emit_cleanup_exit(mir_fn, bb_id, cur_block)?;
                builder.finish_block(
                    cur_block,
                    PlanTerminatorV2::BranchResult {
                        slot,
                        result: operation.inner,
                        ok_target: mir_block_entries[ok_target.0],
                        error_target: mir_block_entries[error_target.0],
                    },
                )?;
            }
            Terminator::ForwardError { operation } => {
                let slot = incoming_scrutinee_slots[bb_id.0].ok_or_else(|| {
                    ExecutionError::integrity(
                        "Stage N2B-2a ForwardError lacks incoming ResultScrutineeSlotId",
                    )
                })?;
                builder.push_op(
                    cur_block,
                    PlanOpV2::ChargeFuel {
                        units: 1,
                        site: term_site,
                    },
                );
                builder.push_op(
                    cur_block,
                    PlanOpV2::ChargeFuel {
                        units: 1,
                        site: term_site,
                    },
                );
                let dst = builder.alloc_temp(PlanTypeV2::Result(operation.outer), term_span)?;
                builder.push_op(
                    cur_block,
                    PlanOpV2::ForwardResultError {
                        dst,
                        slot,
                        inner: operation.inner,
                        outer: operation.outer,
                    },
                );
                let ret_site = builder.emit_return_cleanup(mir_fn, bb_id, term_site, cur_block)?;
                builder.finish_block(
                    cur_block,
                    PlanTerminatorV2::ReturnValue {
                        value: dst,
                        site: ret_site,
                    },
                )?;
            }
            Terminator::Return { value } => {
                let val = builder.lower_point_expr(
                    fn_id,
                    bb_id,
                    &mut cur_block,
                    value,
                    term_span,
                    temp_flow,
                    term_point,
                    None,
                )?;
                let ret_site = builder.emit_return_cleanup(mir_fn, bb_id, term_site, cur_block)?;
                builder.finish_block(
                    cur_block,
                    PlanTerminatorV2::ReturnValue {
                        value: val,
                        site: ret_site,
                    },
                )?;
            }
            Terminator::ReturnNoValue => {
                builder.emit_return_cleanup(mir_fn, bb_id, term_site, cur_block)?;
                builder.finish_block(cur_block, PlanTerminatorV2::ReturnVoid)?;
            }
        }
    }

    let mut blocks = Vec::with_capacity(builder.blocks.len());
    for b in builder.blocks {
        let terminator = b
            .terminator
            .ok_or_else(|| ExecutionError::integrity("Stage N2B-2a unfinished plan block"))?;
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
        has_resource_custody_frame,
        cleanup_scopes,
        cleanup_params_lifo,
        temps: builder.temps,
        short_circuit_slots: builder.short_circuit_slots,
        result_scrutinee_slots: builder.result_scrutinee_slots,
        temp_region_counters: builder.temp_region_counters,
        entry_block,
        mir_block_entries,
        blocks,
    })
}
