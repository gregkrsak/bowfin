#!/usr/bin/env python3
"""Unit tests for scripts/verify-examples-spelling.py (BD014-M01, Issue #165 & PR166-M01)."""
from __future__ import annotations

from contextlib import redirect_stderr, redirect_stdout
import importlib.util
import io
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "scripts" / "verify-examples-spelling.py"
SPEC = importlib.util.spec_from_file_location("verify_examples_spelling", SCRIPT)
assert SPEC is not None and SPEC.loader is not None
GUARD = importlib.util.module_from_spec(SPEC)
sys.modules[SPEC.name] = GUARD
SPEC.loader.exec_module(GUARD)

VALID_MINIMAL_FIXTURE = (
    "// Valid canonical fixture.\n\n"
    "// Return true.\n"
    "function ok() -> bool {\n"
    "    return true;\n"
    "}\n"
)


class VerifyExamplesSpellingTests(unittest.TestCase):
    def run_cli(self, examples_dir: Path, *, allow_custom_count: bool = True) -> tuple[int, str, str]:
        argv = ["--examples-dir", str(examples_dir)]
        if allow_custom_count:
            argv.append("--allow-custom-count")
        out = io.StringIO()
        err = io.StringIO()
        with redirect_stdout(out), redirect_stderr(err):
            code = GUARD.main(argv)
        return code, out.getvalue(), err.getvalue()

    def test_valid_canonical_explicit_file_passes(self):
        source = (
            "// Compact words in comments are fine: fn mut &mut pub mod impl const Err(x)\n"
            '// Even after an unclosed quote in a comment: "unclosed fn mut Err(x)\n\n'
            "// Percentage domain from 0 through 100.\n"
            "type Percent = range 0..100;\n\n"
            "// Battery state record.\n"
            "record Battery { charge: Percent }\n\n"
            "// Verified charge consumption contract.\n"
            "public verified function consume(battery: &mutable Battery, amount: Percent)\n"
            "    requires amount <= battery.charge\n"
            "    ensures battery.charge == old(battery.charge) - amount\n"
            "{\n"
            "    battery.charge -= amount;\n"
            "}\n\n"
            "// Attribute-prefixed declarations inherit the immediately preceding comment.\n"
            "#[deny_effects(heap, blocking)]\n"
            "function fn_prefix_and_ErrorCode_names_are_allowed() -> Result<success: bool, failure: bool> {\n"
            "    let mutable immutable_flag = false;\n"
            "    return Error(immutable_flag);\n"
            "}\n"
        )
        self.assertTrue(GUARD.has_line_comment(source))
        self.assertEqual(GUARD.scan_comment_structure_violations(source), [])
        self.assertEqual(list(GUARD.scan_compact_keywords(source)), [])
        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = Path(tmp)
            (tmp_path / "canonical.bow").write_text(source, encoding="utf-8")
            code, out, err = self.run_cli(tmp_path)
            self.assertEqual(code, 0, err)
            self.assertEqual(err, "")
            self.assertIn("1 examples/*.bow files checked; 0 compact keyword aliases in code", out)
            self.assertIn("1/1 pass item-by-item // comment checks", out)

    def test_rejects_commentless_bow_files(self):
        cases = [
            "empty",
            "   \t\n\n",
            "function demo() -> bool {\n    return true;\n}\n",
            "type Percent = range 0..100;\nrecord Battery { charge: Percent }\n",
        ]
        for idx, source in enumerate(cases):
            with self.subTest(case=idx):
                text = "" if source == "empty" else source
                self.assertFalse(GUARD.has_line_comment(text))
                self.assertNotEqual(GUARD.scan_comment_structure_violations(text), [])
                with tempfile.TemporaryDirectory() as tmp:
                    tmp_path = Path(tmp)
                    target = tmp_path / "commentless.bow"
                    target.write_text(text, encoding="utf-8")
                    code, out, err = self.run_cli(tmp_path)
                    self.assertEqual(code, 1)
                    self.assertEqual(out, "")
                    self.assertIn("Canonical example comment check failed", err)
                    self.assertIn("commentless.bow:1:", err)

    def test_enforces_genuine_alphanumeric_line_comments(self):
        rejected_cases = [
            ("bare_slashes", "//\n\n// Return true.\nfunction demo() -> bool {\n    return true;\n}\n"),
            ("whitespace_only", "//   \t  \n\n// Return true.\nfunction demo() -> bool {\n    return true;\n}\n"),
            ("slashes_only", "////\n\n// Return true.\nfunction demo() -> bool {\n    return true;\n}\n"),
            ("punctuation_only", "// ---\n\n// Return true.\nfunction demo() -> bool {\n    return true;\n}\n"),
            (
                "vacuous_decl_comment",
                "// File header.\n\n//   \t  \nfunction demo() -> bool {\n    return true;\n}\n",
            ),
            (
                "quote_before_slashes",
                'function demo() -> bool {\n    let u = "https://bowfin.dev";\n    return true;\n}\n',
            ),
            (
                "block_comment_before_slashes",
                "function demo() -> bool {\n    /* block // prose */\n    return true;\n}\n",
            ),
        ]
        for label, source in rejected_cases:
            with self.subTest(rejected=label):
                if label in {"quote_before_slashes", "block_comment_before_slashes"}:
                    self.assertFalse(GUARD.has_line_comment(source))
                with tempfile.TemporaryDirectory() as tmp:
                    tmp_path = Path(tmp)
                    (tmp_path / "vacuous.bow").write_text(source, encoding="utf-8")
                    code, out, err = self.run_cli(tmp_path)
                    self.assertEqual(code, 1)
                    self.assertEqual(out, "")
                    self.assertIn("Canonical example comment check failed", err)

        self.assertTrue(
            GUARD.has_line_comment("// Leading prose comment.\nfunction demo() -> bool {\n    return true;\n}\n")
        )
        self.assertTrue(
            GUARD.has_line_comment("function demo() -> bool {\n    return true; // inline prose\n}\n")
        )

    def test_enforces_header_blank_line_and_per_declaration_comments(self):
        cases = [
            (
                "missing_top_of_file_header",
                "\n// File starts with a blank line instead of line-1 header.\n\n"
                "// Return true.\nfunction demo() -> bool { return true; }\n",
                "line 1 must start a genuine `//` prose header comment",
            ),
            (
                "inline_only_without_header",
                "function demo() -> bool {\n    return true; // inline prose only\n}\n",
                "line 1 must start a genuine `//` prose header comment",
            ),
            (
                "missing_blank_line_after_header",
                "// Single top-of-file comment directly above declaration.\n"
                "function demo() -> bool {\n    return true;\n}\n",
                "top-of-file `//` header comment must be followed by a blank line",
            ),
            (
                "header_only_no_decl_comment",
                "// File header.\n\n"
                "function demo() -> bool {\n    return true;\n}\n",
                "top-level `function` declaration missing immediately preceding `//` prose comment",
            ),
            (
                "uncommented_second_type_decl",
                "// File header.\n\n"
                "// Documented first type.\n"
                "type Percent = range 0..100;\n"
                "type Millivolts = range 0..5000;\n",
                "top-level `type` declaration missing immediately preceding `//` prose comment",
            ),
            (
                "uncommented_record_decl",
                "// File header.\n\n"
                "// Documented type.\n"
                "type Percent = range 0..100;\n\n"
                "record Battery { charge: Percent }\n",
                "top-level `record` declaration missing immediately preceding `//` prose comment",
            ),
            (
                "uncommented_linear_record_decl",
                "// File header.\n\n"
                "// Documented type.\n"
                "type Percent = range 0..100;\n\n"
                "linear record Lease { charge: Percent }\n",
                "declaration missing immediately preceding",
            ),
            (
                "uncommented_verified_function_decl",
                "// File header.\n\n"
                "// Documented type.\n"
                "type Percent = range 0..100;\n\n"
                "verified function check_pct(p: Percent)\n"
                "    requires p <= 100\n"
                "{}\n",
                "top-level `verified` declaration missing immediately preceding `//` prose comment",
            ),
            (
                "uncommented_attributed_function_decl",
                "// File header.\n\n"
                "#[deny_effects(heap)]\n"
                "function demo() {}\n",
                "top-level `function` declaration missing immediately preceding `//` prose comment",
            ),
            (
                "two_declarations_on_same_line",
                "// File header.\n\n"
                "// Only documents first type.\n"
                "type First = range 0..1; type Second = range 0..1;\n",
                "top-level `type` declaration missing immediately preceding `//` prose comment",
            ),
        ]
        for label, source, expected_reason in cases:
            with self.subTest(case=label):
                violations = GUARD.scan_comment_structure_violations(source)
                self.assertTrue(
                    any(expected_reason in reason for _, reason in violations),
                    f"{label}: got {violations}",
                )
                with tempfile.TemporaryDirectory() as tmp:
                    tmp_path = Path(tmp)
                    (tmp_path / "incomplete_comments.bow").write_text(source, encoding="utf-8")
                    code, out, err = self.run_cli(tmp_path)
                    self.assertEqual(code, 1)
                    self.assertEqual(out, "")
                    self.assertIn(expected_reason, err)

    def test_rejects_each_compact_keyword_alias(self):
        prefix = "// File header.\n\n// Item documentation.\n"
        cases = [
            ("fn", prefix + "fn demo() -> bool {\n    return true;\n}\n"),
            ("mut", prefix + "function demo() -> bool {\n    let mut flag = true;\n    return flag;\n}\n"),
            ("mut", prefix + "function demo(flag: &mut bool) -> bool {\n    return *flag;\n}\n"),
            ("pub", prefix + "pub function demo() -> bool {\n    return true;\n}\n"),
            ("mod", prefix + "mod internal {}\n"),
            ("impl", prefix + "impl Battery {}\n"),
            ("const", prefix + "const MAX_CHARGE: Percent = 100;\n"),
            (
                "Err",
                prefix
                + "function demo() -> Result<success: bool, failure: bool> {\n"
                "    return Err(false);\n"
                "}\n",
            ),
        ]
        for expected_token, source in cases:
            with self.subTest(token=expected_token, source=source):
                hits = list(GUARD.scan_compact_keywords(source))
                self.assertEqual([tok for _, _, tok in hits], [expected_token])
                with tempfile.TemporaryDirectory() as tmp:
                    tmp_path = Path(tmp)
                    (tmp_path / "bad.bow").write_text(source, encoding="utf-8")
                    code, out, err = self.run_cli(tmp_path)
                    self.assertEqual(code, 1)
                    self.assertEqual(out, "")
                    self.assertIn(f"compact keyword `{expected_token}`", err)
                    self.assertNotIn("Canonical example comment check failed", err)

    def test_rejects_unclosed_quote_negative_lex_fail_fixture(self):
        fixture = (
            "// Negative lex-fail fixture.\n\n"
            '// Unclosed quote cannot mask compact aliases.\nlet bad = "unclosed; fn smuggled(x: &mut T) { let mut z = Err(x); }\n'
        )
        hits = list(GUARD.scan_compact_keywords(fixture))
        self.assertEqual([tok for _, _, tok in hits], ["fn", "mut", "mut", "Err"])
        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = Path(tmp)
            (tmp_path / "lex_quote_fail.bow").write_text(fixture, encoding="utf-8")
            code, out, err = self.run_cli(tmp_path)
            self.assertEqual(code, 1)
            self.assertEqual(out, "")
            for tok in ("fn", "mut", "Err"):
                self.assertIn(f"compact keyword `{tok}`", err)

    def test_rejects_unexpected_subdirectory_and_nested_sources(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = Path(tmp)
            (tmp_path / "ok.bow").write_text(VALID_MINIMAL_FIXTURE, encoding="utf-8")
            nested_dir = tmp_path / "nested"
            nested_dir.mkdir()
            code, out, err = self.run_cli(tmp_path)
            self.assertEqual(code, 1)
            self.assertEqual(out, "")
            self.assertIn("unexpected subdirectories", err)

            nested_bow = nested_dir / "hidden.bow"
            nested_bow.write_text(VALID_MINIMAL_FIXTURE, encoding="utf-8")
            code, out, err = self.run_cli(tmp_path)
            self.assertEqual(code, 1)
            self.assertIn("hidden.bow", err)

            nested_klx = nested_dir / "legacy.klx"
            nested_klx.write_text(VALID_MINIMAL_FIXTURE, encoding="utf-8")
            code, out, err = self.run_cli(tmp_path)
            self.assertEqual(code, 1)
            self.assertIn("legacy.klx", err)

    def test_rejects_top_level_klx_and_non_bow_files(self):
        for extra_name, expected_msg in [
            ("legacy.klx", "unexpected legacy .klx files"),
            ("README.txt", "unexpected non-.bow files"),
        ]:
            with self.subTest(extra_name=extra_name):
                with tempfile.TemporaryDirectory() as tmp:
                    tmp_path = Path(tmp)
                    (tmp_path / "ok.bow").write_text(VALID_MINIMAL_FIXTURE, encoding="utf-8")
                    (tmp_path / extra_name).write_text(VALID_MINIMAL_FIXTURE, encoding="utf-8")
                    code, out, err = self.run_cli(tmp_path)
                    self.assertEqual(code, 1)
                    self.assertEqual(out, "")
                    self.assertIn(expected_msg, err)

    def test_enforces_exact_corpus_count_and_checked_in_examples_pass(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = Path(tmp)
            (tmp_path / "only_one.bow").write_text(VALID_MINIMAL_FIXTURE, encoding="utf-8")
            code, out, err = self.run_cli(tmp_path, allow_custom_count=False)
            self.assertEqual(code, 1)
            self.assertEqual(out, "")
            self.assertIn(f"expected {GUARD.EXPECTED_EXAMPLE_COUNT} examples/*.bow files", err)

        completed = subprocess.run(
            [sys.executable, str(SCRIPT)],
            cwd=ROOT,
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(completed.returncode, 0, completed.stderr)
        self.assertIn(
            "75 examples/*.bow files checked; 0 compact keyword aliases in code; 75/75 pass item-by-item // comment checks",
            completed.stdout,
        )


if __name__ == "__main__":
    unittest.main()
