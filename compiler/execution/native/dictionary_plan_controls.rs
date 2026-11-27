//! P1 structural controls against the authenticated standalone design oracle.
//! Test mutation helpers and test input preparation use ordinary host storage.

use std::{env, fs, ops::Range};

use crate::{
    execution::{ErrorKind, ExecutionError},
    hir::FunctionId,
};

use super::{
    compute_join_budget::with_budget,
    dictionary_plan_decode::decode,
    fixture::{Fixture, Request},
    sha256,
};

const AGGREGATE_CAP: usize = 65_536;
const WORK: usize = 5_000_000;
const STORAGE: usize = 20_000_000;
const PREFIX: usize = 21;
const FRAME_HEADER: usize = 5;
const FRAME_COUNT: usize = 13;
const ORACLE_DIGEST: [u8; 32] = [
    0xb6, 0x04, 0xab, 0x3b, 0xc5, 0xd9, 0x2f, 0x31, 0x1e, 0x18, 0x79, 0x54, 0xbe, 0xd4, 0x01, 0x29,
    0x10, 0x58, 0x39, 0x9b, 0x69, 0x1a, 0x6c, 0xf9, 0x28, 0xc9, 0x34, 0x11, 0x91, 0x3b, 0x33, 0xa6,
];

fn count(bytes: &[u8], width: usize) -> usize {
    match width {
        2 => usize::from(u16::from_le_bytes(bytes[..2].try_into().unwrap())),
        4 => u32::from_le_bytes(bytes[..4].try_into().unwrap())
            .try_into()
            .unwrap(),
        _ => panic!("unsupported test count width {width}"),
    }
}

pub(super) fn frame_ranges(bytes: &[u8]) -> [Range<usize>; FRAME_COUNT] {
    let mut cursor = PREFIX;
    let ranges = std::array::from_fn(|index| {
        assert_eq!(usize::from(bytes[cursor]), index + 1);
        let start = cursor + FRAME_HEADER;
        let end = start + count(&bytes[cursor + 1..], 4);
        cursor = end;
        start..end
    });
    assert_eq!(cursor, bytes.len());
    ranges
}

fn set_extent(bytes: &mut [u8]) {
    let length = u32::try_from(bytes.len()).unwrap();
    bytes[16..20].copy_from_slice(&length.to_le_bytes());
}

fn patched(bytes: &[u8], offset: usize, replacement: &[u8]) -> Vec<u8> {
    let mut changed = bytes.to_vec();
    changed[offset..offset + replacement.len()].copy_from_slice(replacement);
    changed
}

fn reframed(bytes: &[u8], tag: usize, payload: &[u8]) -> Vec<u8> {
    let range = frame_ranges(bytes)[tag - 1].clone();
    let mut changed = bytes.to_vec();
    changed.splice(range.clone(), payload.iter().copied());
    let width = u32::try_from(payload.len()).unwrap();
    changed[range.start - 4..range.start].copy_from_slice(&width.to_le_bytes());
    set_extent(&mut changed);
    changed
}

fn dictionary_bodies(payload: &[u8]) -> Vec<&[u8]> {
    let mut cursor = 2;
    let bodies = (0..count(payload, 2))
        .map(|_| {
            let width = count(&payload[cursor..], 2);
            let start = cursor + 2;
            cursor = start + width;
            &payload[start..cursor]
        })
        .collect();
    assert_eq!(cursor, payload.len());
    bodies
}

fn dictionary_payload(bodies: &[&[u8]]) -> Vec<u8> {
    let mut payload = u16::try_from(bodies.len()).unwrap().to_le_bytes().to_vec();
    for body in bodies {
        payload.extend_from_slice(&u16::try_from(body.len()).unwrap().to_le_bytes());
        payload.extend_from_slice(body);
    }
    payload
}

fn operation_ranges(payload: &[u8]) -> Vec<Range<usize>> {
    let mut cursor = 4;
    let operations = (0..count(payload, 4))
        .map(|_| {
            let start = cursor + 3;
            cursor = start + count(&payload[cursor + 1..], 2);
            start..cursor
        })
        .collect();
    assert_eq!(cursor, payload.len());
    operations
}

fn with_operation(payload: &[u8], index: usize, body: &[u8]) -> Vec<u8> {
    let range = operation_ranges(payload)[index].clone();
    let mut changed = payload.to_vec();
    changed.splice(range.clone(), body.iter().copied());
    let width = u16::try_from(body.len()).unwrap();
    changed[range.start - 2..range.start].copy_from_slice(&width.to_le_bytes());
    changed
}

