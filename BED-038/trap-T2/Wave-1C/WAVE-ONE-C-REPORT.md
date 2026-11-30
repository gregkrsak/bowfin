# BED-038 Stage N1 `trap` T2 Wave 1C — deterministic resource-denial ladder

**Agent:** Arnold (Primary Implementation Engineer), executed in Hinoki Offensive One at High reasoning effort
**Owner disposition:** `gregkrsak/bowfin` Issue #117, comment `7260147912`
**Hinoki operational boundary:** Issue #117, comment `7259479853`
**Campaign direction:** Issue #117, comment `7242496924`
**Controlling charter:** `gregkrsak/klyxr-ai-governance` `prod` `agents/arnold/CHARTER.md`
**Accepted baseline:** Wave 1B checkpoint `ade59fcb`, tree `1a9362b5`

## 1. Disposition

All seven authorized runtime-negative arrangements completed at the recorded candidate. Each
reached its named real production-shaped debit or reserve with the exact authorized requested
and available amounts, produced the exact expected first error, and carried `LIFECYCLE-001`
through `LIFECYCLE-004` on the same poisoned Attempt. The checkpoint is committed as one direct
child of the accepted Wave 1B baseline.

```text
Branch            bed-038-n1-implementation
Commit            4f9b2256834e7c3c5c0b657dac776790a3c5bb7b
Tree              8ca28786030a07c3e82329c6e2dfbfe55dd43a98
Sole parent       ade59fcb1d823887373ea23b90c45033ec284183
Parent tree       1a9362b5c57367598fd8b333c1f842eb824b33ec
Indexed paths     571
Subject           test: verify trap T2 Wave 1C resource denials
Changed paths     M compiler/execution/native/fixture/attempt.rs   +56 -0
                  M compiler/execution/native/trap_plan.rs         +342 -0
Total             2 files changed, 398 insertions(+), 0 deletions
Final inventory   33a98548ae8df67bdb71fe60dc97971bf40ea46d50425d0ef3a2b49629833c50
```

The index and worktree are clean. `RESOURCE-003` was not attempted and no allocator-denial seam
was prebuilt. The positive T2 route was not run.

## 2. Startup, inputs and authentication

The live charter was retrieved from governance `prod` (22,598 bytes) and read. The three uploaded
inputs authenticated exactly before use:

| Input | Bytes | SHA-256 |
| --- | ---: | --- |
| `BED-038-N1-trap-T2-Wave-1B.zip` | 14,180,222 | `70925beed38878257ff81949b12df30db528c5aa6e77d88b4d44c6b9007d992f` |
| `BED-038-N1-trap-T2-adversarial-campaign-preflight.zip` | 23,139,722 | `0c01af0f3dda3938ccdad770c44f8f59b6443047f0bf72460d104189d1da4725` |
| `Sarah-BED038-N1-Trap-T2-Wave-1B-Review.md` | 40,313 | `c79682da523943d8b316b8c8cdd64c153d4d37f2b4f4d848eea0dca2c977b56f` |

The Wave 1B package was recovered into a fresh workspace with its own archive/Git-only verifier.
Every route passed: ZIP CRC and member manifest, both raw-index readbacks, the incremental,
preserved-checkout-head and frozen-head patch replays, and independent extraction. The recovered
candidate authenticated as branch `bed-038-n1-implementation`, HEAD `ade59fcb`, tree `1a9362b5`,
sole parent `481962d2`, 571 indexed paths, clean status, stage inventory `66ebfbdd…`, tracked modes
549×`100644` + 22×`100755`, and both retained objects.

`AGENTS.md` and the six canonical inputs were read in the required order; all six digests match
the recorded values. The campaign design, Wave 1 register, `resources.md`, carrier/compile-fail,
checkpoints-and-stops, mutation-map and Sarah's Wave 1B review were read. Sarah's W1B-O01, W1B-O02
and W1B-O03 limitations are carried forward unchanged.

## 3. Environment adaptation

The standalone Rust installation is external to every archive and lives under `/tmp`, which does
not survive a workspace stop. It was therefore re-provisioned at the recorded prefix
`/tmp/rust-combined-1.80.0.56f9va/prefix` from the official `rust-1.80.0-x86_64-unknown-linux-gnu`
distribution (`167,237,928` bytes, SHA-256 `ea59f08e38ca4abed144be38de629c662a8f714548e7c061fca40b4a139f9170`)
and verified against the recorded identities before any source change:

