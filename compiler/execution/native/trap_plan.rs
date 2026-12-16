//! Accounted root-3 representation and original-source validation.

use std::{
    cell::Cell,
    fs,
    io::{Read, Write},
    ptr,
};

use super::{
    accounted_trap_cut_ledger::TrapCutLedger,
    admit::{admit_accounted, AdmittedAttempt},
    compute_join_budget::{with_budget, Budget, Buffer},
    fixture::{Attempt, CleanupScope, Fixture, Request, TrapRequest},
    plan::{lower_accounted_trap_custody, lower_accounted_trap_plan, NativePlanV1},
    trap_plan_codec::{self as codec, Token},
    trap_plan_lifecycle, trap_plan_paths,
    trap_plan_static::{Profile, StaticFrames, PROFILE, ROOT},
};
use crate::execution::{contract::Contract, ExecutionError};

const ORACLE_LEN: usize = 28_920;
const ORACLE_DIGEST: &str = "b36d92fca336ea476b1326454667285d9d8ac08a6ed30582da0372fd531584aa";
const WORK: usize = 4_000_000;
const STORAGE: usize = 20_000_000;

thread_local! {
    static PHASE: Cell<Option<&'static str>> = const { Cell::new(None) };
}

fn phase(name: &'static str, attempt: &Attempt<'_>) {
    if PHASE.replace(Some(name)).is_some() {
        eprintln!("T1_PHASE {name} remaining={:?}", attempt.remaining());
    }
}

pub(super) fn denied(
    live: usize,
    peak: usize,
    disposed: usize,
    working: usize,
    stored: usize,
    escrow: usize,
) {
    if let Some(name) = PHASE.get() {
        eprintln!(
            "T1_DENIED_IN_PLACE phase={name} live={live} peak={peak} disposed={disposed} remaining={working}/{stored}/{escrow}",
        );
    }
}

fn append(
    output: &mut Buffer<'_, Token>,
    name: &'static str,
    source: &[Token],
) -> Result<(), ExecutionError> {
    output.push(Token::Key(name))?;
    output.extend_from_slice(source)
}

fn append_maxima(
    output: &mut Buffer<'_, Token>,
    name: &'static str,
    data: &[usize; 8],
) -> Result<(), ExecutionError> {
    output.push(Token::Key(name))?;
    output.push(Token::List(8))?;
    for &count in data {
        output.push(Token::Int(count as i128))?;
    }
    Ok(())
}

fn path_frames<'b>(
    plan: &NativePlanV1<'_>,
    proof: &trap_plan_paths::PathProof<'_>,
    budget: &'b Budget<'_, '_, '_>,
) -> Result<(Buffer<'b, Token>, Buffer<'b, Token>), ExecutionError> {
    let mut paths = budget.buffer(12_000)?;
    paths.push(Token::Map(9))?;
    append(
        &mut paths,
        "conditional_success",
        proof.conditional_success.as_slice(),
    )?;
    append(&mut paths, "interference", proof.interference.as_slice())?;
    trap_plan_lifecycle::append_supplement(
        plan,
        budget,
        proof.rows.as_slice(),
        proof.stops.as_slice(),
        proof.sites.as_slice(),
        &mut paths,
    )?;
    append(&mut paths, "paths", proof.paths.as_slice())?;
    paths.push(Token::Key("root"))?;
    paths.push(Token::Int(plan.root.0 as i128))?;
    append(&mut paths, "sites", proof.sites.as_slice())?;
    append(
        &mut paths,
        "structural_only_interference",
        proof.structural_only_interference.as_slice(),
    )?;

    let capacity = proof
        .depth_sites
        .len()
        .checked_add(22)
        .ok_or_else(|| ExecutionError::integrity("N1 trap plan bounds extent"))?;
    let mut maxima = budget.buffer(capacity)?;
    maxima.push(Token::Map(3))?;
    append(&mut maxima, "depth_sites", proof.depth_sites.as_slice())?;
    append_maxima(&mut maxima, "lawful_maxima", &proof.maxima)?;
    append_maxima(&mut maxima, "maxima", &proof.maxima)?;
    Ok((paths, maxima))
}

// Both traps use the same existing temporary-account owner. Only two
// private continuations enter it, and both destroy all budget-owned objects
// before returning. In particular no authority is an argument or a result.
fn in_validation_budget(
    attempt: &Attempt<'_>,
    work: impl FnOnce(&Budget<'_, '_, '_>) -> Result<(), ExecutionError>,
) -> Result<(), ExecutionError> {
    // SAFETY: all budget-owned objects are local to the respective
    // continuation and only unit (or an error) leaves this scope.
    unsafe { with_budget(attempt, work) }
}

fn validate_trap_object<'budget>(
    admitted: &AdmittedAttempt<'_, '_>,
    plan: &NativePlanV1<'_>,
    ledger: &TrapCutLedger,
    budget: &'budget Budget<'_, '_, '_>,
    profile: Profile,
    mut probe_wire: Option<(&mut TrapControl, Option<&[u8]>)>,
) -> Result<codec::Encoded<'budget>, ExecutionError> {
    let attempt = admitted.attempt();
    phase("authority-and-static-source", attempt);
    let latch = |error| attempt.fail(error);
    if let Some((control, _)) = probe_wire.as_mut() {
        control.mark(REACHED_STATIC_SOURCE_ENTERED);
    }
    let source = StaticFrames::new(admitted, plan, profile, budget).map_err(latch)?;
    phase("source-path-construction", attempt);
    let proof = trap_plan_paths::derive(budget, plan, ledger).map_err(latch)?;
    phase("canonical-path-and-case-projection", attempt);
    let (paths, maxima) = path_frames(plan, &proof, budget).map_err(latch)?;
    phase("canonical-size-encode-and-hash", attempt);
    let encoded = codec::encode(
        budget,
        codec::CAP,
        paths.as_slice(),
        maxima.as_slice(),
        |tag, writer| source.write(tag, writer),
    )
    .map_err(latch)?;
    if let Some((control, _)) = probe_wire.as_mut() {
        control.mark(REACHED_ENCODED);
        if matches!(control.probe, TrapProbe::UnwindAfterEncode) {
            panic!("controlled Wave 2B unwind after encode");
        }
    }
    phase("bounded-structural-decode", attempt);
    if let Some((control, _)) = probe_wire.as_mut() {
        control.mark(REACHED_DECODE_ENTERED);
    }
    let wire = probe_wire
        .as_ref()
        .and_then(|(_, override_wire)| *override_wire)
        .unwrap_or_else(|| encoded.bytes());
    let decoded = codec::decode(budget, wire, codec::CAP).map_err(latch)?;
    if let Some((control, _)) = probe_wire.as_mut() {
        control.mark(REACHED_DECODE_PASSED);
    }
    phase("independent-source-validation", attempt);
    if let Some((control, _)) = probe_wire.as_mut() {
        control.mark(REACHED_SOURCE_VALIDATION_ENTERED);
    }
    super::trap_plan_compare::validate(budget, plan, ledger, &proof).map_err(latch)?;
    for tag in 1..=6 {
        let frame = decoded
            .frame(tag)
            .ok_or_else(|| latch(ExecutionError::integrity("N1 trap plan static frame")))?;
        source.compare(tag, frame, budget).map_err(latch)?;
    }
    decoded
        .compare_dynamic(budget, paths.as_slice(), maxima.as_slice())
        .map_err(latch)?;
    if let Some((control, _)) = probe_wire.as_mut() {
        control.mark(REACHED_SOURCE_VALIDATION_PASSED);
    }
    // The decoded view, path owners and comparison scratch are local to
    // validation. Only the single encoded owner continues within its Budget.
    Ok(encoded)
}

fn with_validated_object(
    admitted: &AdmittedAttempt<'_, '_>,
    plan: &NativePlanV1<'_>,
    ledger: &TrapCutLedger,
    compare_oracle: impl FnOnce(&[u8], [u8; 32], &Budget<'_, '_, '_>) -> Result<(), ExecutionError>,
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    in_validation_budget(attempt, |budget| {
        let encoded = validate_trap_object(admitted, plan, ledger, budget, PROFILE, None)?;
        phase("receipt-oracle-comparison", attempt);
        compare_oracle(encoded.bytes(), encoded.digest(), budget)
            .map_err(|error| attempt.fail(error))?;
        phase("representation-cleanup", attempt);
        Ok(())
    })
}

// A single fixed allowance covers each bounded sequence, independent of
// source-object size. The oracle scan has its own per-byte debit below.
const T2_ISSUER_WORK: usize = 32;
const T2_ORIGIN_WORK: usize = 64;
// Covers the preseal meter samples, bounded receipt and postclose
// diagnostic fields. There is no retained wire copy in the test receipt.
const T2_RECEIPT_WORK: usize = 256;
const T2_RETAINED_WORK: usize = 669_281;
const T2_WORK: usize = 727_185;
const T2_STORAGE: usize = 3_145_728;

struct TrapCustodyReceipt {
    bytes: usize,
    digest: [u8; 32],
}

// This owner never leaves the trap module. Fields drop in order: encoded
// bytes, then the immutable plan. The original admission is borrowed.
struct TrapSeal<'budget, 'fixture, 'scope, 'attempt> {
    encoded: codec::Encoded<'budget>,
    _plan: NativePlanV1<'fixture>,
    _original: &'scope AdmittedAttempt<'fixture, 'attempt>,
    _profile: Profile,
}

impl TrapSeal<'_, '_, '_, '_> {
    // Deliberately infallible and private. No caller callback runs here.
    fn consume(self) -> TrapCustodyReceipt {
        TrapCustodyReceipt {
            bytes: self.encoded.bytes().len(),
            digest: self.encoded.digest(),
        }
    }
}

pub(super) struct TrapCustody<'scope, 'fixture, 'attempt> {
    issuer: &'scope TrapRequest<'fixture>,
    original: &'scope AdmittedAttempt<'fixture, 'attempt>,
    original_contract: &'scope Contract<'fixture>,
    oracle: &'scope [u8; ORACLE_LEN],
    observed: Option<TrapCustodyReceipt>,
    control: Option<&'scope mut TrapControl>,
    test_wire: Option<&'scope [u8]>,
    test_digest: Option<[u8; 32]>,
}

impl<'fixture, 'attempt> TrapCustody<'_, 'fixture, 'attempt> {
    fn probe(&self) -> Option<TrapProbe> {
        self.control.as_ref().map(|control| control.probe)
    }

    fn mark(&mut self, bit: u32) {
        if let Some(control) = self.control.as_mut() {
            control.mark(bit);
        }
    }

    pub(super) fn accept_validated_plan(
        &mut self,
        admitted: &AdmittedAttempt<'fixture, 'attempt>,
        plan: NativePlanV1<'fixture>,
        ledger: &TrapCutLedger,
        lowering: &CleanupScope<'_, '_>,
    ) -> Result<(), ExecutionError> {
        let attempt = self.original.attempt();
        attempt.work(T2_ORIGIN_WORK)?;
        self.issuer
            .require_attempt(attempt)
            .map_err(|error| attempt.fail(error))?;
        self.mark(REACHED_OWNER_GUARD_ENTERED);
        let contract = admitted.contract();
        if self.observed.is_some()
            || !ptr::eq(self.original, admitted)
            || !ptr::eq(attempt, admitted.attempt())
            || !ptr::eq(self.original_contract, contract)
            || !self.original_contract.same_approval(contract)
            || !ptr::eq(attempt.fixture(), plan.fixture)
            || !ptr::eq(contract.executable, plan.executable)
            || plan.root != ROOT
        {
            return Err(attempt.fail(ExecutionError::integrity("N1 trap custody original owner")));
        }
        self.mark(REACHED_OWNER_GUARD_PASSED);
        if matches!(self.probe(), Some(TrapProbe::UnwindAtOwnerBoundary)) {
            panic!("controlled Wave 2B unwind at owner boundary");
        }

        let selected_profile = match self.probe() {
            Some(TrapProbe::WrongStaticProfile) => Profile {
                backend: super::plan::Backend::DirectLlvm,
                ..self.issuer.profile()
            },
            _ => self.issuer.profile(),
        };
        let decode_wire = match self.probe() {
            Some(TrapProbe::AlternateDecodeWire) => self.test_wire,
            _ => None,
        };

        in_validation_budget(attempt, |budget| {
            let probe_wire = self
                .control
                .as_deref_mut()
                .map(|control| (control, decode_wire));
            let encoded = validate_trap_object(
                admitted,
                &plan,
                ledger,
                budget,
                selected_profile,
                probe_wire,
            )?;
            budget.work(T2_RECEIPT_WORK)?;
            let retained_limit =
                T2_RETAINED_WORK + T2_ISSUER_WORK + T2_ORIGIN_WORK + T2_RECEIPT_WORK;
            let retained_prefix_ok =
                matches!(attempt.work_spent(), Some(spent) if spent <= retained_limit);
            if !retained_prefix_ok {
                return Err(
                    attempt.fail(ExecutionError::integrity("N1 trap custody retained work"))
                );
            }
            self.mark(REACHED_RETAINED_PREFIX_PASSED);
            phase("t2-oracle-and-finalization", attempt);
            budget.work(ORACLE_LEN + 64)?;
            self.mark(REACHED_ORACLE_ENTERED);
            let oracle_wire = match (self.probe(), self.test_wire) {
                (Some(TrapProbe::PostValidationPerturbWire), Some(wire)) => wire,
                _ => encoded.bytes(),
            };
            let mut oracle_digest = match (self.probe(), self.test_digest) {
                (Some(TrapProbe::AlternateOracleDigest), Some(digest)) => digest,
                _ => encoded.digest(),
            };
            if matches!(self.probe(), Some(TrapProbe::PostValidationPerturbDigest)) {
                oracle_digest[31] ^= 1;
            }
            if oracle_wire != self.oracle || hex(oracle_digest) != ORACLE_DIGEST.as_bytes() {
                return Err(
                    attempt.fail(ExecutionError::integrity("N1 trap custody object mismatch"))
                );
            }
            self.mark(REACHED_RETIREMENT_PREFLIGHT_ENTERED);
            match self.probe() {
                Some(TrapProbe::UnwindBeforeRetirement) => {
                    panic!("controlled Wave 2B unwind before retirement preflight");
                }
                Some(TrapProbe::RetirementDuplicateLowering) => {
                    attempt.preflight_trap_retirement([
                        admitted.custody_cleanup(),
                        lowering,
                        lowering,
                    ])?;
                }
                _ => {
                    budget.preflight_trap_retirement(admitted.custody_cleanup(), lowering)?;
                }
            }

            // Every fallible check is above this boundary. The exact three
            // preflighted scopes outlive their physical owners. Only the
            // bounded receipt remains, and the caller reads it after close.
            let seal = TrapSeal {
                encoded,
                _plan: plan,
                _original: self.original,
                _profile: self.issuer.profile(),
            };
            self.observed = Some(seal.consume());
            Ok(())
        })
    }
}

fn run_trap_custody(
    issuer: &TrapRequest<'_>,
    attempt: &Attempt<'_>,
    oracle: &[u8; ORACLE_LEN],
) -> Result<Option<TrapCustodyReceipt>, ExecutionError> {
    attempt.work(T2_ISSUER_WORK)?;
    issuer
        .require_attempt(attempt)
        .map_err(|error| attempt.fail(error))?;
    let admitted = admit_accounted(attempt)?;
    let mut custody = TrapCustody {
        issuer,
        original: &admitted,
        original_contract: admitted.contract(),
        oracle,
        observed: None,
        control: None,
        test_wire: None,
        test_digest: None,
    };
    lower_accounted_trap_custody(&admitted, &mut custody).map_err(|error| attempt.fail(error))?;
    Ok(custody.observed)
}

#[test]
#[ignore = "BED-038 owner-authorized single positive trap T2 custody diagnostic"]
fn trap_plan_t2_positive_custody() {
    let claim = std::env::var_os("BOWFIN_T2_RUN_CLAIM").expect("one-shot authority claim");
    let oracle_path = std::env::var_os("BOWFIN_T2_TRAP_ORACLE").expect("reviewed T1 object file");
    let mut oracle = [0; ORACLE_LEN];
    let mut file = fs::File::open(oracle_path).expect("open immutable T1 oracle");
    file.read_exact(&mut oracle).expect("read exact T1 oracle");
    assert_eq!(file.read(&mut [0]).expect("end of T1 oracle"), 0);
    drop(file);
    let fixture = Fixture::prepare(Fixture::frozen_bytes()).expect("original fixture");
    let issuer = TrapRequest::new(&fixture, PROFILE).expect("trap issuer");
    fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(claim)
        .expect("consume unique T2 diagnostic permission");
    eprintln!("T2_BEGIN root=3 work={T2_WORK} storage={T2_STORAGE}");
    assert!(PHASE.replace(Some("t2-original-admission")).is_none());
    let attempt = issuer
        .begin_attempt(T2_WORK, T2_STORAGE)
        .expect("one T2 attempt");
    let result = run_trap_custody(&issuer, &attempt, &oracle);
    let phase = PHASE.replace(None);
    let balances = attempt.remaining();
    let denial = attempt.construction_denial();
    let snapshot = issuer.attempt_storage_snapshot();
    let close = attempt.finish_closed();
    let closure = issuer.attempt_storage_snapshot();

    // Reporting runs after the lexical receipt and all counted owners retire.
    let (live, peak, available, disposals) = closure;
    eprintln!(
        "T2_RESULT phase={phase:?} used={} peak={peak} disposals={disposals} live={live} available={available} balances={balances:?} preclose={snapshot:?} denial={denial:?} close={close:?}",
        T2_WORK - balances.0,
    );
    match result {
        Ok(receipt) => {
            assert_eq!(close, Ok(()));
            assert_eq!((live, available, balances.2), (0, T2_STORAGE, 1));
            assert!(denial.is_none());
            let receipt = receipt.expect("private seal consumed exactly once");
            assert_eq!(receipt.bytes, ORACLE_LEN);
            assert_eq!(hex(receipt.digest), ORACLE_DIGEST.as_bytes());
            eprintln!(
                "T2_COMPLETE bytes={} sha256={ORACLE_DIGEST} seals_consumed=1 publication=false",
                receipt.bytes
            );
        }
        Err(first) => {
            eprintln!("T2_STOP first={first:?} seal_receipt_returned=false publication=false");
            assert_eq!(close, Err(first));
            assert_eq!(live, 0);
            panic!("T2 stopped at its first failure");
        }
    }
}

fn hex(bytes: [u8; 32]) -> [u8; 64] {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut text = [0; 64];
    for (index, byte) in bytes.into_iter().enumerate() {
        text[index * 2] = HEX[usize::from(byte >> 4)];
        text[index * 2 + 1] = HEX[usize::from(byte & 15)];
    }
    text
}

#[test]
#[ignore = "BED-038 owner-authorized single complete T1 characterization"]
fn trap_plan_t1_nominal_complete() {
    let claim = std::env::var_os("BOWFIN_T1_RUN_CLAIM").expect("owner run claim");
    let output = std::env::var_os("BOWFIN_T1_TRAP_OUTPUT").expect("receipt path");
    let oracle = std::env::var_os("BOWFIN_T1_TRAP_ORACLE").expect("reviewed test oracle");
    let oracle = fs::read(oracle).expect("read reviewed test oracle");
    assert_eq!(oracle.len(), ORACLE_LEN);
    assert_eq!(
        hex(super::sha256::digest(&oracle).unwrap()),
        ORACLE_DIGEST.as_bytes()
    );
    assert!(!std::path::Path::new(&output).exists());
    fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(claim)
        .expect("consume unique authorized complete route");
    eprintln!(
        "T1_BEGIN root=3 work={WORK} storage={STORAGE} byte_cap={}",
        codec::CAP
    );
    let request = Request::new(Fixture::prepare(Fixture::frozen_bytes()).unwrap(), ROOT).unwrap();
    let attempt = request.begin_attempt(WORK, STORAGE).unwrap();
    let mut candidate_checked = false;
    let mut receipt = [0_u8; ORACLE_LEN];
    let mut copied = false;
    assert!(PHASE.replace(Some("begin")).is_none());
    let result = (|| {
        phase("original-approval-admission", &attempt);
        let admitted = admit_accounted(&attempt)?;
        phase("approved-core-and-trap-ledger", &attempt);
        lower_accounted_trap_plan(&admitted, &mut |plan, ledger| {
            candidate_checked = true;
            with_validated_object(&admitted, plan, ledger, |bytes, digest, budget| {
                budget.work(ORACLE_LEN + 64)?;
                if bytes != oracle || hex(digest) != ORACLE_DIGEST.as_bytes() {
                    return Err(ExecutionError::integrity(
                        "N1 trap T1 reviewed object mismatch",
                    ));
                }
                budget.work(ORACLE_LEN)?;
                receipt.copy_from_slice(bytes);
                copied = true;
                Ok(())
            })
        })
    })()
    .map_err(|error| attempt.fail(error));
    let last_phase = PHASE.replace(None);
    let balances = attempt.remaining();
    let snapshot = request.attempt_storage_snapshot();
    let denial = attempt.construction_denial();
    let (live, peak, available, disposals) = snapshot;
    eprintln!(
        "T1_RESULT phase={last_phase:?} used={} peak={peak} disposals={disposals} live={live} available={available} balances={balances:?} source_candidate_seen={candidate_checked} comparison_complete={copied} publication=false result={result:?} denial={denial:?}",
        WORK - balances.0,
    );
    assert_eq!((live, available, balances.2), (0, STORAGE, 1));
    match result {
        Ok(()) => {
            assert!(copied && denial.is_none());
            attempt.finish_closed().unwrap();
            assert_eq!(request.attempt_storage_snapshot().0, 0);
            let mut file = fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(output)
                .expect("create external T1 byte receipt");
            file.write_all(&receipt)
                .expect("write external T1 byte receipt");
            eprintln!("T1_COMPLETE bytes={ORACLE_LEN} sha256={ORACLE_DIGEST} closure_live=0");
        }
        Err(first) => {
            let retry = attempt.work(0);
            assert_eq!(retry, Err(first.clone()));
            assert_eq!(attempt.remaining(), balances);
            assert_eq!(attempt.construction_denial(), denial);
            assert_eq!(request.attempt_storage_snapshot(), snapshot);
            assert_eq!(attempt.finish_closed(), Err(first.clone()));
            assert_eq!(request.attempt_storage_snapshot().0, 0);
            eprintln!("T1_STOP first={first:?} retry_callbacks=0 closure_live=0 publication=false");
            panic!("T1 stopped at first error");
        }
    }
}

#[cfg(test)]
mod wave_one_b {
    use super::*;
    use crate::execution::native::{plan::Backend, sha256};

    const FOREIGN: &str = "N1 foreign trap attempt";
    const ISSUED: &str = "N1 trap request already issued";

    fn prepare_fixture() -> Fixture {
        Fixture::prepare(Fixture::frozen_bytes()).expect("authenticated frozen source")
    }

