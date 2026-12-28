//! BED-038 Stage N2B-2b in-process dlopen, ActualCustodyView conservation, and
//! full Issue #117 Section 5.2 and Section 6 3-way Native Sentinel 0 conformance
//! matrix (Reference Interpreter vs Direct LLVM IR -O0 shared object vs
//! Restricted C17 -O0 shared object).

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::execution::conformance::{
    self,
    replay::{
        Address, Birth, Input as ReplayInput, Item as ReplayItem, Limits as ReplayLimits,
        Phase as ReplayPhase, Response as ReplayResponse, Site as ReplaySite,
    },
    Limits as ConformanceLimits,
};
use crate::execution::{
    admit_native_build_for_target, audit_pe_coff_dll_bytes, contract, execution_observations,
    machine_steps, prepare_execution, prepare_execution_with_profile, reset_execution_observations,
    ActualCustodyView, AdmissionLimits, CheckedExecutable, CustodyCompletionPhase,
    CustodyCompletionState, CustodyCorrespondence, CustodyEngineKind, CustodyEngineProvenance,
    CustodyHolder, CustodyLiveSensor, CustodyPrimaryState, CustodyProtectedOutcome,
    CustodySlotSnapshot, CustodyViewError, ErrorKind, ExecutionLimits, ExecutionResult,
    ExecutionSession, NativeBackend, NativeBuildRequest, NativeExecutionSessionV2,
    NativeOutputMode, NativeSessionConfigV2, NativeSessionError, NativeTarget, ObjectFormat,
    ResultPayload, RuntimeValue, TrustedEvent, REQUIRED_PE_DLL_EXPORTS,
};
use crate::hir::{FunctionId, RangeTypeId, ResultTag};
use crate::trusted::{Grants, Scenario, Selection};

use super::abi::{
    BowfinCustodySessionV2, BowfinResourceHandleV2, BOWFIN_ABI_V2_VERSION, FINISH_PHASE_CONSUMED,
    STOP_SUBKIND_NONE,
};
use super::driver::{resolve_authentic_gcc_for_target, resolve_pinned_llc};
use super::session::{
    sha256_digest, NativeControlledResponseV2, NativeHostControlV2, NativeHostPhaseV2,
};
use super::BOWFIN_RT_V2_H;

static TEST_SCRATCH_SEQ: AtomicU64 = AtomicU64::new(0);

const SENSOR_FINISH_BOW: &str = include_str!("../../../examples/sensor_finish.bow");
const SENTINEL_BOW: &str = include_str!("../../../examples/sentinel.bow");
const TRUSTED_SENSOR_BOW: &str = include_str!("../../../examples/trusted_sensor.bow");

// Scoped scratch workspace for staging compiled ELF shared-object artifacts during tests.
struct TestScratch {
    dir: PathBuf,
}

impl TestScratch {
    fn new(tag: &str) -> Self {
        let seq = TEST_SCRATCH_SEQ.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let dir = env::temp_dir().join(format!("bowfin-n2b2b-test-{tag}-{pid}-{seq}"));
        fs::create_dir_all(&dir).expect("create Stage N2B-2b test scratch directory");
        Self { dir }
    }
}

impl Drop for TestScratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

// Admission limits sized for large multi-function Sentinel applications.
fn sentinel_admission_limits() -> AdmissionLimits {
    AdmissionLimits {
        tokens: 2048,
        frontend_work: 10_000_000_000_000_000,
        working_storage: 1_073_741_824,
        diagnostic_storage: 4_194_304,
        ..AdmissionLimits::default()
    }
}

// Generous conformance observation limits so controlled interpreter replay never
// truncates observation records while capturing full execution evidence.
fn generous_conformance_limits() -> ConformanceLimits {
    ConformanceLimits {
        records: 262_144,
        work: 100_000_000,
        storage: 67_108_864,
        lineage: 128,
    }
}

fn generous_replay_limits() -> ReplayLimits {
    ReplayLimits {
        work: 1_000_000_000,
        ..ReplayLimits::default()
    }
}

// Execution limits sized within replay::Controller::admit preallocation history bounds.
fn controlled_execution_limits() -> ExecutionLimits {
    ExecutionLimits {
        steps: 1024,
        ..ExecutionLimits::default()
    }
}

// Prepare a trusted sensor-demo executable with explicit scenario and live-sensor cap.
fn prepare_sensor_program(
    source: &str,
    root: &str,
    scenario: Scenario,
    sensor_limit: usize,
) -> CheckedExecutable {
    let selection = Selection::sensor_demo(scenario, Grants::ALL, &[root])
        .expect("sensor-demo Selection")
        .with_sensor_limit(sensor_limit)
        .expect("sensor_limit within 1..=1024");
    prepare_execution_with_profile(source, sentinel_admission_limits(), &selection)
        .expect("prepare trusted sensor-demo CheckedExecutable")
}

// Resolve both authentic GNU gcc (matched to the running host target) and
// pinned llc (or BOWFIN_LLC override) for live 3-way shared-object tests.
fn resolve_native_toolchains() -> (PathBuf, PathBuf) {
    let host_target =
        NativeTarget::host().expect("Stage N2B-2b 3-way tests require a supported host target");
    let llc = resolve_pinned_llc(None).expect("resolve llc for Stage N2B-2b 3-way test");
    let gcc = resolve_authentic_gcc_for_target(None, host_target)
        .expect("resolve authentic gcc for Stage N2B-2b 3-way test");
    (llc, gcc)
}

// Materialize both Direct LLVM IR (-O0) and Restricted C17 (-O0) shared
// libraries (.so on Linux, .dll on Windows) on disk via NativeBuildSession so
// multi-cut tests can open isolated in-process sessions against the verified images.
fn compile_dual_shared_objects(
    executable: &CheckedExecutable,
    entry_name: &str,
    scratch: &TestScratch,
    stem: &str,
    llc: &Path,
    gcc: &Path,
) -> (PathBuf, PathBuf) {
    let host_target =
        NativeTarget::host().expect("Stage N2B-2b shared-object tests require a supported host");
    let prefix = host_target.shared_library_prefix();
    let suffix = host_target.shared_library_suffix();
    let llvm_so = scratch.dir.join(format!("{prefix}{stem}_llvm{suffix}"));
    let c17_so = scratch.dir.join(format!("{prefix}{stem}_c17{suffix}"));

    let llvm_build = admit_native_build_for_target(executable, entry_name, host_target)
        .expect("admit LLVM shared object");
    llvm_build
        .finish(&NativeBuildRequest {
            mode: NativeOutputMode::SharedObject(NativeBackend::Llvm),
            output_path: llvm_so.clone(),
            llc_override: Some(llc.to_path_buf()),
            gcc_override: Some(gcc.to_path_buf()),
        })
        .expect("compile Direct LLVM shared object");

    let c17_build = admit_native_build_for_target(executable, entry_name, host_target)
        .expect("admit C17 shared object");
    c17_build
        .finish(&NativeBuildRequest {
            mode: NativeOutputMode::SharedObject(NativeBackend::C),
            output_path: c17_so.clone(),
            llc_override: Some(llc.to_path_buf()),
            gcc_override: Some(gcc.to_path_buf()),
        })
        .expect("compile Restricted C17 shared object");

    (llvm_so, c17_so)
}

// Compute the maximum VirtualSize across all uninitialized-data (.bss) sections
// in a linked PE32+ image so tests on Windows can confirm the 82 KB standalone
// bowfin_host_custody_session static buffer was omitted without relying on nm.
fn max_pe_bss_section_virtual_size(pe_bytes: &[u8]) -> u32 {
    let pe_off = u32::from_le_bytes(pe_bytes[0x3C..0x40].try_into().unwrap()) as usize;
    let num_sec = u16::from_le_bytes(pe_bytes[pe_off + 6..pe_off + 8].try_into().unwrap()) as usize;
    let opt_sz =
        u16::from_le_bytes(pe_bytes[pe_off + 20..pe_off + 22].try_into().unwrap()) as usize;
    let sec_base = pe_off + 24 + opt_sz;
    let mut max_bss = 0u32;
    for i in 0..num_sec {
        let sh = sec_base + i * 40;
        let name = &pe_bytes[sh..sh + 8];
        let vsize = u32::from_le_bytes(pe_bytes[sh + 8..sh + 12].try_into().unwrap());
        let chars = u32::from_le_bytes(pe_bytes[sh + 36..sh + 40].try_into().unwrap());
        if name.starts_with(b".bss") || (chars & 0x0000_0080) != 0 {
            max_bss = max_bss.max(vsize);
        }
    }
    max_bss
}

// Assert exact 3-way correspondence across Reference Interpreter, Direct LLVM
// shared object, and Restricted C17 shared object views, including engine
// provenance tags and rendered output parity.
fn assert_three_way_views_equal(
    executable: &CheckedExecutable,
    interp_view: &ActualCustodyView<'_>,
    llvm_view: &ActualCustodyView<'_>,
    c17_view: &ActualCustodyView<'_>,
    rendered_allowance: usize,
    context_label: &str,
) {
    assert_eq!(
        interp_view.engine_kind(),
        CustodyEngineKind::ReferenceInterpreter
    );
    assert_eq!(
        llvm_view.engine_kind(),
        CustodyEngineKind::DirectLlvmSharedObject
    );
    assert_eq!(
        c17_view.engine_kind(),
        CustodyEngineKind::RestrictedC17SharedObject
    );

    if let CustodyEngineProvenance::NativeSharedObject {
        backend,
        abi_version,
        artifact_sha256,
        ..
    } = llvm_view.provenance()
    {
        assert_eq!(backend, NativeBackend::Llvm);
        assert_eq!(abi_version, BOWFIN_ABI_V2_VERSION);
        assert_ne!(*artifact_sha256, [0u8; 32]);
    } else {
        panic!("{context_label}: expected NativeSharedObject provenance on LLVM view");
    }

    if let CustodyEngineProvenance::NativeSharedObject {
        backend,
        abi_version,
        artifact_sha256,
        ..
    } = c17_view.provenance()
    {
        assert_eq!(backend, NativeBackend::C);
        assert_eq!(abi_version, BOWFIN_ABI_V2_VERSION);
        assert_ne!(*artifact_sha256, [0u8; 32]);
    } else {
        panic!("{context_label}: expected NativeSharedObject provenance on C17 view");
    }

    assert_eq!(
        interp_view.corresponds_to(llvm_view),
        CustodyCorrespondence::Equal,
        "{context_label}: Interpreter vs Direct LLVM shared object custody mismatch"
    );
    assert_eq!(
        interp_view.corresponds_to(c17_view),
        CustodyCorrespondence::Equal,
        "{context_label}: Interpreter vs Restricted C17 shared object custody mismatch"
    );
    assert_eq!(
        llvm_view.corresponds_to(c17_view),
        CustodyCorrespondence::Equal,
        "{context_label}: Direct LLVM vs Restricted C17 shared object custody mismatch"
    );

    // Also verify byte-for-byte render.rs parity on completed values and errors.
    match (
        interp_view.primary(),
        llvm_view.primary(),
        c17_view.primary(),
    ) {
        (
            CustodyPrimaryState::Complete(ri),
            CustodyPrimaryState::Complete(rl),
            CustodyPrimaryState::Complete(rc),
        ) => {
            let ti = executable.render_result(ri, rendered_allowance);
            let tl = executable.render_result(rl, rendered_allowance);
            let tc = executable.render_result(rc, rendered_allowance);
            assert_eq!(ti, tl, "{context_label}: rendered result LLVM mismatch");
            assert_eq!(ti, tc, "{context_label}: rendered result C17 mismatch");
        }
        (
            CustodyPrimaryState::Stopped(ei),
            CustodyPrimaryState::Stopped(el),
            CustodyPrimaryState::Stopped(ec),
        ) => {
            let ti = executable.render_error(ei, rendered_allowance);
            let tl = executable.render_error(el, rendered_allowance);
            let tc = executable.render_error(ec, rendered_allowance);
            assert_eq!(ti, tl, "{context_label}: rendered error LLVM mismatch");
            assert_eq!(ti, tc, "{context_label}: rendered error C17 mismatch");
        }
        (
            CustodyPrimaryState::Pending,
            CustodyPrimaryState::Pending,
            CustodyPrimaryState::Pending,
        ) => {}
        other => panic!("{context_label}: primary state variant divergence: {other:?}"),
    }
}

// Owned test-only audit snapshot extracted from a borrowed ActualCustodyView so
// tests can drop the shared borrow, call advance() mutably 3+ extra times, and
// assert that every retained custody field remained byte-for-byte invariant.
#[derive(Clone, Debug, PartialEq, Eq)]
struct DetachedViewSnapshot {
    entry: FunctionId,
    is_finished: bool,
    is_stopped: bool,
    fuel_spent: u64,
    entries_high_water: u32,
    next_invocation: u64,
    next_sensor_identity: u64,
    slots: Vec<CustodySlotSnapshot>,
    live_sensors: Vec<CustodyLiveSensor>,
    completion: Option<CustodyCompletionState>,
    events: Vec<TrustedEvent>,
    primary: Result<Option<ExecutionResult>, crate::execution::ExecutionError>,
}

impl DetachedViewSnapshot {
    fn capture(view: &ActualCustodyView<'_>) -> Self {
        let primary = match view.primary() {
            CustodyPrimaryState::Pending => Ok(None),
            CustodyPrimaryState::Complete(r) => Ok(Some(r.clone())),
            CustodyPrimaryState::Stopped(e) => Err(e.clone()),
        };
        Self {
            entry: view.entry(),
            is_finished: view.is_finished(),
            is_stopped: view.is_stopped(),
            fuel_spent: view.fuel_spent(),
            entries_high_water: view.entries_high_water(),
            next_invocation: view.next_invocation(),
            next_sensor_identity: view.next_sensor_identity(),
            slots: view.slots().to_vec(),
            live_sensors: view.live_sensors().to_vec(),
            completion: view.completion().copied(),
            events: view.events().to_vec(),
            primary,
        }
    }
}

// Extract nominal record field name -> i64 map from a single-layer Result<Record, Record>.
fn extract_result_record_fields(
    executable: &CheckedExecutable,
    result: &ExecutionResult,
    expected_tag: ResultTag,
) -> BTreeMap<String, i64> {
    let ExecutionResult::Value(RuntimeValue::Result(layers)) = result else {
        panic!("expected single-layer Result carrying Record, got {result:?}");
    };
    assert_eq!(layers.len(), 1);
    assert_eq!(layers[0].tag, expected_tag);
    let Some(ResultPayload::Record { record, fields }) = &layers[0].payload else {
        panic!("expected Record payload in Result layer");
    };
    let rec_decl = &executable.program.records()[record.0];
    assert_eq!(fields.len(), rec_decl.fields.len());
    fields
        .iter()
        .map(|(fid, rv)| (executable.program.fields()[fid.0].name.clone(), rv.value))
        .collect()
}

// ============================================================================
// Active Workspace Tests (run in compiler-tests without requiring llc-18)
// ============================================================================

