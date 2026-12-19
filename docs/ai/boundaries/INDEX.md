# Bowfin Chronological BED Implementation Boundaries — Index

This directory holds the chronological `BED-*` milestone implementation-boundary appendices moved verbatim out of the evergreen top-level [`../ARCHITECTURE.md`](../ARCHITECTURE.md) and [`../BOWFIN_CONTEXT.md`](../BOWFIN_CONTEXT.md) documents so those overviews stay compact and under the 60 KiB (`61,440` bytes) CI limit.

For exact implemented syntax, CLI behavior, and diagnostics, also consult [`../../../compiler/REFERENCE.md`](../../../compiler/REFERENCE.md) and [`../../engineering/`](../../engineering/).

## Boundary files

- [`ARCHITECTURE-BED-018-027.md`](ARCHITECTURE-BED-018-027.md) — 9 architecture boundary sections (`BED-018` through `BED-027` / `BD-033`–`BD-042`).
- [`ARCHITECTURE-BED-028-035.md`](ARCHITECTURE-BED-028-035.md) — 8 architecture boundary sections (`BED-028` through `BED-035` / `BD-043`–`BD-044` and `BED-030`–`BED-035`, including Stage I observation-validation repairs).
- [`CONTEXT-BED-026-037.md`](CONTEXT-BED-026-037.md) — 9 project-context boundary sections (`BED-026` through `BED-037`, including the nested `BED-034` completion candidate subsection).

## Architecture boundary sections

| BED / BD | Section heading | File |
| --- | --- | --- |
| `BED-018` / `BD-033` | Structured early return ownership boundary (BED-018 / BD-033) | [`ARCHITECTURE-BED-018-027.md`](ARCHITECTURE-BED-018-027.md) |
| `BED-019` / `BD-034` | No-value result and completion boundary (BED-019 / BD-034) | [`ARCHITECTURE-BED-018-027.md`](ARCHITECTURE-BED-018-027.md) |
| `BED-020`–`021` / `BD-035`–`036` | Ordinary record expression boundary (BED-020–021 / BD-035–036) | [`ARCHITECTURE-BED-018-027.md`](ARCHITECTURE-BED-018-027.md) |
| `BED-022` / `BD-037` | Contextual literal publication boundary (BED-022 / BD-037) | [`ARCHITECTURE-BED-018-027.md`](ARCHITECTURE-BED-018-027.md) |
| `BED-023` / `BD-038` | Direct field-operation boundary (BED-023 / BD-038) | [`ARCHITECTURE-BED-018-027.md`](ARCHITECTURE-BED-018-027.md) |
| `BED-024` / `BD-039` | Referenced Copy-field access boundary (BED-024 / BD-039) | [`ARCHITECTURE-BED-018-027.md`](ARCHITECTURE-BED-018-027.md) |
| `BED-025` / `BD-040` | Exclusive referenced Copy-field assignment (BED-025 / BD-040) | [`ARCHITECTURE-BED-018-027.md`](ARCHITECTURE-BED-018-027.md) |
| `BED-026` / `BD-041` | BED-026 bounded ordinary execution (BD-041) | [`ARCHITECTURE-BED-018-027.md`](ARCHITECTURE-BED-018-027.md) |
| `BED-027` / `BD-042` | BED-027 deterministic scope cleanup (BD-042) | [`ARCHITECTURE-BED-018-027.md`](ARCHITECTURE-BED-018-027.md) |
| `BED-028` / `BD-043` | BD-043 owned replacement | [`ARCHITECTURE-BED-028-035.md`](ARCHITECTURE-BED-028-035.md) |
| `BED-029` / `BD-044` | BD-044 temporary custody and authority | [`ARCHITECTURE-BED-028-035.md`](ARCHITECTURE-BED-028-035.md) |
| `BED-030` | Frozen BED-030 explicit effects implementation | [`ARCHITECTURE-BED-028-035.md`](ARCHITECTURE-BED-028-035.md) |
| `BED-031` | Frozen BED-031 Result identities and custody | [`ARCHITECTURE-BED-028-035.md`](ARCHITECTURE-BED-028-035.md) |
| `BED-032` | BED-032 contextual local propagation | [`ARCHITECTURE-BED-028-035.md`](ARCHITECTURE-BED-028-035.md) |
| `BED-033` | BED-033 selected trusted catalog and persistent invocation custody | [`ARCHITECTURE-BED-028-035.md`](ARCHITECTURE-BED-028-035.md) |
| `BED-034` | BED-034 completion implementation candidate | [`ARCHITECTURE-BED-028-035.md`](ARCHITECTURE-BED-028-035.md) |
| `BED-035` | Accepted BED-035 Stage I implementation (+ observation-validation repairs) | [`ARCHITECTURE-BED-028-035.md`](ARCHITECTURE-BED-028-035.md) |

## Context boundary sections

| BED / BD | Section heading | File |
| --- | --- | --- |
| `BED-026` / `BD-041` | BED-026 execution addition (BD-041) | [`CONTEXT-BED-026-037.md`](CONTEXT-BED-026-037.md) |
| `BED-027` / `BD-042` | BED-027 cleanup decision (BD-042) | [`CONTEXT-BED-026-037.md`](CONTEXT-BED-026-037.md) |
| `BED-028` / `BD-043` | BD-043 owned Move replacement | [`CONTEXT-BED-026-037.md`](CONTEXT-BED-026-037.md) |
| `BED-029` / `BD-044` | BD-044 expression temporary ownership | [`CONTEXT-BED-026-037.md`](CONTEXT-BED-026-037.md) |
| `BED-031` | Frozen BED-031 implementation boundary | [`CONTEXT-BED-026-037.md`](CONTEXT-BED-026-037.md) |
| `BED-032` | Frozen BED-032 implementation boundary | [`CONTEXT-BED-026-037.md`](CONTEXT-BED-026-037.md) |
| `BED-033` (`+ BED-034`) | Frozen BED-033 implementation boundary (+ BED-034 completion candidate) | [`CONTEXT-BED-026-037.md`](CONTEXT-BED-026-037.md) |
| `BED-035` | Accepted BED-035 Stage I implementation | [`CONTEXT-BED-026-037.md`](CONTEXT-BED-026-037.md) |
| `BED-037` | BED-037 — Commentless-source documentation lint implementation candidate | [`CONTEXT-BED-026-037.md`](CONTEXT-BED-026-037.md) |
