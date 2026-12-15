# BED-038 Stage N1 `trap` T2 Wave 3 — dynamic analysis, deterministic property and structured fuzzing, soak and destruction-order hardening, host-memory-pressure separation, and positive T2 custody

**Agent:** Arnold (Primary Implementation Engineer), executed in Antigravity / Gemini 4 Carbon High
**Tracking issue:** `gregkrsak/bowfin` Issue #143 (`BED-038 N1: trap T2 Wave 3 (Hardening & Positive Custody)`), parent Issue #117
**Accepted baseline disposition:** Issue #145 & `cybersecurity-evidence` `18553c6ce87ca5e0d5767e26ea43ee5e443816d6` (accepted Wave 2B checkpoint `56d8d9f8c452d70cb7441eb1290461d6b924f5e7`)
**Campaign direction:** Issue #117, comments `7242496924`, `7716999592`, and `7717680319`
**Controlling charter:** `gregkrsak/klyxr-ai-governance` `prod` (`8a29fc64a58b6543a51d24b7f419394ec24d6407`), `agents/arnold/CHARTER.md`
**Accepted candidate baseline:** Wave 2B checkpoint `56d8d9f8c452d70cb7441eb1290461d6b924f5e7`, tree `a7582c7629e5a2ac29a05ea42007d4197282e29d`
**Archived evidence baseline:** `gregkrsak/bowfin` `cybersecurity-evidence` at `18553c6ce87ca5e0d5767e26ea43ee5e443816d6`

**Evidence classification tags used across all tables and claims (`W2B-M02` hygiene):**
- **`[E]`** — executed and verified directly in this Wave 3 run (exact receipts archived under `receipts/`);
- **`[A]`** — analytical / source-inspection claim (never presented as an executed runtime measurement);
- **`[L]`** — explicit offline host or pinned-toolchain limitation (empirically probed and recorded with exact exit codes under `receipts/sanitizers/`, never simulated or silently skipped).

## 1. Disposition

**ENGINEERING COMPLETE — INDEPENDENT REVIEW PENDING (MERGE NOT AUTHORIZED).**

All four authorized Wave 3 engineering tracks on `gregkrsak/bowfin#143` (A. offline sanitizers and binary dynamic analysis across LeakSanitizer, AddressSanitizer allocator runtime, and Valgrind 3.22.0 Memcheck with explicit `[L]` records for unavailable nightly/static components; B. zero-dependency deterministic property-based accounting/custody suites `PROP-001`/`PROP-002` and structured `BWN1PLAN` v2 representation/custody fuzzing `FUZZ-001` with exported binary seeds and reproducers; C. 200-cycle soak `SOAK-001`, innermost-first destruction-order controls `DESTROY-ORDER-001`/`DESTROY-ORDER-002` plus 6/6 out-of-tree destruction-order and sensitivity mutations `W3-M01`–`W3-M06`, and Linux `RLIMIT_AS` kernel `ENOMEM` vs. Bowfin counted-limit separation `HOST-PRESSURE-001`; D. fresh debug and release qualification of positive T2 custody `trap_plan_t2_positive_custody` and `POSITIVE-T2-001`) plus explicit Wave 2B Minor closures (`W2B-M01`–`W2B-M03`, including 9/9 executed `require_sync` compile-fail probes) completed atop the authenticated Wave 2B checkpoint under pinned Rust `1.80.0` using `-j 1` on every Cargo command. Every candidate change is strictly append-only inside `#[cfg(test)]` blocks across two files (`compiler/execution/native/fixture/attempt.rs` and `compiler/execution/native/trap_plan.rs`); zero production lines were modified, zero `Cargo.toml` or `Cargo.lock` edits were made, no external crate was introduced, and no production defect or specification ambiguity was uncovered.

The Wave 3 candidate checkpoint is committed locally on `bed-038-n1-implementation` as one direct child of accepted Wave 2B (`[E]`):

```text
Branch              bed-038-n1-implementation
Commit              3dc5f2cf2d045f1189c713d828f1132da2672881
Tree                1e1c7b942a30b7046ad13635022d021085739e50
Sole parent         56d8d9f8c452d70cb7441eb1290461d6b924f5e7
Parent tree         a7582c7629e5a2ac29a05ea42007d4197282e29d
Grandparent         2c8a9b19a8e4cef7f60d1a6754c36b3bb16eceb8
Author / Committer  Arnold (Bowfin) <1382511+gregkrsak@users.noreply.github.com>
Indexed paths       571 (549 x 100644, 22 x 100755)
Subject             test: verify trap T2 Wave 3 hardening and positive custody
Body                Authored by Arnold (Antigravity / Gemini 4 Carbon High) at Greg Krsak's direction.
Changed paths       M compiler/execution/native/fixture/attempt.rs   +919 -0
                    M compiler/execution/native/trap_plan.rs         +1464 -0
Total               2 files changed, 2383 insertions(+), 0 deletions(-)
Final inventory     d2cba68259877bbc0b2dcb4bf27b95a7a26105099dd5f44a890407aca321f48e
Continuation modes  cde361f66f3c328cd1008d7cf8f13be5154a1cc9e2c11f6b8ea4ef01d2243b23
Delta reversal      reverse-applying HEAD delta yields a7582c7629e5a2ac29a05ea42007d4197282e29d
```

## 2. Startup, governance, and baseline authentication `[E]`

The live Arnold charter was retrieved from `gregkrsak/klyxr-ai-governance` `prod` (`8a29fc64a58b6543a51d24b7f419394ec24d6407`, `agents/arnold/CHARTER.md`, Git blob `bac352eaaba3c9a03d00e6d4597fbdbbc22409e0`) and read in full alongside Issue #117 comments `7242496924`, `7716999592`, and `7717680319`, Issue #145, Issue #143, and Sarah's Wave 2B independent technical review (`BED-038/trap-T2/Wave-2B/review/Sarah-BED038-N1-Trap-T2-Wave-2B-Technical-Review.md` at `cybersecurity-evidence` `18553c6ce87ca5e0d5767e26ea43ee5e443816d6`).

`BED-038-N1-trap-T2-Wave-2B.zip` was reassembled from `BED-038/trap-T2/Wave-2B/package/BED-038-N1-trap-T2-Wave-2B.zip.part-000` through `part-010` and authenticated via `verify_wave.py` (`valid: true`) and `verify-wave-two-b-package.sh` (`INDEPENDENT_RECOVERY PASS`) before making any edit:

| Authenticated input | Evidence | Bytes | SHA-256 |
| --- | :---: | ---: | --- |
| `agents/arnold/CHARTER.md` | `[E]` | 22,598 | `d534ece1121adf5406ca7d26cb5ae6ebc6ae5e9514ebfdea1062b2e5830d8fd7` |
| `BED-038-N1-trap-T2-Wave-2B.zip` | `[E]` | 91,193,318 | `11f3a39a777663efcaed5a0cb7b18239af0ce2e378160a1557343d4ada29cf36` |
| `Sarah-BED038-N1-Trap-T2-Wave-2B-Technical-Review.md` | `[E]` | 21,359 | `1c5e435a33d0d470c41b9f7b48e745ea9321c63e94dd515ee5d4c07724d6f7b6` |
| `BED-038-N1-trap-T2-Wave-2A.zip` | `[E]` | 81,481,360 | `7f28b34335dd3b0b1dfc9bfa5cdfbad0fb2e5bf2d1f1f79b5697f526ee2330cd` |
| `Sarah-BED038-N1-Trap-T2-Wave-2A-Technical-Review.md` | `[E]` | 22,514 | `64c8999432add0a08e85707e6da95a0626d1f8fcfd7737e33931ea35ff6b7752` |
| `BED-038-N1-trap-T2-Wave-1C.zip` | `[E]` | 38,130,083 | `71a638f2017f1c9ea7b61055aa7ee4c1fda2bfc4f90b42f7401fd121cd819f6a` |
| `BED-038-N1-trap-T2-Wave-1B.zip` | `[E]` | 14,180,222 | `70925beed38878257ff81949b12df30db528c5aa6e77d88b4d44c6b9007d992f` |
| `BED-038-N1-trap-T2-Wave-1A.zip` | `[E]` | 26,601,966 | `a5b9bcd54b09d4bb2901946cc8e78a870e5218b8ae949326e724cbb33bdaaebf` |
| `rust-trap-object.bin` | `[E]` | 28,920 | `b36d92fca336ea476b1326454667285d9d8ac08a6ed30582da0372fd531584aa` |
| `rust-compute-object.bin` | `[E]` | 61,219 | `b604ab3bc5d92f311e187954bed401291058399b691a6cf928c93411913b33a6` |
| Pinned `verify-rustc-164250.py` | `[E]` | 22,946 | `efcc3bcb0dac9cf6154ce86f4c042ec815542e3ddbd2d5511845bc6c69594f93` |
| `tools/rustc-164250/allowlist.json` | `[E]` | 97 | `44475da1b95639af50e9b35583a19780d57731da2995ef566afa8f33f5e8bf52` |
| Wave 1B `AUTH-005` `case-input.json` | `[E]` | 625 | `56e0eb1dbbcf48736405e12ddc78b67b354e0ecd3fe1028835f6dff7dee42cde` |

The reconstructed Wave 2B starting candidate verified identically at branch `bed-038-n1-implementation`, commit `56d8d9f8c452d70cb7441eb1290461d6b924f5e7`, tree `a7582c7629e5a2ac29a05ea42007d4197282e29d`, sole parent `2c8a9b19a8e4cef7f60d1a6754c36b3bb16eceb8`, `571` indexed paths, and stage inventory `d630e65857955a50c11a514f8b107667451098c7ec4267ea1777aaa006cf1b3f`. All eight canonical repository governance and architecture files remained unchanged (`[E]`):

| Canonical repository file | Evidence | Bytes | SHA-256 |
| --- | :---: | ---: | --- |
| `AGENTS.md` | `[E]` | 2,759 | `c95aca9bbd8017cab98dcebe70cc2ca458c916be1d587d7fd58d57409eb8433a` |
| `docs/ai/BOWFIN_CONTEXT.md` | `[E]` | 56,723 | `02ce600c6fa15640e684aa08c5c55b24c0b6e54f73dc714d9dfbb7b4e0ba517d` |
| `docs/ai/DESIGN_PRINCIPLES.md` | `[E]` | 10,773 | `b4c7b2f5255b242808df04e19ad6158fa8ff4ac70068662ba2b92d8ba06f47bd` |
| `docs/ai/LANGUAGE_DECISIONS.md` | `[E]` | 86,966 | `a8f7eb6c343727b1b95954171bf5907ab83c0eeefde62739e89974846fadda14` |
| `docs/ai/ARCHITECTURE.md` | `[E]` | 81,825 | `46b6d9d5bd0c4aae1492cb608ca04e148cad6fa08e33cbc3570a75bd59e07395` |
| `docs/ai/TOOLCHAIN_CONSTRAINTS.md` | `[E]` | 5,423 | `fb2035f7b4809d284982b352d7a2b52085f99b1375dec272f809add96d845972` |
| `docs/ai/OPEN_QUESTIONS.md` | `[E]` | 42,575 | `64f6f1fd19246db31235fd908c33ba39b37022ebca0fa17595dde46b324fa931` |
| `docs/ai/BOWFIN_AI_CONTEXT_BUNDLE.md` | `[E]` | 285,003 | `ab48f8cf6c3046a4708c4f669e842a056b88549adb948721f5e2d6263522ccc9` |

## 3. Host environment, pinned Rust 1.80.0 (`-j 1` discipline), and peak resource envelope `[E]`

All builds, dynamic checks, and validations executed offline (`CARGO_NET_OFFLINE=true`, `--offline --locked`) on a dedicated Linux `x86_64` VM (`Ubuntu 24.04`, `7,958 MiB` RAM, `8,191 MiB` swap, `2` vCPUs, `98 GiB` disk) under pinned Rust `1.80.0` matching `rust-toolchain.toml:1–3`:

```text
rustc 1.80.0 (051478957 2024-07-21)   commit-hash 051478957371ee0084a7c0913941d2a8c4757bb9
host x86_64-unknown-linux-gnu         cargo 1.80.0 (376290515 2024-07-16)
rustfmt 1.7.0-stable (0514789 2024-07-21)   clippy 0.1.80 (0514789 2024-07-21)
gcc (Ubuntu 13.3.0-6ubuntu2~24.04.1) 13.3.0   valgrind-3.22.0
```

**Strict single-job discipline:** Every `cargo` command across all phases (`cargo check`, Strict Clippy, Non-fatal Clippy, debug `--lib` build and unit suite, release `--release --lib` build and unit suite, and all six out-of-tree Wave 3 mutation builds) executed with **`-j 1`**, and all metadata compile-fail regression slices executed with **`--jobs 1`**. Across all recorded phases (`receipts/validation-metrics.json`), peak host RAM was **`3,151.96 MiB` (`3.08 GiB`, well below the `8 GiB` ceiling)** and peak swap was **`0.05 MiB` (`~0 MiB`)**.

## 4. Source-boundary census (`100% #[cfg(test)]`-only) and Wave 2B Minor hygiene

### 4.1 Append-only `#[cfg(test)]` source census `[E/A]`

Only two files changed from Wave 2B (`56d8d9f8c452d70cb7441eb1290461d6b924f5e7`), both strictly append-only (`0` deletions) inside `#[cfg(test)]` compilation boundaries:

| Modified candidate file | Evidence | Diff stat | Total lines | Bytes | SHA-256 |
| --- | :---: | :---: | ---: | ---: | --- |
| `compiler/execution/native/fixture/attempt.rs` | `[E]` | `+919 / -0` | `3,211` | 133,200 | `29b3e2eabaf563ea9681dba180216a03eb624d3c4d172efa5dda76872d0e1f57` |
| `compiler/execution/native/trap_plan.rs` | `[E]` | `+1,464 / -0` | `4,447` | 187,618 | `ab1d1a0b8ab61384e4100d96aa70e7bd951c048e81df446dbb062a6fe0aa01c4` |

1. **`compiler/execution/native/fixture/attempt.rs` (`fixture/attempt.rs:2292–3211`):**
   - Lines `1–2291` are untouched byte-for-byte (`Request::fixture` remains at `fixture/attempt.rs:375`; `Drop for CleanupScope` at `fixture/attempt.rs:298–321`; `Drop for Temporary` at `fixture/attempt.rs:339–347`; `Attempt::with_temporary_scope` at `fixture/attempt.rs:697–710`; `Attempt::release_destroyed` at `fixture/attempt.rs:885–900`; `Attempt::reserve_vec` at `fixture/attempt.rs:909–955`; `Attempt::try_box` at `fixture/attempt.rs:959–987`; `Attempt::preflight_trap_retirement` at `fixture/attempt.rs:1027–1074`).
   - Appended inside the existing `#[cfg(test)] mod tests`: pure-Rust `SplitMix64` and `ShadowModel` accounting/custody conservation suite `prop_001_accounting_and_custody_conservation` (`fixture/attempt.rs:2386–2963`) and 4-layer LIFO / out-of-order / missing-destruction suite `destroy_order_001_component_lifo_and_violations` (`fixture/attempt.rs:2978–3210`).
