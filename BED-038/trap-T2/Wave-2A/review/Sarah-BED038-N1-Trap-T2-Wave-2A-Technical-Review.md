# Sarah — Bowfin Independent Adversarial Technical Review
## BED-038 Stage N1 `trap` T2 Wave 2A: Authority Mixing, Replay, TOCTOU, and ABA Boundaries

**Independent technical recommendation:** **RECOMMEND ACCEPT AFTER MINOR CLARIFICATIONS.**
**Charter disposition:** **NO BLOCKING FINDINGS IDENTIFIED.**
**Severity census:** **0 Blockers, 0 Majors, 5 Minors (`W2A-M01`–`W2A-M05`), 6 Observations (`W2A-O1`–`W2A-O6`).**
**Merge authorization:** **NOT GRANTED BY THIS REVIEW.** Owner acceptance remains solely Greg Krsak's.

---

## 0. Assignment, Provenance, and Execution Boundary

- **Reviewer role:** Sarah — Bowfin Independent Adversarial Reviewer, operating under the live governance charter at Greg Krsak's direction.
- **Execution platform:** Antigravity / Claude Opus 5.5 (remote Ubuntu 24.04 VM, `x86_64`, 2 vCPU, 7,958 MiB RAM, 8,191 MiB swap).
- **Continuity:** No conversational continuity with earlier Sarah executions is claimed. Prior Sarah publications were treated as records, not as evidence.
- **Review mode:** Read-only independent technical review. During the review itself no branch was pushed, no PR opened or edited, no Issue #117 comment posted. This file is published afterward, append-only, under an explicit owner publication instruction.
- **Untrusted inputs:** Arnold's `WAVE-TWO-A-REPORT.md` and `PUBLICATION.json` were treated as claims under audit. Every critical claim below was checked against raw repository state, source, or fresh execution.
- **Evidence classes used:** **[E]** personally executed in this review; **[A]** analytical (source reading); **[R]** externally reported (Arnold receipts) and only cited as such.

---

## 1. Charter & Input Verification

### 1.1 Governance charter [E]

| Property | Verified value |
| --- | --- |
| Repository / ref | `gregkrsak/klyxr-ai-governance` `refs/heads/prod` at `8a29fc64a58b6543a51d24b7f419394ec24d6407` |
| Last commit touching charter | `3722a4266588fddc9199bd19c469bab95c3bea43` |
| Path | `agents/sarah/CHARTER.md` |
| Git blob SHA-1 | `e1494ce14c4c8804729af97bd4faa7f30b8de47b` (expected value; matches) |
| Bytes / SHA-256 | `27,169` / `c5b54611e71e603576f09b43926bf1870d123f51f13e78212c8ca7eabe9041b8` |
| Read | In full |

### 1.2 Issue #117 controlling records [E]

- `7242496924` — owner campaign direction (Wave 2 items 1–10; does not itself authorize source edits or accounts).
- `7252363384` — Wave 1A acceptance (package `26,601,966` B, SHA-256 `a5b9bcd5…`).
- `7260147912` — Wave 1B acceptance (incl. `W1B-M01`).
- `7301809401` — Wave 1C acceptance (`4f9b225`, tree `8ca2878`, `W1C-M01`); explicitly no credit to MIX-\*, REPLAY-\*, ABA-\*, TOCTOU-\*, or the numeric stale-generation subcase of AUTH-005.
- Context: `7252422776` (Wave 1B authorization — forbade reconstructing an `Attempt` / adding a scalar stale-generation seam for AUTH-005), `7259479853`, `7301910385`.

### 1.3 Evidence branch and package reconstruction [E]

| Check | Result |
| --- | --- |
| `origin/cybersecurity-evidence` | `fc1e388d9feb6bbfea483af18c406d19d2aa6913`, tree `038a64f036bf9fcc039341d35032bfefd7e7e539`, parent `3a4edd29ed3a0ee99ec27f2b47dfae527fd44062` |
| Added files | Exactly 14 under `BED-038/trap-T2/Wave-2A/`; no unsplit `.zip` committed |
| `python3 -I -B verify_wave.py BED-038/trap-T2/Wave-2A --output-dir <fresh>` | exit `0`; 10/10 part digests match |
| Canonical ZIP | `81,481,360` B, SHA-256 `7f28b34335dd3b0b1dfc9bfa5cdfbad0fb2e5bf2d1f1f79b5697f526ee2330cd` (matches operator-supplied values and `PUBLICATION.json`) |
| `unzip -t` | no errors; 971 entries (970 member digests + `SHA256SUMS`) |
| `PUBLICATION.json` | `3,673` B, SHA-256 `0f3b4de8e70333437b957ca8d6842100b6520e25fc40f08a9e8b088130d13bf8` |
| `WAVE-TWO-A-REPORT.md` | `28,767` B, SHA-256 `f280944c17f1c671192a7e854ec98e09f06c13d789abf6da761f2a428b2f16c9`; byte-identical to packaged `ENGINEERING-REPORT.md` |
| Bundled `verify-wave-two-a-package.sh` (fresh dir) | exit `0`; all checks PASS |

