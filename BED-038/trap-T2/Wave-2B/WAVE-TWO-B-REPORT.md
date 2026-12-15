# BED-038 Stage N1 `trap` T2 Wave 2B — partial initialization, unwind, accounting, thread/lifetime, configuration parity, and mutation adequacy

**Agent:** Arnold (Primary Implementation Engineer), executed in Antigravity / Gemini 4 Carbon High
**Tracking issue:** `gregkrsak/bowfin` Issue #145 (`BED-038 N1: trap T2 Wave 2B (Items 5–10)`), parent Issue #117
**Accepted baseline disposition:** Issue #117, comment `7717680319` (Wave 2A checkpoint `2c8a9b19a8e4cef7f60d1a6754c36b3bb16eceb8`)
**Campaign direction:** Issue #117, comment `7242496924` (Wave 2 items 5–10 and evidence rules)
**Controlling charter:** `gregkrsak/klyxr-ai-governance` `prod` (`8a29fc64a58b6543a51d24b7f419394ec24d6407`), `agents/arnold/CHARTER.md`
**Accepted candidate baseline:** Wave 2A checkpoint `2c8a9b19a8e4cef7f60d1a6754c36b3bb16eceb8`, tree `2b60fd5ffadbf163aec4d44ecdaa2d2e2350b037`
**Archived evidence baseline:** `gregkrsak/bowfin` `cybersecurity-evidence` at `602d66e17557d8b0f76dac1022bb6060cb0b742e`

## 1. Disposition

**ENGINEERING COMPLETE — INDEPENDENT REVIEW PENDING (MERGE NOT AUTHORIZED).**

All six authorized Wave 2B adversarial domains (Wave 2 items 5–10: `PARTIAL-001` × 9 stages, `UNWIND-001` × 5 probes, `ACCOUNTING-001` component + 3 integrated T2 controls, `THREAD-001` 13 metadata compile-fail cases + 1 OS-thread isolation test, `CONFIG-001` debug/release parity across `1,431` unit tests + `46` targeted controls, and out-of-tree `MUTATION-001` `21/21` guard kills) completed atop the authenticated Wave 2A checkpoint under pinned Rust `1.80.0`. Every change is strictly confined to `#[cfg(test)]` code across two files (`compiler/execution/native/fixture/attempt.rs` and `compiler/execution/native/trap_plan.rs`); zero production lines were modified, no production defect or specification ambiguity was uncovered, and no mutation overlay was ever applied to or committed in the candidate repository.

The Wave 2B candidate checkpoint is committed locally on `bed-038-n1-implementation` as one direct child of accepted Wave 2A:

```text
Branch              bed-038-n1-implementation
Commit              56d8d9f8c452d70cb7441eb1290461d6b924f5e7
Tree                a7582c7629e5a2ac29a05ea42007d4197282e29d
Sole parent         2c8a9b19a8e4cef7f60d1a6754c36b3bb16eceb8
Parent tree         2b60fd5ffadbf163aec4d44ecdaa2d2e2350b037
Grandparent         4f9b2256834e7c3c5c0b657dac776790a3c5bb7b
Author / Committer  Arnold (Bowfin) <1382511+gregkrsak@users.noreply.github.com>
Indexed paths       571 (549 x 100644, 22 x 100755)
Subject             test: verify trap T2 Wave 2B adversarial boundaries
Body                Authored by Arnold (Antigravity / Gemini 4 Carbon High) at Greg Krsak's direction.
Changed paths       M compiler/execution/native/fixture/attempt.rs   +472 -0
                    M compiler/execution/native/trap_plan.rs         +1084 -14
Total               2 files changed, 1556 insertions(+), 14 deletions(-)
Final inventory     d630e65857955a50c11a514f8b107667451098c7ec4267ea1777aaa006cf1b3f
Continuation modes  01edd5d7ba679f83cdd049ba86bc2885e26a5ffd154e2627bb7e337fbf1c19d7
Delta reversal      reverse-applying HEAD delta yields 2b60fd5ffadbf163aec4d44ecdaa2d2e2350b037
```

## 2. Startup, governance, and baseline authentication

The live Arnold charter was retrieved from `gregkrsak/klyxr-ai-governance` `prod` (`8a29fc64a58b6543a51d24b7f419394ec24d6407`, `agents/arnold/CHARTER.md`, Git blob `bac352eaaba3c9a03d00e6d4597fbdbbc22409e0`) and read in full alongside Issue #117 comments `7242496924` and `7717680319`, Issue #145, and Sarah's Wave 2A independent review (`BED-038/trap-T2/Wave-2A/review/Sarah-BED038-N1-Trap-T2-Wave-2A-Technical-Review.md` at `cybersecurity-evidence` `602d66e17557d8b0f76dac1022bb6060cb0b742e`).

`BED-038-N1-trap-T2-Wave-2A.zip` was reassembled from `BED-038/trap-T2/Wave-2A/package/BED-038-N1-trap-T2-Wave-2A.zip.part-000` through `part-009` and authenticated via `verify_wave.py` and `verify-wave-two-a-package.sh` before any edit (and `BED-038-N1-trap-T2-Wave-1A.zip` was likewise reassembled and verified against `Wave-1A/PUBLICATION.json`):