    fn retained_oracle() -> [u8; ORACLE_LEN] {
        let path = std::env::var_os("BOWFIN_WAVE_ONE_B_ORACLE").expect("authenticated trap oracle");
        let oracle: [u8; ORACLE_LEN] = fs::read(path)
            .expect("read trap oracle")
            .try_into()
            .expect("exact trap oracle length");
        let digest = sha256::digest(&oracle).expect("trap oracle digest");
        assert_eq!(hex(digest), ORACLE_DIGEST.as_bytes());
        eprintln!("oracle bytes={ORACLE_LEN} sha256={ORACLE_DIGEST}");
        oracle
    }

    fn assert_active(issuer: &TrapRequest<'_>, attempt: &Attempt<'_>, issued: usize) {
        let observed = issuer.entry_observation();
        assert_eq!(observed.phase, "active");
        assert_eq!(observed.generation, 1);
        assert_eq!(observed.terminal_through, 0);
        assert_eq!(observed.request_id, attempt.request_identity());
        assert_eq!(observed.attempt_id, attempt.identity());
        assert_eq!(observed.work_initial, issued);
        assert_eq!(observed.cleanup_left, issued);
        assert_eq!(observed.storage, (0, 0, 0, 0));
        assert!(observed.first.is_none());
        assert!(!observed.has_denial);
        assert!(observed.first_terminal.is_none());
        assert!(observed.last_terminal.is_none());
        assert_eq!(observed.compute_step_body_started, 0);
        assert_eq!(attempt.remaining(), (issued - 1, 0, 1));
        assert_eq!(attempt.root(), ROOT);
    }

    fn close(
        case: &str,
        label: &str,
        issuer: &TrapRequest<'_>,
        attempt: Attempt<'_>,
        failure: Option<ExecutionError>,
    ) {
        let mut expected = issuer.entry_observation();
        eprintln!("{case} {label} pre_close={expected:?}");
        let result = attempt.finish_closed();
        eprintln!("{case} {label} close={result:?}");
        assert_eq!(result, failure.clone().map_or(Ok(()), Err));

        let observed = issuer.entry_observation();
        let terminal = observed.last_terminal.as_ref().expect("terminal record");
        assert_eq!(terminal.id, expected.attempt_id);
        assert_eq!(terminal.failure, failure);
        assert_eq!(
            terminal.work_spent,
            expected.work_initial - expected.work_left
        );
        assert_eq!(terminal.cleanup_spent, 0);
        assert_eq!(terminal.storage_peak, 0);
        expected.phase = "closed";
        expected.terminal_through = expected.generation;
        expected.cleanup_reserved = 0;
        expected.first_terminal = Some(terminal.clone());
        expected.last_terminal = Some(terminal.clone());
        assert_eq!(observed, expected);
        eprintln!("{case} {label} post_drop={observed:?}");
    }

    fn check_entry_rejection(
        case: &str,
        issuer_a: &TrapRequest<'_>,
        issuer_b: &TrapRequest<'_>,
        attempt_b: Attempt<'_>,
        oracle: &[u8; ORACLE_LEN],
    ) {
        assert_eq!(T2_ISSUER_WORK, 32);
        assert_active(issuer_b, &attempt_b, 33);
        let a = issuer_a.entry_observation();
        let b = issuer_b.entry_observation();
        assert_ne!(a.request_id, b.request_id);
        assert_ne!(a.attempt_id, b.attempt_id);
        eprintln!("{case} pre_entry A={a:?} B={b:?}");
        let foreign = ExecutionError::integrity(FOREIGN);
        let pure = issuer_a.require_attempt(&attempt_b);
        eprintln!("{case} pure={pure:?}");
        assert_eq!(pure, Err(foreign.clone()));
        assert_eq!(issuer_a.entry_observation(), a);
        assert_eq!(issuer_b.entry_observation(), b);

        let first = run_trap_custody(issuer_a, &attempt_b, oracle)
            .err()
            .expect("real entry must reject");
        assert_eq!(first, foreign);
        let mut failed = b;
        failed.work_left = 0;
        failed.first = Some(first.clone());
        assert_eq!(issuer_a.entry_observation(), a);
        assert_eq!(issuer_b.entry_observation(), failed);
        eprintln!("{case} first={first:?} post_failure A={a:?} B={failed:?}");

        let retry = run_trap_custody(issuer_a, &attempt_b, oracle)
            .err()
            .expect("sticky entry failure");
        assert_eq!(retry, first);
        assert_eq!(issuer_a.entry_observation(), a);
        assert_eq!(issuer_b.entry_observation(), failed);
        eprintln!("{case} retry={retry:?} post_retry A={a:?} B={failed:?}");

        let issuance = issuer_b.begin_attempt(33, 0).err().expect("active reissue");
        assert_eq!(issuance, ExecutionError::integrity(ISSUED));
        assert_eq!(issuer_b.entry_observation(), failed);
        eprintln!("{case} active_reissue={issuance:?}");

        close(case, "B", issuer_b, attempt_b, Some(first));
        let closed = issuer_b.entry_observation();
        let issuance = issuer_b.begin_attempt(33, 0).err().expect("closed reissue");
        assert_eq!(issuance, ExecutionError::integrity(ISSUED));
        assert_eq!(issuer_b.entry_observation(), closed);
        assert_eq!(issuer_a.entry_observation(), a);
        eprintln!("{case} closed_reissue={issuance:?} final_A={a:?} final_B={closed:?}");
    }

    #[test]
    #[ignore = "owner-authorized BED-038 Wave 1B profile witness"]
    fn select_001_wrong_profile() {
        let fixture = prepare_fixture();
        let wrong = Profile {
            backend: Backend::DirectLlvm,
            ..PROFILE
        };
        assert!(wrong.target == PROFILE.target && wrong.mode == PROFILE.mode);
        assert!(PROFILE.backend == Backend::RestrictedC && wrong.backend != PROFILE.backend);
        let error = TrapRequest::new(&fixture, wrong)
            .err()
            .expect("profile gate");
        assert_eq!(
            error,
            ExecutionError::integrity("N1 trap custody selected profile")
        );
        eprintln!("SELECT-001 actual_error={error:?} accounts_opened=0");
    }

    #[test]
    #[ignore = "owner-authorized BED-038 Wave 1B entry witness"]
    fn auth_001_distinct_fixtures() {
        let oracle = retained_oracle();
        let fixture_a = prepare_fixture();
        let fixture_b = prepare_fixture();
        assert!(!ptr::eq(&fixture_a, &fixture_b));
        assert!(!ptr::eq(fixture_a.executable(), fixture_b.executable()));
        let a = TrapRequest::new(&fixture_a, PROFILE).expect("issuer A");
        let b = TrapRequest::new(&fixture_b, PROFILE).expect("issuer B");
        assert!(a.profile() == PROFILE && b.profile() == PROFILE);
        let unopened_a = a.entry_observation();
        assert_eq!(unopened_a.phase, "unissued");
        assert_eq!(unopened_a.attempt_id, 0);
        assert_eq!(unopened_a.generation, 0);
        eprintln!(
            "AUTH-001 same_fixture=false before_issue A={unopened_a:?} B={:?}",
            b.entry_observation()
        );
        let attempt_b = b.begin_attempt(33, 0).expect("B exact account");
        assert!(ptr::eq(attempt_b.fixture(), &fixture_b));
        check_entry_rejection("AUTH-001", &a, &b, attempt_b, &oracle);
        assert_eq!(a.entry_observation(), unopened_a);
    }

    #[test]
    #[ignore = "owner-authorized BED-038 Wave 1B entry witness"]
    fn auth_004_same_fixture() {
        let oracle = retained_oracle();
        let fixture = prepare_fixture();
        let a = TrapRequest::new(&fixture, PROFILE).expect("issuer A");
        let b = TrapRequest::new(&fixture, PROFILE).expect("issuer B");
        assert!(a.profile() == PROFILE && b.profile() == PROFILE);
        eprintln!(
            "AUTH-004 before_issue A={:?} B={:?}",
            a.entry_observation(),
            b.entry_observation()
        );
        let attempt_a = a.begin_attempt(1, 0).expect("A escrow only");
        let attempt_b = b.begin_attempt(33, 0).expect("B exact account");
        assert_active(&a, &attempt_a, 1);
        assert!(ptr::eq(attempt_a.fixture(), attempt_b.fixture()));
        assert!(ptr::eq(attempt_b.fixture(), &fixture));
        assert_eq!(attempt_a.root(), attempt_b.root());
        assert_ne!(attempt_a.identity(), attempt_b.identity());
        assert_ne!(attempt_a.request_identity(), attempt_b.request_identity());
        eprintln!("AUTH-004 same_fixture=true same_profile=true root={ROOT:?}");
        let active_a = a.entry_observation();
        check_entry_rejection("AUTH-004", &a, &b, attempt_b, &oracle);
        assert_eq!(a.entry_observation(), active_a);
        close("AUTH-004", "A", &a, attempt_a, None);
    }
}

/// BED-038 Stage N1 `trap` T2 Wave 1C: the deterministic resource-denial
/// ladder. Every arrangement issues its own one-shot account, reaches one real
/// production-shaped debit or reserve, and then observes the poisoned
/// lifecycle on that same Attempt. No selector, failpoint or synthetic debit is
/// introduced: the caps below are the tests' own lawful `begin_attempt` values.
#[cfg(test)]
mod wave_one_c {
    use super::*;
    use crate::execution::native::sha256;
    use crate::execution::{ErrorKind, START};

    const ISSUED: &str = "N1 trap request already issued";

    /// One authorized arrangement. `disposed` is the total registered
    /// allocation count retired by structured closure; `first_scope` is the
    /// expected temporary Contract extraction scope, which must be the first
    /// scope to retire.
    struct Case {
        id: &'static str,
        work: usize,
        storage: usize,
        resource: &'static str,
        requested: usize,
        available: usize,
        live: usize,
        peak: usize,
        reserved: usize,
        disposed: usize,
        terminal_peak: usize,
        first_scope: (usize, usize, usize),
        site_file: &'static str,
        site_line: u32,
    }

    fn oracle() -> [u8; ORACLE_LEN] {
        let path = std::env::var_os("BOWFIN_WAVE_ONE_C_ORACLE").expect("authenticated trap oracle");
        let oracle: [u8; ORACLE_LEN] = fs::read(path)
            .expect("read trap oracle")
            .try_into()
            .expect("exact trap oracle length");
        let digest = sha256::digest(&oracle).expect("trap oracle digest");
        assert_eq!(hex(digest), ORACLE_DIGEST.as_bytes());
        eprintln!("oracle bytes={ORACLE_LEN} sha256={ORACLE_DIGEST}");
        oracle
    }

    fn expected_error(resource: &'static str) -> ExecutionError {
        let label = match resource {
            "work" => "N1 attempt work",
            "storage" => "N1 attempt storage",
            other => panic!("unknown resource {other}"),
        };
        ExecutionError::new(ErrorKind::ConfiguredLimit(label), START)
    }

    fn run(case: Case) {
        let oracle = oracle();
        let fixture =
            Fixture::prepare(Fixture::frozen_bytes()).expect("authenticated frozen source");
        let issuer = TrapRequest::new(&fixture, PROFILE).expect("trap issuer");
        let attempt = issuer
            .begin_attempt(case.work, case.storage)
            .expect("exact authorized account");

        let initial = issuer.entry_observation();
        assert_eq!(initial.phase, "active");
        assert_eq!(initial.generation, 1);
        assert_eq!(initial.terminal_through, 0);
        assert_eq!(initial.work_initial, case.work);
        assert_eq!(initial.work_left, case.work - 1);
        assert_eq!(initial.storage, (0, 0, case.storage, 0));
        assert_eq!(initial.cleanup_reserved, 1);
        assert_eq!(initial.cleanup_left, case.work);
        assert!(initial.first.is_none() && !initial.has_denial);
        assert_eq!(initial.compute_step_body_started, 0);
        assert!(initial.first_terminal.is_none() && initial.last_terminal.is_none());
        assert_eq!(attempt.remaining(), (case.work - 1, case.storage, 1));
        assert_eq!(attempt.root(), ROOT);
        eprintln!("{} initial={initial:?}", case.id);

        let first = run_trap_custody(&issuer, &attempt, &oracle)
            .err()
            .expect("the real custody entry must deny");
        let denial = attempt.construction_denial().expect("real denial record");
        eprintln!("{} denial={denial:?}", case.id);
        assert_eq!(denial.resource, case.resource);
        assert_eq!(denial.requested, case.requested);
        assert_eq!(denial.available, case.available);
        assert_eq!(denial.live, case.live);
        assert_eq!(denial.peak, case.peak);
        assert_eq!(denial.reserved, case.reserved);
        assert!(
            denial.site.file().ends_with(case.site_file),
            "{} site {:?}",
            case.id,
            denial.site
        );
        assert_eq!(denial.site.line(), case.site_line);
        assert_eq!(first, expected_error(case.resource));
        assert!(matches!(&first.kind, ErrorKind::ConfiguredLimit(_)));

        let post_failure = issuer.entry_observation();
        // A failed debit consumes nothing, so the remaining work is exactly the
        // availability the real operation reported. The storage denial spends
        // all issued work before its reserve.
        let expected_left = if case.resource == "work" {
            case.available
        } else {
            0
        };
        assert_eq!(post_failure.work_left, expected_left);
        assert_eq!(post_failure.work_initial, case.work);
        assert_eq!(post_failure.storage.0, 0);
        assert_eq!(post_failure.storage.2, case.storage);
        assert_eq!(post_failure.cleanup_reserved, 1);
        assert_eq!(post_failure.first.as_ref(), Some(&first));
        assert!(post_failure.has_denial);
        assert_eq!(post_failure.compute_step_body_started, 0);
        assert!(post_failure.first_terminal.is_none() && post_failure.last_terminal.is_none());
        assert_eq!(post_failure.terminal_through, 0);
        eprintln!("{} post_failure={post_failure:?}", case.id);

        let events = issuer.cleanup_events();
        eprintln!("{} cleanup_events={events:?}", case.id);
        assert_eq!(
            events.iter().map(|event| event.allocations).sum::<usize>(),
            case.disposed
        );
        assert!(events.iter().all(|event| event.destroyed));
        let first_event = events.first().expect("at least one scope retired");
        assert_eq!(
            (
                first_event.reserved,
                first_event.allocations,
                first_event.bytes
            ),
            case.first_scope
        );
        let last_event = events.last().expect("contract scope retires last");
        assert_eq!((last_event.reserved, last_event.allocations), (3, 3));

        let retry = run_trap_custody(&issuer, &attempt, &oracle)
            .err()
            .expect("sticky entry failure");
        assert_eq!(retry, first);
        assert_eq!(issuer.entry_observation(), post_failure);
        assert_eq!(issuer.cleanup_events(), events);
        eprintln!(
            "{} retry={retry:?} post_retry={:?}",
            case.id,
            issuer.entry_observation()
        );

        let active_reissue = issuer
            .begin_attempt(case.work, case.storage)
            .err()
            .expect("active reissue");
        assert_eq!(active_reissue, ExecutionError::integrity(ISSUED));
        assert_eq!(issuer.entry_observation(), post_failure);
        eprintln!("{} active_reissue={active_reissue:?}", case.id);

        let pre_close = issuer.entry_observation();
        assert_eq!(pre_close.cleanup_reserved, 1);
        assert_eq!(pre_close.storage.0, 0);
        assert_eq!(pre_close.storage.2, case.storage);
        let close = attempt.finish_closed();
        eprintln!("{} close={close:?}", case.id);
        assert_eq!(close, Err(first.clone()));

        let closed = issuer.entry_observation();
        let terminal = closed.last_terminal.as_ref().expect("terminal record");
        assert_eq!(terminal.id, pre_close.attempt_id);
        assert_eq!(terminal.failure.as_ref(), Some(&first));
        assert_eq!(terminal.work_spent, case.work - expected_left);
        assert_eq!(terminal.cleanup_spent, case.disposed);
        assert_eq!(terminal.storage_peak, case.terminal_peak);
        assert_eq!(closed.phase, "closed");
        assert_eq!(closed.terminal_through, pre_close.generation);
        assert_eq!(closed.cleanup_reserved, 0);
        assert_eq!(closed.storage.0, 0);
        assert_eq!(closed.storage.2, case.storage);
        assert_eq!(closed.first.as_ref(), Some(&first));
        assert_eq!(closed.first_terminal.as_ref(), Some(terminal));
        eprintln!("{} post_drop={closed:?}", case.id);

        let closed_reissue = issuer
            .begin_attempt(case.work, case.storage)
            .err()
            .expect("closed reissue");
        assert_eq!(closed_reissue, ExecutionError::integrity(ISSUED));
        assert_eq!(issuer.entry_observation(), closed);
        eprintln!("{} closed_reissue={closed_reissue:?}", case.id);
    }

    #[test]
    #[ignore = "owner-authorized BED-038 Wave 1C resource denial"]
    fn resource_001_contract_expression_storage() {
        run(Case {
            id: "RESOURCE-001",
            work: 193,
            storage: 3_145_727,
            resource: "storage",
            requested: 262_144,
            available: 262_143,
            live: 2_883_584,
            peak: 2_883_584,
            reserved: 7,
            disposed: 5,
            terminal_peak: 2_883_584,
            first_scope: (3, 2, 1_310_720),
            site_file: "compiler/execution/contract.rs",
            site_line: 212,
        });
    }

    #[test]
    #[ignore = "owner-authorized BED-038 Wave 1C resource denial"]
    fn resource_002_first_lowering_work() {
        run(Case {
            id: "RESOURCE-002",
            work: 425,
            storage: 3_145_728,
            resource: "work",
            requested: 1,
            available: 0,
            live: 1_572_864,
            peak: 3_145_728,
            reserved: 4,
            disposed: 6,
            terminal_peak: 3_145_728,
            first_scope: (3, 3, 1_572_864),
            site_file: "compiler/execution/native/plan.rs",
            site_line: 10088,
        });
    }

    #[test]
    #[ignore = "owner-authorized BED-038 Wave 1C resource denial"]
    fn resource_004_decoder_framing_work() {
        run(Case {
            id: "RESOURCE-004-decode",
            work: 472_018,
            storage: 3_145_728,
            resource: "work",
            requested: 1,
            available: 0,
            live: 3_061_904,
            peak: 3_145_728,
            reserved: 132,
            disposed: 81,
            terminal_peak: 3_145_728,
            first_scope: (3, 3, 1_572_864),
            site_file: "compiler/execution/native/trap_plan_codec.rs",
            site_line: 868,
        });
    }

    #[test]
    #[ignore = "owner-authorized BED-038 Wave 1C resource denial"]
    fn resource_004_comparator_work() {
        run(Case {
            id: "RESOURCE-004-comparator",
            work: 549_322,
            storage: 3_145_728,
            resource: "work",
            requested: 1,
            available: 0,
            live: 3_064_165,
            peak: 3_145_728,
            reserved: 134,
            disposed: 83,
            terminal_peak: 3_145_728,
            first_scope: (3, 3, 1_572_864),
            site_file: "compiler/execution/native/trap_plan_compare.rs",
            site_line: 1134,
        });
    }

    #[test]
    #[ignore = "owner-authorized BED-038 Wave 1C resource denial"]
    fn resource_005_receipt_work() {
        run(Case {
            id: "RESOURCE-005-receipt",
            work: 669_632,
            storage: 3_145_728,
            resource: "work",
            requested: 256,
            available: 255,
            live: 3_072_565,
            peak: 3_145_728,
            reserved: 135,
            disposed: 84,
            terminal_peak: 3_145_728,
            first_scope: (3, 3, 1_572_864),
            site_file: "compiler/execution/native/trap_plan.rs",
            site_line: 327,
        });
    }

    #[test]
    #[ignore = "owner-authorized BED-038 Wave 1C resource denial"]
    fn resource_005_oracle_work() {
        run(Case {
            id: "RESOURCE-005-oracle",
            work: 698_616,
            storage: 3_145_728,
            resource: "work",
            requested: 28_984,
            available: 28_983,
            live: 3_072_565,
            peak: 3_145_728,
            reserved: 135,
            disposed: 84,
            terminal_peak: 3_145_728,
            first_scope: (3, 3, 1_572_864),
            site_file: "compiler/execution/native/trap_plan.rs",
            site_line: 339,
        });
    }

    #[test]
    #[ignore = "owner-authorized BED-038 Wave 1C resource denial"]
    fn resource_006_retirement_preflight_work() {
        run(Case {
            id: "RESOURCE-006",
            work: 698_712,
            storage: 3_145_728,
            resource: "work",
            requested: 96,
            available: 95,
            live: 3_072_565,
            peak: 3_145_728,
            reserved: 135,
            disposed: 84,
            terminal_peak: 3_145_728,
            first_scope: (3, 3, 1_572_864),
            site_file: "compiler/execution/native/fixture/attempt.rs",
            site_line: 1031,
        });
    }
}

const REACHED_ISSUER_CHECK: u32 = 1 << 0;
const REACHED_ADMISSION: u32 = 1 << 1;
const REACHED_OWNER_GUARD_ENTERED: u32 = 1 << 2;
const REACHED_OWNER_GUARD_PASSED: u32 = 1 << 3;
const REACHED_STATIC_SOURCE_ENTERED: u32 = 1 << 4;
const REACHED_ENCODED: u32 = 1 << 5;
const REACHED_DECODE_ENTERED: u32 = 1 << 6;
const REACHED_DECODE_PASSED: u32 = 1 << 7;
const REACHED_SOURCE_VALIDATION_ENTERED: u32 = 1 << 8;
const REACHED_SOURCE_VALIDATION_PASSED: u32 = 1 << 9;
const REACHED_RETAINED_PREFIX_PASSED: u32 = 1 << 10;
const REACHED_ORACLE_ENTERED: u32 = 1 << 11;
const REACHED_RETIREMENT_PREFLIGHT_ENTERED: u32 = 1 << 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TrapProbe {
    ObserveOwnerBoundary,
    PriorObservation,
    WrongStaticProfile,
    AlternateDecodeWire,
    AlternateOracleDigest,
    PostValidationPerturbDigest,
    PostValidationPerturbWire,
    RetirementDuplicateLowering,
    UnwindAfterAdmission,
    UnwindAtOwnerBoundary,
    UnwindAfterEncode,
    UnwindBeforeRetirement,
}

struct TrapControl {
    probe: TrapProbe,
    reached: u32,
}

impl TrapControl {
    fn new(probe: TrapProbe) -> Self {
        Self { probe, reached: 0 }
    }

    fn mark(&mut self, bit: u32) {
        self.reached |= bit;
    }
}

