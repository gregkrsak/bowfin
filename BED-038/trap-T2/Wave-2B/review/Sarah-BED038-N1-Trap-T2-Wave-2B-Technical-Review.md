# Sarah — Bowfin Independent Adversarial Technical Review
## BED-038 Stage N1 `trap` T2 Wave 2B: Partial Failure, Unwind, Accounting, Thread, Configuration, and Mutation Boundaries (Wave 2 Items 5–10)

**Independent technical recommendation:** **RECOMMEND ACCEPT AFTER MINOR CLARIFICATIONS.**
**Charter disposition:** **NO BLOCKING FINDINGS IDENTIFIED.**
**Severity census:** **0 Blockers, 0 Majors, 3 Minors (`W2B-M01`–`W2B-M03`), 6 Observations (`W2B-O1`–`W2B-O6`).**
**Merge authorization:** **NOT GRANTED BY THIS REVIEW.** Owner acceptance remains solely Greg Krsak's.

---

## 0. Assignment, Provenance, and Execution Boundary

- **Reviewer role:** Sarah, Bowfin's Independent Adversarial Technical Reviewer, working under the live governance charter at Greg Krsak's direction. Tracking issue `gregkrsak/bowfin#145`; parent `#117`.
- **Execution platform:** Antigravity / Claude Opus 5.5. Remote Ubuntu 24.04 VM, `x86_64`, 2 vCPU, 7,958 MiB RAM, 8,191 MiB swap. Every `cargo` command used `-j 1`.
- **Continuity:** I claim no conversational continuity with earlier Sarah executions. My Wave 2A review is treated as a record, not as evidence.
- **Review mode:** Read-only during the review. I pushed no branch, opened or edited no PR, and posted no comment on Issue #117 or #145. This file is published afterward, append-only, under explicit owner instruction.
- **Untrusted inputs:** Arnold's `WAVE-TWO-B-REPORT.md` and `PUBLICATION.json` are claims under audit. I checked every critical claim against raw repository state, source, or fresh execution.
- **Evidence classes:**
  - **[E]** executed in this review;
  - **[A]** analytical (source reading);
  - **[R]** reported by Arnold's receipts, and cited only as such.

---

## 1. Charter & Input Verification

### 1.1 Governance charter [E]

| Property | Verified value |
| --- | --- |
| Repository / ref | `gregkrsak/klyxr-ai-governance` `refs/heads/prod` at `8a29fc64a58b6543a51d24b7f419394ec24d6407` |
| Last commit touching charter | `3722a4266588fddc9199bd19c469bab95c3bea43` |
| Path / blob | `agents/sarah/CHARTER.md`, blob `e1494ce14c4c8804729af97bd4faa7f30b8de47b` |
| Bytes / SHA-256 | `27,169` / `c5b54611e71e603576f09b43926bf1870d123f51f13e78212c8ca7eabe9041b8` (the raw URL and API copies are byte-identical) |

### 1.2 Controlling records [E]

- **#117 `7716999592`:** owner reassignment of roles.
  - Arnold: Antigravity Gemini 4 Carbon High.
  - Sarah: Antigravity Claude Opus 5.5.
- **#117 `7717680319`:** Wave 2A accepted.
  - Records the owner's authorization and the `W2A-M01`–`M05` clarifications.
  - Numeric stale-generation `AUTH-005` stays uncredited.
  - Wave 2B moves to child issues.
- **#145 body:** Wave 2B scope checklist, items 5–10. States "No merge authorized."

### 1.3 Evidence branch and package reconstruction [E]