| Authenticated input | Bytes | SHA-256 |
| --- | ---: | --- |
| `agents/arnold/CHARTER.md` | 22,598 | `d534ece1121adf5406ca7d26cb5ae6ebc6ae5e9514ebfdea1062b2e5830d8fd7` |
| `BED-038-N1-trap-T2-Wave-2A.zip` | 81,481,360 | `7f28b34335dd3b0b1dfc9bfa5cdfbad0fb2e5bf2d1f1f79b5697f526ee2330cd` |
| `Sarah-BED038-N1-Trap-T2-Wave-2A-Technical-Review.md` | 22,514 | `64c8999432add0a08e85707e6da95a0626d1f8fcfd7737e33931ea35ff6b7752` |
| `BED-038-N1-trap-T2-Wave-1C.zip` | 38,130,083 | `71a638f2017f1c9ea7b61055aa7ee4c1fda2bfc4f90b42f7401fd121cd819f6a` |
| `BED-038-N1-trap-T2-Wave-1B.zip` | 14,180,222 | `70925beed38878257ff81949b12df30db528c5aa6e77d88b4d44c6b9007d992f` |
| `BED-038-N1-trap-T2-Wave-1A.zip` | 26,601,966 | `a5b9bcd54b09d4bb2901946cc8e78a870e5218b8ae949326e724cbb33bdaaebf` |
| `rust-trap-object.bin` | 28,920 | `b36d92fca336ea476b1326454667285d9d8ac08a6ed30582da0372fd531584aa` |
| `rust-compute-object.bin` | 61,219 | `b604ab3bc5d92f311e187954bed401291058399b691a6cf928c93411913b33a6` |
| Pinned `verify-rustc-164250.py` | 22,946 | `efcc3bcb0dac9cf6154ce86f4c042ec815542e3ddbd2d5511845bc6c69594f93` |
| `tools/rustc-164250/allowlist.json` | 97 | `44475da1b95639af50e9b35583a19780d57731da2995ef566afa8f33f5e8bf52` |
| Wave 1B `AUTH-005` `case-input.json` | 625 | `56e0eb1dbbcf48736405e12ddc78b67b354e0ecd3fe1028835f6dff7dee42cde` |

The reconstructed Wave 2A starting candidate verified identically at branch `bed-038-n1-implementation`, commit `2c8a9b19a8e4cef7f60d1a6754c36b3bb16eceb8`, tree `2b60fd5ffadbf163aec4d44ecdaa2d2e2350b037`, sole parent `4f9b2256834e7c3c5c0b657dac776790a3c5bb7b`, `571` indexed paths, and stage inventory `427adcb54343cc8fdf023f3ca33aed6dd05395cbfbcfcae628da563abd2ac9c7`. All eight canonical repository governance and architecture files remained unchanged:

| Canonical repository file | Bytes | SHA-256 |
| --- | ---: | --- |
| `AGENTS.md` | 2,759 | `c95aca9bbd8017cab98dcebe70cc2ca458c916be1d587d7fd58d57409eb8433a` |
| `docs/ai/BOWFIN_CONTEXT.md` | 56,723 | `02ce600c6fa15640e684aa08c5c55b24c0b6e54f73dc714d9dfbb7b4e0ba517d` |
| `docs/ai/DESIGN_PRINCIPLES.md` | 10,773 | `b4c7b2f5255b242808df04e19ad6158fa8ff4ac70068662ba2b92d8ba06f47bd` |
| `docs/ai/LANGUAGE_DECISIONS.md` | 86,966 | `a8f7eb6c343727b1b95954171bf5907ab83c0eeefde62739e89974846fadda14` |
| `docs/ai/ARCHITECTURE.md` | 81,825 | `46b6d9d5bd0c4aae1492cb608ca04e148cad6fa08e33cbc3570a75bd59e07395` |
| `docs/ai/TOOLCHAIN_CONSTRAINTS.md` | 5,423 | `fb2035f7b4809d284982b352d7a2b52085f99b1375dec272f809add96d845972` |
| `docs/ai/OPEN_QUESTIONS.md` | 42,575 | `64f6f1fd19246db31235fd908c33ba39b37022ebca0fa17595dde46b324fa931` |
| `docs/ai/BOWFIN_AI_CONTEXT_BUNDLE.md` | 285,003 | `ab48f8cf6c3046a4708c4f669e842a056b88549adb948721f5e2d6263522ccc9` |

## 3. Host environment, pinned Rust 1.80.0 toolchain, and peak resource envelope

All builds and validations executed on a dedicated Linux `x86_64` VM (`Ubuntu 24.04`, `7,958 MiB` RAM, `8,191 MiB` swap, `2` vCPUs, `98 GiB` disk) under pinned Rust `1.80.0` matching `rust-toolchain.toml:1–3`:

```text
rustc 1.80.0 (051478957 2024-07-21)   commit-hash 051478957371ee0084a7c0913941d2a8c4757bb9
host x86_64-unknown-linux-gnu         cargo 1.80.0 (376290515 2024-07-16)
rustfmt 1.7.0-stable (0514789 2024-07-21)   clippy 0.1.80 (0514789 2024-07-21)
```

All Cargo debug builds, unit test runs, Clippy runs, and mutation builds used `-j 1`. The single cold `--release --no-run` library test build (`debug = false`, 16 codegen units, zero DWARF debuginfo) used `-j 2` so both vCPUs completed LLVM `opt-level=3` optimization (`rustc` peak RSS `605 MiB`, `0 MiB` swap), and metadata-only `scripts/verify-bed-038-trap-t2-wave-1a.py` regression slices used `--jobs 2`. Across all recorded phases (`receipts/validation-metrics.json`), peak host RAM was **`3,422.56 MiB` (`3.34 GiB`)** and peak swap was **`0.01 MiB` (`~0 MiB`)**.

## 4. Source-boundary census (`100% #[cfg(test)]`-only)

Only two files changed from Wave 2A (`2c8a9b19a8e4cef7f60d1a6754c36b3bb16eceb8`), both strictly inside `#[cfg(test)]` compilation boundaries:

