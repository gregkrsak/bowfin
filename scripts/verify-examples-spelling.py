#!/usr/bin/env python3
"""Verify canonical explicit keyword spelling and `//` comment presence in examples/*.bow."""
from __future__ import annotations

import argparse
import os
from pathlib import Path
import re
import sys

COMPACT_KEYWORDS = frozenset({"fn", "mut", "pub", "mod", "impl", "const", "Err"})
EXPECTED_EXAMPLE_COUNT = 75


def strip_line_comment(raw_line: str) -> str:
    """Return code prefix before `//` (Bowfin's lexer has no string literals)."""
    return raw_line.split("//", 1)[0]


def has_line_comment(text: str) -> bool:
    """Return True iff `text` has a genuine `//` comment line with ASCII alphanumeric prose."""
    for raw_line in text.splitlines():
        pos = raw_line.find("//")
        if pos == -1:
            continue
        prefix = raw_line[:pos]
        if '"' in prefix or "/*" in prefix:
            continue
        body = raw_line[pos:]
        idx = 0
        while idx < len(body) and (body[idx] == "/" or body[idx].isspace()):
            idx += 1
        if any(ch.isascii() and ch.isalnum() for ch in body[idx:]):
            return True
    return False


def scan_compact_keywords(text: str):
    """Yield `(line_number, column_number, token)` for any compact keyword in code."""
    for line_no, raw_line in enumerate(text.splitlines(), start=1):
        code = strip_line_comment(raw_line)
        for match in re.finditer(r"[A-Za-z_][A-Za-z0-9_]*", code):
            token = match.group(0)
            if token in COMPACT_KEYWORDS:
                yield (line_no, match.start() + 1, token)


def _find_nested_sources(subdir: Path) -> list[Path]:
    """Collect any nested `.bow` or `.klx` paths inside `subdir` without following symlinks."""
    nested: list[Path] = []
    for dirpath, dirnames, filenames in os.walk(subdir, followlinks=False):
        dirnames.sort()
        current = Path(dirpath)
        for name in sorted(filenames):
            if name.endswith((".bow", ".klx")):
                nested.append(current / name)
    return nested


def collect_example_files(examples_dir: Path) -> tuple[list[Path] | None, str | None]:
    """Validate flat `examples/` directory layout and return sorted `.bow` files or error."""
    if not examples_dir.exists() or examples_dir.is_symlink() or not examples_dir.is_dir():
        return None, f"error: examples directory does not exist or is not a regular directory: {examples_dir}"

    entries = sorted(examples_dir.iterdir(), key=lambda p: p.name)
    symlinks = [entry for entry in entries if entry.is_symlink()]
    if symlinks:
        return (
            None,
            "error: unexpected symlink entries in public examples directory: "
            + ", ".join(str(p) for p in symlinks),
        )

    subdirs = [entry for entry in entries if entry.is_dir()]
    if subdirs:
        nested_sources: list[Path] = []
        for subdir in subdirs:
            nested_sources.extend(_find_nested_sources(subdir))
        detail = ", ".join(str(p) for p in subdirs)
        if nested_sources:
            detail += " (nested source files: " + ", ".join(str(p) for p in nested_sources) + ")"
        return (
            None,
            f"error: unexpected subdirectories or nested source files in public examples directory: {detail}",
        )

    non_regular = [entry for entry in entries if not entry.is_file()]
    if non_regular:
        return (
            None,
            "error: unexpected non-regular entries in public examples directory: "
            + ", ".join(str(p) for p in non_regular),
        )

    klx_files = [entry for entry in entries if entry.suffix == ".klx"]
    if klx_files:
        return (
            None,
            "error: unexpected legacy .klx files in public examples directory: "
            + ", ".join(str(p) for p in klx_files),
        )

    other_files = [entry for entry in entries if entry.suffix != ".bow"]
    if other_files:
        return (
            None,
            "error: unexpected non-.bow files in public examples directory: "
            + ", ".join(str(p) for p in other_files),
        )

    if not entries:
        return None, f"error: no .bow files found in {examples_dir}"

    return entries, None


def main(argv: list[str] | None = None) -> int:
    root = Path(__file__).resolve().parents[1]
    parser = argparse.ArgumentParser(
        description="Verify canonical explicit keyword spelling and // comments across examples/*.bow."
    )
    parser.add_argument(
        "--examples-dir",
        type=Path,
        default=root / "examples",
        help="Directory containing .bow public examples (default: examples/).",
    )
    parser.add_argument(
        "--allow-custom-count",
        action="store_true",
        help="Skip exact 75-file repository corpus count check (for isolated unit tests).",
    )
    args = parser.parse_args(argv)

    bow_files, dir_error = collect_example_files(args.examples_dir)
    if dir_error is not None or bow_files is None:
        print(dir_error, file=sys.stderr)
        return 1

    if not args.allow_custom_count and len(bow_files) != EXPECTED_EXAMPLE_COUNT:
        print(
            f"error: expected {EXPECTED_EXAMPLE_COUNT} examples/*.bow files, found {len(bow_files)}",
            file=sys.stderr,
        )
        return 1

    violations = []
    commentless_files = []
    for path in bow_files:
        try:
            text = path.read_text(encoding="utf-8")
        except (OSError, UnicodeDecodeError) as exc:
            print(f"error: unable to read UTF-8 source {path}: {exc}", file=sys.stderr)
            return 1
        if not has_line_comment(text):
            commentless_files.append(path)
        for line_no, col_no, token in scan_compact_keywords(text):
            violations.append((path, line_no, col_no, token))

    if violations or commentless_files:
        if violations:
            print(
                "Canonical example spelling check failed (compact keyword aliases are forbidden in examples/*.bow):",
                file=sys.stderr,
            )
            for path, line_no, col_no, token in violations:
                print(f" - {path}:{line_no}:{col_no}: compact keyword `{token}`", file=sys.stderr)
        if commentless_files:
            print(
                "Canonical example comment check failed (every examples/*.bow file must contain at least one `//` comment):",
                file=sys.stderr,
            )
            for path in commentless_files:
                print(f" - {path}: missing `//` comment", file=sys.stderr)
        return 1

    print(
        f"Canonical example spelling OK: {len(bow_files)} examples/*.bow files checked; "
        f"0 compact keyword aliases in code; {len(bow_files)}/{len(bow_files)} contain // comments"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