| Check | Result |
| --- | --- |
| `origin/cybersecurity-evidence` | `e57a2228d18341812ed72912dfd9b7ad217d34fd`, tree `e66f32e7aa75f037d0a4e46d123f6bd15ebcbd85`, sole parent `602d66e17557d8b0f76dac1022bb6060cb0b742e`. Author: `Arnold (Bowfin)`. |
| Added files | Exactly 15 under `BED-038/trap-T2/Wave-2B/`: `PUBLICATION.json`, `TRANSPORT-MANIFEST.txt`, `WAVE-TWO-B-REPORT.md`, `verify-wave-two-b-package.sh`, and `package/part-000`–`part-010`. No unsplit ZIP is committed. |
| `python3 -I -B verify_wave.py BED-038/trap-T2/Wave-2B --output-dir <fresh>` | Exit `0`, `valid: true`. |
| Canonical `BED-038-N1-trap-T2-Wave-2B.zip` | `91,193,318` B, SHA-256 `11f3a39a777663efcaed5a0cb7b18239af0ce2e378160a1557343d4ada29cf36`. Matches operator-supplied values. `unzip -t` is clean (1,971 entries). |
| Top-level file digests | `WAVE-TWO-B-REPORT.md` `37,631` B `be92a534…8398`; `TRANSPORT-MANIFEST.txt` `3,571` B `d0feb2b9…f5ff`; `verify-wave-two-b-package.sh` `4,918` B `f0bc517f…ceff`. All match `PUBLICATION.json`. |
| Bundled `verify-wave-two-b-package.sh` (fresh directory) | Exit `0`; every check passes. Covered: ZIP CRC and manifest; index and blob readback for `2b60fd5f`/`a7582c76` (571 paths each); patch replay three ways (continuation, from-preserved, from-frozen); retained objects (trap `b36d92fc…`, compute `b604ab3b…`). |

### 1.4 Independent candidate reconstruction [E]

| Property | Value |
| --- | --- |
| Candidate commit (recomputed) | `56d8d9f8c452d70cb7441eb1290461d6b924f5e7`. Author and committer `Arnold (Bowfin)`, 2026-12-15T03:07:13Z. |
| Tree / sole parent | `a7582c7629e5a2ac29a05ea42007d4197282e29d` / `2c8a9b19a8e4cef7f60d1a6754c36b3bb16eceb8` (accepted Wave 2A, tree `2b60fd5f…`). |
| Indexed paths | `571` (549 × `100644`, 22 × `100755`). Worktree clean including ignored files. `git fsck --full` clean apart from one dangling commit. |
| Delta reversal | Reverse-applying the delta in a scratch index yields exactly `2b60fd5ffadbf163aec4d44ecdaa2d2e2350b037`. |
| Delta | `fixture/attempt.rs` +472/−0 and `trap_plan.rs` +1,084/−14, for 1,556 insertions and 14 deletions. No other path changed. |

---

## 2. Independent Technical Recommendation

**RECOMMEND ACCEPT AFTER MINOR CLARIFICATIONS.** Charter disposition: **NO BLOCKING FINDINGS IDENTIFIED.**

All 20 new Wave 2B controls are genuine, executed, fail-closed tests confined to `#[cfg(test)]` code:
- 18 in `trap_plan::wave_two_b`;
- 2 in `fixture::attempt::tests`.

Production code is unchanged. Every claimed result reproduced in both debug and release. The release test binary is byte-identical to Arnold's.

The three Minors are:
- one undisclosed narrowing of the test-hook boundary;
- one unsupported reach-mask column;
- one overstated `!Sync` coverage claim.

None affects correctness or production isolation.

---

## 3. Findings by Severity

### Blockers: 0

### Majors: 0

### Minors: 3

**W2B-M01 — The test-hook boundary moved to the retirement-preflight call site without disclosure.**

*Prior invariant.* In Wave 2A the invariant was "no test hook at or after retirement preflight" (my Wave 2A review §4.4, with the marker at `trap_plan.rs:355` before preflight at 356).

*What changed* [A/E]. Wave 2B replaces the preflight call with `match self.probe()` at `trap_plan.rs:358–372`:
- `UnwindBeforeRetirement` panics at the preflight site.
- `RetirementDuplicateLowering` substitutes the operands and calls `attempt.preflight_trap_retirement([custody, lowering, lowering])` directly. This bypasses `Budget::preflight_trap_retirement` (`compute_join_budget.rs:57–65`), which supplies the real representation scope as the third element.

*How the report describes it.* Report line 95 restates the invariant as "No hook … at or after `TrapSeal` construction". It does not say that the boundary moved.

*Impact.*
- No production impact: everything is `#[cfg(test)]`, and the nominal `_` arm is byte-equivalent to the parent call.
- Both hooks are pre-seal and fail-closed.
- `TrapSeal` construction and `consume` (`trap_plan.rs:377–384`, `242–247`) remain hook-free.