fn run_controlled_trap_custody<'fixture>(
    issuer: &TrapRequest<'fixture>,
    attempt: &Attempt<'fixture>,
    oracle: &[u8; ORACLE_LEN],
    control: &mut TrapControl,
    bound_contract: Option<&Contract<'fixture>>,
    evidence: (Option<&[u8]>, Option<[u8; 32]>),
) -> Result<Option<TrapCustodyReceipt>, ExecutionError> {
    attempt.work(T2_ISSUER_WORK)?;
    issuer
        .require_attempt(attempt)
        .map_err(|error| attempt.fail(error))?;
    control.mark(REACHED_ISSUER_CHECK);
    let admitted = admit_accounted(attempt)?;
    control.mark(REACHED_ADMISSION);
    if matches!(control.probe, TrapProbe::UnwindAfterAdmission) {
        panic!("controlled Wave 2B unwind after admission");
    }
    let observed = match (control.probe, evidence.1) {
        (TrapProbe::PriorObservation, Some(digest)) => Some(TrapCustodyReceipt {
            bytes: ORACLE_LEN,
            digest,
        }),
        _ => None,
    };
    let mut custody = TrapCustody {
        issuer,
        original: &admitted,
        original_contract: bound_contract.unwrap_or_else(|| admitted.contract()),
        oracle,
        observed,
        control: Some(control),
        test_wire: evidence.0,
        test_digest: evidence.1,
    };
    lower_accounted_trap_custody(&admitted, &mut custody).map_err(|error| attempt.fail(error))?;
    Ok(custody.observed)
}

/// BED-038 Stage N1 `trap` T2 Wave 2A: authorized MIX-001 (6), REPLAY-001 (2),
/// and TOCTOU-001 (2) adversarial custody arrangements (paired with ABA-001 in
/// `fixture::attempt::tests`). Every runtime failure issues its own fresh
/// one-shot account at its exact derived work/storage floor, proves reach to
/// its named rejection boundary without setup masking, and verifies
/// LIFECYCLE-001 through LIFECYCLE-004 on that poisoned Attempt.
#[cfg(test)]
mod wave_two_a {
    use super::{
        admit_accounted, codec, fs, hex, ptr, run_controlled_trap_custody, run_trap_custody,
        Attempt, ExecutionError, Fixture, Profile, Request, TrapControl, TrapProbe, TrapRequest,
        ORACLE_DIGEST, ORACLE_LEN, PHASE, PROFILE, REACHED_ADMISSION, REACHED_DECODE_ENTERED,
        REACHED_DECODE_PASSED, REACHED_ENCODED, REACHED_ISSUER_CHECK, REACHED_ORACLE_ENTERED,
        REACHED_OWNER_GUARD_ENTERED, REACHED_OWNER_GUARD_PASSED, REACHED_RETAINED_PREFIX_PASSED,
        REACHED_RETIREMENT_PREFLIGHT_ENTERED, REACHED_SOURCE_VALIDATION_ENTERED,
        REACHED_SOURCE_VALIDATION_PASSED, REACHED_STATIC_SOURCE_ENTERED, ROOT, T2_ISSUER_WORK,
        T2_STORAGE,
    };
    use crate::execution::native::{plan::Backend, sha256};
    use crate::execution::ErrorKind;
    use crate::hir::FunctionId;

    const COMPUTE_ORACLE_LEN: usize = 61_219;
    const COMPUTE_ORACLE_DIGEST: &str =
        "b604ab3bc5d92f311e187954bed401291058399b691a6cf928c93411913b33a6";

    const FOREIGN_ATTEMPT: &str = "N1 foreign trap attempt";
    const ISSUED: &str = "N1 trap request already issued";
    const SELECTED_PROFILE: &str = "N1 trap custody selected profile";
    const ORIGINAL_OWNER: &str = "N1 trap custody original owner";
    const APPROVED_SOURCE: &str = "N1 trap plan approved source";
    const MALFORMED_WIRE: &str = "N1 trap plan malformed or noncanonical";
    const OBJECT_MISMATCH: &str = "N1 trap custody object mismatch";

    const W_ADMIT_ONLY: usize = 393;
    const W_OWNER_GUARD: usize = 21_968;
    const W_PROFILE_STATIC: usize = 21_979;
    const W_WIRE_FRAMING: usize = 472_029;
    const W_WIRE_SOURCE: usize = 578_879;
    const W_ORACLE_MISMATCH: usize = 698_617;

    const SCOPES_OWNER_GUARD: &[(usize, usize, usize)] =
        &[(3, 3, 1_572_864), (104, 50, 442_384), (3, 3, 1_572_864)];
    const SCOPES_STATIC_PROFILE: &[(usize, usize, usize)] = &[
        (3, 3, 1_572_864),
        (0, 0, 0),
        (104, 50, 442_384),
        (3, 3, 1_572_864),
    ];
    const SCOPES_WIRE_FRAMING: &[(usize, usize, usize)] = &[
        (3, 3, 1_572_864),
        (1, 1, 1_152),
        (24, 24, 1_046_656),
        (104, 50, 442_384),
        (3, 3, 1_572_864),
    ];
    const SCOPES_POST_DECODE: &[(usize, usize, usize)] = &[
        (3, 3, 1_572_864),
        (1, 1, 1_152),
        (27, 27, 1_057_317),
        (104, 50, 442_384),
        (3, 3, 1_572_864),
    ];

    struct IntegratedExpectation {
        id: &'static str,
        work: usize,
        storage: usize,
        expected_error: &'static str,
        expected_reached: u32,
        scopes: &'static [(usize, usize, usize)],
    }

    fn prepare_fixture() -> Fixture {
        Fixture::prepare(Fixture::frozen_bytes()).expect("authenticated frozen source")
    }

    fn trap_oracle() -> ([u8; ORACLE_LEN], [u8; 32]) {
        let path =
            std::env::var_os("BOWFIN_WAVE_TWO_A_TRAP_ORACLE").expect("authenticated trap oracle");
        let bytes: [u8; ORACLE_LEN] = fs::read(path)
            .expect("read trap oracle")
            .try_into()
            .expect("exact trap oracle length");
        let digest = sha256::digest(&bytes).expect("trap oracle digest");
        assert_eq!(hex(digest), ORACLE_DIGEST.as_bytes());
        (bytes, digest)
    }

    fn compute_oracle() -> (Vec<u8>, [u8; 32]) {
        let path = std::env::var_os("BOWFIN_WAVE_TWO_A_COMPUTE_ORACLE")
            .expect("authenticated compute oracle");
        let bytes = fs::read(path).expect("read compute oracle");
        assert_eq!(bytes.len(), COMPUTE_ORACLE_LEN);
        let digest = sha256::digest(&bytes).expect("compute oracle digest");
        assert_eq!(hex(digest), COMPUTE_ORACLE_DIGEST.as_bytes());
        (bytes, digest)
    }

    fn verify_integrated_failure(
        expect: IntegratedExpectation,
        issuer: &TrapRequest<'_>,
        attempt: Attempt<'_>,
        oracle: &[u8; ORACLE_LEN],
        control: &TrapControl,
        result: Result<Option<super::TrapCustodyReceipt>, ExecutionError>,
    ) {
        let _ = PHASE.replace(None);
        let first = match result {
            Ok(Some(_)) => panic!("{} unexpectedly minted a seal receipt", expect.id),
            Ok(None) => panic!("{} unexpectedly succeeded without error", expect.id),
            Err(error) => error,
        };
        let post_failure = issuer.entry_observation();
        eprintln!(
            "{} reached=0x{:x} work_spent={} work_left={} first={first:?}",
            expect.id,
            control.reached,
            expect.work - post_failure.work_left,
            post_failure.work_left
        );
        assert_eq!(first, ExecutionError::integrity(expect.expected_error));
        assert!(matches!(&first.kind, ErrorKind::Integrity(_)));
        assert!(
            attempt.construction_denial().is_none() && !post_failure.has_denial,
            "{} hit resource denial instead of integrity boundary: {:?}",
            expect.id,
            attempt.construction_denial()
        );
        assert_eq!(
            control.reached, expect.expected_reached,
            "{} reached mask mismatch",
            expect.id
        );
        assert_eq!(
            control.reached & REACHED_RETIREMENT_PREFLIGHT_ENTERED,
            0,
            "{} must reject before retirement preflight",
            expect.id
        );
        assert_eq!(
            post_failure.work_left, 0,
            "{} work floor not exact (initial={}, left={})",
            expect.id, expect.work, post_failure.work_left
        );
        assert_eq!(post_failure.work_initial, expect.work);
        assert_eq!(post_failure.storage.0, 0);
        assert_eq!(post_failure.storage.1, expect.storage);
        assert_eq!(post_failure.storage.2, expect.storage);
        assert_eq!(post_failure.cleanup_reserved, 1);
        assert_eq!(post_failure.first.as_ref(), Some(&first));
        assert_eq!(post_failure.compute_step_body_started, 0);
        assert!(post_failure.first_terminal.is_none() && post_failure.last_terminal.is_none());
        assert_eq!(post_failure.terminal_through, 0);

        let events = issuer.cleanup_events();
        eprintln!("{} cleanup_events={events:?}", expect.id);
        assert!(events.iter().all(|event| event.destroyed));
        let observed_tuples: Vec<(usize, usize, usize)> = events
            .iter()
            .map(|event| (event.reserved, event.allocations, event.bytes))
            .collect();
        assert_eq!(observed_tuples.as_slice(), expect.scopes);
        let disposed: usize = events.iter().map(|event| event.allocations).sum();
        assert_eq!(post_failure.storage.3, disposed);

        // LIFECYCLE-001: sticky retry returns first error with zero debit/callback/allocation.
        let retry = run_trap_custody(issuer, &attempt, oracle)
            .err()
            .expect("sticky poisoned retry");
        let _ = PHASE.replace(None);
        assert_eq!(retry, first);
        assert_eq!(issuer.entry_observation(), post_failure);
        assert_eq!(issuer.cleanup_events(), events);

        // LIFECYCLE-002 (active): issuer refuses second Attempt while active.
        let active_reissue = issuer
            .begin_attempt(expect.work, expect.storage)
            .err()
            .expect("active reissue must reject");
        assert_eq!(active_reissue, ExecutionError::integrity(ISSUED));
        assert_eq!(issuer.entry_observation(), post_failure);

        // LIFECYCLE-003 & LIFECYCLE-004: close reconciles escrow, preserves first error,
        // leaves zero live storage, and emits zero downstream authority.
        let pre_close = issuer.entry_observation();
        let close = attempt.finish_closed();
        assert_eq!(close, Err(first.clone()));
        let closed = issuer.entry_observation();
        let terminal = closed.last_terminal.as_ref().expect("terminal record");
        assert_eq!(terminal.id, pre_close.attempt_id);
        assert_eq!(terminal.failure.as_ref(), Some(&first));
        assert_eq!(terminal.work_spent, expect.work - post_failure.work_left);
        assert_eq!(terminal.cleanup_spent, disposed);
        assert_eq!(terminal.storage_peak, expect.storage);
        assert_eq!(closed.phase, "closed");
        assert_eq!(closed.terminal_through, pre_close.generation);
        assert_eq!(closed.cleanup_reserved, 0);
        assert_eq!(
            closed.storage,
            (0, expect.storage, expect.storage, disposed)
        );
        assert_eq!(closed.first.as_ref(), Some(&first));
        assert_eq!(closed.first_terminal.as_ref(), Some(terminal));

        // LIFECYCLE-002 (closed): issuer refuses second Attempt after close.
        let closed_reissue = issuer
            .begin_attempt(expect.work, expect.storage)
            .err()
            .expect("closed reissue must reject");
        assert_eq!(closed_reissue, ExecutionError::integrity(ISSUED));
        assert_eq!(issuer.entry_observation(), closed);
        eprintln!(
            "{} terminal={terminal:?} seal_consumed=0 publication=false status=PASS",
            expect.id
        );
    }

    #[test]
    #[ignore = "owner-authorized BED-038 Wave 2A MIX-001 profile witness"]
    fn mix_001_profile() {
        let (oracle, _) = trap_oracle();
        let wrong_profile = Profile {
            backend: Backend::DirectLlvm,
            ..PROFILE
        };
        assert_eq!(wrong_profile.target, PROFILE.target);
        assert_eq!(wrong_profile.mode, PROFILE.mode);
        assert_ne!(wrong_profile.backend, PROFILE.backend);

        // Pre-issuance gate calibration (0 accounts opened).
        let pre_fixture = prepare_fixture();
        let pre_err = TrapRequest::new(&pre_fixture, wrong_profile)
            .err()
            .expect("pre-issuance profile gate");
        assert_eq!(pre_err, ExecutionError::integrity(SELECTED_PROFILE));

        // Integrated inner static-source mixed-profile rejection on fresh one-shot account.
        let fixture = prepare_fixture();
        let issuer = TrapRequest::new(&fixture, PROFILE).expect("trap issuer");
        let attempt = issuer
            .begin_attempt(W_PROFILE_STATIC, T2_STORAGE)
            .expect("exact profile-mix account");
        let mut control = TrapControl::new(TrapProbe::WrongStaticProfile);
        let result = run_controlled_trap_custody(
            &issuer,
            &attempt,
            &oracle,
            &mut control,
            None,
            (None, None),
        );
        verify_integrated_failure(
            IntegratedExpectation {
                id: "MIX-001-profile",
                work: W_PROFILE_STATIC,
                storage: T2_STORAGE,
                expected_error: APPROVED_SOURCE,
                expected_reached: REACHED_ISSUER_CHECK
                    | REACHED_ADMISSION
                    | REACHED_OWNER_GUARD_ENTERED
                    | REACHED_OWNER_GUARD_PASSED
                    | REACHED_STATIC_SOURCE_ENTERED,
                scopes: SCOPES_STATIC_PROFILE,
            },
            &issuer,
            attempt,
            &oracle,
            &control,
            result,
        );
    }

    #[test]
    #[ignore = "owner-authorized BED-038 Wave 2A MIX-001 pure foreign-root attempt witness"]
    fn mix_001_attempt_pure() {
        let compute_request =
            Request::new(prepare_fixture(), FunctionId(2)).expect("valid root-2 compute issuer");
        let trap_issuer =
            TrapRequest::new(compute_request.fixture(), PROFILE).expect("valid root-3 trap issuer");
        let trap_attempt = trap_issuer
            .begin_attempt(1, 0)
            .expect("trap escrow account");
        let compute_attempt = compute_request
            .begin_attempt(1, 0)
            .expect("compute escrow account");
        assert!(ptr::eq(trap_attempt.fixture(), compute_attempt.fixture()));
        assert_eq!(trap_attempt.root(), ROOT);
        assert_eq!(compute_attempt.root(), FunctionId(2));

        let trap_before = trap_issuer.entry_observation();
        let compute_before = compute_request.attempt_snapshot();
        assert_eq!(trap_issuer.require_attempt(&trap_attempt), Ok(()));
        let rejected = trap_issuer
            .require_attempt(&compute_attempt)
            .expect_err("mixed root-2 compute attempt must reject");
        assert_eq!(rejected, ExecutionError::integrity(FOREIGN_ATTEMPT));
        assert_eq!(trap_issuer.entry_observation(), trap_before);
        assert_eq!(compute_request.attempt_snapshot(), compute_before);

        assert_eq!(compute_attempt.finish_closed(), Ok(()));
        assert_eq!(trap_attempt.finish_closed(), Ok(()));
        eprintln!(
            "MIX-001-attempt-pure same_fixture=true roots=(3,2) error={rejected:?} debits=0 status=PASS"
        );
    }

    #[test]
    #[ignore = "owner-authorized BED-038 Wave 2A MIX-001 entry foreign-root attempt witness"]
    fn mix_001_attempt_entry() {
        let (oracle, _) = trap_oracle();
        let compute_request =
            Request::new(prepare_fixture(), FunctionId(2)).expect("valid root-2 compute issuer");
        let trap_issuer =
            TrapRequest::new(compute_request.fixture(), PROFILE).expect("valid root-3 trap issuer");
        let trap_attempt = trap_issuer
            .begin_attempt(1, 0)
            .expect("trap bystander escrow");
        let compute_attempt = compute_request
            .begin_attempt(1 + T2_ISSUER_WORK, 0)
            .expect("exact 33-unit compute entry account");
        assert!(ptr::eq(trap_attempt.fixture(), compute_attempt.fixture()));
        assert_eq!(compute_attempt.remaining(), (T2_ISSUER_WORK, 0, 1));
        let trap_before = trap_issuer.entry_observation();

        let first = run_trap_custody(&trap_issuer, &compute_attempt, &oracle)
            .err()
            .expect("entry must reject mixed root-2 compute attempt");
        let _ = PHASE.replace(None);
        assert_eq!(first, ExecutionError::integrity(FOREIGN_ATTEMPT));
        assert!(compute_attempt.construction_denial().is_none());
        assert_eq!(compute_attempt.remaining(), (0, 0, 1));
        assert_eq!(compute_request.attempt_snapshot(), (0, 0, true, false));
        assert_eq!(trap_issuer.entry_observation(), trap_before);

        // LIFECYCLE-001: sticky retry on poisoned compute_attempt charges zero work.
        let retry = run_trap_custody(&trap_issuer, &compute_attempt, &oracle)
            .err()
            .expect("sticky poisoned retry");
        let _ = PHASE.replace(None);
        assert_eq!(retry, first);
        assert_eq!(compute_attempt.remaining(), (0, 0, 1));
        assert_eq!(trap_issuer.entry_observation(), trap_before);

        // LIFECYCLE-002: active reissue blocked on both issuers.
        assert_eq!(
            trap_issuer.begin_attempt(1, 0).err(),
            Some(ExecutionError::integrity(ISSUED))
        );
        assert_eq!(
            compute_request.begin_attempt(1, 0).err(),
            Some(ExecutionError::integrity("N1 attempt still active"))
        );

        // LIFECYCLE-003 & LIFECYCLE-004: close preserves first error on compute_attempt
        // and leaves trap_attempt clean.
        assert_eq!(compute_attempt.finish_closed(), Err(first.clone()));
        assert_eq!(compute_request.attempt_storage_snapshot(), (0, 0, 0, 0));
        assert_eq!(compute_request.attempt_snapshot(), (0, 0, true, true));
        assert_eq!(trap_attempt.finish_closed(), Ok(()));
        assert_eq!(
            trap_issuer.begin_attempt(1, 0).err(),
            Some(ExecutionError::integrity(ISSUED))
        );
        eprintln!(
            "MIX-001-attempt-entry first={first:?} compute_work_spent=33 seal_consumed=0 status=PASS"
        );
    }

    #[test]
    #[ignore = "owner-authorized BED-038 Wave 2A MIX-001 foreign digest witness"]
    fn mix_001_digest() {
        let (oracle, _) = trap_oracle();
        let (_, compute_digest) = compute_oracle();
        assert_ne!(hex(compute_digest), ORACLE_DIGEST.as_bytes());

        let fixture = prepare_fixture();
        let issuer = TrapRequest::new(&fixture, PROFILE).expect("trap issuer");
        let attempt = issuer
            .begin_attempt(W_ORACLE_MISMATCH, T2_STORAGE)
            .expect("exact oracle-digest-mix account");
        let mut control = TrapControl::new(TrapProbe::AlternateOracleDigest);
        let result = run_controlled_trap_custody(
            &issuer,
            &attempt,
            &oracle,
            &mut control,
            None,
            (None, Some(compute_digest)),
        );
        verify_integrated_failure(
            IntegratedExpectation {
                id: "MIX-001-digest",
                work: W_ORACLE_MISMATCH,
                storage: T2_STORAGE,
                expected_error: OBJECT_MISMATCH,
                expected_reached: REACHED_ISSUER_CHECK
                    | REACHED_ADMISSION
                    | REACHED_OWNER_GUARD_ENTERED
                    | REACHED_OWNER_GUARD_PASSED
                    | REACHED_STATIC_SOURCE_ENTERED
                    | REACHED_ENCODED
                    | REACHED_DECODE_ENTERED
                    | REACHED_DECODE_PASSED
                    | REACHED_SOURCE_VALIDATION_ENTERED
                    | REACHED_SOURCE_VALIDATION_PASSED
                    | REACHED_RETAINED_PREFIX_PASSED
                    | REACHED_ORACLE_ENTERED,
                scopes: SCOPES_POST_DECODE,
            },
            &issuer,
            attempt,
            &oracle,
            &control,
            result,
        );
    }

    #[test]
    #[ignore = "owner-authorized BED-038 Wave 2A MIX-001 foreign compute wire framing witness"]
    fn mix_001_wire_framing() {
        let (oracle, _) = trap_oracle();
        let (compute_wire, _) = compute_oracle();
        assert!(compute_wire.len() <= codec::CAP);
        assert_eq!(&compute_wire[..8], b"BWN1DCT1");

        let fixture = prepare_fixture();
        let issuer = TrapRequest::new(&fixture, PROFILE).expect("trap issuer");
        let attempt = issuer
            .begin_attempt(W_WIRE_FRAMING, T2_STORAGE)
            .expect("exact wire-framing-mix account");
        let mut control = TrapControl::new(TrapProbe::AlternateDecodeWire);
        let result = run_controlled_trap_custody(
            &issuer,
            &attempt,
            &oracle,
            &mut control,
            None,
            (Some(compute_wire.as_slice()), None),
        );
        verify_integrated_failure(
            IntegratedExpectation {
                id: "MIX-001-wire-framing",
                work: W_WIRE_FRAMING,
                storage: T2_STORAGE,
                expected_error: MALFORMED_WIRE,
                expected_reached: REACHED_ISSUER_CHECK
                    | REACHED_ADMISSION
                    | REACHED_OWNER_GUARD_ENTERED
                    | REACHED_OWNER_GUARD_PASSED
                    | REACHED_STATIC_SOURCE_ENTERED
                    | REACHED_ENCODED
                    | REACHED_DECODE_ENTERED,
                scopes: SCOPES_WIRE_FRAMING,
            },
            &issuer,
            attempt,
            &oracle,
            &control,
            result,
        );
    }

    #[test]
    #[ignore = "owner-authorized BED-038 Wave 2A MIX-001 foreign contract-association wire witness"]
    fn mix_001_wire_source() {
        let (oracle, _) = trap_oracle();
        let (compute_wire, _) = compute_oracle();
        // Frame 1 (association) payload begins at byte 26 (21-byte prefix + 5-byte frame header):
        // [26..58] = fixture_sha256 (equal), [58..90] = contract_sha256 (root-3 vs root-2).
        assert_eq!(&oracle[26..58], &compute_wire[26..58]);
        assert_ne!(&oracle[58..90], &compute_wire[58..90]);
        let mut mixed_wire = oracle;
        mixed_wire[58..90].copy_from_slice(&compute_wire[58..90]);

        let fixture = prepare_fixture();
        let issuer = TrapRequest::new(&fixture, PROFILE).expect("trap issuer");
        let attempt = issuer
            .begin_attempt(W_WIRE_SOURCE, T2_STORAGE)
            .expect("exact wire-source-mix account");
        let mut control = TrapControl::new(TrapProbe::AlternateDecodeWire);
        let result = run_controlled_trap_custody(
            &issuer,
            &attempt,
            &oracle,
            &mut control,
            None,
            (Some(&mixed_wire[..]), None),
        );
        verify_integrated_failure(
            IntegratedExpectation {
                id: "MIX-001-wire-source",
                work: W_WIRE_SOURCE,
                storage: T2_STORAGE,
                expected_error: APPROVED_SOURCE,
                expected_reached: REACHED_ISSUER_CHECK
                    | REACHED_ADMISSION
                    | REACHED_OWNER_GUARD_ENTERED
                    | REACHED_OWNER_GUARD_PASSED
                    | REACHED_STATIC_SOURCE_ENTERED
                    | REACHED_ENCODED
                    | REACHED_DECODE_ENTERED
                    | REACHED_DECODE_PASSED
                    | REACHED_SOURCE_VALIDATION_ENTERED,
                scopes: SCOPES_POST_DECODE,
            },
            &issuer,
            attempt,
            &oracle,
            &control,
            result,
        );
    }