fn run_decode(
    request: &Request,
    bytes: &[u8],
    cap: usize,
    work: usize,
    storage: usize,
) -> (Result<(), ExecutionError>, usize, usize) {
    let attempt = request.begin_attempt(work, storage).unwrap();
    // SAFETY: the returned view and its buffers die inside this callback.
    // Only unit or an owned error returns to the attempt.
    let result = unsafe { with_budget(&attempt, |budget| decode(bytes, cap, budget).map(|_| ())) };
    let remaining = attempt.remaining();
    let (live, peak, available, disposed) = request.attempt_storage_snapshot();
    assert_eq!((live, available), (0, storage));
    if let Err(first) = &result {
        assert_eq!(attempt.work(1), Err(first.clone()));
        assert_eq!(attempt.remaining(), remaining);
    }
    assert_eq!(attempt.finish_closed(), result);
    eprintln!(
        "P1 dictionary parser usage work={} peak={peak} disposals={disposed} live={live}",
        work - remaining.0
    );
    (result, work - remaining.0, peak)
}

fn assert_rejected(request: &Request, label: &str, bytes: &[u8], cap: usize) {
    let (result, _, _) = run_decode(request, bytes, cap, WORK, STORAGE);
    let failure = result.expect_err(label);
    assert!(
        matches!(
            failure.kind,
            ErrorKind::Integrity(_) | ErrorKind::ConfiguredLimit(_)
        ),
        "{label}: {failure:?}"
    );
    assert_ne!(
        failure.kind,
        ErrorKind::ConfiguredLimit("N1 attempt work"),
        "{label} did not reach the malformed-object check"
    );
    assert_ne!(
        failure.kind,
        ErrorKind::ConfiguredLimit("N1 attempt storage"),
        "{label} did not reach the malformed-object check"
    );
    eprintln!("P1 rejects {label}: {:?}", failure.kind);
}