2. **`compiler/execution/native/trap_plan.rs` (`trap_plan.rs:2984–4447`):**
   - Gated in its entirety by `#[cfg(test)] mod trap_plan;` at `compiler/execution/native/mod.rs:190–191` and verified absent from both ordinary debug and ordinary `-C opt-level=3` release `libbowfin_compiler.rmeta` `.dep-info` listings (`receipts/wave-three-ordinary-debug.dep-info`, `receipts/wave-three-ordinary-release.dep-info`, `receipts/ordinary-test-route-exclusion.log`) `[E]`.
   - Lines `1–2983` are untouched byte-for-byte. Appended `#[cfg(test)] mod wave_three` (`trap_plan.rs:2998–4447`) containing six Wave 3 integrated tests:
     - `positive_t2_001_exact_custody_accounting_and_retirement_audit` (`trap_plan.rs:3165–3269`);
     - `prop_002_t2_custody_budget_conservation` (`trap_plan.rs:3273–3380`);
     - `fuzz_001_structured_codec_and_custody` (`trap_plan.rs:3602–3924`);
     - `soak_001_repeated_custody_and_rejection_cycles` (`trap_plan.rs:3943–4091`);
     - `destroy_order_002_t2_innermost_first_and_retirement` (`trap_plan.rs:4095–4159`);
     - `host_pressure_001_os_rlimit_vs_counted_denial` (`trap_plan.rs:4199–4446`).

Both the pinned TC-001 scanner (`verify-rustc-164250.py` across all `276` scanned Rust files, `7` excluded fixtures/probes) and the in-tree `scripts/verify-rustc-164250.py` on both modified files report `0 reviewed bounded aggregates` (`receipts/tc001-source-guard-validation.stdout`, `receipts/tc001-intree-changed-files.stdout`) `[E]`.

### 4.2 Wave 2B Minor hygiene and observation closures (`W2B-M01`–`W2B-M03`, `W2B-O3`–`W2B-O5`)

| Wave 2B review item | Wave 3 disposition & verification | Evidence |
| --- | --- | :---: |
| **`W2B-M01`** — Pre-seal test-hook boundary disclosure | **Disclosed & frozen:** Wave 3 adds **zero** `TrapProbe` variants and makes **zero** edits in `trap_plan.rs:1–2983`. For record completeness, Wave 2B narrowed the hook-free suffix from *"at or after retirement preflight"* to *"at or after `TrapSeal` construction"* by adding pre-seal `match self.probe()` arms at the retirement-preflight site (`trap_plan.rs:358–372`, owner-accepted on `gregkrsak/bowfin#145`). `TrapSeal` construction (`trap_plan.rs:377–384`) and `TrapSeal::consume` (`trap_plan.rs:242–247`) remain 100% hook-free, and every Wave 3 integrated test invokes nominal `run_trap_custody` (`trap_plan.rs:389–411`, `control: None`). | `[A/E]` |
| **`W2B-M02`** — Executed `[E]` vs. analytical `[A]` vs. limitation `[L]` labeling | **Enforced across all sections:** Every table in this report carries an explicit `Evidence` column (`[E]`, `[A]`, `[L]`). For historical clarity on Wave 2B §5.2 (`UNWIND-001`), only `unwind_001_pre_retirement` (`trap_plan.rs:2694–2763`, asserting `control.reached` on lines `2715–2729`) verifies `reached == 0x1fff` `[E]`; the reach masks at the three earlier panic sites (`0x3` at `trap_plan.rs:1174`, `0xf` at `trap_plan.rs:299`, `0x3f` at `trap_plan.rs:161`) are analytical `[A]` because `TrapControl` drops inside `catch_unwind`. | `[A/E]` |
| **`W2B-M03`** — Executed `!Sync` compile-fail coverage for all 12 `THREAD-001` types | **Closed with 9/9 executed `require_sync` compile-fail probes:** `receipts/thread-001-sync-closure/verify-wave-three-thread-sync.py` executed 9 dedicated single-type `require_sync<T: Sync>()` metadata compile-fail cases (`receipts/thread-001-sync-closure/thread-001-sync-cases.json` -> `receipts/thread-001-sync-closure/results/summary.json`) on tree `1e1c7b942a30b7046ad13635022d021085739e50`, upgrading `!Sync` for `CleanupScope`, `AdmittedAttempt`, `Budget`, `codec::Encoded`, `NativePlanV1`, `Contract`, `TrapRequest`, `Request`, and `Fixture` from `[A]` to `[E]` (`E0277`, `12/12` types now `[E]` for both `!Send` and `!Sync`). | `[E]` |
| **`W2B-O3`** — Semantic verification in `verify_report_citations.py` | **Upgraded:** `receipts/verify_report_citations.py` now verifies semantic test/function identifier anchors within the cited `file:line` window in `HEAD`, in addition to line bounds, byte counts, and 64-hex SHA-256 digests (`receipts/report-citation-audit.json`, `0` errors). | `[E]` |
| **`W2B-O4` & `W2B-O5`** — Explicit profile env enforcement & physical-free observation on integrated unwinds | `run_wave_3_validations.py` passes `BOWFIN_EXPECT_DEBUG_ASSERTIONS=true` on all 55 debug targeted runs and `false` on all 55 release targeted runs; Valgrind 3.22.0 Memcheck and `LD_PRELOAD=liblsan.so`/`libasan.so` directly observe physical `allocs == frees` and `0` bytes in use at exit across all four integrated `UNWIND-001` tests (§5.1). | `[E]` |

Executed `W2B-M03` `!Sync` closure summary (`receipts/thread-001-sync-closure/results/summary.json` on tree `1e1c7b942a30b7046ad13635022d021085739e50`):

| Case ID | Target type | Evidence | Calibrate `.rmeta` | Reject exit & code | Attributed primary diagnostics |
| --- | --- | :---: | ---: | :---: | ---: |
| `THREAD-001-cleanup-scope-sync` | `CleanupScope<'_, '_>` | `[E]` | `12,175,870` B (exit `0`) | Exit `1`, `E0277` | `3` |
| `THREAD-001-admitted-attempt-sync` | `AdmittedAttempt<'_, '_>` | `[E]` | `12,175,902` B (exit `0`) | Exit `1`, `E0277` | `3` |
| `THREAD-001-budget-sync` | `Budget<'_, '_, '_>` | `[E]` | `12,175,854` B (exit `0`) | Exit `1`, `E0277` | `4` |
| `THREAD-001-encoded-sync` | `codec::Encoded<'_>` | `[E]` | `12,175,846` B (exit `0`) | Exit `1`, `E0277` | `3` |
| `THREAD-001-plan-sync` | `NativePlanV1<'_>` | `[E]` | `12,175,854` B (exit `0`) | Exit `1`, `E0277` | `2` |
| `THREAD-001-contract-sync` | `Contract<'_>` | `[E]` | `12,175,814` B (exit `0`) | Exit `1`, `E0277` | `2` |
| `THREAD-001-trap-request-sync` | `TrapRequest<'_>` | `[E]` | `12,175,838` B (exit `0`) | Exit `1`, `E0277` | `3` |
| `THREAD-001-request-sync` | `Request` | `[E]` | `12,175,686` B (exit `0`) | Exit `1`, `E0277` | `3` |
| `THREAD-001-fixture-sync` | `Fixture` | `[E]` | `12,175,686` B (exit `0`) | Exit `1`, `E0277` | `2` |

