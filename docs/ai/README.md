# Bowfin AI Handoff Package

This directory is the **canonical AI-facing project context** for Bowfin.

Its purpose is to let a fresh model, workspace, or human contributor become productive without relying on hidden conversational history.

## Modular reading index

Read the canonical files directly (the legacy tracked single-file monolith `BOWFIN_AI_CONTEXT_BUNDLE.md` is retired, and every tracked Markdown file under `docs/ai/` is capped at 60 KiB / `61,440` bytes in CI):

1. `BOWFIN_CONTEXT.md` — project identity, assurance model, current status, and collaboration rules (with chronological `BED-026`–`BED-037` appendices in `boundaries/CONTEXT-BED-026-037.md`).
2. `DESIGN_PRINCIPLES.md` — numbered design principles (`DP-001`+).
3. `LANGUAGE_DECISIONS.md` and `decisions/INDEX.md` — authoritative settled decisions (`BD-001`–`BD-045` and `BED-031`/`032`/`033`/`035` stored verbatim across range files in `decisions/`).
4. `ARCHITECTURE.md` and `boundaries/INDEX.md` — compiler pipeline, IRs, verification, runtime direction, and chronological `BED-018`–`BED-035` architecture boundary appendices in `boundaries/`.
5. `TOOLCHAIN_CONSTRAINTS.md` — active host-toolchain restrictions and mandatory gates (`TC-*`).
6. `OPEN_QUESTIONS.md` — unresolved design questions (`OQ-001`+).

If you ever need a temporary local single-file export for an offline tool, you can still build one locally with `python3 scripts/build-ai-context.py` (gitignored).

## Working rule

**Do not reinterpret accepted decisions unless explicitly asked to reopen them.**

When proposing a change:

1. identify the decision or principle it affects;
2. explain why the existing choice is insufficient;
3. present alternatives and tradeoffs;
4. mark the proposal as *proposed* until accepted;
5. update the appropriate range file under `decisions/` and `decisions/INDEX.md` (keeping `LANGUAGE_DECISIONS.md` as the compact entrypoint) only after acceptance.

The repository, not conversational memory, is the canonical project context.