    #[test]
    #[ignore = "owner-authorized BED-038 Wave 2A REPLAY-001 active authority replay witness"]
    fn replay_001_active() {
        let (oracle, _) = trap_oracle();
        let fixture = prepare_fixture();

        // Donor active account: healthy admitted root-3 Contract on the same Fixture.
        let donor_issuer = TrapRequest::new(&fixture, PROFILE).expect("donor trap issuer");
        let donor_attempt = donor_issuer
            .begin_attempt(W_ADMIT_ONLY, T2_STORAGE)
            .expect("exact donor admission account");
        let donor_admitted = admit_accounted(&donor_attempt).expect("donor admission");
        let donor_active = donor_issuer.entry_observation();
        assert_eq!(donor_active.phase, "active");
        assert!(donor_active.first.is_none());
        assert_eq!(donor_active.work_left, 0);
        assert_eq!(donor_active.storage.0, 1_572_864);

        // Same-issuer replay while healthy active must reject without poisoning donor.
        assert_eq!(
            donor_issuer.begin_attempt(W_ADMIT_ONLY, T2_STORAGE).err(),
            Some(ExecutionError::integrity(ISSUED))
        );
        assert_eq!(donor_issuer.entry_observation(), donor_active);

        // Fresh one-shot account on the same Fixture attempting to replay donor's active Contract.
        let issuer = TrapRequest::new(&fixture, PROFILE).expect("fresh trap issuer");
        let attempt = issuer
            .begin_attempt(W_OWNER_GUARD, T2_STORAGE)
            .expect("exact replay-active account");
        assert!(ptr::eq(donor_attempt.fixture(), attempt.fixture()));
        let mut control = TrapControl::new(TrapProbe::ObserveOwnerBoundary);
        let result = run_controlled_trap_custody(
            &issuer,
            &attempt,
            &oracle,
            &mut control,
            Some(donor_admitted.contract()),
            (None, None),
        );
        verify_integrated_failure(
            IntegratedExpectation {
                id: "REPLAY-001-active",
                work: W_OWNER_GUARD,
                storage: T2_STORAGE,
                expected_error: ORIGINAL_OWNER,
                expected_reached: REACHED_ISSUER_CHECK
                    | REACHED_ADMISSION
                    | REACHED_OWNER_GUARD_ENTERED,
                scopes: SCOPES_OWNER_GUARD,
            },
            &issuer,
            attempt,
            &oracle,
            &control,
            result,
        );

        // Donor remained completely unperturbed and closes cleanly with zero live storage.
        assert_eq!(donor_issuer.entry_observation(), donor_active);
        drop(donor_admitted);
        assert_eq!(donor_attempt.finish_closed(), Ok(()));
        let donor_closed = donor_issuer.entry_observation();
        assert_eq!(donor_closed.phase, "closed");
        assert!(donor_closed.first.is_none());
        assert_eq!(donor_closed.storage.0, 0);
    }

    #[test]
    #[ignore = "owner-authorized BED-038 Wave 2A REPLAY-001 closed authority and receipt replay witness"]
    fn replay_001_closed() {
        let (oracle, oracle_digest) = trap_oracle();
        let fixture = prepare_fixture();

        // First issuer completes real admission, retires all storage, and closes cleanly (Ok(())).
        let prior_issuer = TrapRequest::new(&fixture, PROFILE).expect("prior trap issuer");
        let prior_attempt = prior_issuer
            .begin_attempt(W_ADMIT_ONLY, T2_STORAGE)
            .expect("exact prior admission account");
        let prior_admitted = admit_accounted(&prior_attempt).expect("prior admission");
        drop(prior_admitted);
        assert_eq!(prior_attempt.finish_closed(), Ok(()));
        let prior_closed = prior_issuer.entry_observation();
        assert_eq!(prior_closed.phase, "closed");
        assert_eq!(prior_closed.generation, 1);
        assert_eq!(prior_closed.terminal_through, 1);
        assert_eq!(prior_closed.cleanup_reserved, 0);
        assert_eq!(prior_closed.storage, (0, T2_STORAGE, T2_STORAGE, 6));
        assert!(prior_closed.first.is_none());

        // Reissuing on the cleanly reconciled closed TrapRequest must still fail closed.
        assert_eq!(
            prior_issuer.begin_attempt(W_ADMIT_ONLY, T2_STORAGE).err(),
            Some(ExecutionError::integrity(ISSUED))
        );
        assert_eq!(prior_issuer.entry_observation(), prior_closed);

        // Replaying a prior receipt observation into a fresh Attempt must fail at
        // accept_validated_plan's prior-observation guard (`self.observed.is_some()`).
        let issuer = TrapRequest::new(&fixture, PROFILE).expect("fresh trap issuer");
        let attempt = issuer
            .begin_attempt(W_OWNER_GUARD, T2_STORAGE)
            .expect("exact replay-closed account");
        let mut control = TrapControl::new(TrapProbe::PriorObservation);
        let result = run_controlled_trap_custody(
            &issuer,
            &attempt,
            &oracle,
            &mut control,
            None,
            (None, Some(oracle_digest)),
        );
        verify_integrated_failure(
            IntegratedExpectation {
                id: "REPLAY-001-closed",
                work: W_OWNER_GUARD,
                storage: T2_STORAGE,
                expected_error: ORIGINAL_OWNER,
                expected_reached: REACHED_ISSUER_CHECK
                    | REACHED_ADMISSION
                    | REACHED_OWNER_GUARD_ENTERED,
                scopes: SCOPES_OWNER_GUARD,
            },
            &issuer,
            attempt,
            &oracle,
            &control,
            result,
        );
        assert_eq!(prior_issuer.entry_observation(), prior_closed);
    }

    #[test]
    #[ignore = "owner-authorized BED-038 Wave 2A TOCTOU-001 post-validation digest substitution witness"]
    fn toctou_001_digest() {
        let (oracle, _) = trap_oracle();
        let fixture = prepare_fixture();
        let issuer = TrapRequest::new(&fixture, PROFILE).expect("trap issuer");
        let attempt = issuer
            .begin_attempt(W_ORACLE_MISMATCH, T2_STORAGE)
            .expect("exact toctou-digest account");
        let mut control = TrapControl::new(TrapProbe::PostValidationPerturbDigest);
        let result = run_controlled_trap_custody(
            &issuer,
            &attempt,
            &oracle,
            &mut control,
            None,
            (None, None),
        );
        verify_integrated_failure(
            IntegratedExpectation {
                id: "TOCTOU-001-digest",
                work: W_ORACLE_MISMATCH,
                storage: T2_STORAGE,
                expected_error: OBJECT_MISMATCH,
                expected_reached: REACHED_ISSUER_CHECK
                    | REACHED_ADMISSION
                    | REACHED_OWNER_GUARD_ENTERED
                    | REACHED_OWNER_GUARD_PASSED
                    | REACHED_STATIC_SOURCE_ENTERED
                    | REACHED_ENCODED
                    | REACHED_DECODE_ENTERED
                    | REACHED_DECODE_PASSED
                    | REACHED_SOURCE_VALIDATION_ENTERED
                    | REACHED_SOURCE_VALIDATION_PASSED
                    | REACHED_RETAINED_PREFIX_PASSED
                    | REACHED_ORACLE_ENTERED,
                scopes: SCOPES_POST_DECODE,
            },
            &issuer,
            attempt,
            &oracle,
            &control,
            result,
        );
    }

    #[test]
    #[ignore = "owner-authorized BED-038 Wave 2A TOCTOU-001 post-validation wire substitution witness"]
    fn toctou_001_wire() {
        let (oracle, _) = trap_oracle();
        let mut post_validation_wire = oracle;
        post_validation_wire[ORACLE_LEN - 1] ^= 1;

        let fixture = prepare_fixture();
        let issuer = TrapRequest::new(&fixture, PROFILE).expect("trap issuer");
        let attempt = issuer
            .begin_attempt(W_ORACLE_MISMATCH, T2_STORAGE)
            .expect("exact toctou-wire account");
        let mut control = TrapControl::new(TrapProbe::PostValidationPerturbWire);
        let result = run_controlled_trap_custody(
            &issuer,
            &attempt,
            &oracle,
            &mut control,
            None,
            (Some(&post_validation_wire[..]), None),
        );
        verify_integrated_failure(
            IntegratedExpectation {
                id: "TOCTOU-001-wire",
                work: W_ORACLE_MISMATCH,
                storage: T2_STORAGE,
                expected_error: OBJECT_MISMATCH,
                expected_reached: REACHED_ISSUER_CHECK
                    | REACHED_ADMISSION
                    | REACHED_OWNER_GUARD_ENTERED
                    | REACHED_OWNER_GUARD_PASSED
                    | REACHED_STATIC_SOURCE_ENTERED
                    | REACHED_ENCODED
                    | REACHED_DECODE_ENTERED
                    | REACHED_DECODE_PASSED
                    | REACHED_SOURCE_VALIDATION_ENTERED
                    | REACHED_SOURCE_VALIDATION_PASSED
                    | REACHED_RETAINED_PREFIX_PASSED
                    | REACHED_ORACLE_ENTERED,
                scopes: SCOPES_POST_DECODE,
            },
            &issuer,
            attempt,
            &oracle,
            &control,
            result,
        );
    }
}

/// BED-038 Stage N1 `trap` T2 Wave 2B: authorized second-wave items 5–9
/// (`PARTIAL-001`, `UNWIND-001`, `ACCOUNTING-001`, `THREAD-001`, `CONFIG-001`),
/// paired with component accounting/unwind probes in `fixture::attempt::tests`,
/// out-of-tree `THREAD-001` metadata compile-fail probes, and out-of-tree
/// `MUTATION-001` guard-kill overlays. Zero credit is claimed for still-open
/// Wave 1 negative items (`RESOURCE-003`, `SELECT-002` runtime, `AUTH-002`,
/// `AUTH-003`, `AUTH-006`, numeric stale-generation `AUTH-005`, `REP-*`,
/// `LEDGER-*`), Wave 3 hardening, or positive `trap_plan_t2_positive_custody`.
#[cfg(test)]
mod wave_two_b {
    use super::{
        admit_accounted, fs, hex, lower_accounted_trap_plan, run_controlled_trap_custody,
        run_trap_custody, Attempt, ExecutionError, Fixture, NativePlanV1, Request, TrapControl,
        TrapCutLedger, TrapProbe, TrapRequest, ORACLE_DIGEST, ORACLE_LEN, PHASE, PROFILE,
        REACHED_ADMISSION, REACHED_DECODE_ENTERED, REACHED_DECODE_PASSED, REACHED_ENCODED,
        REACHED_ISSUER_CHECK, REACHED_ORACLE_ENTERED, REACHED_OWNER_GUARD_ENTERED,
        REACHED_OWNER_GUARD_PASSED, REACHED_RETAINED_PREFIX_PASSED,
        REACHED_RETIREMENT_PREFLIGHT_ENTERED, REACHED_SOURCE_VALIDATION_ENTERED,
        REACHED_SOURCE_VALIDATION_PASSED, REACHED_STATIC_SOURCE_ENTERED, ROOT, T2_STORAGE,
    };
    use crate::execution::native::sha256;
    use crate::execution::{ErrorKind, START};
    use std::panic::{catch_unwind, AssertUnwindSafe};

    const ISSUED: &str = "N1 trap request already issued";
    const DESTRUCTION_UNPROVED: &str = "N1 destruction not established";
    const ABANDONED: &str = "N1 attempt abandoned";
    const RETAINED_WORK_ERR: &str = "N1 trap custody retained work";
    const RETIREMENT_LEDGER_ERR: &str = "N1 trap retirement ledger";

    fn prepare_fixture() -> Fixture {
        Fixture::prepare(Fixture::frozen_bytes()).expect("authenticated frozen source")
    }

    fn trap_oracle() -> [u8; ORACLE_LEN] {
        let path =
            std::env::var_os("BOWFIN_WAVE_TWO_B_TRAP_ORACLE").expect("authenticated trap oracle");
        let bytes: [u8; ORACLE_LEN] = fs::read(path)
            .expect("read trap oracle")
            .try_into()
            .expect("exact trap oracle length");
        let digest = sha256::digest(&bytes).expect("trap oracle digest");
        assert_eq!(hex(digest), ORACLE_DIGEST.as_bytes());
        bytes
    }

    fn limit_error(label: &'static str) -> ExecutionError {
        ExecutionError::new(ErrorKind::ConfiguredLimit(label), START)
    }