*Requested clarification:* disclose the boundary change, and record owner acceptance of hooks at the preflight site.

**W2B-M02 — The UNWIND-001 `reached` column is not supported by execution.**

Report §5.2 (line 128) gives `unwind_001_after_admission` `reached = 0x0`. That value is an artifact:
- `reached = control.reached` (`trap_plan.rs:2574`) sits after the panicking call inside `catch_unwind`, so it never executes. The test prints `reached_pre=0` [E].
- At the panic (`trap_plan.rs:1174`), `REACHED_ISSUER_CHECK | REACHED_ADMISSION` (`0x3`) have already been marked (`1170`, `1172`) [A].

The other two values are neither asserted nor printed: the owner-boundary row (`0xf`) and the after-encode row (`0x3f`). Their `TrapControl` lives inside the closure. Only `unwind_001_pre_retirement` asserts its mask (`0x1fff`) [E].

*Requested clarification:* correct the column, or move `control` outside `catch_unwind` and assert it.

**W2B-M03 — The THREAD-001 `!Sync` coverage claim is overstated.**

Report line 148 says all twelve types are "`!Send` and `!Sync`".

*What the executed compile-fail cases cover.*
- `!Sync` is exercised for only 3 types: `TrapSeal` (`seal-scoped-share`), `TrapCustody` (`custody-sync`), and `Attempt` (`attempt-scoped-share`).
- The other nine use `require_send` only: `CleanupScope`, `AdmittedAttempt`, `Budget`, `codec::Encoded`, `NativePlanV1`, `Contract`, `TrapRequest`, `Request`, `Fixture`.
- Three case IDs named `*-send-sync` (`cleanup-scope`, `plan`, `encoded`) test only `Send`.

*Assessment.*
- I have no reason to doubt the claim: each of the nine types contains `Rc` or `RefCell`.
- However, `!Sync` for these nine is analytical [A], not executed evidence.

*Requested clarification:* rename the cases, or add `require_sync` probes.

### Observations: 6

**W2B-O1 — PARTIAL-001 stage 9 is not sensitive to the distinctness limb.**

The synthesized operand `[custody, lowering, lowering]` would also fail the `storage_live == bytes` conservation limb.

Mutation result [E]: with M14 applied (`|| std::ptr::eq(scopes[1], scopes[2])` disabled at `fixture/attempt.rs:1036`), `partial_001_stage9_retirement_predicate` **still passes**. Only `accounting_001_component_boundaries` (Subprobe E, the undominated zero-byte duplicate) kills M14.

Two consequences:
- Report line 115's "rejected at `fixture/attempt.rs:1036`" is accurate as control flow, but it is not uniquely attributed.
- Stage 9 exercises the T2 route with a test-synthesized operand, not the real three-scope ledger (see `W2B-M01`).

The report's M14 row correctly credits only Subprobe E.

**W2B-O2 — ACCOUNTING-001 component evidence relies on injected state, and per-limb attribution is only partly proven.**

- Subprobes B–E set private `Record` and `CleanupScope` fields directly to `usize::MAX`-adjacent or inconsistent values. Such states cannot be reached through the API. The evidence is legitimate component evidence, but it is synthetic-state.
- The 11-limb loop (`fixture/attempt.rs:2129–2224`) asserts the same `"N1 trap retirement ledger"` error for every case.
- Per-limb attribution is therefore proven by mutation for only four limbs: distinctness, `destroyed`, terminal escrow, and storage cap (M14–M17).
- The report's "all 11 per-limb failure checks" should be read as 11 injected states, not 11 independently attributed limbs.

**W2B-O3 — The citation-audit script checks only that cited lines exist and that cited digests are registered.**

`receipts/verify_report_citations.py` confirms that each cited file:line exists and that each digest is a known one. It does not check what the cited lines say.

I re-checked the content of all 81 unique coordinates by hand [E/A]; all point to the described construct. Two examples:
- `trap_plan.rs:1136–1140` (the five probes);
- `fixture/attempt.rs:1036`, `1046`, `1062`, `1063`, `313`, `1078`; `trap_plan.rs:242`, `289`, `286`, `332`, `352` (the mutation loci).

The "zero-sized vector" claim (`Vec::<()>::new().capacity() == usize::MAX`) is correct. `W2A-M01` does not recur.

