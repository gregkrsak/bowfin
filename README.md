<p align="center">
  <picture>
    <source media="(max-width: 767px)" srcset="./assets/readme-banner-mobile.png">
    <img src="./assets/readme-banner.png" alt="Bowfin fish logo and wordmark: Systems programming you can reason about" width="100%">
  </picture>
</p>

<p align="center">
  <a href="https://github.com/gregkrsak/bowfin/actions/workflows/build.yml"><img alt="Build" src="https://github.com/gregkrsak/bowfin/actions/workflows/build.yml/badge.svg"></a>
  <a href="https://github.com/gregkrsak/bowfin/actions/workflows/tests.yml"><img alt="Tests" src="https://github.com/gregkrsak/bowfin/actions/workflows/tests.yml/badge.svg"></a>
  <a href="https://github.com/gregkrsak/bowfin/actions/workflows/verify.yml"><img alt="Verify" src="https://github.com/gregkrsak/bowfin/actions/workflows/verify.yml/badge.svg"></a>
  <a href="https://github.com/gregkrsak/bowfin/actions/workflows/docs.yml"><img alt="Docs" src="https://github.com/gregkrsak/bowfin/actions/workflows/docs.yml/badge.svg"></a>
</p>

<p align="center">
  <strong>Ownership · Contracts · Effects · Verification</strong>
</p>

<p align="center">
  <strong>Website:</strong>
  <a href="https://bowfin-lang.com/">Home</a> ·
  <a href="https://bowfin-lang.com/#start">Get Started</a>
  <br>
  <strong>GitHub:</strong>
  <a href="#a-quick-taste">Quick Taste</a> ·
  <a href="#try-bowfin-today">Try It Today</a> ·
  <a href="#one-language-with-escalating-assurance">Core Model</a> ·
  <a href="#how-bowfin-compares-to-rust-ada-zig-blood-dafny-c-and-c">Comparisons</a> ·
  <a href="#what-works-today-vs-whats-next">Status</a> ·
  <a href="#contributing">Contributing</a> ·
  <a href="#license">License</a>
</p>

---

# Bowfin

> **Memory safety is the beginning of the argument, not the end.**

**Bowfin** is a systems programming language in development that combines **ownership-based memory safety**, **first-class contracts**, **explicit effects**, **domain-aware types**, and **incremental formal verification**, backed today by a verified frontend, a bounded MIR interpreter, and an experimental dual-backend native compiler for 64-bit Linux and 64-bit Windows.

---

## A quick taste

Systems bugs rarely stop at invalid pointers. Real software has domain bounds, invariants, and operational rules that usually live in comments or review checklists. Bowfin puts them directly in the language, starting with [examples/battery.bow](examples/battery.bow):

<!-- canonical-battery-example:begin -->
```bowfin
// This example models a battery whose charge is a percentage from 0 through 100.
// A consumption request must not exceed the stored charge, and the verifier
// proves the exact amount remaining under that precondition.

// Charge values use a percentage domain from 0 through 100.
type Percent = range 0..100;

// A battery records its remaining charge in that bounded domain.
record Battery {
    charge: Percent
}

// Reduce the recorded charge by an amount already available.
verified function consume(battery: &mutable Battery, amount: Percent)
    requires amount <= battery.charge
    ensures battery.charge == old(battery.charge) - amount
{
    battery.charge -= amount;
}
```
<!-- canonical-battery-example:end -->

### Constrain the domain, state the contract

`type Percent = range 0..100;` encodes the valid domain directly in the type. Now consider a call that is completely memory-safe, yet still violates the application contract:

```bowfin
// Start with 80% charge and attempt to consume 90%.
// Memory-safe, but violates the precondition amount <= battery.charge.
let mutable battery = Battery { charge: 80 };
consume(&mutable battery, 90);
```

The verifier rejects the call before runtime and explains exactly which assumption failed:

```text
error: precondition cannot be established

required:
    amount <= battery.charge

known:
    amount == 90
    battery.charge == 80

90 <= 80 is false
```

> **Memory-safe does not automatically mean application-correct.**

<p align="center">
  <picture>
    <source media="(max-width: 767px)" srcset="./assets/diagrams/knowledge-boundaries-mobile.svg">
    <img src="./assets/diagrams/knowledge-boundaries.svg" alt="Bowfin makes the boundaries between known, proved, trusted and unsafe visible" width="100%">
  </picture>
</p>

The goal is engineering clarity: making visible what the compiler knows, what the verifier proved, what the programmer assumed, and where the guarantees stop.

---

## Try Bowfin today

