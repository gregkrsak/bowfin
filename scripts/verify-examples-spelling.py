#!/usr/bin/env python3
"""Verify that zero compact Bowfin keyword aliases appear in examples/*.bow code."""
import argparse
from pathlib import Path
import re
import sys

COMPACT_KEYWORDS = frozenset({"fn", "mut", "pub", "mod", "impl", "const", "Err"})
EXPECTED_EXAMPLE_COUNT = 75


def strip_line_comment(raw_line: str) -> str:
    """Return code prefix before `//`, ignoring `//` inside double-quoted strings."""
    i = 0
    n = len(raw_line)
    chars = []
    in_string = False
    while i < n:
        ch = raw_line[i]
        if in_string:
            if ch == "\\" and i + 1 < n:
                chars.append("  ")
                i += 2
                continue
            if ch == '"':
                in_string = False
            chars.append(" ")
            i += 1
        else:
            if ch == "/" and i + 1 < n and raw_line[i + 1] == "/":
                break
            if ch == '"':
                in_string = True
                chars.append(" ")
                i += 1
                continue
            chars.append(ch)
            i += 1
    return "".join(chars)


def scan_compact_keywords(text: str):
    """Yield `(line_number, column_number, token)` for any compact keyword in code."""
    for line_no, raw_line in enumerate(text.splitlines(), start=1):
        code = strip_line_comment(raw_line)
        for match in re.finditer(r"[A-Za-z_][A-Za-z0-9_]*", code):
            token = match.group(0)
            if token in COMPACT_KEYWORDS:
                yield (line_no, match.start() + 1, token)


def main() -> int:
    root = Path(__file__).resolve().parents[1]
    parser = argparse.ArgumentParser(
        description="Verify canonical explicit keyword spelling across examples/*.bow."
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
    args = parser.parse_args()

    examples_dir = args.examples_dir
    if not examples_dir.is_dir():
        print(f"error: examples directory does not exist: {examples_dir}", file=sys.stderr)
        return 1

    bow_files = sorted(examples_dir.glob("*.bow"))
    klx_files = sorted(examples_dir.glob("*.klx"))
    if klx_files:
        print(
            "error: unexpected legacy .klx files in public examples directory: "
            + ", ".join(str(p) for p in klx_files),
            file=sys.stderr,
        )
        return 1

    if not bow_files:
        print(f"error: no .bow files found in {examples_dir}", file=sys.stderr)
        return 1

    if not args.allow_custom_count and len(bow_files) != EXPECTED_EXAMPLE_COUNT:
        print(
            f"error: expected {EXPECTED_EXAMPLE_COUNT} examples/*.bow files, found {len(bow_files)}",
            file=sys.stderr,
        )
        return 1

    violations = []
    for path in bow_files:
        text = path.read_text(encoding="utf-8")
        for line_no, col_no, token in scan_compact_keywords(text):
            violations.append((path, line_no, col_no, token))

    if violations:
        print(
            "Canonical example spelling check failed (compact keyword aliases are forbidden in examples/*.bow):",
            file=sys.stderr,
        )
        for path, line_no, col_no, token in violations:
            print(f" - {path}:{line_no}:{col_no}: compact keyword `{token}`", file=sys.stderr)
        return 1

    print(
        f"Canonical example spelling OK: {len(bow_files)} examples/*.bow files checked; "
        "0 compact keyword aliases in code"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