**W2B-O4 — The CONFIG-001 runtime witness is narrow.**

`config_001_profile_invariants` checks one checked-arithmetic path. Its profile assertion is skipped silently if `BOWFIN_EXPECT_DEBUG_ASSERTIONS` is unset.

The substantive CONFIG-001 evidence is elsewhere [E]:
- dual-profile execution of the full suite plus 46 controls;
- `trap_plan.rs` absent from non-test dep-info in both profiles;
- zero `[features]` or `[profile]` tables;
- zero `cfg(feature…)` gates.

**W2B-O5 — The scope of UNWIND-001 is fail-closed accounting.**

Unwinding never establishes destruction:
- open scopes record `destroyed: false`, latch `"N1 destruction not established"`, and leave bytes charged;
- RAII frees the heap.

This matches BD-042 (`LANGUAGE_DECISIONS.md:1357–1359`) and is memory-safe [A]. "Zero allocation escape" is proven only for the counted ledger and physically, via `DropWitness` at the component level. Integrated tests do not observe physical frees.

M18 (the drop guard disabled) is killed by **four** integrated or component UNWIND tests [E]. Arnold reports two. `after_admission` correctly survives, because all of its scopes are destroyed.

**W2B-O6 — Resolved carry-overs and operational notes.**

Resolved [E/A]:
- `W2A-M02`: §2 now lists the published Wave 1A ZIP `26,601,966` B `a5b9bcd5…`.
- `W2A-M03`: compile-fail now uses the committed harness with sliced inputs. These are identical to my independently built 26 + 1 case set.
- `W2A-M04`: AUTH-005 numeric is explicitly uncredited.
- `W2A-M05`: owner records `7717680319` and `#145`.
- `W2A-O5`: the `.expect()` calls are replaced by total matches at `trap_plan.rs:341–348` and `1176–1179`.

Carried forward or minor notes:
- The in-tree `scripts/verify-rustc-164250.py` (`c52af1ef…`) still differs from the pinned scanner (`efcc3bcb…`). This is carried forward.
- My debug test binary differs from Arnold's by 16 B (346,891,720 vs 346,891,736 B), consistent with an embedded path. Non-test `.rmeta` sizes differ similarly.
- PARTIAL stage 6 uses relational rather than literal `work_left` assertions. This is acceptable.

---

## 4. Independent Verification Summary

### 4.1 Toolchain [E]

| Tool | Version |
| --- | --- |
| `rustc` | 1.80.0 (051478957 2024-07-21), commit `051478957371ee0084a7c0913941d2a8c4757bb9`, host `x86_64-unknown-linux-gnu` |
| `cargo` | 1.80.0 (376290515) |
| Pinning | `rust-toolchain.toml` pins `1.80.0` |

All `cargo` invocations used `-j 1 --offline --locked`.

### 4.2 Executed checks [E]