#[test]
#[ignore = "requires authenticated BED-038 design oracle in BOWFIN_DICTIONARY_PLAN_ORACLE"]
fn dictionary_plan_rejects_malformed_objects() {
    let oracle = env::var_os("BOWFIN_DICTIONARY_PLAN_ORACLE")
        .expect("set BOWFIN_DICTIONARY_PLAN_ORACLE to the authenticated design object");
    let bytes = fs::read(oracle).unwrap();
    assert_eq!(bytes.len(), 61_219);
    assert_eq!(sha256::digest(&bytes), Some(ORACLE_DIGEST));

    let request = Request::new(
        Fixture::prepare(Fixture::frozen_bytes()).unwrap(),
        FunctionId(2),
    )
    .unwrap();
    let ranges = frame_ranges(&bytes);
    let payload = |tag: usize| &bytes[ranges[tag - 1].clone()];
    let reject = |label: &str, candidate: &[u8]| {
        assert_rejected(&request, label, candidate, AGGREGATE_CAP);
    };
    let reject_frame = |label: &str, tag, changed: &[u8]| {
        reject(label, &reframed(&bytes, tag, changed));
    };

    let (exact, used, peak) = run_decode(&request, &bytes, bytes.len(), WORK, STORAGE);
    exact.unwrap();
    assert_rejected(&request, "one byte short", &bytes, bytes.len() - 1);
    let mut oversized = bytes.clone();
    oversized.resize(AGGREGATE_CAP + 1, 0);
    set_extent(&mut oversized);
    reject("aggregate byte overflow", &oversized);

    reject("empty input", &[]);
    reject("truncated prefix", &bytes[..20]);
    reject("wrong magic", &patched(&bytes, 0, b"X"));
    reject("unknown version", &patched(&bytes, 8, &3_u32.to_le_bytes()));
    reject("wrong root", &patched(&bytes, 12, &3_u32.to_le_bytes()));
    reject("wrong frame count", &patched(&bytes, 20, &[12]));
    reject(
        "wrong aggregate extent",
        &patched(&bytes, 16, &(bytes.len() as u32 - 1).to_le_bytes()),
    );
    reject(
        "unknown frame tag",
        &patched(&bytes, ranges[3].start - 5, &[99]),
    );
    reject(
        "duplicate frame tag",
        &patched(&bytes, ranges[1].start - 5, &[1]),
    );
    reject(
        "frame payload overlaps following frame",
        &patched(
            &bytes,
            ranges[0].start - 4,
            &(payload(1).len() as u32 + 1).to_le_bytes(),
        ),
    );
    reject(
        "u32 frame width overflow",
        &patched(&bytes, ranges[0].start - 4, &u32::MAX.to_le_bytes()),
    );
    let mut missing = bytes.clone();
    missing.drain(ranges[6].start - FRAME_HEADER..ranges[6].end);
    set_extent(&mut missing);
    reject("missing complete frame", &missing);
    let mut reordered = bytes[..ranges[1].start - FRAME_HEADER].to_vec();
    reordered.extend_from_slice(&bytes[ranges[2].start - FRAME_HEADER..ranges[2].end]);
    reordered.extend_from_slice(&bytes[ranges[1].start - FRAME_HEADER..ranges[1].end]);
    reordered.extend_from_slice(&bytes[ranges[2].end..]);
    reject("entirely misordered frames", &reordered);
    reject_frame("zero payload frame", 13, &[]);
    let mut extra = bytes.clone();
    extra.extend_from_slice(&[14, 1, 0, 0, 0, 0]);
    set_extent(&mut extra);
    reject("unframed fourteenth frame", &extra);
    let mut truncated = bytes[..bytes.len() - 1].to_vec();
    set_extent(&mut truncated);
    reject("truncated final field", &truncated);
    reject_frame(
        "changed backend selector",
        1,
        &patched(payload(1), 65, &[1]),
    );
    reject_frame(
        "invalid source-table range count",
        2,
        &patched(payload(2), 0, &u32::MAX.to_le_bytes()),
    );

    let dictionary = payload(9);
    let bodies = dictionary_bodies(dictionary);
    assert_eq!(bodies.len(), 97);
    reject_frame("missing dictionary bodies", 9, &[0, 0]);
    reject_frame(
        "dictionary count beyond bound",
        9,
        &patched(dictionary, 0, &u16::MAX.to_le_bytes()),
    );
    let mut changed_bodies = bodies.clone();
    changed_bodies[0] = &[];
    reject_frame(
        "empty geometry body",
        9,
        &dictionary_payload(&changed_bodies),
    );
    let oversized_body = [0; 189];
    changed_bodies[0] = &oversized_body;
    reject_frame(
        "oversized geometry body",
        9,
        &dictionary_payload(&changed_bodies),
    );
    changed_bodies[0] = &bodies[0][..bodies[0].len() - 1];
    reject_frame(
        "truncated geometry body",
        9,
        &dictionary_payload(&changed_bodies),
    );
    let mut cycle = bodies[0].to_vec();
    cycle[0] = 1;
    cycle[1] = 9;
    changed_bodies[0] = &cycle;
    reject_frame(
        "nested reference in dictionary body",
        9,
        &dictionary_payload(&changed_bodies),
    );
    let mut bad_boolean = bodies[0].to_vec();
    let success = bad_boolean.len() - 3;
    bad_boolean[success] = 2;
    changed_bodies[0] = &bad_boolean;
    reject_frame(
        "noncanonical geometry boolean",
        9,
        &dictionary_payload(&changed_bodies),
    );
    changed_bodies = bodies.clone();
    changed_bodies[1] = changed_bodies[0];
    reject_frame(
        "duplicate geometry body",
        9,
        &dictionary_payload(&changed_bodies),
    );
    changed_bodies = bodies.clone();
    changed_bodies.swap(0, 1);
    reject_frame(
        "misordered geometry bodies",
        9,
        &dictionary_payload(&changed_bodies),
    );
    reject_frame(
        "missing referenced geometry body",
        9,
        &dictionary_payload(&bodies[..bodies.len() - 1]),
    );
    let mut appended = dictionary.to_vec();
    appended.extend_from_slice(&dictionary_payload(&[bodies[0]])[2..]);
    reject_frame("extra uncounted geometry body", 9, &appended);

    let keys = payload(10);
    assert_eq!(&keys[2..6], &[0, 1, 0, 9]);
    assert_eq!(&keys[8..12], &[0, 1, 1, 9]);
    let mut unused_body = keys.to_vec();
    assert_eq!(keys.len(), 2 + 6 * count(keys, 2));
    let last_index = u16::try_from(bodies.len() - 1).unwrap().to_le_bytes();
    let mut redirected = 0;
    for row in unused_body[2..].chunks_exact_mut(6) {
        assert_eq!(row[3], 9);
        if row[4..6] == last_index {
            row[4..6].copy_from_slice(&0_u16.to_le_bytes());
            redirected += 1;
        }
    }
    assert!(redirected > 0);
    reject_frame("unused geometry body", 10, &unused_body);
    reject_frame(
        "duplicate chronological key",
        10,
        &patched(keys, 8, &keys[2..8]),
    );
    let exchanged = patched(&patched(keys, 2, &keys[8..14]), 8, &keys[2..8]);
    reject_frame("local storage-cut keys reordered", 10, &exchanged);
    reject_frame(
        "cross-domain geometry reference",
        10,
        &patched(keys, 5, &[11]),
    );
    reject_frame(
        "out-of-range dictionary reference",
        10,
        &patched(keys, 6, &u16::try_from(bodies.len()).unwrap().to_le_bytes()),
    );
    reject_frame("zero occurrence", 10, &patched(keys, 3, &[0]));
    reject_frame("out-of-range operation key", 10, &patched(keys, 2, &[40]));
    reject_frame(
        "key count beyond bound",
        10,
        &patched(keys, 0, &u16::MAX.to_le_bytes()),
    );
    for (label, uleb) in [
        ("nonminimal ULEB64", &[0x80, 0][..]),
        (
            "overflowing ULEB64",
            &[0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 2],
        ),
        ("unterminated ULEB64", &[0x80; 10]),
    ] {
        let mut changed = keys.to_vec();
        changed.splice(2..3, uleb.iter().copied());
        reject_frame(label, 10, &changed);
    }

    let operations = payload(5);
    let op_ranges = operation_ranges(operations);
    assert_eq!(op_ranges.len(), 40);
    let qualified = &operations[op_ranges[8].clone()];
    let first_end = 47 + count(&qualified[45..], 2);
    assert_eq!(first_end, 754);
    reject_frame(
        "qualified position has common envelope",
        5,
        &patched(operations, op_ranges[8].start - 3, &[1]),
    );
    reject_frame(
        "qualified reused body absent",
        5,
        &with_operation(operations, 8, &qualified[..first_end]),
    );
    let mut surplus = qualified.to_vec();
    surplus.push(0);
    reject_frame(
        "extra bytes in qualified operation",
        5,
        &with_operation(operations, 8, &surplus),
    );
    let first_operation = &operations[op_ranges[0].clone()];
    assert_eq!(&first_operation[58..67], &[1, 0, 0, 0, 0, 0, 0, 0, 0]);
    reject_frame(
        "unknown recursive template operand tag",
        5,
        &with_operation(operations, 0, &patched(first_operation, 58, &[32])),
    );
    let mut nested = first_operation.to_vec();
    nested.splice(58..67, [18, 18, 18, 18, 18, 2, 2, 2, 2, 2, 2]);
    reject_frame(
        "excessive template operand depth",
        5,
        &with_operation(operations, 0, &nested),
    );
    reject_frame(
        "unknown fact engine",
        5,
        &with_operation(
            operations,
            0,
            &patched(first_operation, first_operation.len() - 1, &[3]),
        ),
    );

    let links = payload(6);
    for (label, offset, replacement) in [
        ("wrong qualified selector", 46, &[2][..]),
        ("wrong qualified occurrence", 42, &2_u32.to_le_bytes()),
        ("wrong qualified generation", 48, &2_u32.to_le_bytes()),
        ("wrong qualified activation", 56, &4_u32.to_le_bytes()),
        ("wrong qualified failed cut", 60, &1_u32.to_le_bytes()),
    ] {
        reject_frame(label, 6, &patched(links, offset, replacement));
    }
    reject_frame(
        "wrong qualified suffix key",
        12,
        &patched(payload(12), 12, &1_u32.to_le_bytes()),
    );
    reject_frame(
        "wrong ordinary suffix key",
        11,
        &patched(payload(11), 4, &39_u32.to_le_bytes()),
    );
    reject_frame(
        "wrong ordinary suffix count",
        11,
        &patched(payload(11), 0, &u32::MAX.to_le_bytes()),
    );
    reject_frame(
        "wrong maximum event count",
        13,
        &patched(payload(13), 16, &u32::MAX.to_le_bytes()),
    );

    // A different digest remains a well-formed association field. This
    // positive control explicitly leaves original approval to P2.
    let foreign_digest = patched(payload(1), 0, &[payload(1)[0] ^ 1]);
    let changed = reframed(&bytes, 1, &foreign_digest);
    run_decode(&request, &changed, AGGREGATE_CAP, WORK, STORAGE)
        .0
        .unwrap();
    eprintln!("P1 defers the well-formed changed fixture digest to original-approval validation");
    let different_range_minimum = patched(payload(2), 8, &1_i64.to_le_bytes());
    let changed = reframed(&bytes, 2, &different_range_minimum);
    run_decode(&request, &changed, AGGREGATE_CAP, WORK, STORAGE)
        .0
        .unwrap();
    eprintln!("P1 defers the well-formed changed range minimum to source-semantic validation");

    assert!(used > 1);
    assert!(peak > 0);
    let (exact_resources, used_again, peak_again) =
        run_decode(&request, &bytes, AGGREGATE_CAP, used, peak);
    exact_resources.unwrap();
    assert_eq!((used_again, peak_again), (used, peak));
    for (work, storage, limit) in [
        (used - 1, peak, "N1 attempt work"),
        (used, peak - 1, "N1 attempt storage"),
    ] {
        let result = run_decode(&request, &bytes, AGGREGATE_CAP, work, storage).0;
        assert_eq!(result.unwrap_err().kind, ErrorKind::ConfiguredLimit(limit));
    }
}
