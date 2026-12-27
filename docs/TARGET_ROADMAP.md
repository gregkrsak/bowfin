# Bowfin Native Target Roadmap

**Status:** Authoritative directional target roadmap (locked by owner Greg Krsak on 2026-12-15; updated 2026-12-19 under Issue #172 and 2026-12-27 under Issue #255; supersedes retired Issue #77).  
**Prepared by:** Miles (Chief Architect) at Greg Krsak's direction.

This document records Bowfin's canonical native-code target progression. It is a directional roadmap—not a platform-support commitment, certification claim, or implementation authorization. Each target requires its own design freeze, implementation evidence, independent review, and human acceptance before claiming support.

## Core architectural invariant

> **Bowfin semantics do not change with the target. Only their validated realization changes.**

Ownership, `Result` obligations, effects, deterministic cleanup order, bounded execution, and terminal-outcome classification remain language properties across hosted, freestanding, and aerospace targets.

Host, backend, target, mode, and qualification profile remain separate concepts:

- **Host:** the machine running the Bowfin compiler and tooling (one authoritative Rust compiler source tree per DP-020).
- **Backend:** the lowering route consuming approved MIR and a validated `NativePlan` (Direct LLVM and C/GCC under BED-038).
- **Target:** CPU architecture, operating environment, ABI, object format, and (for embedded/spaceflight) BSP and execution profile.
- **Qualification profile:** target-qualified platform hardening and evidence rules, kept distinct from invariant Bowfin semantics.

Use **ARM64** in human-facing Bowfin prose; preserve literal `aarch64` where toolchains, target triples, APIs, or artifact identities require that exact spelling.

## Authoritative target progression

| # | Target / Triple | Role & Architectural Axis | Primary Open CI / Validation Route |
|---|---|---|---|
| **1** | `x86_64-unknown-linux-gnu` | **Hosted baseline.** 64-bit ELF, System V AMD64 ABI. Active proving ground for BED-038 dual backends (Direct LLVM + C/GCC). | Native Linux host (pinned toolchain) |
| **2** | `x86_64-pc-windows-gnu` | **Hosted Windows native platform (Stage N2B-2 parity complete, Issue #255).** Holds the ISA constant while flipping ABI, object format, and unwind model (System V/ELF to Win64/PE-COFF), aligning Direct LLVM and Restricted C17 across standalone PE32+ executables and Win32 in-process `.dll` sessions. | Native 64-bit Windows host (`windows-2022` CI, 25/25 Stage N2 controls + Windows 11 hardware parity; MinGW-w64 UCRT GCC + LLVM 18 `llc`) |
| **3** | `thumbv7em-none-eabihf` | **Cortex-M family (Cortex-M4F/M7F).** First bare-metal / freestanding profile: 32-bit pointers, hard-float ABI, no OS/allocator, static stack/flash/RAM budgets, startup, linker maps, and MMIO/interrupt boundaries. | `arm-none-eabi-gcc` + LLVM, QEMU / Renode, commodity Cortex-M hardware |
| **4** | `aarch64-unknown-linux-gnu` | **ARM64 Linux.** First 64-bit non-x86 hosted target; proves ARM64 ISA lowering and Direct LLVM vs. authentic GNU `gcc` backend independence across servers, SBCs, flight computers, and future seL4 foundations, and validates weak memory ordering once concurrency is introduced. | Native ARM64 Linux or `qemu-aarch64` / `qemu-system-aarch64` |
| **5** | `aarch64-apple-darwin` | **Apple Silicon macOS.** Holds the ARM64 ISA constant from `#4` while isolating ELF-to-Mach-O object format, Darwin ABI, and mandatory ad-hoc `codesign` (strictly Apple Silicon; `x86_64-apple-darwin` is out of scope). User builds use Apple Command Line Tools (`cc`, `ld`, `codesign`); C17 builds with Apple Clang prove MIR-to-C17 lowering, Mach-O, and Darwin ABI parity rather than LLVM-vs-non-LLVM backend independence (which is proven for ARM64 on `#4`). | Apple Silicon macOS runner (Apple Command Line Tools) |
| **6** | `riscv32imac-unknown-none-elf` | **RV32 bare metal.** Open-ISA 32-bit freestanding target; proves Bowfin's freestanding layer is not ARM-specific. | `riscv32` GCC + LLVM, `qemu-system-riscv32` / Renode, commodity RV32 MCUs |
| **7** | `SPARC V8 / LEON` | **Aerospace heritage.** Big-endian, strict-alignment, radiation-hardened spaceflight lineage (LEON3/LEON4, bare-metal or RTEMS). C/GCC (`sparc-gaisler-elf-gcc` / `sparc-rtems-gcc`) is expected to lead where upstream 32-bit SPARC LLVM is thin. | `qemu-system-sparc -M leon3_generic`, RTEMS SIS (`sparc-rtems-sis`), optional GRLIB FPGA soft-core |
| **8** | `RV64 / HPSC` | **Next-generation spaceflight.** 64-bit RISC-V freestanding / RTEMS profile (`riscv64gc` baseline) aligned to NASA/Microchip High-Performance Spaceflight Computing (PIC64-HPSC / SiFive X280 ISA baseline). | `qemu-system-riscv64` (`-machine virt`), optional open RV64 FPGA/SBC; physical PIC64-HPSC BSP and flight qualification remain partner-hardware-dependent |

## Deferred / experimental targets

Targets below are intentionally excluded from the core progression above so they do not gate or dilute `#1` through `#8`:

- **`MSP430`:** Retained as an optional future 16-bit ultra-low-power stress-test candidate. Deferred from the core gate ahead of `SPARC V8 / LEON` and `RV64 / HPSC` due to upstream LLVM MSP430 maturity limits (wide integer lowering, 20-bit MSP430X addressing) and the permanent compiler complexity of 16-bit pointer widths.

## Required precursor decisions before freestanding and aerospace targets

Before claiming any freestanding (`#3`, `#6`) or aerospace (`#7`, `#8`) target, Bowfin requires explicit, reviewed decisions for:

- canonical target descriptor schema (word size, pointer width, endianness, alignment, ABI, ISA extensions);
- freestanding vs. hosted execution profiles and static/bounded allocation rules;
- startup, reset, linker scripts, fixed memory maps, and terminal-stop behavior;
- volatile memory, MMIO, device-register access, and interrupt boundaries;
- cross-compilation, reproducible builds, and target-qualified artifact checks.

## Verification honesty boundaries

- **Simulator and FPGA proof is not flight certification.** Passing open CI on `qemu-system-sparc`, RTEMS SIS, `qemu-system-riscv64`, or a commercial FPGA verifies compiler and runtime behavior on that execution model; it never implies physical rad-hard silicon validation or DO-178C / NPR 7150.2 / ARINC 653 certification.
- **Bounded execution is not automatic hard real-time.** Configured fuel and work bounds do not by themselves establish worst-case execution time (WCET) on specific hardware pipelines, caches, or interrupt schedules.
- **Apple Clang on Darwin is not a non-LLVM backend proof.** On `#5 aarch64-apple-darwin`, compiling emitted Restricted C17 with Apple Command Line Tools (`cc`) verifies MIR-to-C17 lowering, Darwin ABI, Mach-O linking, and ad-hoc `codesign`; ARM64 non-LLVM backend independence is proven on `#4 aarch64-unknown-linux-gnu` using authentic GNU `gcc` (though Mac users may still compile emitted C17 with Homebrew GNU `gcc` on their own).

## Revision history

- **2026-12-15:** Initial canonical publication of the 7-target progression (`#1`–`#7` plus deferred `MSP430`), retiring Issue #77 as the active roadmap record.
- **2026-12-19:** Added `#5 aarch64-apple-darwin` (Apple Silicon macOS) per Issue #172, expanding the canonical progression to 8 targets (`#1`–`#8` plus deferred `MSP430`) and documenting the Darwin C17 parity boundary.
- **2026-12-27:** Recorded Stage N2B-2 native parity completion for `#2 x86_64-pc-windows-gnu` (Issue #255): Direct LLVM and Restricted C17 PE-COFF standalone executables (`.exe`) and Win32 in-process shared-library sessions (`.dll`), 25/25 Stage N2 controls green on `windows-2022` CI, and real-hardware Windows 11 `examples/sentinel.bow` interpreter-vs-native parity verified on 2026-12-27.