| Check | Exit | Result | Peak RAM |
| --- | ---: | --- | --- |
| Debug `cargo test -p bowfin-compiler --lib` (cold, `git archive` snapshot) | `0` | **1431 passed; 0 failed; 47 ignored** (7:46.97 total). Binary `bowfin_compiler-45fc9919f6684d28` is 346,891,720 B, SHA-256 `0edb609c…ab01c`. | 6,358 MiB / 0 swap |
| Release `--release` suite | `0` | **1431 passed; 0 failed; 47 ignored**. Binary `bowfin_compiler-266c5dd1ab027421` is `44,346,824` B, SHA-256 `c8e7ddc9ba8bc950bd5a3b1072389fe09460cc6a5166d4fda224b40f812677eb`, **byte-identical to Arnold's**. | 4,616 MiB |
| 46 targeted controls, debug (`--exact --ignored --test-threads=1`, retained oracles `b36d92fc…` / `b604ab3b…`) | `0` ×46 | **46/46**. Breakdown: PARTIAL 9, UNWIND 5, ACCOUNTING 4, THREAD 1, CONFIG 1, Wave 2A 11, Wave 1C 7, Wave 1B 3, retained-prefix 3, SHA-256 2. `CONFIG-001 debug_assertions=true`. | < 1 GiB |
| 46 targeted controls, release | `0` ×46 | **46/46**, `CONFIG-001 debug_assertions=false` | < 1 GiB |
| THREAD-001 compile-fail (bundled `verify-wave-two-b-thread.py`, inspected, run from outside the repo) | `0` | **13/13 PASS**: 11 × `E0277`, 1 × `E0597`, 1 × `E0515`. Attributions identical to Arnold's after normalising temp paths (13/13). | — |
| Wave 1A compile-fail (committed harness, unmodified, HEAD `0f9acc39…`, index = candidate tree) | `0` | **26/26 PASS** | 4,560 MiB (concurrent) |
| AUTH-005 compile-fail (`--wave 1b`, HEAD `481962d…`, case `56e0eb1d…`) | `0` | **1/1 PASS**. 26/26 reject attributions identical to Arnold's. | — |
| Ordinary non-test metadata (`rustc --crate-type=rlib --emit=metadata,dep-info`, debug and `-C opt-level=3`) | `0` / `0` | `trap_plan.rs` absent from both dep-info files | — |
| TC-001 | `0` / `0` | Pinned scanner `efcc3bcb…` + allowlist `44475da1…`: 276 scanned, 0 reviewed aggregates. `probe-rustc-164250.py`: `1.80.0; observed=affected`. | — |
| Format / whitespace | `0` / `0` | `rustfmt --check` on both changed files; `git diff --check 2c8a9b19 HEAD` clean | — |
| Strict Clippy `--workspace --all-targets -- -D warnings` (candidate vs `git archive 2c8a9b19`) | `101` / `101` | Identical 6-message multiset on both sides and identical to Arnold's: `compare.rs` 3315/3332/4703/2874, `attempt.rs:375`, abort summary. | ~1 GiB |
| Non-fatal Clippy (no `-D`) | `0` / `0` | **1,575 vs 1,575, identical multiset**, also identical to Arnold's. 0 diagnostics in `trap_plan.rs`; only the inherited `attempt.rs:375` diagnostic. | 2,712 MiB |

My runtime output matches every row of report §5.1 [E]:

| Stage | Reach | W / work spent / work left | First error |
| --- | ---: | --- | --- |
| 1 | `0x0` | 32 / 1 / 31 | work limit |
| 2 | `0x3` | 428 / 428 / 0 | work limit |
| 3 | `0x3` | 21,967 / 21,904 / 63 | work limit |
| 4 | `0x1f` | 92,320 / 92,320 / 0 | work limit |
| 5 | `0x7f` | 472,018 / 472,018 / 0 | work limit |
| 6 | `0x1ff` | 575,000 / 575,000 / 0 | work limit |
| 7 | `0x3ff` | 669,632 / 669,377 / 255 | work limit |
| 8 | `0x1fff` | 698,712 / 698,617 / 95 | work limit |
| 9 | `0x1fff` | 698,713 / 698,713 / 0 | `N1 trap retirement ledger` |

The scope tuples are identical to the report's. My UNWIND storage outputs also match:

| Test | Storage | First error |
| --- | --- | --- |
| after-admission | (0, 3,145,728, 3,145,728, 6) | `N1 attempt abandoned` |
| owner boundary | 442,384 live, 6 retired | — |
| after-encode | 1,489,040 live, 7 retired | — |
| pre-retirement | 1,499,701 live | sticky `N1 destruction not established` |

THREAD-001 runtime gave IDs main=(1,2) and worker=(3,4), from the shared `AtomicU64` `NEXT_LIFECYCLE_ID`.

### 4.3 Mutation spot-check (disposable `git archive` copies outside the restored repo, deleted afterward) [E]

| Mutant | Kind | Expected kill | Observed |
| --- | --- | --- | --- |
| M08 `if false && !retained_prefix_ok` (`trap_plan.rs:332`) | runtime | `ACCOUNTING-001-t2-retained-prefix` | **Killed** (exit 101 at `trap_plan.rs:2836`). All other controls pass. |
| M14 distinctness `[1]/[2]` disabled (`fixture/attempt.rs:1036`), built together with M08 (disjoint guards) | runtime | `ACCOUNTING-001-component` | **Killed** (exit 101 at `attempt.rs:2121`). **PARTIAL stage 9 survives** (see `W2B-O1`). |
| M18 `if false && !self.destroyed && …` (`fixture/attempt.rs:313`) | runtime | UNWIND component and owner boundary | **Killed** by 4 tests: component, owner boundary, after-encode, pre-retirement. 42 others pass. |
| M20 `TrapSeal::consume(&self)` (`trap_plan.rs:242`) + API-006 consume-twice probe | compile-fail | Rejection lost | Baseline: exit 1 with `E0382`. Mutant: **exit 0**. |
| M21 `finish_closed(&self)` (`fixture/attempt.rs:1078`) + AUTH-005 probe | compile-fail | Rejection lost | Baseline: exit 1 with `E0382`. Mutant: **exit 0**. |