1. `compiler/execution/native/fixture/attempt.rs` (`+472 / -0`, `2,292` lines; full SHA-256 recorded in `receipts/source-and-objects.sha256`):
   - Single appended hunk `fixture/attempt.rs:1820–2291` inside `#[cfg(test)] mod tests`, adding `accounting_001_component_boundaries` (`fixture/attempt.rs:1823–2226`) and `unwind_001_component_reconciliation` (`fixture/attempt.rs:2230–2291`).
   - Lines `1–1819` are untouched byte-for-byte (`Request::fixture` remains at `fixture/attempt.rs:375`; `TrapRequest::new` profile gate at `fixture/attempt.rs:516–520`; `TrapRequest::begin_attempt` one-shot gate at `fixture/attempt.rs:538–540`; `TrapRequest::require_attempt` at `fixture/attempt.rs:556–569`; `Attempt::preflight_trap_retirement` at `fixture/attempt.rs:1027–1074` with `self.work(96)` at `fixture/attempt.rs:1031` and generation check at `fixture/attempt.rs:1059`).
2. `compiler/execution/native/trap_plan.rs` (`+1,084 / -14`, `2,983` lines):
   - Gated by `#[cfg(test)] mod trap_plan;` at `compiler/execution/native/mod.rs:190–191` and verified absent from both ordinary debug and ordinary `-C opt-level=3` release `libbowfin_compiler.rmeta` `.dep-info` receipts (`receipts/wave-two-b-ordinary-debug.dep-info`, `receipts/wave-two-b-ordinary-release.dep-info`, `receipts/ordinary-test-route-exclusion.log`).
   - Added five pre-seal `TrapProbe` variants at `trap_plan.rs:1136–1140` (`RetirementDuplicateLowering`, `UnwindAfterAdmission`, `UnwindAtOwnerBoundary`, `UnwindAfterEncode`, `UnwindBeforeRetirement`) and pre-seal branches at `trap_plan.rs:160–162`, `trap_plan.rs:298–300`, `trap_plan.rs:358–372`, and `trap_plan.rs:1173–1175`.
   - Eliminated the test-only `.expect(...)` operand reads noted in `W2A-O5` via total pattern matches at `trap_plan.rs:341–348` and `trap_plan.rs:1176–1179`.
   - Updated the two shifted `wave_one_c` line-number assertions (`site_line: 327` at `trap_plan.rs:1066` for `budget.work(T2_RECEIPT_WORK)?` at `trap_plan.rs:327`, and `site_line: 339` at `trap_plan.rs:1087` for `budget.work(ORACLE_LEN + 64)?` at `trap_plan.rs:339`).
   - Appended `#[cfg(test)] mod wave_two_b` (added hunk `trap_plan.rs:1938–2983`, module block `trap_plan.rs:1948–2983`) containing 18 Wave 2B controls. No hook or fallible operation exists at or after `TrapSeal` construction (`trap_plan.rs:377–384`), and nominal `run_trap_custody` (`trap_plan.rs:389–411`) passes `control: None`.

Both the pinned Wave 1A/1B TC-001 scanner (`verify-rustc-164250.py` across all `276` scanned Rust files, `7` excluded fixtures/probes) and the in-tree `scripts/verify-rustc-164250.py` on both modified files report `0 reviewed bounded aggregates`. Every `file:line` citation, byte count, and 64-hex SHA-256 in this report was programmatically verified against `HEAD` (`56d8d9f8c452d70cb7441eb1290461d6b924f5e7`) via `receipts/verify_report_citations.py` (`receipts/report-citation-audit.json`, `0` errors).

## 5. Wave 2B adversarial register (Wave 2 Items 5–10)

### 5.1 Item 5 — Partial-initialization failure sweep (`PARTIAL-001`, 9 stages)

Every meaningful pre-seal ownership transition in the T2 custody pipeline was failed on its own dedicated one-shot `TrapRequest` account (`trap_plan.rs:2095–2552`), verifying exact innermost-first one-time destruction of all owners initialized up to that transition (`destroyed: true` on every `CleanupEvent`), `storage_live == 0` after failure, zero `TrapSeal` or `TrapCustodyReceipt` escape, sticky first-error preservation before cleanup, and `LIFECYCLE-001`–`004` (`work(0)` and `run_trap_custody` retry no-ops, active/closed reissue rejected with `"N1 trap request already issued"`, `finish_closed()` returning the original first error with zero work refund):

