#!/usr/bin/env python3
"""Verify canonical explicit keyword spelling and item-by-item `//` comments in examples/*.bow."""
from __future__ import annotations

import argparse
import os
from pathlib import Path
import re
import sys

COMPACT_KEYWORDS = frozenset({"fn", "mut", "pub", "mod", "impl", "const", "Err"})
TOP_LEVEL_DECL_STARTERS = frozenset(
    {"type", "linear", "record", "function", "fn", "verified", "public", "pub", "module", "mod", "implementation", "impl", "constant", "const"}
)
EXPECTED_EXAMPLE_COUNT = 75


def strip_line_comment(raw_line: str) -> str:
    """Return code prefix before `//` (Bowfin's lexer has no string literals)."""
    return raw_line.split("//", 1)[0]


def _comment_slice_has_alnum_prose(comment_slice: str) -> bool:
    idx = 0
    while idx < len(comment_slice) and (
        comment_slice[idx] == "/" or comment_slice[idx].isspace()
    ):
        idx += 1
    return any(ch.isascii() and ch.isalnum() for ch in comment_slice[idx:])


def has_line_comment(text: str) -> bool:
    """Return True iff `text` has a genuine `//` comment line with ASCII alphanumeric prose."""
    for raw_line in text.splitlines():
        pos = raw_line.find("//")
        if pos == -1:
            continue
        prefix = raw_line[:pos]
        if '"' in prefix or "/*" in prefix:
            continue
        if _comment_slice_has_alnum_prose(raw_line[pos:]):
            return True
    return False


def is_standalone_prose_comment_line(raw_line: str) -> bool:
    """Return True iff `raw_line` starts with a standalone `//` prose comment."""
    pos = raw_line.find("//")
    if pos == -1:
        return False
    prefix = raw_line[:pos]
    if prefix.strip() != "" or '"' in prefix or "/*" in prefix:
        return False
    return _comment_slice_has_alnum_prose(raw_line[pos:])


def is_attribute_line(raw_line: str) -> bool:
    """Return True iff `raw_line`'s non-comment code is a `#[...]` attribute line."""
    code = strip_line_comment(raw_line).strip()
    return code.startswith("#[") and code.endswith("]")


def scan_comment_structure_violations(text: str) -> list[tuple[int, str]]:
    """Enforce file-level `//` header + blank line + `//` prose above each top-level item."""
    lines = text.splitlines()
    if not lines or not is_standalone_prose_comment_line(lines[0]):
        return [(1, "line 1 must start a genuine `//` prose header comment")]

    header_end = 1
    while header_end < len(lines) and is_standalone_prose_comment_line(lines[header_end]):
        header_end += 1

    if header_end >= len(lines) or lines[header_end].strip() != "":
        return [
            (
                min(header_end + 1, len(lines)),
                "top-of-file `//` header comment must be followed by a blank line",
            )
        ]

    if not any(strip_line_comment(line).strip() != "" for line in lines[header_end + 1 :]):
        return [
            (
                header_end + 1,
                "missing declaration or code after top-of-file `//` header",
            )
        ]

    violations: list[tuple[int, str]] = []
    brace_depth = 0
    in_decl_header = False

    for line_idx in range(header_end + 1, len(lines)):
        line_no = line_idx + 1
        code = strip_line_comment(lines[line_idx])
        i = 0
        n = len(code)
        while i < n:
            ch = code[i]
            if ch == "{":
                brace_depth += 1
                in_decl_header = False
                i += 1
            elif ch == "}":
                if brace_depth > 0:
                    brace_depth -= 1
                i += 1
            elif ch == ";":
                if brace_depth == 0:
                    in_decl_header = False
                i += 1
            elif ch.isascii() and (ch.isalpha() or ch == "_"):
                start = i
                i += 1
                while i < n and code[i].isascii() and (code[i].isalnum() or code[i] == "_"):
                    i += 1
                ident = code[start:i]
                if brace_depth == 0 and not in_decl_header and ident in TOP_LEVEL_DECL_STARTERS:
                    in_decl_header = True
                    has_preceding_code_on_line = code[:start].strip() != ""
                    j = line_idx - 1
                    while j > header_end and is_attribute_line(lines[j]):
                        j -= 1
                    if (
                        has_preceding_code_on_line
                        or j <= header_end
                        or not is_standalone_prose_comment_line(lines[j])
                    ):
                        violations.append(
                            (
                                line_no,
                                f"top-level `{ident}` declaration missing immediately preceding `//` prose comment",
                            )
                        )
            else:
                i += 1

    return violations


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
        description="Verify canonical explicit keyword spelling and item-by-item // comments across examples/*.bow."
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
    comment_violations = []
    for path in bow_files:
        try:
            text = path.read_text(encoding="utf-8")
        except (OSError, UnicodeDecodeError) as exc:
            print(f"error: unable to read UTF-8 source {path}: {exc}", file=sys.stderr)
            return 1
        for line_no, reason in scan_comment_structure_violations(text):
            comment_violations.append((path, line_no, reason))
        for line_no, col_no, token in scan_compact_keywords(text):
            violations.append((path, line_no, col_no, token))

    if violations or comment_violations:
        if violations:
            print(
                "Canonical example spelling check failed (compact keyword aliases are forbidden in examples/*.bow):",
                file=sys.stderr,
            )
            for path, line_no, col_no, token in violations:
                print(f" - {path}:{line_no}:{col_no}: compact keyword `{token}`", file=sys.stderr)
        if comment_violations:
            print(
                "Canonical example comment check failed (every examples/*.bow file must carry a file-level `//` header, blank line, and `//` comment above each top-level declaration):",
                file=sys.stderr,
            )
            for path, line_no, reason in comment_violations:
                print(f" - {path}:{line_no}: {reason}", file=sys.stderr)
        return 1

    print(
        f"Canonical example spelling OK: {len(bow_files)} examples/*.bow files checked; "
        f"0 compact keyword aliases in code; {len(bow_files)}/{len(bow_files)} pass item-by-item // comment checks"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