Each mutation was a single-line `sed` patch with a unique-match check. Runtime builds peaked at 6,445 MiB with no swap. Both scratch trees were removed, and the restored repo stayed clean at `56d8d9f8…` throughout.

### 4.4 Source-boundary and production-isolation audit [A/E]

- **Changed files.** Only `fixture/attempt.rs` and `trap_plan.rs` changed:
  - `attempt.rs` additions are inside the existing `#[cfg(test)] mod tests` (lines 1820–2291).
  - `trap_plan` is compiled only via `#[cfg(test)] mod trap_plan;` (`native/mod.rs:190–191`).
  - `Attempt::preflight_trap_retirement` is itself `#[cfg(test)]`.
- **Non-`wave_two_b` edits in `trap_plan.rs`:**
  - 5 `TrapProbe` variants (1136–1140);
  - panic hooks at 160–162, 298–300, 1173–1175 and the preflight `match` (358–372; see `W2B-M01`);
  - total-match replacements of `.expect()` (341–348, 1176–1179);
  - two shifted `site_line` constants (327, 339).
- **Nominal route.** `run_trap_custody` passes `control: None` and reaches the original `budget.preflight_trap_retirement` arm.
- **Not added:** `unsafe`, public API, `Send`/`Sync` impls, dependencies, features, workflows, or docs.
- **Unwind safety [A].** `with_temporary_scope` (`attempt.rs:697–710`) skips `destroyed()` on unwind. `Drop for CleanupScope` (`298–321`) latches a sticky error. `Drop for Attempt` (`1123–1139`) closes the record. No `TrapSeal`, receipt, or `Attempt` escapes `catch_unwind`.
- **Assessment.** No tautological assertion, softened harness, or bypassed production check was found, beyond the synthesized operands noted in `W2B-M01`, `W2B-O1`, and `W2B-O2`.

---

## 5. Scope Boundary Confirmation

**Verified in this review (Wave 2 items 5–10):**

- `PARTIAL-001`: 9 stages.
- `UNWIND-001`: 1 component and 4 integrated tests, with fail-closed accounting semantics per `W2B-O5`.
- `ACCOUNTING-001`: component Subprobes A–E (synthetic-state, per `W2B-O2`) and 3 integrated T2 tests.
- `THREAD-001`: 13 compile-fail cases and 1 OS-thread runtime test. `!Sync` is executed for 3 types (`W2B-M03`).
- `CONFIG-001`: debug and release parity, plus non-test dep-info exclusion.
- `MUTATION-001`: 21 claimed mutants. I spot-checked 5 (M08, M14, M18, M20, M21); all were killed as claimed.
- Regressions: Wave 2A (11), Wave 1C (7), Wave 1B (3), SHA-256 and retained-prefix (5), Wave 1A (26) and AUTH-005 compile-fail. These are regressions only and earn no new credit.

**Remains uncredited / open:**

- `RESOURCE-003`; `SELECT-002` runtime; `AUTH-002`, `AUTH-003`, `AUTH-006`.
- The numeric stale-generation `AUTH-005` subcase, per owner ruling `7717680319`. M04's kill by ABA-001 grants no AUTH-005 credit.
- `REP-*`, `LEDGER-*`.
- Wave 3 hardening: Miri, sanitizers, fuzzing, soak/property testing, host memory pressure.
- The positive T2 diagnostic `trap_plan_t2_positive_custody`. Not run, by instruction.

**Authority boundary:** This review grants no owner acceptance, merge authority, continuation authority, or credit beyond its recommendation. **Merge authorization: NOT GRANTED BY THIS REVIEW.**