| Stage | Test (`trap_plan::wave_two_b::*`) | Initialized owners live at failure | `W` / `work_spent` / `work_left` | `reached` | First error | Ordered `CleanupScope` disposal tuples `(reserved, allocs, bytes)` (innermost first) |
| --- | --- | --- | ---: | ---: | --- | --- |
| 1 | `partial_001_stage1_attempt_opened` | `Attempt` opened (`1` escrow); pre-entry `T2_ISSUER_WORK` (`32`) denied | `32` / `1` / `31` | `0x0` | `ConfiguredLimit("N1 attempt work")` | `[]` (`0` scopes, `0` B peak) |
| 2 | `partial_001_stage2_contract_admitted_partial_lowering` | `AdmittedAttempt` (`Contract`, `1,572,864` B) + 1st lowering buffer (`120` B) | `428` / `428` / `0` | `0x3` | `ConfiguredLimit("N1 attempt work")` | `[(3, 3, 1,572,864), (1, 1, 120), (3, 3, 1,572,864)]` (extract, partial lowering, custody `Contract`) |
| 3 | `partial_001_stage3_plan_assembled` | `AdmittedAttempt` + full `NativePlanV1` & `TrapCutLedger` (`50` allocs, `442,384` B); denied at `T2_ORIGIN_WORK` (`64`) | `21,967` / `21,904` / `63` | `0x3` | `ConfiguredLimit("N1 attempt work")` | `[(3, 3, 1,572,864), (104, 50, 442,384), (3, 3, 1,572,864)]` (`56` allocs) |
| 4 | `partial_001_stage4_static_and_paths_built` | Above + `StaticFrames` (`1,152` B) + `PathProof` + `(paths, maxima)` (`21` budget allocs, `1,000,984` B) | `92,320` / `92,320` / `0` | `0x1f` | `ConfiguredLimit("N1 attempt work")` | `[(3, 3, 1,572,864), (1, 1, 1,152), (21, 21, 1,000,984), (104, 50, 442,384), (3, 3, 1,572,864)]` (`78` allocs) |
| 5 | `partial_001_stage5_encoded_built` | Above + `codec::Encoded` (`24` budget allocs, `1,046,656` B); denied entering `codec::decode` | `472,018` / `472,018` / `0` | `0x7f` | `ConfiguredLimit("N1 attempt work")` | `[(3, 3, 1,572,864), (1, 1, 1,152), (24, 24, 1,046,656), (104, 50, 442,384), (3, 3, 1,572,864)]` (`81` allocs) |
| 6 | `partial_001_stage6_decoded_and_scratch_built` | Above + `Decoded` (`2` allocs) + `Scratch<Replay>` (`8,400` B at `trap_plan_compare.rs:1148`; `27` budget allocs, `1,057,317` B, `live = 3,072,565` B) | `575,000` / `575,000` / `0` | `0x1ff` | `ConfiguredLimit("N1 attempt work")` | `[(3, 3, 1,572,864), (1, 1, 1,152), (27, 27, 1,057,317), (104, 50, 442,384), (3, 3, 1,572,864)]` (`84` allocs) |
| 7 | `partial_001_stage7_source_compared` | Full `validate_trap_object` complete (`Decoded`/`PathProof`/`Scratch<Replay>` dropped; `Encoded` returned); denied at `T2_RECEIPT_WORK` (`trap_plan.rs:327`) | `669,632` / `669,377` / `255` | `0x3ff` | `ConfiguredLimit("N1 attempt work")` | `[(3, 3, 1,572,864), (1, 1, 1,152), (27, 27, 1,057,317), (104, 50, 442,384), (3, 3, 1,572,864)]` (`84` allocs) |
| 8 | `partial_001_stage8_oracle_complete` | Retained-prefix & oracle wire/digest checks passed; denied at `preflight_trap_retirement` `work(96)` (`fixture/attempt.rs:1031`) | `698,712` / `698,617` / `95` | `0x1fff` | `ConfiguredLimit("N1 attempt work")` | `[(3, 3, 1,572,864), (1, 1, 1,152), (27, 27, 1,057,317), (104, 50, 442,384), (3, 3, 1,572,864)]` (`84` allocs) |
| 9 | `partial_001_stage9_retirement_predicate` | `preflight_trap_retirement` `work(96)` paid; duplicate-scope `[custody, lowering, lowering]` rejected at `fixture/attempt.rs:1036` before `TrapSeal` | `698,713` / `698,713` / `0` | `0x1fff` | `Integrity("N1 trap retirement ledger")` | `[(3, 3, 1,572,864), (1, 1, 1,152), (27, 27, 1,057,317), (104, 50, 442,384), (3, 3, 1,572,864)]` (`84` allocs) |

### 5.2 Item 6 — Controlled panic/unwind injection (`UNWIND-001`)

Both debug and release unit-test profiles on `x86_64-unknown-linux-gnu` compile with `panic = "unwind"`. Per `docs/ai/LANGUAGE_DECISIONS.md:1357–1359` (BD-042) and `fixture/attempt.rs:280–283` (*"An unproved scope drop leaves storage charged and terminal"*), Bowfin deliberately separates Rust physical RAII destruction from BD-042 structured counted reconciliation:

1. **Zero physical allocation, seal, or authority escape:** Every heap allocation created through `Attempt::reserve_vec` (`fixture/attempt.rs:909–955`), `Attempt::try_box` (`fixture/attempt.rs:959–987`), and `AdmittedAttempt` (`admit.rs:97–128`) is owned by a stack-local Rust RAII value (`Vec`, `Box`, `Buffer`, `Scratch`, `Encoded`, `PathProof`, `NativePlanV1`, `TrapCutLedger`, `AdmittedAttempt`). When a panic unwinds into an outer `std::panic::catch_unwind`, Rust runs every initialized owner's destructor in reverse stack order (directly instrumented via `DropWitness` in `unwind_001_component_reconciliation` at `fixture/attempt.rs:2230–2291`). No `TrapSeal`, `TrapCustodyReceipt`, `Attempt`, or `Contract` escapes `catch_unwind`.
2. **Intentional BD-042 fail-closed counted-ledger retention:** `AdmittedAttempt::drop` (`admit.rs:115–128`) explicitly runs `destroy_contract` (`destroyed: true`, releasing `1,572,864` B), whereas any open `Attempt::with_temporary_scope` (`fixture/attempt.rs:697–710`) whose body unwinds skips `cleanup.destroyed()`. Its `Drop for CleanupScope` (`fixture/attempt.rs:298–321`) records `destroyed: false`, latches `Integrity("N1 destruction not established")`, and leaves those unproved scope bytes charged in `storage_live`. `Drop for Attempt` (`fixture/attempt.rs:1123–1139`) then closes the record (`"N1 attempt abandoned"`, preserving the earlier `"N1 destruction not established"` first error and consuming terminal escrow `cleanup_reserved -> 0`). On multi-generation `Request(FunctionId(3))`, subsequent `begin_attempt` fails closed with `Integrity("N1 prior attempt unreconciled")`; on `TrapRequest`, reissue fails closed with `Integrity("N1 trap request already issued")`.
3. **Post-preflight boundary (`TrapSeal::consume`):** Once `budget.preflight_trap_retirement(...)` succeeds at `trap_plan.rs:370`, `TrapSeal` construction and `TrapSeal::consume(self)` (`trap_plan.rs:242–247,377–384`) perform only infallible stack field moves, `slice::len()`, and a `[u8; 32]` copy with zero callbacks, panics, indexing, arithmetic overflow, or dynamic dispatch; unwinding is structurally unreachable between `TrapSeal` construction and receipt capture.

