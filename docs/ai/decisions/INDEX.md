# Bowfin Language Decisions — Modular Index

This index summarizes all 49 canonical Bowfin language and engineering decision records stored verbatim under `docs/ai/decisions/`. See [`../LANGUAGE_DECISIONS.md`](../LANGUAGE_DECISIONS.md) for status definitions and entrypoint rules.

## Range files

- [`BD-001-015.md`](BD-001-015.md) — `BD-001` through `BD-015` (project identity, assurance model, ownership/types/contracts/effects foundations, canonical explicit keyword spelling, and arithmetic direction).
- [`BD-016-030.md`](BD-016-030.md) — `BD-016` through `BD-030` (realtime profiles, guarantee discipline, typed expressions, moves, borrows, acyclic conditionals, reassignment, and `while` loop ownership/borrowing).
- [`BD-031-040.md`](BD-031-040.md) — `BD-031` through `BD-040` (structured `continue`/`break`/early `return`, `NoValue` functions, multiple-field records, contextual range literals, and direct/referenced `Copy`-field operations).
- [`BD-041-045.md`](BD-041-045.md) — `BD-041` through `BD-045` (bounded MIR execution, deterministic resource cleanup, owned `Move` replacement, expression temporaries, and memory-signaling resistance / `dangerous` capabilities).
- [`BED-031-035.md`](BED-031-035.md) — `Frozen BED-031`, `Frozen BED-032`, `Frozen BED-033`, and `Accepted BED-035` (`Result`, `or return`, `sensor-demo` trusted resource slice, and Stage I execution equivalence).

## Decision summary table

