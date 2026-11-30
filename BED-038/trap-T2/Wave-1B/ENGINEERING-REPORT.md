# BED-038 Stage N1 `trap` T2 Wave 1B — runtime entry-boundary checkpoint

**Agent:** Arnold (Primary Implementation Engineer)
**Owner authorization:** `gregkrsak/bowfin` Issue #117, comment `7252422776`
**Controlling charter:** `gregkrsak/klyxr-ai-governance` `prod` `agents/arnold/CHARTER.md`
**Campaign design:** preserved `recovery/receipts/campaign-design.md` (Wave 1 register, §4)
**Predecessor:** Wave 1A checkpoint `481962d2`, tree `438af41c`, register `recovery/receipts/case-register.md`

## 1. Disposition

The three outstanding Wave 1B runtime cases — `SELECT-001`, `AUTH-001`, `AUTH-004` — completed
at the preserved staged candidate. The preserved launch script authenticated the candidate,
the retained sources and objects, the inherited validation receipts and the saved test
executable, ran its SHA-256 boundary controls, and then ran the three cases independently
with one test thread. All five selections exited 0.

The existing staged candidate was committed unchanged as one direct child of the Wave 1A
baseline. The committed tree is byte-identical to the pre-commit staged tree. The worktree
and index are clean.

```text
Branch          bed-038-n1-implementation
Commit          ade59fcb1d823887373ea23b90c45033ec284183
Tree            1a9362b5c57367598fd8b333c1f842eb824b33ec
Sole parent     481962d24e1548aa964cc168419a8bf14ac77021
Parent tree     438af41ce524c019d73b2fc5e669796ffba91487
Indexed paths   571
Subject         test: verify trap T2 Wave 1B entry boundaries
```

No source was edited, restaged, expanded or improved. No toolchain was installed or rebuilt.
The positive T2 route was not run. No excluded authority was exercised.

## 2. Exact changed paths

Exactly three repository paths differ from the sole parent, all modifications, all
pre-existing in the staged candidate:

| Path | Bytes | SHA-256 |
| --- | --- | --- |
| `compiler/execution/native/fixture/attempt.rs` | 60,787 | `2e0b4871a09ad1cbcbfdca173c4add5e6bdc30faa7586ad321d04cb2666c4425` |
| `compiler/execution/native/trap_plan.rs` | 27,052 | `0cc8ffd8189107cfaf7cacc35a98898ebb362ad6e87c8faeab6ebbc0da53ad75` |
| `scripts/verify-bed-038-trap-t2-wave-1a.py` | 15,330 | `c29d6311d0ef8795ba3b3a861f517bc8b085fd7d7e54eb69d0b0a124cedfa0db` |

`git diff --stat 481962d2 HEAD` reports 3 files changed, 306 insertions(+), 17 deletions(-).
Staged blobs and working files matched byte-for-byte before the commit, and the committed
tree equals the authenticated staged tree.

## 3. Recovery and authentication of the preservation package

Three split-ZIP volumes were located in the Hinoki Workspace with unchanged filenames and
verified before reassembly:

| Volume | Bytes | SHA-256 | Result |
| --- | --- | --- | --- |
| `BED-038-N1-Wave-1B-staged-recovery-multipart.z01` | 24,117,248 | `3b6ff4f9f94e1335ec0e7f4df851d13f7c1cfd96b863762faa24b531a8abdb43` | match |
| `BED-038-N1-Wave-1B-staged-recovery-multipart.z02` | 24,117,248 | `726766325125111cb077d80c86d58e7f3456ac1ff5f28d639529eb28175acf75` | match |
| `BED-038-N1-Wave-1B-staged-recovery-multipart.zip` | 15,925,498 | `72cb85250d7221ccf88e6faa72e947d3b672b10236e0fe63c41e7b959369f416` | match |

Reassembly used the split-aware Info-ZIP path, not concatenation:

```sh
zip -s 0 BED-038-N1-Wave-1B-staged-recovery-multipart.zip \
  --out /workspace/work/BED-038-N1-Wave-1B-staged-recovery-rejoined.zip
unzip -t BED-038-N1-Wave-1B-staged-recovery-rejoined.zip
```