#[test]
fn actual_custody_view_conservation_rejects_corrupt_slots_holders_and_phases() {
    assert_eq!(STOP_SUBKIND_NONE, 0);
    let provenance = CustodyEngineProvenance::Interpreter {
        realm: 1,
        entry: FunctionId(0),
    };
    let stopped_err = crate::execution::ExecutionError::new(
        ErrorKind::ConfiguredLimit("steps"),
        crate::bounded::START,
    );
    let ok_val = ExecutionResult::NoValue;

    // 1. Valid Pending view passes conservation.
    let pending_ok = ActualCustodyView::from_parts(
        provenance,
        0,
        0,
        0,
        0,
        Vec::new(),
        Vec::new(),
        None,
        &[],
        CustodyPrimaryState::Pending,
    )
    .expect("valid Pending ActualCustodyView");
    assert!(!pending_ok.is_finished());
    assert!(!pending_ok.is_stopped());
    assert_eq!(pending_ok.live_sensor_count(), 0);

    // 2. Pending view with non-zero fuel fails closed.
    assert!(matches!(
        ActualCustodyView::from_parts(
            provenance,
            5,
            0,
            0,
            0,
            Vec::new(),
            Vec::new(),
            None,
            &[],
            CustodyPrimaryState::Pending,
        ),
        Err(CustodyViewError::ConservationViolation(_))
    ));

    // 3. Complete view retaining a live Sensor fails closed.
    let slot0 = CustodySlotSnapshot {
        slot_index: 0,
        occupied: true,
        generation: 1,
        sensor_identity: Some(0),
    };
    let live0 = CustodyLiveSensor {
        sensor_identity: 0,
        slot_index: 0,
        generation: 1,
        holder: CustodyHolder::ActiveExecution,
    };
    assert!(matches!(
        ActualCustodyView::from_parts(
            provenance,
            12,
            1,
            1,
            1,
            vec![slot0],
            vec![live0],
            None,
            &[],
            CustodyPrimaryState::Complete(&ok_val),
        ),
        Err(CustodyViewError::ConservationViolation(_))
    ));

    // 4. Stopped view with valid live Sensor passes conservation.
    let stopped_live = ActualCustodyView::from_parts(
        provenance,
        12,
        1,
        1,
        1,
        vec![slot0],
        vec![live0],
        None,
        &[],
        CustodyPrimaryState::Stopped(&stopped_err),
    )
    .expect("valid Stopped view with one live Sensor");
    assert!(stopped_live.is_finished());
    assert!(stopped_live.is_stopped());
    assert_eq!(stopped_live.live_sensor_count(), 1);

    // 5. Physical slot below high-water mark with generation == 0 fails closed.
    let zero_gen_slot = CustodySlotSnapshot {
        slot_index: 0,
        occupied: false,
        generation: 0,
        sensor_identity: None,
    };
    assert!(matches!(
        ActualCustodyView::from_parts(
            provenance,
            12,
            1,
            1,
            1,
            vec![zero_gen_slot],
            Vec::new(),
            None,
            &[],
            CustodyPrimaryState::Stopped(&stopped_err),
        ),
        Err(CustodyViewError::ConservationViolation(_))
    ));

    // 6. Vacated slot retaining stale Sensor identity fails closed.
    let stale_vacated = CustodySlotSnapshot {
        slot_index: 0,
        occupied: false,
        generation: 1,
        sensor_identity: Some(0),
    };
    assert!(matches!(
        ActualCustodyView::from_parts(
            provenance,
            12,
            1,
            1,
            1,
            vec![stale_vacated],
            Vec::new(),
            None,
            &[],
            CustodyPrimaryState::Stopped(&stopped_err),
        ),
        Err(CustodyViewError::ConservationViolation(_))
    ));

    // 7. Duplicate live Sensor identities fail closed.
    let slot1 = CustodySlotSnapshot {
        slot_index: 1,
        occupied: true,
        generation: 1,
        sensor_identity: Some(0),
    };
    let dup_live = CustodyLiveSensor {
        sensor_identity: 0,
        slot_index: 1,
        generation: 1,
        holder: CustodyHolder::ActiveExecution,
    };
    assert!(matches!(
        ActualCustodyView::from_parts(
            provenance,
            12,
            2,
            2,
            2,
            vec![slot0, slot1],
            vec![live0, dup_live],
            None,
            &[],
            CustodyPrimaryState::Stopped(&stopped_err),
        ),
        Err(CustodyViewError::ConservationViolation(_))
    ));

    // 8. Releasing completion without a ReleasingCursor holder fails closed.
    let bad_releasing_comp = CustodyCompletionState {
        ordinal: 2,
        phase: CustodyCompletionPhase::Releasing,
        prefix_units: 0,
        protected_outcome: Some(CustodyProtectedOutcome {
            tag: ResultTag::Ok,
            ty: RangeTypeId(0),
            value: 1,
        }),
        held_sensor_identity: None,
    };
    assert!(matches!(
        ActualCustodyView::from_parts(
            provenance,
            30,
            1,
            3,
            1,
            vec![slot0],
            vec![live0],
            Some(bad_releasing_comp),
            &[],
            CustodyPrimaryState::Stopped(&stopped_err),
        ),
        Err(CustodyViewError::ConservationViolation(_))
    ));

    // 9. CustodyCorrespondence::Mismatch detects differences cleanly.
    let mut alt_live = live0;
    alt_live.holder = CustodyHolder::PendingOpenReceipt { ordinal: 0 };
    let stopped_open_receipt = ActualCustodyView::from_parts(
        provenance,
        12,
        1,
        1,
        1,
        vec![slot0],
        vec![alt_live],
        None,
        &[],
        CustodyPrimaryState::Stopped(&stopped_err),
    )
    .expect("valid PendingOpenReceipt view");
    assert!(matches!(
        stopped_live.corresponds_to(&stopped_open_receipt),
        CustodyCorrespondence::Mismatch(msg) if msg.contains("live_sensors mismatch")
    ));

    // 10. Corrupted coexisting PendingOpenReceipt and ReleasingCursor or
    // PendingCompletion holders across distinct occupied slots fail closed, and
    // PendingOpenReceipt coexisting with any active CustodyCompletionState
    // (including Reserved or Released phases with zero completion/release token
    // holders) fails closed.
    let valid_slot1 = CustodySlotSnapshot {
        slot_index: 1,
        occupied: true,
        generation: 1,
        sensor_identity: Some(1),
    };
    let releasing_live1 = CustodyLiveSensor {
        sensor_identity: 1,
        slot_index: 1,
        generation: 1,
        holder: CustodyHolder::ReleasingCursor,
    };
    assert!(matches!(
        ActualCustodyView::from_parts(
            provenance,
            24,
            2,
            2,
            2,
            vec![slot0, valid_slot1],
            vec![alt_live, releasing_live1],
            None,
            &[],
            CustodyPrimaryState::Stopped(&stopped_err),
        ),
        Err(CustodyViewError::ConservationViolation(msg))
            if msg.contains("pending open receipt cannot coexist")
    ));

    let pending_comp_live1 = CustodyLiveSensor {
        sensor_identity: 1,
        slot_index: 1,
        generation: 1,
        holder: CustodyHolder::PendingCompletion { ordinal: 1 },
    };
    assert!(matches!(
        ActualCustodyView::from_parts(
            provenance,
            24,
            2,
            2,
            2,
            vec![slot0, valid_slot1],
            vec![alt_live, pending_comp_live1],
            None,
            &[],
            CustodyPrimaryState::Stopped(&stopped_err),
        ),
        Err(CustodyViewError::ConservationViolation(msg))
            if msg.contains("pending open receipt cannot coexist")
    ));

    let reserved_comp = CustodyCompletionState {
        ordinal: 1,
        phase: CustodyCompletionPhase::Reserved,
        prefix_units: 0,
        protected_outcome: None,
        held_sensor_identity: None,
    };
    assert!(matches!(
        ActualCustodyView::from_parts(
            provenance,
            18,
            1,
            2,
            1,
            vec![slot0],
            vec![alt_live],
            Some(reserved_comp),
            &[],
            CustodyPrimaryState::Stopped(&stopped_err),
        ),
        Err(CustodyViewError::ConservationViolation(msg))
            if msg.contains("pending open receipt cannot coexist")
    ));

    let released_comp = CustodyCompletionState {
        ordinal: 1,
        phase: CustodyCompletionPhase::Released,
        prefix_units: 0,
        protected_outcome: Some(CustodyProtectedOutcome {
            tag: ResultTag::Ok,
            ty: RangeTypeId(0),
            value: 1,
        }),
        held_sensor_identity: None,
    };
    assert!(matches!(
        ActualCustodyView::from_parts(
            provenance,
            30,
            1,
            2,
            1,
            vec![slot0],
            vec![alt_live],
            Some(released_comp),
            &[],
            CustodyPrimaryState::Stopped(&stopped_err),
        ),
        Err(CustodyViewError::ConservationViolation(msg))
            if msg.contains("pending open receipt cannot coexist")
    ));
}

#[test]
fn interpreter_multi_sensor_slot_reuse_sorts_live_sensors_by_identity() {
    // Regression control for multi-Sensor physical slot reuse under the reference
    // interpreter: opening s0 (slot 0, id 0), opening s1 (slot 1, id 1),
    // finishing s0 (vacating slot 0), and opening s2 (reusing slot 0 at
    // generation 2 with id 2 while slot 1 still holds id 1) places a higher
    // Sensor identity in physical slot 0 than in physical slot 1. Every stopped
    // fuel cut must project ActualCustodyView cleanly with slots ordered by
    // slot_index and live_sensors sorted in ascending Sensor identity order.
    let src = "fn demo() -> Result<success: FinishReceipt, failure: SensorError> effects io {
        let s0 = sensor_open() or return;
        let s1 = sensor_open() or return;
        let r0 = sensor_finish(s0) or return;
        let s2 = sensor_open() or return;
        let v1 = sensor_read(&s1) or return;
        let v2 = sensor_read(&s2) or return;
        let r2 = sensor_finish(s2) or return;
        return sensor_finish(s1);
    }";
    let exec = prepare_sensor_program(src, "demo", Scenario::Sample, 2);
    let entry = exec.entry("demo").unwrap();

    let mut discovery = ExecutionSession::new(&exec, entry, ExecutionLimits::default()).unwrap();
    assert!(discovery.advance().is_ok());
    let exact_fuel = ActualCustodyView::from_interpreter_session(&discovery)
        .unwrap()
        .fuel_spent();

    let mut saw_inverted_physical_slot_order = false;
    for steps in 1..=exact_fuel {
        let limits = ExecutionLimits {
            steps,
            ..ExecutionLimits::default()
        };
        let mut session = ExecutionSession::new(&exec, entry, limits).unwrap();
        let outcome = session.advance();
        if steps < exact_fuel {
            assert!(outcome.is_err());
        } else {
            assert!(outcome.is_ok());
        }
        let view = ActualCustodyView::from_interpreter_session(&session)
            .expect("multi-Sensor slot-reuse fuel cut must project valid ActualCustodyView");
        if view.slots().len() == 2
            && view.slots()[0].sensor_identity == Some(2)
            && view.slots()[1].sensor_identity == Some(1)
        {
            saw_inverted_physical_slot_order = true;
            assert_eq!(view.slots()[0].generation, 2);
            assert_eq!(view.slots()[1].generation, 1);
            assert_eq!(view.live_sensor_count(), 2);
            assert_eq!(view.live_sensors()[0].sensor_identity, 1);
            assert_eq!(view.live_sensors()[0].slot_index, 1);
            assert_eq!(view.live_sensors()[0].generation, 1);
            assert_eq!(view.live_sensors()[1].sensor_identity, 2);
            assert_eq!(view.live_sensors()[1].slot_index, 0);
            assert_eq!(view.live_sensors()[1].generation, 2);
        }
    }
    assert!(
        saw_inverted_physical_slot_order,
        "fuel sweep must observe slot 0 holding Sensor 2 alongside slot 1 holding Sensor 1"
    );
}

#[test]
fn interpreter_session_projects_read_only_actual_custody_view_across_lifecycle() {
    // Verify ActualCustodyView projects directly from reference ExecutionSession
    // without mutating fuel, events, or retained custody across Pending, mid-run
    // fuel cuts, and Complete states, and rejects resource-free conformance sessions.
    let ordinary = prepare_execution(
        "fn demo() -> bool { return true; }",
        AdmissionLimits::default(),
    )
    .expect("ordinary executable");
    let ord_contract = contract::Contract::extract(
        &ordinary,
        ordinary.entry("demo").unwrap(),
        contract::Limits::default(),
    )
    .unwrap();
    let ord_session = conformance::Session::new(
        &ord_contract,
        ExecutionLimits::default(),
        ConformanceLimits::default(),
    )
    .unwrap();
    assert_eq!(
        ActualCustodyView::from_conformance_session(&ord_session),
        Err(CustodyViewError::MissingTrustedSession)
    );

    let exec = prepare_sensor_program(SENTINEL_BOW, "monitor", Scenario::Warning, 1);
    let entry = exec.entry("monitor").unwrap();
    let mut session = ExecutionSession::new(&exec, entry, ExecutionLimits::default()).unwrap();

    let pre_view = ActualCustodyView::from_interpreter_session(&session).expect("Pending view");
    assert_eq!(pre_view.primary(), CustodyPrimaryState::Pending);
    assert_eq!(pre_view.fuel_spent(), 0);
    assert_eq!(pre_view.live_sensor_count(), 0);
    assert_eq!(pre_view.entries_high_water(), 0);

    let _ = session.advance().expect("Sentinel Warning completion");
    let post_view = ActualCustodyView::from_interpreter_session(&session).expect("Complete view");
    assert!(post_view.is_finished());
    assert!(!post_view.is_stopped());
    assert_eq!(post_view.live_sensor_count(), 0);
    assert_eq!(post_view.entries_high_water(), 1);
    assert_eq!(post_view.next_sensor_identity(), 2);
    assert_eq!(
        post_view.slots(),
        &[CustodySlotSnapshot {
            slot_index: 0,
            occupied: false,
            generation: 2,
            sensor_identity: None,
        }]
    );

    // Dropping ActualCustodyView is strictly non-owning and leaves session untouched.
    let fuel_after_first = post_view.fuel_spent();
    drop(post_view);
    let post_view_again =
        ActualCustodyView::from_interpreter_session(&session).expect("second Complete view");
    assert_eq!(post_view_again.fuel_spent(), fuel_after_first);
}

#[test]
fn native_session_loader_fails_closed_on_missing_corrupt_invalid_limits_or_tampered_profile() {
    let scratch = TestScratch::new("offline-fail-closed");
    let mut exec = prepare_sensor_program(SENSOR_FINISH_BOW, "sample", Scenario::Sample, 1);

    // On unsupported hosts (outside Linux x86_64 and Windows x86_64), in-process
    // shared-object sessions fail closed immediately with UnsupportedPlatform.
    let Some(host_target) = NativeTarget::host() else {
        let missing_so = scratch.dir.join("nonexistent.so");
        let err = NativeExecutionSessionV2::from_shared_object(
            &exec,
            "sample",
            NativeBackend::C,
            &missing_so,
            ExecutionLimits::default(),
        )
        .err()
        .expect("unsupported host session must fail closed");
        assert!(matches!(err, NativeSessionError::UnsupportedPlatform(_)));
        assert!(!err.to_string().as_bytes().contains(&0x60));
        return;
    };

    let suffix = host_target.shared_library_suffix();

    // 1. Missing shared-object file fails closed with ArtifactIo.
    let missing_so = scratch.dir.join(format!("nonexistent{suffix}"));
    assert!(matches!(
        NativeExecutionSessionV2::from_shared_object(
            &exec,
            "sample",
            NativeBackend::C,
            &missing_so,
            ExecutionLimits::default(),
        ),
        Err(NativeSessionError::ArtifactIo(_))
    ));

    // 2. Non-ELF / non-PE shared-object file fails closed before dlopen / LoadLibraryW.
    let non_dso = scratch.dir.join(format!("not_a_shared_object{suffix}"));
    fs::write(&non_dso, b"not a native shared library").unwrap();
    assert!(matches!(
        NativeExecutionSessionV2::from_shared_object(
            &exec,
            "sample",
            NativeBackend::C,
            &non_dso,
            ExecutionLimits::default(),
        ),
        Err(NativeSessionError::DlopenFailed(_))
    ));

    // 3. Corrupt container with magic prefix fails closed with DlopenFailed.
    let corrupt_dso = scratch.dir.join(format!("corrupt_dso{suffix}"));
    let corrupt_bytes: &[u8] = match host_target.object_format() {
        ObjectFormat::Elf => b"\x7fELF\x02\x01\x01corrupt-truncated-header",
        ObjectFormat::PeCoff => b"MZ\x90\x00corrupt-truncated-pe-header",
    };
    fs::write(&corrupt_dso, corrupt_bytes).unwrap();
    assert!(matches!(
        NativeExecutionSessionV2::from_shared_object(
            &exec,
            "sample",
            NativeBackend::C,
            &corrupt_dso,
            ExecutionLimits::default(),
        ),
        Err(NativeSessionError::DlopenFailed(_))
    ));

    // 4. Unvalidated ExecutionLimits (steps == 0) fail closed with InvalidLimits.
    let zero_steps = ExecutionLimits {
        steps: 0,
        ..ExecutionLimits::default()
    };
    assert!(matches!(
        NativeExecutionSessionV2::from_shared_object(
            &exec,
            "sample",
            NativeBackend::C,
            &corrupt_dso,
            zero_steps,
        ),
        Err(NativeSessionError::InvalidLimits(_))
    ));

    // 5. Tampered CheckedExecutable profile selection fails closed before loading.
    exec.trusted.as_mut().unwrap().catalog.selection =
        Selection::sensor_demo(Scenario::Critical, Grants::ALL, &["sample"])
            .unwrap()
            .with_sensor_limit(1)
            .unwrap();
    assert!(matches!(
        NativeExecutionSessionV2::from_shared_object(
            &exec,
            "sample",
            NativeBackend::C,
            &corrupt_dso,
            ExecutionLimits::default(),
        ),
        Err(NativeSessionError::InvalidLimits(_))
    ));
}

