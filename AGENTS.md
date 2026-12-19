# Bowfin Agent Instructions

Before making language-design, compiler-architecture, verification, or major tooling changes, read these files in order:

1. `docs/ai/BOWFIN_CONTEXT.md` (chronological `BED-026`+ milestone appendices live in `docs/ai/boundaries/CONTEXT-BED-026-037.md`)
2. `docs/ai/DESIGN_PRINCIPLES.md`
3. `docs/ai/LANGUAGE_DECISIONS.md` and `docs/ai/decisions/INDEX.md` (full verbatim `BD-*` and `BED-*` decision records live in range files under `docs/ai/decisions/`)
4. `docs/ai/ARCHITECTURE.md` (chronological `BED-018`+ boundary appendices live under `docs/ai/boundaries/`, indexed by `docs/ai/boundaries/INDEX.md`)
5. `docs/ai/TOOLCHAIN_CONSTRAINTS.md`
6. `docs/ai/OPEN_QUESTIONS.md`

`docs/ai/TOOLCHAIN_CONSTRAINTS.md` is authoritative for active host-toolchain
engineering restrictions and their mandatory gates.

`docs/ai/LANGUAGE_DECISIONS.md` and the verbatim range files under
`docs/ai/decisions/` are authoritative for settled decisions.

## Planning context

Before drafting or revising public comparisons with other languages, read
`docs/planning/language-comparisons.md`. It is noncanonical planning guidance: it
does not override accepted decisions, implementation evidence, or current maturity
claims.

## Rules for agents

- Do **not** reinterpret an **Accepted** decision unless the user explicitly asks to reopen it.
- Distinguish **Accepted**, **Direction Accepted**, **Provisional**, **Proposed**, and **Open**.
- Do not silently turn illustrative syntax into a language guarantee.
- Do not overclaim formal verification. Bowfin proves stated properties under stated assumptions.
- When proposing a change, identify the affected BD/DP/OQ entries.
- Prefer coherent semantics, explicit trust boundaries, precise diagnostics, and auditable behavior.
- After an accepted design change, update the canonical files in `docs/ai/` (recording new or amended decisions under `docs/ai/decisions/` and `docs/ai/decisions/INDEX.md`, placing chronological `BED-*` boundary appendices under `docs/ai/boundaries/`, and keeping every tracked `docs/ai/` Markdown file within the 60 KiB CI guardrail).

The repository—not conversational memory—is Bowfin's canonical project context.

## Repository and branch boundary

Until Greg explicitly changes the project direction, compiler implementation,
verification, documentation, and tooling changes start from and target the
compiler repository's `staging` branch. The governance repository's `prod`
branch controls live agent governance; it does not select the compiler base or
pull-request target. Verify the compiler base and intended target before editing
instead of inferring them from another repository.

## Commit messages

Use Conventional-Commit-style lowercase type prefixes:

```text
<type>: <concise imperative summary>
```

Use `feat`, `fix`, `docs`, `refactor`, `test`, `chore`, `build`, `ci`, or `perf`
according to the commit's dominant purpose. Prefer an existing appropriate prefix
rather than inventing one. Do not use bare unprefixed messages or split one coherent
implementation artificially just to use multiple prefixes. This convention applies
to future agent work unless project leads change it.

For example:

```text
feat: add value-producing conditional initializers (BED-010)
fix: preserve ownership across conditional value joins
```