**New to Bowfin?** Follow the guided macOS, Linux, and Windows install walkthrough at **[bowfin-lang.com/#start](https://bowfin-lang.com/#start)**, or see [compiler/README.md](compiler/README.md) for direct source-build instructions (a Rust toolchain is used to build the prototype binary; no Rust knowledge is needed to write Bowfin).

With the `bowfin` binary installed, you can verify contracts, compile an ordinary or `sensor-demo` program to a standalone native 64-bit Linux or Windows executable, inspect emitted LLVM IR or C17 offline, or execute ordinary MIR through the reference interpreter:

```sh
# Check preconditions and postconditions in examples/battery_ok.bow
bowfin verify examples/battery_ok.bow
```

```sh
# Build and execute a standalone native binary via pinned llc-18
bowfin build examples/ordinary_run.bow \
  --function demo --experimental-native --backend llvm -o /tmp/ordinary_demo
/tmp/ordinary_demo
```

```sh
# Emit readable Restricted C17 without native toolchain binaries installed
bowfin build examples/ordinary_run.bow \
  --function demo --experimental-native --emit-c -o /tmp/ordinary_demo.c

# Execute directly through the cross-platform bounded MIR interpreter
bowfin run examples/ordinary_run.bow --function demo
```

> [!CAUTION]
> **Honest experimental boundary (Stage N2B-2, not production-ready)**
>
> Native executable linking currently targets host-matched `x86_64-unknown-linux-gnu` (Linux ELF) and `x86_64-pc-windows-gnu` (Windows PE-COFF) at `-O0` for ordinary functions, explicit `effects` clauses, `Result` / `match` / `or return` propagation, resource-free owned Move record replacement, and retained linear `Sensor` custody under `--profile sensor-demo`, pairing Direct LLVM (pinned `llc-18`, no Clang frontend) and Restricted C17 (authentic GNU `gcc`) under 3-way differential parity against the reference interpreter.
>
> In-process custody inspection via hardened PIC `.so` (`dlopen` on Linux) and PE-COFF `.dll` (`LoadLibraryW` on Windows) sessions and the Native [Sentinel 0](docs/SENTINEL.md) fault and fuel-cut conformance matrix are live under Stage N2B-2b; external non-`sensor-demo` host profiles, mutable `&mutable Resource` borrows, resource-bearing record replacement, and payloads above the `4,096`-byte `BowfinAbiV2` ceiling fail closed at compile time with guidance to execute via `bowfin run`.

---

## One language with escalating assurance

Verification is not a second language you graduate into; it is an assurance level you apply where consequences justify the cost. Alongside contracts, operational rules such as forbidden allocation or blocking become compiler-visible effects, and [documentation is reviewed as part of the program's human-facing contract](docs/DOCUMENTATION_POLICY.md).

<p align="center">
  <picture>
    <source media="(max-width: 767px)" srcset="./assets/diagrams/assurance-ladder-mobile.svg">
    <img src="./assets/diagrams/assurance-ladder.svg" alt="Bowfin assurance ladder: safe to checked to verified" width="100%">
  </picture>
</p>

- **`safe`:** Ownership and borrowing, initialization safety, reference validity, bounded memory access, race restrictions, and deterministic destruction.
- **`checked`:** Additional domain constraints and contracts enforced dynamically where static proof is not yet needed or practical.
- **`verified`:** Declared `requires` / `ensures` properties become static proof obligations checked by the verifier.

### Effects are part of the API

When a real-time control loop forbids heap allocation, the compiler checks the full transitive call graph rather than relying on comments:

```bowfin
// Real-time control loop: may read the clock, but must never allocate or block.
#[deny_effects(heap, blocking)]
function control_loop(frame: SensorFrame) -> StateEstimate
    effects clock
{
    return estimate_state(frame);
}

// Helper calls into a buffer routine that allocates on the heap.
function estimate_state(frame: SensorFrame) -> StateEstimate
    effects clock, heap
{
    let mutable scratch = resize_buffer(frame);
    return scratch;
}
```

Compiler effect diagnostic:

```text
error: forbidden effect `heap`

control_loop
└── estimate_state
    └── resize_buffer
        ^ introduces effect `heap`
```

---

## How Bowfin compares to Rust, Ada, Zig, Blood, Dafny, C, and C++

> **Rust taught Bowfin how ownership can shape a language.**  
> **Ada/SPARK taught Bowfin that specifications and proof belong in real engineering.**

Each systems and verification language draws the boundary between compiler guarantees, runtime checks, external tools, and programmer discipline in a different place. Bowfin explores designing ownership, domain ranges, contracts, explicit effects, and incremental proof together from the beginning:

<p align="center">
  <picture>
    <source media="(max-width: 767px)" srcset="./assets/diagrams/guarantee-boundaries-mobile.svg">
    <img src="./assets/diagrams/guarantee-boundaries.svg" alt="Guarantee-boundary strip comparing C, C++, Zig, Rust, Blood, Dafny, Ada/SPARK, and Bowfin across No-GC memory safety, domain ranges, contracts, explicit effects, and static proof" width="100%">
  </picture>
</p>

- **C:** The portable embedded baseline (and Bowfin can emit Restricted C17); C23 adds bit-precise `_BitInt(N)` integers, while memory safety, contracts, and formal proof remain outside the core language (`assert()`, conventions, Frama-C/CBMC).
- **C++:** Adds RAII, templates, and language-level runtime-checked C++26 contracts for high-performance systems, without compiler-enforced aliasing safety or an integrated verifier.
- **Zig:** Optimizes for explicit C replacement with slice bounds checking, safety modes, and arbitrary bit-width integers, relying on `std.debug.assert` and allocator-passing idioms rather than static proof.
- **Rust:** Proved that ownership and borrowing scale to general systems work; domain ranges, pre/postconditions, and formal verification live in library wrappers and external tools (Kani, Verus).
- **Blood:** Pairs compile-time ownership/borrows, `linear` types, and capability-gated `std.Unsafe` (pre-alpha ownership checker) with compile-time `needs {}` service capabilities, typed `fails {}` error rows, runtime-checked `where` refinements and `requires`/`ensures` contracts, and BIR bounds/overflow abstract interpretation plus `pkg/verify` model checking, without static proof of user contracts (`anomalyco/blood` `v0.0.19`).
- **Dafny:** Makes predicate subset types, `requires`/`ensures` contracts, heap framing, and Z3 SMT proof first-class, while targeting GC-managed host runtimes rather than ownership-controlled bare-metal systems.
- **Ada/SPARK:** Set the industrial bar for first-class range types, SPARK contracts, dataflow aspects, and integrated proof (`GNATprove`); Bowfin brings that specification rigor to an ownership-native, modern systems syntax.

---

## What works today vs. what's next

Bowfin is an early-stage language project. CI workflows report regression and documentation checks; they do not establish production readiness.

| Live on `prod` today | Next on the roadmap |
|---|---|
| ✅ Executable frontend, ownership/borrowing, opt-in linear must-consume custody, and static `on error` compensation | 🔜 External non-`sensor-demo` host profiles and artifact signing/association controls |
| ✅ Contract verification (`bowfin verify`) and bounded MIR interpreter (`bowfin run`) | 🔜 Optimization passes beyond `-O0` and broader verifier integration |
| ✅ Experimental Stage N2B-2 native compiler (`BowfinAbiV2` v4, Direct LLVM 18 + Restricted C17, `sensor-demo` custody & Linux `.so` / Windows `.dll` sessions, Sentinel 0 fault/fuel-cut matrix, hardened PIE Linux & PE-COFF Windows x86-64) | 🔜 Additional native platforms in the [Native Target Roadmap](docs/TARGET_ROADMAP.md) (including embedded ARM Cortex-M4F) |
| ✅ 75 canonical explicit examples (`examples/*.bow`) and [Sentinel 0](docs/SENTINEL.md) sensor-monitoring reference app | 🔜 Standard library, package ecosystem, and self-hosting |

### Go deeper in `docs/`

[Documentation map](docs/README.md) · [Install & quickstart](compiler/README.md) · [Compiler engineering reference](compiler/REFERENCE.md) · [Documentation policy](docs/DOCUMENTATION_POLICY.md) · [Bounded execution](docs/BOUNDED_EXECUTION.md) · [Sentinel 0 reference app](docs/SENTINEL.md) · [Native target roadmap](docs/TARGET_ROADMAP.md) · [Design principles](docs/ai/DESIGN_PRINCIPLES.md) · [Language decisions](docs/ai/LANGUAGE_DECISIONS.md) · [Toolchain constraints](docs/ai/TOOLCHAIN_CONSTRAINTS.md)

---

## How we build Bowfin

Three operating principles govern what ships in Bowfin and how we present it:

1. **"Only widen the surface area when the bedrock doesn't move."**
   New syntax, targets, and features wait until the existing core is quiet, tested, and free of known bugs.
2. **"When we design the compiler, we are engineers. When we present users with a product, we are not engineers."**
   Internal proofs and compiler mechanics stay rigorous under the hood, while installs, docs, and diagnostics speak plain English without leaking plumbing.
3. **"If we haven't watched it work, we don't claim it works."**
   Every shipped capability is backed by live execution evidence, with no untested shortcuts or aspirational claims.

---

## Contributing

Bowfin is young enough that **careful thinking matters more than churn**. Favor precision over hype, clarity over cleverness, explicitness over convention, and honest tradeoffs over sweeping guarantees.

Original externally authored code, tests, documentation, examples, artwork, and specification material require an executed contributor assignment agreement before submission. Start with [CONTRIBUTING.md](CONTRIBUTING.md).

## License

Bowfin is distributed under the [`Apache-2.0 WITH LLVM-exception`](LICENSE) license, keeping Bowfin-generated object code practical to redistribute without triggering Apache 2.0 Sections 4(a), 4(b), and 4(d) for embedded runtime portions.

The software license does not grant rights to use the Bowfin name or canonical logo as the identity of a modified or independent product. See [NOTICE](NOTICE), [TRADEMARKS.md](TRADEMARKS.md), and [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

---

<p align="center">
  <strong>Systems programming you can reason about.</strong>
</p>

<p align="center">
  <code>bowfin build</code> ·
  <code>bowfin run</code> ·
  <code>bowfin verify</code> ·
  <code>bowfin audit</code>
</p>

<p align="center">
  <sub>Own what moves. Constrain what exists. Prove what matters. Make every escape hatch visible.</sub>
</p>

<!-- README-END -->
