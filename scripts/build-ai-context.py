#!/usr/bin/env python3
"""Generate the gitignored local single-file Bowfin AI context bundle from docs/ai/."""
from __future__ import annotations

from pathlib import Path

BUNDLE_FILENAME = "BOWFIN_AI_CONTEXT_BUNDLE.md"
NON_BUNDLED_META_FILES = frozenset(
    {
        BUNDLE_FILENAME,
        "DECISION_TEMPLATE.md",
        "HANDOFF_PROMPT.md",
        "README.md",
    }
)


def collect_canonical_order(ai_dir: Path) -> list[str]:
    """Return canonical docs/ai/ relative POSIX paths in deterministic reading order."""
    decisions_dir = ai_dir / "decisions"
    boundaries_dir = ai_dir / "boundaries"
    if not decisions_dir.is_dir():
        raise SystemExit(f"Missing canonical decisions directory: {decisions_dir}")
    if not boundaries_dir.is_dir():
        raise SystemExit(f"Missing canonical boundaries directory: {boundaries_dir}")

    decision_files = sorted(
        p.name
        for p in decisions_dir.iterdir()
        if p.is_file() and p.suffix.lower() == ".md" and p.name != "INDEX.md"
    )
    if not decision_files:
        raise SystemExit(f"No decision range files found in: {decisions_dir}")
    bd_ranges = [f"decisions/{name}" for name in decision_files if name.startswith("BD-")]
    bed_ranges = [f"decisions/{name}" for name in decision_files if name.startswith("BED-")]
    other_decisions = [
        f"decisions/{name}"
        for name in decision_files
        if not name.startswith(("BD-", "BED-"))
    ]

    boundary_files = sorted(
        p.name
        for p in boundaries_dir.iterdir()
        if p.is_file() and p.suffix.lower() == ".md" and p.name != "INDEX.md"
    )
    if not boundary_files:
        raise SystemExit(f"No boundary files found in: {boundaries_dir}")
    context_boundaries = [
        f"boundaries/{name}" for name in boundary_files if name.startswith("CONTEXT-")
    ]
    arch_boundaries = [
        f"boundaries/{name}" for name in boundary_files if name.startswith("ARCHITECTURE-")
    ]
    other_boundaries = [
        f"boundaries/{name}"
        for name in boundary_files
        if not name.startswith(("CONTEXT-", "ARCHITECTURE-"))
    ]

    order = [
        "BOWFIN_CONTEXT.md",
        *context_boundaries,
        "DESIGN_PRINCIPLES.md",
        "LANGUAGE_DECISIONS.md",
        "decisions/INDEX.md",
        *bd_ranges,
        *bed_ranges,
        *other_decisions,
        "ARCHITECTURE.md",
        "boundaries/INDEX.md",
        *arch_boundaries,
        *other_boundaries,
        "TOOLCHAIN_CONSTRAINTS.md",
        "OPEN_QUESTIONS.md",
    ]

    for rel in order:
        target = ai_dir / rel
        if not target.is_file():
            raise SystemExit(f"Missing canonical context file: {target}")

    discovered = {
        p.relative_to(ai_dir).as_posix()
        for p in ai_dir.rglob("*")
        if p.is_file() and p.suffix.lower() == ".md"
    }
    uncovered = sorted(discovered - set(order) - NON_BUNDLED_META_FILES)
    if uncovered:
        raise SystemExit(
            "Uncategorized docs/ai/ Markdown file(s) missing from bundle order: "
            + ", ".join(uncovered)
        )

    return order


def build_bundle(ai_dir: Path) -> Path:
    """Assemble and write BOWFIN_AI_CONTEXT_BUNDLE.md inside `ai_dir`."""
    order = collect_canonical_order(ai_dir)
    header = """# Bowfin AI Context Bundle

> Generated from the canonical files in `docs/ai/`.
>
> A fresh contributor or AI model should read this entire file before making major Bowfin design proposals.
>
> **Do not reinterpret Accepted decisions unless explicitly asked.**

"""
    parts = [header]
    for name in order:
        p = ai_dir / name
        parts.append(f"\n---\n\n<!-- BEGIN {name} -->\n\n")
        parts.append(p.read_text(encoding="utf-8"))
        parts.append(f"\n<!-- END {name} -->\n")

    out = ai_dir / BUNDLE_FILENAME
    out.write_text("".join(parts), encoding="utf-8")
    return out


def main() -> int:
    root = Path(__file__).resolve().parents[1]
    ai_dir = root / "docs" / "ai"
    out = build_bundle(ai_dir)
    print(f"Wrote {out}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