## 5. Wave 3 engineering register (`gregkrsak/bowfin#143` Items A–D)

### 5.1 Item A — Sanitizers and binary dynamic analysis (`receipts/sanitizers/`)

#### 5.1.1 Empirical offline toolchain probes and explicit `[L]` limitations

Every sanitizer and dynamic-analysis component requested in Issue #143 was probed offline before execution (`receipts/sanitizers/probe-*`, `receipts/sanitizers/rust-1.80.0-sysroot-sanitizers.json`, `receipts/sanitizers/sanitizer-summary.json`):

| Limitation ID | Component probed | Evidence | Observed exit | Exact offline host / pinned-toolchain reason |
| --- | --- | :---: | :---: | --- |
| `L-SAN-01` | Miri (`cargo +1.80.0 miri --version`) | `[L]` | `1` | `miri` is a nightly-only Rust component absent from the pinned stable `1.80.0-x86_64-unknown-linux-gnu` toolchain; switching toolchains or using nightly violates `rust-toolchain.toml:1–3` and `TC-001`. |
| `L-SAN-02` | Compiler-instrumented Rust ASan / LSan (`rustc +1.80.0 -Zsanitizer=address\|leak\|memory\|thread`) | `[L]` | `1` | Pinned stable `rustc 1.80.0` rejects `-Z` unstable flags (`error: the option -Z is only accepted on the nightly compiler`), and `RUSTC_BOOTSTRAP` subversion is forbidden. Allocator-level `LD_PRELOAD=liblsan.so` and `LD_PRELOAD=libasan.so` plus binary-level Valgrind `3.22.0` Memcheck were executed instead; out-of-tree calibration (`cal-asan-oob-limitation-probe` exit `0` vs. `cal-valgrind-oob-probe` exit `99`) empirically separates missing compiler inline redzones from Valgrind binary memory checking. |
| `L-SAN-03` | UndefinedBehaviorSanitizer (Rust / C) | `[L]` | `1` (Rust) / `0` (GCC C) | Pinned `rustc 1.80.0` rejects `-Zsanitizer` and its sysroot contains only `librustc-stable_rt.{asan,lsan,tsan}.a` (no `.ubsan.a`). Host GCC `13.3.0` `-fsanitize=undefined` links C probes (`exit 0`), but Stage N1 `trap` T2 executes 100% pure Rust in-process and links or executes zero C or emitted native objects (`TrapSeal` retires plan bytes without code emission or execution). |
| `L-SAN-04` | Host Clang `18.1.3` `-fsanitize=address,leak,undefined` | `[L]` | `1` | Ubuntu 24.04 VM lacks `/usr/lib/llvm-18/lib/clang/18/lib/linux/libclang_rt.asan-x86_64.a` offline; GCC `13.3.0` shared runtimes (`/usr/lib/gcc/x86_64-linux-gnu/13/lib{lsan,asan,ubsan}.so`) are installed and used for preload checks. |

#### 5.1.2 Out-of-tree positive-detection calibration probes `[E]`

Before testing `bowfin_compiler`, three synthetic out-of-tree Rust `1.80.0` fault binaries (`128`-byte `std::mem::forget` leak, `std::alloc::dealloc` double-free, and `+4`-byte out-of-bounds `write_volatile` past a `16`-byte `Vec<u8>`) calibrated every dynamic tool (`receipts/sanitizers/cal-*`):

| Calibration receipt | Injected fault | Dynamic tool | Evidence | Observed exit & detection |
| --- | --- | --- | :---: | --- |
| `cal-lsan-leak-probe` | `128` B forgotten `Box` | `LD_PRELOAD=liblsan.so` (`LSAN_OPTIONS=exitcode=88`) | `[E]` | Exit `88` (`detected memory leaks`) |
| `cal-asan-leak-probe` | `128` B forgotten `Box` | `LD_PRELOAD=libasan.so` (`detect_leaks=1`) | `[E]` | Exit `1` (`detected memory leaks`) |
| `cal-asan-double-free-probe` | Raw `dealloc(p, l)` twice | `LD_PRELOAD=libasan.so` (`quarantine_size_mb=4`) | `[E]` | Exit `1` (`attempting double-free`) |
| `cal-asan-oob-limitation-probe` | `+4` B heap OOB store | `LD_PRELOAD=libasan.so` (uninstrumented binary) | `[E]` | Exit `0` (empirically demonstrates `L-SAN-02` boundary) |
| `cal-valgrind-leak-probe` | `128` B forgotten `Box` | `valgrind --error-exitcode=99 --leak-check=full` | `[E]` | Exit `99` (`128 bytes in 1 blocks are definitely lost`) |
| `cal-valgrind-oob-probe` | `+4` B heap OOB store | `valgrind --error-exitcode=99` | `[E]` | Exit `99` (`Invalid write of size 1 ... 4 bytes after a block of size 16`) |

#### 5.1.3 Executed dynamic analysis on unmodified Rust `1.80.0` `bowfin_compiler` `[E]`