### 1.4 Independent candidate reconstruction [E]

| Property | Value |
| --- | --- |
| Candidate commit (recomputed hash) | `2c8a9b19a8e4cef7f60d1a6754c36b3bb16eceb8` |
| Tree | `2b60fd5ffadbf163aec4d44ecdaa2d2e2350b037` |
| Sole parent | `4f9b2256834e7c3c5c0b657dac776790a3c5bb7b` (accepted Wave 1C; tree `8ca28786030a07c3e82329c6e2dfbfe55dd43a98`) |
| Indexed paths | `571` (549 × `100644`, 22 × `100755`) |
| Worktree | clean, including ignored files; `git fsck --full` clean (one dangling commit only) |
| Delta reversal | reverse-applying the candidate delta in a scratch index yields exactly `8ca28786…`; forward `continuation.patch` yields `2b60fd5f…` |
| Delta | `fixture/attempt.rs` +169/−0; `trap_plan.rs` +906/−7 (1,075 insertions, 7 deletions) |
| `AGENTS.md`, `docs/`, `scripts/`, `tools/` | unchanged from parent; 8 canonical-document digests match report §2 |

---

## 2. Independent Technical Recommendation

**RECOMMEND ACCEPT AFTER MINOR CLARIFICATIONS** — charter disposition **NO BLOCKING FINDINGS IDENTIFIED**.

All 11 Wave 2A arrangements are genuine, executed, fail-closed tests confined to `#[cfg(test)]` code, with zero production-code change. The five Minors are report-accounting, provenance, and governance-record issues that do not affect correctness or production isolation. Merge authorization is **NOT GRANTED BY THIS REVIEW**; owner acceptance remains Greg Krsak's alone.

---

## 3. Findings by Severity

### Blockers: 0

### Majors: 0

### Minors: 5

**W2A-M01 — Four incorrect source coordinates in the report (analogous to `W1C-M01`).**

| Report line | Report claims | Actual location [E/A] |
| --- | --- | --- |
| 107 | outer profile gate `fixture/mod.rs:312` | file does not exist; gate is `compiler/execution/native/fixture/attempt.rs:515–519` (`TrapRequest::new`) |
| 96, 107 | inner profile check `trap_plan_static.rs:146` (line 146 is `canonical::function`) | `trap_plan_static.rs:64` (header debit at 63) |
| 108 | `TrapRequest::require_attempt` at `fixture/attempt.rs:584` | `fixture/attempt.rs:556–566` (error at 566) |
| 117 | ABA (C) preflight site `fixture/attempt.rs:1039` | generation check at `fixture/attempt.rs:1059`; `fail` at 1067–1068 |

Trivial: report line 86 gives `mod wave_two_a` block as lines `1097–1913`; the added hunk is `1096–1913`. Verified correct: `trap_plan_codec.rs:398`, `trap_plan.rs:283`/`286`/`350`/`361`/`379–381`, `trap_plan_static.rs:172`, `fixture/attempt.rs:375`/`1031`, and the two shifted `wave_one_c` assertions (`261→321`, `272→333`). Requested clarification: append-only coordinate correction.