```text
rustc 1.80.0 (051478957 2024-07-21)   commit-hash 051478957371ee0084a7c0913941d2a8c4757bb9
host x86_64-unknown-linux-gnu         cargo 1.80.0 (376290515 2024-07-16)
rustfmt 1.7.0-stable (0514789 2024-07-21)   clippy 0.1.80 (0514789 2024-07-21)
```

No dependency, target, sanitizer, cargo subcommand or workflow was added. `HOST NOT READY` was not
reached.

## 4. Source derivation of the paid prefix

Every cap was rederived from the recovered candidate before any account was opened, then confirmed
by the observed denial. The unchanged prefix is: issue prepays one terminal unit; the entry debits
`T2_ISSUER_WORK` 32; admission spends 392 (13 declarations + 85 initial extraction + 51 validation
header + 11 into the expected extraction + 232 traversal); the origin check debits `T2_ORIGIN_WORK`
64; the receipt debit is `T2_RECEIPT_WORK` 256; the oracle debit is `ORACLE_LEN + 64` = 28,984; the
retirement preflight debit is 96. For a first debit `d` with cumulative prefix `P`, `W = P + d - 1`
gives requested `d` and available `d-1`; for a storage request `b` with prior live `L`,
`S = L + b - 1`.

The retained-prefix guard is cap-independent in this candidate: it compares the spent prefix
against the fixed constant `T2_RETAINED_WORK + T2_ISSUER_WORK + T2_ORIGIN_WORK + T2_RECEIPT_WORK`
= 669,633, not against the issued cap. `RESOURCE-005-oracle` and `RESOURCE-006` therefore reach
their real debits, and `N1 trap custody retained work` did not appear in any case.

## 5. Case census

All seven accounts are fresh one-shot Fixture/issuer/Attempt populations. No work, storage,
cleanup allowance or residual positive-route balance transferred between cases.

| Arrangement | `W` | `S` | Intended real boundary | First error | Requested / available |
| --- | ---: | ---: | --- | --- | ---: |
| `RESOURCE-001` | 193 | 3,145,727 | Contract expression-index `Vec` storage preflight, `contract.rs:212` | `ConfiguredLimit("N1 attempt storage")` | 262,144 / 262,143 |
| `RESOURCE-002` | 425 | 3,145,728 | First paid lowering operation, `plan.rs:10088` | `ConfiguredLimit("N1 attempt work")` | 1 / 0 |
| `RESOURCE-004-decode` | 472,018 | 3,145,728 | Decoder framing entry, `trap_plan_codec.rs:868` | `ConfiguredLimit("N1 attempt work")` | 1 / 0 |
| `RESOURCE-004-comparator` | 549,322 | 3,145,728 | Independent comparator entry, `trap_plan_compare.rs:1134` | `ConfiguredLimit("N1 attempt work")` | 1 / 0 |
| `RESOURCE-005-receipt` | 669,632 | 3,145,728 | Actual T2 receipt debit, `trap_plan.rs:261` | `ConfiguredLimit("N1 attempt work")` | 256 / 255 |
| `RESOURCE-005-oracle` | 698,616 | 3,145,728 | Actual oracle/finalization debit, `trap_plan.rs:272` | `ConfiguredLimit("N1 attempt work")` | 28,984 / 28,983 |
| `RESOURCE-006` | 698,712 | 3,145,728 | Actual retirement-preflight debit, `fixture/attempt.rs:1031` | `ConfiguredLimit("N1 attempt work")` | 96 / 95 |

Observed denial state at the instant of the real operation:

| Arrangement | live | peak | cleanup reserved | registered allocations retired | terminal `work_spent` |
| --- | ---: | ---: | ---: | ---: | ---: |
| `RESOURCE-001` | 2,883,584 | 2,883,584 | 7 | 5 | 193 |
| `RESOURCE-002` | 1,572,864 | 3,145,728 | 4 | 6 | 425 |
| `RESOURCE-004-decode` | 3,061,904 | 3,145,728 | 132 | 81 | 472,018 |
| `RESOURCE-004-comparator` | 3,064,165 | 3,145,728 | 134 | 83 | 549,322 |
| `RESOURCE-005-receipt` | 3,072,565 | 3,145,728 | 135 | 84 | 669,632 |
| `RESOURCE-005-oracle` | 3,072,565 | 3,145,728 | 135 | 84 | 698,616 |
| `RESOURCE-006` | 3,072,565 | 3,145,728 | 135 | 84 | 698,712 |