The rejoined archive was exactly 64,159,990 bytes with SHA-256
`2b4f2a081f35db7dab4fadceca51a37a575bb6208f34ddae4a185bfeb2ff591b`, and the complete
integrity test reported `No errors detected`. Extraction went into a new empty directory at
the recorded absolute parent `/workspace/scratch/b96abd28c862/`, which restored
`bowfin-wave-one-b.j5WYRO` at its original path. No symlink and no system mutation were
required, so the absolute paths embedded in the preserved receipts and launch scripts resolve
unchanged. `preservation-metadata/README.md` was read before continuing.

## 4. Candidate authentication (pre-execution and pre-commit)

| Identity | Expected | Observed |
| --- | --- | --- |
| Branch | `bed-038-n1-implementation` | match |
| HEAD | `481962d24e1548aa964cc168419a8bf14ac77021` | match |
| HEAD tree | `438af41ce524c019d73b2fc5e669796ffba91487` | match |
| Sole parent | `0f9acc39d60079bf078141a0a2874c5ce964803d` | match |
| Indexed paths | 571 | 571 |
| Candidate staged tree (`git write-tree`) | `1a9362b5c57367598fd8b333c1f842eb824b33ec` | match |
| Raw staged-index SHA-256 | `e677945fa7d09cdfcd19719767fe61c1f09903e94680c39e03a73a883b29a5e8` | match at authentication time (see §11) |
| Stage-inventory SHA-256 (`git ls-files --stage -z`) | `66ebfbdd20dde8a03d48573b3b580cb54c3b66d26e13755cf2f61d697513b399` | match, unchanged after all work |

`git status --porcelain=v1 --untracked-files=all` contained exactly the three staged
modifications, with zero unstaged modifications and zero untracked paths. The six canonical
inputs identified by `AGENTS.md` matched the recorded `receipts/canonical-inputs.sha256`
digests and were read in the required order (`BOWFIN_CONTEXT`, `DESIGN_PRINCIPLES`,
`LANGUAGE_DECISIONS`, `ARCHITECTURE`, `TOOLCHAIN_CONSTRAINTS`, `OPEN_QUESTIONS`).

Retained objects, re-verified before and after execution:

| Object | Bytes | SHA-256 |
| --- | --- | --- |
| Trap | 28,920 | `b36d92fca336ea476b1326454667285d9d8ac08a6ed30582da0372fd531584aa` |
| Compute | 61,219 | `b604ab3bc5d92f311e187954bed401291058399b691a6cf928c93411913b33a6` |

Saved test executable `cargo-target/debug/deps/bowfin_compiler-1c13b5261290fbaf`,
125,049,744 bytes, SHA-256 `6e95ebc871f077f5bdd68ceaa7ba0abe35b0e3e239cb205f4f3fdfb60f159625`,
executable bit preserved through the archive.

## 5. Exact executed commands and exits

The preserved script was run once from the restored exact state:

```sh
bash /workspace/scratch/b96abd28c862/bowfin-wave-one-b.j5WYRO/run-wave-one-b.sh
# exit 0
```

The script first re-asserted the inherited receipt exits, the staged tree, the clean
diff/untracked state, `source-and-objects.sha256`, `library-test-executable.sha256` and the
executable location, then captured each selection independently:

| Case | Selection | Exit |
| --- | --- | --- |
| `sha256-boundaries` | `execution::native::sha256::tests::hashes_across_padding_and_input_limit_boundaries` | 0 |
| `sha256-streaming` | `execution::native::sha256::tests::streaming_hash_handles_partial_reads_and_exact_boundaries` | 0 |
| `SELECT-001` | `execution::native::trap_plan::wave_one_b::select_001_wrong_profile --ignored` | 0 |
| `AUTH-001` | `execution::native::trap_plan::wave_one_b::auth_001_distinct_fixtures --ignored` | 0 |
| `AUTH-004` | `execution::native::trap_plan::wave_one_b::auth_004_same_fixture --ignored` | 0 |

Each selection ran the saved executable with `--exact --nocapture --test-threads=1` and
`BOWFIN_WAVE_ONE_B_ORACLE` bound to the authenticated retained trap object. Every captured
stdout carries `1 passed; 0 failed; 0 ignored;`. Exact argv, stdout, stderr and exit are in
`receipts/{SELECT-001,AUTH-001,AUTH-004,sha256-boundaries,sha256-streaming}.{command,stdout,stderr,exit}`.
The script's trailing re-authentication of `source-and-objects.sha256`, the staged tree and the
empty unstaged diff also passed.