| Probe | Site | `W` | `reached` | Physical owners dropped | Unproved open `CleanupScope`s | Post-unwind `storage_live` (counted) | Latched `first` error & closed state |
| --- | --- | ---: | ---: | --- | --- | ---: | --- |
| `unwind_001_component_reconciliation` | `fixture/attempt.rs:2230` | `10` | n/a | `DropWitness` (`1->1`) + `Vec<u64>` (`8` B) | `1` (`(1, 1, 8, destroyed=false)`) | `8` B (`Request` reissue -> `"N1 prior attempt unreconciled"`) | `Integrity("N1 destruction not established")`, `closed` |
| `unwind_001_after_admission` | `trap_plan.rs:1174` (`trap_plan.rs:2556`) | `425` | `0x0` | `AdmittedAttempt` (`Contract` `1,572,864` B via `destroy_contract`) | `0` (both `3`-alloc scopes `destroyed=true`) | `0` B (`6` retired allocs) | `Integrity("N1 attempt abandoned")`, `closed` |
| `unwind_001_owner_boundary` | `trap_plan.rs:299` (`trap_plan.rs:2601`) | `21,968` | `0xf` | `NativePlanV1`, `TrapCutLedger`, `AdmittedAttempt` | `1` lowering scope (`442,384` B, `destroyed=false`) | `442,384` B (`6` retired allocs) | `Integrity("N1 destruction not established")`, `closed` |
| `unwind_001_after_encode` | `trap_plan.rs:161` (`trap_plan.rs:2650`) | `472,018` | `0x3f` | `Encoded`, `(paths, maxima)`, `PathProof`, `StaticFrames`, `NativePlanV1`, `TrapCutLedger`, `AdmittedAttempt` | `2` (validation `1,046,656` B + lowering `442,384` B, `destroyed=false`) | `1,489,040` B (`7` retired allocs) | `Integrity("N1 destruction not established")`, `closed` |
| `unwind_001_pre_retirement` | `trap_plan.rs:360` (`trap_plan.rs:2694`) | `698,617` | `0x1fff` | `Encoded`, `NativePlanV1`, `TrapCutLedger`, `AdmittedAttempt` (`Decoded` & `Scratch<Replay>` already dropped) | `2` (validation `1,057,317` B + lowering `442,384` B, `destroyed=false`) | `1,499,701` B (`7` retired allocs) | `Integrity("N1 destruction not established")`, `closed` |

### 5.3 Item 7 — Accounting boundary attacks (`ACCOUNTING-001`)

- **Component arithmetic, overflow, underflow, ZST, and retirement-ledger boundaries (`accounting_001_component_boundaries` at `fixture/attempt.rs:1823–2226`):**
  - **Subprobe A (zero/escrow/work ceilings):** `begin_attempt(0, _)` rejects with `ConfiguredLimit("N1 attempt cleanup")` (`0` accounts opened); `begin_attempt(1, 0)` reserves `1` terminal escrow unit leaving `work_left == 0`, rejects `work(1)` with `ConfiguredLimit("N1 attempt work")`, and closes cleanly `Ok(())` on a fresh `W=1` account; `begin_attempt(usize::MAX, 0)` rejects `work(usize::MAX)` without wraparound.
  - **Subprobe B (cleanup reservation overflows):** `CleanupScope::reserve_allocation` rejects `scope.reserved + units > usize::MAX` with `ConfiguredLimit("N1 cleanup count overflow")` (`fixture/attempt.rs:255–258`); `Attempt::reserve_cleanup` rejects `record.cleanup_reserved + units > usize::MAX` with `ConfiguredLimit("N1 cleanup overflow")` (`fixture/attempt.rs:993–996`).
  - **Subprobe C (storage, layout, ZST, and restoration overflows):** `Layout::array::<u64>((usize::MAX / 8) + 1)` rejects with `ConfiguredLimit("N1 vector storage overflow")` and `0` bytes charged; `len=1 + additional=usize::MAX` rejects with `ConfiguredLimit("N1 vector length overflow")`; `try_box(())` (`fixture/attempt.rs:966–969`) charges `1` work and `0` bytes, while `Vec::<()>::new()` (`capacity() == usize::MAX` in Rust `std::vec::Vec`) is rejected fail-closed at `fixture/attempt.rs:924–927` with `Integrity("N1 vector must be fresh and empty")`, establishing that `fixture/attempt.rs:934–936` (`"N1 zero-sized vector allocation"`) is a dominated defense-in-depth guard; `CleanupScope::preflight_bytes` rejects `bytes` and `allocations` `usize::MAX + 1` with `ConfiguredLimit("N1 scoped storage overflow")` and `ConfiguredLimit("N1 allocation count overflow")`; `charge_storage` and `release_destroyed` reject `usize::MAX + 1` with `ConfiguredLimit("N1 live storage overflow")` and `ConfiguredLimit("N1 storage release overflow")`.
  - **Subprobe D (disposal count, unreconciled escrow, and live-at-close):** `cleanup(0, 1)` at `cleanup_spent == usize::MAX` rejects with `ConfiguredLimit("N1 cleanup count overflow")`; unretired extra escrow rejects `finish_closed()` with `Integrity("N1 unreconciled cleanup")`; unretired live bytes reject `finish_closed()` with `Integrity("N1 live storage at closure")` and block subsequent `Request` issuance with `Integrity("N1 prior attempt unreconciled")`.
  - **Subprobe E (seal-preflight conservation, zero-byte duplicate scope, and all 11 checked limbs):** Verifies an exact `W=99, S=8` (`1` escrow + `1` reserve + `1` alloc + `96` preflight) positive conservation control (`remaining == (0, 0, 2)`, closes `Ok(())`), an **undominated zero-byte duplicate scope** `[&s0, &s1, &s1]` (`s1.bytes == 0, s1.allocations == 0, s1.reserved == 0`, sums conserved, rejected solely by `std::ptr::eq(scopes[1], scopes[2])` at `fixture/attempt.rs:1036` with `Integrity("N1 trap retirement ledger")`), and all 11 per-limb failure checks (`scope_destroyed`, `scope_allocs_gt_reserved`, `bytes_overflow`, `allocations_overflow`, `reserved_overflow`, `work_left_above_initial` restored before `Drop` per `fixture/attempt.rs:184`, `storage_live_mismatch`, `missing_terminal_escrow`, `storage_cap_mismatch`, `cleanup_left_short`, and `cleanup_spent_overflow`).
