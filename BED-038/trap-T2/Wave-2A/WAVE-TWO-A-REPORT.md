# BED-038 Stage N1 `trap` T2 Wave 2A — authority mixing, replay, TOCTOU, and ABA boundaries

**Agent:** Arnold (Primary Implementation Engineer), executed in Antigravity / Gemini 4 Carbon High
**Governing issue:** `gregkrsak/bowfin` Issue #117
**Accepted baseline disposition:** Issue #117, comment `7301809401` (Wave 1C checkpoint `4f9b2256834e7c3c5c0b657dac776790a3c5bb7b`)
**Campaign direction:** Issue #117, comment `7242496924` (Wave 2 items 1–4 and evidence rules)
**Controlling charter:** `gregkrsak/klyxr-ai-governance` `prod` `agents/arnold/CHARTER.md`
**Accepted baseline:** Wave 1C checkpoint `4f9b2256834e7c3c5c0b657dac776790a3c5bb7b`, tree `8ca28786030a07c3e82329c6e2dfbfe55dd43a98`

## 1. Disposition

**ENGINEERING COMPLETE — INDEPENDENT REVIEW PENDING (LOCAL VALIDATION & PACKAGING ONLY; MERGE NOT AUTHORIZED).**

All eleven authorized Wave 2A arrangements (`MIX-001` × 6, `REPLAY-001` × 2, `TOCTOU-001` × 2, and `ABA-001` × 1) completed on top of the authenticated Wave 1C baseline under pinned Rust `1.80.0`. Every integrated failing runtime arrangement issued its own fresh one-shot account at its exact zero-slack work ceiling (`work_left == 0` at rejection, zero `ConfiguredLimit` masking), proved reach to its intended `ErrorKind::Integrity(...)` boundary via explicit reach bitmasks, preserved the first error before cleanup, disposed every initialized scope once in reverse lawful order (`destroyed: true`), reconciled counted live storage to zero, refunded no work, produced no `TrapSeal` or publication authority, and satisfied `LIFECYCLE-001` through `LIFECYCLE-004` on the poisoned `Attempt`. No production-code defect or specification ambiguity was uncovered, and zero non-test lines were changed.

The checkpoint is committed locally as one direct child of the accepted Wave 1C baseline:

```text
Branch            bed-038-n1-implementation
Commit            2c8a9b19a8e4cef7f60d1a6754c36b3bb16eceb8
Tree              2b60fd5ffadbf163aec4d44ecdaa2d2e2350b037
Sole parent       4f9b2256834e7c3c5c0b657dac776790a3c5bb7b
Parent tree       8ca28786030a07c3e82329c6e2dfbfe55dd43a98
Grandparent       ade59fcb1d823887373ea23b90c45033ec284183
Indexed paths     571
Subject           test: verify trap T2 Wave 2A adversarial boundaries
Changed paths     M compiler/execution/native/fixture/attempt.rs   +169 -0
                  M compiler/execution/native/trap_plan.rs         +906 -7
Total             2 files changed, 1075 insertions(+), 7 deletions(-)
Final inventory   427adcb54343cc8fdf023f3ca33aed6dd05395cbfbcfcae628da563abd2ac9c7
```

The index and working tree are clean. No remote branch (`cybersecurity-evidence`, `staging`, `prod`, or `bed-038-n1-implementation`) was pushed or modified; no pull request, merge, or GitHub comment was performed.

## 2. Startup, governance, and baseline authentication

The live Arnold charter was retrieved from `gregkrsak/klyxr-ai-governance` `prod` (`agents/arnold/CHARTER.md`, `22,598` bytes, Git blob `bac352eaaba3c9a03d00e6d4597fbdbbc22409e0`, SHA-256 `d534ece1121adf5406ca7d26cb5ae6ebc6ae5e9514ebfdea1062b2e5830d8fd7`) and read in full alongside Issue #117 comments `7242496924` and `7301809401`.

`gregkrsak/bowfin` branch `cybersecurity-evidence` was cloned read-only at commit `3a4edd29ed3a0ee99ec27f2b47dfae527fd44062` (tree `0271bda8033a8266d59739670150464432dfc56d`). `BED-038-N1-trap-T2-Wave-1C.zip` was reassembled from `BED-038/trap-T2/Wave-1C/package/BED-038-N1-trap-T2-Wave-1C.zip.part-000` through `part-004` and verified via `verify_wave.py` and the bundled `receipts/verify-wave-one-c-package.sh` before any edit:

| Authenticated input | Bytes | SHA-256 |
| --- | ---: | --- |
| `agents/arnold/CHARTER.md` | 22,598 | `d534ece1121adf5406ca7d26cb5ae6ebc6ae5e9514ebfdea1062b2e5830d8fd7` |
| `BED-038-N1-trap-T2-Wave-1C.zip` | 38,130,083 | `71a638f2017f1c9ea7b61055aa7ee4c1fda2bfc4f90b42f7401fd121cd819f6a` |
| `BED-038-N1-trap-T2-Wave-1B.zip` | 14,180,222 | `70925beed38878257ff81949b12df30db528c5aa6e77d88b4d44c6b9007d992f` |
| `BED-038-N1-trap-T2-Wave-1A.zip` | 15,826,356 | `e3f6e49e018cc809a1e544098261dfee09e307ab0527d8b46a206b2d476c6345` |
| `rust-trap-object.bin` | 28,920 | `b36d92fca336ea476b1326454667285d9d8ac08a6ed30582da0372fd531584aa` |
| `rust-compute-object.bin` | 61,219 | `b604ab3bc5d92f311e187954bed401291058399b691a6cf928c93411913b33a6` |

The reconstructed Wave 1C checkout verified identically at branch `bed-038-n1-implementation`, commit `4f9b2256834e7c3c5c0b657dac776790a3c5bb7b`, tree `8ca28786030a07c3e82329c6e2dfbfe55dd43a98`, sole parent `ade59fcb1d823887373ea23b90c45033ec284183`, `571` indexed paths (`549` × `100644`, `22` × `100755`), and stage inventory `33a98548ae8df67bdb71fe60dc97971bf40ea46d50425d0ef3a2b49629833c50`. `AGENTS.md` and the canonical `docs/ai/` inputs matched their recorded digests unchanged:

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

## 3. Host environment and pinned Rust 1.80.0 toolchain

Execution ran on a dedicated Linux `x86_64` VM (`7.8 GiB` RAM = `7,958.95 MiB`, `8.0 GiB` swap, `2` vCPUs, `98 GiB` disk with `85 GiB` free). Pinned Rust `1.80.0` matching `rust-toolchain.toml` was provisioned outside the repository at `/opt/rustup/toolchains/1.80.0-x86_64-unknown-linux-gnu`:

```text
rustc 1.80.0 (051478957 2024-07-21)   commit-hash 051478957371ee0084a7c0913941d2a8c4757bb9
host x86_64-unknown-linux-gnu         cargo 1.80.0 (376290515 2024-07-16)
rustfmt 1.7.0-stable (0514789 2024-07-21)   clippy 0.1.80 (0514789 2024-07-21)
```

Before writing Wave 2A, baseline `cargo test --offline --locked -p bowfin-compiler --lib` (`1,431 passed; 0 failed; 16 ignored`) and all accepted Wave 1B and Wave 1C runtime controls were executed and passed under Rust `1.80.0`. All build artifacts and temporary directories resided outside the checkout on the same filesystem device (`/home/antigravity/work/cargo-target` and `/home/antigravity/work/wave-2a-stage/tmp`).

## 4. Source-boundary census (`100% #[cfg(test)]`-only)

Only two files changed, both strictly inside `#[cfg(test)]` compilation boundaries:

1. `compiler/execution/native/fixture/attempt.rs` (`+169 / -0`):
   - Appended `aba_001_component_probe` (`#[test] #[ignore = ...]`) inside the existing `#[cfg(test)] mod tests` block at lines `1652–1819`.
   - Zero lines above line `1652` were touched; `Request::fixture` (`line 375`) and `Attempt::preflight_trap_retirement` (`line 1031`) remain at their exact Wave 1C byte and line coordinates.