## 6. Case census

| Case | Evidence class | Result |
| --- | --- | --- |
| `SELECT-001` | integrated runtime, no Attempt | passed |
| `AUTH-001` | pure control + integrated runtime entry | passed |
| `AUTH-004` | pure control + integrated runtime entry | passed |
| `sha256-boundaries` | boundary control | passed |
| `sha256-streaming` | boundary control | passed |

### `SELECT-001` — actual wrong-profile runtime witness

The authentic checked Fixture was prepared through the real `Fixture::prepare(Fixture::frozen_bytes())`.
The actual `Profile` differed from `PROFILE` only at the existing backend coordinate
(`Backend::DirectLlvm` versus `Backend::RestrictedC`); target and mode were asserted equal.
The real `TrapRequest::new` rejected with exactly:

```text
ExecutionError { kind: Integrity("N1 trap custody selected profile"), ... }
```

`accounts_opened=0` — no Attempt was created. Rejection precedes request-identity issuance and
record construction by the exact source ordering in `TrapRequest::new`
(`compiler/execution/native/fixture/attempt.rs`): the profile comparison returns before
`issue_identity` and before `Record::new`. No profile variant, selector, constructor, counter
or instrumentation seam was added to observe that ordering.

### `AUTH-001` — issuer remains bound to its original Fixture

Two independently prepared Fixtures A and B from the same frozen source bytes produced two
distinct issuers (request identity 1 and 2; distinct Fixture and executable addresses). Only
B's Attempt was opened, with exactly 33 work units and zero storage. The pure
`issuer_a.require_attempt(&attempt_b)` control returned `N1 foreign trap attempt` with both
request/account snapshots unchanged. The same mismatch was then submitted through the actual
`run_trap_custody` entry with the authenticated retained trap oracle: the real 32-unit entry
debit landed on B (`work_left` 32 → 0) and the first error was exactly `N1 foreign trap attempt`.
A remained unopened and unchanged (`phase: unissued`, `attempt_id: 0`, `generation: 0`) through
the entry, the retry, the reissue attempts and B's close.

### `AUTH-004` — live foreign Attempt with the same Fixture, profile and root

One authentic Fixture produced two distinct issuers A and B with the exact fixed profile.
A was opened with exactly 1 work unit and zero storage; B with exactly 33 work units and zero
storage. Same Fixture, same profile and same root `FunctionId(3)` were asserted, with distinct
request and Attempt identities (A: request 1 / attempt 3; B: request 2 / attempt 4). The pure
A-versus-B `require_attempt` control ran first and changed neither account. B submitted to A
through the actual `run_trap_custody` entry produced B's real 32-unit debit (`work_left` 32 → 0)
followed by exact first error `N1 foreign trap attempt`. A's balances and state stayed
unchanged and A then closed normally with `Ok(())`.

## 7. Lifecycle census

Both integrated AUTH negatives ran the required `LIFECYCLE-001`–`LIFECYCLE-004` observations on
the same failed B Attempt.

| Observation | `AUTH-001` | `AUTH-004` |
| --- | --- | --- |
| `LIFECYCLE-001` retry | second entry returned the original `N1 foreign trap attempt`; B `work_left` stayed 0 (no second debit); `compute_step_body_started` stayed 0 (no callback); A and B observations byte-identical to post-failure | identical behaviour; A stayed `active` with `work_initial 1`, `work_left 0` |
| `LIFECYCLE-002` no reset/reopen | `begin_attempt(33,0)` while active → `N1 trap request already issued`, observation unchanged; after close → same error, observation unchanged | same two rejections with the same unchanged observations |
| `LIFECYCLE-003` no counted owner | storage tuple `(0, 0, 0, 0)` in every snapshot; terminal `cleanup_spent 0`, `storage_peak 0` | identical |
| `LIFECYCLE-004` close and terminal record | `finish_closed()` → `Err(N1 foreign trap attempt)`; post-Drop `phase: closed`, `terminal_through: 1`, `cleanup_reserved: 0`, `first` preserved, `first_terminal`/`last_terminal` `work_spent 33`, `cleanup_spent 0`, `storage_peak 0` | `finish_closed()` → `Err(N1 foreign trap attempt)`; post-Drop `work_spent 33`, `cleanup_spent 0`, `storage_peak 0` |

