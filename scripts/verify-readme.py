#!/usr/bin/env python3
"""Validate root README assets/policy, canonical battery example parity, and docs/ai/ 60 KiB size cap."""
from __future__ import annotations

import argparse
from html.parser import HTMLParser
import os
from pathlib import Path
import re
import sys

MAX_AI_DOC_BYTES = 60 * 1024  # 61,440 bytes (60 KiB)
EXCLUDED_AI_BUNDLE_RELPATH = Path("BOWFIN_AI_CONTEXT_BUNDLE.md")


def srcset_urls(value):
    """Extract URL tokens, keeping commas inside URLs and skipping descriptors."""
    whitespace = " \t\n\f\r"
    position = 0
    while position < len(value):
        while position < len(value) and value[position] in whitespace + ",":
            position += 1
        start = position
        while position < len(value) and value[position] not in whitespace:
            position += 1
        url = value[start:position]
        if not url:
            break
        if url.endswith(","):
            yield url.rstrip(",")
            continue

        # Descriptors end at a comma outside parentheses. They are not paths.
        parentheses = 0
        while position < len(value):
            char = value[position]
            position += 1
            if char == "," and parentheses == 0:
                break
            if char == "(":
                parentheses += 1
            elif char == ")" and parentheses:
                parentheses -= 1
        yield url


def canonical_battery_block(data, publication):
    """Extract one strictly delimited UTF-8 publication without normalizing bytes."""
    begin = b"<!-- canonical-battery-example:begin -->"
    end = b"<!-- canonical-battery-example:end -->"
    if (data.count(b"canonical-battery-example") != 2
            or data.count(begin) != 1 or data.count(end) != 1):
        raise ValueError(f"{publication}: canonical battery-example drift: missing, duplicated or malformed markers")
    match = re.search(
        rb"(?m)^" + re.escape(begin) + rb"\n```bowfin\n([\s\S]*?)^```\n"
        + re.escape(end) + rb"(?:\n|\Z)", data,
    )
    if match is None or re.search(rb"(?m)^[ \t]*(?:`{3,}|~{3,})", match[1]):
        raise ValueError(f"{publication}: canonical battery-example drift: malformed or unterminated fence/markers")
    return match[1]


class AssetParser(HTMLParser):
    def __init__(self):
        super().__init__()
        self.refs = set()

    def handle_starttag(self, tag, attrs):
        for name, value in attrs:
            if value is None:
                continue
            if name == "src":
                self.refs.add(value)
            elif name == "srcset":
                self.refs.update(srcset_urls(value))


def _display_path(entry: Path, ai_dir: Path, display_root: Path | None) -> str:
    if display_root is not None:
        try:
            return entry.relative_to(display_root).as_posix()
        except ValueError:
            pass
    try:
        return (Path("docs/ai") / entry.relative_to(ai_dir)).as_posix()
    except ValueError:
        return entry.as_posix()


def check_ai_doc_sizes(
    ai_dir: Path,
    *,
    max_bytes: int = MAX_AI_DOC_BYTES,
    display_root: Path | None = None,
) -> tuple[int, list[str]]:
    """Verify every Markdown file recursively under `ai_dir` is <= `max_bytes` (excluding local bundle)."""
    if not ai_dir.exists() or ai_dir.is_symlink() or not ai_dir.is_dir():
        return 0, [f"{ai_dir}: docs/ai directory does not exist or is not a regular directory"]

    checked_count = 0
    errors: list[str] = []

    for dirpath, dirnames, filenames in os.walk(ai_dir, followlinks=False):
        dirnames.sort()
        filenames.sort()
        current = Path(dirpath)

        kept_dirs: list[str] = []
        for dirname in dirnames:
            subdir = current / dirname
            if subdir.is_symlink():
                label = _display_path(subdir, ai_dir, display_root)
                errors.append(f"{label}: unexpected symlink directory under docs/ai/")
            else:
                kept_dirs.append(dirname)
        dirnames[:] = kept_dirs

        for filename in filenames:
            entry = current / filename
            rel_to_ai = entry.relative_to(ai_dir)
            label = _display_path(entry, ai_dir, display_root)

            if entry.is_symlink():
                errors.append(f"{label}: unexpected symlink file under docs/ai/")
                continue

            if entry.suffix.lower() != ".md":
                continue

            if rel_to_ai == EXCLUDED_AI_BUNDLE_RELPATH:
                continue

            if not entry.is_file():
                errors.append(f"{label}: unexpected non-regular Markdown entry under docs/ai/")
                continue

            checked_count += 1
            size_bytes = entry.stat().st_size
            if size_bytes > max_bytes:
                errors.append(
                    f"{label}: {size_bytes:,} bytes exceeds the 60 KiB ({max_bytes:,} bytes) "
                    "docs/ai/ Markdown size limit; split content into modular files under "
                    "docs/ai/decisions/ or docs/ai/boundaries/"
                )

    if checked_count == 0 and not errors:
        errors.append(f"{ai_dir}: no Markdown files found under docs/ai/")

    return checked_count, errors