| ID | Title | Status | One-line summary | Range file |
| --- | --- | --- | --- | --- |
| `BD-001` | Public project name | Accepted | Adopts Bowfin (`.bow`, `bowfin` CLI) while retaining `.klx` and `klyxr` compatibility. | [`BD-001-015.md`](BD-001-015.md) |
| `BD-002` | Public positioning | Accepted | Establishes public tagline, canonical summary, and core four-part ownership/verification philosophy. | [`BD-001-015.md`](BD-001-015.md) |
| `BD-003` | Assurance levels | Accepted | Defines `safe`, `checked`, and `verified` assurance levels within one unified language. | [`BD-001-015.md`](BD-001-015.md) |
| `BD-004` | Ownership and borrowing | Direction Accepted | Selects move-by-default ownership, shared/mutable borrowing, deterministic destruction, and no GC. | [`BD-001-015.md`](BD-001-015.md) |
| `BD-005` | Domain and range types | Accepted | Supports distinct constrained range types (`type Percent = range 0..100;`) and unit/dimension direction. | [`BD-001-015.md`](BD-001-015.md) |
| `BD-006` | Contracts and invariants | Accepted | Supports first-class `requires`, `ensures`, invariants, `old(...)`, and runtime/proof lowering by mode. | [`BD-001-015.md`](BD-001-015.md) |
| `BD-007` | Sum types and recoverable errors | Direction Accepted | Adopts algebraic enums, exhaustive `match`, `Option<T>`, `Result<T, E>`, and explicit propagation. | [`BD-001-015.md`](BD-001-015.md) |
| `BD-008` | Explicit effects | Direction Accepted | Makes transitive effects compiler-visible; BED-030 freezes the first eight explicit ordinary effect identities. | [`BD-001-015.md`](BD-001-015.md) |
| `BD-009` | Trust domains | Accepted | Distinguishes `safe`, auditable `trusted` assumptions, and lexically explicit `unsafe` bypasses. | [`BD-001-015.md`](BD-001-015.md) |
| `BD-010` | Auditability | Direction Accepted | Plans `bowfin audit` reporting over trusted assumptions, unsafe regions, effects, and provenance. | [`BD-001-015.md`](BD-001-015.md) |
| `BD-011` | Unified toolchain | Accepted | Establishes the canonical `bowfin` subcommand family (`build`, `run`, `test`, `verify`, `audit`, etc.). | [`BD-001-015.md`](BD-001-015.md) |
| `BD-012` | Compiler semantic pipeline | Direction Accepted | Orders lexing, parsing, resolution, typed HIR, ownership/effects, and MIR ahead of VIR/codegen. | [`BD-001-015.md`](BD-001-015.md) |
| `BD-013` | Verification is modular | Direction Accepted | Verifies callers against callee contracts and uses loop invariants/variants rather than whole-program inlining. | [`BD-001-015.md`](BD-001-015.md) |
| `BD-014` | Canonical explicit keyword spelling and compact Rust-style aliases | Accepted (Amended) | Makes explicit keywords canonical across public docs/examples while retaining equal-semantics Rust-style aliases. | [`BD-001-015.md`](BD-001-015.md) |
| `BD-015` | Deterministic arithmetic semantics | Direction Accepted | Prevents optimization-dependent overflow semantics and outlines checked, wrapping, fallible, and saturating operators. | [`BD-001-015.md`](BD-001-015.md) |
| `BD-016` | Realtime profiles | Direction Accepted | Allows structural profiles rejecting heap allocation, unbounded blocking, and forbidden recursion. | [`BD-016-030.md`](BD-016-030.md) |
| `BD-017` | Public guarantee discipline | Accepted | Restricts verification claims strictly to stated properties proven under stated assumptions. | [`BD-016-030.md`](BD-016-030.md) |
| `BD-018` | Typed expression semantics | Direction Accepted | Type-checks expressions into typed HIR with `Bool` and nominally distinct constrained range types. | [`BD-016-030.md`](BD-016-030.md) |
| `BD-019` | Explicit value returns in block-bodied functions | Accepted | Requires explicit `return expression;` in value-returning block functions with no implicit tail return. | [`BD-016-030.md`](BD-016-030.md) |
| `BD-020` | Core owned-value move semantics | Accepted | Classifies `bool` and named ranges as `Copy` and records as move-by-default non-`Copy` values. | [`BD-016-030.md`](BD-016-030.md) |
| `BD-021` | Core borrowing semantics | Accepted | Defines explicit `&T` (`Copy`) and `&mutable T` (move-only) whole-value loans with last-use liveness. | [`BD-016-030.md`](BD-016-030.md) |
| `BD-022` | Core dereference and Copy-safe mutation | Accepted | Permits explicit `*reference` `Copy` reads and `*reference = expression;` `Copy` writes via `&mutable T`. | [`BD-016-030.md`](BD-016-030.md) |
| `BD-023` | Statement conditionals and MIR control-flow foundation | Accepted | Introduces `Bool`-conditioned statement `if`/`else`, all-path `Move` joins, and acyclic MIR basic blocks. | [`BD-016-030.md`](BD-016-030.md) |
| `BD-024` | Path-sensitive acyclic loan liveness | Accepted | Tracks continuation-aware loan expiry per control-flow branch with conservative post-join merging. | [`BD-016-030.md`](BD-016-030.md) |
| `BD-025` | Value-producing conditional initialization | Accepted | Permits `let x = if cond { a } else { b };` one-time owned local initialization with exact branch types. | [`BD-016-030.md`](BD-016-030.md) |
| `BD-026` | Copy-safe direct local reassignment | Accepted | Permits `local = expression;` on `let mutable` owned `Bool` and named-range locals with RHS-first loan expiry. | [`BD-016-030.md`](BD-016-030.md) |
| `BD-027` | Ordinary while loops with loop-stable ownership | Accepted | Introduces pre-test statement `while` loops with cyclic MIR lowering and header/backedge ownership stability. | [`BD-016-030.md`](BD-016-030.md) |
| `BD-028` | Iteration-Local Move Ownership | Accepted | Allows non-`Copy` record ownership created and discharged within one `while` iteration while protecting outer owners. | [`BD-016-030.md`](BD-016-030.md) |
| `BD-029` | Iteration-Local Borrowing in While Loops | Accepted | Allows whole-value borrows created and fully discharged within a single `while` loop body iteration. | [`BD-016-030.md`](BD-016-030.md) |
| `BD-030` | Stable Loop-Carried Reference Access | Accepted | Permits repeated use of pre-existing loop-header references via scoped recurrent loan obligations. | [`BD-016-030.md`](BD-016-030.md) |
| `BD-031` | Structured continue in while loops | Accepted | Adds unlabeled `continue;` validated as an explicit backedge preserving carried state and recurrent obligations. | [`BD-031-040.md`](BD-031-040.md) |
| `BD-032` | Structured `break` in `while` Loops | Accepted | Adds unlabeled `break;` normalized transactionally against the loop's canonical condition-false exit state. | [`BD-031-040.md`](BD-031-040.md) |
| `BD-033` | Structured Early Return in Ordinary Functions | Accepted | Allows `return expression;` on any statement path with structural completeness and operand-only finite liveness. | [`BD-031-040.md`](BD-031-040.md) |
| `BD-034` | No-Value Ordinary Functions and Call Statements | Accepted | Distinguishes `NoValue` ordinary functions (omitted `-> Type`), standalone call statements, and bare `return;`. | [`BD-031-040.md`](BD-031-040.md) |
| `BD-035` | Ordinary Record Construction and Copy-Field Reads | Accepted | Admits `Record { field: init }` owned construction and non-consuming `owner.field` `Copy` reads. | [`BD-031-040.md`](BD-031-040.md) |
| `BD-036` | Multiple-field records and complete named construction | Accepted | Extends ordinary records to one or more unique named-range fields with left-to-right transactional construction. | [`BD-031-040.md`](BD-031-040.md) |
| `BD-037` | Contextual named-range literal formation at canonical value boundaries | Accepted | Forms direct signed integer literals into exact expected named-range types at established value boundaries. | [`BD-031-040.md`](BD-031-040.md) |
| `BD-038` | Direct Copy-field assignment on mutable owned record locals | Accepted | Permits `local.field = expression;` on mutable owned record locals with RHS-first evaluation and rollback. | [`BD-031-040.md`](BD-031-040.md) |
| `BD-039` | Direct Copy-field reads through named record references | Accepted | Permits `ref_handle.field` `Copy` range reads through `&Record` and `&mutable Record` handles. | [`BD-031-040.md`](BD-031-040.md) |
| `BD-040` | Direct Copy-field assignment through named exclusive record references | Accepted | Permits `mut_ref.field = expression;` `Copy` writes while holding and revalidating the exclusive whole-record loan. | [`BD-031-040.md`](BD-031-040.md) |
| `BD-041` | Deterministic bounded ordinary MIR execution | Accepted | Defines bounded `bowfin run` execution over opaque approved ordinary MIR artifacts with explicit preparation/fuel limits. | [`BD-041-045.md`](BD-041-045.md) |
| `BD-042` | Deterministic scope cleanup for owned resources | Accepted | Establishes RAII-like reverse-order lexical cleanup on structured exits for canonically resource-bearing owned values. | [`BD-041-045.md`](BD-041-045.md) |
| `BD-043` | Deterministic replacement of owned Move locals | Accepted | Permits whole-owner assignment to mutable owned record locals, protecting the new value before cleaning the displaced owner. | [`BD-041-045.md`](BD-041-045.md) |
| `BD-044` | Deterministic resource-bearing expression temporaries | Accepted | Assigns explicit bounded region/activation custody and reverse retirement order to resource-bearing temporaries. | [`BD-041-045.md`](BD-041-045.md) |
| `BD-045` | Default memory-signaling resistance and named dangerous capabilities | Direction Accepted | Makes native output memory-signaling resistant by default, requiring two-key `effects` + `dangerous(...)` relaxation. | [`BD-041-045.md`](BD-041-045.md) |
| `BED-031` | Typed recoverable failure and explicit handling | Frozen (Draft 4) | Specifies built-in `Move` `Result<success: S, failure: F>`, `Ok`/`Error` (`Err`), exhaustive statement `match`, and outcome obligations. | [`BED-031-035.md`](BED-031-035.md) |
| `BED-032` | Explicit local Result propagation | Frozen (Draft 2) | Specifies `let value = E or return;` local propagation matching exact outer failure type `F` with protected error rewrapping. | [`BED-031-035.md`](BED-031-035.md) |
| `BED-033` | First selected trusted effectful Resource slice | Frozen (Draft 2) | Specifies the opt-in `--profile sensor-demo` `Sensor` resource catalog, persistent session receipts, and static authority audit. | [`BED-031-035.md`](BED-031-035.md) |
| `BED-035` | Approved-MIR execution equivalence, Stage I | Accepted (Stage I) | Establishes the opaque approved-MIR execution contract, read-only conformance observation/comparison, and private addressed replay. | [`BED-031-035.md`](BED-031-035.md) |