- **Integrated T2 boundary controls (`trap_plan.rs:2766–2898`):**
  1. `accounting_001_t2_zero_and_escrow_floor`: `TrapRequest::begin_attempt(0, T2_STORAGE)` rejects before opening an `Attempt` (`ConfiguredLimit("N1 attempt cleanup")`), and a fresh `TrapRequest::begin_attempt(1, T2_STORAGE)` account (`work_left == 0` after `1` terminal escrow) fails at `run_trap_custody`'s 32-unit entry debit (`denial.requested == 32, available == 0`) and satisfies `LIFECYCLE-001`–`004`.
  2. `accounting_001_t2_retained_prefix_over_limit`: Fresh `TrapRequest` account (`W = 669,634, S = 3,145,728`) pays `attempt.work(1)` pre-entry and completes full lowering, encode, decode, source comparison, and `T2_RECEIPT_WORK` (`256`), reaching `trap_plan.rs:330–336` with `attempt.work_spent() == Some(669,634) > 669,633` (`retained_limit`) and `work_left == 0` (`reached = 0x3ff`), rejecting with `Integrity("N1 trap custody retained work")` before `t2-oracle-and-finalization` (`trap_plan.rs:339`) and retiring all `84` allocations to `storage_live == 0`.
  3. `accounting_001_t2_disposal_allowance_boundary`: Root-3 `Request::new(fixture, FunctionId(3))` account at exact ceiling `W = 21,872` (`1` escrow + `392` `admit_accounted` + `21,479` `lower_accounted_trap_plan`) completes lowering with `remaining().0 == 0`, retires all `56` allocations (`6` admission + `50` lowering) within prepaid `cleanup_left`, and closes `Ok(())` with `(0, 3,145,728, 3,145,728, 56)`.

### 5.4 Item 8 — Cross-thread and lifetime escape analysis (`THREAD-001`)

Under unmodified production definitions, **all twelve T2 custody, account, representation, and source types are `!Send` and `!Sync`**:
`TrapSeal`, `TrapCustody`, `Attempt`, `CleanupScope`, `AdmittedAttempt`, `Budget`, `codec::Encoded`, `NativePlanV1`, `Contract`, `TrapRequest`, `Request`, and `Fixture` (rooted in `Rc<execution::Approval>` and `Rc<DeclarationOrigins>` inside `CheckedExecutable` and `RefCell<attempt::Record>` / `RefCell<&mut CleanupScope>` inside `Request`, `TrapRequest`, `Attempt`, and `Budget`). No marker field, `Send`/`Sync` impl, or public capability policy was added or altered.

- **13 calibrated + attributed metadata compile-fail cases (`receipts/thread-001-compile-fail/thread-001-cases.json`, executed by `receipts/thread-001-compile-fail/verify-wave-two-b-thread.py` into `receipts/thread-001-compile-fail/results/` on tree `a7582c7629e5a2ac29a05ea42007d4197282e29d`):**
  - `THREAD-001-seal-scoped-move` & `THREAD-001-seal-scoped-share` (`std::thread::scope` `s.spawn(move || ...)` and `s.spawn(|| std::hint::black_box(seal))` -> `E0277`, `!Send` / `!Sync`).
  - `THREAD-001-custody-send` & `THREAD-001-custody-sync` (`TrapCustody` -> `E0277`).
  - `THREAD-001-attempt-scoped-move` & `THREAD-001-attempt-scoped-share` (`Attempt` / `&Attempt` across `std::thread::scope` -> `E0277`).
  - `THREAD-001-cleanup-scope-send-sync` (`CleanupScope` -> `E0277`), `THREAD-001-admitted-and-budget-send` (`(AdmittedAttempt, Budget)` -> `E0277`), `THREAD-001-plan-send-sync` (`NativePlanV1` -> `E0277`), `THREAD-001-encoded-send-sync` (`codec::Encoded` -> `E0277`), and `THREAD-001-issuer-and-fixture-send` (`(Fixture, Request, TrapRequest, Contract)` -> `E0277`).
  - `THREAD-001-attempt-static-escape` (even given `fixture: &'static Fixture`, `Attempt<'_>` borrows local `TrapRequest` and rejects `require_static(attempt)` with `E0597`), and `THREAD-001-lexical-frame-escape` (returning `Attempt<'a>` past its local `TrapRequest` frame rejects with `E0515`).
- **Executed OS-thread isolation (`thread_001_independent_thread_isolation` at `trap_plan.rs:2902–2945`):** Spawns a real OS worker thread preparing its own independent `Fixture` and `TrapRequest` while the main thread holds an active `TrapRequest` and sets thread-local `PHASE`. Verifies worker `PHASE.get().is_none()` (TLS isolation), strictly disjoint monotonic atomic `request_id`/`attempt_id` values (`AtomicU64`), zero cross-thread state interference when the worker fails at `W = 32`, and clean `Ok(())` closure of the main thread's independent `Attempt`.

### 5.5 Item 9 — Configuration parity (`CONFIG-001`)

`Cargo.toml:1–7` and `compiler/Cargo.toml:1–27` declare **zero** `[features]` tables and zero `cfg(feature = ...)` gates exist in the workspace. Configuration parity was verified across all applicable build and target configurations (`receipts/config-001-parity-summary.json` and `trap_plan.rs:2949–2982`):