def main(argv: list[str] | None = None) -> int:
    root = Path(__file__).resolve().parents[1]
    arguments = argparse.ArgumentParser(
        description="Validate README assets/policy, canonical battery example parity, and docs/ai/ 60 KiB size guardrail."
    )
    arguments.add_argument("--readme", type=Path, default=root / "README.md")
    arguments.add_argument("--ai-dir", type=Path, default=root / "docs" / "ai")
    parsed = arguments.parse_args(argv)
    readme_path: Path = parsed.readme
    ai_dir: Path = parsed.ai_dir

    readme_bytes = readme_path.read_bytes()
    readme = readme_bytes.decode("utf-8")

    canonical_source = (root / "examples/battery.bow").read_bytes()
    context_path = ai_dir / "BOWFIN_CONTEXT.md"
    context_label = _display_path(context_path, ai_dir, root)

    example_errors: list[str] = []
    publications: list[tuple[str, bytes]] = [(str(readme_path), readme_bytes)]
    try:
        publications.append((context_label, context_path.read_bytes()))
    except OSError as error:
        example_errors.append(f"{context_label}: unable to read canonical context file: {error}")

    for publication, data in publications:
        try:
            if canonical_battery_block(data, publication) != canonical_source:
                raise ValueError(
                    f"{publication}: canonical battery-example drift: bytes differ from examples/battery.bow"
                )
        except ValueError as error:
            example_errors.append(str(error))

    html_assets = AssetParser()
    html_assets.feed(readme)
    html_assets.close()
    refs = html_assets.refs | set(re.findall(r'!\[[^\]]*\]\(["\']?([^"\' )>]+)', readme))
    local = [r for r in refs if not re.match(r"^[a-z]+://", r) and not r.startswith("#")]

    missing = []
    for ref in local:
        ref = ref.split("#", 1)[0]
        if not ref:
            continue
        path = (root / ref).resolve()
        if not path.exists():
            missing.append(ref)

    policy_errors = []

    for line_number, line in enumerate(readme.splitlines(), start=1):
        identifiers = re.findall(r"\b(?:BED|BD|KED|KD)-\d+\b", line)
        if identifiers:
            policy_errors.append(
                f"line {line_number}: internal decision identifier(s) "
                f"{', '.join(sorted(set(identifiers)))}"
            )

        if re.search(r"\bthis branch\b", line, flags=re.IGNORECASE):
            policy_errors.append(
                f"line {line_number}: branch-lifecycle prose belongs in an issue, "
                "pull request, or implementation ledger"
            )

        if re.search(
            r"\bawaits\b.{0,80}\b(?:review|acceptance)\b",
            line,
            flags=re.IGNORECASE,
        ):
            policy_errors.append(
                f"line {line_number}: pending-review prose must not be published "
                "as current project documentation"
            )

    public_footer = """<p align="center">
  <strong>Systems programming you can reason about.</strong>
</p>

<p align="center">
  <code>bowfin build</code> ·
  <code>bowfin test</code> ·
  <code>bowfin verify</code> ·
  <code>bowfin audit</code>
</p>

<p align="center">
  <sub>Own what moves. Constrain what exists. Prove what matters. Make every escape hatch visible.</sub>
</p>

<!-- README-END -->"""

    if not readme.rstrip().endswith(public_footer):
        policy_errors.append(
            "the public footer and README-END marker must remain the final README section"
        )

    checked_ai_docs, ai_size_errors = check_ai_doc_sizes(
        ai_dir,
        max_bytes=MAX_AI_DOC_BYTES,
        display_root=root,
    )

    if missing:
        print("Missing local README assets:")
        for ref in sorted(set(missing)):
            print(" -", ref)

    if policy_errors:
        print("Root README public-documentation policy violations:")
        for error in policy_errors:
            print(" -", error)
        print(
            "Move decision history to docs/ai/decisions/ (via docs/ai/LANGUAGE_DECISIONS.md), "
            "exact implementation scope to compiler/REFERENCE.md, and milestone evidence "
            "to docs/engineering/."
        )

    if example_errors:
        for error in example_errors:
            print(error)

    if ai_size_errors:
        print("Oversized or invalid docs/ai/ Markdown files:")
        for error in ai_size_errors:
            print(" -", error)

    if missing or policy_errors or example_errors or ai_size_errors:
        return 1

    print(
        f"README local assets OK ({len(local)} references checked); "
        "public-documentation boundary OK"
    )
    print("Canonical battery example OK (README and canonical context match source bytes)")
    print(f"AI context Markdown size check OK ({checked_ai_docs} files <= {MAX_AI_DOC_BYTES} bytes)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