// ============================================================================
// Live 3-Way Native Toolchain & Shared-Object Matrix (executed in Linux and
// Windows authentic-parity CI jobs and locally via BOWFIN_LLC)
// ============================================================================

#[test]
#[ignore = "requires pinned llc-18 (or BOWFIN_LLC) and authentic gcc; run with --ignored"]
fn stage_n2b2b_dlopen_handshake_association_and_dual_dso_isolation_controls() {
    let host_target =
        NativeTarget::host().expect("Stage N2B-2b controls require a supported host target");
    let (llc, gcc) = resolve_native_toolchains();
    let scratch = TestScratch::new("dso-controls");

    let rt_h = scratch.dir.join("bowfin_rt_v2.h");
    fs::write(&rt_h, BOWFIN_RT_V2_H).unwrap();

    let build_rogue_so = |name: &str, c_body: &str| -> PathBuf {
        let src = scratch.dir.join(format!("{name}.c"));
        let so = scratch.dir.join(format!(
            "{}{name}{}",
            host_target.shared_library_prefix(),
            host_target.shared_library_suffix()
        ));
        fs::write(&src, c_body).unwrap();
        let mut cmd = Command::new(&gcc);
        match host_target.object_format() {
            ObjectFormat::Elf => {
                cmd.args([
                    "-std=c17",
                    "-O0",
                    "-m64",
                    "-shared",
                    "-fPIC",
                    "-DBOWFIN_RT_V2_SHARED_OBJECT",
                    "-Wl,-Bsymbolic,-z,relro,-z,now,-z,noexecstack",
                    "-I",
                ]);
            }
            ObjectFormat::PeCoff => {
                cmd.args([
                    "-std=c17",
                    "-O0",
                    "-m64",
                    "-shared",
                    "-static",
                    "-DBOWFIN_RT_V2_SHARED_OBJECT",
                    "-Wl,--nxcompat,--dynamicbase,--high-entropy-va",
                    "-I",
                ]);
            }
        }
        let out = cmd
            .arg(&scratch.dir)
            .arg(&src)
            .arg("-o")
            .arg(&so)
            .output()
            .expect("compile rogue DSO");
        assert!(
            out.status.success(),
            "rogue DSO compile failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        so
    };

    let sample_exec = prepare_sensor_program(SENSOR_FINISH_BOW, "sample", Scenario::Sample, 1);

    // 1. DSO lacking bowfin_v2_runtime_handshake fails closed and auto-closes.
    let no_handshake_so =
        build_rogue_so("no_handshake", "int placeholder_sym(void) { return 0; }\n");
    assert!(matches!(
        NativeExecutionSessionV2::from_shared_object(
            &sample_exec,
            "sample",
            NativeBackend::C,
            &no_handshake_so,
            ExecutionLimits::default(),
        ),
        Err(NativeSessionError::MissingSymbol {
            symbol: "bowfin_v2_runtime_handshake",
            ..
        })
    ));

    // 2. DSO exporting all 9 symbols with wrong ABI version (v3 instead of v4)
    //    passes container auditing, loads cleanly, fails verify_runtime_handshake
    //    with HandshakeMismatch, and unmaps/removes its staged scratch directory.
    let wrong_abi_so = build_rogue_so(
        "wrong_abi",
        "#define BOWFIN_V2_DEFINING_MODULE_META 1\n\
         #include \"bowfin_rt_v2.h\"\n\
         BOWFIN_RT_V2_SESSION_EXPORT const BowfinRuntimeHandshakeV2 bowfin_v2_runtime_handshake = {\n\
             3u, (uint32_t)sizeof(BowfinExecCtx), (uint32_t)_Alignof(BowfinExecCtx),\n\
             (uint32_t)sizeof(BowfinModuleMetaV2), (uint32_t)sizeof(BowfinCustodySessionV2),\n\
             (uint32_t)_Alignof(BowfinCustodySessionV2), BOWFIN_V2_MAX_CUSTODY_SLOTS,\n\
             BOWFIN_V2_MAX_AUDIT_EVENTS\n\
         };\n\
         BOWFIN_RT_V2_SESSION_EXPORT const BowfinModuleMetaV2 bowfin_v2_module_meta = { 3u };\n\
         BOWFIN_RT_V2_SESSION_EXPORT void bowfin_rt_v2_ctx_init(BowfinExecCtx *c, uint64_t s, uint32_t d, uint32_t e, uint32_t t) { (void)c; (void)s; (void)d; (void)e; (void)t; }\n\
         BOWFIN_RT_V2_SESSION_EXPORT int bowfin_rt_v2_custody_session_init(BowfinCustodySessionV2 *s, uint32_t sc, uint32_t g, uint32_t l) { (void)s; (void)sc; (void)g; (void)l; return 0; }\n\
         BOWFIN_RT_V2_SESSION_EXPORT int bowfin_rt_v2_ctx_bind_sensor_demo(BowfinExecCtx *c, BowfinCustodySessionV2 *s) { (void)c; (void)s; return 0; }\n\
         BOWFIN_RT_V2_SESSION_EXPORT int bowfin_rt_v2_ctx_bind_host_ops(BowfinExecCtx *c, BowfinCustodySessionV2 *s, const BowfinHostOpsV2 *o) { (void)c; (void)s; (void)o; return 0; }\n\
         BOWFIN_RT_V2_SESSION_EXPORT const BowfinHostOpsV2 *bowfin_rt_v2_sensor_demo_host_ops(void) { return NULL; }\n\
         BOWFIN_RT_V2_SESSION_EXPORT int bowfin_rt_v2_n2b_slots_are_zeroed(const BowfinExecCtx *c) { (void)c; return 0; }\n\
         BOWFIN_RT_V2_SESSION_EXPORT BowfinStatus bowfin_rt_v2_invoke_root(BowfinExecCtx *c, const BowfinModuleMetaV2 *m, void *r) { (void)c; (void)m; (void)r; return BOWFIN_STATUS_INTERNAL_INTEGRITY; }\n",
    );
    assert!(matches!(
        NativeExecutionSessionV2::from_shared_object(
            &sample_exec,
            "sample",
            NativeBackend::C,
            &wrong_abi_so,
            ExecutionLimits::default(),
        ),
        Err(NativeSessionError::HandshakeMismatch(_))
    ));

    // 3. DSO with valid handshake but missing bowfin_v2_module_meta fails closed.
    let no_meta_so = build_rogue_so(
        "no_meta",
        "#include \"bowfin_rt_v2.h\"\n\
         BOWFIN_RT_V2_SESSION_EXPORT const BowfinRuntimeHandshakeV2 bowfin_v2_runtime_handshake = {\n\
             BOWFIN_ABI_V2_VERSION, (uint32_t)sizeof(BowfinExecCtx),\n\
             (uint32_t)_Alignof(BowfinExecCtx), (uint32_t)sizeof(BowfinModuleMetaV2),\n\
             (uint32_t)sizeof(BowfinCustodySessionV2), (uint32_t)_Alignof(BowfinCustodySessionV2),\n\
             BOWFIN_V2_MAX_CUSTODY_SLOTS, BOWFIN_V2_MAX_AUDIT_EVENTS\n\
         };\n",
    );
    assert!(matches!(
        NativeExecutionSessionV2::from_shared_object(
            &sample_exec,
            "sample",
            NativeBackend::C,
            &no_meta_so,
            ExecutionLimits::default(),
        ),
        Err(NativeSessionError::MissingSymbol {
            symbol: "bowfin_v2_module_meta",
            ..
        })
    ));

    // 4. Compile real LLVM and C17 shared objects for sensor_finish.bow and
    // verify cross-program, cross-root, and cross-profile association guards.
    let (sample_llvm_so, sample_c17_so) =
        compile_dual_shared_objects(&sample_exec, "sample", &scratch, "sample", &llc, &gcc);

    // Verify neither compiled shared object exports an OS main symbol or carries
    // the 82 KB standalone bowfin_host_custody_session .bss global.
    for (label, so_path) in [("llvm", &sample_llvm_so), ("c17", &sample_c17_so)] {
        match host_target.object_format() {
            ObjectFormat::Elf => {
                let nm_out = Command::new("nm")
                    .arg("--defined-only")
                    .arg(so_path)
                    .output()
                    .expect("run nm on shared object");
                assert!(nm_out.status.success());
                let nm_text = String::from_utf8_lossy(&nm_out.stdout);
                assert!(
                    !nm_text.contains("bowfin_host_custody_session"),
                    "{label}: shared object must not contain static .bss bowfin_host_custody_session"
                );
                assert!(
                    !nm_text
                        .lines()
                        .any(|line| line.split_whitespace().last() == Some("main")),
                    "{label}: shared object must not define OS main()"
                );
                assert!(
                    nm_text.contains("bowfin_v2_runtime_handshake")
                        && nm_text.contains("bowfin_v2_module_meta")
                        && nm_text.contains("bowfin_rt_v2_invoke_root"),
                    "{label}: shared object missing required BowfinAbiV2 exports"
                );
            }
            ObjectFormat::PeCoff => {
                let dll_bytes = fs::read(so_path).expect("read compiled Windows DLL");
                let exports = audit_pe_coff_dll_bytes(&dll_bytes, label)
                    .expect("compiled Windows DLL must pass PE32+ hardening and export audit");
                for req in REQUIRED_PE_DLL_EXPORTS {
                    assert!(
                        exports.iter().any(|s| s == req),
                        "{label}: Windows DLL missing required export {req}"
                    );
                }
                assert!(
                    !exports.iter().any(|s| {
                        s == "main"
                            || s == "bowfin_rt_v2_host_main"
                            || s == "bowfin_host_custody_session"
                    }),
                    "{label}: Windows DLL must not export standalone host symbols"
                );
                let max_bss = max_pe_bss_section_virtual_size(&dll_bytes);
                let custody_bytes = std::mem::size_of::<BowfinCustodySessionV2>() as u32;
                assert!(
                    max_bss < custody_bytes,
                    "{label}: Windows DLL .bss VirtualSize ({max_bss}) indicates standalone bowfin_host_custody_session ({custody_bytes} bytes) was not omitted"
                );
            }
        }
    }

    // Cross-program substitution: sensor_finish.bow DSO rejected for sentinel.bow.
    let sentinel_exec = prepare_sensor_program(SENTINEL_BOW, "monitor", Scenario::Warning, 1);
    assert!(matches!(
        NativeExecutionSessionV2::from_shared_object(
            &sentinel_exec,
            "monitor",
            NativeBackend::Llvm,
            &sample_llvm_so,
            ExecutionLimits::default(),
        ),
        Err(NativeSessionError::ModuleAssociationMismatch(_))
    ));

    // Cross-profile scenario substitution: Sample DSO rejected for Warning plan.
    let warning_sample_exec =
        prepare_sensor_program(SENSOR_FINISH_BOW, "sample", Scenario::Warning, 1);
    assert!(matches!(
        NativeExecutionSessionV2::from_shared_object(
            &warning_sample_exec,
            "sample",
            NativeBackend::C,
            &sample_c17_so,
            ExecutionLimits::default(),
        ),
        Err(NativeSessionError::ModuleAssociationMismatch(_))
    ));

    // Cross-profile sensor_limit substitution: limit=1 DSO rejected for limit=2 plan.
    let limit2_sample_exec =
        prepare_sensor_program(SENSOR_FINISH_BOW, "sample", Scenario::Sample, 2);
    assert!(matches!(
        NativeExecutionSessionV2::from_shared_object(
            &limit2_sample_exec,
            "sample",
            NativeBackend::Llvm,
            &sample_llvm_so,
            ExecutionLimits::default(),
        ),
        Err(NativeSessionError::ModuleAssociationMismatch(_))
    ));

    // Cross-root substitution inside the same multi-root program.
    let two_root_src = "fn alpha() -> Result<success: FinishReceipt, failure: SensorError> effects io { let s = sensor_open() or return; return sensor_finish(s); }\n\
                        fn beta() -> Result<success: FinishReceipt, failure: SensorError> effects io { let s = sensor_open() or return; return sensor_finish(s); }";
    let two_root_sel = Selection::sensor_demo(Scenario::Sample, Grants::ALL, &["alpha", "beta"])
        .unwrap()
        .with_sensor_limit(1)
        .unwrap();
    let two_root_exec =
        prepare_execution_with_profile(two_root_src, AdmissionLimits::default(), &two_root_sel)
            .unwrap();
    let (alpha_llvm_so, _) =
        compile_dual_shared_objects(&two_root_exec, "alpha", &scratch, "alpha", &llc, &gcc);
    assert!(matches!(
        NativeExecutionSessionV2::from_shared_object(
            &two_root_exec,
            "beta",
            NativeBackend::Llvm,
            &alpha_llvm_so,
            ExecutionLimits::default(),
        ),
        Err(NativeSessionError::ModuleAssociationMismatch(_))
    ));

    // 5. Simultaneous multi-DSO and same-DSO session isolation + zero interpreter steps.
    let (sentinel_llvm_so, sentinel_c17_so) =
        compile_dual_shared_objects(&sentinel_exec, "monitor", &scratch, "sentinel", &llc, &gcc);

    reset_execution_observations();

    // Open four sessions simultaneously in the same process:
    // - two sharing sentinel_llvm_so (one cut mid-acquisition with 1 live Sensor, one full run)
    // - two sharing sentinel_c17_so (one cut mid-acquisition with 1 live Sensor, one full run)
    // plus one resource-free ordinary session verifying n2b_slots_are_zeroed().
    let cut_limits = ExecutionLimits {
        steps: 95,
        ..ExecutionLimits::default()
    };
    let mut llvm_cut = NativeExecutionSessionV2::from_shared_object(
        &sentinel_exec,
        "monitor",
        NativeBackend::Llvm,
        &sentinel_llvm_so,
        cut_limits,
    )
    .expect("open llvm_cut");
    let mut llvm_full = NativeExecutionSessionV2::from_shared_object(
        &sentinel_exec,
        "monitor",
        NativeBackend::Llvm,
        &sentinel_llvm_so,
        ExecutionLimits::default(),
    )
    .expect("open llvm_full");
    let mut c17_cut = NativeExecutionSessionV2::from_shared_object(
        &sentinel_exec,
        "monitor",
        NativeBackend::C,
        &sentinel_c17_so,
        cut_limits,
    )
    .expect("open c17_cut");
    let mut c17_full = NativeExecutionSessionV2::from_shared_object(
        &sentinel_exec,
        "monitor",
        NativeBackend::C,
        &sentinel_c17_so,
        ExecutionLimits::default(),
    )
    .expect("open c17_full");

    assert_eq!(
        llvm_cut.advance().unwrap_err().kind,
        ErrorKind::ConfiguredLimit("steps")
    );
    assert_eq!(llvm_cut.live_sensors(), 1);

    // Running llvm_full on the exact same dlopen-mapped DSO must neither see nor
    // disturb llvm_cut's retained live Sensor in slot 0.
    let full_res = llvm_full.advance().expect("llvm_full succeeds").clone();
    assert_eq!(llvm_full.live_sensors(), 0);
    assert_eq!(llvm_cut.live_sensors(), 1);

    assert_eq!(
        c17_cut.advance().unwrap_err().kind,
        ErrorKind::ConfiguredLimit("steps")
    );
    assert_eq!(c17_cut.live_sensors(), 1);
    assert_eq!(c17_full.advance().expect("c17_full succeeds"), &full_res);
    assert_eq!(c17_full.live_sensors(), 0);
    assert_eq!(c17_cut.live_sensors(), 1);

    let llvm_cut_view = llvm_cut.actual_custody_view().unwrap();
    let c17_cut_view = c17_cut.actual_custody_view().unwrap();
    assert_eq!(
        llvm_cut_view.corresponds_to(&c17_cut_view),
        CustodyCorrespondence::Equal
    );

    let llvm_full_view = llvm_full.actual_custody_view().unwrap();
    let c17_full_view = c17_full.actual_custody_view().unwrap();
    assert_eq!(
        llvm_full_view.corresponds_to(&c17_full_view),
        CustodyCorrespondence::Equal
    );

    // Also verify a resource-free DSO session keeps all Stage N2B tail fields zeroed.
    let ord_exec = prepare_execution(
        include_str!("../../../examples/ordinary_run.bow"),
        AdmissionLimits::default(),
    )
    .unwrap();
    let mut ord_cfg = NativeSessionConfigV2::new(NativeBackend::Llvm, ExecutionLimits::default());
    ord_cfg.llc_override = Some(llc);
    ord_cfg.gcc_override = Some(gcc);
    let mut ord_session =
        NativeExecutionSessionV2::new(&ord_exec, "demo", &ord_cfg).expect("ordinary DSO session");
    assert!(ord_session.n2b_slots_are_zeroed());
    assert!(ord_session.advance().is_ok());
    assert!(ord_session.n2b_slots_are_zeroed());
    assert_eq!(
        ord_session.actual_custody_view(),
        Err(CustodyViewError::MissingTrustedSession)
    );

    // Zero interpreter Machine starts or steps occurred across native session creation,
    // dlopen loading, root advancement, and ActualCustodyView projection.
    assert_eq!(machine_steps(), 0);
    assert_eq!(execution_observations().1, 0);

    // During repeated native advance() and ActualCustodyView projection on already-open
    // sessions, both ENTRY_CHECKS and MACHINE_STARTS remain strictly (0, 0).
    reset_execution_observations();
    let _ = llvm_full.advance();
    let _ = c17_full.advance();
    let _ = llvm_full.actual_custody_view().unwrap();
    let _ = c17_full.actual_custody_view().unwrap();
    assert_eq!(machine_steps(), 0);
    assert_eq!(execution_observations(), (0, 0));
}

#[test]
#[ignore = "requires pinned llc-18 (or BOWFIN_LLC) and authentic gcc; run with --ignored"]
fn stage_n2b2b_case_a_acquisition_no_ownership_gap_and_open_receipt_cut() {
    let (llc, gcc) = resolve_native_toolchains();
    let scratch = TestScratch::new("case-a-open");

    // 1. Recoverable open failures (NoSensor -> Error(1), OpenIoFailure -> Error(3))
    // and successful acquisition followed by live-sensor cap exhaustion (sensor_limit = 1, 2).
    let cap_src = "fn demo() -> Result<success: bool, failure: SensorError> effects io {\n\
        let first = sensor_open() or return;\n\
        let second = sensor_open() or return;\n\
        let third = sensor_open() or return;\n\
        let d3 = sensor_finish(third) or return;\n\
        let d2 = sensor_finish(second) or return;\n\
        let d1 = sensor_finish(first) or return;\n\
        return Ok(true);\n\
    }";

    for scenario in [Scenario::NoSensor, Scenario::OpenIoFailure] {
        let exec = prepare_sensor_program(cap_src, "demo", scenario, 2);
        let (llvm_so, c17_so) =
            compile_dual_shared_objects(&exec, "demo", &scratch, "open_err", &llc, &gcc);
        let mut interp = ExecutionSession::new(
            &exec,
            exec.entry("demo").unwrap(),
            ExecutionLimits::default(),
        )
        .unwrap();
        let mut llvm = NativeExecutionSessionV2::from_shared_object(
            &exec,
            "demo",
            NativeBackend::Llvm,
            &llvm_so,
            ExecutionLimits::default(),
        )
        .unwrap();
        let mut c17 = NativeExecutionSessionV2::from_shared_object(
            &exec,
            "demo",
            NativeBackend::C,
            &c17_so,
            ExecutionLimits::default(),
        )
        .unwrap();
        assert!(interp.advance().is_ok());
        assert!(llvm.advance().is_ok());
        assert!(c17.advance().is_ok());
        let iv = ActualCustodyView::from_interpreter_session(&interp).unwrap();
        let lv = llvm.actual_custody_view().unwrap();
        let cv = c17.actual_custody_view().unwrap();
        assert_eq!(iv.live_sensor_count(), 0);
        assert_eq!(iv.entries_high_water(), 0);
        assert_three_way_views_equal(&exec, &iv, &lv, &cv, 4096, "open recoverable error");
    }

    for live_cap in [1usize, 2usize] {
        let exec = prepare_sensor_program(cap_src, "demo", Scenario::Sample, live_cap);
        let (llvm_so, c17_so) = compile_dual_shared_objects(
            &exec,
            "demo",
            &scratch,
            &format!("open_cap_{live_cap}"),
            &llc,
            &gcc,
        );
        let mut interp = ExecutionSession::new(
            &exec,
            exec.entry("demo").unwrap(),
            ExecutionLimits::default(),
        )
        .unwrap();
        let mut llvm = NativeExecutionSessionV2::from_shared_object(
            &exec,
            "demo",
            NativeBackend::Llvm,
            &llvm_so,
            ExecutionLimits::default(),
        )
        .unwrap();
        let mut c17 = NativeExecutionSessionV2::from_shared_object(
            &exec,
            "demo",
            NativeBackend::C,
            &c17_so,
            ExecutionLimits::default(),
        )
        .unwrap();
        assert_eq!(
            interp.advance().unwrap_err().kind,
            ErrorKind::ConfiguredLimit("live Sensor count")
        );
        assert_eq!(
            llvm.advance().unwrap_err().kind,
            ErrorKind::ConfiguredLimit("live Sensor count")
        );
        assert_eq!(
            c17.advance().unwrap_err().kind,
            ErrorKind::ConfiguredLimit("live Sensor count")
        );
        let iv = ActualCustodyView::from_interpreter_session(&interp).unwrap();
        let lv = llvm.actual_custody_view().unwrap();
        let cv = c17.actual_custody_view().unwrap();
        assert_eq!(iv.live_sensor_count(), live_cap);
        assert_three_way_views_equal(&exec, &iv, &lv, &cv, 4096, "open live_cap exhaustion");
    }

    // 2. Bounded physical-failure cuts on sensor_open across BeforeHandoff,
    // HandoffAccepted, BeforeAttempt, and BeforeDelivery (proving zero ownership gap).
    let exec = prepare_sensor_program(SENSOR_FINISH_BOW, "sample", Scenario::Sample, 1);
    let contract = contract::Contract::extract(
        &exec,
        exec.entry("sample").unwrap(),
        contract::Limits::default(),
    )
    .unwrap();
    let (llvm_so, c17_so) =
        compile_dual_shared_objects(&exec, "sample", &scratch, "open_phases", &llc, &gcc);

    for (replay_phase, native_phase) in [
        (ReplayPhase::BeforeHandoff, NativeHostPhaseV2::BeforeHandoff),
        (
            ReplayPhase::HandoffAccepted,
            NativeHostPhaseV2::HandoffAccepted,
        ),
        (ReplayPhase::BeforeAttempt, NativeHostPhaseV2::BeforeAttempt),
        (ReplayPhase::Delivery, NativeHostPhaseV2::BeforeDelivery),
    ] {
        let failures = [Address {
            site: ReplaySite::Invocation(0),
            activation: 0,
            occurrence: 1,
            phase: replay_phase,
        }];
        let mut interp = conformance::Session::new_controlled(
            &contract,
            controlled_execution_limits(),
            generous_conformance_limits(),
            ReplayInput {
                responses: None,
                failures: &failures,
                limits: generous_replay_limits(),
            },
        )
        .unwrap();
        let ctrl = NativeHostControlV2 {
            strict_responses: false,
            responses: Vec::new(),
            release_outcomes: Vec::new(),
            phase_cuts: vec![(0, 0, native_phase)],
        };
        let mut llvm = NativeExecutionSessionV2::from_shared_object_controlled(
            &exec,
            "sample",
            NativeBackend::Llvm,
            &llvm_so,
            controlled_execution_limits(),
            ctrl.clone(),
        )
        .unwrap();
        let mut c17 = NativeExecutionSessionV2::from_shared_object_controlled(
            &exec,
            "sample",
            NativeBackend::C,
            &c17_so,
            controlled_execution_limits(),
            ctrl,
        )
        .unwrap();

        assert_eq!(
            interp.advance().unwrap_err().kind,
            ErrorKind::Host("modeled abstract Host")
        );
        assert_eq!(
            llvm.advance().unwrap_err().kind,
            ErrorKind::Host("modeled abstract Host")
        );
        assert_eq!(
            c17.advance().unwrap_err().kind,
            ErrorKind::Host("modeled abstract Host")
        );

        let iv = ActualCustodyView::from_conformance_session(&interp).unwrap();
        let lv = llvm.actual_custody_view().unwrap();
        let cv = c17.actual_custody_view().unwrap();

        if native_phase == NativeHostPhaseV2::BeforeDelivery {
            // Post-open / pre-delivery physical cut: Sensor(0) is already live in
            // slot 0 (generation 1) and owned by PendingOpenReceipt with zero gap.
            assert_eq!(iv.live_sensor_count(), 1);
            assert_eq!(
                iv.live_sensors(),
                &[CustodyLiveSensor {
                    sensor_identity: 0,
                    slot_index: 0,
                    generation: 1,
                    holder: CustodyHolder::PendingOpenReceipt { ordinal: 0 },
                }]
            );
            assert!(!iv
                .events()
                .iter()
                .any(|e| matches!(e, TrustedEvent::Published(0, _))));
        } else {
            assert_eq!(iv.live_sensor_count(), 0);
        }

        assert_three_way_views_equal(
            &exec,
            &iv,
            &lv,
            &cv,
            4096,
            &format!("sensor_open phase {native_phase:?}"),
        );
    }

    // 3. Controlled OpenError(1) via new_controlled across both backends.
    let open_err_items = [ReplayItem {
        address: Address {
            site: ReplaySite::Invocation(0),
            activation: 0,
            occurrence: 1,
            phase: ReplayPhase::Response,
        },
        response: ReplayResponse::Error(exec.trusted.as_ref().unwrap().catalog.error, 1, 0),
    }];
    let mut oe_i = conformance::Session::new_controlled(
        &contract,
        controlled_execution_limits(),
        generous_conformance_limits(),
        ReplayInput {
            responses: Some(&open_err_items),
            failures: &[],
            limits: generous_replay_limits(),
        },
    )
    .unwrap();
    let oe_ctrl = NativeHostControlV2 {
        strict_responses: true,
        responses: vec![(0, NativeControlledResponseV2::OpenError(1))],
        release_outcomes: Vec::new(),
        phase_cuts: Vec::new(),
    };
    let mut oe_cfg_l =
        NativeSessionConfigV2::new(NativeBackend::Llvm, controlled_execution_limits());
    oe_cfg_l.llc_override = Some(llc.clone());
    oe_cfg_l.gcc_override = Some(gcc.clone());
    let mut oe_cfg_c = NativeSessionConfigV2::new(NativeBackend::C, controlled_execution_limits());
    oe_cfg_c.llc_override = Some(llc);
    oe_cfg_c.gcc_override = Some(gcc);
    let mut oe_l =
        NativeExecutionSessionV2::new_controlled(&exec, "sample", &oe_cfg_l, oe_ctrl.clone())
            .unwrap();
    let mut oe_c =
        NativeExecutionSessionV2::new_controlled(&exec, "sample", &oe_cfg_c, oe_ctrl).unwrap();
    assert!(oe_i.advance().is_ok() && oe_l.advance().is_ok() && oe_c.advance().is_ok());
    assert_three_way_views_equal(
        &exec,
        &ActualCustodyView::from_conformance_session(&oe_i).unwrap(),
        &oe_l.actual_custody_view().unwrap(),
        &oe_c.actual_custody_view().unwrap(),
        4096,
        "new_controlled OpenError(1)",
    );
}

#[test]
#[ignore = "requires pinned llc-18 (or BOWFIN_LLC) and authentic gcc; run with --ignored"]
fn stage_n2b2b_case_b_borrowed_read_preserves_owner_across_aliases_and_helpers() {
    let (llc, gcc) = resolve_native_toolchains();
    let scratch = TestScratch::new("case-b-read");

    let borrow_src = "record PairSummary { a1: Reading, a2: Reading, b1: Reading, b2: Reading }\n\
        fn read_via_helper(shared_sensor: &Sensor) -> Result<success: Reading, failure: SensorError> effects io {\n\
            let alias = shared_sensor;\n\
            return sensor_read(alias);\n\
        }\n\
        fn demo() -> Result<success: PairSummary, failure: SensorError> effects io {\n\
            let first = sensor_open() or return;\n\
            let second = sensor_open() or return;\n\
            let r_first_ref = &first;\n\
            let b1 = read_via_helper(&second) or return;\n\
            let a1 = sensor_read(r_first_ref) or return;\n\
            let a2 = read_via_helper(r_first_ref) or return;\n\
            let b2 = sensor_read(&second) or return;\n\
            let done_second = sensor_finish(second) or return;\n\
            let done_first = sensor_finish(first) or return;\n\
            return Ok(PairSummary { a1: a1, a2: a2, b1: b1, b2: b2 });\n\
        }";

    for scenario in [
        Scenario::Warning,
        Scenario::Critical,
        Scenario::NoSample,
        Scenario::ReadIoFailure,
    ] {
        let exec = prepare_sensor_program(borrow_src, "demo", scenario, 2);
        let (llvm_so, c17_so) = compile_dual_shared_objects(
            &exec,
            "demo",
            &scratch,
            &format!("borrow_{scenario:?}"),
            &llc,
            &gcc,
        );

        let mut interp = ExecutionSession::new(
            &exec,
            exec.entry("demo").unwrap(),
            ExecutionLimits::default(),
        )
        .unwrap();
        let mut llvm = NativeExecutionSessionV2::from_shared_object(
            &exec,
            "demo",
            NativeBackend::Llvm,
            &llvm_so,
            ExecutionLimits::default(),
        )
        .unwrap();
        let mut c17 = NativeExecutionSessionV2::from_shared_object(
            &exec,
            "demo",
            NativeBackend::C,
            &c17_so,
            ExecutionLimits::default(),
        )
        .unwrap();

        assert_eq!(interp.advance(), llvm.advance());
        assert_eq!(interp.advance(), c17.advance());

        let iv = ActualCustodyView::from_interpreter_session(&interp).unwrap();
        let lv = llvm.actual_custody_view().unwrap();
        let cv = c17.actual_custody_view().unwrap();
        assert_eq!(iv.live_sensor_count(), 0);
        assert_eq!(iv.entries_high_water(), 2);
        assert_three_way_views_equal(&exec, &iv, &lv, &cv, 4096, "borrowed read full lifecycle");

        // Also cut midway through the borrowed reads (after both Sensors are open)
        // to prove both live Sensors remain in ActiveExecution custody un-consumed.
        let mid_fuel = ExecutionLimits {
            steps: iv.fuel_spent() / 2,
            ..ExecutionLimits::default()
        };
        let mut i_cut =
            ExecutionSession::new(&exec, exec.entry("demo").unwrap(), mid_fuel).unwrap();
        let mut l_cut = NativeExecutionSessionV2::from_shared_object(
            &exec,
            "demo",
            NativeBackend::Llvm,
            &llvm_so,
            mid_fuel,
        )
        .unwrap();
        let mut c_cut = NativeExecutionSessionV2::from_shared_object(
            &exec,
            "demo",
            NativeBackend::C,
            &c17_so,
            mid_fuel,
        )
        .unwrap();
        let _ = i_cut.advance();
        let _ = l_cut.advance();
        let _ = c_cut.advance();
        let iv_cut = ActualCustodyView::from_interpreter_session(&i_cut).unwrap();
        let lv_cut = l_cut.actual_custody_view().unwrap();
        let cv_cut = c_cut.actual_custody_view().unwrap();
        assert_eq!(iv_cut.live_sensor_count(), 2);
        assert!(iv_cut
            .live_sensors()
            .iter()
            .all(|s| s.holder == CustodyHolder::ActiveExecution));
        assert_three_way_views_equal(&exec, &iv_cut, &lv_cut, &cv_cut, 4096, "borrowed read cut");
    }
}

#[test]
#[ignore = "requires pinned llc-18 (or BOWFIN_LLC) and authentic gcc; run with --ignored"]
fn stage_n2b2b_case_c_completion_partial_prefix_and_combined_sentinel_errors() {
    let (llc, gcc) = resolve_native_toolchains();
    let scratch = TestScratch::new("case-c-partial");

    // 1. sensor_finish.bow under FinishPartialIoFailure.
    let sf_exec = prepare_sensor_program(
        SENSOR_FINISH_BOW,
        "sample",
        Scenario::FinishPartialIoFailure,
        1,
    );
    let (sf_llvm_so, sf_c17_so) =
        compile_dual_shared_objects(&sf_exec, "sample", &scratch, "sf_partial", &llc, &gcc);
    let mut sf_i = ExecutionSession::new(
        &sf_exec,
        sf_exec.entry("sample").unwrap(),
        ExecutionLimits::default(),
    )
    .unwrap();
    let mut sf_l = NativeExecutionSessionV2::from_shared_object(
        &sf_exec,
        "sample",
        NativeBackend::Llvm,
        &sf_llvm_so,
        ExecutionLimits::default(),
    )
    .unwrap();
    let mut sf_c = NativeExecutionSessionV2::from_shared_object(
        &sf_exec,
        "sample",
        NativeBackend::C,
        &sf_c17_so,
        ExecutionLimits::default(),
    )
    .unwrap();
    assert_eq!(sf_i.advance(), sf_l.advance());
    assert_eq!(sf_i.advance(), sf_c.advance());
    let sf_iv = ActualCustodyView::from_interpreter_session(&sf_i).unwrap();
    let sf_lv = sf_l.actual_custody_view().unwrap();
    let sf_cv = sf_c.actual_custody_view().unwrap();
    assert!(sf_iv.events().contains(&TrustedEvent::FinishPrefix(2, 1)));
    assert_three_way_views_equal(
        &sf_exec,
        &sf_iv,
        &sf_lv,
        &sf_cv,
        4096,
        "sensor_finish FinishPartialIoFailure",
    );

    // 2. Combined Sentinel read Error(2) + finish Error(3) with prefix_units = 1
    // across controlled Interpreter, Direct LLVM .so, and Restricted C17 .so.
    let sent_exec = prepare_sensor_program(SENTINEL_BOW, "monitor", Scenario::Sample, 1);
    let sent_contract = contract::Contract::extract(
        &sent_exec,
        sent_exec.entry("monitor").unwrap(),
        contract::Limits::default(),
    )
    .unwrap();
    let (sent_llvm_so, sent_c17_so) =
        compile_dual_shared_objects(&sent_exec, "monitor", &scratch, "sent_combined", &llc, &gcc);

    let approved = sent_exec.trusted.as_ref().unwrap();
    let catalog = &approved.catalog;
    let open_inv = approved
        .invocations
        .iter()
        .find(|p| p.operation == catalog.operations[0].id)
        .unwrap();
    let read_inv = approved
        .invocations
        .iter()
        .find(|p| p.operation == catalog.operations[1].id)
        .unwrap();
    let finish_inv = approved
        .invocations
        .iter()
        .filter(|p| p.completion.is_some())
        .min_by_key(|p| p.source.start)
        .unwrap();

    let mk_addr = |ordinal: usize, phase: ReplayPhase| Address {
        site: ReplaySite::Invocation(ordinal),
        activation: 0,
        occurrence: 1,
        phase,
    };
    let replay_responses = [
        ReplayItem {
            address: mk_addr(open_inv.ordinal, ReplayPhase::Response),
            response: ReplayResponse::Open(catalog.sensor),
        },
        ReplayItem {
            address: mk_addr(read_inv.ordinal, ReplayPhase::Response),
            response: ReplayResponse::Error(catalog.error, 2, 0),
        },
        ReplayItem {
            address: mk_addr(finish_inv.ordinal, ReplayPhase::Response),
            response: ReplayResponse::Error(catalog.error, 3, 1),
        },
        ReplayItem {
            address: Address {
                site: ReplaySite::Release(
                    sent_contract.entry(),
                    finish_inv.completion.as_ref().unwrap().cleanup.span,
                ),
                activation: 0,
                occurrence: 1,
                phase: ReplayPhase::ReleaseAttempt,
            },
            response: ReplayResponse::Release(
                Birth {
                    plan: open_inv.ordinal,
                    activation: 0,
                    occurrence: 1,
                },
                true,
            ),
        },
    ];
    let exec_limits = ExecutionLimits {
        steps: 512,
        call_depth: 8,
        ..ExecutionLimits::default()
    };
    let mut interp = conformance::Session::new_controlled(
        &sent_contract,
        exec_limits,
        generous_conformance_limits(),
        ReplayInput {
            responses: Some(&replay_responses),
            failures: &[],
            limits: generous_replay_limits(),
        },
    )
    .unwrap();

    let native_ctrl = NativeHostControlV2 {
        strict_responses: true,
        responses: vec![
            (0, NativeControlledResponseV2::OpenSuccess),
            (1, NativeControlledResponseV2::ReadError(2)),
            (
                2,
                NativeControlledResponseV2::FinishError {
                    code: 3,
                    prefix_units: 1,
                },
            ),
        ],
        release_outcomes: vec![(0, true)],
        phase_cuts: Vec::new(),
    };
    let mut llvm = NativeExecutionSessionV2::from_shared_object_controlled(
        &sent_exec,
        "monitor",
        NativeBackend::Llvm,
        &sent_llvm_so,
        exec_limits,
        native_ctrl.clone(),
    )
    .unwrap();
    let mut c17 = NativeExecutionSessionV2::from_shared_object_controlled(
        &sent_exec,
        "monitor",
        NativeBackend::C,
        &sent_c17_so,
        exec_limits,
        native_ctrl,
    )
    .unwrap();

    let i_res = interp
        .advance()
        .expect("controlled interpreter Sentinel")
        .clone();
    let l_res = llvm.advance().expect("controlled LLVM Sentinel").clone();
    let c_res = c17.advance().expect("controlled C17 Sentinel").clone();
    assert_eq!(i_res, l_res);
    assert_eq!(i_res, c_res);
    assert_eq!(llvm.controlled_usage_counts(), Some((3, 1, 0)));
    assert_eq!(c17.controlled_usage_counts(), Some((3, 1, 0)));

    let fields = extract_result_record_fields(&sent_exec, &i_res, ResultTag::Error);
    assert_eq!(fields["phase"], 3);
    assert_eq!(fields["problem"], 3);
    assert_eq!(fields["read_status"], 2);
    assert_eq!(fields["completion"], 2);
    assert_eq!(fields["observations"], 0);
    assert_eq!(fields["completed"], 0);

    let iv = ActualCustodyView::from_conformance_session(&interp).unwrap();
    let lv = llvm.actual_custody_view().unwrap();
    let cv = c17.actual_custody_view().unwrap();
    assert!(iv.events().contains(&TrustedEvent::FinishPrefix(2, 1)));
    assert_three_way_views_equal(
        &sent_exec,
        &iv,
        &lv,
        &cv,
        4096,
        "Sentinel combined read Error(2) + finish Error(3) prefix=1",
    );
}

#[test]
#[ignore = "requires pinned llc-18 (or BOWFIN_LLC) and authentic gcc; run with --ignored"]
fn stage_n2b2b_case_d_successful_release_followed_by_publication_cut() {
    let (llc, gcc) = resolve_native_toolchains();
    let scratch = TestScratch::new("case-d-pub-cut");

    // 1. Bounded physical publication cut (BeforeDelivery on sensor_finish) for
    // both Ok(1) and partial-prefix Error(3) outcomes.
    for scenario in [Scenario::Sample, Scenario::FinishPartialIoFailure] {
        let exec = prepare_sensor_program(SENSOR_FINISH_BOW, "sample", scenario, 1);
        let contract = contract::Contract::extract(
            &exec,
            exec.entry("sample").unwrap(),
            contract::Limits::default(),
        )
        .unwrap();
        let (llvm_so, c17_so) = compile_dual_shared_objects(
            &exec,
            "sample",
            &scratch,
            &format!("pub_cut_{scenario:?}"),
            &llc,
            &gcc,
        );
        let catalog = &exec.trusted.as_ref().unwrap().catalog;

        let failures = [Address {
            site: ReplaySite::Invocation(2),
            activation: 0,
            occurrence: 1,
            phase: ReplayPhase::Delivery,
        }];
        let mut interp = conformance::Session::new_controlled(
            &contract,
            controlled_execution_limits(),
            generous_conformance_limits(),
            ReplayInput {
                responses: None,
                failures: &failures,
                limits: generous_replay_limits(),
            },
        )
        .unwrap();
        let ctrl = NativeHostControlV2 {
            strict_responses: false,
            responses: Vec::new(),
            release_outcomes: Vec::new(),
            phase_cuts: vec![(2, 2, NativeHostPhaseV2::BeforeDelivery)],
        };
        let mut llvm = NativeExecutionSessionV2::from_shared_object_controlled(
            &exec,
            "sample",
            NativeBackend::Llvm,
            &llvm_so,
            controlled_execution_limits(),
            ctrl.clone(),
        )
        .unwrap();
        let mut c17 = NativeExecutionSessionV2::from_shared_object_controlled(
            &exec,
            "sample",
            NativeBackend::C,
            &c17_so,
            controlled_execution_limits(),
            ctrl,
        )
        .unwrap();

        assert_eq!(
            interp.advance().unwrap_err().kind,
            ErrorKind::Host("modeled abstract Host")
        );
        assert_eq!(
            llvm.advance().unwrap_err().kind,
            ErrorKind::Host("modeled abstract Host")
        );
        assert_eq!(
            c17.advance().unwrap_err().kind,
            ErrorKind::Host("modeled abstract Host")
        );

        let iv = ActualCustodyView::from_conformance_session(&interp).unwrap();
        let lv = llvm.actual_custody_view().unwrap();
        let cv = c17.actual_custody_view().unwrap();

        assert_eq!(iv.live_sensor_count(), 0);
        assert!(iv.events().contains(&TrustedEvent::ReleaseComplete(0)));
        assert!(!iv
            .events()
            .iter()
            .any(|e| matches!(e, TrustedEvent::Published(2, _))));

        let expected_protected = if scenario == Scenario::Sample {
            CustodyProtectedOutcome {
                tag: ResultTag::Ok,
                ty: catalog.finish_receipt,
                value: 1,
            }
        } else {
            CustodyProtectedOutcome {
                tag: ResultTag::Error,
                ty: catalog.error,
                value: 3,
            }
        };
        assert_eq!(
            iv.completion(),
            Some(&CustodyCompletionState {
                ordinal: 2,
                phase: CustodyCompletionPhase::Released,
                prefix_units: u8::from(scenario == Scenario::FinishPartialIoFailure),
                protected_outcome: Some(expected_protected),
                held_sensor_identity: None,
            })
        );
        assert_three_way_views_equal(
            &exec,
            &iv,
            &lv,
            &cv,
            4096,
            &format!("BeforeDelivery publication cut {scenario:?}"),
        );

        // 2. Fuel cut right at Action::CompletionDeliver (the single step after
        // ReleaseComplete(0) and before Published(2, _)).
        let deliver_cut_limits = ExecutionLimits {
            steps: iv.fuel_spent() - 1,
            ..ExecutionLimits::default()
        };
        let mut fi =
            ExecutionSession::new(&exec, exec.entry("sample").unwrap(), deliver_cut_limits)
                .unwrap();
        let mut fl = NativeExecutionSessionV2::from_shared_object(
            &exec,
            "sample",
            NativeBackend::Llvm,
            &llvm_so,
            deliver_cut_limits,
        )
        .unwrap();
        let mut fc = NativeExecutionSessionV2::from_shared_object(
            &exec,
            "sample",
            NativeBackend::C,
            &c17_so,
            deliver_cut_limits,
        )
        .unwrap();
        assert_eq!(
            fi.advance().unwrap_err().kind,
            ErrorKind::ConfiguredLimit("steps")
        );
        assert_eq!(
            fl.advance().unwrap_err().kind,
            ErrorKind::ConfiguredLimit("steps")
        );
        assert_eq!(
            fc.advance().unwrap_err().kind,
            ErrorKind::ConfiguredLimit("steps")
        );
        let fiv = ActualCustodyView::from_interpreter_session(&fi).unwrap();
        let flv = fl.actual_custody_view().unwrap();
        let fcv = fc.actual_custody_view().unwrap();
        assert_eq!(fiv.live_sensor_count(), 0);
        assert_eq!(
            fiv.completion().map(|c| c.phase),
            Some(CustodyCompletionPhase::Released)
        );
        assert!(fiv.events().contains(&TrustedEvent::ReleaseComplete(0)));
        assert!(!fiv
            .events()
            .iter()
            .any(|e| matches!(e, TrustedEvent::Published(2, _))));
        assert_three_way_views_equal(
            &exec,
            &fiv,
            &flv,
            &fcv,
            4096,
            "fuel cut at CompletionDeliver",
        );
    }
}

#[test]
#[ignore = "requires pinned llc-18 (or BOWFIN_LLC) and authentic gcc; run with --ignored"]
fn stage_n2b2b_case_e_release_failure_retains_sensor_and_protected_outcome() {
    let (llc, gcc) = resolve_native_toolchains();
    let scratch = TestScratch::new("case-e-rel-fail");

    // 1. Consuming completion release failure for both Ok(1) and Error(3) + prefix=1.
    let exec = prepare_sensor_program(SENSOR_FINISH_BOW, "sample", Scenario::Sample, 1);
    let contract = contract::Contract::extract(
        &exec,
        exec.entry("sample").unwrap(),
        contract::Limits::default(),
    )
    .unwrap();
    let (llvm_so, c17_so) =
        compile_dual_shared_objects(&exec, "sample", &scratch, "rel_fail_finish", &llc, &gcc);
    let approved = exec.trusted.as_ref().unwrap();
    let catalog = &approved.catalog;
    let release_span = approved.invocations[2]
        .completion
        .as_ref()
        .unwrap()
        .cleanup
        .span;

    for partial_err in [false, true] {
        let finish_replay = if partial_err {
            ReplayResponse::Error(catalog.error, 3, 1)
        } else {
            ReplayResponse::Value(catalog.finish_receipt, 1, 0)
        };
        let finish_native = if partial_err {
            NativeControlledResponseV2::FinishError {
                code: 3,
                prefix_units: 1,
            }
        } else {
            NativeControlledResponseV2::FinishOk
        };
        let expected_protected = if partial_err {
            CustodyProtectedOutcome {
                tag: ResultTag::Error,
                ty: catalog.error,
                value: 3,
            }
        } else {
            CustodyProtectedOutcome {
                tag: ResultTag::Ok,
                ty: catalog.finish_receipt,
                value: 1,
            }
        };

        let replay_items = [
            ReplayItem {
                address: Address {
                    site: ReplaySite::Invocation(0),
                    activation: 0,
                    occurrence: 1,
                    phase: ReplayPhase::Response,
                },
                response: ReplayResponse::Open(catalog.sensor),
            },
            ReplayItem {
                address: Address {
                    site: ReplaySite::Invocation(1),
                    activation: 0,
                    occurrence: 1,
                    phase: ReplayPhase::Response,
                },
                response: ReplayResponse::Value(catalog.reading, 37, 0),
            },
            ReplayItem {
                address: Address {
                    site: ReplaySite::Invocation(2),
                    activation: 0,
                    occurrence: 1,
                    phase: ReplayPhase::Response,
                },
                response: finish_replay,
            },
            ReplayItem {
                address: Address {
                    site: ReplaySite::Release(contract.entry(), release_span),
                    activation: 0,
                    occurrence: 1,
                    phase: ReplayPhase::ReleaseAttempt,
                },
                response: ReplayResponse::Release(
                    Birth {
                        plan: 0,
                        activation: 0,
                        occurrence: 1,
                    },
                    false,
                ),
            },
        ];

        let mut interp = conformance::Session::new_controlled(
            &contract,
            controlled_execution_limits(),
            generous_conformance_limits(),
            ReplayInput {
                responses: Some(&replay_items),
                failures: &[],
                limits: generous_replay_limits(),
            },
        )
        .unwrap();
        let ctrl = NativeHostControlV2 {
            strict_responses: true,
            responses: vec![
                (0, NativeControlledResponseV2::OpenSuccess),
                (1, NativeControlledResponseV2::ReadOk(37)),
                (2, finish_native),
            ],
            release_outcomes: vec![(0, false)],
            phase_cuts: Vec::new(),
        };
        let mut llvm = NativeExecutionSessionV2::from_shared_object_controlled(
            &exec,
            "sample",
            NativeBackend::Llvm,
            &llvm_so,
            controlled_execution_limits(),
            ctrl.clone(),
        )
        .unwrap();
        let mut c17 = NativeExecutionSessionV2::from_shared_object_controlled(
            &exec,
            "sample",
            NativeBackend::C,
            &c17_so,
            controlled_execution_limits(),
            ctrl,
        )
        .unwrap();

        assert_eq!(
            interp.advance().unwrap_err().kind,
            ErrorKind::Host("modeled abstract Host")
        );
        assert_eq!(
            llvm.advance().unwrap_err().kind,
            ErrorKind::Host("modeled abstract Host")
        );
        assert_eq!(
            c17.advance().unwrap_err().kind,
            ErrorKind::Host("modeled abstract Host")
        );

        let iv = ActualCustodyView::from_conformance_session(&interp).unwrap();
        let lv = llvm.actual_custody_view().unwrap();
        let cv = c17.actual_custody_view().unwrap();

        assert_eq!(iv.live_sensor_count(), 1);
        assert_eq!(
            iv.live_sensors(),
            &[CustodyLiveSensor {
                sensor_identity: 0,
                slot_index: 0,
                generation: 1,
                holder: CustodyHolder::ReleasingCursor,
            }]
        );
        assert_eq!(
            iv.completion(),
            Some(&CustodyCompletionState {
                ordinal: 2,
                phase: CustodyCompletionPhase::Releasing,
                prefix_units: u8::from(partial_err),
                protected_outcome: Some(expected_protected),
                held_sensor_identity: None,
            })
        );
        assert!(iv.events().contains(&TrustedEvent::ReleaseFailure(0)));
        assert!(!iv.events().iter().any(|e| matches!(
            e,
            TrustedEvent::ReleaseComplete(_) | TrustedEvent::Published(2, _)
        )));
        assert_three_way_views_equal(
            &exec,
            &iv,
            &lv,
            &cv,
            4096,
            &format!("completion release failure partial_err={partial_err}"),
        );
    }

    // 2. Lexical scope-exit cleanup release failure on trusted_sensor.bow under
    // ReadIoFailure (where early error propagation runs lexical cleanup on sensor).
    let lex_exec = prepare_sensor_program(TRUSTED_SENSOR_BOW, "sample", Scenario::ReadIoFailure, 1);
    let lex_contract = contract::Contract::extract(
        &lex_exec,
        lex_exec.entry("sample").unwrap(),
        contract::Limits::default(),
    )
    .unwrap();
    let (lex_llvm_so, lex_c17_so) = compile_dual_shared_objects(
        &lex_exec,
        "sample",
        &scratch,
        "rel_fail_lexical",
        &llc,
        &gcc,
    );
    let lex_fn = lex_exec.function(lex_contract.entry()).unwrap();
    let lex_cleanup = lex_fn.cleanup.as_ref().unwrap();
    let lex_exit_span = lex_fn
        .blocks()
        .filter_map(|(bb_id, block)| {
            if matches!(
                block.terminator(),
                crate::mir::Terminator::ForwardError { .. }
            ) && !lex_cleanup.blocks[bb_id.0].exit.is_empty()
            {
                lex_cleanup.blocks[bb_id.0].exit_origin.map(|o| o.span)
            } else {
                None
            }
        })
        .last()
        .expect("read-error ForwardError lexical cleanup exit span in trusted_sensor.bow");

    let lex_failures = [Address {
        site: ReplaySite::Release(lex_contract.entry(), lex_exit_span),
        activation: 0,
        occurrence: 1,
        phase: ReplayPhase::ReleaseAttempt,
    }];
    let mut lex_i = conformance::Session::new_controlled(
        &lex_contract,
        controlled_execution_limits(),
        generous_conformance_limits(),
        ReplayInput {
            responses: None,
            failures: &lex_failures,
            limits: generous_replay_limits(),
        },
    )
    .unwrap();
    let lex_ctrl = NativeHostControlV2 {
        strict_responses: false,
        responses: Vec::new(),
        release_outcomes: vec![(0, false)],
        phase_cuts: Vec::new(),
    };
    let mut lex_l = NativeExecutionSessionV2::from_shared_object_controlled(
        &lex_exec,
        "sample",
        NativeBackend::Llvm,
        &lex_llvm_so,
        controlled_execution_limits(),
        lex_ctrl.clone(),
    )
    .unwrap();
    let mut lex_c = NativeExecutionSessionV2::from_shared_object_controlled(
        &lex_exec,
        "sample",
        NativeBackend::C,
        &lex_c17_so,
        controlled_execution_limits(),
        lex_ctrl,
    )
    .unwrap();

    assert_eq!(
        lex_i.advance().unwrap_err().kind,
        ErrorKind::Host("modeled abstract Host")
    );
    assert_eq!(
        lex_l.advance().unwrap_err().kind,
        ErrorKind::Host("modeled abstract Host")
    );
    assert_eq!(
        lex_c.advance().unwrap_err().kind,
        ErrorKind::Host("modeled abstract Host")
    );
    let lex_iv = ActualCustodyView::from_conformance_session(&lex_i).unwrap();
    let lex_lv = lex_l.actual_custody_view().unwrap();
    let lex_cv = lex_c.actual_custody_view().unwrap();
    assert_eq!(lex_iv.live_sensor_count(), 1);
    assert_eq!(
        lex_iv.live_sensors()[0].holder,
        CustodyHolder::ReleasingCursor
    );
    assert_eq!(lex_iv.completion(), None);
    assert!(lex_iv.events().contains(&TrustedEvent::ReleaseFailure(0)));
    assert_three_way_views_equal(
        &lex_exec,
        &lex_iv,
        &lex_lv,
        &lex_cv,
        4096,
        "lexical cleanup release failure",
    );
}

#[test]
#[ignore = "requires pinned llc-18 (or BOWFIN_LLC) and authentic gcc; run with --ignored"]
fn stage_n2b2b_case_f_valid_completion_release_delivery_and_sentinel_controls() {
    let (llc, gcc) = resolve_native_toolchains();
    let scratch = TestScratch::new("case-f-controls");

    let all_scenarios = [
        Scenario::Sample,
        Scenario::NoSensor,
        Scenario::OpenIoFailure,
        Scenario::NoSample,
        Scenario::ReadIoFailure,
        Scenario::FinishIoFailure,
        Scenario::FinishPartialIoFailure,
        Scenario::Warning,
        Scenario::Critical,
    ];

    for (prog_label, source, root) in [
        ("trusted_sensor", TRUSTED_SENSOR_BOW, "sample"),
        ("sensor_finish", SENSOR_FINISH_BOW, "sample"),
        ("sentinel", SENTINEL_BOW, "monitor"),
    ] {
        for scenario in all_scenarios {
            let exec = prepare_sensor_program(source, root, scenario, 1);
            let (llvm_so, c17_so) = compile_dual_shared_objects(
                &exec,
                root,
                &scratch,
                &format!("{prog_label}_{scenario:?}"),
                &llc,
                &gcc,
            );

            let mut interp =
                ExecutionSession::new(&exec, exec.entry(root).unwrap(), ExecutionLimits::default())
                    .unwrap();
            let mut llvm = NativeExecutionSessionV2::from_shared_object(
                &exec,
                root,
                NativeBackend::Llvm,
                &llvm_so,
                ExecutionLimits::default(),
            )
            .unwrap();
            let mut c17 = NativeExecutionSessionV2::from_shared_object(
                &exec,
                root,
                NativeBackend::C,
                &c17_so,
                ExecutionLimits::default(),
            )
            .unwrap();

            // Verify Pending pre-advance correspondence across all 3 engines.
            let pre_i = ActualCustodyView::from_interpreter_session(&interp).unwrap();
            let pre_l = llvm.actual_custody_view().unwrap();
            let pre_c = c17.actual_custody_view().unwrap();
            assert_three_way_views_equal(&exec, &pre_i, &pre_l, &pre_c, 4096, "Pending control");

            assert_eq!(interp.advance(), llvm.advance());
            assert_eq!(interp.advance(), c17.advance());

            let post_i = ActualCustodyView::from_interpreter_session(&interp).unwrap();
            let post_l = llvm.actual_custody_view().unwrap();
            let post_c = c17.actual_custody_view().unwrap();
            assert_eq!(post_i.live_sensor_count(), 0);

            if prog_label == "sentinel"
                && matches!(
                    scenario,
                    Scenario::Sample | Scenario::Warning | Scenario::Critical
                )
            {
                // Sentinel acquires, finishes, and releases two sequential Sensors
                // inside sensor_limit=1, reusing physical slot 0 with generation 2.
                assert_eq!(post_i.entries_high_water(), 1);
                assert_eq!(post_i.next_sensor_identity(), 2);
                assert_eq!(post_i.slots()[0].generation, 2);
                assert!(!post_i.slots()[0].occupied);
            }

            assert_three_way_views_equal(
                &exec,
                &post_i,
                &post_l,
                &post_c,
                4096,
                &format!("{prog_label}::{root} {scenario:?}"),
            );
        }
    }
}

#[test]
#[ignore = "requires pinned llc-18 (or BOWFIN_LLC) and authentic gcc; run with --ignored"]
fn stage_n2b2b_case_g_relay_ownership_discrimination_and_temporary_cuts() {
    let (llc, gcc) = resolve_native_toolchains();
    let scratch = TestScratch::new("case-g-relay");

    // Effect-free relay(sensor: Sensor) -> Sensor transfers linear handle custody
    // without declaring effects io. Both unswapped and swapped programs return
    // identical Ok(Bool(true)), while ActualCustodyView discriminates their exact
    // Sensor identities and release ordering.
    let unswapped_src = "fn relay(sensor: Sensor) -> Sensor {\n\
        return sensor;\n\
    }\n\
    fn consume(left: Sensor, right: Sensor) -> Result<success: bool, failure: SensorError> effects io {\n\
        let a = sensor_finish(left) or return;\n\
        let b = sensor_finish(right) or return;\n\
        return Ok((a == 1) && (b == 1));\n\
    }\n\
    fn demo() -> Result<success: bool, failure: SensorError> effects io {\n\
        let first = sensor_open() or return;\n\
        let second = sensor_open() or return;\n\
        return consume(relay(first), relay(second));\n\
    }";

    let swapped_src = "fn relay(sensor: Sensor) -> Sensor {\n\
        return sensor;\n\
    }\n\
    fn consume(left: Sensor, right: Sensor) -> Result<success: bool, failure: SensorError> effects io {\n\
        let a = sensor_finish(left) or return;\n\
        let b = sensor_finish(right) or return;\n\
        return Ok((a == 1) && (b == 1));\n\
    }\n\
    fn demo() -> Result<success: bool, failure: SensorError> effects io {\n\
        let first = sensor_open() or return;\n\
        let second = sensor_open() or return;\n\
        return consume(relay(second), relay(first));\n\
    }";

    let unswapped_exec = prepare_sensor_program(unswapped_src, "demo", Scenario::Sample, 2);
    let swapped_exec = prepare_sensor_program(swapped_src, "demo", Scenario::Sample, 2);

    let (u_llvm_so, u_c17_so) = compile_dual_shared_objects(
        &unswapped_exec,
        "demo",
        &scratch,
        "relay_unswapped",
        &llc,
        &gcc,
    );
    let (s_llvm_so, s_c17_so) =
        compile_dual_shared_objects(&swapped_exec, "demo", &scratch, "relay_swapped", &llc, &gcc);

    let mut ui = ExecutionSession::new(
        &unswapped_exec,
        unswapped_exec.entry("demo").unwrap(),
        ExecutionLimits::default(),
    )
    .unwrap();
    let mut ul = NativeExecutionSessionV2::from_shared_object(
        &unswapped_exec,
        "demo",
        NativeBackend::Llvm,
        &u_llvm_so,
        ExecutionLimits::default(),
    )
    .unwrap();
    let mut uc = NativeExecutionSessionV2::from_shared_object(
        &unswapped_exec,
        "demo",
        NativeBackend::C,
        &u_c17_so,
        ExecutionLimits::default(),
    )
    .unwrap();

    let mut si = ExecutionSession::new(
        &swapped_exec,
        swapped_exec.entry("demo").unwrap(),
        ExecutionLimits::default(),
    )
    .unwrap();
    let mut sl = NativeExecutionSessionV2::from_shared_object(
        &swapped_exec,
        "demo",
        NativeBackend::Llvm,
        &s_llvm_so,
        ExecutionLimits::default(),
    )
    .unwrap();
    let mut sc = NativeExecutionSessionV2::from_shared_object(
        &swapped_exec,
        "demo",
        NativeBackend::C,
        &s_c17_so,
        ExecutionLimits::default(),
    )
    .unwrap();

    assert_eq!(
        unswapped_exec
            .render_result(ui.advance().unwrap(), 4096)
            .unwrap(),
        "Ok(Bool(true))"
    );
    assert_eq!(
        swapped_exec
            .render_result(si.advance().unwrap(), 4096)
            .unwrap(),
        "Ok(Bool(true))"
    );
    assert!(ul.advance().is_ok());
    assert!(uc.advance().is_ok());
    assert!(sl.advance().is_ok());
    assert!(sc.advance().is_ok());

    let uiv = ActualCustodyView::from_interpreter_session(&ui).unwrap();
    let ulv = ul.actual_custody_view().unwrap();
    let ucv = uc.actual_custody_view().unwrap();
    assert_three_way_views_equal(&unswapped_exec, &uiv, &ulv, &ucv, 4096, "relay unswapped");

    let siv = ActualCustodyView::from_interpreter_session(&si).unwrap();
    let slv = sl.actual_custody_view().unwrap();
    let scv = sc.actual_custody_view().unwrap();
    assert_three_way_views_equal(&swapped_exec, &siv, &slv, &scv, 4096, "relay swapped");

    let release_order = |view: &ActualCustodyView<'_>| -> Vec<u64> {
        view.events()
            .iter()
            .filter_map(|ev| {
                if let TrustedEvent::ReleaseComplete(id) = *ev {
                    Some(id)
                } else {
                    None
                }
            })
            .collect()
    };
    assert_eq!(release_order(&uiv), vec![0, 1]);
    assert_eq!(release_order(&ulv), vec![0, 1]);
    assert_eq!(release_order(&ucv), vec![0, 1]);
    assert_eq!(release_order(&siv), vec![1, 0]);
    assert_eq!(release_order(&slv), vec![1, 0]);
    assert_eq!(release_order(&scv), vec![1, 0]);

    // Despite identical Ok(Bool(true)) primary outcomes, ActualCustodyView
    // discriminates the swapped relay ownership history across engines.
    assert!(matches!(
        ulv.corresponds_to(&slv),
        CustodyCorrespondence::Mismatch(msg) if msg.contains("trusted audit events mismatch")
    ));

    // Also test a BeforeHandoff physical cut on sensor_finish(relay(sensor)) to
    // prove the temporary returned by relay(sensor) remains live in ActiveExecution.
    let temp_relay_src = "fn relay(sensor: Sensor) -> Sensor { return sensor; }\n\
        fn demo() -> Result<success: FinishReceipt, failure: SensorError> effects io {\n\
            let s = sensor_open() or return;\n\
            return sensor_finish(relay(s));\n\
        }";
    let tr_exec = prepare_sensor_program(temp_relay_src, "demo", Scenario::Sample, 1);
    let tr_contract = contract::Contract::extract(
        &tr_exec,
        tr_exec.entry("demo").unwrap(),
        contract::Limits::default(),
    )
    .unwrap();
    let (tr_llvm_so, tr_c17_so) =
        compile_dual_shared_objects(&tr_exec, "demo", &scratch, "temp_relay_cut", &llc, &gcc);

    let failures = [Address {
        site: ReplaySite::Invocation(1),
        activation: 0,
        occurrence: 1,
        phase: ReplayPhase::BeforeHandoff,
    }];
    let mut tr_i = conformance::Session::new_controlled(
        &tr_contract,
        controlled_execution_limits(),
        generous_conformance_limits(),
        ReplayInput {
            responses: None,
            failures: &failures,
            limits: generous_replay_limits(),
        },
    )
    .unwrap();
    let tr_ctrl = NativeHostControlV2 {
        strict_responses: false,
        responses: Vec::new(),
        release_outcomes: Vec::new(),
        phase_cuts: vec![(1, 1, NativeHostPhaseV2::BeforeHandoff)],
    };
    let mut tr_l = NativeExecutionSessionV2::from_shared_object_controlled(
        &tr_exec,
        "demo",
        NativeBackend::Llvm,
        &tr_llvm_so,
        controlled_execution_limits(),
        tr_ctrl.clone(),
    )
    .unwrap();
    let mut tr_c = NativeExecutionSessionV2::from_shared_object_controlled(
        &tr_exec,
        "demo",
        NativeBackend::C,
        &tr_c17_so,
        controlled_execution_limits(),
        tr_ctrl,
    )
    .unwrap();

    assert!(tr_i.advance().is_err());
    assert!(tr_l.advance().is_err());
    assert!(tr_c.advance().is_err());
    let tr_iv = ActualCustodyView::from_conformance_session(&tr_i).unwrap();
    let tr_lv = tr_l.actual_custody_view().unwrap();
    let tr_cv = tr_c.actual_custody_view().unwrap();
    assert_eq!(tr_iv.live_sensor_count(), 1);
    assert_eq!(
        tr_iv.live_sensors()[0].holder,
        CustodyHolder::ActiveExecution
    );
    assert_eq!(
        tr_iv.completion().map(|c| c.phase),
        Some(CustodyCompletionPhase::Reserved)
    );
    assert_three_way_views_equal(
        &tr_exec,
        &tr_iv,
        &tr_lv,
        &tr_cv,
        4096,
        "relay BeforeHandoff cut",
    );
}