| Configuration | Binary / artifact | Byte size & SHA-256 | Executed result |
| --- | --- | --- | --- |
| Debug `--lib` unit test suite | `bowfin_compiler-45fc9919f6684d28` (retained mode `0755`) | `346,891,736` B / `5a43a6936ab14422b54d334d0a5066dc90b1f15dbfdeaf4b0dd1f6523a69daf1` | `1431 passed; 0 failed; 47 ignored` (`0` exit) + **`46/46`** targeted Wave 2B/2A/1C/1B/pure controls PASS (`cfg!(debug_assertions) == true`) |
| Release `--release --lib` unit test suite | `bowfin_compiler-266c5dd1ab027421` (`opt-level=3`, `debug=false`) | `44,346,824` B / `c8e7ddc9ba8bc950bd5a3b1072389fe09460cc6a5166d4fda224b40f812677eb` | `1431 passed; 0 failed; 47 ignored` (`0` exit) + **`46/46`** targeted Wave 2B/2A/1C/1B/pure controls PASS (`cfg!(debug_assertions) == false`; receipts in `receipts/release-parity/`) |
| Ordinary non-test debug & release `rlib` metadata | `rustc +1.80.0 --crate-type=rlib` (debug & `-C opt-level=3`) | `receipts/ordinary-test-route-exclusion.log` | Exit `0` on both; `trap_plan.rs` absent from both `.dep-info` listings |
| Workspace all-targets check & TC-001 gates | `cargo check -j 1 --offline --locked --workspace --all-targets` | `receipts/all-targets.*`, `receipts/tc001-*` | Exit `0`; `276` Rust files scanned (`0` bounded aggregates); `1.80.0; observed=affected` |

### 5.6 Item 10 — Out-of-tree mutation adequacy (`MUTATION-001`, 21 single-guard overlays)

`receipts/mutations/run_mutation_sweep.py` extracted a disposable `git archive` copy of `a7582c7629e5a2ac29a05ea42007d4197282e29d` outside the candidate repository, calibrated all `17` runtime and `3` compile-fail killer controls on the unmodified baseline first, applied and reverted **21 single-guard mutations** one at a time across all 12 material guard families (`receipts/mutations/M01-*` through `M21-*` and `receipts/mutations/mutation-kill-summary.json`), deleted the scratch workspace, and verified `/home/antigravity/work/bowfin-wave-2b` remained untouched after every step:

| Mutant ID | Target source locus | Single guard / limb bypassed | Killing control(s) & observed kill |
| --- | --- | --- | --- |
| `M01-profile-outer` | `fixture/attempt.rs:516` | `TrapRequest::new` outer `profile != PROFILE` gate | `SELECT-001`, `MIX-001-profile` (runtime exit `101`) |
| `M02-profile-inner` | `trap_plan_static.rs:64` | `StaticFrames::new` inner `profile != PROFILE` limb | `MIX-001-profile` (runtime exit `101`) |
| `M03-oneshot-issuance` | `fixture/attempt.rs:538` | `TrapRequest::begin_attempt` `phase != Phase::Unissued` gate | `REPLAY-001-closed` (runtime exit `101`) |
| `M04-issuer-generation-limb` | `fixture/attempt.rs:564` | `TrapRequest::require_attempt` generation-equality limb | `ABA-001` Subprobe A (runtime exit `101`) |
| `M05-entry-require-attempt` | `trap_plan.rs:395–397` | `run_trap_custody` entry `issuer.require_attempt(attempt)` | `MIX-001-attempt-entry` (runtime exit `101`) |
| `M06-original-contract-limb` | `trap_plan.rs:289` | `!ptr::eq(self.original_contract, contract)` limb (`same_approval` kept) | `REPLAY-001-active` (runtime exit `101`) |
| `M07-prior-observation-guard` | `trap_plan.rs:286` | `self.observed.is_some()` prior-receipt replay limb | `REPLAY-001-closed` (runtime exit `101`) |
| `M08-retained-prefix-bound` | `trap_plan.rs:332` | `if !retained_prefix_ok` retained-work ceiling gate | `ACCOUNTING-001-t2-retained-prefix` (runtime exit `101`) |
| `M09-oracle-wire-limb` | `trap_plan.rs:352` | `oracle_wire != self.oracle` limb (digest limb intact) | `TOCTOU-001-wire` killed (exit `101`); orthogonal `TOCTOU-001-digest` passed (exit `0`) |
| `M10-oracle-digest-limb` | `trap_plan.rs:352` | `hex(oracle_digest) != ORACLE_DIGEST` limb (wire limb intact) | `MIX-001-digest`, `TOCTOU-001-digest` killed (exit `101`); orthogonal `TOCTOU-001-wire` passed (exit `0`) |
| `M11-decode-framing-magic` | `trap_plan_codec.rs:398` | `framing` `BWN1PLAN` 8-byte header magic check | `MIX-001-wire-framing` (runtime exit `101`) |
| `M12-static-source-compare` | `trap_plan_static.rs:172` | `StaticFrames::compare` byte-prefix correspondence check | `MIX-001-wire-source` (runtime exit `101`) |
| `M13-independent-path-validator` | `trap_plan.rs:180` | `trap_plan_compare::validate` invocation | `RESOURCE-004-comparator`, `PARTIAL-001-stage6` (runtime exit `101`) |
| `M14-retirement-scope-distinctness` | `fixture/attempt.rs:1036` | `std::ptr::eq(scopes[1], scopes[2])` pointer distinctness | `ACCOUNTING-001-component` Subprobe E 0-byte duplicate scope (undominated runtime exit `101`) |
| `M15-retirement-scope-open-state` | `fixture/attempt.rs:1046` | `scope.destroyed` open-scope check in retirement preflight | `ACCOUNTING-001-component` Subprobe E (runtime exit `101`) |
| `M16-retirement-terminal-escrow-conservation` | `fixture/attempt.rs:1063` | `record.cleanup_reserved == reserved` (`1 + sum(scopes)`) limb | `ACCOUNTING-001-component` Subprobe E (runtime exit `101`) |
| `M17-retirement-storage-cap-conservation` | `fixture/attempt.rs:1062` | `storage_left.checked_add(bytes) == Some(storage_initial)` limb | `ACCOUNTING-001-component` Subprobe E (runtime exit `101`) |
| `M18-unproved-cleanup-drop-guard` | `fixture/attempt.rs:313` | `Drop for CleanupScope` `!self.destroyed && self.bytes != 0` retention | `UNWIND-001-component`, `UNWIND-001-owner-boundary` (runtime exit `101`) |
| `M19-privacy-trap-module-visibility` | `mod.rs:191` | Widen `mod trap_plan;` -> `pub(in crate::execution) mod trap_plan;` | `API-001-execution-trap-module` (`E0603` lost; metadata build exited `0`) |
| `M20-seal-consume-borrow` | `trap_plan.rs:242` | Weaken `TrapSeal::consume(self)` -> `consume(&self)` | `API-006-consume-twice` (`E0382` lost; metadata build exited `0`) |
| `M21-attempt-close-borrow` | `fixture/attempt.rs:1078` | Weaken `Attempt::finish_closed(self)` -> `finish_closed(&self)` | `AUTH-005-use-after-close` (`E0382` lost; metadata build exited `0`) |