    struct PartialExpectation<'a> {
        id: &'static str,
        work: usize,
        storage: usize,
        expected_error: ExecutionError,
        expected_left: usize,
        expected_peak: usize,
        expected_reached: u32,
        expected_scopes: &'a [(usize, usize, usize)],
    }

    fn verify_partial_failure(
        expect: PartialExpectation<'_>,
        issuer: &TrapRequest<'_>,
        attempt: Attempt<'_>,
        oracle: &[u8; ORACLE_LEN],
        reached: u32,
        result: Result<Option<super::TrapCustodyReceipt>, ExecutionError>,
    ) {
        let _ = PHASE.replace(None);
        let first = match result {
            Ok(Some(_)) => panic!("{} unexpectedly minted a seal receipt", expect.id),
            Ok(None) => panic!("{} unexpectedly succeeded without error", expect.id),
            Err(error) => error,
        };
        let post_failure = issuer.entry_observation();
        let events = issuer.cleanup_events();
        let observed_scopes: Vec<(usize, usize, usize)> = events
            .iter()
            .map(|e| (e.reserved, e.allocations, e.bytes))
            .collect();
        eprintln!(
            "{} reached=0x{:x} work_spent={} work_left={} scopes={observed_scopes:?} first={first:?}",
            expect.id,
            reached,
            expect.work - post_failure.work_left,
            post_failure.work_left
        );
        assert_eq!(first, expect.expected_error, "{} first error", expect.id);
        assert_eq!(reached, expect.expected_reached, "{} reach mask", expect.id);
        assert_eq!(
            post_failure.work_left, expect.expected_left,
            "{} work_left",
            expect.id
        );
        assert_eq!(post_failure.work_initial, expect.work);
        assert_eq!(post_failure.phase, "active");
        assert_eq!(post_failure.terminal_through, 0);
        assert_eq!(post_failure.cleanup_reserved, 1);
        assert_eq!(post_failure.first.as_ref(), Some(&first));
        assert_eq!(post_failure.compute_step_body_started, 0);
        assert!(events.iter().all(|e| e.destroyed));
        assert_eq!(
            observed_scopes.as_slice(),
            expect.expected_scopes,
            "{} ordered disposal scopes",
            expect.id
        );
        let disposed: usize = events.iter().map(|e| e.allocations).sum();
        assert_eq!(
            post_failure.storage,
            (0, expect.expected_peak, expect.storage, disposed)
        );

        // LIFECYCLE-001: sticky poisoned retry charges zero work and runs zero callbacks.
        let retry = run_trap_custody(issuer, &attempt, oracle)
            .err()
            .expect("sticky retry");
        let _ = PHASE.replace(None);
        assert_eq!(retry, first);
        assert_eq!(issuer.entry_observation(), post_failure);
        assert_eq!(issuer.cleanup_events(), events);

        // LIFECYCLE-002 (active): issuer refuses second Attempt while active.
        assert_eq!(
            issuer.begin_attempt(expect.work, expect.storage).err(),
            Some(ExecutionError::integrity(ISSUED))
        );
        assert_eq!(issuer.entry_observation(), post_failure);

        // LIFECYCLE-003 & LIFECYCLE-004: close preserves first error and reconciles live=0.
        assert_eq!(attempt.finish_closed(), Err(first.clone()));
        let closed = issuer.entry_observation();
        let terminal = closed.last_terminal.as_ref().expect("terminal summary");
        assert_eq!(terminal.id, post_failure.attempt_id);
        assert_eq!(terminal.failure.as_ref(), Some(&first));
        assert_eq!(terminal.work_spent, expect.work - expect.expected_left);
        assert_eq!(terminal.cleanup_spent, disposed);
        assert_eq!(terminal.storage_peak, expect.expected_peak);
        assert_eq!(closed.phase, "closed");
        assert_eq!(closed.terminal_through, 1);
        assert_eq!(closed.cleanup_reserved, 0);
        assert_eq!(
            closed.storage,
            (0, expect.expected_peak, expect.storage, disposed)
        );
        assert_eq!(closed.first.as_ref(), Some(&first));

        // LIFECYCLE-002 (closed): issuer refuses second Attempt after close.
        assert_eq!(
            issuer.begin_attempt(expect.work, expect.storage).err(),
            Some(ExecutionError::integrity(ISSUED))
        );
        assert_eq!(issuer.entry_observation(), closed);
    }

    #[test]
    #[ignore = "owner-authorized BED-038 Wave 2B PARTIAL-001 stage 1 (Attempt opened, pre-admission)"]
    fn partial_001_stage1_attempt_opened() {
        let oracle = trap_oracle();
        let fixture = prepare_fixture();
        let issuer = TrapRequest::new(&fixture, PROFILE).expect("trap issuer");
        // 1 terminal escrow + 31 available = 32 (< T2_ISSUER_WORK = 32).
        let attempt = issuer.begin_attempt(32, 0).expect("stage 1 account");
        let mut control = TrapControl::new(TrapProbe::ObserveOwnerBoundary);
        let result = run_controlled_trap_custody(
            &issuer,
            &attempt,
            &oracle,
            &mut control,
            None,
            (None, None),
        );
        let denial = attempt.construction_denial().expect("stage 1 work denial");
        assert_eq!((denial.requested, denial.available), (32, 31));
        verify_partial_failure(
            PartialExpectation {
                id: "PARTIAL-001-stage1",
                work: 32,
                storage: 0,
                expected_error: limit_error("N1 attempt work"),
                expected_left: 31,
                expected_peak: 0,
                expected_reached: 0,
                expected_scopes: &[],
            },
            &issuer,
            attempt,
            &oracle,
            control.reached,
            result,
        );
    }

    #[test]
    #[ignore = "owner-authorized BED-038 Wave 2B PARTIAL-001 stage 2 (Contract admitted + 1 lowering Vec)"]
    fn partial_001_stage2_contract_admitted_partial_lowering() {
        let oracle = trap_oracle();
        let fixture = prepare_fixture();
        let issuer = TrapRequest::new(&fixture, PROFILE).expect("trap issuer");
        // 425 (admission complete) + 1 (lowering entry) + 1 (reserve_allocation) + 1 (reserve_vec functions) = 428.
        let attempt = issuer
            .begin_attempt(428, T2_STORAGE)
            .expect("stage 2 account");
        let mut control = TrapControl::new(TrapProbe::ObserveOwnerBoundary);
        let result = run_controlled_trap_custody(
            &issuer,
            &attempt,
            &oracle,
            &mut control,
            None,
            (None, None),
        );
        let denial = attempt.construction_denial().expect("stage 2 work denial");
        assert_eq!((denial.requested, denial.available), (1, 0));
        let events = issuer.cleanup_events();
        assert_eq!(events.len(), 3);
        assert!(events[1].bytes > 0);
        let expected = [
            (3, 3, 1_572_864),
            (1, 1, events[1].bytes),
            (3, 3, 1_572_864),
        ];
        verify_partial_failure(
            PartialExpectation {
                id: "PARTIAL-001-stage2",
                work: 428,
                storage: T2_STORAGE,
                expected_error: limit_error("N1 attempt work"),
                expected_left: 0,
                expected_peak: T2_STORAGE,
                expected_reached: REACHED_ISSUER_CHECK | REACHED_ADMISSION,
                expected_scopes: &expected,
            },
            &issuer,
            attempt,
            &oracle,
            control.reached,
            result,
        );
    }

    #[test]
    #[ignore = "owner-authorized BED-038 Wave 2B PARTIAL-001 stage 3 (NativePlanV1 assembled)"]
    fn partial_001_stage3_plan_assembled() {
        let oracle = trap_oracle();
        let fixture = prepare_fixture();
        let issuer = TrapRequest::new(&fixture, PROFILE).expect("trap issuer");
        // 21,904 through lowering + 63 (< T2_ORIGIN_WORK = 64) = 21,967.
        let attempt = issuer
            .begin_attempt(21_967, T2_STORAGE)
            .expect("stage 3 account");
        let mut control = TrapControl::new(TrapProbe::ObserveOwnerBoundary);
        let result = run_controlled_trap_custody(
            &issuer,
            &attempt,
            &oracle,
            &mut control,
            None,
            (None, None),
        );
        let denial = attempt.construction_denial().expect("stage 3 work denial");
        assert_eq!((denial.requested, denial.available), (64, 63));
        verify_partial_failure(
            PartialExpectation {
                id: "PARTIAL-001-stage3",
                work: 21_967,
                storage: T2_STORAGE,
                expected_error: limit_error("N1 attempt work"),
                expected_left: 63,
                expected_peak: T2_STORAGE,
                expected_reached: REACHED_ISSUER_CHECK | REACHED_ADMISSION,
                expected_scopes: &[(3, 3, 1_572_864), (104, 50, 442_384), (3, 3, 1_572_864)],
            },
            &issuer,
            attempt,
            &oracle,
            control.reached,
            result,
        );
    }

    #[test]
    #[ignore = "owner-authorized BED-038 Wave 2B PARTIAL-001 stage 4 (StaticFrames + PathProof + path buffers built)"]
    fn partial_001_stage4_static_and_paths_built() {
        let oracle = trap_oracle();
        let fixture = prepare_fixture();
        let issuer = TrapRequest::new(&fixture, PROFILE).expect("trap issuer");
        // Exact prefix through StaticFrames::new, trap_plan_paths::derive, and path_frames = 92,320.
        let attempt = issuer
            .begin_attempt(92_320, T2_STORAGE)
            .expect("stage 4 account");
        let mut control = TrapControl::new(TrapProbe::ObserveOwnerBoundary);
        let result = run_controlled_trap_custody(
            &issuer,
            &attempt,
            &oracle,
            &mut control,
            None,
            (None, None),
        );
        let denial = attempt.construction_denial().expect("stage 4 work denial");
        assert_eq!((denial.requested, denial.available), (1, 0));
        verify_partial_failure(
            PartialExpectation {
                id: "PARTIAL-001-stage4",
                work: 92_320,
                storage: T2_STORAGE,
                expected_error: limit_error("N1 attempt work"),
                expected_left: 0,
                expected_peak: T2_STORAGE,
                expected_reached: REACHED_ISSUER_CHECK
                    | REACHED_ADMISSION
                    | REACHED_OWNER_GUARD_ENTERED
                    | REACHED_OWNER_GUARD_PASSED
                    | REACHED_STATIC_SOURCE_ENTERED,
                expected_scopes: &[
                    (3, 3, 1_572_864),
                    (1, 1, 1_152),
                    (21, 21, 1_000_984),
                    (104, 50, 442_384),
                    (3, 3, 1_572_864),
                ],
            },
            &issuer,
            attempt,
            &oracle,
            control.reached,
            result,
        );
    }

    #[test]
    #[ignore = "owner-authorized BED-038 Wave 2B PARTIAL-001 stage 5 (Encoded owner built)"]
    fn partial_001_stage5_encoded_built() {
        let oracle = trap_oracle();
        let fixture = prepare_fixture();
        let issuer = TrapRequest::new(&fixture, PROFILE).expect("trap issuer");
        let attempt = issuer
            .begin_attempt(472_018, T2_STORAGE)
            .expect("stage 5 account");
        let mut control = TrapControl::new(TrapProbe::ObserveOwnerBoundary);
        let result = run_controlled_trap_custody(
            &issuer,
            &attempt,
            &oracle,
            &mut control,
            None,
            (None, None),
        );
        let denial = attempt.construction_denial().expect("stage 5 work denial");
        assert_eq!((denial.requested, denial.available), (1, 0));
        verify_partial_failure(
            PartialExpectation {
                id: "PARTIAL-001-stage5",
                work: 472_018,
                storage: T2_STORAGE,
                expected_error: limit_error("N1 attempt work"),
                expected_left: 0,
                expected_peak: T2_STORAGE,
                expected_reached: REACHED_ISSUER_CHECK
                    | REACHED_ADMISSION
                    | REACHED_OWNER_GUARD_ENTERED
                    | REACHED_OWNER_GUARD_PASSED
                    | REACHED_STATIC_SOURCE_ENTERED
                    | REACHED_ENCODED
                    | REACHED_DECODE_ENTERED,
                expected_scopes: &[
                    (3, 3, 1_572_864),
                    (1, 1, 1_152),
                    (24, 24, 1_046_656),
                    (104, 50, 442_384),
                    (3, 3, 1_572_864),
                ],
            },
            &issuer,
            attempt,
            &oracle,
            control.reached,
            result,
        );
    }

    #[test]
    #[ignore = "owner-authorized BED-038 Wave 2B PARTIAL-001 stage 6 (Decoded + Replay comparison scratch built)"]
    fn partial_001_stage6_decoded_and_scratch_built() {
        let oracle = trap_oracle();
        let fixture = prepare_fixture();
        let issuer = TrapRequest::new(&fixture, PROFILE).expect("trap issuer");
        // 549,322 reaches comparator entry (26 budget allocs); 575,000 is strictly inside
        // trap_plan_compare::validate after witness() and boxed Replay (27th budget alloc =
        // 8,400 B -> 1,057,317 B; live = 3,072,565 B; reserved = 135) while both Decoded
        // and Scratch<Replay> are live on the stack (before 578,868 comparator exit).
        let attempt = issuer
            .begin_attempt(575_000, T2_STORAGE)
            .expect("stage 6 account");
        let mut control = TrapControl::new(TrapProbe::ObserveOwnerBoundary);
        let result = run_controlled_trap_custody(
            &issuer,
            &attempt,
            &oracle,
            &mut control,
            None,
            (None, None),
        );
        let denial = attempt.construction_denial().expect("stage 6 work denial");
        assert_eq!(
            denial.site.file(),
            "compiler/execution/native/trap_plan_compare.rs"
        );
        assert_eq!(denial.live, 3_072_565);
        assert_eq!(denial.reserved, 135);
        let left = issuer.entry_observation().work_left;
        assert!(denial.available == left && denial.requested > denial.available);
        verify_partial_failure(
            PartialExpectation {
                id: "PARTIAL-001-stage6",
                work: 575_000,
                storage: T2_STORAGE,
                expected_error: limit_error("N1 attempt work"),
                expected_left: left,
                expected_peak: T2_STORAGE,
                expected_reached: REACHED_ISSUER_CHECK
                    | REACHED_ADMISSION
                    | REACHED_OWNER_GUARD_ENTERED
                    | REACHED_OWNER_GUARD_PASSED
                    | REACHED_STATIC_SOURCE_ENTERED
                    | REACHED_ENCODED
                    | REACHED_DECODE_ENTERED
                    | REACHED_DECODE_PASSED
                    | REACHED_SOURCE_VALIDATION_ENTERED,
                expected_scopes: &[
                    (3, 3, 1_572_864),
                    (1, 1, 1_152),
                    (27, 27, 1_057_317),
                    (104, 50, 442_384),
                    (3, 3, 1_572_864),
                ],
            },
            &issuer,
            attempt,
            &oracle,
            control.reached,
            result,
        );
    }

    #[test]
    #[ignore = "owner-authorized BED-038 Wave 2B PARTIAL-001 stage 7 (Source comparison complete, Encoded retained)"]
    fn partial_001_stage7_source_compared() {
        let oracle = trap_oracle();
        let fixture = prepare_fixture();
        let issuer = TrapRequest::new(&fixture, PROFILE).expect("trap issuer");
        let attempt = issuer
            .begin_attempt(669_632, T2_STORAGE)
            .expect("stage 7 account");
        let mut control = TrapControl::new(TrapProbe::ObserveOwnerBoundary);
        let result = run_controlled_trap_custody(
            &issuer,
            &attempt,
            &oracle,
            &mut control,
            None,
            (None, None),
        );
        let denial = attempt.construction_denial().expect("stage 7 work denial");
        assert_eq!((denial.requested, denial.available), (256, 255));
        verify_partial_failure(
            PartialExpectation {
                id: "PARTIAL-001-stage7",
                work: 669_632,
                storage: T2_STORAGE,
                expected_error: limit_error("N1 attempt work"),
                expected_left: 255,
                expected_peak: T2_STORAGE,
                expected_reached: REACHED_ISSUER_CHECK
                    | REACHED_ADMISSION
                    | REACHED_OWNER_GUARD_ENTERED
                    | REACHED_OWNER_GUARD_PASSED
                    | REACHED_STATIC_SOURCE_ENTERED
                    | REACHED_ENCODED
                    | REACHED_DECODE_ENTERED
                    | REACHED_DECODE_PASSED
                    | REACHED_SOURCE_VALIDATION_ENTERED
                    | REACHED_SOURCE_VALIDATION_PASSED,
                expected_scopes: &[
                    (3, 3, 1_572_864),
                    (1, 1, 1_152),
                    (27, 27, 1_057_317),
                    (104, 50, 442_384),
                    (3, 3, 1_572_864),
                ],
            },
            &issuer,
            attempt,
            &oracle,
            control.reached,
            result,
        );
    }

    #[test]
    #[ignore = "owner-authorized BED-038 Wave 2B PARTIAL-001 stage 8 (Oracle comparison complete, preflight debit short)"]
    fn partial_001_stage8_oracle_complete() {
        let oracle = trap_oracle();
        let fixture = prepare_fixture();
        let issuer = TrapRequest::new(&fixture, PROFILE).expect("trap issuer");
        let attempt = issuer
            .begin_attempt(698_712, T2_STORAGE)
            .expect("stage 8 account");
        let mut control = TrapControl::new(TrapProbe::ObserveOwnerBoundary);
        let result = run_controlled_trap_custody(
            &issuer,
            &attempt,
            &oracle,
            &mut control,
            None,
            (None, None),
        );
        let denial = attempt.construction_denial().expect("stage 8 work denial");
        assert_eq!((denial.requested, denial.available), (96, 95));
        verify_partial_failure(
            PartialExpectation {
                id: "PARTIAL-001-stage8",
                work: 698_712,
                storage: T2_STORAGE,
                expected_error: limit_error("N1 attempt work"),
                expected_left: 95,
                expected_peak: T2_STORAGE,
                expected_reached: REACHED_ISSUER_CHECK
                    | REACHED_ADMISSION
                    | REACHED_OWNER_GUARD_ENTERED
                    | REACHED_OWNER_GUARD_PASSED
                    | REACHED_STATIC_SOURCE_ENTERED
                    | REACHED_ENCODED
                    | REACHED_DECODE_ENTERED
                    | REACHED_DECODE_PASSED
                    | REACHED_SOURCE_VALIDATION_ENTERED
                    | REACHED_SOURCE_VALIDATION_PASSED
                    | REACHED_RETAINED_PREFIX_PASSED
                    | REACHED_ORACLE_ENTERED
                    | REACHED_RETIREMENT_PREFLIGHT_ENTERED,
                expected_scopes: &[
                    (3, 3, 1_572_864),
                    (1, 1, 1_152),
                    (27, 27, 1_057_317),
                    (104, 50, 442_384),
                    (3, 3, 1_572_864),
                ],
            },
            &issuer,
            attempt,
            &oracle,
            control.reached,
            result,
        );
    }

    #[test]
    #[ignore = "owner-authorized BED-038 Wave 2B PARTIAL-001 stage 9 (Retirement preflight paid, predicate rejects pre-seal)"]
    fn partial_001_stage9_retirement_predicate() {
        let oracle = trap_oracle();
        let fixture = prepare_fixture();
        let issuer = TrapRequest::new(&fixture, PROFILE).expect("trap issuer");
        // Full pre-seal work prefix = 698,617 + 96 = 698,713 (work_left = 0).
        let attempt = issuer
            .begin_attempt(698_713, T2_STORAGE)
            .expect("stage 9 account");
        let mut control = TrapControl::new(TrapProbe::RetirementDuplicateLowering);
        let result = run_controlled_trap_custody(
            &issuer,
            &attempt,
            &oracle,
            &mut control,
            None,
            (None, None),
        );
        assert!(attempt.construction_denial().is_none());
        verify_partial_failure(
            PartialExpectation {
                id: "PARTIAL-001-stage9",
                work: 698_713,
                storage: T2_STORAGE,
                expected_error: ExecutionError::integrity(RETIREMENT_LEDGER_ERR),
                expected_left: 0,
                expected_peak: T2_STORAGE,
                expected_reached: REACHED_ISSUER_CHECK
                    | REACHED_ADMISSION
                    | REACHED_OWNER_GUARD_ENTERED
                    | REACHED_OWNER_GUARD_PASSED
                    | REACHED_STATIC_SOURCE_ENTERED
                    | REACHED_ENCODED
                    | REACHED_DECODE_ENTERED
                    | REACHED_DECODE_PASSED
                    | REACHED_SOURCE_VALIDATION_ENTERED
                    | REACHED_SOURCE_VALIDATION_PASSED
                    | REACHED_RETAINED_PREFIX_PASSED
                    | REACHED_ORACLE_ENTERED
                    | REACHED_RETIREMENT_PREFLIGHT_ENTERED,
                expected_scopes: &[
                    (3, 3, 1_572_864),
                    (1, 1, 1_152),
                    (27, 27, 1_057_317),
                    (104, 50, 442_384),
                    (3, 3, 1_572_864),
                ],
            },
            &issuer,
            attempt,
            &oracle,
            control.reached,
            result,
        );
    }

    #[test]
    #[ignore = "owner-authorized BED-038 Wave 2B UNWIND-001 after AdmittedAttempt construction"]
    fn unwind_001_after_admission() {
        let oracle = trap_oracle();
        let fixture = prepare_fixture();
        let issuer = TrapRequest::new(&fixture, PROFILE).expect("trap issuer");
        let mut reached = 0;
        let caught = catch_unwind(AssertUnwindSafe(|| {
            let attempt = issuer
                .begin_attempt(425, T2_STORAGE)
                .expect("unwind-admission account");
            let mut control = TrapControl::new(TrapProbe::UnwindAfterAdmission);
            let res = run_controlled_trap_custody(
                &issuer,
                &attempt,
                &oracle,
                &mut control,
                None,
                (None, None),
            );
            reached = control.reached;
            res
        }));
        let _ = PHASE.replace(None);
        assert!(caught.is_err(), "panic must unwind");
        let obs = issuer.entry_observation();
        let events = issuer.cleanup_events();
        // Both admission scopes (expected extraction + AdmittedAttempt::drop) establish destruction.
        assert!(events.iter().all(|e| e.destroyed));
        assert_eq!(events.len(), 2);
        assert_eq!(obs.phase, "closed");
        assert_eq!(obs.terminal_through, 1);
        assert_eq!(obs.cleanup_reserved, 0);
        assert_eq!(obs.storage, (0, T2_STORAGE, T2_STORAGE, 6));
        assert_eq!(obs.first, Some(ExecutionError::integrity(ABANDONED)));
        assert_eq!(
            issuer.begin_attempt(425, T2_STORAGE).err(),
            Some(ExecutionError::integrity(ISSUED))
        );
        eprintln!(
            "UNWIND-001-after-admission reached_pre={reached} phase={} storage={:?} first={:?} status=PASS",
            obs.phase, obs.storage, obs.first
        );
    }

    #[test]
    #[ignore = "owner-authorized BED-038 Wave 2B UNWIND-001 at owner boundary with NativePlanV1 live"]
    fn unwind_001_owner_boundary() {
        let oracle = trap_oracle();
        let fixture = prepare_fixture();
        let issuer = TrapRequest::new(&fixture, PROFILE).expect("trap issuer");
        let caught = catch_unwind(AssertUnwindSafe(|| {
            let attempt = issuer
                .begin_attempt(21_968, T2_STORAGE)
                .expect("unwind-owner account");
            let mut control = TrapControl::new(TrapProbe::UnwindAtOwnerBoundary);
            let _ = run_controlled_trap_custody(
                &issuer,
                &attempt,
                &oracle,
                &mut control,
                None,
                (None, None),
            );
        }));
        let _ = PHASE.replace(None);
        assert!(caught.is_err(), "panic must unwind");
        let obs = issuer.entry_observation();
        let events = issuer.cleanup_events();
        assert_eq!(events.len(), 3);
        assert!(events[0].destroyed && !events[1].destroyed && events[2].destroyed);
        assert_eq!(
            (events[1].reserved, events[1].allocations, events[1].bytes),
            (104, 50, 442_384)
        );
        assert_eq!(obs.phase, "closed");
        assert_eq!(obs.terminal_through, 1);
        assert_eq!(obs.cleanup_reserved, 0);
        assert_eq!(obs.storage.0, 442_384);
        assert_eq!(obs.storage.3, 6);
        assert_eq!(
            obs.first,
            Some(ExecutionError::integrity(DESTRUCTION_UNPROVED))
        );
        assert_eq!(
            issuer.begin_attempt(21_968, T2_STORAGE).err(),
            Some(ExecutionError::integrity(ISSUED))
        );
        eprintln!(
            "UNWIND-001-owner-boundary storage={:?} first={:?} status=PASS",
            obs.storage, obs.first
        );
    }

    #[test]
    #[ignore = "owner-authorized BED-038 Wave 2B UNWIND-001 after Encoded construction"]
    fn unwind_001_after_encode() {
        let oracle = trap_oracle();
        let fixture = prepare_fixture();
        let issuer = TrapRequest::new(&fixture, PROFILE).expect("trap issuer");
        let caught = catch_unwind(AssertUnwindSafe(|| {
            let attempt = issuer
                .begin_attempt(472_018, T2_STORAGE)
                .expect("unwind-encode account");
            let mut control = TrapControl::new(TrapProbe::UnwindAfterEncode);
            let _ = run_controlled_trap_custody(
                &issuer,
                &attempt,
                &oracle,
                &mut control,
                None,
                (None, None),
            );
        }));
        let _ = PHASE.replace(None);
        assert!(caught.is_err(), "panic must unwind");
        let obs = issuer.entry_observation();
        let events = issuer.cleanup_events();
        assert_eq!(events.len(), 5);
        assert_eq!(
            events.iter().map(|e| e.destroyed).collect::<Vec<_>>(),
            vec![true, true, false, false, true]
        );
        // Unproved budget (1,046,656) + unproved lowering (442,384) remain charged = 1,489,040.
        assert_eq!(obs.storage.0, 1_489_040);
        assert_eq!(obs.storage.3, 7);
        assert_eq!(obs.phase, "closed");
        assert_eq!(obs.cleanup_reserved, 0);
        assert_eq!(
            obs.first,
            Some(ExecutionError::integrity(DESTRUCTION_UNPROVED))
        );
        eprintln!(
            "UNWIND-001-after-encode storage={:?} first={:?} status=PASS",
            obs.storage, obs.first
        );
    }

    #[test]
    #[ignore = "owner-authorized BED-038 Wave 2B UNWIND-001 immediately before retirement preflight"]
    fn unwind_001_pre_retirement() {
        let oracle = trap_oracle();
        let fixture = prepare_fixture();
        let issuer = TrapRequest::new(&fixture, PROFILE).expect("trap issuer");
        let attempt = issuer
            .begin_attempt(698_617, T2_STORAGE)
            .expect("unwind-pre-retirement account");
        let mut control = TrapControl::new(TrapProbe::UnwindBeforeRetirement);
        let caught = catch_unwind(AssertUnwindSafe(|| {
            run_controlled_trap_custody(
                &issuer,
                &attempt,
                &oracle,
                &mut control,
                None,
                (None, None),
            )
        }));
        let _ = PHASE.replace(None);
        assert!(caught.is_err(), "panic must unwind before TrapSeal");
        assert_eq!(
            control.reached,
            REACHED_ISSUER_CHECK
                | REACHED_ADMISSION
                | REACHED_OWNER_GUARD_ENTERED
                | REACHED_OWNER_GUARD_PASSED
                | REACHED_STATIC_SOURCE_ENTERED
                | REACHED_ENCODED
                | REACHED_DECODE_ENTERED
                | REACHED_DECODE_PASSED
                | REACHED_SOURCE_VALIDATION_ENTERED
                | REACHED_SOURCE_VALIDATION_PASSED
                | REACHED_RETAINED_PREFIX_PASSED
                | REACHED_ORACLE_ENTERED
                | REACHED_RETIREMENT_PREFLIGHT_ENTERED
        );

        let expected_err = ExecutionError::integrity(DESTRUCTION_UNPROVED);
        let mid = issuer.entry_observation();
        assert_eq!(mid.phase, "active");
        assert_eq!(mid.work_left, 0);
        // Unproved budget (1,057,317) + unproved lowering (442,384) = 1,499,701 bytes charged.
        assert_eq!(mid.storage.0, 1_499_701);
        assert_eq!(mid.cleanup_reserved, 1);
        assert_eq!(mid.first.as_ref(), Some(&expected_err));

        // Post-unwind sticky retry and readiness fail closed with zero debit and zero RefCell poison.
        assert_eq!(attempt.work(0), Err(expected_err.clone()));
        let retry = run_trap_custody(&issuer, &attempt, &oracle)
            .err()
            .expect("post-unwind sticky retry");
        let _ = PHASE.replace(None);
        assert_eq!(retry, expected_err);
        assert_eq!(issuer.entry_observation(), mid);

        assert_eq!(attempt.finish_closed(), Err(expected_err.clone()));
        let closed = issuer.entry_observation();
        assert_eq!(closed.phase, "closed");
        assert_eq!(closed.terminal_through, 1);
        assert_eq!(closed.cleanup_reserved, 0);
        assert_eq!(closed.storage.0, 1_499_701);
        assert_eq!(closed.first, Some(expected_err));
        assert_eq!(
            issuer.begin_attempt(698_617, T2_STORAGE).err(),
            Some(ExecutionError::integrity(ISSUED))
        );
        eprintln!(
            "UNWIND-001-pre-retirement storage={:?} terminal={:?} status=PASS",
            closed.storage, closed.last_terminal
        );
    }

    #[test]
    #[ignore = "owner-authorized BED-038 Wave 2B ACCOUNTING-001 integrated T2 zero and 1-unit escrow floor"]
    fn accounting_001_t2_zero_and_escrow_floor() {
        let oracle = trap_oracle();
        let fixture = prepare_fixture();

        // Work = 0 rejected at begin_attempt before any Attempt handle exists.
        let zero_issuer = TrapRequest::new(&fixture, PROFILE).expect("zero issuer");
        let zero_err = zero_issuer
            .begin_attempt(0, T2_STORAGE)
            .err()
            .expect("0 work must reject");
        assert_eq!(zero_err, limit_error("N1 attempt cleanup"));
        assert_eq!(zero_issuer.entry_observation().phase, "closed");
        assert_eq!(
            zero_issuer.begin_attempt(1, T2_STORAGE).err(),
            Some(ExecutionError::integrity(ISSUED))
        );

        // Work = 1 pays terminal escrow only; run_trap_custody fails at T2_ISSUER_WORK (32/0).
        let one_issuer = TrapRequest::new(&fixture, PROFILE).expect("1-unit issuer");
        let one_attempt = one_issuer
            .begin_attempt(1, T2_STORAGE)
            .expect("1-unit escrow account");
        let result = run_trap_custody(&one_issuer, &one_attempt, &oracle);
        let denial = one_attempt
            .construction_denial()
            .expect("entry work denial");
        assert_eq!((denial.requested, denial.available), (32, 0));
        verify_partial_failure(
            PartialExpectation {
                id: "ACCOUNTING-001-t2-escrow-only",
                work: 1,
                storage: T2_STORAGE,
                expected_error: limit_error("N1 attempt work"),
                expected_left: 0,
                expected_peak: 0,
                expected_reached: 0,
                expected_scopes: &[],
            },
            &one_issuer,
            one_attempt,
            &oracle,
            0,
            result,
        );
    }

    #[test]
    #[ignore = "owner-authorized BED-038 Wave 2B ACCOUNTING-001 integrated T2 retained-prefix over-limit rejection"]
    fn accounting_001_t2_retained_prefix_over_limit() {
        let oracle = trap_oracle();
        let fixture = prepare_fixture();
        let issuer = TrapRequest::new(&fixture, PROFILE).expect("trap issuer");
        // Retained limit = 669,633. Issue 669,634 and spend 1 lawful unit pre-entry so the
        // unchanged T2 route reaches trap_plan.rs retained_prefix_ok with spent = 669,634
        // (limit + 1) and work_left = 0.
        let attempt = issuer
            .begin_attempt(669_634, T2_STORAGE)
            .expect("exact retained-prefix+1 account");
        attempt.work(1).expect("1 pre-entry work debit");
        let mut control = TrapControl::new(TrapProbe::ObserveOwnerBoundary);
        let result = run_controlled_trap_custody(
            &issuer,
            &attempt,
            &oracle,
            &mut control,
            None,
            (None, None),
        );
        assert!(attempt.construction_denial().is_none());
        verify_partial_failure(
            PartialExpectation {
                id: "ACCOUNTING-001-t2-retained-prefix",
                work: 669_634,
                storage: T2_STORAGE,
                expected_error: ExecutionError::integrity(RETAINED_WORK_ERR),
                expected_left: 0,
                expected_peak: T2_STORAGE,
                expected_reached: REACHED_ISSUER_CHECK
                    | REACHED_ADMISSION
                    | REACHED_OWNER_GUARD_ENTERED
                    | REACHED_OWNER_GUARD_PASSED
                    | REACHED_STATIC_SOURCE_ENTERED
                    | REACHED_ENCODED
                    | REACHED_DECODE_ENTERED
                    | REACHED_DECODE_PASSED
                    | REACHED_SOURCE_VALIDATION_ENTERED
                    | REACHED_SOURCE_VALIDATION_PASSED,
                expected_scopes: &[
                    (3, 3, 1_572_864),
                    (1, 1, 1_152),
                    (27, 27, 1_057_317),
                    (104, 50, 442_384),
                    (3, 3, 1_572_864),
                ],
            },
            &issuer,
            attempt,
            &oracle,
            control.reached,
            result,
        );
    }

    #[test]
    #[ignore = "owner-authorized BED-038 Wave 2B ACCOUNTING-001 root-3 disposal conservation boundary"]
    fn accounting_001_t2_disposal_allowance_boundary() {
        let req = Request::new(prepare_fixture(), ROOT).expect("root-3 request");
        // 1 escrow + 392 admit + 21,479 lower_accounted_trap_plan = 21,872 exact work, 56 disposals.
        let attempt = req
            .begin_attempt(21_872, T2_STORAGE)
            .expect("exact root-3 lowering account");
        let admitted = admit_accounted(&attempt).expect("root-3 admission");
        let mut observed_ops = 0;
        lower_accounted_trap_plan(
            &admitted,
            &mut |plan: &NativePlanV1<'_>, ledger: &TrapCutLedger| {
                observed_ops = plan.operations.len() + ledger.rows.len();
                Ok(())
            },
        )
        .expect("root-3 trap plan lowering");
        assert!(observed_ops > 0);
        assert_eq!(attempt.remaining().0, 0);
        drop(admitted);
        assert_eq!(attempt.finish_closed(), Ok(()));
        assert_eq!(
            req.attempt_storage_snapshot(),
            (0, T2_STORAGE, T2_STORAGE, 56)
        );
        eprintln!("ACCOUNTING-001-t2-disposal exact_work=21872 disposals=56 status=PASS");
    }

    #[test]
    #[ignore = "owner-authorized BED-038 Wave 2B THREAD-001 OS-thread isolation of IDs, TLS PHASE, and active state"]
    fn thread_001_independent_thread_isolation() {
        let oracle = trap_oracle();
        let main_fixture = prepare_fixture();
        let main_issuer = TrapRequest::new(&main_fixture, PROFILE).expect("main trap issuer");
        let main_attempt = main_issuer
            .begin_attempt(32, 0)
            .expect("main active attempt");
        let main_before = main_issuer.entry_observation();
        assert_eq!(PHASE.replace(Some("main-thread-sentinel")), None);

        let worker_ids = std::thread::spawn(move || {
            // Worker thread starts with clean TLS PHASE and prepares its own thread-local owners.
            assert_eq!(PHASE.get(), None);
            let worker_fixture = prepare_fixture();
            let worker_issuer =
                TrapRequest::new(&worker_fixture, PROFILE).expect("worker trap issuer");
            let worker_attempt = worker_issuer
                .begin_attempt(32, 0)
                .expect("worker active attempt");
            let err = run_trap_custody(&worker_issuer, &worker_attempt, &oracle)
                .err()
                .expect("worker work-short rejection");
            let _ = PHASE.replace(None);
            assert_eq!(err, limit_error("N1 attempt work"));
            let w_req = worker_attempt.request_identity();
            let w_att = worker_attempt.identity();
            assert_eq!(worker_attempt.finish_closed(), Err(err));
            (w_req, w_att)
        })
        .join()
        .expect("worker thread join");

        // Main thread TLS sentinel and active TrapRequest/Attempt state are completely untouched.
        assert_eq!(PHASE.replace(None), Some("main-thread-sentinel"));
        assert_eq!(main_issuer.entry_observation(), main_before);
        assert_ne!(main_before.request_id, worker_ids.0);
        assert_ne!(main_before.attempt_id, worker_ids.1);
        assert_ne!(worker_ids.0, worker_ids.1);
        assert_eq!(main_attempt.finish_closed(), Ok(()));
        eprintln!(
            "THREAD-001-runtime main=({},{}) worker={worker_ids:?} tls_isolated=true status=PASS",
            main_before.request_id, main_before.attempt_id
        );
    }

    #[test]
    #[ignore = "owner-authorized BED-038 Wave 2B CONFIG-001 debug/release profile invariant witness"]
    fn config_001_profile_invariants() {
        let oracle = trap_oracle();
        let debug_mode = cfg!(debug_assertions);
        if let Some(expected) = std::env::var_os("BOWFIN_EXPECT_DEBUG_ASSERTIONS") {
            let expected_bool = match expected.to_str() {
                Some("true") => true,
                Some("false") => false,
                other => panic!("unexpected BOWFIN_EXPECT_DEBUG_ASSERTIONS={other:?}"),
            };
            assert_eq!(
                debug_mode, expected_bool,
                "profile debug_assertions mismatch"
            );
        }

        // Verify checked arithmetic and custody rejection behave identically regardless of debug_assertions.
        let fixture = prepare_fixture();
        let issuer = TrapRequest::new(&fixture, PROFILE).expect("config trap issuer");
        let attempt = issuer
            .begin_attempt(669_634, T2_STORAGE)
            .expect("config retained-prefix+1 account");
        assert_eq!(
            attempt.work(usize::MAX),
            Err(limit_error("N1 attempt work"))
        );
        // First failure latched by usize::MAX checked_sub underflow even when overflow-checks=false.
        assert_eq!(attempt.remaining(), (669_633, T2_STORAGE, 1));
        assert_eq!(
            run_trap_custody(&issuer, &attempt, &oracle).err(),
            Some(limit_error("N1 attempt work"))
        );
        assert_eq!(attempt.finish_closed(), Err(limit_error("N1 attempt work")));
        eprintln!("CONFIG-001 debug_assertions={debug_mode} status=PASS");
    }
}