#[test]
#[ignore = "requires pinned llc-18 (or BOWFIN_LLC) and authentic gcc; run with --ignored"]
fn stage_n2b2b_cases_h_and_i_repeated_terminal_advances_and_exhaustive_phase_and_fuel_sweeps() {
    let (llc, gcc) = resolve_native_toolchains();
    let scratch = TestScratch::new("cases-h-i-sweeps");

    reset_execution_observations();

    // --- Part 1 (Case i physical-failure matrix + Case h >= 3 extra advances) ---
    let sf_exec = prepare_sensor_program(SENSOR_FINISH_BOW, "sample", Scenario::Sample, 1);
    let sf_contract = contract::Contract::extract(
        &sf_exec,
        sf_exec.entry("sample").unwrap(),
        contract::Limits::default(),
    )
    .unwrap();
    let (sf_llvm_so, sf_c17_so) =
        compile_dual_shared_objects(&sf_exec, "sample", &scratch, "sf_matrix", &llc, &gcc);

    for (replay_phase, native_phase, expected_comp_phase, expected_holder) in [
        (
            ReplayPhase::BeforeHandoff,
            NativeHostPhaseV2::BeforeHandoff,
            CustodyCompletionPhase::Reserved,
            Some(CustodyHolder::ActiveExecution),
        ),
        (
            ReplayPhase::HandoffAccepted,
            NativeHostPhaseV2::HandoffAccepted,
            CustodyCompletionPhase::Consumed,
            Some(CustodyHolder::PendingCompletion { ordinal: 2 }),
        ),
        (
            ReplayPhase::BeforeAttempt,
            NativeHostPhaseV2::BeforeAttempt,
            CustodyCompletionPhase::Consumed,
            Some(CustodyHolder::PendingCompletion { ordinal: 2 }),
        ),
        (
            ReplayPhase::Protection,
            NativeHostPhaseV2::AfterProtection,
            CustodyCompletionPhase::ReleasePending,
            Some(CustodyHolder::PendingCompletion { ordinal: 2 }),
        ),
        (
            ReplayPhase::Delivery,
            NativeHostPhaseV2::BeforeDelivery,
            CustodyCompletionPhase::Released,
            None,
        ),
    ] {
        let failures = [Address {
            site: ReplaySite::Invocation(2),
            activation: 0,
            occurrence: 1,
            phase: replay_phase,
        }];
        let mut interp = conformance::Session::new_controlled(
            &sf_contract,
            controlled_execution_limits(),
            generous_conformance_limits(),
            ReplayInput {
                responses: None,
                failures: &failures,
                limits: generous_replay_limits(),
            },
        )
        .unwrap();
        let ctrl = NativeHostControlV2 {
            strict_responses: false,
            responses: Vec::new(),
            release_outcomes: Vec::new(),
            phase_cuts: vec![(2, 2, native_phase)],
        };
        let mut llvm = NativeExecutionSessionV2::from_shared_object_controlled(
            &sf_exec,
            "sample",
            NativeBackend::Llvm,
            &sf_llvm_so,
            controlled_execution_limits(),
            ctrl.clone(),
        )
        .unwrap();
        let mut c17 = NativeExecutionSessionV2::from_shared_object_controlled(
            &sf_exec,
            "sample",
            NativeBackend::C,
            &sf_c17_so,
            controlled_execution_limits(),
            ctrl,
        )
        .unwrap();

        let _ = interp.advance();
        let _ = llvm.advance();
        let _ = c17.advance();

        let (det_i, det_l, det_c) = {
            let snap_i = ActualCustodyView::from_conformance_session(&interp).unwrap();
            let snap_l = llvm.actual_custody_view().unwrap();
            let snap_c = c17.actual_custody_view().unwrap();
            assert_eq!(
                snap_i.completion().map(|c| c.phase),
                Some(expected_comp_phase)
            );
            match expected_holder {
                Some(h) => {
                    assert_eq!(snap_i.live_sensor_count(), 1);
                    assert_eq!(snap_i.live_sensors()[0].holder, h);
                }
                None => assert_eq!(snap_i.live_sensor_count(), 0),
            }
            assert_three_way_views_equal(
                &sf_exec,
                &snap_i,
                &snap_l,
                &snap_c,
                4096,
                &format!("finish phase matrix {native_phase:?}"),
            );
            (
                DetachedViewSnapshot::capture(&snap_i),
                DetachedViewSnapshot::capture(&snap_l),
                DetachedViewSnapshot::capture(&snap_c),
            )
        };

        // Case h: execute 3 additional repeated terminal advances and verify zero
        // retry, zero release, zero delivery, zero fuel drift, and identical views.
        let steps_before = machine_steps();
        for _ in 0..3 {
            assert!(interp.advance().is_err());
            assert!(llvm.advance().is_err());
            assert!(c17.advance().is_err());
        }
        assert_eq!(machine_steps(), steps_before);
        let after_i = ActualCustodyView::from_conformance_session(&interp).unwrap();
        let after_l = llvm.actual_custody_view().unwrap();
        let after_c = c17.actual_custody_view().unwrap();
        assert_eq!(det_i, DetachedViewSnapshot::capture(&after_i));
        assert_eq!(det_l, DetachedViewSnapshot::capture(&after_l));
        assert_eq!(det_c, DetachedViewSnapshot::capture(&after_c));
        assert_three_way_views_equal(
            &sf_exec,
            &after_i,
            &after_l,
            &after_c,
            4096,
            "post-3-advances",
        );
    }

    // Also test Case h (>= 3 repeated terminal advances) on a named-range trap
    // occurring while a live lexical Sensor is held in scope (must NOT release!).
    let trap_with_sensor_src = "type Small = range 0..10;\n\
        fn bump(x: Small) -> Small { return x + 5; }\n\
        fn demo() -> Result<success: Small, failure: SensorError> effects io {\n\
            let live = sensor_open() or return;\n\
            let bad = bump(8);\n\
            let done = sensor_finish(live) or return;\n\
            return Ok(bad);\n\
        }";
    let trap_exec = prepare_sensor_program(trap_with_sensor_src, "demo", Scenario::Sample, 1);
    let (trap_llvm_so, trap_c17_so) =
        compile_dual_shared_objects(&trap_exec, "demo", &scratch, "trap_live_sensor", &llc, &gcc);
    let mut ti = ExecutionSession::new(
        &trap_exec,
        trap_exec.entry("demo").unwrap(),
        ExecutionLimits::default(),
    )
    .unwrap();
    let mut tl = NativeExecutionSessionV2::from_shared_object(
        &trap_exec,
        "demo",
        NativeBackend::Llvm,
        &trap_llvm_so,
        ExecutionLimits::default(),
    )
    .unwrap();
    let mut tc = NativeExecutionSessionV2::from_shared_object(
        &trap_exec,
        "demo",
        NativeBackend::C,
        &trap_c17_so,
        ExecutionLimits::default(),
    )
    .unwrap();
    assert!(matches!(
        ti.advance().unwrap_err().kind,
        ErrorKind::RangeTrap { computed: 13, .. }
    ));
    assert!(matches!(
        tl.advance().unwrap_err().kind,
        ErrorKind::RangeTrap { computed: 13, .. }
    ));
    assert!(matches!(
        tc.advance().unwrap_err().kind,
        ErrorKind::RangeTrap { computed: 13, .. }
    ));

    let (det_ti, det_tl, det_tc) = {
        let tiv_0 = ActualCustodyView::from_interpreter_session(&ti).unwrap();
        let tlv_0 = tl.actual_custody_view().unwrap();
        let tcv_0 = tc.actual_custody_view().unwrap();
        assert_eq!(tiv_0.live_sensor_count(), 1);
        assert_eq!(
            tiv_0.live_sensors()[0].holder,
            CustodyHolder::ActiveExecution
        );
        assert_three_way_views_equal(
            &trap_exec,
            &tiv_0,
            &tlv_0,
            &tcv_0,
            4096,
            "RangeTrap live Sensor",
        );
        (
            DetachedViewSnapshot::capture(&tiv_0),
            DetachedViewSnapshot::capture(&tlv_0),
            DetachedViewSnapshot::capture(&tcv_0),
        )
    };

    for _ in 0..3 {
        assert!(ti.advance().is_err());
        assert!(tl.advance().is_err());
        assert!(tc.advance().is_err());
    }
    let tiv_after = ActualCustodyView::from_interpreter_session(&ti).unwrap();
    let tlv_after = tl.actual_custody_view().unwrap();
    let tcv_after = tc.actual_custody_view().unwrap();
    assert_eq!(det_ti, DetachedViewSnapshot::capture(&tiv_after));
    assert_eq!(det_tl, DetachedViewSnapshot::capture(&tlv_after));
    assert_eq!(det_tc, DetachedViewSnapshot::capture(&tcv_after));
    assert_three_way_views_equal(
        &trap_exec,
        &tiv_after,
        &tlv_after,
        &tcv_after,
        4096,
        "RangeTrap post-3-advances",
    );

    // --- Part 2 (Case i exhaustive 1..=exact_fuel 3-way ActualCustodyView sweeps) ---
    let relay_sweep_src = "fn relay(sensor: Sensor) -> Sensor { return sensor; }\n\
        fn demo() -> Result<success: FinishReceipt, failure: SensorError> effects io {\n\
            let s = sensor_open() or return;\n\
            let r = sensor_read(&s) or return;\n\
            return sensor_finish(relay(s));\n\
        }";

    let sweep_programs = [
        (
            "sensor_finish_sample",
            SENSOR_FINISH_BOW,
            "sample",
            Scenario::Sample,
            1usize,
        ),
        (
            "sensor_finish_partial",
            SENSOR_FINISH_BOW,
            "sample",
            Scenario::FinishPartialIoFailure,
            1usize,
        ),
        (
            "relay_sweep",
            relay_sweep_src,
            "demo",
            Scenario::Sample,
            1usize,
        ),
        (
            "sentinel_warning",
            SENTINEL_BOW,
            "monitor",
            Scenario::Warning,
            1usize,
        ),
    ];

    for (label, src, root, scenario, sensor_limit) in sweep_programs {
        let exec = prepare_sensor_program(src, root, scenario, sensor_limit);
        let entry = exec.entry(root).unwrap();
        let (llvm_so, c17_so) =
            compile_dual_shared_objects(&exec, root, &scratch, label, &llc, &gcc);

        let mut discovery =
            ExecutionSession::new(&exec, entry, ExecutionLimits::default()).unwrap();
        assert!(discovery.advance().is_ok());
        let exact_fuel = ActualCustodyView::from_interpreter_session(&discovery)
            .unwrap()
            .fuel_spent();
        assert!(exact_fuel > 50, "{label}: expected non-trivial exact_fuel");

        let mut saw_active_holder = false;
        let mut saw_pending_completion_holder = false;
        let mut saw_releasing_cursor_holder = false;
        let mut saw_released_pre_delivery = false;

        for steps in 1..=exact_fuel {
            let limits = ExecutionLimits {
                steps,
                ..ExecutionLimits::default()
            };
            let mut si = ExecutionSession::new(&exec, entry, limits).unwrap();
            let mut sl = NativeExecutionSessionV2::from_shared_object(
                &exec,
                root,
                NativeBackend::Llvm,
                &llvm_so,
                limits,
            )
            .unwrap();
            let mut sc = NativeExecutionSessionV2::from_shared_object(
                &exec,
                root,
                NativeBackend::C,
                &c17_so,
                limits,
            )
            .unwrap();

            let ri = si.advance();
            let rl = sl.advance();
            let rc = sc.advance();
            if steps < exact_fuel {
                assert!(ri.is_err() && rl.is_err() && rc.is_err());
            } else {
                assert!(ri.is_ok() && rl.is_ok() && rc.is_ok());
                // Also verify >= 3 extra terminal advances on Complete!
                for _ in 0..3 {
                    assert!(si.advance().is_ok());
                    assert!(sl.advance().is_ok());
                    assert!(sc.advance().is_ok());
                }
            }

            let iv = ActualCustodyView::from_interpreter_session(&si).unwrap();
            let lv = sl.actual_custody_view().unwrap();
            let cv = sc.actual_custody_view().unwrap();

            assert_eq!(iv.fuel_spent(), steps);
            for live in iv.live_sensors() {
                match live.holder {
                    CustodyHolder::ActiveExecution => saw_active_holder = true,
                    CustodyHolder::PendingCompletion { .. } => {
                        saw_pending_completion_holder = true;
                    }
                    CustodyHolder::ReleasingCursor => saw_releasing_cursor_holder = true,
                    CustodyHolder::PendingOpenReceipt { .. } => {}
                }
            }
            if iv.completion().map(|c| c.phase) == Some(CustodyCompletionPhase::Released) {
                saw_released_pre_delivery = true;
            }

            assert_three_way_views_equal(
                &exec,
                &iv,
                &lv,
                &cv,
                4096,
                &format!("{label} fuel={steps}/{exact_fuel}"),
            );
        }

        // Confirm that the step-by-step fuel sweep genuinely traversed every
        // intermediate custody holder and completion-release boundary.
        assert!(
            saw_active_holder
                && saw_pending_completion_holder
                && saw_releasing_cursor_holder
                && saw_released_pre_delivery,
            "{label}: fuel sweep did not visit all 4 custody states: active={saw_active_holder}, pending_comp={saw_pending_completion_holder}, releasing={saw_releasing_cursor_holder}, released={saw_released_pre_delivery}"
        );
    }
}