## 6. Regression verification and Clippy baseline parity

- **Runtime regressions (debug & release):** Wave 2A (`11/11`), Wave 1C (`7/7`), Wave 1B (`3/3`: `SELECT-001`, `AUTH-001`, `AUTH-004`), SHA-256 streaming/boundary controls (`2/2`), retained-prefix pure controls (`3/3`), and the full non-ignored library unit suite (`1,431 passed; 0 failed; 47 ignored`) passed `100%` in both debug and release profiles.
- **Direct unmodified Wave 1A (`26/26`) and Wave 1B (`AUTH-005`, `1/1`) compile-fail regressions:** Executed **directly via the committed unmodified `scripts/verify-bed-038-trap-t2-wave-1a.py` harness** (`scripts/verify-bed-038-trap-t2-wave-1a.py:1–313`) on a disposable clone of the candidate repository with index and working tree at `a7582c7629e5a2ac29a05ea42007d4197282e29d` and `HEAD` soft-reset to `0f9acc39d60079bf078141a0a2874c5ce964803d` for `--wave 1a` and `481962d24e1548aa964cc168419a8bf14ac77021` for `--wave 1b`. To fit per-command execution time budgets without modifying the committed harness, the 26 Wave 1A cases were passed across six disjoint JSON input slices preserved verbatim under `receipts/wave-1a-cf-inputs/wave-1a-slice-1.json` through `wave-1a-slice-6.json` (`receipts/wave-1a-cf-slice-1..6/`), and `--wave 1b` ran on the canonical single-case `receipts/wave-1a-cf-inputs/wave-1b-auth-005.json` (`56e0eb1dbbcf48736405e12ddc78b67b354e0ecd3fe1028835f6dff7dee42cde`, `receipts/wave-1b-cf-auth-005/`). All `27/27` cases exited `0`.
- **Strict and non-fatal Clippy baseline parity (`receipts/clippy-parity-summary.json`):**
  - `cargo clippy -j 1 --offline --locked --workspace --all-targets --message-format=json -- -D warnings` on clean target directories exits **`101` on both** the Wave 2A baseline (`2c8a9b19a8e4cef7f60d1a6754c36b3bb16eceb8`) and the Wave 2B candidate (`56d8d9f8c452d70cb7441eb1290461d6b924f5e7`) — **not** a Clippy pass — with the exact same `6` pre-existing compiler messages (`compiler/execution/machine/conformance/compare.rs` lines `3315`, `3332`, `4703`, `2874`, unmoved `Request::fixture` dead-code diagnostic at `fixture/attempt.rs:375`, and the abort summary).
  - Non-fatal `cargo clippy -j 1 --offline --locked --workspace --all-targets --message-format=json` exits **`0` on both** baseline and candidate with an **identical `1,575`-message multiset** (`0` diagnostics in `trap_plan.rs`; only the single inherited `Request::fixture` at `fixture/attempt.rs:375` in `attempt.rs`).

## 7. Scope boundary and explicitly open / uncredited items

Wave 2B claims engineering completion **only** for Wave 2 items 5–10 (`PARTIAL-001`, `UNWIND-001`, `ACCOUNTING-001`, `THREAD-001`, `CONFIG-001`, and out-of-tree `MUTATION-001` over the guards enumerated in §5.6), subject to independent technical review and Greg Krsak's sole owner acceptance.

**Zero credit is claimed** for any of the following still-open or separately gated items:

1. **Open Wave 1 negative items:** `RESOURCE-003` (encoder output-reserve denial), `SELECT-002` runtime lowerer wrong-root execution, `AUTH-002`, `AUTH-003`, `AUTH-006`, **numeric stale-generation `AUTH-005` (explicitly uncredited per Greg Krsak's ruling on `W2A-M04` in Issue #117 comment `7717680319`)**, `REP-*` (`REP-001`–`005` leaf/correspondence matrices), and `LEDGER-*` (`LEDGER-001`–`007` full retirement-ledger closure beyond the preflight arithmetic/distinctness boundaries exercised in `ACCOUNTING-001` and `PARTIAL-001-stage9`).
2. **Wave 3 hardening:** Miri, AddressSanitizer, LeakSanitizer, UndefinedBehaviorSanitizer, property-based accounting/custody generators, structured representation/custody fuzzing, durable fuzz corpora, multi-iteration soak testing, destruction-order mutation overlays, and host-memory-pressure testing.
3. **Positive T2 diagnostic & downstream gates:** `trap_plan_t2_positive_custody` (not executed, by instruction), production source edits, Stage N2/N3, `staging` (`ed79b95c8c9d5646dd42f1724a1d32843fa28bba`), `prod`, pull requests, or merge authorization.