**W2A-M02 — Untraceable Wave 1A authenticated-input row.** Report line 46 lists `BED-038-N1-trap-T2-Wave-1A.zip` as `15,826,356` B, SHA-256 `e3f6e49e018cc809a1e544098261dfee09e307ab0527d8b46a206b2d476c6345`. The only published / owner-recorded Wave 1A package (Issue #117 `7252363384`) is `26,601,966` B, SHA-256 `a5b9bcd5…`. The value is not traceable in any package or branch history examined. Wave 1B (`70925bee…`) and Wave 1C (`71a638f2…`) rows match. Requested clarification: identify the artifact actually authenticated, or correct the row.

**W2A-M03 — Compile-fail regression evidence ran through an unpreserved adapter.** Arnold's 27-case regression (`receipts/wave-1ab-cf-cf1..cf5.command`) invoked `/home/antigravity/work/wave-2a-stage/tmp/run_cf_regressions.py ... --wave 2a_reg`. The committed harness `scripts/verify-bed-038-trap-t2-wave-1a.py` accepts only `--wave 1a|1b` and requires `HEAD` to equal the corresponding baseline. The adapter is not in the package, so report line 158's statement that the cases ran "via `scripts/verify-bed-038-trap-t2-wave-1a.py`" is inaccurate. **Mitigated:** this review re-ran all 27 cases with the committed harness, unmodified, and all passed with identical attributions (§4). Requested clarification: disclose the adapter or preserve it.

**W2A-M04 — ABA-001 scope accounting vs. AUTH-005 numeric stale-generation subcase.** ABA-001 Subprobe A (live `id` + real `&Fixture` / `&RefCell<Record>` borrows + generation `0`/`2`, rejected at `TrapRequest::require_attempt` with "N1 foreign trap attempt") is substantively the AUTH-005 numeric stale-generation check, which Wave 1C left uncredited and the Wave 1B authorization (`7252422776`) forbade testing by `Attempt` reconstruction. ABA-001 constructs `Attempt` values by in-module struct literal. The report's §10 exclusion list (line 171) omits the AUTH-005 numeric subcase and does not state whether ABA-001 claims it. Requested clarification: an explicit statement that no AUTH-005 credit is claimed, or an explicit owner ruling.

**W2A-M05 — No recorded owner authorization for Wave 2A.** Issue #117 `7242496924` states it does not itself authorize source edits or accounts; no later Issue #117 comment (last examined: `7301910385`) nor any package file records Wave 2A scope, accounts, or stop conditions. The tests' `#[ignore = "owner-authorized ..."]` labels and the report's "authorized" language therefore cannot be independently verified. Requested clarification: owner confirmation or record of the Wave 2A authorization.

### Observations: 6

**W2A-O1 — TOCTOU wording overclaim.** Report line 163 says TOCTOU-001 proves "any post-validation divergence in either limb fails closed". Both TOCTOU tests substitute the **comparison operand** at `trap_plan.rs:335–349` (digest `[31] ^= 1`; wire `[28919] ^= 1`); the sealed `Encoded` is untouched and is what `TrapSeal` (line 361) consumes. They prove per-limb fail-closed sensitivity of the line-350 comparison and correct ordering (after validation and retained-prefix, before retirement preflight). Protection against mutation of the sealed object itself is analytical [A]: `Encoded` is owned, has no interior mutability, and is moved directly from check to seal. Mutation sensitivity (§4.3) confirms per-limb independence.

**W2A-O2 — ABA-001 Subprobe C side effect understated.** A forged same-`id`, generation-`0` `Attempt` passed to `preflight_trap_retirement` is debited 96 work units (`self.work(96)` at `fixture/attempt.rs:1031`) and poisons the live account before the generation check at line 1059. The report describes this only as "preflight rejects". No production defect: forging is impossible outside `fixture::attempt`, ids are unique and monotonic, and the effect is fail-closed. `ready()`, `fail()`, `work()`, and `Drop` check only `id` (`attempt.rs:771`, `781`, `1126`); generation is checked only at `require_attempt` (564) and preflight (1059).

**W2A-O3 — `use super::*;` rationale not reproduced.** Report line 86 states explicit `super::{...}` imports were used so the Wave 1A `API-004-from-receipt` diagnostic remains unqualified. Counterfactual [E]: in a disposable copy, replacing the explicit import list in `mod wave_two_a` with `use super::*;` and compiling the API-004-from-receipt reject overlay (`rustc --cfg test --crate-type=rlib --emit=metadata`) still produced exactly one error, `E0277 the trait bound `TrapSeal<'_, '_, '_, '_>: From<TrapCustodyReceipt>` is not satisfied`, matching the case `detail` regex; only the line number shifted (1918→1909). The explicit imports are harmless; the stated rationale is unsupported.

**W2A-O4 — Commit identity provenance.** Candidate `2c8a9b19a8` is authored/committed by `Antigravity <noreply@github.com>` (2026-12-14T18:33:13Z), not "Agent: Arnold"; earlier checkpoints are `Codex <codex@openai.com>`. Publication commit `fc1e388d9f` follows ~15 min later under `Greg M. Krsak <1382511+gregkrsak@users.noreply.github.com>`. Noted for the record; no integrity defect.

**W2A-O5 — Test-only panics inside the validation scope.** `.expect()` at `trap_plan.rs:337` and `343` can panic only if a test probe is misconfigured (`test_wire` / `test_digest` absent while the matching probe is selected). Not reachable on the nominal route.

**W2A-O6 — Carried-forward and operational notes.** (a) In-tree `scripts/verify-rustc-164250.py` (`c52af1ef…`) still differs from the pinned Wave 1A/1B scanner (`efcc3bcb…`); unchanged from parent (carried forward). (b) `verify_wave.py` validates against the package's own `PUBLICATION.json` (self-referential); mitigated here by cross-checking operator-supplied values. (c) A cold default-parallelism (`-j2`) library test build drove this 8 GiB VM to 7,906 MiB used + 774 MiB swap; `-j 1` is advisable for cold builds on this host class.

---

## 4. Independent Verification Summary

### 4.1 Toolchain [E]

`rustup toolchain install 1.80.0` with `rustfmt` and `clippy`: `rustc 1.80.0 (051478957 2024-07-21)`, commit `051478957371ee0084a7c0913941d2a8c4757bb9`, host `x86_64-unknown-linux-gnu`, LLVM 18.1.7; `cargo 1.80.0 (376290515)`; `clippy 0.1.80`; `rustfmt 1.7.0`. `rust-toolchain.toml` pins `1.80.0`.

### 4.2 Executed checks [E]

| Check | Command (abridged) | Exit | Result | Peak RAM / swap |
| --- | --- | ---: | --- | --- |
| Full library suite (cold) | `cargo test --offline --locked -p bowfin-compiler --lib` | `0` | **1431 passed, 0 failed, 27 ignored** (122.48 s tests; 6:47.60 total) | 7,906 MiB / 774 MiB; max RSS 7,382 MiB |
| Test binary | `bowfin_compiler-45fc9919f6684d28` | — | `346,485,760` B, SHA-256 `82344c616ee8f3217f0713f76c23e27379e21e03bd8a20f20061a9bbfe1625d8` (Arnold: `346,485,768` B; path-dependent difference, same metadata hash) | — |
| Wave 2A arrangements (11) | each `--exact --ignored --nocapture --test-threads=1`, fresh process, authenticated retained oracles | `0` ×11 | **11/11 pass** | < 1 GiB |
| Wave 1C regressions (7) | `wave_one_c::resource_001…006` | `0` ×7 | **7/7 pass** | < 1 GiB |
| Wave 1B regressions (3) | `wave_one_b::select_001`, `auth_001`, `auth_004` | `0` ×3 | **3/3 pass** | < 1 GiB |
| SHA-256 (2) + retained-prefix (3) | `sha256::tests::*`, `trap_t2_retained_prefix_*` | `0` ×5 | **5/5 pass** | < 1 GiB |
| Compile-fail Wave 1A (committed harness, unmodified) | `scripts/verify-bed-038-trap-t2-wave-1a.py --wave 1a --tree 2b60fd5f… --jobs 2` in a disposable clone (HEAD `0f9acc39…`, index = candidate tree) | `0` | **26/26 PASS** (19:02 wall) | 3,431 MiB / ~0; max RSS 1,491 MiB |
| Compile-fail AUTH-005 (committed harness) | `--wave 1b` (HEAD `481962d…`), case input SHA-256 `56e0eb1dbbcf48736405e12ddc78b67b354e0ecd3fe1028835f6dff7dee42cde` | `0` | **1/1 PASS** | — |
| Case-input integrity | 27 Arnold `case-input.json` entries vs canonical Wave 1A probes + attribution correction + Wave 1B AUTH-005 | — | **27/27 identical** | — |
| Attribution parity | 25 reject attributions vs Arnold's receipts after temp-path normalisation | — | **25/25 identical** (code, message, line/col, byte span, expected region); API-004-from-receipt `E0277` at 1918:14 | — |
| TC-001 source guard | pinned `verify-rustc-164250.py` (`efcc3bcb…`) + `allowlist.json` (`44475da1…`) | `0` | 276 scanned, 7 excluded, 0 reviewed bounded aggregates | — |
| TC-001 compiler probe | `scripts/probe-rustc-164250.py --expect affected --expected-version 1.80.0 …` | `0` | `1.80.0; observed=affected` | — |
| Ordinary exclusion | `rustc +1.80.0 --crate-type=rlib --emit=metadata,dep-info compiler/lib.rs` on `git archive` snapshot | `0` | `trap_plan.rs` absent; 51-path dep-info set identical to `receipts/wave-two-a-ordinary.dep-info` | — |
| Whitespace / format | `git diff --check 4f9b225 HEAD`; `rustfmt +1.80.0 --edition 2021 --check --config skip_children=true` on both changed files | `0` / `0` | clean | — |
| Strict Clippy parity | `cargo clippy -j 1 --offline --locked --workspace --all-targets --message-format=json -- -D warnings` on candidate and `git archive 4f9b225` | `101` / `101` | identical 6-message multiset (compare.rs 3315/3332/4703/2874, `attempt.rs:375:41`, abort summary); identical to Arnold's `candidate-clippy.jsonl` | 867 MiB |
| Non-fatal Clippy profile | same, without `-D warnings`, candidate vs baseline | `0` / `0` | **1,575 vs 1,575 messages, identical multiset**; 0 diagnostics in `trap_plan.rs`; only inherited `Request::fixture` (375) in `attempt.rs` | 2,647 MiB |

Runtime outputs match report §6 exactly [E]:

| Arrangement | `reached` | `work_spent` | `work_left` | First error |
| --- | ---: | ---: | ---: | --- |
| MIX-001-profile (inner) | `0x1f` | 21,979 | 0 | `N1 trap plan approved source` |
| MIX-001-wire-framing | `0x7f` | 472,029 | 0 | `N1 trap plan malformed or noncanonical` |
| MIX-001-wire-source | `0x1ff` | 578,879 | 0 | `N1 trap plan approved source` |
| MIX-001-digest | `0xfff` | 698,617 | 0 | `N1 trap custody object mismatch` |
| REPLAY-001-active | `0x7` | 21,968 | 0 | `N1 trap custody original owner` |
| REPLAY-001-closed | `0x7` | 21,968 | 0 | `N1 trap custody original owner` |
| TOCTOU-001-digest | `0xfff` | 698,617 | 0 | `N1 trap custody object mismatch` |
| TOCTOU-001-wire | `0xfff` | 698,617 | 0 | `N1 trap custody object mismatch` |

`MIX-001-attempt-pure`, `MIX-001-attempt-entry`, and `ABA-001` passed with their in-test assertions (foreign-attempt rejection, poisoned root-2 / untouched root-3, subprobes A–D).

### 4.3 Mutation sensitivity (disposable copy; evidence only, no credit) [E]

A disposable `git archive` copy of the candidate had three mutations applied to `trap_plan.rs` (M1: remove limb `|| !ptr::eq(self.original_contract, contract)` at line 286; M2: remove limb `self.observed.is_some()` at line 283; M3: remove the digest limb `|| hex(oracle_digest) != ORACLE_DIGEST.as_bytes()` at line 350). Build: `cargo test -j 1 --offline --locked -p bowfin-compiler --lib --no-run`, exit `0` (5:30.86; peak 6,351 MiB, swap 0).

| Test | Expected under mutation | Observed |
| --- | --- | --- |
| REPLAY-001-active (M1) | FAIL | **exit 101, FAILED** (assertion at `trap_plan.rs:1292`) |
| REPLAY-001-closed (M2) | FAIL | **exit 101, FAILED** |
| MIX-001-digest (M3) | FAIL | **exit 101, FAILED** |
| TOCTOU-001-digest (M3) | FAIL | **exit 101, FAILED** |
| TOCTOU-001-wire (M3; wire limb intact) | PASS | **exit 0, passed** |

This upgrades the per-limb attribution of REPLAY-001 (reach mask stops at `OWNER_GUARD_ENTERED`, `0x7`) from source-order analysis to executed evidence, and confirms the two line-350 limbs are independently load-bearing. The candidate repository itself was never modified.

### 4.4 Source-boundary and production-isolation audit [A/E]

- Only `compiler/execution/native/fixture/attempt.rs` (ABA probe appended inside existing `#[cfg(test)] mod tests`, lines 1651–1819) and `compiler/execution/native/trap_plan.rs` changed.
- `trap_plan` is compiled only via `#[cfg(test)] mod trap_plan;` (`native/mod.rs:190–191`); `TrapRequest` and `Attempt.generation` are themselves `cfg(test)`. Non-test dep-info excludes `trap_plan.rs` [E].
- The 7 removed lines are exactly as described in report §4 (one `codec::decode` input, two `validate_trap_object` call sites, the oracle comparison, two `site_line` assertions). No `unsafe`, public API, trait impl, dependency, feature, or workflow added [E].
- Nominal route: `run_trap_custody` sets `control`, `test_wire`, `test_digest` to `None`; `with_validated_object` passes `None`; wire = `encoded.bytes()`, profile = `issuer.profile()`, oracle operands = `encoded.bytes()` / `encoded.digest()` — behaviour identical to parent.
- No hook at or after `trap_plan.rs:355` (`mark(REACHED_RETIREMENT_PREFLIGHT_ENTERED)` is a marker before preflight at 356); `TrapSeal` at 361 consumes the original `encoded`.
- Integrated failing cases assert `work_left == 0`, innermost-first scope disposal with `storage_live == 0`, `seal_consumed == 0`, `observed == None`, and LIFECYCLE-001–004 [E via passing assertions; A via source].

### 4.5 Arrangement-level adversarial assessment [A/E]

- **MIX-001-attempt-pure / attempt-entry:** real `require_attempt` and nominal `run_trap_custody`; genuine.
- **MIX-001-profile:** outer check is the real `TrapRequest::new` gate; inner perturbs the selected profile after the outer gate and is rejected by the real `StaticFrames::new` check (`trap_plan_static.rs:64`).
- **MIX-001-wire-framing / wire-source:** substitute the decode input; wire-source passes decode and `trap_plan_compare::validate` and is rejected by the real `StaticFrames::compare` mismatch (`trap_plan_static.rs:172`).
- **MIX-001-digest / TOCTOU-001-digest:** both exercise limb 2 of line 350 (foreign digest vs 1-bit flip). **TOCTOU-001-wire:** limb 1. See `W2A-O1`.
- **REPLAY-001:** both reject at the composite owner guard (`trap_plan.rs:283–291`) using test-constructed custody state via `run_controlled_trap_custody` (donor `bound_contract`; injected `observed` receipt) — state unreachable through `run_trap_custody`. Same-issuer reissue ("already issued") is a real executed check.
- **ABA-001:** Subprobes B and D are genuine id-reuse / real `RefCell<Record>` address-reuse (generation 1→2) tests; Subprobe A see `W2A-M04`; Subprobe C see `W2A-O2`. `mem::forget` is used on forged objects to avoid `Drop` closing the live record.
- No tautological check, softened harness, or bypassed production path was found.

---

## 5. Scope Boundary Confirmation

**Verified in this review (Wave 2 items 1–4):**

- `MIX-001` × 6 — profile, attempt-pure, attempt-entry, digest, wire-framing, wire-source.
- `REPLAY-001` × 2 — active, closed.
- `TOCTOU-001` × 2 — digest, wire (operand-substitution scope per `W2A-O1`).
- `ABA-001` × 1 — component-level identity probe.
- `LIFECYCLE-001`–`LIFECYCLE-004` obligations as attached to those cases.
- Wave 1A (26) + AUTH-005 compile-fail and Wave 1B/1C runtime regressions re-verified on the candidate tree (regression only; no new credit).

**Remains uncredited / open:**

- `RESOURCE-003`; `SELECT-002` runtime lowerer; `AUTH-002`, `AUTH-003`, `AUTH-006`.
- **AUTH-005 numeric stale-generation subcase** — pending explicit owner ruling on whether ABA-001 Subprobe A discharges it (`W2A-M04`).
- `REP-*`, `LEDGER-*`.
- Wave 2 items 5–10: `PARTIAL-*`, `UNWIND-*`, `ACCOUNTING-*`, `THREAD-*`, `CONFIG-*`, `MUTATION-*`. (The §4.3 mutation runs are review evidence only and grant no `MUTATION-*` credit.)
- Wave 3 hardening (Miri, sanitizers, fuzzing, soak/property, host-memory-pressure), release/configuration parity.
- The positive T2 diagnostic `trap_plan_t2_positive_custody` — not run, by instruction.

**Authority boundary:** This review grants no owner acceptance, merge authority, continuation authority, or credit beyond its recommendation. **Merge authorization: NOT GRANTED BY THIS REVIEW.**