All `16` T2 positive, Wave 3, `PARTIAL-001`, and `UNWIND-001` targets ran under `LD_PRELOAD=liblsan.so` (`16/16` exit `0`) and `LD_PRELOAD=libasan.so` (`ASAN_OPTIONS=detect_leaks=1:verify_asan_link_order=0:halt_on_error=1:quarantine_size_mb=4`, `16/16` exit `0`; note that under ASan's default `256 MiB` quarantine pool, `SOAK-001`'s `16 MiB` steady-state RSS guard immediately tripped at `117,652 KiB`, independently confirming `SOAK-001`'s physical-memory sensitivity, whereas bounding `quarantine_size_mb=4` stabilized RSS drift at `184 KiB`). Thirteen representative targets — including positive T2, `PROP-001` (`738,637` allocations across 512 seeds and 16 unwinds), `DESTROY-ORDER-001`/`002`, `PARTIAL-001` stages 6/8/9, and **all five `UNWIND-001` tests** — ran under Valgrind `3.22.0` Memcheck (`--error-exitcode=99 --leak-check=full --show-leak-kinds=all --errors-for-leak-kinds=definite,indirect`), proving `0` invalid reads/writes, `0` uninitialized branches, exact `allocs == frees`, and `0 bytes in 0 blocks` in use at exit (`receipts/sanitizers/sanitizer-summary.json`):

| Target ID | Evidence | LSan preload | ASan-alloc preload | Valgrind Memcheck (`allocs` / `frees` / `bytes_allocated` / `in_use_at_exit`) |
| --- | :---: | :---: | :---: | --- |
| `POSITIVE-T2-DIAGNOSTIC` | `[E]` | Exit `0` | Exit `0` | Exit `0` (`1,015` / `1,015` / `5,146,707` B / `0` B at exit, `0` errors) |
| `POSITIVE-T2-001` | `[E]` | Exit `0` | Exit `0` | Exit `0` (`1,193` / `1,193` / `17,385,080` B / `0` B at exit, `0` errors) |
| `PROP-001-accounting` | `[E]` | Exit `0` | Exit `0` | Exit `0` (`738,637` / `738,637` / `244,763,480` B / `0` B at exit, `0` errors) |
| `PROP-002-t2-budget` | `[E]` | Exit `0` | Exit `0` | Covered by LSan + ASan-alloc (64 full T2 lowerings; `[E]` preload) |
| `FUZZ-001-structured` | `[E]` | Exit `0` | Exit `0` | Covered by LSan + ASan-alloc (704 codec/custody cases; `[E]` preload) |
| `SOAK-001-cycles` | `[E]` | Exit `0` | Exit `0` | Covered by LSan + ASan-alloc (200 T2/multi-gen cycles; `[E]` preload) |
| `DESTROY-ORDER-001` | `[E]` | Exit `0` | Exit `0` | Exit `0` (`3,100` / `3,100` / `7,504,209` B / `0` B at exit, `0` errors) |
| `DESTROY-ORDER-002` | `[E]` | Exit `0` | Exit `0` | Exit `0` (`1,105` / `1,105` / `9,851,870` B / `0` B at exit, `0` errors) |
| `PARTIAL-001-stage6` | `[E]` | Exit `0` | Exit `0` | Exit `0` (`1,019` / `1,019` / `5,204,473` B / `0` B at exit, `0` errors) |
| `PARTIAL-001-stage8` | `[E]` | Exit `0` | Exit `0` | Exit `0` (`1,019` / `1,019` / `5,204,527` B / `0` B at exit, `0` errors) |
| `PARTIAL-001-stage9` | `[E]` | Exit `0` | Exit `0` | Exit `0` (`1,019` / `1,019` / `5,204,349` B / `0` B at exit, `0` errors) |
| `UNWIND-001-component` | `[E]` | Exit `0` | Exit `0` | Exit `0` (`929` / `929` / `497,089` B / `0` B at exit, `0` errors) |
| `UNWIND-001-after-admission` | `[E]` | Exit `0` | Exit `0` | Exit `0` (`939` / `939` / `3,701,712` B / `0` B at exit, `0` errors) |
| `UNWIND-001-owner-boundary` | `[E]` | Exit `0` | Exit `0` | Exit `0` (`989` / `989` / `4,144,081` B / `0` B at exit, `0` errors) |
| `UNWIND-001-after-encode` | `[E]` | Exit `0` | Exit `0` | Exit `0` (`1,018` / `1,018` / `5,193,316` B / `0` B at exit, `0` errors) |
| `UNWIND-001-pre-retirement` | `[E]` | Exit `0` | Exit `0` | Exit `0` (`1,019` / `1,019` / `5,206,593` B / `0` B at exit, `0` errors) |

### 5.2 Item B — Deterministic property-based and structured fuzzing (`[E]`, zero external crates)

1. **`PROP-001` — Component accounting, multi-generation, and retirement-preflight conservation (`prop_001_accounting_and_custody_conservation` at `fixture/attempt.rs:2386–2963`):**
   - Uses a deterministic pure-Rust `SplitMix64` PRNG across `512` seeds (`1..=3` sequential generations per seed on `Request(FunctionId(3))`, `128` clean conservation seeds and `384` fault-injecting seeds) paired with an independent `ShadowModel` (`fixture/attempt.rs:2312–2382`) verifying after **every** operation (`work`, `reserve_allocation`, `reserve_vec`, `try_box`, `Temporary` nested scopes, foreign-scope misuse, `preflight_trap_retirement`, controlled unproved unwinds, and `finish_closed()`) that `work_spent + work_left == work_initial`, `storage_live + storage_left == storage_initial`, `storage_peak >= storage_live`, `cleanup_reserved == 1 + sum(open_scopes.reserved)`, sticky `first` error never overwrites, post-error retry is a zero-mutation no-op, and unreconciled unwinds permanently block subsequent generation issuance with `Integrity("N1 prior attempt unreconciled")`.
   - **Debug & release parity `[E]`:** `seeds=512`, `ops=19,458`, `clean_closes=247`, `work_denials=425`, `storage_denials=120`, `cleanup_denials=54`, `integrity_denials=2,345`, `preflight_ok=1,081`, `preflight_err=131`, `unwinds=16` (`receipts/PROP-001-accounting.stderr`, `receipts/release-parity/PROP-001-accounting.stderr`).
2. **`PROP-002` — Integrated T2 custody budget-space conservation (`prop_002_t2_custody_budget_conservation` at `trap_plan.rs:3273–3380`):**
   - Evaluates `64` deterministic `(W, S)` budget points straddling the exact T2 thresholds `(MIN_T2_WORK = 698,713, MIN_T2_STORAGE = 3,145,728)` on fresh one-shot `TrapRequest` accounts (`W in {0, 1, 32, 428, 21967, 92320, 472018, 575000, 669632, 698712, 698713..=735000}`, `S in {0, 1572863, 1572864, 3072564, 3145727, 3145728..=3200000}`). Verifies exact separation: iff `W >= 698,713 && S >= 3,145,728` (and `work_spent <= 669,633` at retained-prefix gate), T2 yields `Ok(Some(receipt))` (`28,920` B, `ORACLE_DIGEST`, `remaining == (W - 698,713, S, 1)`, `84` disposals, `close == Ok(())`); otherwise T2 fails closed (`0` seals, `storage_live == 0`, `LIFECYCLE-001`–`004` satisfied).
   - **Debug & release parity `[E]`:** `seeds=64`, `pass=11`, `work_denials=34`, `storage_denials=17`, `zero_work=2` (`receipts/PROP-002-t2-budget.stderr`, `receipts/release-parity/PROP-002-t2-budget.stderr`).
3. **`FUZZ-001` — Structured `BWN1PLAN` v2 representation, encoder, and `TrapCustody` fuzzing (`fuzz_001_structured_codec_and_custody` at `trap_plan.rs:3602–3924`):**
   - **Tier 1 (`512` structured wire cases):** Unpacks the authentic 9-frame `28,920`-byte `BWN1PLAN` v2 wire (`trap_plan.rs:3382–3422`) and applies 12 grammar-aware mutation operators (`trap_plan.rs:3424–3553`) targeting header magic/version/frame-count (`0`), frame-length drift (`1`), `> 65,536` B aggregate overflow (`2`), mid-stream truncation (`3`), **decode-passing** static Frame 1 `association` (`4`), **decode-passing** static Frame 4 `types` (`5`), leaf-schema Frame 6 (`6`), injected unused atom (`7`), atom ASCII/lexicographic order (`8`), **decode-passing** dynamic Frame 9 `maxima` 1-byte zigzag varints (`9`, reaching `Decoded::compare_dynamic` at `trap_plan_codec.rs:928` with `reached = 0x1c0`), dynamic TLV tags/non-minimal varints (`10`), and multi-bit perturbations (`11`). Observed `[E]` distribution (identical in debug & release): `43` aggregate-limit denials, `318` malformed/noncanonical decoder rejections, `96` decode-passing static correspondence rejections (`Integrity("N1 trap plan approved source")`), and `55` decode-passing dynamic correspondence rejections (`Integrity("N1 trap plan original source correspondence")`), with `storage_live` returning to baseline after every case.
   - **Tier 2 (`128` encoder budget-truncation cases):** Drives `codec::encode(&plan, &static_frames, &paths, &maxima, &mut budget)` across randomized work/storage caps from `0` through the `35,909`-work / `28,920`-byte encoding threshold, proving clean `Ok(Encoded)` (`28,920` B == oracle) above threshold and clean `ConfiguredLimit` rollback with `0` leaked allocations below threshold.
   - **Tier 3 (`64` full `TrapCustody` end-to-end adversarial cases):** Exercises `run_trap_custody` with mutated oracles, digest mismatches, decode-passing correspondence mismatches, and wrong `Profile` selectors on dedicated one-shot `TrapRequest` accounts (`34` decode, `14` correspondence, `12` oracle wire/digest mismatch, `4` profile rejections; `0` seals minted).

Durable exported `FUZZ-001` seed and reproducer corpus (`receipts/fuzz-corpus/corpus-manifest.json`, `4,670` B, SHA-256 `3b9f451796b92983ead93dace98ea1a5f8fc30ee63fc74c2c82cedfd9db95ea7` `[E]`):

| Corpus entry (`receipts/fuzz-corpus/*`) | Operator & observed tier (`reached`) | Evidence | Bytes | SHA-256 |
| --- | --- | :---: | ---: | --- |
| `seed-000-authentic-root3.bin` | Authentic `BWN1PLAN` v2 seed (`0x1fff`) | `[E]` | 28,920 | `b36d92fca336ea476b1326454667285d9d8ac08a6ed30582da0372fd531584aa` |
| `reproducer-001-header-framing.bin` | `header-framing` -> malformed (`0x40`) | `[E]` | 28,920 | `dd8a410ef8ab08e488be71cb8d9e2c70082751a6a157e7273c12236d6387f098` |
| `reproducer-002-frame-length-drift.bin` | `frame-length-drift` -> malformed (`0x40`) | `[E]` | 28,920 | `5c79ac62021f23eec87ce2abc3bf5eaf136751b9d1ea381e7c959f4490931c0a` |
| `reproducer-003-aggregate-cap-overflow.bin` | `aggregate-cap-overflow` -> aggregate limit (`0x40`) | `[E]` | 94,325 | `377b31d78ecdf9ba8da65ca8780f6f489536a1040e00d5498ddf9d20a86610fb` |
| `reproducer-004-truncated-wire.bin` | `truncated-wire` -> malformed (`0x40`) | `[E]` | 20,113 | `dd871b1b7de68f3685402b1dcd63f7caaae75427855c9b7379029729f656d9ec` |
| `reproducer-005-decode-pass-static-association.bin` | `decode-pass-static-association` -> static corr (`0x1c0`) | `[E]` | 28,920 | `31711f647d33c338b1a8c82661dda29426ccf8615693ae5f125fc1226deb54e9` |
| `reproducer-006-decode-pass-static-types.bin` | `decode-pass-static-types` -> static corr (`0x1c0`) | `[E]` | 28,920 | `e1d35d51e3172324bcfe4d057bdf02433d5d6bf1dc5ddc88e6183274cdc42dc2` |
| `reproducer-007-leaf-schema-corrupt.bin` | `leaf-schema-corrupt` -> static corr (`0x1c0`) | `[E]` | 28,920 | `59d60908ad5ac86c23493c3ded77befd44ed6b54c196f0bed9adfaba4ac4fdb3` |
| `reproducer-008-unused-atom-injected.bin` | `unused-atom-injected` -> malformed (`0x40`) | `[E]` | 28,934 | `07888db058b3b3448a72a249c35346797af6a4f34b79e5c4a0f0bda677acafb3` |
| `reproducer-009-atom-charset-or-order.bin` | `atom-charset-or-order` -> malformed (`0x40`) | `[E]` | 28,920 | `8d2e47b38479862976e5a0bc72edd1170c5d07c138351dfe0db66dacc170227d` |
| `reproducer-010-decode-pass-dynamic-maxima.bin` | `decode-pass-dynamic-maxima` -> dynamic corr (`0x1c0`) | `[E]` | 28,920 | `b258d5ab593f7fbb71ef9e1038d9ed4483983ef0e1cdc33d52428d1a8c4e3899` |
| `reproducer-011-dynamic-tlv-or-varint.bin` | `dynamic-tlv-or-varint` -> malformed (`0x40`) | `[E]` | 28,920 | `ac7829536a76d5ec9d7abd4739db9f8a19543696097640a3dc65d9b3c84058ff` |
| `reproducer-012-multi-bit-frame-perturbation.bin` | `multi-bit-frame-perturbation` -> malformed (`0x40`) | `[E]` | 28,920 | `2101cc64246ebcfdf923507052399d3f622a49352dd1b23ec11fe6c0cbc368b8` |

### 5.3 Item C — Soak, destruction-order, and host-memory-pressure hardening `[E]`

1. **`SOAK-001` — 200-cycle construction, rejection, cleanup, and multi-generation soak (`soak_001_repeated_custody_and_rejection_cycles` at `trap_plan.rs:3943–4091`):**
   - Executes `200` interleaved cycles (`60` full positive T2 custody + retirement cycles, `80` negative T2 rejection/cleanup cycles across work-starvation, storage-starvation, oracle-corruption, and decode-passing dynamic-correspondence failures, and `60` sequential multi-generation lowering/retirement cycles on a single `Request(FunctionId(3))` advancing `generation` and `terminal_through` cleanly from `1` through `60`).
   - **Zero drift & steady-state RSS `[E]`:** Every cycle retires to `storage_live == 0`, `storage_left == storage_initial`, `cleanup_reserved == 0`, and exact `84` (full T2) or `56` (lowering) disposals. Process `VmRSS` (`/proc/self/status`) after warmup (`cycle 10`), midpoint (`cycle 100`), and completion (`cycle 200`) measured `(29,576, 29,752, 29,752)` KiB in debug (`+176` KiB total, `0` KiB second-half drift) and `(10,076, 10,124, 10,124)` KiB in release (`+48` KiB total, `0` KiB second-half drift).
2. **`DESTROY-ORDER-001` & `DESTROY-ORDER-002` — Innermost-first destruction order and out-of-tree destruction-order / sensitivity mutation sweep:**
   - **Component LIFO & violation probes (`destroy_order_001_component_lifo_and_violations` at `fixture/attempt.rs:2978–3210`, `[E]`):**
     - *Subprobe A (4-layer LIFO witness):* Nests `AdmittedAttempt` (L0, `1,572,864` B) -> `Temporary` L1 (`32` B) -> `Temporary` L2 (`24` B) -> `with_temporary_scope` L3 (`16` B) with `DropOrderTag` witnesses, proving payload destructors fire strictly before their enclosing `CleanupScope` reconciliation and cleanup events record in exact innermost-first order `[extract(1,572,864), L3(16), L2(24), L1(32), contract(1,572,864)]`.
     - *Subprobe B (out-of-order parent-before-child drop via `ManuallyDrop` swap):* Dropping outer scope (`64` B, unproved) before inner scope (`32` B, proved) immediately latches `Integrity("N1 destruction not established")`, retains `64` B in `storage_live`, fails `finish_closed()` with the sticky error, and seals the `Request` (`"N1 prior attempt unreconciled"`).
     - *Subprobe C (missing `destroyed()` proof mark):* Physically dropping payload `Vec<u64>` (`16` B) without calling `CleanupScope::destroyed()` latches `Integrity("N1 destruction not established")`, retains `16` B in `storage_live`, and blocks `finish_closed()` and reissue.
   - **Integrated T2 5-scope order & real 3-scope retirement checks (`destroy_order_002_t2_innermost_first_and_retirement` at `trap_plan.rs:4095–4159`, `[E]`):** Verifies exact 5-scope innermost-first retirement `[(3, 3, 1,572,864, true), (1, 1, 1,152, true), (27, 27, 1,057,317, true), (104, 50, 442,384, true), (3, 3, 1,572,864, true)]` on both positive T2 and oracle-mismatch negative T2, and verifies on real non-zero-byte 3-scope retirement ledgers (`[custody, lowering, repr]`) that `preflight_trap_retirement` rejects both an already-destroyed `repr` scope and an already-destroyed `lowering` scope with `Integrity("N1 trap retirement ledger")`.
   - **Out-of-tree Wave 3 destruction-order & sensitivity mutation sweep (`receipts/mutations-wave3/run_wave3_mutation_sweep.py` -> `receipts/mutations-wave3/mutation-wave3-kill-summary.json`, `6/6` killed, `0` survivors, candidate repo verified clean after every step, `[E]`):**

| Mutant ID | Target source locus | Guard / invariant mutated (out-of-tree disposable copy only) | Evidence | Killing Wave 3 control(s) & exit | Diff SHA-256 |
| --- | --- | --- | :---: | --- | --- |
| `W3-M01-destruction-order-skip-destroyed-mark` | `fixture/attempt.rs:705` | Omit `cleanup.destroyed()` mark in `Attempt::with_temporary_scope` | `[E]` | `DESTROY-ORDER-001`, `DESTROY-ORDER-002` (exit `101`) | `55070f7f93e8a433a5e8db8d018dfa93af887cc6450f394c64ff26b07d44ddc4` |
| `W3-M02-temporary-wrapper-reverse-drop-order` | `fixture/attempt.rs:340–345` | Reconcile `Temporary::cleanup` before dropping inner payload `value` | `[E]` | `DESTROY-ORDER-001` (exit `101`) | `665da0ac82990a1340f6b3a8da9bf1ce79223d6fcb27721095ae0291541f9717` |
| `W3-M03-host-enomem-misclassified-as-limit` | `fixture/attempt.rs:944–947` | Misclassify null OS pointer in `reserve_vec` as `ConfiguredLimit` instead of `Host` | `[E]` | `HOST-PRESSURE-001` (exit `101`) | `d02b1da21888c16164253a864d31a6d4d76c4d78608c839e051fc015b9595271` |
| `W3-M04-dynamic-tree-correspondence-bypass` | `trap_plan_codec.rs:928–930` | Bypass `if !matched` dynamic token correspondence in `Decoded::compare_dynamic` | `[E]` | `FUZZ-001` (exit `101`) | `22062011d6bf6e18dc258c9ae37b5915304e858cf139fb09f38ddff1ef82b510` |
| `W3-M05-storage-release-conservation-drift` | `fixture/attempt.rs:896–897` | Leak `1` byte from `storage_left` restoration on `release_destroyed` | `[E]` | `PROP-001`, `SOAK-001` (exit `101`) | `81c373cbda8f00653386a626a7f7c494f813d81993b788e40edc8136062ac4eb` |
| `W3-M06-positive-t2-seal-receipt-omitted` | `trap_plan.rs:383` | Consume `TrapSeal` without recording `TrapCustodyReceipt` in `self.observed` | `[E]` | `POSITIVE-T2-DIAGNOSTIC`, `POSITIVE-T2-001` (exit `101`) | `d5753b5d2b0a50da4a805be9a207a1036d1d953960ec57a268b5fc38f8f3bb74` |

3. **`HOST-PRESSURE-001` — OS kernel `RLIMIT_AS` (`ENOMEM`) vs. Bowfin counted-resource denial separation (`host_pressure_001_os_rlimit_vs_counted_denial` at `trap_plan.rs:4199–4446`, `[E]`):**
   - Spawns a clean single-arena child test process (`MALLOC_ARENA_MAX=1`, `MALLOC_MMAP_THRESHOLD_=131072`, `MALLOC_TRIM_THRESHOLD_=0` so glibc does not satisfy multi-MiB requests out of a pre-mapped `64 MiB` worker-thread arena) and applies a scoped RAII `prlimit --pid <pid> --as=<soft>:unlimited` virtual-address-space cap around real allocations (`VmSize + 4 MiB`), restoring `unlimited` on `Drop`:

| Allocation / route under test | Evidence | Under OS kernel `RLIMIT_AS` (`ENOMEM`, ample Bowfin budget) | Under ample OS memory, Bowfin `S` `1` byte below requirement |
| --- | :---: | --- | --- |
| `Attempt::reserve_vec::<u64>` (`1,048,576` elems = `8 MiB` at `fixture/attempt.rs:944`) | `[E]` | `ErrorKind::Host("N1 vector allocation")`; `cancel_unallocated_reservation` restores `storage_live == 0`, `storage_left == 16 MiB`; sticky through `finish_closed()` | `ErrorKind::ConfiguredLimit("N1 attempt storage")`; `0` OS `alloc()` attempted; `storage_live == 0` |
| `Attempt::try_box::<[u8; 8_388_608]>` (`8 MiB` at `fixture/attempt.rs:975`) | `[E]` | `ErrorKind::Host("N1 box allocation")`; `cancel_unallocated_reservation` restores `storage_live == 0`, `storage_left == 16 MiB`; sticky through `finish_closed()` | `ErrorKind::ConfiguredLimit("N1 attempt storage")`; `0` OS `alloc()` attempted; `storage_live == 0` |
| Full T2 `run_trap_custody` (`VmSize + 2 MiB` early admission & `VmSize + 3,456 KiB` mid-route lowering/validation) | `[E]` | `ErrorKind::Host(...)`; `0` `TrapSeal`s minted; all previously initialized owners destroyed innermost-first to `storage_live == 0`; sticky `ErrorKind::Host` returned on `finish_closed()` | `ErrorKind::ConfiguredLimit("N1 attempt storage")` at `S = 3,145,727` (`T2_STORAGE - 1`); `0` seals; `storage_live == 0` |

### 5.4 Item D — Positive T2 custody qualification (`trap_plan_t2_positive_custody` & `POSITIVE-T2-001`) `[E]`

`trap_plan_t2_positive_custody` (`trap_plan.rs:415–469`, gated by one-shot `BOWFIN_T2_RUN_CLAIM` and `BOWFIN_T2_TRAP_ORACLE`) and companion exact-ledger audit `positive_t2_001_exact_custody_accounting_and_retirement_audit` (`trap_plan.rs:3165–3269`) were freshly executed and verified in **both debug (`cfg!(debug_assertions) == true`) and release (`cfg!(debug_assertions) == false`)** profiles, as well as under LeakSanitizer, AddressSanitizer allocator runtime, and Valgrind `3.22.0` Memcheck (`1,015 allocs == 1,015 frees, 0 bytes at exit`):

| Verified positive T2 invariant | Evidence | Debug (`debug_assertions=true`) | Release (`debug_assertions=false`) |
| --- | :---: | --- | --- |
| Configured T2 account `(T2_WORK, T2_STORAGE)` | `[E]` | `(727,185, 3,145,728)` on `FunctionId(3)` (`PROFILE`) | Identical `(727,185, 3,145,728)` on `FunctionId(3)` (`PROFILE`) |
| Ordered phase remaining `(work_left, storage_left, cleanup_reserved)` | `[E]` | `authority`: `(705217, 1130480, 108)` -> `source-path`: `(694691, 1129744, 110)` -> `projection`: `(671030, 539888, 122)` -> `encode`: `(634865, 129496, 129)` -> `decode`: `(255167, 83824, 132)` -> `source-val`: `(177863, 81563, 134)` -> `oracle-final`: `(57552, 73163, 135)` | Byte-for-byte identical across all 7 phase transitions (`receipts/release-parity/POSITIVE-T2-DIAGNOSTIC.stderr`) |
| Exact work & storage minimums (`POSITIVE-T2-001`) | `[E]` | `MIN_T2_WORK = 698,713` (`balances = (0, 3145728, 1)`); `698,712` rejects at `preflight_trap_retirement` `work(96)`. `MIN_T2_STORAGE = 3,145,728` (`peak = 3,145,728`); `3,145,727` rejects in `admit_accounted`. | Identical (`MIN_T2_WORK = 698,713`, `MIN_T2_STORAGE = 3,145,728`) |
| Seal consumption, oracle digest & non-publication | `[E]` | `bytes = 28,920`, `sha256 = b36d92fc…584aa`, `seals_consumed = 1`, `publication = false`, `denial = None` | Identical (`bytes = 28,920`, `sha256 = b36d92fc…584aa`, `seals_consumed = 1`, `publication = false`) |
| Ordered 5-scope destruction & clean account retirement | `[E]` | `84` disposals across `[(3,3,1572864,true), (1,1,1152,true), (27,27,1057317,true), (104,50,442384,true), (3,3,1572864,true)]`; `preclose = (0, 3145728, 3145728, 84)`; `finish_closed() == Ok(())`; post-close `begin_attempt` rejected with `"N1 trap request already issued"` | Identical (`84` disposals, `storage_live = 0`, `cleanup_reserved = 0`, `finish_closed() == Ok(())`) |

## 6. Regressions, debug/release parity, and Clippy baseline parity `[E]`

| Validation gate (`-j 1 --offline --locked` throughout) | Evidence | Debug / Baseline | Release / Candidate |
| --- | :---: | --- | --- |
| Library unit test executable & non-ignored `--lib` suite | `[E]` | `bowfin_compiler-45fc9919f6684d28` (`348,029,592` B, mode `0755`, SHA-256 `e7d055b9f4a1e497793342e52b6d868dc7a1e17f0bba35013392bc8ea143bc88`): **`1431 passed; 0 failed; 55 ignored`** (exit `0`) | `bowfin_compiler-266c5dd1ab027421` (`44,538,096` B, SHA-256 `01f0c241f00ef5813b382c9e2889db05321aaeda0d4da7ea370f6e7a8aa5262a`): **`1431 passed; 0 failed; 55 ignored`** (exit `0`) |
| `55/55` targeted runtime controls (`--exact --test-threads=1`) | `[E]` | **`55/55` PASS** (`1` positive T2 diagnostic + `8` Wave 3 + `20` Wave 2B + `11` Wave 2A + `7` Wave 1C + `3` Wave 1B + `5` SHA-256/prefix) | **`55/55` PASS** (`receipts/release-parity/*`, `receipts/config-001-parity-summary.json`) |
| Direct unmodified Wave 1A (`26/26`) + Wave 1B (`AUTH-005`, `1/1`) compile-fail harness (`scripts/verify-bed-038-trap-t2-wave-1a.py:1–313`, `--jobs 1`) | `[E]` | `6` disjoint JSON slices (`receipts/wave-1a-cf-slice-1..6/`) at `HEAD` `0f9acc39…` + `AUTH-005` (`receipts/wave-1b-cf-auth-005/`) at `HEAD` `481962d2…` | **`27/27` PASS** (exit `0` on every slice on candidate tree `1e1c7b942a30b7046ad13635022d021085739e50`) |
| Ordinary non-test `.rmeta` `.dep-info` exclusion, formatting, & whitespace | `[E]` | `rustfmt --edition 2021 --check --config skip_children=true` on both modified files: exit `0`; `git diff 56d8d9f8… --check`: exit `0` (`cargo fmt --all -- --check` matches Wave 2B parent exit `1` on 27 untouched historical files) | `trap_plan.rs` absent from both ordinary debug and ordinary `-C opt-level=3` release `.dep-info` (`receipts/ordinary-test-route-exclusion.log`) |
| **Strict Clippy baseline parity** (`--workspace --all-targets -- -D warnings`) | `[E]` | Wave 2B baseline (`56d8d9f8…`): **exit `101`** (`6` pre-existing compiler messages — **not** a pass) | Wave 3 candidate (`3dc5f2cf…`): **exit `101`**, exact **`6/6` message match** (`compare.rs` `3315`/`3332`/`4703`/`2874`, `fixture/attempt.rs:375`, abort summary) |
| **Non-fatal Clippy multiset parity** (`--workspace --all-targets -- -W clippy::all`) | `[E]` | Wave 2B baseline (`56d8d9f8…`): **exit `0`**, **`1,575`** compiler messages | Wave 3 candidate (`3dc5f2cf…`): **exit `0`**, **`1,575/1,575` identical multiset** (`0` diagnostics in `trap_plan.rs`; only inherited `fixture/attempt.rs:375`) |

All cited file coordinates (including semantic test-name correspondence), byte counts, and 64-hex SHA-256 digests in this report were programmatically audited against `HEAD` (`3dc5f2cf2d045f1189c713d828f1132da2672881`) by `receipts/verify_report_citations.py` (`receipts/report-citation-audit.json`, `0` errors) `[E]`.

## 7. Scope boundary and explicitly open / uncredited items

Wave 3 claims engineering completion **only** for the Issue #143 Wave 3 checklist items (Items A–D in §5) and the Wave 2B Minor hygiene items (`W2B-M01`–`W2B-M03` in §4.2), subject to Sarah's independent adversarial technical review and Greg Krsak's sole owner acceptance.

**Zero credit is claimed** for any of the following still-open or separately gated items:

1. **Still-open Wave 1 negative items:** `RESOURCE-003` (encoder output-reserve denial), `SELECT-002` runtime lowerer wrong-root execution, `AUTH-002`, `AUTH-003`, `AUTH-006`, **numeric stale-generation `AUTH-005` (explicitly uncredited per Greg Krsak's ruling on `W2A-M04` in Issue #117 comment `7717680319`)**, `REP-*` (`REP-001`–`005` dedicated Wave 1 negative representation matrices — `FUZZ-001` exercises structured randomized mutations for Wave 3 fuzzing adequacy only and claims zero Wave 1 `REP-*` closure credit), and `LEDGER-*` (`LEDGER-001`–`007` dedicated Wave 1 retirement-ledger matrices — `DESTROY-ORDER-001`/`002` and `PROP-001` claim zero Wave 1 `LEDGER-*` closure credit).
2. **Offline sanitizer boundaries (`[L]`):** Nightly Miri (`L-SAN-01`), compiler-instrumented `-Zsanitizer=*` inline Rust redzones (`L-SAN-02`), Rust/C UBSan (`L-SAN-03`), and Clang static ASan runtime (`L-SAN-04`), documented transparently in §5.1.1.
3. **Downstream & production gates:** Production source edits (`0` performed), Stage N2/N3 code emission or execution, `staging` (`ed79b95c8c9d5646dd42f1724a1d32843fa28bba`), `prod`, pull requests, issue comments, or merge authorization.