The failed second-issuance error (`N1 trap request already issued`) and the poisoned Attempt's
sticky first error (`N1 foreign trap attempt`) are distinct and neither replaced the other; both
are preserved in the same observation record.

## 8. Account and terminal-state evidence

| Case | Population | Requested / remaining | Terminal |
| --- | --- | --- | --- |
| `SELECT-001` | one prepared Fixture, no Attempt | — | no account opened |
| `AUTH-001` | two Fixtures, two issuers, A unopened | B: 33 work / 0 storage → 0 work / 0 storage after the 32-unit entry debit | B closed with first error; `work_spent 33`, `cleanup_spent 0`, `storage_peak 0`; A never opened |
| `AUTH-004` | one Fixture, two issuers | A: 1 work / 0 storage; B: 33 work / 0 storage → 0 work after the 32-unit entry debit | B closed with first error (`work_spent 33`); A closed `Ok(())` with `work_spent 1`, `cleanup_spent 0`, `storage_peak 0` |

For both integrated negatives, `run_trap_custody` returned at
`issuer.require_attempt(attempt).map_err(...)` — before `admit_accounted` — so no admission,
Contract, callback, owner, candidate, seal, receipt, publication, downstream output, counted
storage, allocation or disposal occurred on the failing route. This is corroborated by the
observed `compute_step_body_started: 0`, the all-zero storage tuple, the all-zero terminal
`cleanup_spent`/`storage_peak`, and the absence of any returned receipt. The `close` helper's
`failure: Some(first)` path — not the successful receipt path — was taken in both cases.

## 9. Retained-object identities

Unchanged before and after execution, and again at packaging:

```text
b36d92fca336ea476b1326454667285d9d8ac08a6ed30582da0372fd531584aa  rust-trap-object.bin   (28,920)
b604ab3bc5d92f311e187954bed401291058399b691a6cf928c93411913b33a6  rust-compute-object.bin (61,219)
1c9a863981ec28467de4f1850ba797a6ad19652fb6613897d94ceae402d4fe42  compiler/tests/bed_038_n1_data/computational.bow
```

## 10. Validation evidence inherited from the preserved candidate

Not regenerated. The launch script asserted each recorded exit before running anything:

| Receipt | Exit | Substance |
| --- | --- | --- |
| `all-targets` | 0 | offline/locked all-target check under the pinned toolchain |
| `strict-clippy-comparison` | 0 | exact multiset equality across 6 complete structured messages; both strict commands exited 101 and the inherited strict lint failure is preserved, not relabelled |
| `tc001-source-guard-validation` | 0 | 276 scanned Rust files, 7 excluded fixtures/probes, 0 reviewed bounded aggregates |
| `tc001-compile-only` | 0 | probe OK on 1.80.0; `observed=affected`; explicit-type control rejected E0597 at the expected site |
| `legacy-pure-accepts_exact_limit` | 0 | pure retained-prefix control |
| `legacy-pure-rejects_limit_plus_one` | 0 | pure retained-prefix control |
| `legacy-pure-rejects_remaining_above_initial` | 0 | pure retained-prefix control |
| `auth-005` | 0 | `PASS AUTH-005-use-after-close`, E0382 at the intended second use, on tree `1a9362b5` |
| `ordinary-test-route-exclusion` | — | ordinary non-test metadata dependency listing excludes `trap_plan.rs` |
| `validation-whitespace` | 0 | incremental whitespace check |
| `wave-b-scoped-rustfmt` | 0 | focused rustfmt for changed Rust files |
| `candidate-clippy` / `baseline-clippy` | — | compared, not regenerated |

Toolchain recorded in `receipts/toolchain.log`: rustc 1.80.0 (`051478957 2024-07-21`),
cargo 1.80.0 (`376290515 2024-07-16`), rustfmt 1.7.0-stable, clippy 0.1.80, sysroot
`/tmp/rust-combined-1.80.0.56f9va/prefix`.

## 11. Evidence classes, kept distinct

- **Pure checks.** `issuer.require_attempt(&attempt_b)` in `AUTH-001` and `AUTH-004` is a pure
  identity comparison. It is separately observed evidence and is not the integrated entry.
