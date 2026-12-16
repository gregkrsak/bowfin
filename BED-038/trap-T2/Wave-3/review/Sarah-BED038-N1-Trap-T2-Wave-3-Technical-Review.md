# Sarah — Bowfin Independent Adversarial Technical Review
## BED-038 Stage N1 `trap` T2 Wave 3: Hardening & Positive Custody (`gregkrsak/bowfin#143`)

**Independent technical recommendation:** **RECOMMEND ACCEPT AFTER MINOR CLARIFICATIONS.**
**Charter disposition:** **NO BLOCKING FINDINGS IDENTIFIED.**
**Severity census:** **0 Blockers, 0 Majors, 4 Minors (`W3-M01`–`W3-M04`), 5 Observations (`W3-O1`–`W3-O5`).**
**Merge authorization:** **NOT GRANTED BY THIS REVIEW.** Owner acceptance remains solely Greg Krsak's.
**Reviewer model & provenance exception:** Executed on **Antigravity / Gemini 4 Neon Extra High** under an **owner-authorized tooling exception** (due to Antigravity's third-party Claude billing/quota lockout on 2026-12-15). **Same-vendor provenance caveat:** Arnold produced Wave 3 on Gemini 4 Carbon High and this Sarah review executed on Gemini 4 Neon Extra High (same model vendor, distinct execution and adversarial charter). All critical claims were independently verified from raw repository state, full line-by-line diff inspection, and fresh local execution; adversarial posture was not softened (see `W3-M01`–`W3-M04` and `W3-O1`).

---

## 0. Assignment, Provenance, and Execution Boundary

- **Reviewer role:** Sarah, Bowfin's Independent Adversarial Technical Reviewer, operating under the live governance charter at Greg Krsak's direction. Tracking issue: `gregkrsak/bowfin#143`; parent: `#117`.
- **Execution platform:** Antigravity / Gemini 4 Neon Extra High (owner-authorized tooling exception; see header). Remote Ubuntu 24.04 VM, `x86_64`, 2 vCPU, `7,958 MiB` RAM, `8,191 MiB` swap. Every `cargo` command used `-j 1 --offline --locked`.
- **Continuity:** Prior Sarah publications (`Wave-2A`, `Wave-2B`) were treated as records, not as inherited evidence. Every Wave 3 claim was checked directly against raw Git state, source code, or fresh execution.
- **Review mode:** Read-only during the review. No implementation branch was modified, no PR opened or edited, no comment posted on Issue `#117` or `#143`, and `staging`/`prod` were untouched. This review and `TECHNICAL-REVIEW-PUBLICATION.json` are published afterward, append-only under `BED-038/trap-T2/Wave-3/review/`, at Greg Krsak's explicit direction.
- **Untrusted inputs:** Arnold's `WAVE-THREE-REPORT.md` and `PUBLICATION.json` were treated as claims under audit, not sources of truth.
- **Evidence classes:**
  - **[E]** personally executed in this review;
  - **[A]** analytical (source reading);
  - **[L]** verified offline host or pinned-toolchain limitation;
  - **[R]** reported by Arnold's archived receipts, and cited only as such.

---

## 1. Charter & Input Verification

### 1.1 Governance charter `[E]`

| Property | Verified value |
| --- | --- |
| Repository / ref | `gregkrsak/klyxr-ai-governance` `refs/heads/prod` at `8a29fc64a58b6543a51d24b7f419394ec24d6407` |
| Last commit touching charter | `3722a4266588fddc9199bd19c469bab95c3bea43` (`2026-11-21T00:32:57Z`) |
| Path / blob SHA-1 | `agents/sarah/CHARTER.md`, blob `e1494ce14c4c8804729af97bd4faa7f30b8de47b` |
| Bytes / SHA-256 | `27,169` / `c5b54611e71e603576f09b43926bf1870d123f51f13e78212c8ca7eabe9041b8` (byte-identical to Wave 2B charter) |

### 1.2 Controlling records `[E]`

- **`gregkrsak/bowfin#143` (OPEN, 0 comments):** Scope checklist opened by Miles at Greg Krsak's direction covering (1) sanitizers & dynamic analysis with explicit limitation records, (2) property-based & structured fuzzing with saved corpora/reproducers, (3) soak, destruction-order mutation, & host-memory-pressure separation, (4) fresh debug/release positive T2 custody (`trap_plan_t2_positive_custody`), and (5) independent Sarah review & owner acceptance on `cybersecurity-evidence`. States: *"No merge to `staging` or `prod` is authorized by this tracking issue."*
- **`gregkrsak/bowfin#117`:** Owner campaign anchor (`7242496924`, `7716999592`, `7717680319`; Wave 2B accepted on `#145`).

### 1.3 Evidence branch and package reconstruction `[E]`

| Check | Verified result |
| --- | --- |
| `origin/cybersecurity-evidence` | `0ba46cb9921a61cc0097e536ac6746dff651e0d1`, tree `da172f9565a2d8a2788eeed933dbbb7eecbf693a`, sole parent `18553c6ce87ca5e0d5767e26ea43ee5e443816d6`. Author & committer: `Arnold (Bowfin) <1382511+gregkrsak@users.noreply.github.com>` (`2026-12-15T22:06:16Z`). |
| Other remote refs (`git ls-remote origin`) | `staging` = `71feb4d783a845d2df60056280731a4ba113ccc5`; `prod` = `ac0382ea2299388a3557839316a8feeeed6d6990`. `bed-038-n1-implementation` is not on `origin` (reconstructed from the Wave 3 archive; see `W3-O5`). |
| Added files in `0ba46cb992` | Exactly 15 under `BED-038/trap-T2/Wave-3/`: `PUBLICATION.json`, `TRANSPORT-MANIFEST.txt`, `WAVE-THREE-REPORT.md`, `verify-wave-three-package.sh`, and `package/BED-038-N1-trap-T2-Wave-3.zip.part-000`–`part-010`. No unsplit `.zip` committed. |
| `python3 -I -B verify_wave.py BED-038/trap-T2/Wave-3 --output-dir <fresh>` | Exit `0`, `valid: true`, `11/11` part digests match. |
| Reassembled `BED-038-N1-trap-T2-Wave-3.zip` | `91,359,251` B, SHA-256 `c9371d7467c925450d81adba406a518b3841781e9ce875eecf6bbcd977661370` (matches operator values and `PUBLICATION.json`). `unzip -tq` clean (`1,995` entries, `1,994` member digests). |
| Top-level bundle files | `WAVE-THREE-REPORT.md`: `46,618` B (`81b601c2c358c8216c9bf44e27968259bf1ff18c4c62c56fa9ba6baf3de3ecae`); `TRANSPORT-MANIFEST.txt`: `3,552` B (`fb9076e2d0e9951ef361dde2c66544ad485c43b1a9de7f85902a9269e1f5fbd8`); `verify-wave-three-package.sh`: `5,320` B (`e9e643edf5583291db09e5b2bf4b774f094d8369ff6112965fb7cbdd59a3dc99`); `PUBLICATION.json`: `4,057` B (`d2afbc57cc4984811f2aeb71c99442a7854111334a4302383eb75201dad0172d`). All match `PUBLICATION.json`. |
| Bundled `verify-wave-three-package.sh` (fresh `/tmp/s3/recovery`) | Exit `0`, `INDEPENDENT_RECOVERY PASS`. Verified ZIP CRC/manifest, `571`-path index & blob readback (`a7582c76` & `1e1c7b94`), 3-way patch replay (continuation `1fbe4c02…`, from-preserved `ad90caa5…`, from-frozen `dd2f81f1…`), delta reversal, retained objects (`rust-trap-object.bin` `b36d92fc…`, `rust-compute-object.bin` `b604ab3b…`), and debug executable (`348,029,592` B, mode `0755`). |

### 1.4 Independent candidate reconstruction `[E]`

| Property | Verified value |
| --- | --- |
| Candidate commit (recomputed) | `3dc5f2cf2d045f1189c713d828f1132da2672881` (`Arnold (Bowfin)`, `2026-12-15T21:56:29Z`, subject `test: verify trap T2 Wave 3 hardening and positive custody`) |
| Tree / sole parent | `1e1c7b942a30b7046ad13635022d021085739e50` / `56d8d9f8c452d70cb7441eb1290461d6b924f5e7` (accepted Wave 2B, tree `a7582c7629e5a2ac29a05ea42007d4197282e29d`) |
| Indexed paths & cleanliness | `571` paths (`549 x 100644`, `22 x 100755`); clean worktree including ignored files; `git fsck --full` clean (one expected dangling commit `fb67a760`) |
| Independent delta reversal | Reverse-applying `git diff 56d8d9f8c4..3dc5f2cf2d` in a scratch index yields exact parent tree `a7582c7629e5a2ac29a05ea42007d4197282e29d` |
| Exact diff stat | `compiler/execution/native/fixture/attempt.rs`: `+919/-0` (`133,200` B, `29b3e2ea…`); `compiler/execution/native/trap_plan.rs`: `+1,464/-0` (`187,618` B, `ab1d1a0b…`). Total: **`+2,383/-0`**, `0` deletions, `0` production edits, `0` new `TrapProbe` variants. |

---

## 2. Independent Technical Recommendation

**RECOMMEND ACCEPT AFTER MINOR CLARIFICATIONS** — charter disposition **NO BLOCKING FINDINGS IDENTIFIED.**

The Wave 3 implementation commit (`3dc5f2cf2d`) is technically clean, strictly append-only (`+2,383/-0` inside `#[cfg(test)]`), preserves zero production edits and zero new `TrapProbe` variants, genuinely closes `W2B-M03` (`9/9` executed `require_sync` compile-fail probes), and reproduced every single executed test, dynamic-analysis, compile-fail regression, Clippy parity, and out-of-tree mutation kill claim independently in both debug and release (including a byte-identical `44,538,096`-byte release test binary and byte-identical `13`-file `fuzz-corpus`).

However, full line-by-line adversarial inspection of all `+2,383` added test lines against `WAVE-THREE-REPORT.md` uncovered **four report-vs-code accuracy Minors (`W3-M01`–`W3-M04`)** — including one phantom `[E]` test claim in `DESTROY-ORDER-002` and a materially mismatched description of `FUZZ-001` Tier 2 — that Arnold's self-audit script did not detect. Because none reflects a defect in the code or production isolation, they do not block acceptance, but an append-only erratum correcting these four prose misstatements is requested at owner acceptance.

**Merge authorization: NOT GRANTED BY THIS REVIEW.** Owner acceptance remains Greg Krsak's alone.

---

## 3. Findings by Severity

### Blockers: `0`

### Majors: `0`

### Minors: `4`

**`W3-M01` — Phantom `[E]` test claim in `DESTROY-ORDER-002` (`WAVE-THREE-REPORT.md:233`).**

- **Report claim:** Line 233 states that `destroy_order_002_t2_innermost_first_and_retirement` (`trap_plan.rs:4095–4159`, tagged `[E]`) *"verifies on real non-zero-byte 3-scope retirement ledgers (`[custody, lowering, repr]`) that `preflight_trap_retirement` rejects both an already-destroyed `repr` scope and an already-destroyed `lowering` scope with `Integrity("N1 trap retirement ledger")`."*
- **Actual source `[A/E]`:** Reading `trap_plan.rs:4095–4159` in full shows **zero calls to `preflight_trap_retirement`**. The test consists of: (1) positive T2 5-scope innermost-first retirement (`4100–4118`), (2) pre-seal oracle-mismatch 5-scope retirement (`4120–4142`), and (3) wrong-backend `Profile { backend: Backend::DirectLlvm, ..PROFILE }` rejection in `TrapRequest::new` (`4144–4154`). (In `DESTROY-ORDER-001` Subprobe B, `attempt.rs:3169–3175` calls `preflight_trap_retirement` only on an already-poisoned attempt, expecting `"N1 destruction not established"`.)
- **Assessment:** Non-blocking because `DESTROY-ORDER-002` still genuinely verifies 5-scope innermost-first retirement across positive and failing T2 custody (`W3-M01` kills both `DESTROY-ORDER-001` and `DESTROY-ORDER-002` `[E]`), and the `scope.destroyed` limb in `preflight_trap_retirement` was previously verified in Wave 2B (`ACCOUNTING-001-component` Subprobe E + `M15`).
- **Requested clarification:** Append-only erratum withdrawing the unimplemented `preflight_trap_retirement` claim from `DESTROY-ORDER-002`'s `[E]` summary and accurately listing part 3 as the `Backend::DirectLlvm` profile check.

**`W3-M02` — `FUZZ-001` Tier 2 prose describes a different test mechanism than the code, and Tier 1 bypasses `StaticFrames::compare` (`WAVE-THREE-REPORT.md:201–202`).**

- **Report claim (Tier 2, line 202):** Describes Tier 2 (`128` cases) as *"encoder budget-truncation cases"* calling `codec::encode(&plan, &static_frames, &paths, &maxima, &mut budget)` across randomized work/storage caps from `0` through `35,909` work / `28,920` B and checking `ConfiguredLimit` rollback.
- **Actual source (Tier 2, `trap_plan.rs:3713–3829`) `[A/E]`:** Uses a fixed generous budget (`begin_attempt(600_000, 4_000_000)` at line `3721`), calls `codec::encode(enc_budget, cap, &bad_paths, &bad_maxima, |tag, writer| source.write(tag, writer))` (`3800–3806`), and cycles through 8 deterministic `Token`-tree / aggregate-cap variants (`16` valid round-trips + `112` invalid cases: unsorted map keys, duplicate map keys, truncated list, trailing token, 22-deep nesting overflow, non-printable `\x7f` atom, `cap = 20` / `CAP + 1`), asserting only `res.is_err()` on invalid variants.
- **Report claim vs. source (Tier 1, line 201) `[A/E]`:**
  1. Misstates operator 5 as *"static Frame 4 `types`"* (actual `trap_plan.rs:3477–3481`: `frames[1]`, **Frame 2 `static_types`**) and operator 6 as *"Frame 6"* (actual `3486`: `1 + rng.range(5)`, **Frames 2–6**).
  2. Does not disclose that the 512-case Tier 1 loop (`trap_plan.rs:3660–3670`) **does not invoke `StaticFrames::compare`** (because `StaticFrames::compare` checks `budget.require_attempt(self.attempt)` at `trap_plan_static.rs:166`, which binds to `ref_attempt`). Instead, Tier 1 performs a test-side `frame != base_frames[tag - 1]` comparison and synthesizes `ExecutionError::integrity("N1 trap plan approved source")`. Real `StaticFrames::compare` is exercised by Tier 1's baseline calibration (`3634`) and by Tier 3's `64` full custody cases (`3872`).
- **Assessment:** All three tiers are genuine, fail-closed fuzz tests (`W3-M04` kills `FUZZ-001` on `Decoded::compare_dynamic`, and all 13 exported corpus files reproduced byte-for-byte `[E]`), so no code defect exists; only the report description drifted from the final implementation.
- **Requested clarification:** Append-only erratum correcting Tier 2's mechanism description, Tier 1 operators 5–6, and Tier 1's test-side static frame check vs. Tier 3's real `StaticFrames::compare`.

**`W3-M03` — Systematic parameter and mechanism misstatements in `HOST-PRESSURE-001` and `DESTROY-ORDER-001` (`WAVE-THREE-REPORT.md:230–231, 246–252`).**

- **`HOST-PRESSURE-001` (`WAVE-THREE-REPORT.md:246–252` vs. `trap_plan.rs:4199–4446`) `[A/E]`:**

| Parameter | Report claims | Actual source (`trap_plan.rs`) |
| --- | --- | --- |
| `RLIMIT_AS` headroom | `VmSize + 4 MiB` (line 246); `VmSize + 2 MiB` / `+3,456 KiB` (line 252) | `+2 MiB` Pair 1 (`4252`), `+512 KiB` Pair 2 (`4311`), `+512 KiB` Pair 3A (`4359`), `+768 KiB` Pair 3B (`4395`) |
| Pair 1 `reserve_vec` | `reserve_vec::<u64>` (`1,048,576` elems = `8 MiB`), `storage_left == 16 MiB` (`250`) | `Vec::<u8>::new()` (`VEC_BYTES = 8 MiB`), `storage_left == 32 MiB` (`4240–4266`) |
| Pair 2 `try_box` | `try_box::<[u8; 8_388_608]>` (`8 MiB`) (`251`) | `try_box([0_u8; 2 * 1024 * 1024])` (`2 MiB`) in a `16 MiB`-stack thread (`4295–4349`) |
| Pair 3B mid-route entry | *"Full T2 `run_trap_custody`"* (`252`) | Manual `admit_accounted` followed by direct `lower_accounted_trap_custody` (`4370–4417`) |

- **`DESTROY-ORDER-001` (`WAVE-THREE-REPORT.md:230–231` vs. `fixture/attempt.rs:2978–3210`) `[A/E]`:**
  - Line 230 states `Temporary` L2 is `24 B` (`L2(24)`); actual `attempt.rs:3015, 3082–3086` allocates `[9_u8; 48]` (**`48 B`**).
  - Line 231 states Subprobe B uses a *"ManuallyDrop swap"*; actual `attempt.rs:3119–3137` uses plain `drop(scope_outer)` before `scope_inner.destroyed()` with no `ManuallyDrop`.
- **Assessment:** Both tests genuinely execute and verify their stated security properties (`HOST-PRESSURE-001` triggers real kernel `ENOMEM` -> `ErrorKind::Host` vs. `ConfiguredLimit` in both debug and release `[E]`).
- **Requested clarification:** Append-only erratum aligning the table/prose parameters with the actual committed tests.

**`W3-M04` — Overbroad `W2B-M01` nominal-route claim (`WAVE-THREE-REPORT.md:121, 203`).**

- **Report claim:** Line 121 states *"every Wave 3 integrated test invokes nominal `run_trap_custody` (`trap_plan.rs:389–411`, `control: None`)"*; line 203 states `FUZZ-001` Tier 3 *"Exercises `run_trap_custody`."*
- **Actual source `[A]`:** `FUZZ-001` Tier 3 (`trap_plan.rs:3872`), `SOAK-001` negative sub-cases 2–3 (`4015`, `4028`), and `DESTROY-ORDER-002` part 2 (`4127`) invoke `run_controlled_trap_custody` using existing Wave 2A `TrapProbe` variants, and `HOST-PRESSURE-001` Pair 3B (`4396`) calls `lower_accounted_trap_custody` directly.
- **Assessment:** Wave 3 adds **zero** new `TrapProbe` variants and touches **zero** lines in `trap_plan.rs:1–2983`, and positive T2 (`trap_plan_t2_positive_custody`, `POSITIVE-T2-001`, `PROP-002`, `SOAK-001` positive cycles, `DESTROY-ORDER-002` positive route, `HOST-PRESSURE-001` Pairs 3A/3C) genuinely run nominal `run_trap_custody` (`control: None`).
- **Requested clarification:** Clarify in the erratum that positive Wave 3 routes use nominal `run_trap_custody` while adversarial fault-injection subcases reuse existing Wave 2A `TrapProbe` hooks via `run_controlled_trap_custody`.

### Observations: `5`

**`W3-O1` — Owner-authorized same-vendor tooling exception (provenance record).**
Wave 3 engineering ran on Antigravity / Gemini 4 Carbon High (Arnold) and this independent technical review ran on Antigravity / Gemini 4 Neon Extra High (Sarah) under Greg Krsak's explicit tooling exception due to Antigravity's third-party Claude billing/quota lockout on 2026-12-15. Although all verification was executed independently from raw repository state and surfaced four substantive prose/code discrepancies (`W3-M01`–`W3-M04`), the same-vendor model provenance is recorded candidly for audit transparency.

**`W3-O2` — Minor coordinate, metric, and code-comment slips missed by `verify_report_citations.py`.**
- Three slightly shifted line windows: `fixture/attempt.rs:885–900` for `release_destroyed` (actual `883–899`; line 900 is the doc comment on `cancel_unallocated_reservation`); `fixture/attempt.rs:2312–2382` for `ShadowModel` (actual `2318–2382`; line 2312 is `SplitMix64::range`); `trap_plan.rs:2694–2763` for `unwind_001_pre_retirement` (closing brace is `2764`).
- `SOAK-001` debug `VmRSS` in report line 227 `(29,576, 29,752, 29,752)` KiB is +32 KiB above archived `receipts/SOAK-001-cycles.stderr` `(29,544, 29,720, 29,720)` KiB (same `+176` KiB drift; live re-execution observed `(27,468, 27,644, 27,644)` KiB, `+176` KiB drift, `0` second-half drift).
- `receipts/validation-metrics.json` omits `cf-run-2` (`wave-1a-cf-slice-2`) from its phase timing table even though `receipts/wave-1a-cf-slice-2/` (`4/4` cases, exit `0`) is present and verified.
- Report line 287 cites `staging` at Wave 2B's `ed79b95c8c9d5646dd42f1724a1d32843fa28bba`; live `origin/staging` is `71feb4d783a845d2df60056280731a4ba113ccc5` (post-PR `#146`).
- Report line 198 lists `PROP-002` storage anchors slightly differently from `trap_plan.rs:3296–3305` (`[0, 120, 1_572_863, 1_572_864, 2_015_248, 3_072_565, 3_145_727, 3_145_728]`).
- Minor in-code comments: `trap_plan.rs:4120` says `"TOCTOU-001 wire boundary"` where line `4126` uses `PostValidationPerturbDigest`; `trap_plan.rs:4442` has `let _ = Budget::work;` to silence an unused import; `attempt.rs:3188` titles Subprobe C *"Missing destruction at close"* while lines `3199–3202` candidly note borrowck forces `drop(live_scope)` before `finish_closed(self)`.
- `verify_report_citations.py` only checks that test-function identifiers appear inside the cited window, explaining why it reported `0` errors despite `W3-M01`–`W3-M04`.

**`W3-O3` — Dynamic analysis boundary (`LD_PRELOAD` ASan/LSan vs. Valgrind Memcheck).**
Arnold accurately classifies compiler-instrumented `-Zsanitizer=*` as `[L]` (`L-SAN-02`) and empirically calibrates `LD_PRELOAD=libasan.so` (`cal-asan-oob-limitation-probe` exit `0` vs. `cal-valgrind-oob-probe` exit `99`). Reviewers and summaries should keep clear that `16/16` ASan-alloc preload runs verify allocator-boundary safety (leaks/double-free), not compiler-inserted stack/heap OOB redzones; binary-level memory checking (`0` invalid reads/writes, `allocs == frees`) comes from the `13` Valgrind Memcheck targets (`PROP-002`, `FUZZ-001`, `SOAK-001` ran preload-only, and `HOST-PRESSURE-001` strips `LD_PRELOAD` so `RLIMIT_AS` works without shadow memory).

**`W3-O4` — Minor test-strength notes (`FUZZ-001` Tier 2 & `PROP-001`).**
In `FUZZ-001` Tier 2 (`trap_plan.rs:3821`), invalid variants `1..=7` assert `res.is_err()` without checking distinct error kinds/messages per variant. In `PROP-001` `op_choice 1` (`attempt.rs:2583–2674`), ~1/6 of fault-seed iterations call `reserve_vec` without `scope.reserve_allocation(1)` first, empirically exercising unreserved allocation (`scope.allocations > scope.reserved` is guarded at `preflight_trap_retirement`, while `CleanupScope::Drop` still debits `scope.allocations` from `cleanup_left`).

**`W3-O5` — Carried-forward & operational notes.**
- `bed-038-n1-implementation` is not pushed on `origin`; candidate `3dc5f2cf2d` exists solely inside the archived Wave 3 bundle.
- In-tree `scripts/verify-rustc-164250.py` (`c52af1ef…`) remains distinct from the pinned Wave 1A/1B scanner (`efcc3bcb…`) (unchanged from Wave 1A–2B).
- Peak host RAM in this review's cold `-j 1` debug test build was `6,366 MiB` (`0` swap) and release was `4,644 MiB` (`0` swap), vs. Arnold's `3,151.96 MiB` (incremental/warm target); all runs stayed safely under the `8 GiB` RAM ceiling.

---

## 4. Independent Verification Summary

### 4.1 Toolchain `[E]`

| Tool | Verified identity |
| --- | --- |
| `rustc` | `1.80.0 (051478957 2024-07-21)`, commit `051478957371ee0084a7c0913941d2a8c4757bb9`, host `x86_64-unknown-linux-gnu` (`rust-toolchain.toml` pins `1.80.0`) |
| `cargo` | `1.80.0 (376290515 2024-07-16)` |
| Dynamic tools | `valgrind-3.22.0`, `gcc 13.3.0`, `/usr/lib/gcc/x86_64-linux-gnu/13/lib{lsan,asan}.so`, `prlimit` |

All `cargo` invocations ran with `-j 1 --offline --locked`.

### 4.2 Executed verification matrix `[E]`

| Check | Exit | Independent result | Peak RAM / swap |
| --- | ---: | --- | --- |
| Debug unit suite (`cargo test -j 1 --offline --locked -p bowfin-compiler --lib`, `git archive` snapshot) | `0` | **`1431 passed; 0 failed; 55 ignored`** (`7:48.06` wall; `113.74 s` tests). Binary `bowfin_compiler-45fc9919f6684d28`: `348,029,576` B (`f5932138…b7561`; 16 B path-length diff vs. Arnold's `348,029,592` B). | `6,366 MiB` / `0` |
| Release unit suite (`cargo test -j 1 --release --offline --locked -p bowfin-compiler --lib`) | `0` | **`1431 passed; 0 failed; 55 ignored`** (`17:40.41` wall; `13.30 s` tests). Binary `bowfin_compiler-266c5dd1ab027421`: `44,538,096` B, SHA-256 `01f0c241f00ef5813b382c9e2889db05321aaeda0d4da7ea370f6e7a8aa5262a` — **byte-identical to Arnold's**. | `4,644 MiB` / `0` |
| `55/55` targeted controls — debug (`BOWFIN_EXPECT_DEBUG_ASSERTIONS=true`) | `0` ×55 | **`55/55` PASS** (`1` positive T2 diagnostic + `8` Wave 3 + `20` Wave 2B + `11` Wave 2A + `7` Wave 1C + `3` Wave 1B + `5` SHA-256/prefix). Exported `fuzz-corpus` (`13` files) **byte-identical** to Arnold's. | `< 1 GiB` |
| `55/55` targeted controls — release (`BOWFIN_EXPECT_DEBUG_ASSERTIONS=false`) | `0` ×55 | **`55/55` PASS**. Exported `fuzz-corpus` **byte-identical** to Arnold's. | `< 1 GiB` |
| Live Valgrind `3.22.0` Memcheck (debug & release binaries, `--error-exitcode=99 --leak-check=full`) | `0` ×5 | **Debug:** `POSITIVE-T2-DIAGNOSTIC` (`1,015/1,015`, `5,146,643` B), `POSITIVE-T2-001` (`1,193/1,193`, `17,385,055` B), `UNWIND-001-pre-retirement` (`1,019/1,019`, `5,206,570` B). **Release:** `POSITIVE-T2-DIAGNOSTIC` (`1,015/1,015`, `5,146,649` B), `UNWIND-001-pre-retirement` (`1,019/1,019`, `5,206,572` B). All **`0 bytes in 0 blocks` at exit, `0` errors**. | `< 1 GiB` |
| Live `LD_PRELOAD` `liblsan.so` & `libasan.so` spot-checks (debug binary) | `0` ×4 | `POSITIVE-T2-DIAGNOSTIC` & `UNWIND-001-pre-retirement`: exit `0` under both LSan (`exitcode=88`) and ASan-alloc (`quarantine_size_mb=4`). | `< 1 GiB` |
| Offline sanitizer probes (`L-SAN-01`–`L-SAN-04`) `[E/L]` | `101`/`1`/`0`/`1` | Confirmed live: `cargo +1.80.0 miri` unavailable (`101`); `rustc -Zsanitizer=address` rejected on stable (`1`); `gcc -fsanitize=undefined` links C (`0`, Rust sysroot lacks `.ubsan.a`); `clang -fsanitize=address` fails missing static runtime (`1`). | — |
| `W2B-M03` closure: `THREAD-001` `require_sync` (`verify-wave-three-thread-sync.py`, inspected, run outside repo) | `0` | **`9/9` PASS** (`E0277`), exact **`9/9` attribution parity** vs. Arnold's receipts (`bad=[]`). Closes `W2B-M03` (`12/12` types `[E]` for `!Send` and `!Sync`). | `< 2 GiB` |
| Wave 1A (`26/26`) + Wave 1B `AUTH-005` (`1/1`) compile-fail regressions (unmodified `scripts/verify-bed-038-trap-t2-wave-1a.py`) | `0` / `0` | **`27/27` PASS** on tree `1e1c7b94…` (`17:41.37` + `1:28.14`), exact **`26/26` reject attribution parity** vs. Arnold's receipts (`bad=[]`). | `3,475 MiB` / `0` |
| Ordinary non-test `.dep-info` exclusion (`rustc --crate-type=rlib --emit=metadata,dep-info`, debug & `-C opt-level=3`) | `0` / `0` | `51` `.rs` files in both; **`trap_plan.rs` absent (`0`) from both**. | — |
| TC-001 source guard & compiler probe | `0` / `0` | Pinned scanner `efcc3bcb…` + allowlist `44475da1…`: `276` scanned, `0` reviewed bounded aggregates; `probe-rustc-164250.py`: `1.80.0; observed=affected`. | — |
| Formatting & whitespace | `0` / `0` | `rustfmt --edition 2021 --check` on both modified files; `git diff --check 56d8d9f8 HEAD` clean. | — |
| Strict Clippy parity (`--workspace --all-targets -- -D warnings`, candidate vs. Wave 2B `56d8d9f8`) | `101` / `101` | Exact **`6/6` message match** (`cand == base == arnold`): `compare.rs` `3315`/`3332`/`4703`/`2874`, `fixture/attempt.rs:375`, abort summary. | `942 MiB` / `0` |
| Non-fatal Clippy parity (`--workspace --all-targets -- -W clippy::all`, candidate vs. Wave 2B `56d8d9f8`) | `0` / `0` | Exact **`1,575/1,575` identical multiset** (`cand == base == arnold`); **`0` diagnostics in `trap_plan.rs`**; only inherited `fixture/attempt.rs:375`. | `2,767 MiB` / `0` |

### 4.3 Live Wave 3 telemetry confirmation `[E]`

- **`POSITIVE-T2-DIAGNOSTIC` (debug & release identical):** `T2_BEGIN work=727185 storage=3145728`, `used=698713`, `peak=3145728`, `disposals=84`, `live=0`, `available=3145728`, `balances=(28472, 3145728, 1)`, `denial=None`, `close=Ok(())`, `bytes=28920`, `sha256=b36d92fc…584aa`, `seals_consumed=1`, `publication=false`.
- **`POSITIVE-T2-001` (debug & release):** `min_work=698713`, `min_storage=3145728`, `disposals=84`, `698,712` rejected at `t2-oracle-and-finalization` (`remaining=95/73163/135`), `3,145,727` rejected inside `admit_accounted` (where extraction + custody `Contract` peak at `2 × 1,572,864 = 3,145,728` B).
- **`PROP-001` (debug & release):** `seeds=512`, `ops=19458`, `clean_closes=247`, `work_denials=425`, `storage_denials=120`, `cleanup_denials=54`, `integrity_denials=2345`, `preflight_ok=1081`, `preflight_err=131`, `unwinds=16`.
- **`PROP-002` (debug & release):** `seeds=64`, `pass=11`, `work_denials=34`, `storage_denials=17`, `zero_work=2`.
- **`FUZZ-001` (debug & release):** `wire=512(agg=43,malformed=318,static_corr=96,dyn_corr=55)`, `encode=128`, `custody=64(decode=34,corr=14,oracle=12,profile=4)`, `samples=12`.
- **`SOAK-001`:** `cycles=200`, `positive=60`, `negative=80`, `multi_gen=60`; debug `rss_kib=(27468,27644,27644)` (`drift_kib=176`), release `rss_kib=(10076,10124,10124)` (`drift_kib=48`, identical to Arnold).
- **`DESTROY-ORDER-001` & `002`:** `subprobes=A,B,C lifo_events=5 ooo_retained=64 missing_retained=16`; `positive_scopes=5 negative_scopes=5`.
- **`HOST-PRESSURE-001` (debug & release):** `pairs=reserve_vec,try_box,t2_early_and_mid_enomem_vs_counted_limit status=PASS`.

### 4.4 Independent out-of-tree Wave 3 mutation spot-check `[E]`

Executed separately (one single-line mutation at a time to eliminate cross-mutation interference) in disposable `git archive` scratch `/home/antigravity/s3-mut/rt` outside `/tmp/s3/recovery/restored`, then deleted:

| Mutant | Exact single-line mutation | Observed result |
| --- | --- | --- |
| **`W3-M01`** (`fixture/attempt.rs:705`) | Omit `cleanup.destroyed();` in `Attempt::with_temporary_scope` | **KILLED:** `DESTROY-ORDER-001` exit `101` (`attempt.rs:3049:13`) & `DESTROY-ORDER-002` exit `101` (`trap_plan.rs:4107:14`). Build peak `6,377 MiB` / `0` swap. |
| **`W3-M06`** (`trap_plan.rs:383`) | Replace `self.observed = Some(seal.consume());` with `let _ = seal.consume();` | **KILLED:** `POSITIVE-T2-DIAGNOSTIC` exit `101` (`trap_plan.rs:454:35`) & `POSITIVE-T2-001` exit `101` (`trap_plan.rs:3178:14`). Orthogonal `DESTROY-ORDER-001` passed (`exit 0`). Incremental build `35.8 s`, peak `2,976 MiB`. |

Disposable scratch `/home/antigravity/s3-mut` deleted (`yes`); restored repository `/tmp/s3/recovery/restored` confirmed clean (`0` status lines, `HEAD = 3dc5f2cf2d045f1189c713d828f1132da2672881`).

---

## 5. Scope Boundary Confirmation

**Verified in this review (`gregkrsak/bowfin#143` Wave 3 & `W2B-M03` closure):**

- **Item A (Dynamic analysis & offline limitations):** `L-SAN-01`–`L-SAN-04` verified `[E/L]`; live Valgrind `3.22.0` Memcheck (`5` runs across debug & release) + `LD_PRELOAD` LSan/ASan-alloc spot-checks (`4` runs) all exit `0`, `0` errors, `0` B at exit (noting `W3-O3` scope distinction).
- **Item B (Property & structured fuzzing):** `PROP-001`, `PROP-002`, and `FUZZ-001` (`512` wire + `128` token-tree encode + `64` custody) + byte-identical `13`-file `fuzz-corpus` verified `[E]` (subject to `W3-M02` report erratum).
- **Item C (Soak, destruction-order, host-memory-pressure):** `SOAK-001`, `DESTROY-ORDER-001`, `DESTROY-ORDER-002`, `HOST-PRESSURE-001`, plus independent out-of-tree kills of `W3-M01` and `W3-M06` verified `[E]` (subject to `W3-M01`, `W3-M03`, `W3-M04` report errata).
- **Item D (Positive T2 custody qualification):** `trap_plan_t2_positive_custody` and `POSITIVE-T2-001` verified `[E]` across debug, release, Valgrind, LSan, and ASan-alloc (`MIN_T2_WORK = 698,713`, `MIN_T2_STORAGE = 3,145,728`, `84` disposals, `seals_consumed = 1`, `publication = false`).
- **Wave 2B Minor closure:** **`W2B-M03` CLOSED `[E]`** (`9/9` `THREAD-001` `require_sync` probes passed with `E0277`, exact attribution parity); `W2B-M01` hook-free suffix preserved (`0` new `TrapProbe` variants; prose correction per `W3-M04`); `W2B-M02` `[E]`/`[A]`/`[L]` convention adopted (subject to `W3-M01` erratum).
- **Regressions:** Wave 1A (`26/26`) + Wave 1B `AUTH-005` (`1/1`) compile-fail via unmodified committed harness, all `46` prior targeted runtime controls (debug & release), and Clippy strict/non-fatal parity verified `[E]` (regression only; no new credit).

**Remains uncredited / open:**

- Still-open Wave 1 negative items: `RESOURCE-003`, `SELECT-002` runtime lowerer, `AUTH-002`, `AUTH-003`, `AUTH-006`, numeric stale-generation `AUTH-005` (per owner ruling `7717680319`), dedicated `REP-*` (`REP-001`–`005`) and `LEDGER-*` (`LEDGER-001`–`007`) matrices.
- Unavailable offline dynamic tools (`[L]`): nightly Miri (`L-SAN-01`), compiler-instrumented Rust `-Zsanitizer=*` (`L-SAN-02`), Rust/C UBSan (`L-SAN-03`), Clang static ASan runtime (`L-SAN-04`).
- Production source changes (`0` made), Stage N2/N3 code emission or execution, `staging` (`71feb4d7…`), `prod` (`ac0382ea…`), PRs, and merge authorization.

**Authority boundary:** This review grants no owner acceptance, merge authority, continuation authority, or credit beyond its recommendation. **Merge authorization: NOT GRANTED BY THIS REVIEW.**