/// BED-038 Stage N1 `trap` T2 Wave 3 (`gregkrsak/bowfin#143`, parent `#117`):
/// positive T2 custody qualification, T2 budget-conservation properties,
/// deterministic structured `BWN1PLAN` representation/custody fuzzing with
/// durable corpus export, 200-cycle soak verification, T2 innermost-first
/// destruction-order verification, and real OS `RLIMIT_AS` host-memory-pressure
/// separation from Bowfin deterministic counted-resource denials.
///
/// Hook-boundary preservation (`W2B-M01`): Wave 3 introduces zero new
/// `TrapProbe` variants and makes zero edits to `trap_plan.rs:1..=2983`.
///
/// Scope hygiene: claims zero credit for still-open Wave 1 negative items
/// (`RESOURCE-003`, `SELECT-002` runtime lowerer, `AUTH-002`, `AUTH-003`,
/// `AUTH-006`, numeric stale-generation `AUTH-005`, `REP-*`, `LEDGER-*`).
#[cfg(test)]
mod wave_three {
    use super::{
        admit_accounted, codec, fs, hex, in_validation_budget, lower_accounted_trap_custody,
        lower_accounted_trap_plan, path_frames, run_controlled_trap_custody, run_trap_custody,
        trap_plan_paths, Attempt, Budget, ExecutionError, Fixture, Profile, Request, StaticFrames,
        Token, TrapControl, TrapCustody, TrapProbe, TrapRequest, ORACLE_DIGEST, ORACLE_LEN, PHASE,
        PROFILE, REACHED_DECODE_ENTERED, REACHED_DECODE_PASSED, REACHED_SOURCE_VALIDATION_ENTERED,
        ROOT, T2_STORAGE, T2_WORK,
    };
    use crate::execution::{
        native::{plan::Backend, sha256},
        ErrorKind, START,
    };
    use std::path::{Path, PathBuf};
    use std::process::Command;

    const MIN_T2_WORK: usize = 698_713;
    const MIN_T2_STORAGE: usize = T2_STORAGE;
    const ISSUED_ERR: &str = "N1 trap request already issued";
    const CORRESPONDENCE_ERR: &str = "N1 trap plan original source correspondence";
    const MALFORMED_ERR: &str = "N1 trap plan malformed or noncanonical";
    const OBJECT_MISMATCH_ERR: &str = "N1 trap custody object mismatch";

    struct SplitMix64 {
        state: u64,
    }

    impl SplitMix64 {
        fn new(seed: u64) -> Self {
            Self {
                state: seed.wrapping_add(0x9e37_79b9_7f4a_7c15),
            }
        }

        fn next_u64(&mut self) -> u64 {
            self.state = self.state.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = self.state;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            z ^ (z >> 31)
        }

        fn range(&mut self, upper_exclusive: usize) -> usize {
            assert!(upper_exclusive > 0);
            (self.next_u64() as usize) % upper_exclusive
        }
    }

    fn limit_error(label: &'static str) -> ExecutionError {
        ExecutionError::new(ErrorKind::ConfiguredLimit(label), START)
    }

    fn host_error(label: &'static str) -> ExecutionError {
        ExecutionError::new(ErrorKind::Host(label), START)
    }

    fn prepare_fixture() -> Fixture {
        Fixture::prepare(Fixture::frozen_bytes()).expect("authenticated frozen fixture")
    }

    fn trap_oracle() -> [u8; ORACLE_LEN] {
        let path = std::env::var_os("BOWFIN_WAVE_THREE_TRAP_ORACLE")
            .or_else(|| std::env::var_os("BOWFIN_WAVE_TWO_B_TRAP_ORACLE"))
            .or_else(|| std::env::var_os("BOWFIN_T2_TRAP_ORACLE"))
            .expect("authenticated root-3 trap oracle path");
        let bytes = fs::read(path).expect("read authenticated trap oracle");
        assert_eq!(bytes.len(), ORACLE_LEN);
        let digest = sha256::digest(&bytes).expect("hash authenticated trap oracle");
        assert_eq!(hex(digest), ORACLE_DIGEST.as_bytes());
        bytes.try_into().expect("ORACLE_LEN array")
    }

    fn verify_profile_flag() -> bool {
        let debug_mode = cfg!(debug_assertions);
        if let Some(expected) = std::env::var_os("BOWFIN_EXPECT_DEBUG_ASSERTIONS") {
            let expected_bool = match expected.to_str() {
                Some("true") => true,
                Some("false") => false,
                other => panic!("unexpected BOWFIN_EXPECT_DEBUG_ASSERTIONS={other:?}"),
            };
            assert_eq!(
                debug_mode, expected_bool,
                "profile debug_assertions mismatch"
            );
        }
        debug_mode
    }

    fn cleanup_tuples(issuer: &TrapRequest<'_>) -> Vec<(usize, usize, usize, bool)> {
        issuer
            .cleanup_events()
            .into_iter()
            .map(|e| (e.reserved, e.allocations, e.bytes, e.destroyed))
            .collect()
    }

    fn expected_full_t2_cleanup_tuples() -> Vec<(usize, usize, usize, bool)> {
        vec![
            (3, 3, 1_572_864, true),
            (1, 1, 1_152, true),
            (27, 27, 1_057_317, true),
            (104, 50, 442_384, true),
            (3, 3, 1_572_864, true),
        ]
    }

    fn assert_failed_trap_lifecycle(
        issuer: &TrapRequest<'_>,
        attempt: Attempt<'_>,
        oracle: &[u8; ORACLE_LEN],
        expected_first: &ExecutionError,
        storage_cap: usize,
    ) {
        let _ = PHASE.replace(None);
        let pre_balances = attempt.remaining();
        let pre_denial = attempt.construction_denial();
        let pre_snapshot = issuer.attempt_storage_snapshot();
        assert_eq!(
            pre_snapshot.0, 0,
            "all initialized scopes must drop to 0 live bytes"
        );
        assert_eq!(pre_snapshot.2, storage_cap);

        // LIFECYCLE-001: post-failure work(0) returns sticky first error with zero balance drift.
        assert_eq!(attempt.work(0).as_ref(), Err(expected_first));
        assert_eq!(attempt.remaining(), pre_balances);

        // LIFECYCLE-002: retry on poisoned Attempt returns sticky first error with zero progress.
        assert_eq!(
            run_trap_custody(issuer, &attempt, oracle).err().as_ref(),
            Some(expected_first)
        );
        assert_eq!(attempt.remaining(), pre_balances);
        assert_eq!(attempt.construction_denial(), pre_denial);
        assert_eq!(issuer.attempt_storage_snapshot(), pre_snapshot);

        // LIFECYCLE-003: active TrapRequest rejects second issuance.
        assert_eq!(
            issuer.begin_attempt(T2_WORK, storage_cap).err(),
            Some(ExecutionError::integrity(ISSUED_ERR))
        );

        let events = issuer.cleanup_events();
        assert!(
            events.iter().all(|e| e.destroyed),
            "non-unwinding failure must establish destruction on every initialized scope"
        );

        // LIFECYCLE-004: finish_closed preserves original sticky first error and consumes terminal escrow.
        assert_eq!(attempt.finish_closed().as_ref(), Err(expected_first));
        let post = issuer.entry_observation();
        assert_eq!(post.phase, "closed");
        assert_eq!(post.generation, 1);
        assert_eq!(post.terminal_through, 1);
        assert_eq!(post.cleanup_reserved, 0);
        assert_eq!(post.storage.0, 0);
        assert_eq!(post.storage.2, storage_cap);
        assert_eq!(post.first.as_ref(), Some(expected_first));
        assert_eq!(
            issuer.begin_attempt(T2_WORK, storage_cap).err(),
            Some(ExecutionError::integrity(ISSUED_ERR))
        );
    }

    #[test]
    #[ignore = "owner-authorized BED-038 Wave 3 POSITIVE-T2-001 custody, accounting, seal, and retirement audit"]
    fn positive_t2_001_exact_custody_accounting_and_retirement_audit() {
        let debug_mode = verify_profile_flag();
        let oracle = trap_oracle();
        let fixture = prepare_fixture();

        // 1. Nominal T2 ceiling (`T2_WORK = 727,185`, `T2_STORAGE = 3,145,728`).
        let _ = PHASE.replace(None);
        let issuer = TrapRequest::new(&fixture, PROFILE).expect("nominal T2 issuer");
        let attempt = issuer
            .begin_attempt(T2_WORK, T2_STORAGE)
            .expect("nominal T2 attempt");
        let receipt = run_trap_custody(&issuer, &attempt, &oracle)
            .expect("nominal T2 must succeed")
            .expect("nominal T2 must consume TrapSeal once");
        let final_phase = PHASE.replace(None);
        assert_eq!(final_phase, Some("t2-oracle-and-finalization"));
        assert_eq!(receipt.bytes, ORACLE_LEN);
        assert_eq!(hex(receipt.digest), ORACLE_DIGEST.as_bytes());
        assert_eq!(attempt.remaining(), (T2_WORK - MIN_T2_WORK, T2_STORAGE, 1));
        assert_eq!(attempt.work_spent(), Some(MIN_T2_WORK));
        assert!(attempt.construction_denial().is_none());
        assert_eq!(
            issuer.attempt_storage_snapshot(),
            (0, T2_STORAGE, T2_STORAGE, 84)
        );
        assert_eq!(cleanup_tuples(&issuer), expected_full_t2_cleanup_tuples());
        assert_eq!(
            issuer.begin_attempt(T2_WORK, T2_STORAGE).err(),
            Some(ExecutionError::integrity(ISSUED_ERR))
        );
        assert_eq!(attempt.finish_closed(), Ok(()));

        let obs = issuer.entry_observation();
        assert_eq!(obs.phase, "closed");
        assert_eq!(obs.generation, 1);
        assert_eq!(obs.terminal_through, 1);
        assert_eq!(obs.work_initial, T2_WORK);
        assert_eq!(obs.work_left, T2_WORK - MIN_T2_WORK);
        assert_eq!(obs.cleanup_reserved, 0);
        assert_eq!(obs.storage, (0, T2_STORAGE, T2_STORAGE, 84));
        assert!(obs.first.is_none());
        assert!(!obs.has_denial);
        let term = obs.first_terminal.expect("first terminal recorded");
        assert_eq!(obs.last_terminal, Some(term.clone()));
        assert_eq!(term.failure, None);
        assert_eq!(term.work_spent, MIN_T2_WORK);
        assert_eq!(term.cleanup_spent, 84);
        assert_eq!(term.storage_peak, T2_STORAGE);
        assert_eq!(
            issuer.begin_attempt(T2_WORK, T2_STORAGE).err(),
            Some(ExecutionError::integrity(ISSUED_ERR))
        );

        // 2. Zero-slack floor (`MIN_T2_WORK = 698,713`, `MIN_T2_STORAGE = 3,145,728`).
        let exact_issuer = TrapRequest::new(&fixture, PROFILE).expect("exact-floor T2 issuer");
        let exact_attempt = exact_issuer
            .begin_attempt(MIN_T2_WORK, MIN_T2_STORAGE)
            .expect("exact-floor T2 attempt");
        let exact_receipt = run_trap_custody(&exact_issuer, &exact_attempt, &oracle)
            .expect("exact-floor T2 must succeed")
            .expect("exact-floor TrapSeal receipt");
        let _ = PHASE.replace(None);
        assert_eq!(exact_receipt.bytes, ORACLE_LEN);
        assert_eq!(hex(exact_receipt.digest), ORACLE_DIGEST.as_bytes());
        assert_eq!(exact_attempt.remaining(), (0, MIN_T2_STORAGE, 1));
        assert_eq!(exact_attempt.work_spent(), Some(MIN_T2_WORK));
        assert_eq!(exact_attempt.finish_closed(), Ok(()));

        // 3. Exact -1 neighbor denials on both axes (`698,712` work and `3,145,727` storage).
        let short_work_issuer = TrapRequest::new(&fixture, PROFILE).expect("short-work issuer");
        let short_work_attempt = short_work_issuer
            .begin_attempt(MIN_T2_WORK - 1, MIN_T2_STORAGE)
            .expect("short-work attempt");
        let work_err = run_trap_custody(&short_work_issuer, &short_work_attempt, &oracle)
            .err()
            .expect("MIN_T2_WORK - 1 must fail");
        assert_eq!(work_err, limit_error("N1 attempt work"));
        assert_failed_trap_lifecycle(
            &short_work_issuer,
            short_work_attempt,
            &oracle,
            &work_err,
            MIN_T2_STORAGE,
        );

        let short_store_issuer = TrapRequest::new(&fixture, PROFILE).expect("short-storage issuer");
        let short_store_attempt = short_store_issuer
            .begin_attempt(MIN_T2_WORK, MIN_T2_STORAGE - 1)
            .expect("short-storage attempt");
        let store_err = run_trap_custody(&short_store_issuer, &short_store_attempt, &oracle)
            .err()
            .expect("MIN_T2_STORAGE - 1 must fail");
        assert_eq!(store_err, limit_error("N1 attempt storage"));
        assert_failed_trap_lifecycle(
            &short_store_issuer,
            short_store_attempt,
            &oracle,
            &store_err,
            MIN_T2_STORAGE - 1,
        );

        eprintln!(
            "POSITIVE-T2-001 debug_assertions={debug_mode} min_work={MIN_T2_WORK} min_storage={MIN_T2_STORAGE} disposals=84 bytes={ORACLE_LEN} sha256={ORACLE_DIGEST} status=PASS"
        );
    }

    #[test]
    #[ignore = "owner-authorized BED-038 Wave 3 PROP-002 deterministic T2 custody work/storage threshold property suite"]
    fn prop_002_t2_custody_budget_conservation() {
        let debug_mode = verify_profile_flag();
        let oracle = trap_oracle();
        let fixture = prepare_fixture();

        let work_anchors: [usize; 16] = [
            0,
            1,
            32,
            33,
            425,
            428,
            21_904,
            21_967,
            92_320,
            472_018,
            575_000,
            669_377,
            698_617,
            MIN_T2_WORK - 1,
            MIN_T2_WORK,
            T2_WORK,
        ];
        let storage_anchors: [usize; 8] = [
            0,
            120,
            1_572_863,
            1_572_864,
            2_015_248,
            3_072_565,
            MIN_T2_STORAGE - 1,
            MIN_T2_STORAGE,
        ];

        let mut pass_count = 0_usize;
        let mut work_fail_count = 0_usize;
        let mut storage_fail_count = 0_usize;
        let mut zero_work_count = 0_usize;

        for seed in 0..64_u64 {
            let mut rng = SplitMix64::new(seed ^ 0x5eed_cafe_1234_5678);
            let work = if seed < 32 {
                let base = work_anchors[(seed as usize) % work_anchors.len()];
                base.saturating_add(rng.range(3)).saturating_sub(1)
            } else if rng.range(4) == 0 {
                MIN_T2_WORK + rng.range(40_000)
            } else {
                rng.range(T2_WORK + 5_000)
            };
            let storage = if seed % 3 != 0 {
                MIN_T2_STORAGE + rng.range(65_536)
            } else {
                storage_anchors[rng.range(storage_anchors.len())]
            };

            let issuer = TrapRequest::new(&fixture, PROFILE).expect("prop_002 trap issuer");
            if work == 0 {
                let err = issuer
                    .begin_attempt(0, storage)
                    .err()
                    .expect("work=0 must reject at issuance");
                assert_eq!(err, limit_error("N1 attempt cleanup"));
                zero_work_count += 1;
                continue;
            }

            let attempt = issuer
                .begin_attempt(work, storage)
                .expect("work>=1 attempt issued");
            let expected_success = work >= MIN_T2_WORK && storage >= MIN_T2_STORAGE;
            let outcome = run_trap_custody(&issuer, &attempt, &oracle);
            let _ = PHASE.replace(None);

            if expected_success {
                let receipt = outcome
                    .expect("above-threshold T2 must succeed")
                    .expect("above-threshold T2 must yield receipt");
                assert_eq!(receipt.bytes, ORACLE_LEN);
                assert_eq!(hex(receipt.digest), ORACLE_DIGEST.as_bytes());
                assert_eq!(attempt.work_spent(), Some(MIN_T2_WORK));
                assert_eq!(attempt.remaining(), (work - MIN_T2_WORK, storage, 1));
                assert_eq!(
                    issuer.attempt_storage_snapshot(),
                    (0, MIN_T2_STORAGE, storage, 84)
                );
                assert_eq!(attempt.finish_closed(), Ok(()));
                pass_count += 1;
            } else {
                let err = outcome.err().expect("below-threshold T2 must fail closed");
                assert!(attempt.construction_denial().is_some());
                match err.kind {
                    ErrorKind::ConfiguredLimit("N1 attempt work") => work_fail_count += 1,
                    ErrorKind::ConfiguredLimit("N1 attempt storage") => storage_fail_count += 1,
                    other => panic!("unexpected T2 budget error on seed {seed}: {other:?}"),
                }
                assert_failed_trap_lifecycle(&issuer, attempt, &oracle, &err, storage);
            }
        }

        assert!(pass_count >= 10);
        assert!(work_fail_count >= 20);
        assert!(storage_fail_count >= 10);
        assert!(zero_work_count >= 1);

        eprintln!(
            "PROP-002 debug_assertions={debug_mode} seeds=64 pass={pass_count} work_denials={work_fail_count} storage_denials={storage_fail_count} zero_work={zero_work_count} status=PASS"
        );
    }