Every value equals the authorized derivation. For `RESOURCE-001` the denial is the expected
Contract expression-index vector reserve reached after five successful registered allocations
(131,072 + 1,179,648 + 262,144 from the admitted Contract and 131,072 + 1,179,648 from the expected
extraction). For `RESOURCE-002` the original retained Contract is admitted and the first lowering
`work(1)` fails with the lowering heap owner uninitialised. For `RESOURCE-004-decode` encoding
completed and the first decoder framing debit failed, so decode did not complete and the
independent comparison was not entered. For `RESOURCE-004-comparator` structural decode completed
and the first independent comparator debit failed, so no replay box exists. For
`RESOURCE-005-receipt` the source/correspondence prefix was reached and the receipt debit failed
before any retained receipt. For `RESOURCE-005-oracle` the retained receipt boundary passed and the
oracle comparison did not complete. For `RESOURCE-006` oracle equality completed and the final
96-unit retirement preflight debit failed before any retirement predicate was evaluated.

## 6. Disposal order

Each scope records its own drop position and accounting. The observed order is the reverse lawful
order, innermost first, and every recorded scope reports `destroyed: true`:

| Arrangement | Ordered `(reserved, allocations, bytes)` |
| --- | --- |
| `RESOURCE-001` | (3,2,1310720) → (3,3,1572864) |
| `RESOURCE-002` | (3,3,1572864) → (0,0,0) → (3,3,1572864) |
| `RESOURCE-004-decode` | (3,3,1572864) → (1,1,1152) → (24,24,1046656) → (104,50,442384) → (3,3,1572864) |
| `RESOURCE-004-comparator` | (3,3,1572864) → (1,1,1152) → (26,26,1048917) → (104,50,442384) → (3,3,1572864) |
| `RESOURCE-005-receipt` | (3,3,1572864) → (1,1,1152) → (27,27,1057317) → (104,50,442384) → (3,3,1572864) |
| `RESOURCE-005-oracle` | (3,3,1572864) → (1,1,1152) → (27,27,1057317) → (104,50,442384) → (3,3,1572864) |
| `RESOURCE-006` | (3,3,1572864) → (1,1,1152) → (27,27,1057317) → (104,50,442384) → (3,3,1572864) |

The expected temporary Contract extraction scope retires first in every case; the admitted Contract
scope retires last with exactly its three vectors. The lowering scope's `reserved` (104) exceeds its
`allocations` (50) because lowering prepays nested destruction; the two figures are counted cleanup
budget and registered heap objects respectively, not the same quantity. Counted cleanup and physical
Rust destruction are related but distinct evidence.

## 7. Lifecycle census

For every arrangement, on the same failed Attempt:

| Observation | Result |
| --- | --- |
| `LIFECYCLE-001` sticky retry | one retry of the real custody entry returned the original first error at readiness with no second debit, no storage activity, no callback (`compute_step_body_started` 0) and byte-identical observation |
| `LIFECYCLE-002` issuer one-shot | `begin_attempt` while active returned `Integrity("N1 trap request already issued")` with the observation unchanged; after close the same rejection with the closed observation unchanged |
| `LIFECYCLE-003` closure | post-Drop `phase: closed`, `terminal_through: 1`, `cleanup_reserved: 0`, counted live zero, storage availability restored to the initial cap, every registered allocation retired exactly once, original first error preserved, terminal escrow consumed exactly once |
| `LIFECYCLE-004` no downstream | no seal, success receipt, publication, gate, downstream invocation or authority count on any failing route |

The issuer-level reissue error and the poisoned Attempt's first error are distinct and neither
replaced the other. Post-Drop terminal records carry the exact first error, `work_spent` equal to
the issued work minus the remaining availability, `cleanup_spent` equal to the retired allocation
count, and the recorded `storage_peak`.

## 8. Implementation boundary

Two files changed, both `#[cfg(test)]` additions only, 398 inserted lines and no deletions.

`compiler/execution/native/fixture/attempt.rs` (+56): `ConstructionDenial` gained three scalar
snapshots (`live`, `peak`, `reserved`) captured at the existing denial sites; `Record` gained a
fixed 24-entry allocation-free cleanup trace appended from the existing `Drop for CleanupScope`;
one infallible `note_cleanup` and one read-only `cleanup_events` accessor were added.

`compiler/execution/native/trap_plan.rs` (+342): one private `#[cfg(test)] mod wave_one_c` holding
the seven ignored arrangements and their shared driver.