- **Integrated execution.** `run_trap_custody` was executed against the authenticated retained
  oracle for both AUTH negatives. The 32-unit debit, the first error, the retry, the reissue
  rejections, the close and the post-Drop terminal record are executed observations.
- **Compile-time prevention.** `AUTH-005`'s use-after-close rejection is a compile-fail probe
  (E0382) inherited from the preserved candidate; it is metadata-only evidence.
- **Source-only conclusions.** `SELECT-001`'s "rejection precedes identity issuance and record
  construction" follows from the exact source ordering in `TrapRequest::new`; the runtime case
  proves the rejection and the zero-Attempt population, and the ordering itself is a source
  reading, not an instrumented observation. The "no admission/Contract/callback/…" census for
  the AUTH negatives is likewise a source-order consequence of returning at `require_attempt`,
  corroborated by the observed zero-valued fields.
- **Mutation sensitivity.** No mutation overlay was executed in this checkpoint. The
  discriminator is explicitly qualified source-only: removing the profile guard or the identity
  guard would invalidate the corresponding expected first error, while the later short-circuited
  `require_attempt` conjuncts are not killed by these controls. Record-pointer mismatch is
  expected to dominate the later Fixture/request/root/generation conjuncts; no claim is made that
  every conjunct executed.

## 12. Deferred and unexecuted subcases (no credit claimed)

- `SELECT-002` lowerer witness: the admitted fixed-root lowerer guard still requires a live
  admitted foreign Attempt and original custody population. Not run.
- `AUTH-002`, `AUTH-003`, `AUTH-006`: not run in this checkpoint.
- `AUTH-005` conditional numeric stale-generation subcase: still pending; only the compile-fail
  move probe is credited.
- `REP-001`–`REP-005`, `RESOURCE-001`–`RESOURCE-006`, `LEDGER-001`–`LEDGER-007`: not run.
- Wave 2 (`MIX-*`, `REPLAY-*`, `ABA-*`, `TOCTOU-*`, `PARTIAL-*`, `UNWIND-*`, `ACCOUNTING-*`,
  `THREAD-*`, `CONFIG-*`, `MUTATION-*`) and Wave 3 hardening: not run.
- The positive T2 route (`trap_plan_t2_positive_custody`) was not run; its remaining work was
  not reused or transferred.
- No `Send`/`Sync`, sanitizer, Miri, fuzzing, soak or property-testing evidence is claimed.

## 13. Environment limitations and adaptations

1. The standalone Rust installation is not contained in the archive. The contained, authenticated
   test executable was used through the supplied launch script. No toolchain was installed,
   rebuilt or substituted, so `rustc`/`cargo` were not invoked for this checkpoint's runtime work.
2. The archive was restored at the recorded absolute parent `/workspace/scratch/b96abd28c862/`
   directly, so no environment-only symlink was needed and no preserved receipt, script, staged
   index or repository source was modified to accommodate a different path.
3. `git write-tree` and `git status` refreshed the index's cached stat data, so the raw
   `.git/index` file SHA-256 moved from `e677945f…` to `e5e341be…` after authentication. The
   staged content identity is unchanged: `git write-tree` stayed `1a9362b5…`, the
   `git ls-files --stage -z` inventory stayed `66ebfbdd…`, and `git diff-index --cached` against
   the parent is empty. The raw-index digest therefore differs from the preservation-time value
   only by stat-cache bytes, not by staged content.
4. The commit was authored as `Codex <codex@openai.com>` to match the preserved history, supplied
   through `-c user.name`/`-c user.email` so that `.git/config` was not modified.
5. `receipts/runtime-capacity-{before,after}.log` record host filesystem availability only. They
   are not Bowfin counted storage and are not used as resource evidence.
6. No ChatGPT Library save was performed or is claimed; persistence for this handoff is the
   Hinoki Workspace, with the artifacts and exact identities reported here.

## 14. Confirmations

- The positive T2 route was **not** run.
- No source expansion, defect correction, restaging, new seam, public API, dependency, unsafe
  fabrication, generalized carrier or broader authority was introduced.
- No other campaign group, another Attempt population, another root, gate, product, carrier,
  replay, emitter, native entry, Stage N2/N3 was entered.
- No push, PR, merge, amend, rebase or GitHub comment was performed.
- The worktree and index are clean at `ade59fcb`.