#[test]
#[ignore = "requires pinned llc-18 (or BOWFIN_LLC) and authentic gcc; run with --ignored"]
fn stage_n2b2b_same_path_shared_object_rebuild_and_overwrite_isolation() {
    // Regression control for F-212-01 and F-212-03:
    // 1. Rebuilding a shared object at the exact same filesystem path while an
    //    earlier NativeExecutionSessionV2::from_shared_object session remains
    //    live must map and execute the newly compiled ELF image (returning 99)
    //    with its matching SHA-256 provenance rather than hitting glibc pathname
    //    cache aliasing on the still-open older session (returning 10).
    // 2. Overwriting the external shared-object file in place while live sessions
    //    are open must neither crash the host process nor alter either session.
    // 3. Corrupted multi-slot native custody memory combining pending_open on
    //    slot 0 with current_cleanup_handle or pending_finish_handle on slot 1
    //    must classify both slots without short-circuiting and fail closed with
    //    CustodyViewError::ConservationViolation.
    let (llc, gcc) = resolve_native_toolchains();
    let scratch = TestScratch::new("same-path-rebuild");

    let prog_a_src = "type R = range 0..100;
fn run() -> R { return 10; }";
    let prog_b_src = "type R = range 0..100;
fn run() -> R { return 99; }";
    let exec_a = prepare_execution(prog_a_src, AdmissionLimits::default()).expect("prepare prog_a");
    let exec_b = prepare_execution(prog_b_src, AdmissionLimits::default()).expect("prepare prog_b");

    let host_target =
        NativeTarget::host().expect("same-path-rebuild requires a supported host target");
    for (backend, tag) in [(NativeBackend::C, "c17"), (NativeBackend::Llvm, "llvm")] {
        let filename = format!(
            "{}app_{tag}{}",
            host_target.shared_library_prefix(),
            host_target.shared_library_suffix()
        );
        let shared_path = scratch.dir.join(filename);

        admit_native_build_for_target(&exec_a, "run", host_target)
            .expect("admit prog_a")
            .finish(&NativeBuildRequest {
                mode: NativeOutputMode::SharedObject(backend),
                output_path: shared_path.clone(),
                llc_override: Some(llc.clone()),
                gcc_override: Some(gcc.clone()),
            })
            .expect("compile prog_a shared object");
        let bytes_a = fs::read(&shared_path).expect("read prog_a bytes");
        let sha_a = sha256_digest(&bytes_a);

        let mut session_a = NativeExecutionSessionV2::from_shared_object(
            &exec_a,
            "run",
            backend,
            &shared_path,
            ExecutionLimits::default(),
        )
        .expect("open session_a from shared_path");
        assert_eq!(session_a.provenance().artifact_sha256, sha_a);
        assert_eq!(session_a.provenance().byte_len, bytes_a.len());
        let staged_dir_a = session_a.staged_scratch_dir().to_path_buf();
        assert!(
            staged_dir_a.exists(),
            "private staged scratch directory must stay alive until session drops"
        );

        // While session_a is still live (and before session_a has even run),
        // rebuild prog_b to the exact same shared_path and open session_b.
        admit_native_build_for_target(&exec_b, "run", host_target)
            .expect("admit prog_b")
            .finish(&NativeBuildRequest {
                mode: NativeOutputMode::SharedObject(backend),
                output_path: shared_path.clone(),
                llc_override: Some(llc.clone()),
                gcc_override: Some(gcc.clone()),
            })
            .expect("compile prog_b to same shared_path");
        let bytes_b = fs::read(&shared_path).expect("read prog_b bytes");
        let sha_b = sha256_digest(&bytes_b);
        assert_ne!(
            sha_a, sha_b,
            "prog_a and prog_b ELF digests must differ on disk"
        );

        let mut session_b = NativeExecutionSessionV2::from_shared_object(
            &exec_b,
            "run",
            backend,
            &shared_path,
            ExecutionLimits::default(),
        )
        .expect("open session_b from rebuilt shared_path");
        assert_eq!(session_b.provenance().artifact_sha256, sha_b);
        assert_eq!(session_b.provenance().byte_len, bytes_b.len());

        // Also overwrite shared_path in place with zeroes while both sessions
        // remain live to verify that private scratch staging completely isolates
        // mapped DSO pages from external file modifications.
        let overwrite_len = bytes_a.len().max(bytes_b.len());
        fs::write(&shared_path, vec![0u8; overwrite_len])
            .expect("overwrite shared_path in place while sessions are live");

        let res_b = session_b
            .advance()
            .expect("session_b must execute rebuilt prog_b");
        assert_eq!(exec_b.render_result(res_b, 256).unwrap(), "R(99)");
        assert_eq!(session_b.provenance().artifact_sha256, sha_b);

        let res_a = session_a
            .advance()
            .expect("session_a must execute original prog_a");
        assert_eq!(exec_a.render_result(res_a, 256).unwrap(), "R(10)");
        assert_eq!(session_a.provenance().artifact_sha256, sha_a);
    }

    // Verify F-212-03 directly on NativeExecutionSessionV2::project_actual_custody_view:
    // when two physical slots are occupied and native custody memory is corrupted
    // so slot 0 holds pending_open_handle while slot 1 holds current_cleanup_handle
    // (or pending_finish_handle), slot 1 is NOT short-circuited to ActiveExecution
    // and conservation fails closed.
    let two_live_src =
        "fn demo() -> Result<success: FinishReceipt, failure: SensorError> effects io {
        let s0 = sensor_open() or return;
        let s1 = sensor_open() or return;
        let r1 = sensor_read(&s0) or return;
        let f1 = sensor_finish(s1) or return;
        return sensor_finish(s0);
    }";
    let two_live_exec = prepare_sensor_program(two_live_src, "demo", Scenario::Sample, 2);
    let (_, two_live_c17_so) = compile_dual_shared_objects(
        &two_live_exec,
        "demo",
        &scratch,
        "corrupt_two_slot",
        &llc,
        &gcc,
    );

    // Find a fuel cut where both s0 (slot 0, gen 1) and s1 (slot 1, gen 1) are live.
    let entry = two_live_exec.entry("demo").unwrap();
    let mut discovery =
        ExecutionSession::new(&two_live_exec, entry, ExecutionLimits::default()).unwrap();
    assert!(discovery.advance().is_ok());
    let total_steps = ActualCustodyView::from_interpreter_session(&discovery)
        .unwrap()
        .fuel_spent();
    let two_live_step = (1..total_steps)
        .find(|&steps| {
            let limits = ExecutionLimits {
                steps,
                ..ExecutionLimits::default()
            };
            let mut probe = ExecutionSession::new(&two_live_exec, entry, limits).unwrap();
            let _ = probe.advance();
            let view = ActualCustodyView::from_interpreter_session(&probe).unwrap();
            view.live_sensor_count() == 2
                && view
                    .live_sensors()
                    .iter()
                    .all(|s| s.holder == CustodyHolder::ActiveExecution)
        })
        .expect("locate fuel step with two ActiveExecution Sensors");

    let cut_limits = ExecutionLimits {
        steps: two_live_step,
        ..ExecutionLimits::default()
    };

    // Subcase A: pending_open on slot 0 + current_cleanup_handle on slot 1.
    let mut corrupt_cleanup_sess = NativeExecutionSessionV2::from_shared_object(
        &two_live_exec,
        "demo",
        NativeBackend::C,
        &two_live_c17_so,
        cut_limits,
    )
    .unwrap();
    assert!(corrupt_cleanup_sess.advance().is_err());
    assert!(corrupt_cleanup_sess.actual_custody_view().is_ok());
    corrupt_cleanup_sess.corrupt_custody_for_conservation_test(|custody| {
        custody.pending_open_active = 1;
        custody.pending_open_ordinal = 0;
        custody.pending_open_handle = BowfinResourceHandleV2::from_parts(0, 1);
        custody.current_cleanup_handle = BowfinResourceHandleV2::from_parts(1, 1);
    });
    assert!(matches!(
        corrupt_cleanup_sess.actual_custody_view(),
        Err(CustodyViewError::ConservationViolation(msg))
            if msg.contains("pending open receipt cannot coexist")
    ));

    // Subcase B: pending_open on slot 0 + pending_finish_handle on slot 1.
    let mut corrupt_finish_sess = NativeExecutionSessionV2::from_shared_object(
        &two_live_exec,
        "demo",
        NativeBackend::C,
        &two_live_c17_so,
        cut_limits,
    )
    .unwrap();
    assert!(corrupt_finish_sess.advance().is_err());
    corrupt_finish_sess.corrupt_custody_for_conservation_test(|custody| {
        custody.pending_open_active = 1;
        custody.pending_open_ordinal = 0;
        custody.pending_open_handle = BowfinResourceHandleV2::from_parts(0, 1);
        custody.pending_finish_active = 1;
        custody.pending_finish_ordinal = 3;
        custody.pending_finish_phase = FINISH_PHASE_CONSUMED;
        custody.pending_finish_handle = BowfinResourceHandleV2::from_parts(1, 1);
    });
    assert!(matches!(
        corrupt_finish_sess.actual_custody_view(),
        Err(CustodyViewError::ConservationViolation(msg))
            if msg.contains("pending open receipt cannot coexist")
    ));
}

