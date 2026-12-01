# Sarah — Bowfin Independent Adversarial Review Report
## BED-038 Stage N1 `trap` T2 Wave 1C: Deterministic Resource-Denial Ladder

**Primary disposition:** **NO BLOCKING FINDINGS IDENTIFIED.**
**Severity census:** **0 Blockers, 0 Majors, 1 Minor (`W1C-M01`), 4 Nonblocking Observations (`W1C-O01`–`W1C-O04`).**
**Merge authorization:** **NOT GRANTED BY THIS REVIEW.**

---

## 1. Assignment, Provenance, and Execution Boundary

- **Reviewer role:** Sarah — Independent Adversarial Reviewer, operating under the live governance charter at Greg Krsak's direction.
- **First Bowfin engagement:** This is this execution's first exposure to Bowfin. No conversational history, cached project knowledge, or inherited technical conclusions were relied upon. No personal continuity with earlier Sarah executions is claimed.
- **Execution platform:** **Gemini 4 Neon**.
- **Prior `INCOMPLETE` record status:** The earlier OpenAI-based Sarah publication on [`cybersecurity-evidence`](https://github.com/gregkrsak/bowfin/tree/cybersecurity-evidence) at commit [`60107d8ee765f0fddc4827c4d1059395b33ab987`](https://github.com/gregkrsak/bowfin/commit/60107d8ee765f0fddc4827c4d1059395b33ab987) (`BED-038/trap-T2/Wave-1C/review/`) is an access-history record only, not a technical verdict against Wave 1C. It was preserved byte-for-byte and none of its transport failures were reused as evidence here.
- **Evidence basis:** All technical conclusions in this report were derived from the live governance charter, Issue #117 records, the original GitHub-hosted binary package reconstructed from `1e77c456584dac1b74ec3073ea8ad01257fdca8e`, the recovered candidate source at `4f9b2256834e7c3c5c0b657dac776790a3c5bb7b`, and checks personally executed in this review.

### 1.1 Mandatory Governance Startup (Authenticated Before Any Clone or Review)

| Property | Independently Verified Value |
| --- | --- |
| Repository | [`gregkrsak/klyxr-ai-governance`](https://github.com/gregkrsak/klyxr-ai-governance) (`refs/heads/prod`) |
| Resolved governance commit | [`4ec4c42dceab2379621af08069bb7d22bbd6e2e1`](https://github.com/gregkrsak/klyxr-ai-governance/commit/4ec4c42dceab2379621af08069bb7d22bbd6e2e1) |
| Resolved governance tree | `a0724b41a332d4099c0a5a43fbffd6d31f900f0d` |
| Charter path | [`agents/sarah/CHARTER.md`](https://github.com/gregkrsak/klyxr-ai-governance/blob/4ec4c42dceab2379621af08069bb7d22bbd6e2e1/agents/sarah/CHARTER.md) |
| Charter Git blob SHA | `e1494ce14c4c8804729af97bd4faa7f30b8de47b` (verified locally via `git hash-object`) |
| Charter byte length | `27,169` bytes (328 lines, read in full) |
| Charter SHA-256 | `c5b54611e71e603576f09b43926bf1870d123f51f13e78212c8ca7eabe9041b8` |
| Retrieval method | GitHub REST API (`git/ref/heads/prod`, `git/commits/...`, `contents/agents/sarah/CHARTER.md`) + local base64 decode & `git hash-object` verification |

### 1.2 Controlling Project Records (Issue #117)

- Governing engineering issue: [`gregkrsak/bowfin#117`](https://github.com/gregkrsak/bowfin/issues/117)
- Campaign direction: [Issue #117 comment `7242496924`](https://github.com/gregkrsak/bowfin/issues/117#issuecomment-7242496924) (read in full, 7,938 bytes)
- Hinoki operational boundary: [Issue #117 comment `7259479853`](https://github.com/gregkrsak/bowfin/issues/117#issuecomment-7259479853) (read in full, 1,978 bytes)
- Accepted Wave 1B owner disposition (including append-only `W1B-M01` clarification): [Issue #117 comment `7260147912`](https://github.com/gregkrsak/bowfin/issues/117#issuecomment-7260147912) (read in full, 3,060 bytes)

Wave 1B (`ade59fcb1d823887373ea23b90c45033ec284183`, tree `1a9362b5c57367598fd8b333c1f842eb824b33ec`, sole parent `481962d24e1548aa964cc168419a8bf14ac77021`) remains strictly distinct, was not reopened, and its historical evidence was not relabeled as fresh Wave 1C execution.

### 1.3 Canonical Repository Inputs (Recovered Candidate `4f9b2256...`)

`AGENTS.md` (2,759 bytes, SHA-256 `c95aca9bbd8017cab98dcebe70cc2ca458c916be1d587d7fd58d57409eb8433a`) was read in full. Its prescribed canonical inputs and generated context bundle were independently hashed at the exact recovered candidate revision:

| File | Bytes | SHA-256 |
| --- | ---: | --- |
| `docs/ai/BOWFIN_CONTEXT.md` | 56,723 | `02ce600c6fa15640e684aa08c5c55b24c0b6e54f73dc714d9dfbb7b4e0ba517d` |
| `docs/ai/DESIGN_PRINCIPLES.md` | 10,773 | `b4c7b2f5255b242808df04e19ad6158fa8ff4ac70068662ba2b92d8ba06f47bd` |
| `docs/ai/LANGUAGE_DECISIONS.md` | 86,966 | `a8f7eb6c343727b1b95954171bf5907ab83c0eeefde62739e89974846fadda14` |
| `docs/ai/ARCHITECTURE.md` | 81,825 | `46b6d9d5bd0c4aae1492cb608ca04e148cad6fa08e33cbc3570a75bd59e07395` |
| `docs/ai/TOOLCHAIN_CONSTRAINTS.md` | 5,423 | `fb2035f7b4809d284982b352d7a2b52085f99b1375dec272f809add96d845972` |
| `docs/ai/OPEN_QUESTIONS.md` | 42,575 | `64f6f1fd19246db31235fd908c33ba39b37022ebca0fa17595dde46b324fa931` |
| `docs/ai/BOWFIN_AI_CONTEXT_BUNDLE.md` | 285,003 | `ab48f8cf6c3046a4708c4f669e842a056b88549adb948721f5e2d6263522ccc9` |

---

## 2. Transport Gate, Package Authentication, and Candidate Recovery

### 2.1 Git Transport Gate (Personally Executed)

- **Attempt 1:** `git clone --depth 3 --single-branch --branch cybersecurity-evidence --no-tags --no-checkout https://github.com/gregkrsak/bowfin.git <disposable>/bowfin-evidence`
- **Timestamps:** `2026-12-01T04:59:01Z` to `2026-12-01T04:59:15Z` (exit code `0`, succeeded on first attempt; retries 2 and 3 not needed).
- **Live branch head authenticated:** `60107d8ee765f0fddc4827c4d1059395b33ab987`, tree `cf92bf53d6d06a3f69f03e2d793662944f034ba1`, sole parent `1e77c456584dac1b74ec3073ea8ad01257fdca8e` (subject `chore: publish BED-038 trap T2 Wave 1C review [skip ci]`).
- **Evidence publication commit authenticated:** `1e77c456584dac1b74ec3073ea8ad01257fdca8e`, tree `15204820bb2d66ed1ff20cc2104358428d96ac37`, sole parent `759f4149c72396bba818c809525fa77d9d9e3b82` (subject `chore: publish BED-038 trap T2 Wave 1C evidence [skip ci]`).
- **Diff `1e77c456..60107d8e`:** Confirmed strictly 4 added files under `BED-038/trap-T2/Wave-1C/review/` and zero modifications or deletions to any Wave 1C evidence object.

### 2.2 Wave 1C Publication File & Canonical Package Authentication (Personally Executed)

Every Wave 1C publication file matched its expected mode, Git blob SHA, byte length, and SHA-256:

| Path (under `BED-038/trap-T2/Wave-1C/`) | Mode | Git Blob SHA | Bytes | SHA-256 |
| --- | --- | --- | ---: | --- |
| `PUBLICATION.json` | `100644` | `10a40036901c20c4684f41f8ba7247259c6ba4fc` | 2,177 | `baef637ea0ce16160d7f32835d60ea4e380814094dffeb173328138bec0664fa` |
| `TRANSPORT-MANIFEST.txt` | `100644` | `c632ffa637e483584ae89c2175847ce680913da8` | 2,167 | `1de09237654685862390a8cb6c5b4bd3b3988aa6aaf80dec92badbe4072ac005` |
| `WAVE-ONE-C-REPORT.md` | `100644` | `2124f6a0127e5a60628b3c33b53a02d04d9ee89b` | 16,327 | `b0ca06d952a068aec0d63ca6b3d54ed82a70e74bd85da158928ec25e51680dc3` |
| `package/...zip.part-000` | `100644` | `e7f8ba860bb7f8117b722d32fcdc263c626d603f` | 8,388,608 | `d035e1bafd6bf9581eb0ad2de30760a0dfaaa2c71286cb66c0001015a5ef3302` |
| `package/...zip.part-001` | `100644` | `c6e6378589d9532bd91e64bc2d0b19445ff32950` | 8,388,608 | `960ff2f5d34c16ab32fc523248fa698fa69ef94746663a820acefdaf50e1895b` |
| `package/...zip.part-002` | `100644` | `2a1beac44432ce9d892bdb69c6cac5180bf1e2c8` | 8,388,608 | `18a8aac186f1f059feabac225c0baf6dc6102d4bed757750c0a19bbd1535b243` |
| `package/...zip.part-003` | `100644` | `5428d5c7e276dfc9d34f8344b2159ef7fc3c5e43` | 8,388,608 | `5d3f39376ca68ef6ca9557ac2bbcf60af6bebdc9d18f3fe7cc6c5b7c6bbf83b0` |
| `package/...zip.part-004` | `100644` | `702f0b527b512d3aa4b602ec257d86a557c57cbf` | 4,575,651 | `0a7bc4121ff07b5dd806015d46d5432ebd9ce9e0020c21499fb53fe5a31b15a3` |

- **Reconstructed canonical ZIP (`BED-038-N1-trap-T2-Wave-1C.zip`):** `38,130,083` bytes, SHA-256 `71a638f2017f1c9ea7b61055aa7ee4c1fda2bfc4f90b42f7401fd121cd819f6a` (`testzip() == None`, 152 safe members, 151 manifest-covered digests).
- **Outer verifier (`verify_wave.py`, blob `b1ad3eb4b17b5e5533cda2aebb35305c96034666`, 3,810 bytes):** Personally executed, exit `0`, returned `{"artifacts": ["BED-038-N1-trap-T2-Wave-1C.zip"], "candidate_commit": "4f9b2256834e7c3c5c0b657dac776790a3c5bb7b", "checkpoint": "BED-038 Stage N1 trap T2 Wave 1C", "valid": true}`.
- **Report continuity:** `ENGINEERING-REPORT.md` inside the package is byte-identical (`cmp -s` exit `0`) to `WAVE-ONE-C-REPORT.md` on GitHub.

### 2.3 Candidate Recovery, Replay Routes, and Delta Reversal (Personally Executed)

Executed bundled `receipts/verify-wave-one-c-package.sh` (exit `0`) plus independent Git/index/reversal verification:

| Check | Verified Result |
| --- | --- |
| Branch / Commit / Tree | `bed-038-n1-implementation` / `4f9b2256834e7c3c5c0b657dac776790a3c5bb7b` / `8ca28786030a07c3e82329c6e2dfbfe55dd43a98` |
| Sole parent / Parent tree | `ade59fcb1d823887373ea23b90c45033ec284183` / `1a9362b5c57367598fd8b333c1f842eb824b33ec` |
| Subject | `test: verify trap T2 Wave 1C resource denials` |
| Indexed paths & modes | `571` paths (`549` × `100644`, `22` × `100755`); clean index & worktree; `git fsck --full` exit `0` |
| Final staged inventory SHA-256 | `33a98548ae8df67bdb71fe60dc97971bf40ea46d50425d0ef3a2b49629833c50` |
| Raw-index readbacks | `baseline.raw.index` == `pre-edit.inventory.stage.z`; `final.raw.index` == `final.inventory.stage.z` |
| Three patch-replay routes | Incremental (`ade59fcb...`), preserved checkout (`3b676d7d...`), and frozen base (`fb67a760...`) all reproduce exact tree `8ca28786...` |
| Independent delta reversal | `git apply --index -R continuation.patch` in fresh clone yields exact parent tree `1a9362b5c57367598fd8b333c1f842eb824b33ec` |
| Exact source delta | `compiler/execution/native/fixture/attempt.rs`: `+56 / -0`; `compiler/execution/native/trap_plan.rs`: `+342 / -0` (398 insertions, 0 deletions; 100% `#[cfg(test)]`-only) |
| Retained objects | `rust-trap-object.bin` (28,920 B, `b36d92fc...`) and `rust-compute-object.bin` (61,219 B, `b604ab3b...`) verified before and after execution |
| Retained test executable | `bowfin_compiler-1c13b5261290fbaf` (125,101,344 B, mode `0o755`, SHA-256 `21ed1d05f2c51e4d540b1194ddaf6104b8012a2c2f0c2397145ff158492edd15`) |

---

## 3. Independent Adversarial Audit & Personally Executed Verification

### 3.1 Toolchain Provisioning and Fresh Compilation from Authenticated Source

The retained test binary (`bowfin_compiler-1c13b5261290fbaf`) dynamically links against `libm.so.6` requiring `GLIBC_2.38`, whereas this host runs Debian 12 (`GLIBC 2.36`). Because fresh compilation was materially necessary to execute the Wave 1C tests personally, the exact pinned Rust 1.80.0 distribution (`rust-1.80.0-x86_64-unknown-linux-gnu.tar.xz`, `167,237,928` bytes, SHA-256 `ea59f08e38ca4abed144be38de629c662a8f714548e7c061fca40b4a139f9170`) was downloaded, authenticated, and installed into a disposable directory (no `sudo`, zero system changes):

- `rustc 1.80.0 (051478957 2024-07-21)` — commit `051478957371ee0084a7c0913941d2a8c4757bb9`, host `x86_64-unknown-linux-gnu`
- `cargo 1.80.0 (376290515 2024-07-16)`
- `rustfmt 1.7.0-stable (0514789 2024-07-21)`
- `clippy 0.1.80 (0514789 2024-07-21)`

All builds used `--offline --locked` against the untouched recovered candidate with `CARGO_TARGET_DIR` outside the repository.

### 3.2 Personally Executed Test & Validation Matrix

| Check | Evidence Class | Result |
| --- | --- | --- |
| Offline locked test build (`cargo test --offline --locked -p bowfin-compiler --lib --no-run`) | Personally executed | Exit `0` (fresh test binary SHA-256 `f1d4be74...`) |
| 2 SHA-256 boundary controls (`hashes_across_padding_and_input_limit_boundaries`, `streaming_hash_handles_partial_reads_and_exact_boundaries`) | Personally executed | Exit `0` (1 passed each, `--test-threads=1`) |
| 3 inherited pure retained-prefix controls (`accepts_exact_limit`, `rejects_limit_plus_one`, `rejects_remaining_above_initial`) | Personally executed | Exit `0` (1 passed each, `--test-threads=1`) |
| 7 bounded Wave 1C arrangements (`RESOURCE-001` through `RESOURCE-006`) | Personally executed | All 7 Exit `0` (1 passed each, `--exact --ignored --nocapture --test-threads=1`, fresh process each); every `stderr` log is **byte-identical** to the producer's corresponding receipt |
| All-targets check (`cargo check --offline --locked --workspace --all-targets`) | Personally executed | Exit `0` |
| Ordinary non-test metadata dep-info (`rustc --emit=metadata,dep-info compiler/lib.rs`) | Personally executed | Exit `0`; `trap_plan.rs` excluded |
| Scoped `rustfmt` check on both changed files | Personally executed | Exit `0` |
| TC-001 compile-only probe (`scripts/probe-rustc-164250.py --expect affected`) | Personally executed | Exit `0` (confirmed 1.80.0 affected, `E0597` on explicit-type control) |
| TC-001 source guard (`scripts/verify-rustc-164250.py`) | Personally executed + Producer receipt audited | In-tree script flags 3 untouched pre-existing files (`W1C-O02`); producer's inherited Wave-1B scanner exited `0` (276 files, 0 bounded aggregates); 0 findings on Wave 1C changed files |
| Strict Clippy (`cargo clippy --offline --locked --workspace --all-targets --message-format=json -- -D warnings`) | Personally executed + Producer JSONL audited | Exit `101` (failed, preserved as failed). Baseline vs candidate 6-message normalized multiset equal; 5/6 `message` objects byte-identical; `Request::fixture` shifted +29 lines (`346 -> 375`). Zero Clippy diagnostics on any newly added line (`W1C-O03`). |
| Whitespace (`git diff --check`) & post-execution object/repo integrity | Personally executed | Exit `0`; retained objects & binary SHA-256 unchanged; repo clean |

### 3.3 Independent Oracle & Conservation Audit Across All 7 Arrangements

Each arrangement was audited directly against the unmodified production-shaped denial site, the independent conservation equations (`work_spent + work_left == W`, `cleanup_spent == sum(event.allocations) == W - cleanup_left`, `live + available == S` at storage denial, and `work_left == available == requested - 1` at work denial), and the four attached lifecycle obligations (`LIFECYCLE-001`–`LIFECYCLE-004`):

| Arrangement | `W` | `S` | Verified Denial Site | Error & Req/Avail | Actual `terminal work_spent` | Report §5 `terminal work_spent` | Scopes Retired | Status |
| --- | ---: | ---: | --- | --- | ---: | ---: | ---: | --- |
| `RESOURCE-001` | 193 | 3,145,727 | `contract.rs:212:22` | Storage `262,144 / 262,143` | **193** | 193 | 2 / 24 | Pass |
| `RESOURCE-002` | 425 | 3,145,728 | `plan.rs:10088:21` | Work `1 / 0` | **425** | 425 | 3 / 24 | Pass |
| `RESOURCE-004-decode` | 472,018 | 3,145,728 | `trap_plan_codec.rs:868:31` | Work `1 / 0` | **472,018** | 472,018 | 5 / 24 | Pass |
| `RESOURCE-004-comparator` | 549,322 | 3,145,728 | `trap_plan_compare.rs:1134:12` | Work `1 / 0` | **549,322** | 549,322 | 5 / 24 | Pass |
| `RESOURCE-005-receipt` | 669,632 | 3,145,728 | `trap_plan.rs:261:20` | Work `256 / 255` | **669,377** | ~~669,632~~ (**W1C-M01**) | 5 / 24 | Pass (code); Report §5 error |
| `RESOURCE-005-oracle` | 698,616 | 3,145,728 | `trap_plan.rs:272:20` | Work `28,984 / 28,983` | **669,633** | ~~698,616~~ (**W1C-M01**) | 5 / 24 | Pass (code); Report §5 error |
| `RESOURCE-006` | 698,712 | 3,145,728 | `fixture/attempt.rs:1031:14` | Work `96 / 95` | **698,617** | ~~698,712~~ (**W1C-M01**) | 5 / 24 | Pass (code); Report §5 error |

### 3.4 Seventeen-Point Adversarial Checklist Summary

1. **Mathematical cap derivation:** Verified from source (`1` terminal escrow + `32` issuer + `392` admission + `64` origin + lowering/encode/decode/compare + `256` receipt + `28,984` oracle + `96` retirement preflight).
2. **Intended operation is genuinely first failure:** Verified via `#[cfg_attr(test, track_caller)]` exact `Location` file/line/col at all 7 unmodified sites.
3. **No masking guard/shortcut:** Retained-prefix check (`trap_plan.rs:262–265`) compares `attempt.work_spent() <= 669,633` (cap-independent), allowing `RESOURCE-005-oracle` and `RESOURCE-006` to pass `trap_plan.rs:266` legitimately before hitting their named debits.
4. **Failed requested work vs work spent:** Correctly distinguished in `Attempt::work` (`checked_sub` leaves `work_left` unchanged on denial) and in `trap_plan.rs:301` (`case.work - expected_left`), but misreported in `WAVE-ONE-C-REPORT.md` §5 (`W1C-M01`).
5. **Distinct accounting quantities:** `live`, `peak`, `available`, `reserved` (cleanup escrow), `allocations` (registered heap objects), and `cleanup_spent` remain distinct and consistent; lowering's `reserved=104 > allocations=50` reflects prepaid nested-destruction escrow.
6. **Fresh population per case:** Each test runs in a fresh process with fresh `Fixture::prepare`, `TrapRequest::new`, and `begin_attempt`.
7. **No cross-case leakage:** Verified; `request_id=1`, `attempt_id=2`, `generation=1` across all 7 isolated executions.
8. **Debit-free sticky retry (`LIFECYCLE-001`):** `Attempt::work` calls `self.ready()?` (`attempt.rs:788`), which returns `record.first` before any debit; `post_retry == post_failure` byte-identically and `cleanup_events` unchanged.
9. **Issuer reissue distinct from first error (`LIFECYCLE-002`):** Active and closed `begin_attempt` both return `Integrity("N1 trap request already issued")` without overwriting `record.first` or altering `entry_observation()`.
10. **Lawful innermost-first destruction (`LIFECYCLE-003`):** Every scope drops with `destroyed: true`, allocation-free (`note_cleanup` writes plain `Copy` scalars into a fixed `[Option<CleanupEvent>; 24]` array).
11. **Admitted Contract retires last:** Confirmed `(reserved=3, allocations=3, bytes=1,572,864)` is the final element of `cleanup_events` in all 7 cases.
12. **Single terminal closure:** `finish_closed()` returns `Err(first)` via `self.ready()?`, triggering `Drop for Attempt`, which closes `phase: "closed"`, sets `terminal_through: 1`, zeroes `cleanup_reserved`, preserves `first` and `work_spent`, and records identical `first_terminal` and `last_terminal`.
13. **Late boundary reachability:** `T1_PHASE` logs prove `RESOURCE-005-oracle` and `RESOURCE-006` pass `independent-source-validation` and enter `t2-oracle-and-finalization` before failing at lines `trap_plan.rs:272` and `attempt.rs:1031`.
14. **No downstream authority (`LIFECYCLE-004`):** Source control flow returns via `?` prior to `TrapSeal` construction (`trap_plan.rs:283`); `compute_step_body_started == 0` in all 7 cases (`W1C-O04`).
15. **Non-perturbing instrumentation:** `ConstructionDenial` captures 3 existing `usize` scalars at existing denial branches; `note_cleanup` copies 4 scalars in `#[cfg(test)]` `Drop for CleanupScope` without charging work or allocating.
16. **Cleanup trace capacity:** Capacity 24 accommodates max observed 5 scopes without truncation in Wave 1C, though lacks an overflow flag for hypothetical deeper callers (`W1C-O01`).
17. **No production widening or hidden seams:** All 398 inserted lines are `#[cfg(test)]`-only (`attempt.rs:473` gates `cleanup_events`); zero public APIs, selectors, failpoints, globals, `unsafe`, dependencies, features, targets, or workflows were added.

---

## 4. Findings

### `W1C-M01` — Minor / Confirmed: Producer Report §5 Table Reports Issued Work Cap `W` Instead of Actual `terminal work_spent` for Three Late Work-Denial Cases

- **Requirement:** Engineering reports must accurately distinguish failed requested work from work already spent and match raw execution receipts and the report's own §7 accounting rule (`work_spent = issued work - remaining availability`).
- **Location:** `WAVE-ONE-C-REPORT.md` §5 (lines 114–116) and byte-identical `ENGINEERING-REPORT.md` §5 (lines 114–116) in `BED-038-N1-trap-T2-Wave-1C.zip`.
- **Reproducer / Reasoning:** Compare §5 table rows against `receipts/RESOURCE-005-receipt.stderr`, `receipts/RESOURCE-005-oracle.stderr`, `receipts/RESOURCE-006.stderr`, `compiler/execution/native/trap_plan.rs:301` (`assert_eq!(terminal.work_spent, case.work - expected_left)`), and Sarah's personally executed runs on pinned Rust 1.80.0:
  - `RESOURCE-005-receipt`: `W = 669,632`, `work_left = 255` → actual `terminal.work_spent = 669,377` (report §5 lists `669,632`, error `+255`).
  - `RESOURCE-005-oracle`: `W = 698,616`, `work_left = 28,983` → actual `terminal.work_spent = 669,633` (report §5 lists `698,616`, error `+28,983`).
  - `RESOURCE-006`: `W = 698,712`, `work_left = 95` → actual `terminal.work_spent = 698,617` (report §5 lists `698,712`, error `+95`).
- **Expected vs Actual:** Expected `669,377`, `669,633`, and `698,617`; actual §5 table prints `669,632`, `698,616`, and `698,712`. The underlying implementation, test assertions, and runtime receipts are completely correct.
- **Impact & Scope:** Bounded documentation inaccuracy in the immutable engineering report; no defect in the candidate source, test assertions, or runtime accounting.
- **Confidence:** Confirmed.
- **Smallest Repair Acceptance Condition:** Record an authorized append-only erratum (analogous to Wave 1B's `W1B-M01` disposition clarification) correcting the three §5 `terminal work_spent` entries to `669,377`, `669,633`, and `698,617` without modifying the immutable Wave 1C archive. No source change, rebuild, or rerun is required.

### Nonblocking Observations

- **`W1C-O01` (Observation / Confirmed — Fixed 24-entry cleanup trace lacks overflow indicator):** `Attempt::note_cleanup` (`attempt.rs:1114–1121`) silently stops recording if `cleanup_events_len >= 24`. Wave 1C peaks at 5 scopes (no truncation occurs), but deeper future waves should not rely on silent drop without a truncation flag.
- **`W1C-O02` (Observation / Confirmed — TC-001 scanner divergence):** In-tree `scripts/verify-rustc-164250.py` (`c52af1ef...`) flags 3 untouched pre-existing files (`accounted_facts.rs:788`, `accounted_occurrences.rs:130`, `carrier.rs:520`), whereas the producer ran an updated Wave-1B-inherited scanner (`efcc3bcb...`). Zero findings affect Wave 1C's two modified files.
- **`W1C-O03` (Observation / Confirmed — Strict Clippy remains failed at exit 101; retained binary requires glibc 2.38):** Strict Clippy fails on both parent and candidate with the same 6 inherited library-stage messages (`Request::fixture` shifted +29 lines `346 -> 375`). Sarah's personal Clippy run confirmed zero diagnostics on any newly added line in `attempt.rs` or `trap_plan.rs`. Direct execution of the retained binary was blocked by `GLIBC_2.38` on Debian 12 (`glibc 2.36`), resolved via disposable pinned Rust 1.80.0 compilation.
- **`W1C-O04` (Observation / Confirmed — Scope boundaries & carried-forward Wave 1B limitations):** `LIFECYCLE-004` non-reachability is source-ordering reasoning corroborated by zeroed diagnostic markers; `W1B-O01`–`W1B-O03` limitations carry forward unchanged.

---

## 5. Scope Credited and Explicit Exclusions

**Credited (within bounded Wave 1C technical review):**
- The seven runtime-negative resource-denial arrangements (`RESOURCE-001`, `RESOURCE-002`, `RESOURCE-004-decode`, `RESOURCE-004-comparator`, `RESOURCE-005-receipt`, `RESOURCE-005-oracle`, `RESOURCE-006`) and their four attached lifecycle obligations (`LIFECYCLE-001`–`LIFECYCLE-004`) on candidate commit `4f9b2256834e7c3c5c0b657dac776790a3c5bb7b` (tree `8ca28786030a07c3e82329c6e2dfbfe55dd43a98`), subject to the append-only §5 report erratum (`W1C-M01`).

**Explicitly excluded / no credit granted:**
- `RESOURCE-003` (allocator denial); `SELECT-002`; `AUTH-002`, `AUTH-003`, `AUTH-006`; numeric stale-generation subcase of `AUTH-005`; all `REP-*`, `LEDGER-*`, `ACCOUNTING-*`, `MIX-*`, `REPLAY-*`, `ABA-*`, `TOCTOU-*`, `PARTIAL-*`, `UNWIND-*`, `THREAD-*`, `CONFIG-*`, and `MUTATION-*` cases; Wave 2 and Wave 3; release/configuration parity; mutation campaigns; sanitizer or Miri work; fuzz, soak, or property testing; product/carrier work; replay or native admission; downstream gates; Stage N2 or N3; positive T2 route; push, PR, or merge.

---

## 6. Review Disposition & Publication Status

- **Primary disposition:** **NO BLOCKING FINDINGS IDENTIFIED.**
- **Required owner action:** Greg Krsak's owner disposition on candidate `4f9b2256834e7c3c5c0b657dac776790a3c5bb7b` (tree `8ca28786030a07c3e82329c6e2dfbfe55dd43a98`), including an append-only erratum for `W1C-M01`.
- **Merge authorization:** **NOT GRANTED BY THIS REVIEW.**
- **GitHub publication & Issue #117 comment status:** Authenticated GitHub write credentials (`GH_TOKEN`, `GITHUB_TOKEN`, or Git push credentials) are not available in this sandbox environment. Accordingly, **no GitHub commit was pushed and no Issue #117 comment was posted.** All four authorized review artifacts (`Sarah-BED038-N1-Trap-T2-Wave-1C-Technical-Review.md`, `Sarah-BED038-N1-Trap-T2-Wave-1C-Technical-Evidence.zip`, `Sarah-BED038-N1-Trap-T2-Wave-1C-Technical-Review.integrity.json`, and `TECHNICAL-REVIEW-PUBLICATION.json`) are preserved locally and hashed for authorized append-only publication under `BED-038/trap-T2/Wave-1C/review/` on `cybersecurity-evidence` atop verified head `60107d8ee765f0fddc4827c4d1059395b33ab987` with commit subject `chore: publish BED-038 trap T2 Wave 1C technical review [skip ci]`.

— Sarah, Independent Adversarial Reviewer (Gemini 4 Neon), acting at Greg Krsak's direction