No public API, constructor, re-export or selector; no arbitrary-root or arbitrary-profile path; no
general control carrier or command dispatcher; no callback, trait object, registry or macro system;
no global or thread-local authority; no stored Fixture, approval, Contract, Attempt, plan, owner or
seal; no synthetic debit or fake allocation; no allocator failpoint; no `unsafe` fabrication; no
serialization; no second semantic validator; no dependency, feature, toolchain, target or workflow
change; no post-seal fallibility. The caps are the tests' own lawful `begin_attempt` values, so no
failing-code selector was needed. TC-001 is satisfied: no bound-bearing generic aggregate was
introduced.

## 9. Validation

| Check | Result |
| --- | --- |
| Toolchain identity | `rustc 1.80.0 (051478957)`, `cargo 1.80.0`, sysroot at the recorded prefix |
| Test build | `cargo test --offline --locked -p bowfin-compiler --lib --no-run` exit 0 |
| SHA-256 boundary controls | `sha256-boundaries`, `sha256-streaming` exit 0 |
| Inherited pure retained-prefix controls | `accepts_exact_limit`, `rejects_limit_plus_one`, `rejects_remaining_above_initial` exit 0 |
| Seven arrangements | all exit 0, one test thread, fresh account each |
| All-targets check | `cargo check --offline --locked --workspace --all-targets` exit 0 |
| Ordinary non-test artifact | metadata dependency listing excludes `trap_plan.rs` |
| rustfmt | `--edition 2021 --check --config skip_children=true` on both changed files exit 0 |
| TC-001 source guard | 276 scanned Rust files, 7 excluded fixtures/probes, 0 reviewed bounded aggregates |
| TC-001 compile-only probe | affected, 1.80.0, commit `051478957…`, host `x86_64-unknown-linux-gnu`, exit 0 |
| Strict Clippy | exit 101 both sides; 6 structured messages, identity multiset equal, 5 of 6 byte-identical after root substitution |
| Incremental whitespace | `git diff --cached --check` exit 0 |
| Retained objects | both objects OK before and after execution |

Strict Clippy is preserved as failed. The single non-byte-identical message is the inherited
`dead_code` warning for `Request::fixture`, whose span line necessarily moved from 346 to 375
because the authorized delta inserts lines earlier in `attempt.rs`. The comparison replaces each
side's workspace root with `<ROOT>` and excludes span byte/line/column coordinates; every other
structured field is compared exactly. This establishes no new lint diagnostic, not a Clippy pass.

## 10. Evidence classes

- **Executed integrated evidence**: the seven denials, their requested/available amounts, live and
  peak storage, cleanup reservation, ordered disposal, retry, reissue, close and terminal records.
- **Pure checks**: the three inherited retained-prefix arithmetic controls and the two SHA-256
  boundary controls. They open no T2 account.
- **Compile-time prevention**: the inherited AUTH-005 moved-value rejection; not re-executed here.
- **Source-only reasoning**: that no admission, Contract, callback, owner, candidate, seal, receipt,
  publication or downstream output is reachable after the first failure is a source-order
  consequence of the return before `admit_accounted` (and, for the later cases, of the return at
  the failing debit), corroborated by the observed all-zero downstream markers. It is not a
  separately instrumented per-path counter.

## 11. Deferred and unexecuted

`RESOURCE-003` (existing output reserve) was not attempted and no allocator-denial seam was
prebuilt. `SELECT-002` lowerer, `AUTH-002`, `AUTH-003`, `AUTH-006`, the `AUTH-005` numeric
stale-generation subcase, all `REP-*`, `LEDGER-*`, `ACCOUNTING-*`, `MIX-*`, `REPLAY-*`, `ABA-*`,
`TOCTOU-*`, `PARTIAL-*`, `UNWIND-*`, `THREAD-*`, `CONFIG-*` and `MUTATION-*` cases, Wave 2 and
Wave 3 remain deferred. No mutation overlay, ablation, Miri, sanitizer, fuzz, soak or property run
was executed. Release/configuration parity remains reserved for Wave 2. GitHub Actions did not run
for this checkpoint; no remote CI evidence is claimed.

## 12. Authority

The positive T2 route was not run. No other campaign group, authority-crossing case,
representation or retirement-ledger mutation, another root, downstream gate, product/carrier work,
replay, native admission, Stage N2/N3, push, PR, merge, amend, rebase or GitHub comment was
performed. No production defect or specification ambiguity was discovered, and no source
correction was made.
