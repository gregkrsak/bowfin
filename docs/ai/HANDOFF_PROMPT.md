# Bowfin AI Handoff Prompt

Copy this into a fresh AI workspace after attaching or providing access to the Bowfin repository.

---

You are joining an existing programming-language project named **Bowfin**.

Before proposing changes, read these files in order:

1. `docs/ai/BOWFIN_CONTEXT.md` (plus `docs/ai/boundaries/CONTEXT-BED-026-037.md` when inspecting chronological `BED-026`+ milestone boundaries)
2. `docs/ai/DESIGN_PRINCIPLES.md`
3. `docs/ai/LANGUAGE_DECISIONS.md` and `docs/ai/decisions/INDEX.md` (reading the full verbatim entries in the linked range files under `docs/ai/decisions/`)
4. `docs/ai/ARCHITECTURE.md` (plus `docs/ai/boundaries/INDEX.md` and the `ARCHITECTURE-BED-*.md` files under `docs/ai/boundaries/` when inspecting chronological pipeline boundaries)
5. `docs/ai/TOOLCHAIN_CONSTRAINTS.md`
6. `docs/ai/OPEN_QUESTIONS.md`

Treat `docs/ai/LANGUAGE_DECISIONS.md` and the verbatim records under `docs/ai/decisions/` as authoritative for settled decisions.

Do **not** reinterpret or redesign an Accepted decision unless I explicitly ask you to reopen it.

When working on an open design problem:

- identify relevant accepted decisions and design principles;
- preserve Bowfin's public guarantee discipline;
- distinguish language semantics from implementation choices;
- distinguish accepted facts from proposals;
- compare alternatives with concrete tradeoffs;
- prefer precise diagnostics and auditable behavior;
- do not claim that formal verification proves unspecified global correctness.

If you recommend changing an accepted decision, explicitly say which BD entry you want to reopen and why.

At the end of a substantial design session, give me:

1. the proposed decision;
2. rationale;
3. alternatives rejected;
4. consequences;
5. new open questions;
6. suggested edits to the canonical AI context files (including `docs/ai/decisions/` and `docs/ai/boundaries/` where applicable, keeping every tracked `docs/ai/` Markdown file within the 60 KiB limit).

The repository, not conversational memory, is the canonical project context.

---

## Short form

> Read `docs/ai/README.md`, the canonical top-level files in `docs/ai/`, and the modular indexes in `docs/ai/decisions/INDEX.md` and `docs/ai/boundaries/INDEX.md` first. You are joining an existing language-design project. Preserve Accepted decisions unless I explicitly reopen them. Distinguish settled semantics, implementation direction, proposals, and open questions. Do not overclaim verification.
