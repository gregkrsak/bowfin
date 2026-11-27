#[test]
#[ignore = "bounded BED-038 Checkpoint A investigation"]
fn compute_joined_checkpoint_a() {
    use super::{
        admit::admit_accounted,
        compute_candidate_binding::EncodingProbe,
        compute_joined_evidence::Control,
        fixture::{Attempt, Fixture, Request},
        joined_characterization as characterization,
        sha256,
    };

    const FIXTURE_SHA256: &str = "1c9a863981ec28467de4f1850ba797a6ad19652fb6613897d94ceae402d4fe42";
    const WORK_CAP: usize = 9_000_000;
    const STORAGE_CAP: usize = 20_000_000;

    #[derive(Default)]
    struct Observed {
        callbacks: usize,
        joined: bool,
        encoding_published: bool,
    }

    let digest =
        |bytes: &[u8]| -> String { bytes.iter().map(|byte| format!("{byte:02x}")).collect() };
    let fixture = Fixture::frozen_bytes();
    assert_eq!(fixture.len(), 947);
    assert_eq!(digest(&sha256::digest(fixture).unwrap()), FIXTURE_SHA256);
    let request = Request::new(Fixture::prepare(fixture).unwrap(), FunctionId(2)).unwrap();
    eprintln!(
        "JCA_BOUND fixture={FIXTURE_SHA256} bytes=947 root=2 events=12819 cuts=4258 occurrences=1675 activations=66 links=64 first=1 reused=63 qualified_suffixes=6"
    );

    let trial = std::env::var("BOWFIN_JCA_TRIAL").unwrap_or_else(|_| "characterize".into());
    let cap = |name: &str| -> usize { std::env::var(name).unwrap().parse().unwrap() };
    let (work, storage, control, expected) = match trial.as_str() {
        "characterize" => (WORK_CAP, STORAGE_CAP, Control::None, None),
        "exact" => (
            cap("BOWFIN_JCA_WORK"),
            cap("BOWFIN_JCA_STORAGE"),
            Control::None,
            None,
        ),
        "work-short" | "late-work" => (
            cap("BOWFIN_JCA_WORK"),
            cap("BOWFIN_JCA_STORAGE"),
            Control::None,
            Some("N1 attempt work"),
        ),
        "storage-short" => (
            cap("BOWFIN_JCA_WORK"),
            cap("BOWFIN_JCA_STORAGE"),
            Control::None,
            Some("N1 attempt storage"),
        ),
        "late-allocation" => (
            cap("BOWFIN_JCA_WORK"),
            cap("BOWFIN_JCA_STORAGE"),
            Control::DenyReplayAllocation,
            Some("N1 attempt storage"),
        ),
        _ => panic!("unknown Checkpoint A trial {trial}"),
    };
    assert!((1..=WORK_CAP).contains(&work));
    assert!((1..=STORAGE_CAP).contains(&storage));

    let run = |attempt: &Attempt<'_>, seen: &mut Observed| {
        characterization::phase("admission", attempt);
        let admitted = admit_accounted(attempt)?;
        characterization::phase("lowering", attempt);
        lower_accounted_with_compute_facts(
            &admitted,
            ComputeEnd::RootReturn,
            Some(ComputeFactsEnd::Joined),
            |view| {
                seen.callbacks += 1;
                match view {
                    CandidateFault::ComputeSeedAssembly(ComputeSeedAssembly::Complete) => {
                        characterization::phase("seed/complete", attempt);
                    }
                    CandidateFault::ComputeLoopAssembly(ComputeLoopAssembly::Complete) => {
                        characterization::phase("loop/complete", attempt);
                    }
                    CandidateFault::ComputeAssignmentAssembly(
                        ComputeAssignmentAssembly::Complete,
                    ) => {
                        characterization::phase("assignment/complete", attempt);
                    }
                    CandidateFault::ComputeStepAssembly(ComputeStepAssembly::Complete) => {
                        characterization::phase("step/complete", attempt);
                    }
                    CandidateFault::ComputeExitAssembly(ComputeExitAssembly::Complete) => {
                        characterization::phase("exit/complete", attempt);
                    }
                    CandidateFault::ComputeCallerAssembly(ComputeCallerAssembly::Complete) => {
                        characterization::phase("caller/complete", attempt);
                    }
                    CandidateFault::ComputeScheduleAssembly(ComputeScheduleAssembly::Complete) => {
                        characterization::phase("schedule/complete", attempt);
                    }
                    CandidateFault::ComputeEncoding(EncodingProbe::Stage(stage)) => {
                        characterization::phase(&format!("encode/{stage:?}"), attempt);
                    }
                    CandidateFault::ComputeJoinControl(next) => *next = control,
                    CandidateFault::ComputeJoinChecked(bindings) => {
                        characterization::phase("join/checked", attempt);
                        eprintln!(
                            "JCA_JOIN timeline={} candidate={}",
                            digest(&bindings.timeline),
                            digest(&bindings.candidate),
                        );
                        seen.joined = true;
                    }
                    CandidateFault::ComputeEncoding(EncodingProbe::Published(encoded)) => {
                        assert!(seen.joined);
                        for (index, (bytes, hash)) in
                            encoded.sections.iter().zip(encoded.digests).enumerate()
                        {
                            eprintln!(
                                "JCA_SECTION {index} bytes={} sha256={}",
                                bytes.len(),
                                digest(hash)
                            );
                        }
                        eprintln!(
                            "JCA_RECORD bytes={} sha256={}",
                            encoded.record.len(),
                            digest(&encoded.digest),
                        );
                        seen.encoding_published = true;
                    }
                    _ => (),
                }
            },
        )
    };

    let attempt = request.begin_attempt(work, storage).unwrap();
    let mut seen = Observed::default();
    let result = characterization::observe(trial == "characterize", || {
        let result = run(&attempt, &mut seen);
        characterization::phase("construction/returned", &attempt);
        result
    });
    let balances = attempt.remaining();
    let denial = attempt.construction_denial();
    let storage_state = request.attempt_storage_snapshot();
    let (live, peak, available, disposals) = storage_state;
    let work_used = work - balances.0;
    eprintln!(
        "JCA_RESULT {trial} caps={work}/{storage} used={work_used} peak={peak} disposals={disposals} live={live} available={available} balances={balances:?} joined={} published={} result={result:?} denial={denial:?}",
        seen.joined,
        seen.encoding_published,
    );
    assert_eq!((live, available, balances.2), (0, storage, 1));
    match result {
        Ok(()) => {
            assert!(expected.is_none() && denial.is_none());
            assert!(seen.joined && seen.encoding_published);
            if trial == "exact" {
                assert_eq!((work_used, peak), (work, storage));
            }
            attempt.finish_closed().unwrap();
        }
        Err(first) => {
            assert!(!seen.joined && !seen.encoding_published);
            let kind = if trial == "characterize" {
                match first.kind {
                    crate::execution::ErrorKind::ConfiguredLimit(kind) => kind,
                    _ => panic!("unexpected initial characterization error {first:?}"),
                }
            } else {
                expected.expect("expected a successful diagnostic")
            };
            assert!(matches!(kind, "N1 attempt work" | "N1 attempt storage"));
            assert_eq!(
                first.kind,
                crate::execution::ErrorKind::ConfiguredLimit(kind)
            );
            let debit = denial.unwrap();
            assert!(debit.requested > debit.available);
            let mut retry = Observed::default();
            assert_eq!(run(&attempt, &mut retry), Err(first.clone()));
            assert_eq!(retry.callbacks, 0);
            assert_eq!(attempt.remaining(), balances);
            assert_eq!(attempt.construction_denial(), denial);
            assert_eq!(request.attempt_storage_snapshot(), storage_state);
            assert_eq!(attempt.finish_closed(), Err(first));
        }
    }
    let (after_live, after_peak, after_available, _) = request.attempt_storage_snapshot();
    assert_eq!(
        (after_live, after_peak, after_available),
        (0, peak, storage)
    );
    eprintln!("JCA_CLOSED {trial}");
}
