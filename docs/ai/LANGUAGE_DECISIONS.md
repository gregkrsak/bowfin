# Bowfin Language Decisions

Statuses:

- **Accepted** — settled unless explicitly reopened.
- **Direction Accepted** — architectural direction is settled; details may evolve.
- **Provisional** — useful current choice, not fully locked.
- **Superseded** — historical only.

## Modular decision records

This file is the stable top-level entrypoint for Bowfin's authoritative language and engineering decisions. To keep individual `docs/ai/` Markdown files compact and within the 60 KiB (`61,440` bytes) CI limit, the complete verbatim decision entries live under [`decisions/`](decisions/INDEX.md):

- [`decisions/INDEX.md`](decisions/INDEX.md) — compact 49-entry summary table (ID, title, status, one-line summary, and range-file link).
- [`decisions/BD-001-015.md`](decisions/BD-001-015.md) — `BD-001` through `BD-015` (15 entries: project identity, positioning, assurance levels, core language pillars, toolchain, pipeline, keyword spelling, and arithmetic).
- [`decisions/BD-016-030.md`](decisions/BD-016-030.md) — `BD-016` through `BD-030` (15 entries: realtime profiles, guarantee discipline, typed expressions, returns, moves, borrows, conditionals, reassignment, and `while` loops).
- [`decisions/BD-031-040.md`](decisions/BD-031-040.md) — `BD-031` through `BD-040` (10 entries: `continue`, `break`, early `return`, `NoValue` calls, records, contextual range literals, and direct/referenced field access and mutation).
- [`decisions/BD-041-045.md`](decisions/BD-041-045.md) — `BD-041` through `BD-045` (5 entries: bounded MIR execution, deterministic scope cleanup, owned `Move` replacement, resource temporaries, and default memory-signaling resistance).
- [`decisions/BED-031-035.md`](decisions/BED-031-035.md) — `Frozen BED-031`, `Frozen BED-032`, `Frozen BED-033`, and `Accepted BED-035` (4 entries: `Result`, local `or return` propagation, trusted `Sensor` resource slice, and Stage I execution equivalence).

## Maintenance rules

1. Do **not** reinterpret an **Accepted** decision unless explicitly asked to reopen it.
2. Consult [`decisions/INDEX.md`](decisions/INDEX.md) to locate relevant decisions quickly, then read the full verbatim entry in its range file before proposing or implementing changes.
3. Record newly accepted decisions in the appropriate range file under `docs/ai/decisions/` (starting a new balanced range file before any file approaches 45 KiB) and add a corresponding row to [`decisions/INDEX.md`](decisions/INDEX.md) using [`DECISION_TEMPLATE.md`](DECISION_TEMPLATE.md).
