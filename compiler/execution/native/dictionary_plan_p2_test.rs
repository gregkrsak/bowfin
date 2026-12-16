#[test]
#[ignore = "bounded BED-038 P2 complete-path investigation"]
fn dictionary_plan_p2_integrated_account() {
    use super::{
        admit::admit_accounted,
        dictionary_plan_encode,
        dictionary_plan_validation_controls::Control::{self, *},
        fixture::{Attempt, Fixture, Request},
        joined_characterization::{observe, phase},
    };
    use crate::execution::ErrorKind;

    const WORK: usize = 12_000_000;
    const STORAGE: usize = 20_000_000;
    const WIRE: &str = "b604ab3bc5d92f311e187954bed401291058399b691a6cf928c93411913b33a6";
    const TIMELINE: &str = "9def1c3efafe40a2c150398d799fd4ff9788b919285896ecadb06c417c47689b";
    let hex =
        |digest: [u8; 32]| -> String { digest.iter().map(|byte| format!("{byte:02x}")).collect() };
    let trial = std::env::var("BOWFIN_P2_TRIAL").unwrap_or_else(|_| "characterize".into());
    let cap =
        |name: &str, default| std::env::var(name).map_or(default, |value| value.parse().unwrap());
    let work = cap("BOWFIN_P2_WORK", WORK);
    let storage = cap("BOWFIN_P2_STORAGE", STORAGE);
    assert!((1..=WORK).contains(&work) && (1..=STORAGE).contains(&storage));
    let fixture = Fixture::frozen_bytes();
    assert_eq!(fixture.len(), 947);
    assert_eq!(
        hex(super::sha256::digest(fixture).unwrap()),
        "1c9a863981ec28467de4f1850ba797a6ad19652fb6613897d94ceae402d4fe42",
    );
    let request = Request::new(Fixture::prepare(fixture).unwrap(), FunctionId(2)).unwrap();

    #[derive(Default)]
    struct Observation {
        callbacks: usize,
        verdict: Option<([u8; 32], [u8; 32])>,
    }
    let run = |attempt: &Attempt<'_>, control, byte_cap, seen: &mut Observation| {
        phase("p2/admit", attempt);
        let admitted = admit_accounted(attempt)?;
        phase("p2/construction", attempt);
        lower_accounted_with_compute_facts(
            &admitted,
            ComputeEnd::RootReturn,
            Some(ComputeFactsEnd::DictionaryValidated),
            |view| {
                seen.callbacks += 1;
                match view {
                    CandidateFault::ComputeDictionaryCap(cap) => *cap = byte_cap,
                    CandidateFault::ComputeDictionaryControl(next) => *next = control,
                    CandidateFault::ComputeDictionaryValidated(wire, timeline) => {
                        assert!(seen.verdict.replace((wire, timeline)).is_none());
                    }
                    _ => (),
                }
            },
        )
    };

    let exercise = |label: &str, control: Control, byte_cap, expected: Option<ErrorKind>| {
        let attempt = request.begin_attempt(work, storage).unwrap();
        eprintln!("P2_BEGIN {label} work={work} storage={storage} bytes={byte_cap}");
        let mut seen = Observation::default();
        let result = observe(trial == "characterize", || {
            let result = run(&attempt, control, byte_cap, &mut seen);
            phase("p2/closed-owners", &attempt);
            result
        });
        let balances = attempt.remaining();
        let denial = attempt.construction_denial();
        let snapshot = request.attempt_storage_snapshot();
        let (live, peak, available, disposals) = snapshot;
        eprintln!(
            "P2_RESULT {label} caps={work}/{storage}/{byte_cap} used={} peak={peak} disposals={disposals} live={live} available={available} balances={balances:?} observed={} result={result:?} denial={denial:?}",
            work - balances.0, seen.verdict.is_some(),
        );
        assert_eq!((live, available, balances.2), (0, storage, 1));
        match result {
            Ok(()) => {
                assert!(expected.is_none() && denial.is_none());
                let (wire, timeline) = seen.verdict.expect("complete comparison");
                assert_eq!(hex(wire), WIRE);
                assert_eq!(hex(timeline), TIMELINE);
                if label == "exact" {
                    assert_eq!((balances.0, peak), (0, storage));
                }
                attempt.finish_closed().unwrap();
                eprintln!("P2_COMPLETE {label} wire={WIRE} timeline={TIMELINE}");
            }
            Err(first) => {
                assert!(seen.verdict.is_none());
                let expected = if label == "characterize" {
                    let ErrorKind::ConfiguredLimit(kind) = first.kind else {
                        panic!("P2 integrity stop: {first:?}");
                    };
                    assert!(matches!(kind, "N1 attempt work" | "N1 attempt storage"));
                    ErrorKind::ConfiguredLimit(kind)
                } else {
                    expected.expect("expected successful characterization")
                };
                assert_eq!(first.kind, expected);
                let mut retry = Observation::default();
                assert_eq!(
                    run(&attempt, Nominal, dictionary_plan_encode::CAP, &mut retry),
                    Err(first.clone()),
                );
                assert_eq!(retry.callbacks, 0);
                assert!(retry.verdict.is_none());
                assert_eq!(attempt.remaining(), balances);
                assert_eq!(attempt.construction_denial(), denial);
                assert_eq!(request.attempt_storage_snapshot(), snapshot);
                assert_eq!(attempt.finish_closed(), Err(first));
            }
        }
        assert_eq!(request.attempt_storage_snapshot().0, 0);
        eprintln!("P2_CLOSED {label}");
    };

    let aggregate = dictionary_plan_encode::CAP;
    match trial.as_str() {
        "characterize" | "exact" => exercise(&trial, Nominal, aggregate, None),
        "work-short" | "parser-work" | "validator-work" => exercise(
            &trial,
            Nominal,
            aggregate,
            Some(ErrorKind::ConfiguredLimit("N1 attempt work")),
        ),
        "storage-short" => exercise(
            &trial,
            Nominal,
            aggregate,
            Some(ErrorKind::ConfiguredLimit("N1 attempt storage")),
        ),
        "controls" => {
            for (label, control, expected) in [
                (
                    "foreign-approval",
                    ForeignApproval,
                    "N1 dictionary plan original approval",
                ),
                (
                    "wrong-profile",
                    WrongProfile,
                    "N1 dictionary plan selected profile",
                ),
                (
                    "wrong-root",
                    WrongRoot,
                    "N1 dictionary plan version or root",
                ),
                (
                    "fixture-identity",
                    FixtureIdentity,
                    "N1 dictionary plan semantic association",
                ),
                (
                    "source-range",
                    SourceRange,
                    "N1 dictionary plan semantic source tables",
                ),
                (
                    "recursive-operand",
                    Operand,
                    "N1 dictionary plan semantic operations",
                ),
                (
                    "qualification",
                    Qualification,
                    "N1 dictionary plan qualified occurrence",
                ),
                (
                    "geometry-chronology",
                    GeometryOrder,
                    "N1 dictionary plan semantic geometry",
                ),
                (
                    "suffix-identity",
                    SuffixIdentity,
                    "N1 dictionary plan suffix identity",
                ),
                (
                    "suffix-detail",
                    SuffixDetail,
                    "N1 dictionary plan semantic ordinary suffixes",
                ),
                ("extent", FrameExtent, "N1 dictionary plan frame order"),
                (
                    "reference-domain",
                    ReferenceDomain,
                    "N1 dictionary plan reference domain",
                ),
                (
                    "nonminimal-uleb",
                    NonminimalInteger,
                    "N1 dictionary plan nonminimal ULEB",
                ),
                (
                    "overflow-uleb",
                    OverflowInteger,
                    "N1 dictionary plan ULEB overflow",
                ),
            ] {
                exercise(
                    label,
                    control,
                    aggregate,
                    Some(ErrorKind::Integrity(expected)),
                );
            }
            exercise(
                "aggregate-one-short",
                Nominal,
                61_218,
                Some(ErrorKind::ConfiguredLimit("N1 dictionary plan aggregate")),
            );
            for (label, control) in [
                ("parser-allocation", ParserAllocation),
                ("validator-allocation", ValidatorAllocation),
            ] {
                exercise(
                    label,
                    control,
                    aggregate,
                    Some(ErrorKind::ConfiguredLimit("N1 attempt storage")),
                );
            }
        }
        _ => panic!("unknown P2 trial {trial}"),
    }
}
