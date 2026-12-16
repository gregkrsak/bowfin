#[test]
#[ignore = "requires the authenticated BED-038 representation oracle"]
fn dictionary_plan_live_rust_matches_adopted_bytes() {
    use super::{
        admit::admit_accounted,
        dictionary_plan_encode,
        fixture::{Attempt, Fixture, Request},
        sha256,
    };

    let oracle_path = std::env::var_os("BOWFIN_DICTIONARY_PLAN_ORACLE").unwrap();
    let oracle = std::fs::read(oracle_path).unwrap();
    let digest = sha256::digest(&oracle).unwrap();
    let digest_text: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    assert_eq!(oracle.len(), 61_219);
    assert_eq!(
        digest_text,
        "b604ab3bc5d92f311e187954bed401291058399b691a6cf928c93411913b33a6"
    );

    const WORK: usize = 9_000_000;
    const STORAGE: usize = 20_000_000;
    let request = Request::new(
        Fixture::prepare(Fixture::frozen_bytes()).unwrap(),
        FunctionId(2),
    )
    .unwrap();

    let execute = |attempt: &Attempt<'_>, cap, reverse, object: &mut Option<Vec<u8>>| {
        let admitted = admit_accounted(attempt)?;
        lower_accounted_with_compute_facts(
            &admitted,
            ComputeEnd::RootReturn,
            Some(ComputeFactsEnd::Dictionary),
            |fault| match fault {
                CandidateFault::ComputeDictionaryCap(next) => *next = cap,
                CandidateFault::ComputeScheduleReverseInput(next) => *next = reverse,
                CandidateFault::ComputeDictionaryObject(bytes, hash) => {
                    assert_eq!(bytes, oracle);
                    assert_eq!(hash, digest);
                    assert!(object.replace(bytes.to_vec()).is_none());
                }
                _ => (),
            },
        )
    };

    let cases = [
        ("aggregate", dictionary_plan_encode::CAP, false, true),
        ("exact", oracle.len(), false, true),
        ("reordered-input", oracle.len(), true, true),
        ("one-short", oracle.len() - 1, false, false),
    ];
    for (label, cap, reverse, expected) in cases {
        let attempt = request.begin_attempt(WORK, STORAGE).unwrap();
        let mut object = None;
        let result = execute(&attempt, cap, reverse, &mut object);
        let (live, peak, available, disposals) = request.attempt_storage_snapshot();
        let remaining = attempt.remaining();
        assert_eq!((live, available, remaining.2), (0, STORAGE, 1));
        eprintln!(
            "P1 {label} cap={cap} work={} peak={peak} disposals={disposals} live={live} observed={} result={result:?}",
            WORK - remaining.0,
            object.is_some(),
        );
        if expected {
            result.unwrap();
            attempt.finish_closed().unwrap();
            let object = object.unwrap();
            if let Some(path) =
                std::env::var_os("BOWFIN_DICTIONARY_PLAN_ACTUAL").filter(|_| label == "aggregate")
            {
                std::fs::write(path, object).unwrap();
            }
        } else {
            let error = result.unwrap_err();
            assert_eq!(
                error.kind,
                crate::execution::ErrorKind::ConfiguredLimit("N1 dictionary plan aggregate"),
            );
            assert!(object.is_none());
            assert_eq!(
                execute(&attempt, dictionary_plan_encode::CAP, false, &mut object),
                Err(error.clone()),
            );
            assert!(object.is_none());
            assert_eq!(attempt.remaining(), remaining);
            assert_eq!(attempt.finish_closed(), Err(error));
        }
    }
    eprintln!("P1 object bytes={} sha256={digest_text}", oracle.len());
}