    fn unpack_bwn1plan_frames(wire: &[u8]) -> [Vec<u8>; 9] {
        assert_eq!(&wire[..8], b"BWN1PLAN");
        assert_eq!(u32::from_le_bytes(wire[8..12].try_into().unwrap()), 2);
        assert_eq!(u32::from_le_bytes(wire[12..16].try_into().unwrap()), 3);
        assert_eq!(
            u32::from_le_bytes(wire[16..20].try_into().unwrap()) as usize,
            wire.len()
        );
        assert_eq!(wire[20], 9);
        let mut cursor = 21_usize;
        let frames: Vec<Vec<u8>> = (0..9)
            .map(|idx| {
                assert_eq!(wire[cursor], (idx + 1) as u8);
                let len =
                    u32::from_le_bytes(wire[cursor + 1..cursor + 5].try_into().unwrap()) as usize;
                let payload = wire[cursor + 5..cursor + 5 + len].to_vec();
                cursor += 5 + len;
                payload
            })
            .collect();
        assert_eq!(cursor, wire.len());
        frames.try_into().expect("exact 9 BWN1PLAN frames")
    }

    fn repack_bwn1plan_frames(frames: &[Vec<u8>; 9]) -> Vec<u8> {
        let payload_sum: usize = frames.iter().map(|f| 5 + f.len()).sum();
        let total = 21 + payload_sum;
        let mut out = Vec::with_capacity(total);
        out.extend_from_slice(b"BWN1PLAN");
        out.extend_from_slice(&2_u32.to_le_bytes());
        out.extend_from_slice(&3_u32.to_le_bytes());
        out.extend_from_slice(&(total as u32).to_le_bytes());
        out.push(9_u8);
        for (idx, frame) in frames.iter().enumerate() {
            out.push((idx + 1) as u8);
            out.extend_from_slice(&(frame.len() as u32).to_le_bytes());
            out.extend_from_slice(frame);
        }
        assert_eq!(out.len(), total);
        out
    }

    fn mutate_structured_wire(
        oracle: &[u8; ORACLE_LEN],
        base_frames: &[Vec<u8>; 9],
        op: usize,
        rng: &mut SplitMix64,
    ) -> (&'static str, Vec<u8>) {
        match op % 12 {
            0 => {
                // Header magic / version / root / frame-count corruption.
                let mut w = oracle.to_vec();
                let pos = match rng.range(4) {
                    0 => rng.range(8),
                    1 => 8,
                    2 => 12,
                    _ => 20,
                };
                w[pos] ^= 1 + (rng.range(127) as u8);
                ("header-framing", w)
            }
            1 => {
                // Frame-split drift preserving total_len == 28,920 (shifts boundary between adjacent frames).
                let mut w = oracle.to_vec();
                let first_len = u32::from_le_bytes(w[22..26].try_into().unwrap());
                w[22..26].copy_from_slice(&(first_len + 1).to_le_bytes());
                ("frame-length-drift", w)
            }
            2 => {
                // Aggregate cap overflow (> 65,536 bytes).
                let mut frames = base_frames.clone();
                frames[0].resize(codec::CAP, 0x41);
                ("aggregate-cap-overflow", repack_bwn1plan_frames(&frames))
            }
            3 => {
                // Truncated wire payload with matching header total_len vs truncated raw tail.
                let cut = 22 + rng.range(ORACLE_LEN - 23);
                let mut w = oracle[..cut].to_vec();
                if rng.range(2) == 0 && w.len() >= 21 {
                    let len = w.len() as u32;
                    w[16..20].copy_from_slice(&len.to_le_bytes());
                }
                ("truncated-wire", w)
            }
            4 => {
                // Decode-passing static Frame 1 (`association`) digest byte mutation -> caught by StaticFrames::compare!
                let mut frames = base_frames.clone();
                let idx = rng.range(64);
                frames[0][idx] ^= 1 << (rng.range(8) as u8);
                (
                    "decode-pass-static-association",
                    repack_bwn1plan_frames(&frames),
                )
            }
            5 => {
                // Decode-passing static Frame 2 (`static_types`) range-0 upper-bound perturbation (`1000 -> 999 >= lower=0`).
                let mut frames = base_frames.clone();
                let upper = 999_i64 - (rng.range(500) as i64);
                frames[1][16..24].copy_from_slice(&upper.to_le_bytes());
                ("decode-pass-static-types", repack_bwn1plan_frames(&frames))
            }
            6 => {
                // Static leaf structural violation in Frame 2..6 (invalid tag / span start>=end / relationship bitmask).
                let mut frames = base_frames.clone();
                let target_frame = 1 + rng.range(5);
                let pos = rng.range(frames[target_frame].len());
                frames[target_frame][pos] ^= 0xff;
                ("leaf-schema-corrupt", repack_bwn1plan_frames(&frames))
            }
            7 => {
                // Atom table (Frame 7): append lexicographically-greatest unused ASCII atom `~wave3_unused`.
                let mut frames = base_frames.clone();
                let count = u16::from_le_bytes(frames[6][0..2].try_into().unwrap());
                frames[6][0..2].copy_from_slice(&(count + 1).to_le_bytes());
                let atom = b"~wave3_unused";
                frames[6].push(atom.len() as u8);
                frames[6].extend_from_slice(atom);
                ("unused-atom-injected", repack_bwn1plan_frames(&frames))
            }
            8 => {
                // Atom table (Frame 7): non-printable byte (0x7f or 0x1f) or lexicographic inversion.
                let mut frames = base_frames.clone();
                if frames[6].len() > 6 {
                    frames[6][4] = if rng.range(2) == 0 { 0x7f } else { 0x1f };
                }
                ("atom-charset-or-order", repack_bwn1plan_frames(&frames))
            }
            9 => {
                // Decode-passing dynamic Frame 9 (`maxima`) canonical integer value perturbation -> caught by compare_dynamic!
                let mut frames = base_frames.clone();
                let f9 = &mut frames[8];
                const F9_INT_TAIL_OFFSETS: [usize; 7] = [1, 3, 5, 10, 12, 14, 16];
                let val_pos = f9.len() - F9_INT_TAIL_OFFSETS[rng.range(F9_INT_TAIL_OFFSETS.len())];
                assert_eq!(
                    f9[val_pos - 1],
                    3,
                    "Frame 9 tail slot must follow Token::Int tag"
                );
                // Flip bit 1 (`^ 2`) to toggle value by +/-1 while remaining a valid non-negative 1-byte minimal zigzag varint.
                f9[val_pos] = (f9[val_pos] ^ 2) & 0x7e;
                (
                    "decode-pass-dynamic-maxima",
                    repack_bwn1plan_frames(&frames),
                )
            }
            10 => {
                // Dynamic Frame 8 (`paths`): non-minimal signed varint `[3, 0x80, 0x00]` or invalid TLV tag `7`.
                let mut frames = base_frames.clone();
                let f8 = &mut frames[7];
                let pos = 4 + rng.range(f8.len().saturating_sub(8));
                f8[pos] = if rng.range(2) == 0 { 7 } else { 0x80 };
                if pos + 1 < f8.len() && f8[pos] == 0x80 {
                    f8[pos + 1] = 0x00;
                }
                ("dynamic-tlv-or-varint", repack_bwn1plan_frames(&frames))
            }
            _ => {
                // Arbitrary multi-byte bitflip inside Frames 7..9 with valid outer framing.
                let mut frames = base_frames.clone();
                let idx = 6 + rng.range(3);
                let flips = 1 + rng.range(3);
                for _ in 0..flips {
                    let pos = rng.range(frames[idx].len());
                    frames[idx][pos] ^= 1 << (rng.range(8) as u8);
                }
                (
                    "multi-bit-frame-perturbation",
                    repack_bwn1plan_frames(&frames),
                )
            }
        }
    }

    fn write_corpus_artifacts(
        export_dir: &Path,
        oracle: &[u8; ORACLE_LEN],
        samples: &[(&'static str, u64, &'static str, u32, Vec<u8>)],
    ) {
        fs::create_dir_all(export_dir).expect("create fuzz corpus export directory");
        let seed_path = export_dir.join("seed-000-authentic-root3.bin");
        fs::write(&seed_path, oracle).expect("write authentic seed");

        let mut json_entries = Vec::new();
        json_entries.push(format!(
            "    {{\"id\": \"seed-000-authentic-root3\", \"kind\": \"seed\", \"prng_seed\": 0, \"operator\": \"authentic\", \"reached_mask\": \"0x1fff\", \"bytes\": {}, \"sha256\": \"{}\", \"file\": \"seed-000-authentic-root3.bin\"}}",
            oracle.len(),
            ORACLE_DIGEST
        ));

        for (idx, (operator, seed, tier, reached, data)) in samples.iter().enumerate() {
            let file_name = format!("reproducer-{:03}-{}.bin", idx + 1, operator);
            let mut stream = sha256::Stream::new();
            stream.update(data);
            let digest = hex(stream.finish((data.len() as u64) * 8));
            let digest_str = std::str::from_utf8(&digest).expect("hex ascii");
            fs::write(export_dir.join(&file_name), data).expect("write reproducer binary");
            json_entries.push(format!(
                "    {{\"id\": \"reproducer-{:03}-{}\", \"kind\": \"reproducer\", \"prng_seed\": {}, \"operator\": \"{}\", \"rejection_tier\": \"{}\", \"reached_mask\": \"0x{:x}\", \"bytes\": {}, \"sha256\": \"{}\", \"file\": \"{}\"}}",
                idx + 1,
                operator,
                seed,
                operator,
                tier,
                reached,
                data.len(),
                digest_str,
                file_name
            ));
        }

        let manifest = format!(
            "{{\n  \"schema\": 1,\n  \"suite\": \"BED-038 Stage N1 trap T2 Wave 3 FUZZ-001\",\n  \"generator\": \"SplitMix64 deterministic structured BWN1PLAN v2 fuzzer\",\n  \"wire_cases\": 512,\n  \"encoder_cases\": 128,\n  \"custody_cases\": 64,\n  \"entries\": [\n{}\n  ]\n}}\n",
            json_entries.join(",\n")
        );
        fs::write(export_dir.join("corpus-manifest.json"), manifest)
            .expect("write corpus-manifest.json");
    }

    #[test]
    #[ignore = "owner-authorized BED-038 Wave 3 FUZZ-001 deterministic structured codec and trap-custody fuzzing suite"]
    fn fuzz_001_structured_codec_and_custody() {
        let debug_mode = verify_profile_flag();
        let oracle = trap_oracle();
        let base_frames = unpack_bwn1plan_frames(&oracle);
        assert_eq!(repack_bwn1plan_frames(&base_frames).as_slice(), &oracle[..]);

        let fixture = prepare_fixture();

        // Tier 1: 512 structured wire decode + static/dynamic source-correspondence fuzz cases
        // evaluated against an authentic lowered NativePlanV1 and StaticFrames reference.
        let ref_req = Request::new(prepare_fixture(), ROOT).expect("fuzz reference request");
        let ref_attempt = ref_req
            .begin_attempt(40_000_000, 16_000_000)
            .expect("fuzz reference attempt");
        let ref_admitted = admit_accounted(&ref_attempt).expect("fuzz reference admission");

        let mut tier_aggregate_limit = 0_usize;
        let mut tier_malformed = 0_usize;
        let mut tier_static_correspondence = 0_usize;
        let mut tier_dynamic_correspondence = 0_usize;
        let mut saved_samples: Vec<(&'static str, u64, &'static str, u32, Vec<u8>)> = Vec::new();

        lower_accounted_trap_plan(&ref_admitted, &mut |plan, ledger| {
            in_validation_budget(ref_admitted.attempt(), |ref_budget| {
                let source = StaticFrames::new(&ref_admitted, plan, PROFILE, ref_budget)?;
                let proof = trap_plan_paths::derive(ref_budget, plan, ledger)?;
                let (paths, maxima) = path_frames(plan, &proof, ref_budget)?;

                // Calibration: unmodified oracle decodes and passes both static and dynamic correspondence.
                let cal_decoded = codec::decode(ref_budget, &oracle, codec::CAP)?;
                for tag in 1..=6 {
                    let frame = cal_decoded.frame(tag).expect("static frame");
                    source.compare(tag, frame, ref_budget)?;
                    assert_eq!(frame, base_frames[usize::from(tag - 1)].as_slice());
                }
                cal_decoded.compare_dynamic(ref_budget, paths.as_slice(), maxima.as_slice())?;

                for seed in 0..512_u64 {
                    let mut rng = SplitMix64::new(seed ^ 0xf022_0003_2026_1215);
                    let op = (seed as usize) % 12;
                    let (op_name, candidate) =
                        mutate_structured_wire(&oracle, &base_frames, op, &mut rng);
                    if candidate.as_slice() == &oracle[..] {
                        continue;
                    }

                    // Run each fuzz case in its own isolated fresh Request/Budget so errors never cross-contaminate.
                    let case_req =
                        Request::new(prepare_fixture(), ROOT).expect("fuzz case request");
                    let case_attempt = case_req
                        .begin_attempt(500_000, 4_000_000)
                        .expect("fuzz case attempt");
                    let mut reached = REACHED_DECODE_ENTERED;
                    let mut static_checked = false;

                    let case_res = in_validation_budget(&case_attempt, |case_budget| {
                        let decoded = codec::decode(case_budget, &candidate, codec::CAP)?;
                        reached |= REACHED_DECODE_PASSED | REACHED_SOURCE_VALIDATION_ENTERED;
                        for tag in 1..=6 {
                            let frame = decoded.frame(tag).ok_or_else(|| {
                                ExecutionError::integrity("N1 trap plan static frame")
                            })?;
                            case_budget.work(frame.len() + 1)?;
                            if frame != base_frames[usize::from(tag - 1)].as_slice() {
                                return Err(ExecutionError::integrity(
                                    "N1 trap plan approved source",
                                ));
                            }
                        }
                        static_checked = true;
                        decoded.compare_dynamic(case_budget, paths.as_slice(), maxima.as_slice())
                    });

                    let err = case_res.expect_err("every distinct mutated wire object must reject");
                    let tier_label = match err.kind {
                        ErrorKind::ConfiguredLimit("N1 trap plan aggregate") => {
                            tier_aggregate_limit += 1;
                            "aggregate_limit"
                        }
                        ErrorKind::Integrity(msg) if msg == MALFORMED_ERR => {
                            tier_malformed += 1;
                            "malformed_or_noncanonical"
                        }
                        ErrorKind::Integrity("N1 trap plan approved source") => {
                            assert_ne!(reached & REACHED_DECODE_PASSED, 0);
                            assert!(!static_checked);
                            tier_static_correspondence += 1;
                            "decode_passed_static_correspondence"
                        }
                        ErrorKind::Integrity(msg) if msg == CORRESPONDENCE_ERR => {
                            assert_ne!(reached & REACHED_DECODE_PASSED, 0);
                            assert!(static_checked);
                            tier_dynamic_correspondence += 1;
                            "decode_passed_dynamic_correspondence"
                        }
                        other => panic!(
                            "unexpected wire fuzz error on seed {seed} ({op_name}): {other:?}"
                        ),
                    };

                    if !saved_samples
                        .iter()
                        .any(|(saved_op, _, _, _, _)| *saved_op == op_name)
                    {
                        saved_samples.push((op_name, seed, tier_label, reached, candidate));
                    }

                    let _ = case_attempt.finish_closed();
                    assert_eq!(case_req.attempt_storage_snapshot().0, 0);
                }

                // Tier 2: 128 structured `codec::encode` Token-tree fuzz cases (valid round-trips + malformed Token streams).
                let mut valid_encodes = 0_usize;
                let mut invalid_encodes = 0_usize;
                for seed in 0..128_u64 {
                    let mut rng = SplitMix64::new(seed ^ 0xec0d_e128_55aa_7711);
                    let enc_req =
                        Request::new(prepare_fixture(), ROOT).expect("encode fuzz request");
                    let enc_attempt = enc_req
                        .begin_attempt(600_000, 4_000_000)
                        .expect("encode fuzz attempt");

                    let variant = (seed as usize) % 8;
                    let res = in_validation_budget(&enc_attempt, |enc_budget| {
                        let (bad_paths, bad_maxima, cap, should_pass): (
                            Vec<Token>,
                            Vec<Token>,
                            usize,
                            bool,
                        ) = match variant {
                            0 => (
                                paths.as_slice().to_vec(),
                                maxima.as_slice().to_vec(),
                                codec::CAP,
                                true,
                            ),
                            1 => (
                                vec![
                                    Token::Map(2),
                                    Token::Key("z_key"),
                                    Token::Null,
                                    Token::Key("a_key"),
                                    Token::Null,
                                ],
                                maxima.as_slice().to_vec(),
                                codec::CAP,
                                false,
                            ),
                            2 => (
                                vec![
                                    Token::Map(2),
                                    Token::Key("dup"),
                                    Token::Null,
                                    Token::Key("dup"),
                                    Token::Bool(true),
                                ],
                                maxima.as_slice().to_vec(),
                                codec::CAP,
                                false,
                            ),
                            3 => (
                                vec![Token::List(3), Token::Int(1), Token::Int(2)],
                                maxima.as_slice().to_vec(),
                                codec::CAP,
                                false,
                            ),
                            4 => (
                                vec![Token::Null, Token::Bool(false)],
                                maxima.as_slice().to_vec(),
                                codec::CAP,
                                false,
                            ),
                            5 => {
                                let mut deep = Vec::with_capacity(23);
                                for _ in 0..22 {
                                    deep.push(Token::List(1));
                                }
                                deep.push(Token::Int(rng.next_u64() as i128));
                                (deep, maxima.as_slice().to_vec(), codec::CAP, false)
                            }
                            6 => (
                                vec![Token::Atom("bad\x7fatom")],
                                maxima.as_slice().to_vec(),
                                codec::CAP,
                                false,
                            ),
                            _ => (
                                paths.as_slice().to_vec(),
                                maxima.as_slice().to_vec(),
                                if rng.range(2) == 0 {
                                    20
                                } else {
                                    codec::CAP + 1
                                },
                                false,
                            ),
                        };

                        let encoded = codec::encode(
                            enc_budget,
                            cap,
                            &bad_paths,
                            &bad_maxima,
                            |tag, writer| source.write(tag, writer),
                        )?;
                        assert!(
                            should_pass,
                            "malformed token tree Variant {variant} unexpectedly encoded"
                        );
                        assert_eq!(encoded.bytes(), &oracle[..]);
                        assert_eq!(hex(encoded.digest()), ORACLE_DIGEST.as_bytes());
                        Ok(())
                    });

                    if variant == 0 {
                        assert_eq!(res, Ok(()));
                        assert_eq!(enc_attempt.finish_closed(), Ok(()));
                        valid_encodes += 1;
                    } else {
                        assert!(res.is_err());
                        let _ = enc_attempt.finish_closed();
                        invalid_encodes += 1;
                    }
                    assert_eq!(enc_req.attempt_storage_snapshot().0, 0);
                }
                assert_eq!(valid_encodes, 16);
                assert_eq!(invalid_encodes, 112);
                Ok(())
            })
        })
        .expect("reference fuzz plan lowering");
        drop(ref_admitted);
        assert_eq!(ref_attempt.finish_closed(), Ok(()));

        // Tier 3: 64 full one-shot `TrapCustody` executions over deterministic structured representation/custody faults.
        let mut custody_oracle_rejects = 0_usize;
        let mut custody_decode_rejects = 0_usize;
        let mut custody_correspondence_rejects = 0_usize;
        let mut custody_profile_rejects = 0_usize;

        for seed in 0..64_u64 {
            let mut rng = SplitMix64::new(seed ^ 0xc057_0d11_9988_7766);
            let issuer = TrapRequest::new(&fixture, PROFILE).expect("custody fuzz issuer");
            let attempt = issuer
                .begin_attempt(T2_WORK + 65_536, T2_STORAGE)
                .expect("custody fuzz attempt");

            let mode = (seed as usize) % 16;
            let (probe, wire_opt, digest_opt): (TrapProbe, Option<Vec<u8>>, Option<[u8; 32]>) =
                match mode {
                    0..=11 => {
                        let (_, w) = mutate_structured_wire(&oracle, &base_frames, mode, &mut rng);
                        (TrapProbe::AlternateDecodeWire, Some(w), None)
                    }
                    12 => {
                        let mut wrong_wire = oracle.to_vec();
                        let pos = rng.range(ORACLE_LEN);
                        wrong_wire[pos] ^= 1;
                        (TrapProbe::PostValidationPerturbWire, Some(wrong_wire), None)
                    }
                    13 => {
                        let mut wrong_digest = sha256::digest(&oracle).expect("oracle sha256");
                        wrong_digest[rng.range(32)] ^= 1 << (rng.range(8) as u8);
                        (TrapProbe::AlternateOracleDigest, None, Some(wrong_digest))
                    }
                    14 => (TrapProbe::PostValidationPerturbDigest, None, None),
                    _ => (TrapProbe::WrongStaticProfile, None, None),
                };

            let mut control = TrapControl::new(probe);
            let err = run_controlled_trap_custody(
                &issuer,
                &attempt,
                &oracle,
                &mut control,
                None,
                (wire_opt.as_deref(), digest_opt),
            )
            .err()
            .expect("all 64 adversarial custody fuzz inputs must fail closed");

            match err.kind {
                ErrorKind::ConfiguredLimit("N1 trap plan aggregate") => custody_decode_rejects += 1,
                ErrorKind::Integrity(msg) if msg == MALFORMED_ERR => custody_decode_rejects += 1,
                ErrorKind::Integrity("N1 trap plan approved source") => {
                    if (control.reached & REACHED_DECODE_PASSED) != 0 {
                        custody_correspondence_rejects += 1;
                    } else {
                        custody_profile_rejects += 1;
                    }
                }
                ErrorKind::Integrity(msg) if msg == CORRESPONDENCE_ERR => {
                    assert_ne!(control.reached & REACHED_DECODE_PASSED, 0);
                    custody_correspondence_rejects += 1;
                }
                ErrorKind::Integrity(msg) if msg == OBJECT_MISMATCH_ERR => {
                    custody_oracle_rejects += 1;
                }
                other => panic!("unexpected custody fuzz error on seed {seed}: {other:?}"),
            }

            assert_failed_trap_lifecycle(&issuer, attempt, &oracle, &err, T2_STORAGE);
        }

        assert!(tier_aggregate_limit >= 40);
        assert!(tier_malformed >= 200);
        assert!(tier_static_correspondence >= 80);
        assert!(tier_dynamic_correspondence >= 40);
        assert_eq!(saved_samples.len(), 12);
        assert!(custody_decode_rejects >= 24);
        assert!(custody_correspondence_rejects >= 12);
        assert!(custody_oracle_rejects >= 12);
        assert_eq!(custody_profile_rejects, 4);

        if let Some(export_dir) = std::env::var_os("BOWFIN_WAVE_THREE_EXPORT_CORPUS") {
            write_corpus_artifacts(&PathBuf::from(export_dir), &oracle, &saved_samples);
        }

        eprintln!(
            "FUZZ-001 debug_assertions={debug_mode} wire=512(agg={tier_aggregate_limit},malformed={tier_malformed},static_corr={tier_static_correspondence},dyn_corr={tier_dynamic_correspondence}) encode=128 custody=64(decode={custody_decode_rejects},corr={custody_correspondence_rejects},oracle={custody_oracle_rejects},profile={custody_profile_rejects}) samples={} status=PASS",
            saved_samples.len()
        );
    }