#[test]
#[ignore = "requires pinned llc-18 (or BOWFIN_LLC) and authentic gcc; run with --ignored"]
fn stage_n2b2b_multi_sensor_slot_reuse_out_of_order_identity_fuel_sweep() {
    // Regression control for F-212-02 across all three execution engines
    // (Reference Interpreter, Direct LLVM IR -O0 shared object, and Restricted
    // C17 -O0 shared object):
    // Executes open(s0) -> open(s1) -> finish(s0) -> open(s2) -> read(&s1) ->
    // read(&s2) -> finish(s2) -> finish(s1) with sensor_limit == 2 across every
    // fuel budget 1..=exact_fuel. Reusing physical slot 0 for s2 (identity 2,
    // generation 2) while physical slot 1 retains s1 (identity 1, generation 1)
    // places identities [2, 1] in physical slot order; all three engines must
    // project identical valid ActualCustodyView snapshots with slots ordered
    // [slot 0 -> id 2 (gen 2), slot 1 -> id 1 (gen 1)] and live_sensors sorted
    // [id 1 @ slot 1 (gen 1), id 2 @ slot 0 (gen 2)].
    let (llc, gcc) = resolve_native_toolchains();
    let scratch = TestScratch::new("multi-sensor-slot-reuse");

    let src = "fn demo() -> Result<success: FinishReceipt, failure: SensorError> effects io {
        let s0 = sensor_open() or return;
        let s1 = sensor_open() or return;
        let r0 = sensor_finish(s0) or return;
        let s2 = sensor_open() or return;
        let v1 = sensor_read(&s1) or return;
        let v2 = sensor_read(&s2) or return;
        let r2 = sensor_finish(s2) or return;
        return sensor_finish(s1);
    }";
    let exec = prepare_sensor_program(src, "demo", Scenario::Sample, 2);
    let entry = exec.entry("demo").unwrap();
    let (llvm_so, c17_so) =
        compile_dual_shared_objects(&exec, "demo", &scratch, "multi_slot_reuse", &llc, &gcc);

    let mut discovery = ExecutionSession::new(&exec, entry, ExecutionLimits::default()).unwrap();
    assert!(discovery.advance().is_ok());
    let exact_fuel = ActualCustodyView::from_interpreter_session(&discovery)
        .unwrap()
        .fuel_spent();
    assert!(
        exact_fuel > 100,
        "expected non-trivial multi-Sensor exact_fuel"
    );

    let mut saw_inverted_slot_identity_cut = false;
    for steps in 1..=exact_fuel {
        let limits = ExecutionLimits {
            steps,
            ..ExecutionLimits::default()
        };
        let mut si = ExecutionSession::new(&exec, entry, limits).unwrap();
        let mut sl = NativeExecutionSessionV2::from_shared_object(
            &exec,
            "demo",
            NativeBackend::Llvm,
            &llvm_so,
            limits,
        )
        .expect("open LLVM session");
        let mut sc = NativeExecutionSessionV2::from_shared_object(
            &exec,
            "demo",
            NativeBackend::C,
            &c17_so,
            limits,
        )
        .expect("open C17 session");

        let ri = si.advance();
        let rl = sl.advance();
        let rc = sc.advance();
        if steps < exact_fuel {
            assert!(ri.is_err() && rl.is_err() && rc.is_err());
        } else {
            assert!(ri.is_ok() && rl.is_ok() && rc.is_ok());
        }

        let iv = ActualCustodyView::from_interpreter_session(&si)
            .expect("interpreter ActualCustodyView on multi-Sensor slot-reuse cut");
        let lv = sl
            .actual_custody_view()
            .expect("LLVM ActualCustodyView on multi-Sensor slot-reuse cut");
        let cv = sc
            .actual_custody_view()
            .expect("C17 ActualCustodyView on multi-Sensor slot-reuse cut");

        assert_three_way_views_equal(
            &exec,
            &iv,
            &lv,
            &cv,
            4096,
            &format!("multi_slot_reuse fuel={steps}/{exact_fuel}"),
        );

        if iv.slots().len() == 2
            && iv.slots()[0].sensor_identity == Some(2)
            && iv.slots()[1].sensor_identity == Some(1)
        {
            saw_inverted_slot_identity_cut = true;
            for view in [&iv, &lv, &cv] {
                assert_eq!(view.entries_high_water(), 2);
                assert_eq!(view.slots()[0].slot_index, 0);
                assert_eq!(view.slots()[0].generation, 2);
                assert_eq!(view.slots()[0].sensor_identity, Some(2));
                assert_eq!(view.slots()[1].slot_index, 1);
                assert_eq!(view.slots()[1].generation, 1);
                assert_eq!(view.slots()[1].sensor_identity, Some(1));

                assert_eq!(view.live_sensor_count(), 2);
                assert_eq!(view.live_sensors()[0].sensor_identity, 1);
                assert_eq!(view.live_sensors()[0].slot_index, 1);
                assert_eq!(view.live_sensors()[0].generation, 1);
                assert_eq!(view.live_sensors()[1].sensor_identity, 2);
                assert_eq!(view.live_sensors()[1].slot_index, 0);
                assert_eq!(view.live_sensors()[1].generation, 2);
            }
        }
    }

    assert!(
        saw_inverted_slot_identity_cut,
        "3-way fuel sweep must traverse cuts where slot 0 holds Sensor 2 and slot 1 holds Sensor 1"
    );
}