2. `compiler/execution/native/trap_plan.rs` (`+906 / -7`):
   - `trap_plan.rs` is itself gated by `#[cfg(test)] mod trap_plan;` in `compiler/execution/native/mod.rs:190–191` and is verified excluded from ordinary non-test `libbowfin_compiler.rmeta` dependency listings (`receipts/wave-two-a-ordinary.dep-info`).
   - Added a minimal, non-generic lexical `TrapControl { probe: TrapProbe, reached: u32 }` and optional test operands (`control`, `test_wire`, `test_digest`) on `TrapCustody` and `validate_trap_object`. On the nominal `None` route (`run_trap_custody` and `with_validated_object`), control flow and work/storage debits are completely unchanged. No hook, branch, or fallible operation exists at or after `budget.preflight_trap_retirement(...)` or `TrapSeal`.
   - The `7` replaced lines in `trap_plan.rs` consist strictly of: (a) passing `None` from `with_validated_object` (`1` line), (b) routing `wire` in `validate_trap_object` (`1` line), (c) forwarding `(control, decode_wire)` into `validate_trap_object` (`2` lines), (d) comparing `oracle_wire` / `oracle_digest` at the existing oracle gate (`1` line), and (e) updating the two shifted `trap_plan.rs` line-number assertions in `wave_one_c` (`261 -> 321` for `RESOURCE-005-receipt` and `272 -> 333` for `RESOURCE-005-oracle`; `2` lines).
   - Added `run_controlled_trap_custody` and `#[cfg(test)] mod wave_two_a` (`lines 1097–1913`) holding the ten `MIX-001`, `REPLAY-001`, and `TOCTOU-001` arrangements. `mod wave_two_a` uses explicit `super::{...}` imports rather than `use super::*;` so `rustc` short-name diagnostic disambiguation for `TrapCustodyReceipt` in Wave 1A's `API-004-from-receipt` compile-fail control remains byte-for-byte compatible.

No public API, constructor, trait implementation, re-export, global/thread-local authority, allocator failpoint, synthetic debit, `unsafe` block, dependency, Cargo feature, target, or workflow was added. Both the Wave-1B-inherited TC-001 scanner (`276` scanned Rust files, `7` excluded fixtures/probes) and the in-tree `scripts/verify-rustc-164250.py` on both modified files report `0 reviewed bounded aggregates`.

## 5. Derivation of zero-slack work floors

Every integrated failing Wave 2A runtime account was derived from the unmodified paid prefix so that `work_left == 0` (`terminal.work_spent == W`) at the exact intended `Integrity` rejection site, proving both that no earlier resource denial masks the attack (`construction_denial().is_none()`) and that no excess work slack is over-allocated:

- **Escrow + entry + admission (`393`):** `1` terminal escrow + `32` (`T2_ISSUER_WORK`) + `392` (`admit_accounted`) = `425` cumulative (`393` without `T2_ISSUER_WORK` for standalone donor/prior admission accounts `W_ADMIT_ONLY = 393`).
- **Lowering + owner guard (`W_OWNER_GUARD = 21,968`):** `425` + `21,479` (`lower_accounted_trap_custody` up to `accept_validated_plan`) + `64` (`T2_ORIGIN_WORK`) = `21,968`, reaching `TrapCustody::accept_validated_plan` (`trap_plan.rs:283–293`) with `work_left == 0`.
- **Inner static-source profile check (`W_PROFILE_STATIC = 21,979`):** `21,968` + `11` (`StaticFrames::new` header debit before `profile != PROFILE` at `trap_plan_static.rs:146`) = `21,979`.
- **Wire framing check (`W_WIRE_FRAMING = 472,029`):** `472,018` (prefix through `codec::encode`, matching Wave 1C `RESOURCE-004-decode`) + `11` (`codec::decode` framing debit for `61,219`-byte `BWN1DCT1` wire before header magic rejection at `trap_plan_codec.rs:398`) = `472,029`.
- **Wire static-source association check (`W_WIRE_SOURCE = 578,879`):** `472,018` (through `codec::encode`) + `77,304` (`codec::decode` of canonical `28,920`-byte `BWN1PLAN` frame layout) + `29,557` (`trap_plan_compare::validate` + Frame 1 `StaticFrames::compare(1, ...)` debit before `contract_sha256` mismatch at `trap_plan_static.rs:172`) = `578,879`.
- **Oracle wire/digest check (`W_ORACLE_MISMATCH = 698,617`):** `669,377` (full `validate_trap_object` prefix) + `256` (`T2_RECEIPT_WORK`, `spent = 669,633 <= 669,633` passing `retained_prefix_ok`) + `28,984` (`ORACLE_LEN + 64`) = `698,617` (matching Wave 1C `RESOURCE-006`'s pre-retirement prefix), reaching `trap_plan.rs:350` with `work_left == 0` and rejecting before `budget.preflight_trap_retirement(...)`.

## 6. Wave 2A attack register (11 authorized arrangements)

Every arrangement runs in its own isolated fresh single-threaded process (`--exact --ignored --nocapture --test-threads=1`) against authenticated retained objects `rust-trap-object.bin` (`BWN1PLAN`, root `3`, `28,920` B) and `rust-compute-object.bin` (`BWN1DCT1`, root `2`, `61,219` B).

| Arrangement | Evidence class | Invariant under attack | Construction & account population | Intended boundary & reach mask | First error (`ErrorKind::Integrity`) | `W` / `terminal work_spent` / `work_left` | `S` / peak /retired allocs |
| --- | --- | --- | --- | --- | --- | ---: | ---: |
| `MIX-001-profile` | Calibration + integrated runtime | Selected `Profile` (`Backend::Cranelift`) binds both outer `TrapRequest::new` and inner `StaticFrames::new` | Pre-gate: `TrapRequest::new(&fixture, DirectLlvm)` (`0` accounts); Inner: fresh one-shot root-3 account passing `DirectLlvm` to `StaticFrames::new` | Outer `fixture/mod.rs:312`; inner `trap_plan_static.rs:146` (`reached = 0x1f`) | Outer: `"N1 trap custody selected profile"`; Inner: `"N1 trap plan approved source"` | `21,979` / `21,979` / `0` | `3,145,728` / `3,145,728` / `56` |
| `MIX-001-attempt-pure` | Executed pure guard | `TrapRequest` accepts only its own root-3 `Attempt`, even when another valid `Attempt` shares the exact `&Fixture` | Same-`Fixture` root-2 `Request(FunctionId(2))` `Attempt` (`W=1, S=0`) + root-3 `TrapRequest` `Attempt` (`W=1, S=0`) | `TrapRequest::require_attempt` (`fixture/attempt.rs:584`) | `"N1 foreign trap attempt"` (0 debits; both close `Ok(())`) | `1` / `0` / `0` (per clean close) | `0` / `0` / `0` |
| `MIX-001-attempt-entry` | Executed entry runtime | `run_trap_custody` rejects a same-`Fixture` foreign-root (`FunctionId(2)`) `Attempt` after the 32-unit entry debit and before `admit_accounted` | Same-`Fixture` root-2 `Attempt` (`W=33, S=0`) + untouched root-3 bystander `Attempt` (`W=1, S=0`) | `run_trap_custody` -> `require_attempt` (`trap_plan.rs:379–381`, before `admit_accounted`) | `"N1 foreign trap attempt"` (poisoned on root-2 `Attempt`; root-3 untouched & closes `Ok(())`) | `33` / `33` / `0` (compute); `1` / `0` / `0` (trap) | `0` / `0` / `0` |
| `MIX-001-digest` | Integrated runtime | Oracle finalization binds both wire bytes and SHA-256 digest to the same root-3 trap authority | Fresh root-3 account (`W=698,617`); authentic encoded trap bytes paired with authentic root-2 `rust-compute-object.bin` SHA-256 (`b604ab3b...`) | `TrapCustody::accept_validated_plan` Limb 2 (`trap_plan.rs:350`, `reached = 0xfff`) | `"N1 trap custody object mismatch"` | `698,617` / `698,617` / `0` | `3,145,728` / `3,145,728` / `84` |
| `MIX-001-wire-framing` | Integrated runtime | Trap structural decoder rejects authentic compute-object wire (`BWN1DCT1`, `61,219` B `<= codec::CAP`) | Fresh root-3 account (`W=472,029`); authentic `rust-compute-object.bin` supplied at `codec::decode` | `codec::decode` -> `framing` (`trap_plan_codec.rs:398`, `reached = 0x7f`) | `"N1 trap plan malformed or noncanonical"` | `472,029` / `472,029` / `0` | `3,145,728` / `3,145,728` / `81` |
| `MIX-001-wire-source` | Integrated runtime | Independent static-frame comparison rejects a structurally canonical `BWN1PLAN` object carrying root-2's `contract_sha256` | Fresh root-3 account (`W=578,879`); `28,920`-byte `BWN1PLAN` with Frame 1 `[58..90]` spliced from authentic root-2 `contract_sha256` (same `fixture_sha256` `[26..58]`) | Passes `codec::decode` & `trap_plan_compare::validate`; rejects at `StaticFrames::compare(1, ...)` (`trap_plan_static.rs:172`, `reached = 0x1ff`) | `"N1 trap plan approved source"` | `578,879` / `578,879` / `0` | `3,145,728` / `3,145,728` / `84` |
| `REPLAY-001-active` | Integrated runtime | Neither an active `TrapRequest` nor an active admitted `Contract` from a healthy donor `Attempt` can be replayed under another `Attempt` | Healthy active donor (`W=393, S=3,145,728`, live `1,572,864` B) rejects `begin_attempt`; fresh same-`Fixture` `Attempt` (`W=21,968`) replays `&Contract` from donor | Same-issuer: `begin_attempt`; Cross-attempt: `!ptr::eq(self.original_contract, contract)` (`trap_plan.rs:286`, `reached = 0x7`); donor closes `Ok(())` | Reissue: `"N1 trap request already issued"`; Custody: `"N1 trap custody original owner"` | `21,968` / `21,968` / `0` (donor `393` closes `Ok`) | `3,145,728` / `3,145,728` / `56` (donor `6`) |
| `REPLAY-001-closed` | Integrated runtime | Neither a cleanly closed `TrapRequest` (`Ok(())`) nor a prior `TrapCustodyReceipt` observation can grant authority to a new generation or `Attempt` | Prior account (`W=393, S=3,145,728`) admits, retires `6` allocs, closes `Ok(())`, and rejects generation-2 `begin_attempt`; fresh `Attempt` (`W=21,968`) enters `accept_validated_plan` with prior receipt observation | Closed issuer: `begin_attempt`; Custody: `self.observed.is_some()` (`trap_plan.rs:283`, `reached = 0x7`) | Reissue: `"N1 trap request already issued"`; Custody: `"N1 trap custody original owner"` | `21,968` / `21,968` / `0` (prior `393` closes `Ok`) | `3,145,728` / `3,145,728` / `56` (prior `6`) |
| `TOCTOU-001-digest` | Integrated runtime | Post-validation digest mutation (`digest[31] ^= 1` after `validate_trap_object` and `retained_prefix_ok` pass) cannot reach retirement preflight or `TrapSeal` | Fresh root-3 account (`W=698,617`); full encode/decode/source validation passes; 1-bit digest flip before oracle gate while `encoded.bytes() == oracle` | `TrapCustody::accept_validated_plan` Limb 2 (`trap_plan.rs:350`, `reached = 0xfff`, bit `1<<12 == 0`) | `"N1 trap custody object mismatch"` | `698,617` / `698,617` / `0` | `3,145,728` / `3,145,728` / `84` |
| `TOCTOU-001-wire` | Integrated runtime | Post-validation wire substitution (`wire[28919] ^= 1` after `validate_trap_object` and `retained_prefix_ok` pass) cannot reach retirement preflight or `TrapSeal` | Fresh root-3 account (`W=698,617`); full encode/decode/source validation passes; 1-byte wire flip before oracle gate while `hex(encoded.digest()) == ORACLE_DIGEST` | `TrapCustody::accept_validated_plan` Limb 1 (`trap_plan.rs:350`, `reached = 0xfff`, bit `1<<12 == 0`) | `"N1 trap custody object mismatch"` | `698,617` / `698,617` / `0` | `3,145,728` / `3,145,728` / `84` |
| `ABA-001` | Component probe (`attempt.rs`) | Reused numeric `attempt_id`, reused `generation`, or reused `&RefCell<Record>` address with real `&Fixture`/`&RefCell<Record>` borrows cannot impersonate live authority | Four subprobes on isolated accounts: (A) live `id` + real borrows + gen `0`/`2` (`W=2, S=64`); (B) live `gen=1` + real borrows + stale `id-1` on same account (closes `Ok(())`); (C) dedicated retirement preflight (`W=97, S=0`, live `id` + `gen=0`); (D) real gen-1 -> gen-2 `&RefCell<Record>` reuse on `Request(FunctionId(3))` (`W=2, S=64` each) | (A) `require_attempt`; (B) `require_attempt`/`work`/`fail`/`cleanup`/`release_destroyed`/`Drop`; (C) `preflight_trap_retirement` (`attempt.rs:1039`); (D) `Attempt::work`/`fail`/`Drop` vs gen-2 | (A) `"N1 foreign trap attempt"`; (B,D) `"N1 terminal attempt"` (`"N1 terminal cleanup attempt"`, `"N1 foreign storage release"`); (C) `"N1 trap retirement ledger"` | (A/B) `2` (`Ok`); (C) `97` / `97` / `0` (`Err`); (D) `2` + `2` (`Ok`) | (A/B) `64` / `0` / `0`; (C) `0` / `0` / `0`; (D) `64` / `0` / `0` |

## 7. Ordered scope disposal and lifecycle obligations

Across every integrated failing custody arrangement (`MIX-001-profile`, `MIX-001-digest`, `MIX-001-wire-framing`, `MIX-001-wire-source`, `REPLAY-001-active`, `REPLAY-001-closed`, `TOCTOU-001-digest`, and `TOCTOU-001-wire`), `issuer.cleanup_events()` recorded exact innermost-first destruction with `destroyed: true` on every scope and `storage_live == 0` prior to closure:

| Arrangements | Observed ordered `(reserved, allocations, bytes)` scopes | Scopes / retired allocs |
| --- | --- | ---: |
| `REPLAY-001-active`, `REPLAY-001-closed` | `(3, 3, 1,572,864) → (104, 50, 442,384) → (3, 3, 1,572,864)` | `3` / `56` |
| `MIX-001-profile` | `(3, 3, 1,572,864) → (0, 0, 0) → (104, 50, 442,384) → (3, 3, 1,572,864)` | `4` / `56` |
| `MIX-001-wire-framing` | `(3, 3, 1,572,864) → (1, 1, 1,152) → (24, 24, 1,046,656) → (104, 50, 442,384) → (3, 3, 1,572,864)` | `5` / `81` |
| `MIX-001-digest`, `MIX-001-wire-source`, `TOCTOU-001-digest`, `TOCTOU-001-wire` | `(3, 3, 1,572,864) → (1, 1, 1,152) → (27, 27, 1,057,317) → (104, 50, 442,384) → (3, 3, 1,572,864)` | `5` / `84` |

The temporary expected-Contract extraction scope `(3, 3, 1,572,864)` always retires first and the original admitted Contract scope `(3, 3, 1,572,864)` always retires last. On every poisoned `Attempt` (including `MIX-001-attempt-entry`'s poisoned root-2 `Attempt` and `ABA-001` Subprobe C's poisoned retirement `Attempt`):

- **`LIFECYCLE-001` (sticky poisoned retry):** Retrying `run_trap_custody` on the poisoned `Attempt` returned the exact original first error at readiness (`self.ready()?`) with zero work debited, zero storage or cleanup activity, `compute_step_body_started == 0`, and byte-identical `entry_observation()`.
- **`LIFECYCLE-002` (one-shot issuer):** `begin_attempt` on `TrapRequest` both while active and after closure returned `Integrity("N1 trap request already issued")` without overwriting the poisoned `Attempt`'s first error or mutating `entry_observation()`.
- **`LIFECYCLE-003` (zero-live closure & first-error preservation):** `attempt.finish_closed()` returned `Err(first)` and closed the record (`phase: "closed"`, `terminal_through == generation`, `cleanup_reserved == 0`, `storage_live == 0`, `storage_available == storage_initial`, `terminal.work_spent == W - work_left`, `terminal.cleanup_spent == disposed`, `terminal.failure == Some(first)`).
- **`LIFECYCLE-004` (no downstream authority):** Every failing arrangement returned `Err(...)` above `budget.preflight_trap_retirement(...)` (or inside `preflight_trap_retirement` for `ABA-001` Subprobe C), before `TrapSeal` construction at `trap_plan.rs:361`; `custody.observed` remained `None`, `seal_consumed == 0`, and no gate, receipt, or publication authority existed.

## 8. Executed validation and regression matrix

All checks executed offline and locked under pinned Rust `1.80.0` (`051478957371ee0084a7c0913941d2a8c4757bb9`). System memory and swap were sampled every `30 ms` from `/proc/meminfo` alongside `getrusage(RUSAGE_CHILDREN)` (`receipts/validation-metrics.json`):

- **Peak host RAM used (cold `--all-targets` check):** `4,232.90 MiB` of `7,958.95 MiB` (`0.00 MiB` swap)
- **Peak host RAM used (final receipt pass across all phases):** `3,409.64 MiB` (`min_sys_avail = 4,549.31 MiB`, `peak_child_maxrss = 2,112.54 MiB`, `peak_swap_used = 0.01 MiB`)
- **Total elapsed validation time (final 6-phase receipt pass):** `1,740.96 s` (`328.15 s` core suite + `1,412.81 s` across all 27 metadata compile-fail overlay cases)

| Validation check | Exact command / receipt | Exit | Elapsed | Peak RAM | Result |
| --- | --- | ---: | ---: | ---: | --- |
| Toolchain identity | `rustc -vV`, `cargo -V`, `rustc --print sysroot` (`candidate-*-identity`) | `0` | `0.09 s` | `608.3 MiB` | `rustc 1.80.0 (051478957)`, `cargo 1.80.0` |
| Whitespace & scoped `rustfmt` | `git diff --cached --check`; `rustfmt --edition 2021 --check --config skip_children=true` on both changed files | `0` | `0.12 s` | `608.8 MiB` | Clean formatting and diff |
| TC-001 source guard & probe | `verify-rustc-164250.py` (`efcc3bcb...`) on 276 files + in-tree scanner on 2 changed files; `scripts/probe-rustc-164250.py --expect affected` | `0` | `13.42 s` | `651.5 MiB` | `0` reviewed bounded aggregates; `1.80.0` confirmed affected |
| Ordinary non-test exclusion | `rustc --crate-type=rlib --emit=metadata,dep-info compiler/lib.rs` | `0` | `4.73 s` | `862.9 MiB` | `trap_plan.rs` excluded from non-test `.dep-info` |
| Workspace all-targets check | `cargo check --offline --locked --workspace --all-targets` | `0` | `21.00 s` | `2,523.0 MiB` | Cold run `117.63 s` / `4,232.9 MiB`; exit `0` |
| Strict Clippy baseline parity | `cargo clippy (-j 1 & cached) --offline --locked --workspace --all-targets --message-format=json -- -D warnings` | **`101`** | `140.00 s` | `2,610.1 MiB` | **Failed (`101`) on both baseline and candidate (not a pass)**; `6/6` raw `lib` messages byte-identical after `<ROOT>` substitution; `529`-msg all-targets profile has `0` diagnostics in `trap_plan.rs` and only unmoved `Request::fixture` (`attempt.rs:375`) |
| Library test build | `cargo test --offline --locked -p bowfin-compiler --lib --no-run --message-format=json` | `0` | `32.75 s` | `2,977.6 MiB` | `bowfin_compiler-45fc9919f6684d28` (`346,485,768` B, SHA-256 `dfcbda93dddf934404c673cd18a44ecf811205aff3ae3ea06fc230e4bc41b407`) |
| SHA-256 & pure prefix controls | `2` SHA-256 boundary tests + `3` `trap_t2_retained_prefix_*` tests (`--test-threads=1`) | `0` | `0.23 s` | `723.8 MiB` | `5/5` passed (`1 passed; 0 failed` each) |
| Wave 2A arrangements (`11`) | `MIX-001` (6), `REPLAY-001` (2), `TOCTOU-001` (2), `ABA-001` (1) (`--exact --ignored --nocapture --test-threads=1`) | `0` | `0.60 s` | `722.1 MiB` | **`11/11` passed** (fresh isolated process each) |
| Wave 1C regressions (`7`) | `RESOURCE-001`, `002`, `004-decode`, `004-comparator`, `005-receipt`, `005-oracle`, `006` | `0` | `0.45 s` | `722.1 MiB` | **`7/7` passed** (`site_line` `321` & `333` verified) |
| Wave 1B runtime regressions (`3`) | `SELECT-001`, `AUTH-001`, `AUTH-004` | `0` | `0.09 s` | `719.3 MiB` | **`3/3` passed** |
| Wave 1A + Wave 1B `AUTH-005` compile-fail regressions (`27`) | `scripts/verify-bed-038-trap-t2-wave-1a.py` across 26 Wave 1A cases (with `API-006-borrow-after-move` attribution correction) + `AUTH-005-use-after-close` (`wave-1ab-cf-cf1..cf5`) | `0` | `1,412.81 s` | `3,409.6 MiB` | **`27/27` independent metadata-only cases passed** on candidate tree `2b60fd5ffadbf163aec4d44ecdaa2d2e2350b037` |
| Full non-ignored library suite | `cargo test --offline --locked -p bowfin-compiler --lib` | `0` | `113.06 s` | `796.9 MiB` | **`1,431 passed; 0 failed; 27 ignored`** (`16` baseline + `11` Wave 2A ignored) |

## 9. Evidence classes and carried-forward observations

- **Executed integrated custody evidence (`8` arrangements):** `MIX-001-profile` (inner), `MIX-001-digest`, `MIX-001-wire-framing`, `MIX-001-wire-source`, `REPLAY-001-active`, `REPLAY-001-closed`, `TOCTOU-001-digest`, and `TOCTOU-001-wire`. Note that in safe Rust `codec::Encoded<'budget>` owns a private `Vec<u8>` + `[u8; 32]` digest without interior mutability or concurrent access; `TOCTOU-001-digest` and `TOCTOU-001-wire` exercise the post-validation oracle check via explicit `#[cfg(test)]` operand substitution inside `TrapCustody::accept_validated_plan` immediately prior to `trap_plan.rs:350`, proving that any post-validation divergence in either limb fails closed before retirement preflight and `TrapSeal`.
- **Executed entry & pre-issuance checks (`3` witnesses):** `MIX-001-profile` (outer `TrapRequest::new`), `MIX-001-attempt-pure` (`TrapRequest::require_attempt`), and `MIX-001-attempt-entry` (`run_trap_custody` entry rejection).
- **Component-level identity probe (`1` arrangement):** `ABA-001` (`fixture::attempt::tests::aba_001_component_probe`) constructs package-private `Attempt` / `RequestBinding` witnesses inside `fixture::attempt::tests` while retaining real `&Fixture` and `&RefCell<Record>` borrows and real live/multi-generation `Record` state, because safe public/module callers outside `fixture` cannot forge `Attempt` fields directly.
- **Metadata compile-fail regressions (`27` cases):** Re-verified on candidate tree `2b60fd5ffadbf163aec4d44ecdaa2d2e2350b037` with every temporary overlay discarded and repository invariance confirmed.
- **Source-ordering conclusions & carried-forward observations:** Non-reachability of `TrapSeal::consume` after `Err(...)` return is a source-order property corroborated by `reached & (1 << 12) == 0` and `custody.observed.is_none()`. Wave 1B observations (`W1B-O01`–`W1B-O03`) and Wave 1C observations (`W1C-O01`–`W1C-O04`, including fixed 24-slot cleanup trace capacity where Wave 2A peaks at `5` scopes, in-tree vs Wave-1B TC-001 scanner scope on untouched files, inherited Strict Clippy exit `101`, and host `glibc` coupling on the retained debug test binary) carry forward unchanged.

## 10. Explicit exclusions and authority boundary

Wave 2 items 5–10 (`PARTIAL-*`, `UNWIND-*`, `ACCOUNTING-*`, `THREAD-*`, `CONFIG-*`, `MUTATION-*`), Wave 3 hardening (Miri, ASan/LSan/UBSan, fuzzing, soak/property testing, host-memory-pressure testing, temporary mutation overlays), `RESOURCE-003`, `SELECT-002` runtime lowerer, `AUTH-002`/`003`/`006`, `REP-*`, `LEDGER-*`, release/configuration parity, and the positive T2 diagnostic (`trap_plan_t2_positive_custody`) were **not** executed. No production source redesign, carrier/product association, replay/native admission, downstream gate, Stage N2/N3 work, `git push`, pull request, merge, or GitHub comment was performed. Human-only merge and continuation authority remain solely with Greg Krsak.