    fn current_vm_kib(field: &str) -> usize {
        let status = fs::read_to_string("/proc/self/status").expect("read /proc/self/status");
        for line in status.lines() {
            if let Some(rest) = line.strip_prefix(field) {
                return rest
                    .split_whitespace()
                    .next()
                    .expect("kib value")
                    .parse::<usize>()
                    .expect("parse kib");
            }
        }
        panic!("{field} missing in /proc/self/status");
    }

    #[test]
    #[ignore = "owner-authorized BED-038 Wave 3 SOAK-001 200-cycle construction, rejection, cleanup, and multi-generation stability suite"]
    fn soak_001_repeated_custody_and_rejection_cycles() {
        let debug_mode = verify_profile_flag();
        let oracle = trap_oracle();
        let fixture = prepare_fixture();
        let base_frames = unpack_bwn1plan_frames(&oracle);

        let multi_req = Request::new(prepare_fixture(), ROOT).expect("multi-gen soak request");
        let mut multi_gen_count = 0_u64;
        let mut positive_count = 0_usize;
        let mut negative_count = 0_usize;
        let mut prev_attempt_id = 0_u64;
        let mut rss_warmup_kib = 0_usize;
        let mut rss_mid_kib = 0_usize;

        let partial_ceilings: [usize; 8] =
            [32, 428, 21_967, 92_320, 472_018, 575_000, 669_632, 698_712];

        for iter in 0..200_usize {
            let _ = PHASE.replace(None);
            match iter % 10 {
                0..=2 => {
                    // Positive T2 custody completion (60 cycles total).
                    let issuer = TrapRequest::new(&fixture, PROFILE).expect("soak positive issuer");
                    let attempt = issuer
                        .begin_attempt(T2_WORK, T2_STORAGE)
                        .expect("soak positive attempt");
                    let id = attempt.identity();
                    assert!(id > prev_attempt_id);
                    prev_attempt_id = id;
                    let receipt = run_trap_custody(&issuer, &attempt, &oracle)
                        .expect("soak positive T2")
                        .expect("soak positive receipt");
                    let _ = PHASE.replace(None);
                    assert_eq!(receipt.bytes, ORACLE_LEN);
                    assert_eq!(hex(receipt.digest), ORACLE_DIGEST.as_bytes());
                    assert_eq!(attempt.work_spent(), Some(MIN_T2_WORK));
                    assert_eq!(
                        issuer.attempt_storage_snapshot(),
                        (0, MIN_T2_STORAGE, T2_STORAGE, 84)
                    );
                    assert_eq!(attempt.finish_closed(), Ok(()));
                    assert_eq!(issuer.entry_observation().cleanup_reserved, 0);
                    positive_count += 1;
                }
                3..=6 => {
                    // Negative T2 rejection + cleanup (80 cycles total across partial work, storage cap, wire, and oracle).
                    let sub = (iter / 10) % 4;
                    let issuer = TrapRequest::new(&fixture, PROFILE).expect("soak negative issuer");
                    let (work, storage) = match sub {
                        0 => (
                            partial_ceilings[(iter / 5) % partial_ceilings.len()],
                            T2_STORAGE,
                        ),
                        1 => (T2_WORK, 1_572_863),
                        _ => (T2_WORK, T2_STORAGE),
                    };
                    let attempt = issuer
                        .begin_attempt(work, storage)
                        .expect("soak negative attempt");
                    let id = attempt.identity();
                    assert!(id > prev_attempt_id);
                    prev_attempt_id = id;

                    let err = match sub {
                        0 | 1 => run_trap_custody(&issuer, &attempt, &oracle)
                            .err()
                            .expect("soak budget denial"),
                        2 => {
                            let mut rng = SplitMix64::new(iter as u64);
                            let (_, bad_wire) =
                                mutate_structured_wire(&oracle, &base_frames, 9, &mut rng);
                            let mut ctrl = TrapControl::new(TrapProbe::AlternateDecodeWire);
                            run_controlled_trap_custody(
                                &issuer,
                                &attempt,
                                &oracle,
                                &mut ctrl,
                                None,
                                (Some(bad_wire.as_slice()), None),
                            )
                            .err()
                            .expect("soak correspondence denial")
                        }
                        _ => {
                            let mut ctrl = TrapControl::new(TrapProbe::PostValidationPerturbDigest);
                            run_controlled_trap_custody(
                                &issuer,
                                &attempt,
                                &oracle,
                                &mut ctrl,
                                None,
                                (None, None),
                            )
                            .err()
                            .expect("soak oracle denial")
                        }
                    };
                    assert_failed_trap_lifecycle(&issuer, attempt, &oracle, &err, storage);
                    negative_count += 1;
                }
                _ => {
                    // Reused multi-generation `Request(FunctionId(3))` lowering + clean retirement (60 generations).
                    multi_gen_count += 1;
                    let attempt = multi_req
                        .begin_attempt(21_872, T2_STORAGE)
                        .expect("multi-gen attempt");
                    let id = attempt.identity();
                    assert!(id > prev_attempt_id);
                    prev_attempt_id = id;
                    let admitted = admit_accounted(&attempt).expect("multi-gen admission");
                    let mut saw_plan = false;
                    lower_accounted_trap_plan(&admitted, &mut |plan, _ledger| {
                        assert_eq!(plan.root, ROOT);
                        saw_plan = true;
                        Ok(())
                    })
                    .expect("multi-gen lowering");
                    drop(admitted);
                    assert!(saw_plan);
                    assert_eq!(attempt.remaining(), (0, T2_STORAGE, 1));
                    assert_eq!(
                        multi_req.attempt_storage_snapshot(),
                        (0, T2_STORAGE, T2_STORAGE, 56)
                    );
                    assert_eq!(attempt.finish_closed(), Ok(()));
                }
            }

            if iter == 9 {
                rss_warmup_kib = current_vm_kib("VmRSS:");
            } else if iter == 99 {
                rss_mid_kib = current_vm_kib("VmRSS:");
            }
        }

        let rss_end_kib = current_vm_kib("VmRSS:");
        let rss_drift_kib = rss_end_kib.saturating_sub(rss_warmup_kib);
        assert_eq!(positive_count, 60);
        assert_eq!(negative_count, 80);
        assert_eq!(multi_gen_count, 60);
        assert!(
            rss_drift_kib <= 16_384,
            "unexpected steady-state RSS growth across 200 soak cycles: warmup={rss_warmup_kib}KiB mid={rss_mid_kib}KiB end={rss_end_kib}KiB"
        );

        eprintln!(
            "SOAK-001 debug_assertions={debug_mode} cycles=200 positive={positive_count} negative={negative_count} multi_gen={multi_gen_count} rss_kib=({rss_warmup_kib},{rss_mid_kib},{rss_end_kib}) drift_kib={rss_drift_kib} status=PASS"
        );
    }

    #[test]
    #[ignore = "owner-authorized BED-038 Wave 3 DESTROY-ORDER-002 T2 5-scope innermost-first retirement and seal field-order audit"]
    fn destroy_order_002_t2_innermost_first_and_retirement() {
        let debug_mode = verify_profile_flag();
        let oracle = trap_oracle();
        let fixture = prepare_fixture();

        // 1. Positive route: verify exact 5-scope innermost-first retirement order across TrapSeal consumption.
        let pos_issuer =
            TrapRequest::new(&fixture, PROFILE).expect("destroy_order positive issuer");
        let pos_attempt = pos_issuer
            .begin_attempt(MIN_T2_WORK, MIN_T2_STORAGE)
            .expect("destroy_order positive attempt");
        let receipt = run_trap_custody(&pos_issuer, &pos_attempt, &oracle)
            .expect("positive custody")
            .expect("TrapSeal receipt");
        let _ = PHASE.replace(None);
        assert_eq!(receipt.bytes, ORACLE_LEN);
        let pos_events = cleanup_tuples(&pos_issuer);
        assert_eq!(pos_events, expected_full_t2_cleanup_tuples());
        // Scope[2] (validation budget owning `Encoded` inside `TrapSeal`) retired strictly before Scope[3] (`NativePlanV1` + `TrapCutLedger`),
        // which retired strictly before Scope[4] (`AdmittedAttempt` `Contract`).
        assert_eq!(pos_events[2].2, 1_057_317);
        assert_eq!(pos_events[3].2, 442_384);
        assert_eq!(pos_events[4].2, 1_572_864);
        assert_eq!(pos_attempt.finish_closed(), Ok(()));

        // 2. Pre-seal failure at oracle mismatch (`TOCTOU-001` wire boundary): identical 5-scope LIFO order with 0 seals.
        let neg_issuer =
            TrapRequest::new(&fixture, PROFILE).expect("destroy_order negative issuer");
        let neg_attempt = neg_issuer
            .begin_attempt(MIN_T2_WORK, MIN_T2_STORAGE)
            .expect("destroy_order negative attempt");
        let mut ctrl = TrapControl::new(TrapProbe::PostValidationPerturbDigest);
        let err = run_controlled_trap_custody(
            &neg_issuer,
            &neg_attempt,
            &oracle,
            &mut ctrl,
            None,
            (None, None),
        )
        .err()
        .expect("perturbed digest must fail before TrapSeal");
        assert_eq!(err, ExecutionError::integrity(OBJECT_MISMATCH_ERR));
        assert_eq!(
            cleanup_tuples(&neg_issuer),
            expected_full_t2_cleanup_tuples()
        );
        assert_failed_trap_lifecycle(&neg_issuer, neg_attempt, &oracle, &err, MIN_T2_STORAGE);

        // 3. Wrong-backend profile check confirms `Backend::DirectLlvm` stays rejected before budget allocations.
        let bad_profile = Profile {
            backend: Backend::DirectLlvm,
            ..PROFILE
        };
        assert_eq!(
            TrapRequest::new(&fixture, bad_profile).err(),
            Some(ExecutionError::integrity(
                "N1 trap custody selected profile"
            ))
        );

        eprintln!(
            "DESTROY-ORDER-002 debug_assertions={debug_mode} positive_scopes=5 negative_scopes=5 order=[extract,static,validation_budget,plan_lowering,contract_custody] status=PASS"
        );
    }

    struct SoftAddressSpaceLimit {
        pid: String,
    }

    impl SoftAddressSpaceLimit {
        fn warmup() {
            let pid = std::process::id().to_string();
            let status = Command::new("prlimit")
                .args(["--pid", &pid, "--as=unlimited:unlimited"])
                .status()
                .expect("invoke prlimit warmup");
            assert!(status.success(), "prlimit warmup must succeed");
        }

        fn apply(soft_bytes: usize) -> Self {
            let pid = std::process::id().to_string();
            let spec = format!("--as={soft_bytes}:unlimited");
            let status = Command::new("prlimit")
                .args(["--pid", &pid, &spec])
                .status()
                .expect("invoke prlimit to lower soft RLIMIT_AS");
            assert!(status.success(), "prlimit lower soft RLIMIT_AS failed");
            Self { pid }
        }
    }

    impl Drop for SoftAddressSpaceLimit {
        fn drop(&mut self) {
            let status = Command::new("prlimit")
                .args(["--pid", &self.pid, "--as=unlimited:unlimited"])
                .status()
                .expect("invoke prlimit to restore soft RLIMIT_AS");
            assert!(status.success(), "prlimit restore soft RLIMIT_AS failed");
        }
    }

    #[test]
    #[ignore = "owner-authorized BED-038 Wave 3 HOST-PRESSURE-001 Linux RLIMIT_AS ENOMEM vs Bowfin ConfiguredLimit separation"]
    fn host_pressure_001_os_rlimit_vs_counted_denial() {
        let debug_mode = verify_profile_flag();
        // Spawn a dedicated child invocation with `MALLOC_ARENA_MAX=1` and `MALLOC_MMAP_THRESHOLD_=131072`
        // so glibc does not pre-map a 64 MiB secondary worker-thread arena and every >=128 KiB reservation
        // directly invokes the Linux kernel `mmap` syscall under soft `RLIMIT_AS`.
        if std::env::var_os("BOWFIN_HOST_PRESSURE_CHILD").is_none() {
            let exe = std::env::current_exe().expect("current test binary path");
            let out = Command::new(exe)
                .args([
                    "execution::native::trap_plan::wave_three::host_pressure_001_os_rlimit_vs_counted_denial",
                    "--exact",
                    "--ignored",
                    "--nocapture",
                    "--test-threads=1",
                ])
                .env("BOWFIN_HOST_PRESSURE_CHILD", "1")
                .env("MALLOC_ARENA_MAX", "1")
                .env("MALLOC_MMAP_THRESHOLD_", "131072")
                .env("MALLOC_TRIM_THRESHOLD_", "0")
                .env_remove("LD_PRELOAD")
                .output()
                .expect("spawn isolated HOST-PRESSURE-001 child process");
            let child_stderr = String::from_utf8_lossy(&out.stderr);
            let child_stdout = String::from_utf8_lossy(&out.stdout);
            eprint!("{child_stderr}");
            assert!(
                out.status.success() && child_stderr.contains("HOST-PRESSURE-001"),
                "HOST-PRESSURE-001 child failed (status={:?}):\nstdout:\n{child_stdout}\nstderr:\n{child_stderr}",
                out.status
            );
            return;
        }
        assert!(
            std::env::var_os("LD_PRELOAD").is_none(),
            "HOST-PRESSURE-001 child uses kernel RLIMIT_AS without LD_PRELOAD shadow memory"
        );
        let oracle = trap_oracle();
        let fixture = prepare_fixture();
        SoftAddressSpaceLimit::warmup();

        // Pair 1: `Attempt::reserve_vec` — OS kernel ENOMEM (`ErrorKind::Host`) vs Bowfin cap (`ConfiguredLimit`).
        const VEC_BYTES: usize = 8 * 1024 * 1024;
        {
            let host_issuer = TrapRequest::new(&fixture, PROFILE).expect("pair1 host issuer");
            let host_attempt = host_issuer
                .begin_attempt(64, 32 * 1024 * 1024)
                .expect("pair1 generous Bowfin storage");
            let vm_bytes = current_vm_kib("VmSize:") * 1024;
            // SAFETY: `vec_buf` remains empty on null alloc and drops inside closure before scope reconciliation.
            let res = unsafe {
                host_attempt.with_temporary_scope(|scope| {
                    scope.reserve_allocation(1)?;
                    let mut vec_buf = Vec::<u8>::new();
                    let _guard = SoftAddressSpaceLimit::apply(vm_bytes + 2 * 1024 * 1024);
                    host_attempt.reserve_vec(&mut vec_buf, VEC_BYTES, scope)
                })
            };
            let expected = host_error("N1 vector allocation");
            assert_eq!(res, Err(expected.clone()));
            assert!(
                host_attempt.construction_denial().is_none(),
                "OS allocator failure must not populate Bowfin ConstructionDenial"
            );
            assert_eq!(
                host_issuer.attempt_storage_snapshot(),
                (0, 0, 32 * 1024 * 1024, 0),
                "cancel_unallocated_reservation must restore storage_left with peak=0"
            );
            assert_eq!(host_attempt.work_spent(), Some(3)); // 1 terminal escrow + 1 reserve + 1 alloc work
            assert_eq!(host_attempt.finish_closed(), Err(expected));
        }
        {
            let cap_issuer = TrapRequest::new(&fixture, PROFILE).expect("pair1 cap issuer");
            let cap_attempt = cap_issuer
                .begin_attempt(64, VEC_BYTES - 1)
                .expect("pair1 tight Bowfin storage");
            // SAFETY: denied allocation leaves `vec_buf` empty inside closure.
            let res = unsafe {
                cap_attempt.with_temporary_scope(|scope| {
                    scope.reserve_allocation(1)?;
                    let mut vec_buf = Vec::<u8>::new();
                    cap_attempt.reserve_vec(&mut vec_buf, VEC_BYTES, scope)
                })
            };
            let expected = limit_error("N1 attempt storage");
            assert_eq!(res, Err(expected.clone()));
            let denial = cap_attempt
                .construction_denial()
                .expect("Bowfin storage limit must populate ConstructionDenial");
            assert_eq!(denial.resource, "storage");
            assert_eq!(denial.requested, VEC_BYTES);
            assert_eq!(denial.available, VEC_BYTES - 1);
            assert_eq!(cap_attempt.finish_closed(), Err(expected));
        }

        // Pair 2: `Attempt::try_box` — OS kernel ENOMEM (`ErrorKind::Host("N1 box allocation")`) vs Bowfin cap.
        const BOX_BYTES: usize = 2 * 1024 * 1024;
        std::thread::Builder::new()
            .name("wave3-box-pressure".to_string())
            .stack_size(16 * 1024 * 1024)
            .spawn(|| {
                let thread_fixture = prepare_fixture();
                let host_issuer =
                    TrapRequest::new(&thread_fixture, PROFILE).expect("pair2 host issuer");
                let host_attempt = host_issuer
                    .begin_attempt(64, 16 * 1024 * 1024)
                    .expect("pair2 generous Bowfin storage");
                let vm_bytes = current_vm_kib("VmSize:") * 1024;
                // SAFETY: failed `try_box` owns no heap allocation; scope reconciles cleanly.
                let res = unsafe {
                    host_attempt.with_temporary_scope(|scope| {
                        scope.reserve_allocation(1)?;
                        let _guard = SoftAddressSpaceLimit::apply(vm_bytes + 512 * 1024);
                        let _boxed = host_attempt.try_box([0_u8; BOX_BYTES], scope)?;
                        Ok(())
                    })
                };
                let expected = host_error("N1 box allocation");
                assert_eq!(res, Err(expected.clone()));
                assert!(host_attempt.construction_denial().is_none());
                assert_eq!(
                    host_issuer.attempt_storage_snapshot(),
                    (0, 0, 16 * 1024 * 1024, 0)
                );
                assert_eq!(host_attempt.work_spent(), Some(3));
                assert_eq!(host_attempt.finish_closed(), Err(expected));

                let cap_issuer =
                    TrapRequest::new(&thread_fixture, PROFILE).expect("pair2 cap issuer");
                let cap_attempt = cap_issuer
                    .begin_attempt(64, BOX_BYTES - 1)
                    .expect("pair2 tight Bowfin storage");
                // SAFETY: denied `try_box` owns no heap allocation.
                let cap_res = unsafe {
                    cap_attempt.with_temporary_scope(|scope| {
                        scope.reserve_allocation(1)?;
                        let _boxed = cap_attempt.try_box([0_u8; BOX_BYTES], scope)?;
                        Ok(())
                    })
                };
                let cap_expected = limit_error("N1 attempt storage");
                assert_eq!(cap_res, Err(cap_expected.clone()));
                assert_eq!(
                    cap_attempt.construction_denial().unwrap().resource,
                    "storage"
                );
                assert_eq!(cap_attempt.finish_closed(), Err(cap_expected));
            })
            .expect("spawn 16MiB-stack box pressure thread")
            .join()
            .expect("box pressure thread must pass");

        // Pair 3A: Full `run_trap_custody` under early OS kernel ENOMEM (inside `admit_accounted`'s 1 MiB Contract vector).
        {
            let early_issuer = TrapRequest::new(&fixture, PROFILE).expect("pair3a early issuer");
            let early_attempt = early_issuer
                .begin_attempt(T2_WORK, T2_STORAGE)
                .expect("pair3a full T2 budgets");
            let vm_bytes = current_vm_kib("VmSize:") * 1024;
            let err = {
                let _guard = SoftAddressSpaceLimit::apply(vm_bytes + 512 * 1024);
                run_trap_custody(&early_issuer, &early_attempt, &oracle)
                    .err()
                    .expect("tight RLIMIT_AS must fail T2 with Host error")
            };
            let _ = PHASE.replace(None);
            assert_eq!(err, host_error("N1 vector allocation"));
            assert!(early_attempt.construction_denial().is_none());
            assert_failed_trap_lifecycle(&early_issuer, early_attempt, &oracle, &err, T2_STORAGE);
        }

        // Pair 3B: Mid-route T2 custody kernel ENOMEM after `AdmittedAttempt` (`1,572,864` B) is already live!
        {
            let mid_issuer = TrapRequest::new(&fixture, PROFILE).expect("pair3b mid issuer");
            let mid_attempt = mid_issuer
                .begin_attempt(T2_WORK, T2_STORAGE)
                .expect("pair3b full T2 budgets");
            mid_attempt.work(32).expect("issuer work");
            mid_issuer
                .require_attempt(&mid_attempt)
                .expect("issuer check");
            let admitted = admit_accounted(&mid_attempt).expect("admit Contract before RLIMIT_AS");
            assert_eq!(mid_issuer.attempt_storage_snapshot().0, 1_572_864);

            let vm_after_admit = current_vm_kib("VmSize:") * 1024;
            let err = {
                let mut custody = TrapCustody {
                    issuer: &mid_issuer,
                    original: &admitted,
                    original_contract: admitted.contract(),
                    oracle: &oracle,
                    observed: None,
                    control: None,
                    test_wire: None,
                    test_digest: None,
                };
                let _guard = SoftAddressSpaceLimit::apply(vm_after_admit + 768 * 1024);
                let res = lower_accounted_trap_custody(&admitted, &mut custody)
                    .map_err(|e| mid_attempt.fail(e));
                assert!(
                    custody.observed.is_none(),
                    "no receipt may be observed on Host ENOMEM"
                );
                res.expect_err("mid-route RLIMIT_AS must fail with Host error")
            };
            drop(admitted);
            let _ = PHASE.replace(None);

            assert_eq!(err, host_error("N1 vector allocation"));
            assert!(mid_attempt.construction_denial().is_none());
            let events = cleanup_tuples(&mid_issuer);
            assert!(
                events.len() >= 3,
                "expected extraction, mid-route scope(s), and AdmittedAttempt cleanup events; got {events:?}"
            );
            assert!(events.iter().all(|e| e.3));
            assert_eq!(events.last().unwrap().2, 1_572_864);
            assert_failed_trap_lifecycle(&mid_issuer, mid_attempt, &oracle, &err, T2_STORAGE);
        }

        // Pair 3C: Contrast against Bowfin deterministic counted storage denial (`MIN_T2_STORAGE - 1`) under unlimited OS memory.
        {
            let lim_issuer = TrapRequest::new(&fixture, PROFILE).expect("pair3c limit issuer");
            let lim_attempt = lim_issuer
                .begin_attempt(T2_WORK, MIN_T2_STORAGE - 1)
                .expect("pair3c tight Bowfin storage");
            let err = run_trap_custody(&lim_issuer, &lim_attempt, &oracle)
                .err()
                .expect("MIN_T2_STORAGE - 1 must fail with ConfiguredLimit");
            assert_eq!(err, limit_error("N1 attempt storage"));
            assert_eq!(
                lim_attempt.construction_denial().unwrap().resource,
                "storage"
            );
            assert_failed_trap_lifecycle(
                &lim_issuer,
                lim_attempt,
                &oracle,
                &err,
                MIN_T2_STORAGE - 1,
            );
        }

        let _ = Budget::work;
        eprintln!(
            "HOST-PRESSURE-001 debug_assertions={debug_mode} pairs=reserve_vec,try_box,t2_early_and_mid_enomem_vs_counted_limit status=PASS"
        );
    }
}
