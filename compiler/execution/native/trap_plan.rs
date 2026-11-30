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
) -> Result<codec::Encoded<'budget>, ExecutionError> {
    let attempt = admitted.attempt();
    phase("authority-and-static-source", attempt);
    let latch = |error| attempt.fail(error);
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
    phase("bounded-structural-decode", attempt);
    let decoded = codec::decode(budget, encoded.bytes(), codec::CAP).map_err(latch)?;
    phase("independent-source-validation", attempt);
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
        let encoded = validate_trap_object(admitted, plan, ledger, budget, PROFILE)?;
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
}

impl<'fixture, 'attempt> TrapCustody<'_, 'fixture, 'attempt> {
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

        in_validation_budget(attempt, |budget| {
            let encoded =
                validate_trap_object(admitted, &plan, ledger, budget, self.issuer.profile())?;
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
            phase("t2-oracle-and-finalization", attempt);
            budget.work(ORACLE_LEN + 64)?;
            if encoded.bytes() != self.oracle || hex(encoded.digest()) != ORACLE_DIGEST.as_bytes() {
                return Err(
                    attempt.fail(ExecutionError::integrity("N1 trap custody object mismatch"))
                );
            }
            budget.preflight_trap_retirement(admitted.custody_cleanup(), lowering)?;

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
            site_line: 261,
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
            site_line: 272,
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
