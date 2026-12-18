# Bowfin AI Handoff Package

This directory is the **canonical AI-facing project context** for Bowfin.

Its purpose is to let a fresh model, workspace, or human contributor become productive without relying on hidden conversational history.

## Modular reading index

Read the canonical files directly (the legacy tracked single-file monolith `BOWFIN_AI_CONTEXT_BUNDLE.md` is retired):

1. `BOWFIN_CONTEXT.md` — project identity, assurance model, current status, and collaboration rules.
2. `DESIGN_PRINCIPLES.md` — numbered design principles (`DP-001`+).
3. `LANGUAGE_DECISIONS.md` — authoritative settled decisions (`BD-001`+).
4. `ARCHITECTURE.md` — compiler pipeline, IRs, verification, and runtime direction.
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
5. update `LANGUAGE_DECISIONS.md` only after acceptance.

The repository, not conversational memory, is the canonical project context.
